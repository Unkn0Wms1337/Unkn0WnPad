//! Автозапуск при входе в Windows: ключ Run в реестре пользователя.
//! Программа стартует без окна и живёт в трее.

use std::path::Path;
use std::process::{Command, Stdio};

const KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
const VALUE: &str = "XboxPad";

/// Автозапуск включён.
pub fn enabled() -> bool {
    Command::new("reg")
        .args(["query", KEY, "/v", VALUE])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|status| status.success())
        .unwrap_or(false)
}

/// Включает или выключает автозапуск для текущего файла программы.
pub fn apply(enabled: bool) {
    if enabled {
        let Ok(exe) = std::env::current_exe() else {
            return;
        };
        set(&exe);
    } else {
        let _ = Command::new("reg")
            .args(["delete", KEY, "/v", VALUE, "/f"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
}

fn set(exe: &Path) {
    let value = format!("\"{}\"", exe.display());
    let _ = Command::new("reg")
        .args([
            "add", KEY, "/v", VALUE, "/t", "REG_SZ", "/d", &value, "/f",
        ])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}
