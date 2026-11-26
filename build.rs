//! Встраивает иконку приложения в exe (ресурс Windows).
//!
//! Поддерживаются оба тулчейна: windres (GNU) и rc.exe (MSVC).
//! Если инструмент не найден, сборка продолжается без иконки.

use std::path::PathBuf;
use std::process::{Command, Stdio};

fn main() {
    println!("cargo:rerun-if-changed=assets/xboxpad.rc");
    println!("cargo:rerun-if-changed=assets/xboxpad.ico");

    let assets = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap()).join("assets");
    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap());

    if let Some(object) = compile_with_windres(&assets, &out) {
        println!("cargo:rustc-link-arg={}", object.display());
        return;
    }

    if let Some(res) = compile_with_rc(&assets, &out) {
        println!("cargo:rustc-link-arg={}", res.display());
    }
}

fn available(tool: &str) -> bool {
    Command::new(tool)
        .arg("--version")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|status| status.success())
        .unwrap_or(false)
}

fn compile_with_windres(assets: &PathBuf, out: &PathBuf) -> Option<PathBuf> {
    let object = out.join("xboxpad_res.o");

    for tool in ["x86_64-w64-mingw32-windres", "windres"] {
        if !available(tool) {
            continue;
        }

        let status = Command::new(tool)
            .current_dir(assets)
            .args(["-O", "coff", "-o"])
            .arg(&object)
            .arg("xboxpad.rc")
            .status();

        if matches!(status, Ok(code) if code.success()) {
            return Some(object);
        }
    }

    None
}

fn compile_with_rc(assets: &PathBuf, out: &PathBuf) -> Option<PathBuf> {
    let rc = find_rc()?;
    let res = out.join("xboxpad.res");

    let status = Command::new(rc)
        .current_dir(assets)
        .args(["/nologo", "/fo"])
        .arg(&res)
        .arg("xboxpad.rc")
        .status();

    if matches!(status, Ok(code) if code.success()) {
        Some(res)
    } else {
        None
    }
}

fn find_rc() -> Option<PathBuf> {
    let kits = std::path::Path::new("C:\\Program Files (x86)\\Windows Kits\\10\\bin");

    let mut versions: Vec<PathBuf> = std::fs::read_dir(kits)
        .ok()?
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .map(|name| name.starts_with('1'))
                .unwrap_or(false)
        })
        .collect();

    versions.sort();
    versions.reverse();

    versions
        .into_iter()
        .map(|version| version.join("x64").join("rc.exe"))
        .find(|candidate| candidate.exists())
}
