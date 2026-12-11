//! Batería, disco y limpieza de temporales.

use std::ffi::c_void;
use std::mem::{size_of, transmute, zeroed};
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use std::time::{Duration, SystemTime};

use windows_sys::core::GUID;
use windows_sys::Win32::Foundation::{CloseHandle, GENERIC_READ, GENERIC_WRITE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::Storage::FileSystem::*;
use windows_sys::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
use windows_sys::Win32::System::IO::DeviceIoControl;
use windows_sys::Win32::UI::Shell::{SHEmptyRecycleBinW, SHQueryRecycleBinW};

use crate::sys::{dll_fn, wide};

// ---------- Batería ----------

#[derive(Clone, Copy)]
pub struct Battery {
    pub percent: u8,
    pub plugged: bool,
    pub seconds_left: Option<u32>,
}

pub fn battery() -> Option<Battery> {
    let mut s: SYSTEM_POWER_STATUS = unsafe { zeroed() };
    // bit 128: no hay batería
    if unsafe { GetSystemPowerStatus(&mut s) } == 0 || s.BatteryFlag & 128 != 0 || s.BatteryLifePercent > 100 {
        return None;
    }
    Some(Battery {
        percent: s.BatteryLifePercent,
        plugged: s.ACLineStatus == 1,
        seconds_left: (s.BatteryLifeTime != u32::MAX).then_some(s.BatteryLifeTime),
    })
}

#[repr(C)]
struct InterfaceData {
    size: u32,
    class: GUID,
    flags: u32,
    reserved: usize,
}

#[repr(C)]
struct Query {
    tag: u32,
    level: i32,
    at_rate: u32,
}

#[repr(C)]
struct Info {
    capabilities: u32,
    technology: u8,
    reserved: [u8; 3],
    chemistry: [u8; 4],
    designed: u32,
    full: u32,
    alert1: u32,
    alert2: u32,
    critical_bias: u32,
    cycles: u32,
}

/// Porcentaje de capacidad perdida respecto de nueva y ciclos de carga.
pub fn battery_wear() -> Option<(u32, u32)> {
    type GetDevs = unsafe extern "system" fn(*const GUID, *const u16, *mut c_void, u32) -> isize;
    type Enum = unsafe extern "system" fn(isize, *mut c_void, *const GUID, u32, *mut InterfaceData) -> i32;
    type Detail = unsafe extern "system" fn(isize, *const InterfaceData, *mut u32, u32, *mut u32, *mut c_void) -> i32;
    type Destroy = unsafe extern "system" fn(isize) -> i32;
    const BATTERY: GUID = GUID::from_u128(0x72631e54_78a4_11d0_bcf7_00aa00b7b32a);

    unsafe {
        let get: GetDevs = transmute(dll_fn("setupapi.dll", b"SetupDiGetClassDevsW\0")?);
        let next: Enum = transmute(dll_fn("setupapi.dll", b"SetupDiEnumDeviceInterfaces\0")?);
        let detail: Detail = transmute(dll_fn("setupapi.dll", b"SetupDiGetDeviceInterfaceDetailW\0")?);
        let destroy: Destroy = transmute(dll_fn("setupapi.dll", b"SetupDiDestroyDeviceInfoList\0")?);

        // DIGCF_PRESENT | DIGCF_DEVICEINTERFACE
        let set = get(&BATTERY, null(), null_mut(), 0x12);
        if set == -1 {
            return None;
        }
        let mut result = None;
        let mut iface: InterfaceData = zeroed();
        iface.size = size_of::<InterfaceData>() as u32;
        if next(set, null_mut(), &BATTERY, 0, &mut iface) != 0 {
            // cbSize (8 en 64 bits) seguido de la ruta en UTF-16
            let mut buf = [0u32; 256];
            buf[0] = 8;
            if detail(set, &iface, buf.as_mut_ptr(), size_of_val(&buf) as u32, null_mut(), null_mut()) != 0 {
                let path = buf.as_ptr().add(1).cast::<u16>();
                result = query_wear(path);
            }
        }
        destroy(set);
        result
    }
}

unsafe fn query_wear(path: *const u16) -> Option<(u32, u32)> {
    let h = CreateFileW(path, GENERIC_READ | GENERIC_WRITE, FILE_SHARE_READ | FILE_SHARE_WRITE, null(), OPEN_EXISTING, 0, null_mut());
    if h == INVALID_HANDLE_VALUE {
        return None;
    }
    let (wait, mut tag, mut len) = (0u32, 0u32, 0u32);
    // IOCTL_BATTERY_QUERY_TAG y IOCTL_BATTERY_QUERY_INFORMATION
    let mut info: Info = zeroed();
    let ok = DeviceIoControl(h, 0x294040, (&wait as *const u32).cast(), 4, (&mut tag as *mut u32).cast(), 4, &mut len, null_mut()) != 0 && {
        let q = Query { tag, level: 0, at_rate: 0 };
        DeviceIoControl(
            h, 0x294044,
            (&q as *const Query).cast(), size_of::<Query>() as u32,
            (&mut info as *mut Info).cast(), size_of::<Info>() as u32,
            &mut len, null_mut(),
        ) != 0
    };
    CloseHandle(h);
    if !ok || info.designed == 0 || info.full == 0 {
        return None;
    }
    let health = (info.full as u64 * 100 / info.designed as u64).min(100) as u32;
    Some((100 - health, info.cycles))
}

// ---------- Disco ----------

/// (libre, total) en bytes del disco del sistema.
pub fn disk() -> (u64, u64) {
    let root = format!("{}\\", std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into()));
    let (mut free, mut total) = (0, 0);
    unsafe { GetDiskFreeSpaceExW(wide(&root).as_ptr(), &mut free, &mut total, null_mut()) };
    (free, total)
}

