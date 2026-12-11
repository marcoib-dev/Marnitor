//! Temperatura real de CPU Intel: lee los registros térmicos con el driver
//! PawnIO. Requiere PawnIO instalado y ejecutar como administrador.

use std::ffi::c_void;
use std::mem::{size_of, transmute, zeroed};

use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
use windows_sys::Win32::Security::{GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY};
use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

use crate::sys::wide;

const MODULE: &[u8] = include_bytes!("../assets/IntelMSR.bin");

type Open = unsafe extern "system" fn(*mut HANDLE) -> i32;
type Load = unsafe extern "system" fn(HANDLE, *const u8, usize) -> i32;
type Execute = unsafe extern "system" fn(HANDLE, *const u8, *const u64, usize, *mut u64, usize, *mut usize) -> i32;

fn library() -> Option<std::path::PathBuf> {
    let p = std::path::PathBuf::from(std::env::var_os("ProgramFiles")?).join("PawnIO\\PawnIOLib.dll");
    p.exists().then_some(p)
}

pub fn driver_installed() -> bool {
    library().is_some()
}

pub fn is_admin() -> bool {
    unsafe {
        let mut token = std::ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return false;
        }
        let mut e: TOKEN_ELEVATION = zeroed();
        let mut len = 0;
        let size = size_of::<TOKEN_ELEVATION>() as u32;
        let ok = GetTokenInformation(token, TokenElevation, (&mut e as *mut TOKEN_ELEVATION).cast::<c_void>(), size, &mut len);
        CloseHandle(token);
        ok != 0 && e.TokenIsElevated != 0
    }
}

/// Sensor abierto. El handle vive lo mismo que el programa.
pub struct CpuSensor {
    handle: HANDLE,
    execute: Execute,
    tj_max: u32,
}

impl CpuSensor {
    pub fn open() -> Option<CpuSensor> {
        // ruta completa: nunca cargar la DLL desde la carpeta del programa
        let path = wide(library()?.to_str()?);
        unsafe {
            let lib = LoadLibraryW(path.as_ptr());
            if lib.is_null() {
                return None;
            }
            let open: Open = transmute(GetProcAddress(lib, b"pawnio_open\0".as_ptr())?);
            let load: Load = transmute(GetProcAddress(lib, b"pawnio_load\0".as_ptr())?);
            let execute: Execute = transmute(GetProcAddress(lib, b"pawnio_execute\0".as_ptr())?);

            let mut handle: HANDLE = std::ptr::null_mut();
            // falla sin permisos de administrador o si la CPU no es Intel
            if open(&mut handle) < 0 || load(handle, MODULE.as_ptr(), MODULE.len()) < 0 {
                return None;
            }
            let mut s = CpuSensor { handle, execute, tj_max: 100 };
            // IA32_TEMPERATURE_TARGET: temperatura máxima en los bits 23:16
            if let Some(v) = s.msr(0x1A2) {
                let t = ((v >> 16) & 0xFF) as u32;
                if t > 0 {
                    s.tj_max = t;
                }
            }
            Some(s)
        }
    }

    fn msr(&self, register: u64) -> Option<u64> {
        let (mut out, mut written) = (0u64, 0usize);
        let r = unsafe {
            (self.execute)(self.handle, b"ioctl_read_msr\0".as_ptr(), &register, 1, &mut out, 1, &mut written)
        };
        (r >= 0 && written == 1).then_some(out)
    }

    /// Temperatura del encapsulado en °C.
    pub fn read(&self) -> Option<u32> {
        // IA32_PACKAGE_THERM_STATUS: grados que faltan para el máximo, bits 22:16
        let below = ((self.msr(0x1B1)? >> 16) & 0x7F) as u32;
        self.tj_max.checked_sub(below)
    }
}

#[cfg(test)]
mod tests {
    /// Diagnóstico manual (como administrador): cargo test --release -- --ignored --nocapture
    #[test]
    #[ignore]
    fn lectura_real() {
        let s = super::CpuSensor::open().expect("no se pudo abrir el sensor");
        println!("maximo {} C, reposo {:?} C", s.tj_max, s.read());
        let end = std::time::Instant::now() + std::time::Duration::from_secs(8);
        let load: Vec<_> = (0..8)
            .map(|_| std::thread::spawn(move || {
                let mut x = 1u64;
                while std::time::Instant::now() < end {
                    x = std::hint::black_box(x.wrapping_mul(31).wrapping_add(1));
                }
            }))
            .collect();
        std::thread::sleep(std::time::Duration::from_secs(7));
        println!("con carga {:?} C", s.read());
        load.into_iter().for_each(|t| t.join().unwrap());
    }

    /// Diagnóstico manual (como administrador): anota temperatura y uso de CPU
    /// cada 5 s durante una hora en %LOCALAPPDATA%\Temp\marnitor_temp.csv.
    #[test]
    #[ignore]
    fn registro() {
        use std::io::Write;
        let s = super::CpuSensor::open().expect("no se pudo abrir el sensor");
        let path = std::path::PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap()).join("Temp\\marnitor_temp.csv");
        let mut f = std::fs::File::create(path).unwrap();
        let mut cpu = crate::sys::CpuMeter::default();
        cpu.sample();
        let start = std::time::Instant::now();
        writeln!(f, "segundos,temperatura,cpu").unwrap();
        while start.elapsed().as_secs() < 3600 {
            std::thread::sleep(std::time::Duration::from_secs(5));
            let t = s.read().map_or(String::new(), |t| t.to_string());
            writeln!(f, "{},{t},{:.0}", start.elapsed().as_secs(), cpu.sample()).unwrap();
            f.flush().unwrap();
        }
    }
}
