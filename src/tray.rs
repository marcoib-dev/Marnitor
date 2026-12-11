//! Icono junto al reloj y sus avisos.

use std::mem::{size_of, zeroed};

use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::Shell::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

pub const WM_TRAY: u32 = WM_APP + 20;

/// Icono incrustado en el .exe, al tamaño pedido.
pub unsafe fn icon(size: i32) -> HICON {
    let instance = GetModuleHandleW(std::ptr::null());
    LoadImageW(instance, 1 as *const u16, IMAGE_ICON, size, size, LR_SHARED)
}

fn copy(dst: &mut [u16], s: &str) {
    let n = dst.len() - 1;
    for (d, c) in dst.iter_mut().zip(s.encode_utf16().take(n).chain(Some(0))) {
        *d = c;
    }
    dst[n] = 0;
}

unsafe fn data(hwnd: HWND) -> NOTIFYICONDATAW {
    let mut d: NOTIFYICONDATAW = zeroed();
    d.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
    d.hWnd = hwnd;
    d.uID = 1;
    d
}

pub unsafe fn add(hwnd: HWND) {
    let mut d = data(hwnd);
    d.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
    d.uCallbackMessage = WM_TRAY;
    d.hIcon = icon(GetSystemMetrics(SM_CXSMICON));
    copy(&mut d.szTip, "Marnitor");
    Shell_NotifyIconW(NIM_ADD, &d);
}

pub unsafe fn tooltip(hwnd: HWND, text: &str) {
    let mut d = data(hwnd);
    d.uFlags = NIF_TIP;
    copy(&mut d.szTip, text);
    Shell_NotifyIconW(NIM_MODIFY, &d);
}

pub unsafe fn notify(hwnd: HWND, title: &str, text: &str) {
    let mut d = data(hwnd);
    d.uFlags = NIF_INFO;
    d.dwInfoFlags = NIIF_WARNING;
    copy(&mut d.szInfoTitle, title);
    copy(&mut d.szInfo, text);
    Shell_NotifyIconW(NIM_MODIFY, &d);
}

pub unsafe fn remove(hwnd: HWND) {
    Shell_NotifyIconW(NIM_DELETE, &data(hwnd));
}
