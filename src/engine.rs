//! Фоновый движок: читает выбранный геймпад и транслирует ввод
//! в виртуальный Xbox 360 через ViGEmBus. Управляется из трея.

use std::fs::OpenOptions;
use std::io::Write;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use gilrs::{EventType, Gilrs};
use vigem_client::{Client, Error as VigemError, TargetId, Xbox360Wired};

use crate::config::{self, Config};
use crate::input::PadState;

const SUBMIT_INTERVAL: Duration = Duration::from_millis(8);
const LOG_MAX_BYTES: u64 = 1_000_000;
const IDLE_POLL: Duration = Duration::from_millis(200);

/// Состояние, которым управляет трей.
pub struct Control {
    enabled: AtomicBool,
    generation: AtomicU64,
    select: AtomicBool,
}

impl Control {
    pub fn new() -> Self {
        Self {
            enabled: AtomicBool::new(true),
            generation: AtomicU64::new(0),
            select: AtomicBool::new(false),
        }
    }

    pub fn enabled(&self) -> bool {
        self.enabled.load(Ordering::Relaxed)
    }

    pub fn set_enabled(&self, value: bool) {
        self.enabled.store(value, Ordering::Relaxed);
    }

    /// Сообщает движку, что настройки изменились (новый геймпад).
    pub fn bump(&self) {
        self.generation.fetch_add(1, Ordering::Relaxed);
    }

    pub fn generation(&self) -> u64 {
        self.generation.load(Ordering::Relaxed)
    }

    /// Трей просит выбрать геймпад заново.
    pub fn request_select(&self) {
        self.select.store(true, Ordering::Relaxed);
    }

    fn take_select(&self) -> bool {
        self.select.swap(false, Ordering::Relaxed)
    }
}

/// Основной цикл. Работает вечно, переподключается сам.
pub fn run(control: Arc<Control>) -> ! {
    rotate_log();
    log("=== XboxPad запущен ===");

    let mut gilrs = loop {
        match Gilrs::new() {
            Ok(gilrs) => break gilrs,
            Err(err) => {
                log(format!("Не удалось инициализировать ввод: {err}"));
                std::thread::sleep(Duration::from_secs(3));
            }
        }
    };

    // Даём бэкенду собрать список устройств.
    for _ in 0..15 {
        gilrs.next_event_blocking(Some(Duration::from_millis(20)));
    }

    log(format!(
        "Геймпадов обнаружено: {}",
        gilrs.gamepads().count()
    ));

    loop {
        // Запрос из трея: показать список геймпадов.
        if control.take_select() {
            let chosen = crate::select::choose(&mut gilrs);
            control.set_enabled(chosen);
            crate::tray::set_enabled(chosen);
            control.bump();
            continue;
        }

        if !control.enabled() {
            std::thread::sleep(IDLE_POLL);
            continue;
        }

        let generation = control.generation();
        let Some((id, name)) = pick_pad(&mut gilrs, &control) else {
            continue;
        };

        log(format!("Активный геймпад: «{name}»"));

        match session(&mut gilrs, id, &control, generation) {
            Ok(Some(reason)) => log(reason),
            Ok(None) => {}
            Err(reason) => log(format!("Ошибка: {reason}")),
        }
    }
}

/// Ищет геймпад: сохранённый по имени, иначе первый подключённый.
fn pick_pad(gilrs: &mut Gilrs, control: &Control) -> Option<(usize, String)> {
    let started = Instant::now();
    let mut cfg = Config::load();

    loop {
        if !control.enabled() {
            return None;
        }

        if let Some(saved) = cfg.last_pad.clone()
            && let Some(found) = find_pad(gilrs, |name| name == saved)
        {
            return Some(found);
        }

        if let Some(found) = find_pad(gilrs, |_| true) {
            if cfg.last_pad.as_deref() != Some(found.1.as_str()) {
                cfg.last_pad = Some(found.1.clone());
                cfg.save();
            }
            return Some(found);
        }

        // Ничего не подключено: ждём появления, но не дольше минуты,
        // чтобы не блокировать смену настроек из трея.
        if started.elapsed() > Duration::from_secs(60) {
            std::thread::sleep(IDLE_POLL);
            return None;
        }

        gilrs.next_event_blocking(Some(IDLE_POLL));
    }
}

