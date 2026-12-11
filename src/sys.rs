//! Lectura de métricas y liberación de memoria, solo con APIs de Windows.

use std::collections::HashMap;
use std::ffi::c_void;
use std::mem::{size_of, zeroed};

use windows_sys::Win32::Foundation::{CloseHandle, FILETIME, INVALID_HANDLE_VALUE, LUID};
use windows_sys::Win32::Security::{
    AdjustTokenPrivileges, LookupPrivilegeValueW, LUID_AND_ATTRIBUTES, SE_PRIVILEGE_ENABLED,
    TOKEN_ADJUST_PRIVILEGES, TOKEN_PRIVILEGES,
};
use windows_sys::Win32::System::Diagnostics::ToolHelp::*;
use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows_sys::Win32::System::ProcessStatus::{
    K32EmptyWorkingSet, K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS,
};
use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows_sys::Win32::System::Threading::*;

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

pub fn from_wide(w: &[u16]) -> String {
    let n = w.iter().position(|&c| c == 0).unwrap_or(w.len());
    String::from_utf16_lossy(&w[..n])
}

// ---------- CPU ----------

#[derive(Default)]
pub struct CpuMeter {
    idle: u64,
    total: u64,
}

impl CpuMeter {
    /// Porcentaje de uso desde la llamada anterior.
    pub fn sample(&mut self) -> f32 {
        let ft = |f: FILETIME| ((f.dwHighDateTime as u64) << 32) | f.dwLowDateTime as u64;
        let (idle, total) = unsafe {
            let (mut i, mut k, mut u): (FILETIME, FILETIME, FILETIME) = (zeroed(), zeroed(), zeroed());
            if GetSystemTimes(&mut i, &mut k, &mut u) == 0 {
                return 0.0;
            }
            // el tiempo de kernel ya incluye el tiempo inactivo
            (ft(i), ft(k) + ft(u))
        };
        let (di, dt) = (idle.saturating_sub(self.idle), total.saturating_sub(self.total));
        self.idle = idle;
        self.total = total;
        if dt == 0 {
            0.0
        } else {
            (100.0 * (1.0 - di as f32 / dt as f32)).clamp(0.0, 100.0)
        }
    }
}

// ---------- RAM ----------

#[derive(Clone, Copy, Default)]
pub struct Ram {
    pub total: u64,
    pub avail: u64,
}

impl Ram {
    pub fn read() -> Ram {
        unsafe {
            let mut m: MEMORYSTATUSEX = zeroed();
            m.dwLength = size_of::<MEMORYSTATUSEX>() as u32;
            GlobalMemoryStatusEx(&mut m);
            Ram { total: m.ullTotalPhys, avail: m.ullAvailPhys }
        }
    }
    pub fn used(&self) -> u64 {
        self.total.saturating_sub(self.avail)
    }
    pub fn percent(&self) -> f32 {
        if self.total == 0 {
            0.0
        } else {
            self.used() as f32 * 100.0 / self.total as f32
        }
    }
}

pub fn gb(b: u64) -> f64 {
    b as f64 / (1u64 << 30) as f64
}

// ---------- Procesos ----------

pub fn for_each_process(mut f: impl FnMut(u32, u32, String)) {
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap == INVALID_HANDLE_VALUE {
            return;
        }
        let mut e: PROCESSENTRY32W = zeroed();
        e.dwSize = size_of::<PROCESSENTRY32W>() as u32;
        let mut ok = Process32FirstW(snap, &mut e);
        while ok != 0 {
            f(e.th32ProcessID, e.th32ParentProcessID, from_wide(&e.szExeFile));
            ok = Process32NextW(snap, &mut e);
        }
        CloseHandle(snap);
    }
}

pub struct Program {
    pub name: String,
    pub bytes: u64,
    /// false en componentes de Windows: no se ofrece cerrarlos
    pub closable: bool,
}

/// Programas que más memoria usan, sumando todos sus procesos.
pub fn top_processes(n: usize) -> Vec<Program> {
    let mut map: HashMap<String, (u64, u32)> = HashMap::new();
    for_each_process(|pid, _, name| unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            return;
        }
        let mut c: PROCESS_MEMORY_COUNTERS = zeroed();
        if K32GetProcessMemoryInfo(h, &mut c, size_of::<PROCESS_MEMORY_COUNTERS>() as u32) != 0 {
            let e = map.entry(name).or_insert((0, pid));
            e.0 += c.WorkingSetSize as u64;
        }
        CloseHandle(h);
    });
    let mut v: Vec<_> = map.into_iter().collect();
    v.sort_by(|a, b| b.1 .0.cmp(&a.1 .0));
    v.truncate(n);
    v.into_iter()
        .map(|(name, (bytes, pid))| {
            let closable = crate::apps::closable(pid, &name);
            Program { name, bytes, closable }
        })
        .collect()
}
// ---------- Liberar RAM ----------

pub struct FreeResult {
    pub freed: u64,
    pub processes: u32,
    pub standby_purged: bool,
}

