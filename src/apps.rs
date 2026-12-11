//! Cerrar programas y administrar los que arrancan con Windows.

use std::mem::size_of;
use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::{CloseHandle, FILETIME, HWND, LPARAM, WAIT_TIMEOUT};
use windows_sys::Win32::System::Registry::*;
use windows_sys::Win32::System::RemoteDesktop::ProcessIdToSessionId;
use windows_sys::Win32::System::SystemInformation::GetSystemTimeAsFileTime;
use windows_sys::Win32::System::Threading::*;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetWindowThreadProcessId, IsWindowVisible, PostMessageW, WM_CLOSE,
};

use crate::sys::{for_each_process, from_wide, wide};

// ---------- Cerrar programas ----------

// Componentes de Windows que viven fuera de la carpeta de Windows
const PROTECTED: &[&str] = &["tabtip.exe", "msmpeng.exe", "securityhealthservice.exe", "ctfmon.exe", "msedgewebview2.exe"];

/// Solo programas del usuario: de su sesión, fuera de la carpeta de Windows y
/// distintos de Marnitor. Ante la duda (no se puede consultar) no se cierra.
pub fn closable(pid: u32, name: &str) -> bool {
    user_path(pid, name).is_some()
}

/// Ruta (en minúsculas) del ejecutable, solo si se permite cerrarlo.
fn user_path(pid: u32, name: &str) -> Option<String> {
    if pid == std::process::id() || PROTECTED.iter().any(|p| name.eq_ignore_ascii_case(p)) {
        return None;
    }
    unsafe {
        let (mut theirs, mut ours) = (0, 0);
        if ProcessIdToSessionId(pid, &mut theirs) == 0
            || ProcessIdToSessionId(std::process::id(), &mut ours) == 0
            || theirs != ours
        {
            return None;
        }
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            return None;
        }
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(h, 0, buf.as_mut_ptr(), &mut len) != 0;
        CloseHandle(h);
        let windows = std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".into()).to_lowercase();
        let path = from_wide(&buf).to_lowercase();
        (ok && !path.starts_with(&format!("{windows}\\"))).then_some(path)
    }
}

/// Una aplicación completa: sus procesos, con los principales primero.
pub struct Target {
    /// ejecutable principal (puede ser distinto del que se ve en la lista)
    pub main: String,
    pub pids: Vec<u32>,
}

/// Busca los procesos llamados `name` y sube hasta el programa que los abrió,
/// siempre que esté en la misma carpeta o en una superior. Así, cerrar
/// steamwebhelper.exe cierra Steam, que si no lo volvería a abrir.
pub fn app_of(name: &str) -> Target {
    struct P {
        pid: u32,
        parent: u32,
        name: String,
        path: String,
    }
    let mut all = Vec::new();
    for_each_process(|pid, parent, name| {
        if let Some(path) = user_path(pid, &name) {
            all.push(P { pid, parent, name, path });
        }
    });
    let dir = |p: &str| p[..p.rfind('\\').map_or(0, |i| i + 1)].to_string();
    // los juegos que abre Steam no son parte de Steam
    let game = |p: &str| p.contains("\\steamapps\\");

    let mut roots: Vec<usize> = Vec::new();
    for (mut i, p) in all.iter().enumerate() {
        if !p.name.eq_ignore_ascii_case(name) {
            continue;
        }
        // el límite evita ciclos si Windows reutilizó un id
        for _ in 0..16 {
            let cur = &all[i];
            let up = all.iter().position(|q| q.pid == cur.parent && !game(&cur.path) && cur.path.starts_with(&dir(&q.path)));
            match up {
                Some(u) => i = u,
                None => break,
            }
        }
        if !roots.contains(&i) {
            roots.push(i);
        }
    }

    let mut members = roots.clone();
    let mut next = 0;
    while next < members.len() {
        let parent = all[members[next]].pid;
        let base = dir(&all[members[next]].path);
        for (i, p) in all.iter().enumerate() {
            let ours = p.name.eq_ignore_ascii_case(name) || (p.path.starts_with(&base) && !game(&p.path));
            if p.parent == parent && ours && !members.contains(&i) {
                members.push(i);
            }
        }
        next += 1;
    }
    // hermanos sueltos del mismo nombre (su padre ya no existe)
    for (i, p) in all.iter().enumerate() {
        if p.name.eq_ignore_ascii_case(name) && !members.contains(&i) {
            members.push(i);
        }
    }
    Target {
        main: roots.first().map_or_else(|| name.to_string(), |&i| all[i].name.clone()),
        pids: members.iter().map(|&i| all[i].pid).collect(),
    }
}
unsafe extern "system" fn close_window(hwnd: HWND, data: LPARAM) -> i32 {
    let pids = &*(data as *const Vec<u32>);
    let mut pid = 0;
    GetWindowThreadProcessId(hwnd, &mut pid);
    if pids.contains(&pid) && IsWindowVisible(hwnd) != 0 {
        PostMessageW(hwnd, WM_CLOSE, 0, 0);
    }
    1
}

