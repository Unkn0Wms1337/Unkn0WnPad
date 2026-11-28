//! Диалоги Windows. Консольных окон программа не создаёт никогда.

const MB_OK: u32 = 0x0000_0000;
const MB_OKCANCEL: u32 = 0x0000_0001;
const MB_YESNOCANCEL: u32 = 0x0000_0003;
const MB_TOPMOST: u32 = 0x0004_0000;
const MB_USERICON: u32 = 0x0000_0080;

const IDOK: i32 = 1;
const IDYES: i32 = 6;
const IDNO: i32 = 7;

#[link(name = "user32")]
unsafe extern "system" {
    fn MessageBoxW(hwnd: isize, text: *const u16, caption: *const u16, flags: u32) -> i32;
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

fn show(text: &str, flags: u32) -> i32 {
    let text = wide(text);
    let caption = wide("Unkn0WnPad");
    unsafe { MessageBoxW(0, text.as_ptr(), caption.as_ptr(), flags | MB_TOPMOST) }
}

pub fn info(text: &str) {
    show(text, MB_OK | MB_USERICON);
}

pub fn error(text: &str) {
    show(text, MB_OK | MB_USERICON);
}

/// Да / Отмена.
pub fn confirm(text: &str) -> bool {
    show(text, MB_OKCANCEL | MB_USERICON) == IDOK
}

/// Да / Нет / Отмена: `Some(true)` — да, `Some(false)` — нет, `None` — отмена.
pub fn ask(text: &str) -> Option<bool> {
    match show(text, MB_YESNOCANCEL | MB_USERICON) {
        IDYES => Some(true),
        IDNO => Some(false),
        _ => None,
    }
}