/// Recorta el working set de los procesos accesibles. Si la app corre como
/// administrador, además vacía la lista en espera (caché) del sistema.
pub fn free_ram() -> FreeResult {
    let before = Ram::read().avail;
    let mut processes = 0;
    for_each_process(|pid, _, _| unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SET_QUOTA, 0, pid);
        if !h.is_null() {
            if K32EmptyWorkingSet(h) != 0 {
                processes += 1;
            }
            CloseHandle(h);
        }
    });
    let standby_purged = purge_standby();
    std::thread::sleep(std::time::Duration::from_millis(800));
    FreeResult { freed: Ram::read().avail.saturating_sub(before), processes, standby_purged }
}

fn enable_privilege(name: &str) -> bool {
    unsafe {
        let mut token = std::ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_ADJUST_PRIVILEGES, &mut token) == 0 {
            return false;
        }
        let mut luid: LUID = zeroed();
        let mut ok = LookupPrivilegeValueW(std::ptr::null(), wide(name).as_ptr(), &mut luid) != 0;
        if ok {
            let tp = TOKEN_PRIVILEGES {
                PrivilegeCount: 1,
                Privileges: [LUID_AND_ATTRIBUTES { Luid: luid, Attributes: SE_PRIVILEGE_ENABLED }],
            };
            ok = AdjustTokenPrivileges(token, 0, &tp, 0, std::ptr::null_mut(), std::ptr::null_mut()) != 0
                && windows_sys::Win32::Foundation::GetLastError() == 0;
        }
        CloseHandle(token);
        ok
    }
}

pub unsafe fn dll_fn(dll: &str, name: &[u8]) -> Option<unsafe extern "system" fn() -> isize> {
    let h = LoadLibraryW(wide(dll).as_ptr());
    if h.is_null() {
        None
    } else {
        GetProcAddress(h, name.as_ptr())
    }
}

fn purge_standby() -> bool {
    if !enable_privilege("SeProfileSingleProcessPrivilege") {
        return false;
    }
    unsafe {
        let Some(f) = dll_fn("ntdll.dll", b"NtSetSystemInformation\0") else { return false };
        let f: unsafe extern "system" fn(i32, *mut c_void, u32) -> i32 = std::mem::transmute(f);
        // SystemMemoryListInformation = 80, MemoryPurgeStandbyList = 4
        let mut cmd: i32 = 4;
        f(80, &mut cmd as *mut _ as *mut c_void, 4) >= 0
    }
}

// ---------- GPU (misma fuente que el Administrador de tareas) ----------

#[repr(C)]
#[derive(Clone, Copy)]
struct AdapterInfo {
    handle: u32,
    luid: LUID,
    sources: u32,
    precise: i32,
}

#[repr(C)]
struct EnumAdapters2 {
    count: u32,
    adapters: *mut AdapterInfo,
}

#[repr(C)]
struct QueryInfo {
    handle: u32,
    kind: i32,
    data: *mut c_void,
    size: u32,
}

#[repr(C)]
struct PerfData {
    physical_index: u32,
    memory_frequency: u64,
    max_memory_frequency: u64,
    max_memory_frequency_oc: u64,
    memory_bandwidth: u64,
    pcie_bandwidth: u64,
    fan_rpm: u32,
    power: u32,
    temperature: u32, // décimas de °C
    power_state_override: u8,
}

pub struct Gpu {
    pub name: String,
    /// None si el driver no publica sensor (típico en gráficos integrados).
    pub temp: Option<f32>,
}

pub fn gpus() -> Vec<Gpu> {
    let mut out: Vec<Gpu> = Vec::new();
    unsafe {
        let (Some(e), Some(q), Some(c)) = (
            dll_fn("gdi32.dll", b"D3DKMTEnumAdapters2\0"),
            dll_fn("gdi32.dll", b"D3DKMTQueryAdapterInfo\0"),
            dll_fn("gdi32.dll", b"D3DKMTCloseAdapter\0"),
        ) else {
            return out;
        };
        let enumerate: unsafe extern "system" fn(*mut EnumAdapters2) -> i32 = std::mem::transmute(e);
        let query: unsafe extern "system" fn(*mut QueryInfo) -> i32 = std::mem::transmute(q);
        let close: unsafe extern "system" fn(*mut u32) -> i32 = std::mem::transmute(c);

        let mut list: [AdapterInfo; 16] = zeroed();
        let mut args = EnumAdapters2 { count: 16, adapters: list.as_mut_ptr() };
        if enumerate(&mut args) < 0 {
            return out;
        }
        for a in &list[..args.count as usize] {
            let mut handle = a.handle;
            // KMTQAITYPE_ADAPTERREGISTRYINFO = 8; el primer campo es el nombre
            let mut reg = [0u16; 260 * 4];
            let mut qi = QueryInfo { handle, kind: 8, data: reg.as_mut_ptr().cast(), size: size_of_val(&reg) as u32 };
            let name = if query(&mut qi) >= 0 { from_wide(&reg[..260]) } else { String::new() };
            // KMTQAITYPE_ADAPTERPERFDATA = 62
            let mut perf: PerfData = zeroed();
            let mut qi = QueryInfo { handle, kind: 62, data: (&mut perf as *mut PerfData).cast(), size: size_of::<PerfData>() as u32 };
            let temp = (query(&mut qi) >= 0 && perf.temperature > 0).then(|| perf.temperature as f32 / 10.0);
            close(&mut handle);

            let software = name.is_empty() || name.contains("Basic Render");
            if !software && !out.iter().any(|g| g.name == name) {
                out.push(Gpu { name, temp });
            }
        }
    }
    out
}