fn alive(pid: u32) -> bool {
    unsafe {
        let h = OpenProcess(PROCESS_SYNCHRONIZE, 0, pid);
        if h.is_null() {
            return false;
        }
        let r = WaitForSingleObject(h, 0) == WAIT_TIMEOUT;
        CloseHandle(h);
        r
    }
}

unsafe extern "system" fn find_window(hwnd: HWND, data: LPARAM) -> i32 {
    let (pids, found) = &mut *(data as *mut (&[u32], bool));
    let mut pid = 0;
    GetWindowThreadProcessId(hwnd, &mut pid);
    if pids.contains(&pid) && IsWindowVisible(hwnd) != 0 {
        *found = true;
    }
    1
}

fn has_window(pids: &[u32]) -> bool {
    let mut data = (pids, false);
    unsafe { EnumWindows(Some(find_window), &mut data as *mut (&[u32], bool) as LPARAM) };
    data.1
}

fn pause(ms: u64) {
    std::thread::sleep(std::time::Duration::from_millis(ms));
}

pub enum Outcome {
    Closed,
    /// quedan ventanas abiertas (por ejemplo, "¿guardar cambios?")
    Waiting,
    /// procesos que no se pudieron terminar
    Failed(usize),
}

/// Pide el cierre como si se pulsara la X (permite guardar). Si después solo
/// queda funcionando en segundo plano, lo termina.
pub fn close(name: &str) -> Outcome {
    let mut pids = app_of(name).pids;
    unsafe { EnumWindows(Some(close_window), &pids as *const Vec<u32> as LPARAM) };
    for _ in 0..15 {
        pause(200);
        pids.retain(|&p| alive(p));
        if pids.is_empty() {
            break;
        }
    }
    if !pids.is_empty() && has_window(&pids) {
        return Outcome::Waiting;
    }
    force_close(name)
}

/// Cierre forzado de toda la aplicación, verificando que no se vuelva a abrir.
pub fn force_close(name: &str) -> Outcome {
    let mut left = 0;
    for _ in 0..3 {
        // se vuelve a enumerar: un id viejo podría pertenecer ya a otro programa
        let pids = app_of(name).pids;
        if pids.is_empty() {
            return Outcome::Closed;
        }
        for &pid in &pids {
            unsafe {
                let h = OpenProcess(PROCESS_TERMINATE | PROCESS_SYNCHRONIZE, 0, pid);
                if !h.is_null() {
                    if TerminateProcess(h, 1) != 0 {
                        // terminar es asíncrono: se espera a que desaparezca
                        WaitForSingleObject(h, 2000);
                    }
                    CloseHandle(h);
                }
            }
        }
        // margen para que un vigilante lo reabra y poder detectarlo
        pause(700);
        left = app_of(name).pids.len();
        if left == 0 {
            return Outcome::Closed;
        }
    }
    Outcome::Failed(left)
}
// ---------- Programas de inicio ----------
// Se usa el mismo interruptor que el Administrador de tareas (StartupApproved):
// no se borra nada y todo se puede volver a activar.

const RUN: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
const RUN32: &str = "Software\\WOW6432Node\\Microsoft\\Windows\\CurrentVersion\\Run";
const APPROVED: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\StartupApproved\\";

