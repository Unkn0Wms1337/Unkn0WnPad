//! Чтение физического геймпада через gilrs и преобразование в отчёт XInput.

use gilrs::{Axis, Button, Gamepad, PowerInfo};
use vigem_client::{XButtons, XGamepad};

/// Текущее состояние физического геймпада в терминах XInput.
///
/// Оси хранятся в диапазоне -1.0..=1.0, Y направлена вверх (как в XInput).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PadState {
    pub connected: bool,
    pub buttons: u16,
    pub left_trigger: u8,
    pub right_trigger: u8,
    pub left_x: f32,
    pub left_y: f32,
    pub right_x: f32,
    pub right_y: f32,
}

impl PadState {
    pub fn read(gamepad: &Gamepad<'_>, deadzone: f32, invert_y: bool) -> Self {
        if !gamepad.is_connected() {
            return Self::default();
        }

        let mut buttons = 0u16;

        // Кнопки. South/East/West/North — это физические метки, SDL-маппинг
        // приводит их к стандартной раскладке (A/B/X/Y на Xbox).
        const BUTTON_MAP: &[(Button, u16)] = &[
            (Button::South, XButtons::A),
            (Button::East, XButtons::B),
            (Button::West, XButtons::X),
            (Button::North, XButtons::Y),
            (Button::LeftTrigger, XButtons::LB),
            (Button::RightTrigger, XButtons::RB),
            (Button::Select, XButtons::BACK),
            (Button::Start, XButtons::START),
            (Button::Mode, XButtons::GUIDE),
            (Button::LeftThumb, XButtons::LTHUMB),
            (Button::RightThumb, XButtons::RTHUMB),
            (Button::DPadUp, XButtons::UP),
            (Button::DPadDown, XButtons::DOWN),
            (Button::DPadLeft, XButtons::LEFT),
            (Button::DPadRight, XButtons::RIGHT),
        ];

        for &(button, flag) in BUTTON_MAP {
            if gamepad.is_pressed(button) {
                buttons |= flag;
            }
        }

        // Запасной путь для крестовины: некоторые маппинги отдают её осями.
        let dpad_x = gamepad.value(Axis::DPadX);
        let dpad_y = gamepad.value(Axis::DPadY);
        if dpad_x < -0.5 {
            buttons |= XButtons::LEFT;
        }
        if dpad_x > 0.5 {
            buttons |= XButtons::RIGHT;
        }
        if dpad_y > 0.5 {
            buttons |= XButtons::UP;
        }
        if dpad_y < -0.5 {
            buttons |= XButtons::DOWN;
        }

        // gilrs приводит все бэкенды к одной конвенции: +Y — вверх (как в XInput),
        // поэтому значения передаём без дополнительного отрицания.
        let left_x = gamepad.value(Axis::LeftStickX);
        let mut left_y = gamepad.value(Axis::LeftStickY);
        let right_x = gamepad.value(Axis::RightStickX);
        let mut right_y = gamepad.value(Axis::RightStickY);

        if invert_y {
            left_y = -left_y;
            right_y = -right_y;
        }

        let (left_x, left_y) = apply_deadzone(left_x, left_y, deadzone);
        let (right_x, right_y) = apply_deadzone(right_x, right_y, deadzone);

        // Аналоговые триггеры. В gilrs это кнопки с величиной 0..1,
        // но иногда они приходят как оси LeftZ/RightZ.
        let lt = analog_button(gamepad, Button::LeftTrigger2)
            .max(gamepad.value(Axis::LeftZ).max(0.0));
        let rt = analog_button(gamepad, Button::RightTrigger2)
            .max(gamepad.value(Axis::RightZ).max(0.0));

        Self {
            connected: true,
            buttons,
            left_trigger: to_trigger(lt),
            right_trigger: to_trigger(rt),
            left_x,
            left_y,
            right_x,
            right_y,
        }
    }

    pub fn to_xinput(self) -> XGamepad {
        XGamepad {
            buttons: XButtons(self.buttons),
            left_trigger: self.left_trigger,
            right_trigger: self.right_trigger,
            thumb_lx: to_axis(self.left_x),
            thumb_ly: to_axis(self.left_y),
            thumb_rx: to_axis(self.right_x),
            thumb_ry: to_axis(self.right_y),
        }
    }
}

fn analog_button(gamepad: &Gamepad<'_>, button: Button) -> f32 {
    gamepad
        .button_data(button)
        .map(|data| data.value().clamp(0.0, 1.0))
        .unwrap_or(0.0)
}

fn to_trigger(value: f32) -> u8 {
    (value.clamp(0.0, 1.0) * u8::MAX as f32).round() as u8
}

fn to_axis(value: f32) -> i16 {
    (value.clamp(-1.0, 1.0) * i16::MAX as f32).round() as i16
}

/// Радиальная мёртвая зона с сохранением максимального отклонения.
fn apply_deadzone(x: f32, y: f32, deadzone: f32) -> (f32, f32) {
    let deadzone = deadzone.clamp(0.0, 0.95);
    if deadzone <= 0.0 {
        return (x, y);
    }

    let magnitude = (x * x + y * y).sqrt();
    if magnitude <= deadzone {
        return (0.0, 0.0);
    }

    let scaled = ((magnitude - deadzone) / (1.0 - deadzone)).min(1.0) / magnitude;
    (x * scaled, y * scaled)
}