pub struct Drive {
    /// "C:"
    pub name: String,
    pub free: u64,
    pub total: u64,
}

/// Discos fijos de la PC (sin pendrives ni unidades de red).
pub fn drives() -> Vec<Drive> {
    let mask = unsafe { GetLogicalDrives() };
    (0..26u8)
        .filter(|i| mask & (1 << i) != 0)
        .filter_map(|i| {
            let name = format!("{}:", (b'A' + i) as char);
            let root = wide(&format!("{name}\\"));
            let (mut free, mut total) = (0, 0);
            let ok = unsafe {
                GetDriveTypeW(root.as_ptr()) == 3 /* DRIVE_FIXED */
                    && GetDiskFreeSpaceExW(root.as_ptr(), &mut free, &mut total, null_mut()) != 0
            };
            (ok && total > 0).then_some(Drive { name, free, total })
        })
        .collect()
}

// ---------- Almacenamiento ----------

/// Carpetas que Marnitor sabe limpiar.
#[derive(Clone, Copy, PartialEq)]
pub enum Folder {
    /// temporales del usuario
    Temp,
    /// temporales de Windows; solo como administrador
    WindowsTemp,
}

impl Folder {
    pub fn path(self) -> Option<PathBuf> {
        match self {
            Folder::Temp => temp_dir(),
            Folder::WindowsTemp => {
                let p = PathBuf::from(std::env::var_os("SystemRoot")?).join("Temp");
                p.is_dir().then_some(p)
            }
        }
    }
}

/// Carpeta de temporales del usuario. Se arma desde LOCALAPPDATA para que una
/// variable TEMP mal configurada nunca apunte a otra parte.
pub fn temp_dir() -> Option<PathBuf> {
    let p = PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("Temp");
    p.is_dir().then_some(p)
}

pub fn downloads_dir() -> Option<PathBuf> {
    let p = PathBuf::from(std::env::var_os("USERPROFILE")?).join("Downloads");
    p.is_dir().then_some(p)
}

#[repr(C)]
struct RecycleInfo {
    size: u32,
    bytes: i64,
    items: i64,
}