pub struct Startup {
    pub name: String,
    pub enabled: bool,
    /// true: afecta a todos los usuarios y exige administrador
    pub machine: bool,
    approved: &'static str,
}

fn root(machine: bool) -> HKEY {
    if machine {
        HKEY_LOCAL_MACHINE
    } else {
        HKEY_CURRENT_USER
    }
}

fn value_names(machine: bool, path: &str) -> Vec<String> {
    let mut out = Vec::new();
    unsafe {
        let mut key: HKEY = null_mut();
        if RegOpenKeyExW(root(machine), wide(path).as_ptr(), 0, KEY_READ, &mut key) != 0 {
            return out;
        }
        for i in 0.. {
            let mut name = [0u16; 512];
            let mut len = name.len() as u32;
            if RegEnumValueW(key, i, name.as_mut_ptr(), &mut len, null(), null_mut(), null_mut(), null_mut()) != 0 {
                break;
            }
            if len > 0 {
                out.push(from_wide(&name));
            }
        }
        RegCloseKey(key);
    }
    out
}

fn is_enabled(machine: bool, approved: &str, name: &str) -> bool {
    let mut data = [0u8; 12];
    let mut size = data.len() as u32;
    let r = unsafe {
        RegGetValueW(
            root(machine),
            wide(&format!("{APPROVED}{approved}")).as_ptr(),
            wide(name).as_ptr(),
            RRF_RT_REG_BINARY,
            null_mut(),
            data.as_mut_ptr().cast(),
            &mut size,
        )
    };
    // sin entrada = activado; primer byte impar = desactivado
    r != 0 || data[0] & 1 == 0
}

pub fn startup_list() -> Vec<Startup> {
    let mut out = Vec::new();
    let mut add = |machine, approved: &'static str, name: String| {
        let enabled = is_enabled(machine, approved, &name);
        out.push(Startup { name, enabled, machine, approved });
    };
    for (machine, path, approved) in [(false, RUN, "Run"), (true, RUN, "Run"), (true, RUN32, "Run32")] {
        for name in value_names(machine, path) {
            add(machine, approved, name);
        }
    }
    for (machine, var) in [(false, "APPDATA"), (true, "ProgramData")] {
        let Some(base) = std::env::var_os(var) else { continue };
        let dir = std::path::Path::new(&base).join("Microsoft\\Windows\\Start Menu\\Programs\\Startup");
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if !name.eq_ignore_ascii_case("desktop.ini") {
                add(machine, "StartupFolder", name);
            }
        }
    }
    out
}

pub fn set_startup(item: &Startup, enabled: bool) -> bool {
    let mut data = [0u8; 12];
    data[0] = if enabled { 2 } else { 3 };
    if !enabled {
        // fecha de desactivación, como la guarda Windows
        let mut t = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
        unsafe { GetSystemTimeAsFileTime(&mut t) };
        data[4..8].copy_from_slice(&t.dwLowDateTime.to_le_bytes());
        data[8..12].copy_from_slice(&t.dwHighDateTime.to_le_bytes());
    }
    unsafe {
        RegSetKeyValueW(
            root(item.machine),
            wide(&format!("{APPROVED}{}", item.approved)).as_ptr(),
            wide(&item.name).as_ptr(),
            REG_BINARY,
            data.as_ptr().cast(),
            size_of::<[u8; 12]>() as u32,
        ) == 0
    }
}

// ---------- Arranque de Marnitor ----------

const OWN: &str = "Marnitor";

fn own_entry(enabled: bool) -> Startup {
    Startup { name: OWN.into(), enabled, machine: false, approved: "Run" }
}

pub fn autostart_enabled() -> bool {
    value_names(false, RUN).iter().any(|n| n == OWN) && is_enabled(false, "Run", OWN)
}