/// Источник питания / состояние батареи геймпада.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PowerKind {
    /// Бэкенд не сообщает ничего.
    #[default]
    Unknown,
    /// Проводное подключение, батареи нет.
    Wired,
    /// Идёт зарядка.
    Charging,
    /// Работает от батареи.
    Discharging,
    /// Батарея полностью заряжена.
    Charged,
}

/// Заряд геймпада в удобном для интерфейса виде.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Battery {
    pub kind: PowerKind,
    pub percent: Option<u8>,
    /// Значение приблизительное (например, по Bluetooth).
    pub approximate: bool,
}

impl Battery {
    /// Читает состояние питания через gilrs (Windows: WGI battery report).
    pub fn read(gamepad: &Gamepad<'_>) -> Self {
        let (kind, percent) = match gamepad.power_info() {
            PowerInfo::Unknown => (PowerKind::Unknown, None),
            PowerInfo::Wired => (PowerKind::Wired, None),
            PowerInfo::Charging(level) => (PowerKind::Charging, Some(level.min(100))),
            PowerInfo::Discharging(level) => (PowerKind::Discharging, Some(level.min(100))),
            PowerInfo::Charged => (PowerKind::Charged, Some(100)),
        };

        // Проценты WGI приходят только от беспроводных геймпадов.
        let approximate = matches!(
            kind,
            PowerKind::Charging | PowerKind::Discharging | PowerKind::Charged
        );

        Self {
            kind,
            percent,
            approximate,
        }
    }

    /// «85%» или «~85%» — тильда, если уровень приблизительный.
    fn level(&self, level: u8) -> String {
        if self.approximate && self.kind != PowerKind::Charged {
            format!("~{level}%")
        } else {
            format!("{level}%")
        }
    }

    /// Короткая подпись: «85%», «85% (заряжается)», «USB», «нет данных».
    pub fn short(&self) -> String {
        match self.kind {
            PowerKind::Wired => "USB".to_owned(),
            PowerKind::Charging => match self.percent {
                Some(level) => format!("{} (заряжается)", self.level(level)),
                None => "заряжается".to_owned(),
            },
            PowerKind::Discharging => match self.percent {
                Some(level) => self.level(level),
                None => "от батареи".to_owned(),
            },
            PowerKind::Charged => "100% (заряжен)".to_owned(),
            PowerKind::Unknown => "нет данных".to_owned(),
        }
    }

    /// Подробное описание для диалогов и журнала.
    pub fn describe(&self) -> String {
        match self.kind {
            PowerKind::Wired => "питание от USB, батарея не требуется".to_owned(),
            PowerKind::Charging => match self.percent {
                Some(level) => format!("заряд {}, заряжается", self.level(level)),
                None => "заряжается".to_owned(),
            },
            PowerKind::Discharging => match self.percent {
                Some(level) => format!("заряд {}, разряжается", self.level(level)),
                None => "работает от батареи".to_owned(),
            },
            PowerKind::Charged => "аккумулятор заряжен (100%)".to_owned(),
            PowerKind::Unknown => "уровень заряда недоступен".to_owned(),
        }
    }

    /// Строка для меню трея.
    pub fn menu_line(&self) -> String {
        match self.kind {
            PowerKind::Wired => "Питание: USB, без батареи".to_owned(),
            _ => format!("Заряд: {}", self.short()),
        }
    }

    /// Уровень заряда, если он известен.
    pub fn percent(&self) -> Option<u8> {
        self.percent
    }

    /// Читает заряд через WGI, а для DualShock 4 / DualSense — из
    /// HID-отчётов, которые фоновый сервис собирает с самого запуска.
    pub fn read_full(gamepad: &Gamepad<'_>) -> Self {
        let wgi = Self::read(gamepad);

        match (gamepad.vendor_id(), gamepad.product_id()) {
            (Some(vendor), Some(product)) if crate::battery::is_supported(vendor, product) => {
                crate::battery::latest(vendor, product).unwrap_or(wgi)
            }
            _ => wgi,
        }
    }
}


/// Описание подключённого геймпада (для выбора и `--list`).
#[derive(Clone, Debug)]
pub struct PadInfo {
    pub name: String,
    pub vendor: Option<u16>,
    pub product: Option<u16>,
    pub mapping: String,
    pub battery: Battery,
}

pub fn pad_info(gamepad: &Gamepad<'_>) -> PadInfo {
    let mapping = match gamepad.mapping_source() {
        gilrs::MappingSource::SdlMappings => "SDL-маппинг",
        gilrs::MappingSource::Driver => "драйвер",
        gilrs::MappingSource::None => "без маппинга",
    };

    PadInfo {
        name: gamepad.name().to_owned(),
        vendor: gamepad.vendor_id(),
        product: gamepad.product_id(),
        mapping: mapping.to_owned(),
        battery: Battery::read_full(gamepad),
    }
}
