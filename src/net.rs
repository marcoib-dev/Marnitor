//! Red: velocidad de bajada y subida, y programas conectados a internet.
//! iphlpapi.dll se carga recién al usarla.

use std::collections::HashMap;
use std::mem::transmute;
use std::time::Instant;

use windows_sys::Win32::NetworkManagement::IpHelper::{
    MIB_IF_TABLE2, MIB_TCP6TABLE_OWNER_PID, MIB_TCPTABLE_OWNER_PID,
};

use crate::sys::{dll_fn, for_each_process};

/// Bytes por segundo desde la medición anterior y totales desde que se conectó.
#[derive(Clone, Copy, Default)]
pub struct Rate {
    pub down: f64,
    pub up: f64,
    pub total_down: u64,
    pub total_up: u64,
}

#[derive(Default)]
pub struct NetMeter {
    prev: Option<(u64, u64, Instant)>,
}

impl NetMeter {
    /// None la primera vez o si la medición anterior es vieja.
    pub fn sample(&mut self) -> Option<Rate> {
        let (down, up) = totals()?;
        let now = Instant::now();
        let prev = self.prev.replace((down, up, now));
        let (d0, u0, t0) = prev?;
        let secs = (now - t0).as_secs_f64();
        if secs > 12.0 || secs <= 0.0 {
            return None;
        }
        Some(Rate {
            down: down.saturating_sub(d0) as f64 / secs,
            up: up.saturating_sub(u0) as f64 / secs,
            total_down: down,
            total_up: up,
        })
    }
}

/// Bytes recibidos y enviados por las placas de red físicas que están conectadas.
fn totals() -> Option<(u64, u64)> {
    unsafe {
        let get: unsafe extern "system" fn(*mut *mut MIB_IF_TABLE2) -> u32 = transmute(dll_fn("iphlpapi.dll", b"GetIfTable2\0")?);
        let free: unsafe extern "system" fn(*const std::ffi::c_void) = transmute(dll_fn("iphlpapi.dll", b"FreeMibTable\0")?);
        let mut table = std::ptr::null_mut();
        if get(&mut table) != 0 {
            return None;
        }
        let rows = std::slice::from_raw_parts((*table).Table.as_ptr(), (*table).NumEntries as usize);
        let (mut down, mut up) = (0, 0);
        for r in rows {
            let flags = r.InterfaceAndOperStatusFlags._bitfield;
            // bit 0: placa física; bit 1: filtro (duplica el tráfico de la placa)
            let hardware = flags & 1 != 0 && flags & 2 == 0;
            // OperStatus 1 = conectada; Type 24 = loopback
            if hardware && r.OperStatus == 1 && r.Type != 24 {
                down += r.InOctets;
                up += r.OutOctets;
            }
        }
        free(table.cast());
        Some((down, up))
    }
}

/// Programas con conexiones abiertas a otros equipos, de más a menos conexiones.
pub fn connected_programs() -> Vec<(String, u32)> {
    let mut per_pid: HashMap<u32, u32> = HashMap::new();
    unsafe {
        type GetTable = unsafe extern "system" fn(*mut std::ffi::c_void, *mut u32, i32, u32, i32, u32) -> u32;
        let Some(f) = dll_fn("iphlpapi.dll", b"GetExtendedTcpTable\0") else { return Vec::new() };
        let get: GetTable = transmute(f);
        // AF_INET = 2, AF_INET6 = 23; TCP_TABLE_OWNER_PID_ALL = 5
        for family in [2u32, 23] {
            let mut size = 0u32;
            get(std::ptr::null_mut(), &mut size, 0, family, 5, 0);
            // u64 para que la tabla quede alineada
            let mut buf = vec![0u64; (size as usize).div_ceil(8) + 1];
            if get(buf.as_mut_ptr().cast(), &mut size, 0, family, 5, 0) != 0 {
                continue;
            }
            // dwState 5 = conexión establecida; se descartan las internas (127.x y ::1)
            if family == 2 {
                let t = &*(buf.as_ptr() as *const MIB_TCPTABLE_OWNER_PID);
                for r in std::slice::from_raw_parts(t.table.as_ptr(), t.dwNumEntries as usize) {
                    if r.dwState == 5 && r.dwRemoteAddr & 0xFF != 127 {
                        *per_pid.entry(r.dwOwningPid).or_default() += 1;
                    }
                }
            } else {
                let t = &*(buf.as_ptr() as *const MIB_TCP6TABLE_OWNER_PID);
                let loopback = { let mut a = [0u8; 16]; a[15] = 1; a };
                for r in std::slice::from_raw_parts(t.table.as_ptr(), t.dwNumEntries as usize) {
                    if r.dwState == 5 && r.ucRemoteAddr != loopback {
                        *per_pid.entry(r.dwOwningPid).or_default() += 1;
                    }
                }
            }
        }
    }
    let mut per_name: HashMap<String, u32> = HashMap::new();
    for_each_process(|pid, _, name| {
        if let Some(n) = per_pid.get(&pid) {
            *per_name.entry(name).or_default() += n;
        }
    });
    let mut v: Vec<_> = per_name.into_iter().collect();
    v.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    v
}

#[cfg(test)]
mod tests {
    /// Diagnóstico: cargo test --release -- --ignored --nocapture red
    #[test]
    #[ignore]
    fn red_real() {
        let mut m = super::NetMeter::default();
        m.sample();
        std::thread::sleep(std::time::Duration::from_secs(2));
        let r = m.sample().unwrap();
        println!("bajada {:.0} B/s, subida {:.0} B/s, totales {} / {}", r.down, r.up, r.total_down, r.total_up);
        for (name, n) in super::connected_programs().iter().take(8) {
            println!("{n:>3}  {name}");
        }
    }
}