/// Al activarlo se guarda la ruta actual del programa, que arranca oculto.
pub fn set_autostart(enabled: bool) -> bool {
    if enabled {
        let Ok(exe) = std::env::current_exe() else { return false };
        let command = wide(&format!("\"{}\" --oculto", exe.display()));
        let r = unsafe {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                wide(RUN).as_ptr(),
                wide(OWN).as_ptr(),
                REG_SZ,
                command.as_ptr().cast(),
                (command.len() * 2) as u32,
            )
        };
        if r != 0 {
            return false;
        }
    }
    set_startup(&own_entry(enabled), enabled)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::windows::process::CommandExt;

    /// Usa una entrada inventada y la borra: no toca programas reales.
    #[test]
    fn activar_y_desactivar() {
        let item = Startup { name: "MarnitorPrueba".into(), enabled: true, machine: false, approved: "Run" };
        assert!(set_startup(&item, false));
        assert!(!is_enabled(false, "Run", &item.name));
        assert!(set_startup(&item, true));
        assert!(is_enabled(false, "Run", &item.name));
        let path = wide(&format!("{APPROVED}Run"));
        assert_eq!(unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, path.as_ptr(), wide(&item.name).as_ptr()) }, 0);
    }

    #[test]
    fn protege_a_windows_y_a_si_mismo() {
        assert!(!closable(std::process::id(), "marnitor.exe"));
        for_each_process(|pid, _, name| {
            if ["explorer.exe", "svchost.exe", "csrss.exe", "lsass.exe", "dwm.exe"].contains(&name.as_str()) {
                assert!(!closable(pid, &name), "{name} no debe poder cerrarse");
            }
        });
    }

    #[test]
    fn cierra_un_programa_propio() {
        let dir = std::env::temp_dir().join("marnitor_prueba");
        std::fs::create_dir_all(&dir).unwrap();
        let exe = dir.join("marnitor_victima.exe");
        std::fs::copy(r"C:\Windows\System32\PING.EXE", &exe).unwrap();
        let mut child = std::process::Command::new(&exe)
            .args(["-n", "60", "127.0.0.1"])
            // consola propia y oculta: no comparte ventana con las pruebas
            .creation_flags(0x0800_0000)
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        std::thread::sleep(std::time::Duration::from_millis(500));
        assert_eq!(app_of("marnitor_victima.exe").pids, vec![child.id()]);
        assert!(matches!(close("marnitor_victima.exe"), Outcome::Closed));
        assert!(!child.wait().unwrap().success());
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Imita a Steam: un programa principal que reabre a su ayudante.
    #[test]
    fn cierra_tambien_al_que_lo_reabre() {
        let dir = std::env::temp_dir().join("marnitor_arbol");
        std::fs::create_dir_all(dir.join("bin")).unwrap();
        let (main, helper) = (dir.join("marnitor_padre.exe"), dir.join("bin\\marnitor_hijo.exe"));
        std::fs::copy(r"C:\Windows\System32\cmd.exe", &main).unwrap();
        std::fs::copy(r"C:\Windows\System32\PING.EXE", &helper).unwrap();
        let script = dir.join("bucle.bat");
        std::fs::write(&script, "@for /l %%i in (1,1,20) do @\"%~dp0bin\\marnitor_hijo.exe\" -n 3 127.0.0.1 >nul\r\n").unwrap();
        let mut child = std::process::Command::new(&main).arg("/c").arg(&script).spawn().unwrap();
        pause(800);

        let app = app_of("marnitor_hijo.exe");
        assert_eq!(app.main, "marnitor_padre.exe");
        assert_eq!(app.pids.first(), Some(&child.id()));
        assert!(matches!(force_close("marnitor_hijo.exe"), Outcome::Closed));
        pause(500);
        assert!(app_of("marnitor_hijo.exe").pids.is_empty());
        child.wait().unwrap();
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Diagnóstico de solo lectura sobre Steam, si está abierto.
    #[test]
    #[ignore]
    fn arbol_de_steam() {
        let t = app_of("steamwebhelper.exe");
        println!("principal={} procesos={}", t.main, t.pids.len());
    }

    /// Diagnóstico: cargo test --release -- --ignored --nocapture lista
    #[test]
    #[ignore]
    fn lista_de_inicio() {
        for s in startup_list() {
            println!("{} | activado={} | equipo={}", s.name, s.enabled, s.machine);
        }
    }
}