/// Одна сессия с виртуальным геймпадом до отключения или команды из трея.
fn session(
    gilrs: &mut Gilrs,
    id: usize,
    control: &Control,
    generation: u64,
) -> Result<Option<String>, String> {
    let client = Client::connect().map_err(bus_error)?;
    let mut target = Xbox360Wired::new(client, TargetId::XBOX360_WIRED);

    target
        .plugin()
        .map_err(|err| format!("Не удалось создать виртуальный геймпад: {err}"))?;
    target
        .wait_ready()
        .map_err(|err| format!("Виртуальный геймпад не готов: {err}"))?;

    match target.get_user_index() {
        Ok(index) => log(format!("Виртуальный Xbox 360 подключён, слот #{}", index + 1)),
        Err(_) => log("Виртуальный Xbox 360 подключён".to_owned()),
    }

    let cfg = Config::load();
    let mut last_submit = Instant::now() - SUBMIT_INTERVAL;

    loop {
        if !control.enabled() || control.generation() != generation {
            let _ = target.unplug();
            return Ok(None);
        }

        // Забираем накопившиеся события, чтобы бэкенд не забивал очередь.
        for index in 0..512 {
            let timeout = if index == 0 {
                Some(Duration::from_millis(1))
            } else {
                Some(Duration::ZERO)
            };

            match gilrs.next_event_blocking(timeout) {
                Some(event) => {
                    if usize::from(event.id) == id
                        && matches!(event.event, EventType::Disconnected)
                    {
                        let _ = target.unplug();
                        return Ok(Some(
                            "Геймпад отключён, ждём повторного подключения".to_owned(),
                        ));
                    }
                }
                None => break,
            }
        }

        let Some(state) = sample_state(gilrs, id, &cfg) else {
            let _ = target.unplug();
            return Ok(Some(
                "Геймпад отключён, ждём повторного подключения".to_owned(),
            ));
        };

        if last_submit.elapsed() >= SUBMIT_INTERVAL {
            match target.update(&state.to_xinput()) {
                Ok(()) => last_submit = Instant::now(),
                Err(VigemError::TargetNotReady) => {}
                Err(err) => {
                    let _ = target.unplug();
                    return Err(format!("Ошибка виртуального геймпада: {err}"));
                }
            }
        }
    }
}

fn sample_state(gilrs: &Gilrs, id: usize, cfg: &Config) -> Option<PadState> {
    for (gamepad_id, gamepad) in gilrs.gamepads() {
        if usize::from(gamepad_id) == id && gamepad.is_connected() {
            return Some(PadState::read(&gamepad, cfg.deadzone, cfg.invert_y));
        }
    }
    None
}

fn find_pad(gilrs: &Gilrs, pred: impl Fn(&str) -> bool) -> Option<(usize, String)> {
    for (gamepad_id, gamepad) in gilrs.gamepads() {
        if gamepad.is_connected() && pred(gamepad.name()) {
            return Some((usize::from(gamepad_id), gamepad.name().to_owned()));
        }
    }
    None
}

fn bus_error(err: VigemError) -> String {
    match err {
        VigemError::BusNotFound => {
            "ViGEmBus не найден. Запустите xboxpad.exe, он установит драйвер.".to_owned()
        }
        VigemError::BusVersionMismatch => {
            "Версия ViGEmBus несовместима. Обновите драйвер ViGEmBus.".to_owned()
        }
        VigemError::BusAccessFailed(code) => {
            format!("Нет доступа к ViGEmBus (код {code}). Запустите от администратора.")
        }
        other => format!("Ошибка ViGEmBus: {other}"),
    }
}

fn log(message: impl AsRef<str>) {
    let Some(path) = config::log_path() else {
        return;
    };
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }

    let line = format!("[{}] {}\r\n", timestamp(), message.as_ref());
    if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(&path) {
        let _ = file.write_all(line.as_bytes());
    }
}

fn rotate_log() {
    let Some(path) = config::log_path() else {
        return;
    };
    if std::fs::metadata(&path)
        .map(|meta| meta.len() > LOG_MAX_BYTES)
        .unwrap_or(false)
    {
        let _ = std::fs::remove_file(&path);
    }
}

#[repr(C)]
struct SystemTime {
    year: u16,
    month: u16,
    day_of_week: u16,
    day: u16,
    hour: u16,
    minute: u16,
    second: u16,
    milliseconds: u16,
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetLocalTime(time: *mut SystemTime);
}

fn timestamp() -> String {
    let mut time: SystemTime = unsafe { std::mem::zeroed() };
    unsafe {
        GetLocalTime(&mut time);
    }
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
        time.year, time.month, time.day, time.hour, time.minute, time.second
    )
}