/// (elementos, bytes) en la papelera de todos los discos.
pub fn recycle_bin() -> Option<(u64, u64)> {
    let mut info = RecycleInfo { size: size_of::<RecycleInfo>() as u32, bytes: 0, items: 0 };
    let hr = unsafe { SHQueryRecycleBinW(null(), (&mut info as *mut RecycleInfo).cast()) };
    (hr == 0).then_some((info.items.max(0) as u64, info.bytes.max(0) as u64))
}

/// Vacía la papelera sin ventanas ni sonido (la confirmación la pide Marnitor).
pub fn empty_recycle_bin() -> bool {
    // SHERB_NOCONFIRMATION | SHERB_NOPROGRESSUI | SHERB_NOSOUND
    unsafe { SHEmptyRecycleBinW(null_mut(), null(), 1 | 2 | 4) == 0 }
}

/// Lo que muestra la sección Almacenamiento. Se calcula en otro hilo.
pub struct Storage {
    pub drives: Vec<Drive>,
    /// (archivos viejos, bytes) que se pueden borrar
    pub temp: (u32, u64),
    /// None sin permisos de administrador
    pub windows_temp: Option<(u32, u64)>,
    pub bin: Option<(u64, u64)>,
    pub downloads: Option<u64>,
}

pub fn storage(admin: bool) -> Storage {
    let scan = |f: Folder| f.path().map_or((0, 0), |d| clean(&d, false));
    Storage {
        drives: drives(),
        temp: scan(Folder::Temp),
        windows_temp: admin.then(|| scan(Folder::WindowsTemp)),
        bin: recycle_bin(),
        downloads: downloads_dir().map(|d| folder_size(&d)),
    }
}

/// Archivos que están solo en la nube (OneDrive): no ocupan disco.
const CLOUD_ONLY: u32 = 0x1000 /* OFFLINE */ | 0x400000 /* RECALL_ON_DATA_ACCESS */;

/// Lo que ocupa en disco una entrada: si es carpeta, todo su contenido.
fn entry_size(m: &std::fs::Metadata, path: &Path) -> u64 {
    let attrs = m.file_attributes();
    if attrs & REPARSE_POINT != 0 && attrs & CLOUD_ONLY == 0 {
        // enlace o acceso a otra carpeta: no se sigue
        0
    } else if m.is_dir() {
        folder_size(path)
    } else if attrs & CLOUD_ONLY != 0 {
        0
    } else {
        m.len()
    }
}

/// Tamaño total de una carpeta, sin seguir enlaces.
pub fn folder_size(dir: &Path) -> u64 {
    std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| Some(entry_size(&e.metadata().ok()?, &e.path())))
        .sum()
}

/// Carpeta personal del usuario: el punto de partida de "Carpetas grandes".
pub fn home_dir() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("USERPROFILE")?))
}

pub struct Entry {
    pub name: String,
    pub bytes: u64,
    pub dir: bool,
}

/// Lo que hay dentro de `dir`, de lo que más ocupa a lo que menos (hasta 200).
pub fn folder_children(dir: &Path) -> Vec<Entry> {
    let mut v: Vec<Entry> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let m = e.metadata().ok()?;
            let link = m.file_attributes() & REPARSE_POINT != 0 && m.file_attributes() & CLOUD_ONLY == 0;
            Some(Entry {
                name: e.file_name().to_string_lossy().into_owned(),
                bytes: entry_size(&m, &e.path()),
                dir: m.is_dir() && !link,
            })
        })
        .filter(|e| e.bytes > 0)
        .collect();
    v.sort_by(|a, b| b.bytes.cmp(&a.bytes));
    v.truncate(200);
    v
}

// ---------- Temporales ----------

const REPARSE_POINT: u32 = 0x400;

/// Recorre `dir` y cuenta (o borra) archivos sin cambios hace más de un día.
/// Devuelve (cantidad, bytes). Nunca atraviesa enlaces ni accesos a otras carpetas.
pub fn clean(dir: &Path, delete: bool) -> (u32, u64) {
    let limit = SystemTime::now() - Duration::from_secs(24 * 3600);
    let (mut count, mut bytes) = (0, 0);
    walk(dir, delete, limit, &mut count, &mut bytes);
    (count, bytes)
}

