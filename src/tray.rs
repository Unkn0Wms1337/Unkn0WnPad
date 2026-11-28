//! Иконка в области уведомлений (system tray) и её меню.

use std::ffi::c_void;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
pub enum Action {
    /// Выбрать геймпад заново.
    Select,
    /// Включить/выключить эмуляцию.
    Toggle,
    /// Включить/выключить автозапуск.
    Autostart,
    /// Открыть журнал.
    OpenLog,
    /// Выход.
    Exit,
}

static HANDLER: Mutex<Option<Box<dyn Fn(Action) + Send>>> = Mutex::new(None);
static ENABLED: AtomicBool = AtomicBool::new(true);
static HWND: AtomicIsize = AtomicIsize::new(0);
static LAST_TIP: Mutex<String> = Mutex::new(String::new());

const TRAY_ID: u32 = 1;
const TIMER_ID: usize = 1;
const TIMER_MS: u32 = 2000;
const WM_APP: u32 = 0x8000;
const TRAY_MSG: u32 = WM_APP + 1;
const WM_DESTROY: u32 = 0x0002;
const WM_TIMER: u32 = 0x0113;
const WM_CONTEXTMENU: u32 = 0x007B;
const WM_LBUTTONDBLCLK: u32 = 0x0203;
const WM_RBUTTONUP: u32 = 0x0205;
const WM_NULL: u32 = 0x0000;

const NIM_ADD: u32 = 0;
const NIM_MODIFY: u32 = 1;
const NIM_DELETE: u32 = 2;
const NIF_MESSAGE: u32 = 1;
const NIF_ICON: u32 = 2;
const NIF_TIP: u32 = 4;
const NIF_INFO: u32 = 0x0010;

const NIIF_WARNING: u32 = 0x0002;

const MF_STRING: u32 = 0;
const MF_GRAYED: u32 = 0x0001;
const MF_DISABLED: u32 = 0x0002;
const MF_CHECKED: u32 = 0x0008;
const MF_SEPARATOR: u32 = 0x0800;
const TPM_RIGHTBUTTON: u32 = 0x0002;
const TPM_NONOTIFY: u32 = 0x0080;
const TPM_RETURNCMD: u32 = 0x0100;

const IDI_APPLICATION: usize = 32512;

const IMAGE_ICON: u32 = 1;
const LR_SHARED: u32 = 0x8000;
const LR_DEFAULTSIZE: u32 = 0x0040;

#[repr(C)]
struct Point {
    x: i32,
    y: i32,
}

#[repr(C)]
struct Msg {
    hwnd: isize,
    message: u32,
    w_param: usize,
    l_param: isize,
    time: u32,
    pt: Point,
    private: u32,
}

#[repr(C)]
struct WndClassW {
    style: u32,
    wnd_proc: usize,
    cls_extra: i32,
    wnd_extra: i32,
    instance: isize,
    icon: isize,
    cursor: isize,
    background: isize,
    menu_name: *const u16,
    class_name: *const u16,
}

#[repr(C)]
struct NotifyIconDataW {
    cb_size: u32,
    hwnd: isize,
    id: u32,
    flags: u32,
    callback_message: u32,
    icon: isize,
    tip: [u16; 128],
    state: u32,
    state_text: [u16; 256],
    info: [u16; 256],
    version: u32,
    info_title: [u16; 64],
    info_flags: u32,
    guid: [u8; 16],
    balloon_icon: isize,
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetModuleHandleW(name: *const u16) -> isize;
}

#[link(name = "user32")]
unsafe extern "system" {
    fn RegisterClassW(class: *const WndClassW) -> u16;
    fn CreateWindowExW(
        ex_style: u32,
        class_name: *const u16,
        title: *const u16,
        style: u32,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        parent: isize,
        menu: isize,
        instance: isize,
        param: *mut c_void,
    ) -> isize;
    fn DefWindowProcW(hwnd: isize, msg: u32, wparam: usize, lparam: isize) -> isize;
    fn DestroyWindow(hwnd: isize) -> i32;
    fn GetMessageW(msg: *mut Msg, hwnd: isize, min: u32, max: u32) -> i32;
    fn TranslateMessage(msg: *const Msg) -> i32;
    fn DispatchMessageW(msg: *const Msg) -> isize;
    fn PostQuitMessage(code: i32);
    fn PostMessageW(hwnd: isize, msg: u32, wparam: usize, lparam: isize) -> i32;
    fn CreatePopupMenu() -> isize;
    fn AppendMenuW(menu: isize, flags: u32, id: usize, text: *const u16) -> i32;
    fn DestroyMenu(menu: isize) -> i32;
    fn TrackPopupMenu(
        menu: isize,
        flags: u32,
        x: i32,
        y: i32,
        reserved: i32,
        hwnd: isize,
        rect: *const c_void,
    ) -> i32;
    fn GetCursorPos(point: *mut Point) -> i32;
    fn SetForegroundWindow(hwnd: isize) -> i32;
    fn SetTimer(hwnd: isize, id: usize, timeout: u32, proc: *const c_void) -> usize;
    fn KillTimer(hwnd: isize, id: usize) -> i32;
    fn LoadIconW(instance: isize, name: *const u16) -> isize;
    fn LoadImageW(
        instance: isize,
        name: *const u16,
        kind: u32,
        width: i32,
        height: i32,
        flags: u32,
    ) -> isize;
}

