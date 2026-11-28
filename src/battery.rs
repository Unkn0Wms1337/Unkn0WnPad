//! Заряд геймпадов, которые Windows не отдаёт через WGI.
//!
//! DualShock 4 и DualSense сообщают уровень батареи в HID-отчётах,
//! но `IGameControllerBatteryInfo` для них часто возвращает ошибку.
//! Здесь мы открываем HID-интерфейс геймпада и читаем один отчёт:
//! Windows дублирует входные отчёты каждому открытому дескриптору,
//! поэтому эмуляция ввода не страдает.

use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::input::{Battery, PowerKind};

const DIGCF_PRESENT: u32 = 0x0000_0002;
const DIGCF_DEVICEINTERFACE: u32 = 0x0000_0010;
const GENERIC_READ: u32 = 0x8000_0000;
const FILE_SHARE_READ: u32 = 0x0000_0001;
const FILE_SHARE_WRITE: u32 = 0x0000_0002;
const OPEN_EXISTING: u32 = 3;
const FILE_FLAG_OVERLAPPED: u32 = 0x4000_0000;
const ERROR_IO_PENDING: u32 = 997;
const WAIT_OBJECT_0: u32 = 0;
const INVALID_HANDLE: isize = -1;

/// GUID_DEVINTERFACE_HID.
const HID_GUID: Guid = Guid {
    data1: 0x4D1E_55B2,
    data2: 0xF16F,
    data3: 0x11CF,
    data4: [0x88, 0xCB, 0x00, 0x11, 0x11, 0x00, 0x00, 0x30],
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Family {
    DualShock4,
    DualSense,
}

#[repr(C)]
struct Guid {
    data1: u32,
    data2: u16,
    data3: u16,
    data4: [u8; 8],
}

#[repr(C)]
struct SpDeviceInterfaceData {
    cb_size: u32,
    interface_class_guid: Guid,
    flags: u32,
    reserved: isize,
}

#[repr(C)]
struct Overlapped {
    internal: usize,
    internal_high: usize,
    offset: u32,
    offset_high: u32,
    event: isize,
}

#[repr(C)]
struct HidAttributes {
    size: u32,
    vendor_id: u16,
    product_id: u16,
    version: u16,
}

#[link(name = "setupapi")]
unsafe extern "system" {
    fn SetupDiGetClassDevsW(
        class: *const Guid,
        enumerator: *const u16,
        parent: isize,
        flags: u32,
    ) -> isize;
    fn SetupDiEnumDeviceInterfaces(
        set: isize,
        dev_info: *const c_void,
        class: *const Guid,
        index: u32,
        data: *mut SpDeviceInterfaceData,
    ) -> i32;
    fn SetupDiGetDeviceInterfaceDetailW(
        set: isize,
        data: *const SpDeviceInterfaceData,
        detail: *mut c_void,
        size: u32,
        required: *mut u32,
        dev_info: *mut c_void,
    ) -> i32;
    fn SetupDiDestroyDeviceInfoList(set: isize) -> i32;
}

#[link(name = "hid")]
unsafe extern "system" {
    fn HidD_GetAttributes(handle: isize, attributes: *mut HidAttributes) -> i32;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateFileW(
        path: *const u16,
        access: u32,
        share: u32,
        security: *const c_void,
        creation: u32,
        flags: u32,
        template: isize,
    ) -> isize;
    fn ReadFile(
        handle: isize,
        buffer: *mut c_void,
        size: u32,
        read: *mut u32,
        overlapped: *mut Overlapped,
    ) -> i32;
    fn CreateEventW(
        attributes: *const c_void,
        manual_reset: i32,
        initial_state: i32,
        name: *const u16,
    ) -> isize;
    fn WaitForSingleObject(handle: isize, milliseconds: u32) -> u32;
    fn GetOverlappedResult(
        handle: isize,
        overlapped: *mut Overlapped,
        transferred: *mut u32,
        wait: i32,
    ) -> i32;
    fn CancelIoEx(handle: isize, overlapped: *const Overlapped) -> i32;
    fn CloseHandle(handle: isize) -> i32;
    fn GetLastError() -> u32;
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

fn family(vendor: u16, product: u16) -> Option<Family> {
    match (vendor, product) {
        // DualShock 4 (включая клоны с этими VID/PID).
        (0x054C, 0x05C4 | 0x09CC) => Some(Family::DualShock4),
        // DualSense и DualSense Edge.
        (0x054C, 0x0CE6 | 0x0DF2) => Some(Family::DualSense),
        _ => None,
    }
}

/// Все HID-интерфейсы, доступные системе.
fn hid_paths() -> Vec<String> {
    let mut paths = Vec::new();

    unsafe {
        let set = SetupDiGetClassDevsW(
            &HID_GUID,
            std::ptr::null(),
            0,
            DIGCF_PRESENT | DIGCF_DEVICEINTERFACE,
        );
        if set == INVALID_HANDLE {
            return paths;
        }

        let mut index = 0u32;
        loop {
            let mut data: SpDeviceInterfaceData = std::mem::zeroed();
            data.cb_size = std::mem::size_of::<SpDeviceInterfaceData>() as u32;

            if SetupDiEnumDeviceInterfaces(set, std::ptr::null(), &HID_GUID, index, &mut data) == 0 {
                break;
            }
            index += 1;

            let mut required = 0u32;
            SetupDiGetDeviceInterfaceDetailW(
                set,
                &data,
                std::ptr::null_mut(),
                0,
                &mut required,
                std::ptr::null_mut(),
            );
            if required == 0 {
                continue;
            }

            let mut buffer = vec![0u8; required as usize];
            let cb_size: u32 = if std::mem::size_of::<usize>() == 8 { 8 } else { 6 };
            std::ptr::copy_nonoverlapping(
                (&cb_size as *const u32).cast::<u8>(),
                buffer.as_mut_ptr(),
                std::mem::size_of::<u32>(),
            );

            if SetupDiGetDeviceInterfaceDetailW(
                set,
                &data,
                buffer.as_mut_ptr().cast(),
                required,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            ) == 0
            {
                continue;
            }

            let text = &buffer[std::mem::size_of::<u32>()..];
            let wide_path: Vec<u16> = text
                .chunks_exact(2)
                .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
                .take_while(|ch| *ch != 0)
                .collect();

            if let Ok(path) = String::from_utf16(&wide_path) {
                paths.push(path);
            }
        }

        SetupDiDestroyDeviceInfoList(set);
    }

    paths
}

/// Открывает устройство и, если VID/PID совпал, читает один входной отчёт.
fn read_device(path: &str, vendor: u16, product: u16, timeout_ms: u32) -> Option<Vec<u8>> {
    let path = wide(path);

    unsafe {
        let handle = CreateFileW(
            path.as_ptr(),
            GENERIC_READ,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            std::ptr::null(),
            OPEN_EXISTING,
            FILE_FLAG_OVERLAPPED,
            0,
        );
        if handle == INVALID_HANDLE {
            return None;
        }

        let mut attributes: HidAttributes = std::mem::zeroed();
        attributes.size = std::mem::size_of::<HidAttributes>() as u32;
        let matched = HidD_GetAttributes(handle, &mut attributes) != 0
            && attributes.vendor_id == vendor
            && attributes.product_id == product;

        if !matched {
            CloseHandle(handle);
            return None;
        }

        let event = CreateEventW(std::ptr::null(), 1, 0, std::ptr::null());
        if event == 0 {
            CloseHandle(handle);
            return None;
        }

        let mut buffer = vec![0u8; 128];
        let mut overlapped: Overlapped = std::mem::zeroed();
        overlapped.event = event;
        let mut read = 0u32;

        let started = ReadFile(
            handle,
            buffer.as_mut_ptr().cast(),
            buffer.len() as u32,
            &mut read,
            &mut overlapped,
        );

        let result = if started != 0 {
            Some(read as usize)
        } else if GetLastError() == ERROR_IO_PENDING {
            if WaitForSingleObject(event, timeout_ms) == WAIT_OBJECT_0 {
                let mut transferred = 0u32;
                if GetOverlappedResult(handle, &mut overlapped, &mut transferred, 0) != 0 {
                    Some(transferred as usize)
                } else {
                    None
                }
            } else {
                CancelIoEx(handle, &overlapped);
                None
            }
        } else {
            None
        };

        CloseHandle(event);
        CloseHandle(handle);

        result
            .filter(|len| *len > 0 && *len <= buffer.len())
            .map(|len| buffer[..len].to_vec())
    }
}

/// Есть ли для этой модели прямой HID-источник заряда.
pub fn is_supported(vendor: u16, product: u16) -> bool {
    family(vendor, product).is_some()
}

/// Один замер заряда. `None`, если геймпад не из известного семейства
/// или не отдал отчёт за отведённое время.
pub fn read_once(vendor: u16, product: u16, timeout_ms: u32) -> Option<Battery> {
    let family = family(vendor, product)?;

    // Сначала USB-интерфейс, потом Bluetooth: порядок не важен,
    // отвечает только реально подключённый.
    for path in hid_paths() {
        let Some(report) = read_device(&path, vendor, product, timeout_ms) else {
            continue;
        };

        if let Some(battery) = parse(family, &report) {
            return Some(battery);
        }
    }

    None
}

fn parse(family: Family, report: &[u8]) -> Option<Battery> {
    let report_id = *report.first()?;

    match family {
        Family::DualShock4 => {
            // 0x01 — USB, 0x11 — Bluetooth; батарея в 30-м байте.
            if !matches!(report_id, 0x01 | 0x11) || report.len() <= 30 {
                return None;
            }

            let raw = report[30];
            let level = raw & 0x0F;
            let charging = raw & 0x10 != 0;
            Some(build(level, charging, false))
        }
        Family::DualSense => {
            // 0x01 — USB, 0x31 — Bluetooth; батарея в 53-м байте.
            if !matches!(report_id, 0x01 | 0x31) || report.len() <= 53 {
                return None;
            }

            let raw = report[53];
            let level = raw & 0x0F;
            let status = raw >> 4;

            Some(match status {
                0x02 => build(level, false, true),
                0x01 => build(level, true, false),
                _ => build(level, false, false),
            })
        }
    }
}

/// Уровень у DualShock/DualSense задан числом 0..10.
fn build(level: u8, charging: bool, charged: bool) -> Battery {
    let percent = (u16::from(level.min(10)) * 10 + 5).min(100) as u8;

    let kind = if charged {
        PowerKind::Charged
    } else if charging {
        PowerKind::Charging
    } else {
        PowerKind::Discharging
    };

    Battery {
        kind,
        percent: Some(percent),
    }
}

/// Фоновое обновление заряда, чтобы не тормозить цикл эмуляции.
pub struct Watcher {
    stop: Arc<AtomicBool>,
    latest: Arc<Mutex<Option<Battery>>>,
}

impl Watcher {
    pub fn start(vendor: Option<u16>, product: Option<u16>) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let latest = Arc::new(Mutex::new(None));

        let (Some(vendor), Some(product)) = (vendor, product) else {
            return Self { stop, latest };
        };
        if family(vendor, product).is_none() {
            return Self { stop, latest };
        }

        let thread_stop = Arc::clone(&stop);
        let thread_latest = Arc::clone(&latest);

        std::thread::spawn(move || {
            while !thread_stop.load(Ordering::Relaxed) {
                if let Some(battery) = read_once(vendor, product, 400) {
                    if let Ok(mut slot) = thread_latest.lock() {
                        *slot = Some(battery);
                    }
                }

                // Спим короткими шагами, чтобы быстро остановиться.
                for _ in 0..20 {
                    if thread_stop.load(Ordering::Relaxed) {
                        return;
                    }
                    std::thread::sleep(Duration::from_millis(100));
                }
            }
        });

        Self { stop, latest }
    }

    pub fn latest(&self) -> Option<Battery> {
        self.latest.lock().ok().and_then(|slot| *slot)
    }
}

impl Drop for Watcher {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}