fn walk(dir: &Path, delete: bool, limit: SystemTime, count: &mut u32, bytes: &mut u64) {
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let Ok(m) = entry.metadata() else { continue };
        if m.file_attributes() & REPARSE_POINT != 0 {
            continue;
        }
        let path = entry.path();
        let old = |t: std::io::Result<SystemTime>| t.is_ok_and(|t| t < limit);
        if m.is_dir() {
            walk(&path, delete, limit, count, bytes);
            if delete && old(m.modified()) {
                // solo se borra si quedó vacía
                let _ = std::fs::remove_dir(&path);
            }
        } else if old(m.modified()) && old(m.created()) && (!delete || std::fs::remove_file(&path).is_ok()) {
            *count += 1;
            *bytes += m.len();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::windows::fs::FileTimesExt;

    fn age(p: &Path) {
        let t = SystemTime::now() - Duration::from_secs(72 * 3600);
        let f = std::fs::File::options().write(true).open(p).unwrap();
        f.set_times(std::fs::FileTimes::new().set_modified(t).set_created(t)).unwrap();
    }

    #[test]
    fn borra_solo_lo_viejo_y_no_sigue_enlaces() {
        let base = std::env::temp_dir().join(format!("marnitor_limpieza_{}", std::process::id()));
        let (inside, outside) = (base.join("temp"), base.join("afuera"));
        std::fs::create_dir_all(inside.join("sub")).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        for p in [inside.join("viejo"), inside.join("sub\\viejo"), inside.join("nuevo"), outside.join("ajeno")] {
            std::fs::write(&p, b"12345").unwrap();
        }
        for p in [inside.join("viejo"), inside.join("sub\\viejo"), outside.join("ajeno")] {
            age(&p);
        }
        let link = inside.join("acceso");
        let made = std::process::Command::new("cmd")
            .args(["/c", "mklink", "/J"])
            .args([&link, &outside])
            .output()
            .unwrap();
        assert!(made.status.success());

        assert_eq!(clean(&inside, false), (2, 10));
        assert!(inside.join("viejo").exists());
        assert_eq!(clean(&inside, true), (2, 10));
        assert!(!inside.join("viejo").exists());
        assert!(inside.join("nuevo").exists());
        assert!(outside.join("ajeno").exists());

        std::fs::remove_dir(&link).unwrap();
        std::fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn tamano_de_carpeta_sin_seguir_enlaces() {
        let base = std::env::temp_dir().join(format!("marnitor_tamano_{}", std::process::id()));
        std::fs::create_dir_all(base.join("sub")).unwrap();
        std::fs::write(base.join("a"), b"123").unwrap();
        std::fs::write(base.join("sub\\b"), b"4567").unwrap();
        assert_eq!(folder_size(&base), 7);
        std::fs::remove_dir_all(base).unwrap();
    }

    /// Diagnóstico: cargo test --release -- --ignored --nocapture almacenamiento
    #[test]
    #[ignore]
    fn almacenamiento_real() {
        let s = storage(false);
        for d in &s.drives {
            println!("{}: {} libres de {}", d.name, d.free, d.total);
        }
        println!("temporales: {:?}", s.temp);
        println!("papelera: {:?}", s.bin);
        println!("descargas: {:?}", s.downloads);
        let mut meter = crate::sys::ProcMeter::default();
        meter.sample();
        std::thread::sleep(Duration::from_secs(2));
        let mut all = meter.sample();
        all.sort_by(|a, b| b.cpu.total_cmp(&a.cpu));
        for p in all.iter().take(5) {
            println!("cpu {:>5.1}%  {}", p.cpu, p.name);
        }
    }

    /// Diagnóstico: cargo test --release -- --ignored --nocapture bateria
    #[test]
    #[ignore]
    fn bateria_real() {
        println!("desgaste/ciclos: {:?}", battery_wear());
        println!("carga: {:?}", battery().map(|b| (b.percent, b.plugged, b.seconds_left)));
    }
}
