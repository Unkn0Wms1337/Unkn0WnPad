//! XboxPad — эмулятор геймпада Xbox 360. Работает в трее, без окон.
//!
//! Двойной клик по xboxpad.exe: при необходимости ставит драйвер ViGEmBus
//! (с подтверждением), выбирает геймпад и уходит в трей.
//!
//! Команды: `--stop`, `--status`, `--list`.

#![windows_subsystem = "windows"]

mod config;
mod driver;
mod engine;
mod input;
mod select;
mod single;
mod tray;
mod ui;
mod autostart;
mod battery;

use std::sync::Arc;
use std::time::Duration;

use gilrs::Gilrs;

use crate::config::Config;
use crate::engine::Control;
use crate::tray::Action;

fn main() {
    match std::env::args().nth(1).as_deref() {
        Some("--stop") => stop(),
        Some("--status") => status(),
        Some("--list") => list(),
        _ => launch(),
    }
}

/// Обычный запуск: драйвер -> геймпад -> поток эмуляции -> трей.
fn launch() {
    if !single::is_first_instance() {
        // Уже работает в трее — второй экземпляр не нужен.
        return;
    }

    if !ensure_driver() {
        return;
    }

    // Автозапуск при входе в Windows (можно выключить в меню трея).
    autostart::apply(Config::load().autostart);

    // Заряд читаем до WGI: иначе Bluetooth-геймпады не отдают батарею.
    battery::start();

    match Gilrs::new() {
        Ok(mut gilrs) => {
            if !select::ensure(&mut gilrs) {
                return;
            }
        }
        Err(err) => {
            ui::error(&format!("Не удалось инициализировать ввод: {err}"));
            return;
        }
    }

    let control = Arc::new(Control::new());
    let worker = Arc::clone(&control);

    std::thread::spawn(move || engine::run(worker));

    tray::run(move |action| match action {
        Action::Select => {
            // Движок сам покажет список и возобновит работу.
            control.set_enabled(false);
            tray::set_enabled(false);
            control.request_select();
        }
        Action::Toggle => {
            let enabled = !control.enabled();
            control.set_enabled(enabled);
            tray::set_enabled(enabled);
        }
        Action::Autostart => {
            let enabled = !autostart::enabled();
            let mut cfg = Config::load();
            cfg.autostart = enabled;
            cfg.save();
            autostart::apply(enabled);
        }
        Action::OpenLog => open_log(),
        Action::Exit => {
            control.set_enabled(false);
            std::thread::sleep(Duration::from_millis(300));
            std::process::exit(0);
        }
    });
}

/// Проверяет драйвер ViGEmBus и при необходимости скачивает и ставит его.
fn ensure_driver() -> bool {
    if driver::installed() {
        driver::start_service();
        return true;
    }

    let text = "Для виртуального Xbox-геймпада нужен драйвер ViGEmBus.\n\n\
                Скачать его с GitHub и установить сейчас?\n\
                (понадобятся права администратора)";
    if !ui::confirm(text) {
        return false;
    }

    let path = match driver::download() {
        Ok(path) => path,
        Err(err) => {
            ui::error(&err);
            return false;
        }
    };

    let result = driver::install(&path);
    driver::cleanup();

    if let Err(err) = result {
        ui::error(&err);
        return false;
    }

    if !driver::wait_until_installed() {
        ui::error(
            "Драйвер установлен, но служба пока недоступна.\n\
             Перезагрузите компьютер и запустите XboxPad снова.",
        );
        return false;
    }

    driver::start_service();
    true
}

fn list() {
    battery::start();

    match Gilrs::new() {
        Ok(mut gilrs) => {
            select::warmup(&mut gilrs);
            ui::info(&select::list_text(&gilrs));
        }
        Err(err) => ui::error(&format!("Не удалось инициализировать ввод: {err}")),
    }
}

fn status() {
    let running = if single::is_running() {
        "запущен в трее"
    } else {
        "не запущен"
    };
    let bus = if driver::running() {
        "работает"
    } else {
        "остановлена"
    };
    let log = config::log_path()
        .map(|path| path.display().to_string())
        .unwrap_or_else(|| "(нет)".to_owned());

    let mut pads = String::new();
    battery::start();

    if let Ok(mut gilrs) = Gilrs::new() {
        select::warmup(&mut gilrs);
        let active = Config::load().last_pad;

        for (_, gamepad) in gilrs.gamepads() {
            if !gamepad.is_connected() {
                continue;
            }
            let mark = if active.as_deref() == Some(gamepad.name()) {
                " (активный)"
            } else {
                ""
            };
            pads.push_str(&format!(
                "\n• {}{}: {}",
                gamepad.name(),
                mark,
                input::Battery::read_full(&gamepad).describe()
            ));
        }
    }

    if pads.is_empty() {
        pads.push_str("\n• геймпады не найдены");
    }

    ui::info(&format!(
        "Unkn0WnPad: {running}\nСлужба ViGEmBus: {bus}\nГеймпады:{pads}\nЖурнал: {log}"
    ));
}

fn stop() {
    kill_others();
}

/// Завершает другие запущенные экземпляры, не трогая текущий процесс.
fn kill_others() {
    use std::process::{Command, Stdio};

    let own = std::process::id().to_string();
    let _ = Command::new("taskkill")
        .args(["/FI", &format!("PID ne {own}"), "/IM", "xboxpad.exe", "/F"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

/// Открывает файл журнала.
fn open_log() {
    const SW_SHOWNORMAL: i32 = 1;

    #[link(name = "shell32")]
    unsafe extern "system" {
        fn ShellExecuteW(
            hwnd: isize,
            verb: *const u16,
            file: *const u16,
            parameters: *const u16,
            directory: *const u16,
            show: i32,
        ) -> isize;
    }

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(std::iter::once(0)).collect()
    }

    let Some(path) = config::log_path() else {
        ui::error("Журнал ещё не создан.");
        return;
    };

    if !path.exists() {
        let _ = std::fs::create_dir_all(path.parent().unwrap_or(std::path::Path::new(".")));
        let _ = std::fs::write(&path, b"");
    }

    let verb = wide("open");
    let file = wide(&path.display().to_string());

    unsafe {
        let result = ShellExecuteW(
            0,
            verb.as_ptr(),
            file.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        );
        if result <= 32 {
            ui::error(&format!("Не удалось открыть журнал:\n{}", path.display()));
        }
    }
}
