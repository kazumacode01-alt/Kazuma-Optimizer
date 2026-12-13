//! Значок и манифест в KazumaOptimizer.exe.
//!
//! Ресурсы собираются в формате .res прямо здесь, а windres из GNU binutils только переводит их в объектный
//! файл — ему не нужен препроцессор. Нет windres — программа собирается без значка, с предупреждением.

#[path = "src/icon.rs"]
mod icon;

use std::path::{Path, PathBuf};
use std::process::Command;

const SIZES: [u32; 6] = [16, 24, 32, 48, 64, 128];

const MANIFEST: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <assemblyIdentity type="win32" name="Kazuma.Optimizer" version="3.0.0.0"/>
  <trustInfo xmlns="urn:schemas-microsoft-com:asm.v3">
    <security><requestedPrivileges><requestedExecutionLevel level="asInvoker" uiAccess="false"/></requestedPrivileges></security>
  </trustInfo>
  <compatibility xmlns="urn:schemas-microsoft-com:compatibility.v1">
    <application><supportedOS Id="{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}"/></application>
  </compatibility>
  <application xmlns="urn:schemas-microsoft-com:asm.v3">
    <windowsSettings>
      <dpiAwareness xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">PerMonitorV2</dpiAwareness>
      <longPathAware xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">true</longPathAware>
      <activeCodePage xmlns="http://schemas.microsoft.com/SMI/2019/WindowsSettings">UTF-8</activeCodePage>
    </windowsSettings>
  </application>
</assembly>
"#;

fn pad(b: &mut Vec<u8>) {
    while !b.len().is_multiple_of(4) {
        b.push(0);
    }
}

/// Одна запись .res: тип и имя — числа.
fn entry(out: &mut Vec<u8>, kind: u16, id: u16, data: &[u8]) {
    let mut h = vec![];
    h.extend((data.len() as u32).to_le_bytes());
    h.extend(32u32.to_le_bytes());
    h.extend([0xFF, 0xFF]);
    h.extend(kind.to_le_bytes());
    h.extend([0xFF, 0xFF]);
    h.extend(id.to_le_bytes());
    h.extend(0u32.to_le_bytes()); // DataVersion
    h.extend(0x1030u16.to_le_bytes()); // MOVEABLE | PURE | DISCARDABLE
    h.extend(0x0409u16.to_le_bytes());
    h.extend(0u32.to_le_bytes());
    h.extend(0u32.to_le_bytes());
    out.extend(h);
    out.extend(data);
    pad(out);
}

/// Картинка значка в формате BMP: заголовок, пиксели снизу вверх, пустая маска.
fn bmp(size: u32) -> Vec<u8> {
    let px = icon::rgba(size);
    let mut b = vec![];
    for v in [40u32, size, size * 2] {
        b.extend(v.to_le_bytes());
    }
    b.extend(1u16.to_le_bytes());
    b.extend(32u16.to_le_bytes());
    b.extend([0u8; 24]);
    for y in (0..size).rev() {
        for x in 0..size {
            let i = ((y * size + x) * 4) as usize;
            b.extend([px[i + 2], px[i + 1], px[i], px[i + 3]]);
        }
    }
    let mask_row = (size.div_ceil(32) * 4) as usize;
    b.extend(vec![0u8; mask_row * size as usize]);
    b
}

fn res() -> Vec<u8> {
    let mut out = vec![];
    entry(&mut out, 0, 0, &[]);
    let mut group = vec![0, 0, 1, 0];
    group.extend((SIZES.len() as u16).to_le_bytes());
    for (i, s) in SIZES.iter().enumerate() {
        let data = bmp(*s);
        entry(&mut out, 3, i as u16 + 1, &data);
        let side = if *s >= 256 { 0 } else { *s as u8 };
        group.extend([side, side, 0, 0]);
        group.extend(1u16.to_le_bytes());
        group.extend(32u16.to_le_bytes());
        group.extend((data.len() as u32).to_le_bytes());
        group.extend((i as u16 + 1).to_le_bytes());
    }
    entry(&mut out, 14, 1, &group);
    entry(&mut out, 24, 1, MANIFEST.as_bytes());
    out
}

fn windres() -> Option<PathBuf> {
    let local = std::env::var_os("LOCALAPPDATA").map(|d| Path::new(&d).join(r"Programs\kazuma-binutils\ucrt64\bin\windres.exe"));
    let ok = |p: &Path| Command::new(p).arg("--version").output().is_ok_and(|o| o.status.success());
    [PathBuf::from("windres"), PathBuf::from("x86_64-w64-mingw32-windres")].into_iter().chain(local).find(|p| ok(p))
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=src/icon.rs");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let out = PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
    let res_path = out.join("kazuma.res");
    std::fs::write(&res_path, res()).unwrap();
    let Some(tool) = windres() else {
        println!("cargo:warning=windres не найден: exe будет без значка и манифеста");
        return;
    };
    let obj = out.join("kazuma-res.o");
    let status = Command::new(tool).args(["-J", "res", "-O", "coff", "-i"]).arg(&res_path).arg("-o").arg(&obj).status();
    if status.is_ok_and(|s| s.success()) {
        println!("cargo:rustc-link-arg-bins={}", obj.display());
    } else {
        println!("cargo:warning=windres не смог собрать ресурсы: exe будет без значка");
    }
}
