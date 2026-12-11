//! Cliente de DeepSeek sobre WinHTTP (sin librerías de red ni TLS propias).

use std::mem::zeroed;
use std::path::PathBuf;
use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::LocalFree;
use windows_sys::Win32::Networking::WinHttp::*;
use windows_sys::Win32::Security::Cryptography::{CryptProtectData, CryptUnprotectData, CRYPT_INTEGER_BLOB};

use crate::sys::wide;

const HOST: &str = "api.deepseek.com";
const MODEL: &str = "deepseek-flash";

// ---------- Clave API: cifrada con DPAPI para el usuario actual ----------

fn key_path() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("APPDATA")?).join("Marnitor").join("key.bin"))
}

fn dpapi(data: &[u8], encrypt: bool) -> Option<Vec<u8>> {
    unsafe {
        let input = CRYPT_INTEGER_BLOB { cbData: data.len() as u32, pbData: data.as_ptr() as *mut u8 };
        let mut out: CRYPT_INTEGER_BLOB = zeroed();
        let ok = if encrypt {
            CryptProtectData(&input, null(), null(), null(), null(), 0, &mut out)
        } else {
            CryptUnprotectData(&input, null_mut(), null(), null(), null(), 0, &mut out)
        };
        if ok == 0 {
            return None;
        }
        let v = std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec();
        LocalFree(out.pbData.cast());
        Some(v)
    }
}

pub fn save_key(key: &str) -> bool {
    let (Some(path), Some(blob)) = (key_path(), dpapi(key.as_bytes(), true)) else { return false };
    path.parent().is_some_and(|d| std::fs::create_dir_all(d).is_ok()) && std::fs::write(path, blob).is_ok()
}

pub fn load_key() -> Option<String> {
    let stored = key_path()
        .and_then(|p| std::fs::read(p).ok())
        .and_then(|b| dpapi(&b, false))
        .and_then(|b| String::from_utf8(b).ok());
    stored.or_else(|| std::env::var("DEEPSEEK_API_KEY").ok()).filter(|k| !k.is_empty())
}

// ---------- Petición ----------

struct Handle(*mut std::ffi::c_void);

impl Drop for Handle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { WinHttpCloseHandle(self.0) };
        }
    }
}

fn post(key: &str, body: &[u8]) -> Result<(u32, Vec<u8>), String> {
    let fail = || format!("sin conexión con {HOST} (error {})", std::io::Error::last_os_error());
    unsafe {
        let session = Handle(WinHttpOpen(
            wide("Marnitor").as_ptr(),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            null(),
            null(),
            0,
        ));
        if session.0.is_null() {
            return Err(fail());
        }
        WinHttpSetTimeouts(session.0, 10_000, 10_000, 30_000, 90_000);
        let conn = Handle(WinHttpConnect(session.0, wide(HOST).as_ptr(), 443, 0));
        if conn.0.is_null() {
            return Err(fail());
        }
        let req = Handle(WinHttpOpenRequest(
            conn.0,
            wide("POST").as_ptr(),
            wide("/chat/completions").as_ptr(),
            null(),
            null(),
            null(),
            WINHTTP_FLAG_SECURE,
        ));
        if req.0.is_null() {
            return Err(fail());
        }
        let headers = wide(&format!("Content-Type: application/json\r\nAuthorization: Bearer {key}\r\n"));
        if WinHttpSendRequest(req.0, headers.as_ptr(), u32::MAX, body.as_ptr().cast(), body.len() as u32, body.len() as u32, 0) == 0
            || WinHttpReceiveResponse(req.0, null_mut()) == 0
        {
            return Err(fail());
        }
        let mut status = 0u32;
        let mut len = 4u32;
        WinHttpQueryHeaders(
            req.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            null(),
            (&mut status as *mut u32).cast(),
            &mut len,
            null_mut(),
        );
        let mut out = Vec::new();
        let mut buf = [0u8; 4096];
        loop {
            let mut read = 0u32;
            if WinHttpReadData(req.0, buf.as_mut_ptr().cast(), buf.len() as u32, &mut read) == 0 {
                return Err(fail());
            }
            if read == 0 {
                break;
            }
            out.extend_from_slice(&buf[..read as usize]);
        }
        Ok((status, out))
    }
}

/// `history` son pares (rol, contenido); `system` lleva el estado actual del equipo.
pub fn chat(key: &str, system: &str, history: &[(&'static str, String)]) -> Result<String, String> {
    let mut messages = vec![serde_json::json!({"role": "system", "content": system})];
    messages.extend(history.iter().map(|(r, c)| serde_json::json!({"role": r, "content": c})));
    let body = serde_json::json!({
        "model": MODEL,
        "messages": messages,
        "thinking": {"type": "disabled"},
        "max_tokens": 700,
    });

    let (status, raw) = post(key, body.to_string().as_bytes())?;
    let json: serde_json::Value = serde_json::from_slice(&raw).unwrap_or_default();
    match status {
        200 => json["choices"][0]["message"]["content"]
            .as_str()
            .map(|s| s.replace("**", ""))
            .ok_or_else(|| "respuesta vacía".into()),
        401 => Err("la clave API no es válida. Pegá una nueva en el cuadro y pulsá Enviar.".into()),
        402 => Err("la cuenta de DeepSeek no tiene saldo.".into()),
        _ => Err(format!(
            "error {status}: {}",
            json["error"]["message"].as_str().unwrap_or("sin detalle")
        )),
    }
}
