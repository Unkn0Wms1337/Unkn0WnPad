//! Настройки в %APPDATA%\XboxPad\config.json и путь к журналу.

use std::fs;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// Версия формата настроек — для миграций.
    pub version: u32,
    pub deadzone: f32,
    pub invert_y: bool,
    /// Имя последнего выбранного геймпада.
    pub last_pad: Option<String>,
    /// Запускать программу при входе в Windows.
    pub autostart: bool,
}

const CONFIG_VERSION: u32 = 2;

impl Default for Config {
    fn default() -> Self {
        Self {
            version: CONFIG_VERSION,
            deadzone: 0.12,
            invert_y: false,
            last_pad: None,
            autostart: true,
        }
    }
}

impl Config {
    pub fn load() -> Self {
        let Some(path) = config_path() else {
            return Self::default();
        };

        let Ok(data) = fs::read(path) else {
            return Self::default();
        };

        match serde_json::from_slice::<Self>(&data) {
            Ok(mut config) => {
                // Версию читаем из сырого JSON: у старых файлов поля version нет,
                // а контейнерный #[serde(default)] подставил бы текущую версию.
                let stored_version = serde_json::from_slice::<serde_json::Value>(&data)
                    .ok()
                    .and_then(|value| value.get("version").and_then(|v| v.as_u64()))
                    .unwrap_or(0) as u32;

                // В версии 1 ось Y ошибочно инвертировалась по умолчанию.
                if stored_version < CONFIG_VERSION {
                    config.invert_y = false;
                    config.version = CONFIG_VERSION;
                    config.save();
                }
                config.deadzone = config.deadzone.clamp(0.0, 0.4);
                config
            }
            Err(_) => Self::default(),
        }
    }

    pub fn save(&self) {
        let Some(path) = config_path() else {
            return;
        };
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if let Ok(data) = serde_json::to_vec_pretty(self) {
            let _ = fs::write(path, data);
        }
    }
}

pub fn data_dir() -> Option<PathBuf> {
    std::env::var_os("APPDATA").map(|dir| PathBuf::from(dir).join("XboxPad"))
}

pub fn log_path() -> Option<PathBuf> {
    data_dir().map(|dir| dir.join("xboxpad.log"))
}

fn config_path() -> Option<PathBuf> {
    data_dir().map(|dir| dir.join("config.json"))
}
