//! Выбор геймпада в диалоговом окне (без консоли).

use std::time::Duration;

use gilrs::Gilrs;

use crate::config::Config;
use crate::input::{self, PadInfo};
use crate::ui;

/// Первый запуск: сохраняет выбор, если геймпада ещё нет в настройках.
pub fn ensure(gilrs: &mut Gilrs) -> bool {
    warmup(gilrs);

    let pads = connected(gilrs);
    if pads.is_empty() {
        // Геймпад не подключён — движок дождётся его сам.
        return true;
    }

    if let Some(saved) = Config::load().last_pad
        && pads.iter().any(|pad| pad.name == saved)
    {
        return true;
    }

    if pads.len() == 1 {
        return save(&pads[0].name);
    }

    ask(&pads)
}

/// Выбор по запросу из трея. `true`, если выбор сделан.
pub fn choose(gilrs: &mut Gilrs) -> bool {
    warmup(gilrs);

    let pads = connected(gilrs);
    if pads.is_empty() {
        ui::info("Геймпады не найдены.\n\nПодключите геймпад и выберите его через меню трея.");
        return false;
    }

    if pads.len() == 1 {
        return save(&pads[0].name);
    }

    ask(&pads)
}

fn ask(pads: &[PadInfo]) -> bool {
    let current = Config::load().last_pad;

    // Начинаем со следующего после текущего, чтобы «Нет» перебирало список.
    let start = current
        .and_then(|name| pads.iter().position(|pad| pad.name == name))
        .map(|index| (index + 1) % pads.len())
        .unwrap_or(0);

    for offset in 0..pads.len() {
        let pad = &pads[(start + offset) % pads.len()];
        let hardware = match (pad.vendor, pad.product) {
            (Some(vendor), Some(product)) => format!("{vendor:04X}:{product:04X}"),
            _ => "----:----".to_owned(),
        };
        let text = format!(
            "Использовать этот геймпад?\n\n{}\n{}, {}\n{}\n\n«Нет» — следующий, «Отмена» — закрыть.",
            pad.name,
            hardware,
            pad.mapping,
            pad.battery.describe()
        );

        match ui::ask(&text) {
            Some(true) => return save(&pad.name),
            Some(false) => continue,
            None => return false,
        }
    }

    false
}

fn save(name: &str) -> bool {
    let mut cfg = Config::load();
    cfg.last_pad = Some(name.to_owned());
    cfg.save();
    true
}

fn connected(gilrs: &Gilrs) -> Vec<PadInfo> {
    gilrs
        .gamepads()
        .filter(|(_, gamepad)| gamepad.is_connected())
        .map(|(_, gamepad)| input::pad_info(&gamepad))
        .collect()
}

/// Текст для команды `--list`.
pub fn list_text(gilrs: &Gilrs) -> String {
    let pads = connected(gilrs);
    if pads.is_empty() {
        return "Геймпады не найдены.".to_owned();
    }

    let current = Config::load().last_pad;
    let mut text = String::from("Найденные геймпады:\n\n");

    for (index, pad) in pads.iter().enumerate() {
        let mark = if current.as_deref() == Some(pad.name.as_str()) {
            "  (текущий)"
        } else {
            ""
        };
        let hardware = match (pad.vendor, pad.product) {
            (Some(vendor), Some(product)) => format!("{vendor:04X}:{product:04X}"),
            _ => "----:----".to_owned(),
        };
        text.push_str(&format!(
            "{}) {}{}\n   {}, {}\n   {}\n\n",
            index + 1,
            pad.name,
            mark,
            hardware,
            pad.mapping,
            pad.battery.describe()
        ));
    }

    text
}

pub fn warmup(gilrs: &mut Gilrs) {
    for _ in 0..15 {
        gilrs.next_event_blocking(Some(Duration::from_millis(20)));
    }
}