#[link(name = "shell32")]
unsafe extern "system" {
    fn Shell_NotifyIconW(message: u32, data: *const NotifyIconDataW) -> i32;
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Иконка из ресурса exe (id 1), иначе стандартная.
fn app_icon() -> isize {
    unsafe {
        let instance = GetModuleHandleW(std::ptr::null());
        let icon = LoadImageW(
            instance,
            1 as *const u16,
            IMAGE_ICON,
            0,
            0,
            LR_DEFAULTSIZE | LR_SHARED,
        );
        if icon != 0 {
            return icon;
        }

        LoadIconW(0, IDI_APPLICATION as *const u16)
    }
}

fn icon_data(hwnd: isize) -> NotifyIconDataW {
    let mut data: NotifyIconDataW = unsafe { std::mem::zeroed() };
    data.cb_size = std::mem::size_of::<NotifyIconDataW>() as u32;
    data.hwnd = hwnd;
    data.id = TRAY_ID;
    data.flags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
    data.callback_message = TRAY_MSG;
    data.icon = app_icon();

    for (slot, ch) in data.tip.iter_mut().zip("XboxPad".encode_utf16()) {
        *slot = ch;
    }

    data
}

/// Запускает трей и цикл сообщений. Не возвращается.
pub fn run<F>(handler: F) -> !
where
    F: Fn(Action) + Send + 'static,
{
    *HANDLER.lock().unwrap() = Some(Box::new(handler));

    unsafe {
        let instance = GetModuleHandleW(std::ptr::null());
        let class_name = wide("XboxPadTrayWindow");

        let class = WndClassW {
            style: 0,
            wnd_proc: window_proc as *const () as usize,
            cls_extra: 0,
            wnd_extra: 0,
            instance,
            icon: 0,
            cursor: 0,
            background: 0,
            menu_name: std::ptr::null(),
            class_name: class_name.as_ptr(),
        };
        RegisterClassW(&class);

        let title = wide("XboxPad");
        let hwnd = CreateWindowExW(
            0,
            class_name.as_ptr(),
            title.as_ptr(),
            0,
            0,
            0,
            0,
            0,
            0,
            0,
            instance,
            std::ptr::null_mut(),
        );

        if hwnd == 0 {
            std::process::exit(1);
        }

        HWND.store(hwnd, Ordering::Relaxed);

        let mut data = icon_data(hwnd);
        fill_tip(&mut data);
        if Shell_NotifyIconW(NIM_ADD, &data) == 0 {
            crate::ui::error("Не удалось показать иконку в трее.");
        }

        // Раз в две секунды обновляем подсказку: геймпад мог смениться,
        // а заряд — измениться.
        SetTimer(hwnd, TIMER_ID, TIMER_MS, std::ptr::null());

        let mut msg: Msg = std::mem::zeroed();
        while GetMessageW(&mut msg, 0, 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        KillTimer(hwnd, TIMER_ID);
        Shell_NotifyIconW(NIM_DELETE, &data);
        DestroyWindow(hwnd);
    }

    std::process::exit(0);
}

/// Короткая подсказка у иконки: имя геймпада и заряд.
fn tip_text() -> String {
    let status = crate::engine::status();

    let body = match &status.name {
        Some(name) => format!("Unkn0WnPad — {name}: {}", status.battery.short()),
        None => "Unkn0WnPad — геймпад не найден".to_owned(),
    };

    if ENABLED.load(Ordering::Relaxed) {
        body
    } else {
        format!("{body} · эмуляция выключена")
    }
}

fn fill_tip(data: &mut NotifyIconDataW) {
    let text = tip_text();

    data.tip = [0; 128];
    for (slot, ch) in data.tip.iter_mut().zip(text.encode_utf16()) {
        *slot = ch;
    }

    if let Ok(mut last) = LAST_TIP.lock() {
        *last = text;
    }
}

/// Обновляет подсказку, только если она реально изменилась.
fn refresh_tip() {
    let hwnd = HWND.load(Ordering::Relaxed);
    if hwnd == 0 {
        return;
    }

    let text = tip_text();
    {
        let Ok(mut last) = LAST_TIP.lock() else {
            return;
        };
        if *last == text {
            return;
        }
        *last = text.clone();
    }

    let mut data = icon_data(hwnd);
    for (slot, ch) in data.tip.iter_mut().zip(text.encode_utf16()) {
        *slot = ch;
    }

    unsafe {
        Shell_NotifyIconW(NIM_MODIFY, &data);
    }
}

/// Обновляет галочку в меню и подсказку у иконки.
pub fn set_enabled(value: bool) {
    ENABLED.store(value, Ordering::Relaxed);
    refresh_tip();
}

/// Всплывающее уведомление у иконки (например, «низкий заряд»).
pub fn notify(title: &str, text: &str) {
    let hwnd = HWND.load(Ordering::Relaxed);
    if hwnd == 0 {
        return;
    }

    let mut data = icon_data(hwnd);
    data.flags = NIF_INFO | NIF_ICON;
    data.info_flags = NIIF_WARNING;

    for (slot, ch) in data.info.iter_mut().zip(text.encode_utf16()) {
        *slot = ch;
    }
    for (slot, ch) in data.info_title.iter_mut().zip(title.encode_utf16()) {
        *slot = ch;
    }

    unsafe {
        Shell_NotifyIconW(NIM_MODIFY, &data);
    }
}

unsafe extern "system" fn window_proc(
    hwnd: isize,
    msg: u32,
    wparam: usize,
    lparam: isize,
) -> isize {
    if msg == TRAY_MSG {
        let mouse = (lparam as usize) & 0xFFFF;
        if mouse == WM_RBUTTONUP as usize
            || mouse == WM_CONTEXTMENU as usize
            || mouse == WM_LBUTTONDBLCLK as usize
        {
            unsafe { show_menu(hwnd) };
        }
        return 0;
    }

    if msg == WM_TIMER {
        refresh_tip();
        return 0;
    }

    if msg == WM_DESTROY {
        unsafe { PostQuitMessage(0) };
        return 0;
    }

    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

unsafe fn show_menu(hwnd: isize) {
    unsafe {
        let menu = CreatePopupMenu();

        // Информационные строки: имя геймпада и заряд. Не нажимаются.
        let status = crate::engine::status();
        let pad_line = match &status.name {
            Some(name) => format!("Геймпад: {name}"),
            None => "Геймпад не найден".to_owned(),
        };
        let pad_wide = wide(&pad_line);
        AppendMenuW(
            menu,
            MF_STRING | MF_DISABLED | MF_GRAYED,
            100,
            pad_wide.as_ptr(),
        );

        let battery_line = status.battery.menu_line();
        let battery_wide = wide(&battery_line);
        AppendMenuW(
            menu,
            MF_STRING | MF_DISABLED | MF_GRAYED,
            101,
            battery_wide.as_ptr(),
        );

        AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null());

        let select = wide("Выбрать геймпад…");
        AppendMenuW(menu, MF_STRING, 1, select.as_ptr());

        let toggle = wide("Эмуляция включена");
        let mut flags = MF_STRING;
        if ENABLED.load(Ordering::Relaxed) {
            flags |= MF_CHECKED;
        }
        AppendMenuW(menu, flags, 2, toggle.as_ptr());

        let autostart = wide("Автозапуск");
        let mut flags = MF_STRING;
        if crate::autostart::enabled() {
            flags |= MF_CHECKED;
        }
        AppendMenuW(menu, flags, 3, autostart.as_ptr());

        AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null());

        let log = wide("Открыть журнал");
        AppendMenuW(menu, MF_STRING, 4, log.as_ptr());

        let exit = wide("Выход");
        AppendMenuW(menu, MF_STRING, 5, exit.as_ptr());

        let mut point: Point = std::mem::zeroed();
        GetCursorPos(&mut point);
        SetForegroundWindow(hwnd);

        let command = TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_NONOTIFY,
            point.x,
            point.y,
            0,
            hwnd,
            std::ptr::null(),
        );

        DestroyMenu(menu);
        PostMessageW(hwnd, WM_NULL, 0, 0);

        let action = match command {
            1 => Action::Select,
            2 => Action::Toggle,
            3 => Action::Autostart,
            4 => Action::OpenLog,
            5 => Action::Exit,
            _ => return,
        };

        let handler = HANDLER.lock().unwrap();
        if let Some(handler) = handler.as_ref() {
            handler(action);
        }
    }
}
