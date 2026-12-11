//! Incrusta el icono y el manifiesto en el .exe. La toolchain GNU no trae
//! compilador de recursos, así que se arma a mano el objeto COFF con la
//! sección .rsrc.

use std::collections::BTreeMap;

const MANIFEST: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <trustInfo xmlns="urn:schemas-microsoft-com:asm.v3"><security><requestedPrivileges>
    <requestedExecutionLevel level="asInvoker" uiAccess="false"/>
  </requestedPrivileges></security></trustInfo>
  <dependency><dependentAssembly>
    <assemblyIdentity type="win32" name="Microsoft.Windows.Common-Controls" version="6.0.0.0"
      processorArchitecture="*" publicKeyToken="6595b64144ccf1df" language="*"/>
  </dependentAssembly></dependency>
  <application xmlns="urn:schemas-microsoft-com:asm.v3"><windowsSettings>
    <dpiAware xmlns="http://schemas.microsoft.com/SMI/2005/WindowsSettings">true</dpiAware>
  </windowsSettings></application>
  <compatibility xmlns="urn:schemas-microsoft-com:compatibility.v1"><application>
    <supportedOS Id="{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}"/>
  </application></compatibility>
</assembly>"#;

const RT_ICON: u32 = 3;
const RT_GROUP_ICON: u32 = 14;
const RT_MANIFEST: u32 = 24;

fn u16le(v: &mut Vec<u8>, x: u16) {
    v.extend_from_slice(&x.to_le_bytes());
}

fn u32le(v: &mut Vec<u8>, x: u32) {
    v.extend_from_slice(&x.to_le_bytes());
}

/// Cabecera de un directorio de recursos con `n` entradas numéricas.
fn directory(v: &mut Vec<u8>, n: usize) {
    v.extend_from_slice(&[0; 14]);
    u16le(v, n as u16);
}

fn main() {
    println!("cargo:rerun-if-changed=assets/marnitor.ico");
    println!("cargo:rerun-if-changed=build.rs");
    let ico = std::fs::read("assets/marnitor.ico").expect("falta assets/marnitor.ico");

    // (tipo, id) -> contenido; BTreeMap deja todo ordenado como exige el formato
    let mut res: BTreeMap<(u32, u32), Vec<u8>> = BTreeMap::new();
    let count = u16::from_le_bytes([ico[4], ico[5]]) as usize;
    let mut group = ico[..6].to_vec();
    for i in 0..count {
        let e = &ico[6 + i * 16..22 + i * 16];
        let size = u32::from_le_bytes(e[8..12].try_into().unwrap()) as usize;
        let start = u32::from_le_bytes(e[12..16].try_into().unwrap()) as usize;
        res.insert((RT_ICON, i as u32 + 1), ico[start..start + size].to_vec());
        group.extend_from_slice(&e[..12]);
        u16le(&mut group, i as u16 + 1);
    }
    res.insert((RT_GROUP_ICON, 1), group);
    res.insert((RT_MANIFEST, 1), MANIFEST.as_bytes().to_vec());

    let mut types: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
    for &(t, id) in res.keys() {
        types.entry(t).or_default().push(id);
    }
    let n = res.len();
    // posiciones: raíz, directorios por tipo, directorios de idioma, datos
    let root_size = 16 + 8 * types.len();
    let type_size: usize = types.values().map(|ids| 16 + 8 * ids.len()).sum();
    let lang_start = root_size + type_size;
    let data_start = lang_start + n * 24;

    let mut dir = Vec::new();
    directory(&mut dir, types.len());
    let mut at = root_size;
    for (t, ids) in &types {
        u32le(&mut dir, *t);
        u32le(&mut dir, at as u32 | 0x8000_0000);
        at += 16 + 8 * ids.len();
    }
    let mut i = 0;
    for ids in types.values() {
        directory(&mut dir, ids.len());
        for id in ids {
            u32le(&mut dir, *id);
            u32le(&mut dir, (lang_start + i * 24) as u32 | 0x8000_0000);
            i += 1;
        }
    }
    for i in 0..n {
        directory(&mut dir, 1);
        u32le(&mut dir, 0x0409);
        u32le(&mut dir, (data_start + i * 16) as u32);
    }
    let mut data = Vec::new();
    let mut relocs = Vec::new();
    for content in res.values() {
        relocs.push(dir.len() as u32);
        u32le(&mut dir, data.len() as u32); // se reubica al enlazar
        u32le(&mut dir, content.len() as u32);
        u32le(&mut dir, 0);
        u32le(&mut dir, 0);
        data.extend_from_slice(content);
        data.resize(data.len().next_multiple_of(8), 0);
    }

    let headers = 20 + 2 * 40;
    let dir_at = headers;
    let reloc_at = dir_at + dir.len();
    let data_at = reloc_at + relocs.len() * 10;
    let symbols_at = data_at + data.len();

    let mut obj = Vec::new();
    u16le(&mut obj, 0x8664);
    u16le(&mut obj, 2);
    u32le(&mut obj, 0);
    u32le(&mut obj, symbols_at as u32);
    u32le(&mut obj, 1);
    u32le(&mut obj, 0);
    let mut section = |name: &[u8; 8], size: usize, at: usize, rel: usize, nrel: usize| {
        obj.extend_from_slice(name);
        for v in [0, 0, size as u32, at as u32, rel as u32, 0] {
            u32le(&mut obj, v);
        }
        u16le(&mut obj, nrel as u16);
        u16le(&mut obj, 0);
        // datos inicializados, legible, alineado a 8
        u32le(&mut obj, 0x4040_0040);
    };
    section(b".rsrc$01", dir.len(), dir_at, reloc_at, relocs.len());
    section(b".rsrc$02", data.len(), data_at, 0, 0);
    obj.extend_from_slice(&dir);
    for r in relocs {
        u32le(&mut obj, r);
        u32le(&mut obj, 0); // símbolo 0: inicio de .rsrc$02
        u16le(&mut obj, 3); // IMAGE_REL_AMD64_ADDR32NB
    }
    obj.extend_from_slice(&data);
    // un símbolo estático para la sección de datos y la tabla de cadenas vacía
    obj.extend_from_slice(b".rsrc$02");
    u32le(&mut obj, 0);
    u16le(&mut obj, 2);
    u16le(&mut obj, 0);
    obj.extend_from_slice(&[3, 0]);
    u32le(&mut obj, 4);

    let out = std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap()).join("recursos.o");
    std::fs::write(&out, obj).unwrap();
    println!("cargo:rustc-link-arg-bins={}", out.display());
}
