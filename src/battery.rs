//! Заряд геймпадов, которые Windows не отдаёт через WGI.
//!
//! DualShock 4 и DualSense сообщают уровень батареи в HID-отчётах.
//! Windows открывает такой геймпад через WGI в «упрощённом» режиме,
//! поэтому HID-дескриптор нужно открыть раньше WGI и держать открытым:
//! тогда контроллер продолжает присылать полные отчёты с зарядом.
//!
//! Сервис запускается в самом начале работы программы, до `Gilrs::new()`,
//! и читает отчёты в фоновых потоках.

use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::sync::{LazyLock, Mutex};

use crate::input::{Battery, PowerKind};

const DIGCF_PRESENT: u32 = 0x0000_0002;
const DIGCF_DEVICEINTERFACE: u32 = 0x0000_0010;
const GENERIC_READ: u32 = 0x8000_0000;
const FILE_SHARE_READ: u32 = 0x0000_0001;
const FILE_SHARE_WRITE: u32 = 0x0000_0002;
const OPEN_EXISTING: u32 = 3;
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
struct HidAttributes {
    size: u32,
    vendor_id: u16,
    product_id: u16,
    version: u16,
}

#[repr(C)]
struct HidpCaps {
    usage: u16,
    usage_page: u16,
    input_report_byte_length: u16,
    output_report_byte_length: u16,
    feature_report_byte_length: u16,
    reserved: [u16; 17],
    number_link_collection_nodes: u16,
    number_input_button_caps: u16,
    number_input_value_caps: u16,
    number_input_data_indices: u16,
    number_output_button_caps: u16,
    number_output_value_caps: u16,
    number_output_data_indices: u16,
    number_feature_button_caps: u16,
    number_feature_value_caps: u16,
    number_feature_data_indices: u16,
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
    fn HidD_GetPreparsedData(handle: isize, data: *mut isize) -> i32;
    fn HidD_FreePreparsedData(data: isize) -> i32;
    fn HidP_GetCaps(data: isize, caps: *mut HidpCaps) -> i32;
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
        overlapped: *mut c_void,
    ) -> i32;
    fn CloseHandle(handle: isize) -> i32;
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

fn family(vendor: u16, product: u16) -> Option<Family> {
    match (vendor, product) {
        // DualShock 4 (включая совместимые геймпады с этими VID/PID).
        (0x054C, 0x05C4 | 0x09CC) => Some(Family::DualShock4),
        // DualSense и DualSense Edge.
        (0x054C, 0x0CE6 | 0x0DF2) => Some(Family::DualSense),
        _ => None,
    }
}

/// Есть ли для этой модели прямой HID-источник заряда.
pub fn is_supported(vendor: u16, product: u16) -> bool {
    family(vendor, product).is_some()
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

/// Открывает HID-устройство и возвращает дескриптор, длину входного отчёта
/// и VID/PID. `None`, если устройство открыть не удалось.
fn open_input(path: &str) -> Option<(isize, usize, u16, u16)> {
    let path = wide(path);

    unsafe {
        let handle = CreateFileW(
            path.as_ptr(),
            GENERIC_READ,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            std::ptr::null(),
            OPEN_EXISTING,
            0,
            0,
        );
        if handle == INVALID_HANDLE {
            return None;
        }

        let mut attributes: HidAttributes = std::mem::zeroed();
        attributes.size = std::mem::size_of::<HidAttributes>() as u32;
        if HidD_GetAttributes(handle, &mut attributes) == 0 {
            CloseHandle(handle);
            return None;
        }

        let mut preparsed = 0isize;
        if HidD_GetPreparsedData(handle, &mut preparsed) == 0 {
            CloseHandle(handle);
            return None;
        }

        let mut caps: HidpCaps = std::mem::zeroed();
        let status = HidP_GetCaps(preparsed, &mut caps);
        HidD_FreePreparsedData(preparsed);

        if status < 0 || caps.input_report_byte_length == 0 {
            CloseHandle(handle);
            return None;
        }

        Some((
            handle,
            usize::from(caps.input_report_byte_length),
            attributes.vendor_id,
            attributes.product_id,
        ))
    }
}

struct Service {
    started: bool,
    opened: HashSet<String>,
    /// Ключ — (VID, PID, приблизительное ли значение).
    latest: HashMap<(u16, u16, bool), Battery>,
}

static SERVICE: LazyLock<Mutex<Service>> = LazyLock::new(|| {
    Mutex::new(Service {
        started: false,
        opened: HashSet::new(),
        latest: HashMap::new(),
    })
});

/// Запускает чтение заряда. Вызывать до создания `Gilrs`: тогда Windows
/// не успевает переключить геймпад в упрощённый режим без батареи.
pub fn start() {
    let mut service = match SERVICE.lock() {
        Ok(service) => service,
        Err(_) => return,
    };

    if service.started {
        return;
    }
    service.started = true;
    drop(service);

    scan();

    std::thread::spawn(|| {
        loop {
            std::thread::sleep(std::time::Duration::from_secs(3));
            scan();
        }
    });
}

/// Последний известный заряд для модели геймпада. Если геймпад подключён
/// и по USB, и по Bluetooth, точное USB-значение важнее приблизительного.
pub fn latest(vendor: u16, product: u16) -> Option<Battery> {
    let service = SERVICE.lock().ok()?;

    service
        .latest
        .get(&(vendor, product, false))
        .or_else(|| service.latest.get(&(vendor, product, true)))
        .copied()
}

/// Ищет новые подключённые геймпады и запускает для них чтение.
fn scan() {
    let paths = hid_paths();

    for path in paths {
        let mut service = match SERVICE.lock() {
            Ok(service) => service,
            Err(_) => return,
        };

        if service.opened.contains(&path) {
            continue;
        }
        service.opened.insert(path.clone());
        drop(service);

        let Some((handle, length, vendor, product)) = open_input(&path) else {
            forget(&path);
            continue;
        };

        if family(vendor, product).is_none() {
            unsafe { CloseHandle(handle) };
            forget(&path);
            continue;
        }

        let thread_path = path.clone();
        std::thread::spawn(move || {
            read_device(handle, length, vendor, product);
            forget(&thread_path);
        });
    }
}

fn forget(path: &str) {
    if let Ok(mut service) = SERVICE.lock() {
        service.opened.remove(path);
    }
}

/// Читает отчёты устройства, пока оно подключено.
fn read_device(handle: isize, length: usize, vendor: u16, product: u16) {
    let mut buffer = vec![0u8; length.max(64)];
    let mut last: Option<Battery> = None;

    loop {
        let mut read = 0u32;
        let ok = unsafe {
            ReadFile(
                handle,
                buffer.as_mut_ptr().cast(),
                buffer.len() as u32,
                &mut read,
                std::ptr::null_mut(),
            )
        };

        if ok == 0 || read == 0 {
            break;
        }

        let report = &buffer[..usize::try_from(read).unwrap_or(0).min(buffer.len())];
        let Some(battery) = parse(vendor, product, report) else {
            continue;
        };
        if Some(battery) == last {
            continue;
        }
        last = Some(battery);

        if let Ok(mut service) = SERVICE.lock() {
            service
                .latest
                .insert((vendor, product, battery.approximate), battery);
        }
    }

    // Устройство отключилось: убираем его показание.
    if let Some(battery) = last
        && let Ok(mut service) = SERVICE.lock()
    {
        service
            .latest
            .remove(&(vendor, product, battery.approximate));
    }

    unsafe { CloseHandle(handle) };
}

fn parse(vendor: u16, product: u16, report: &[u8]) -> Option<Battery> {
    let family = family(vendor, product)?;
    let report_id = *report.first()?;

    match family {
        Family::DualShock4 => {
            // 0x01 — USB, 0x11 — Bluetooth; батарея в 30-м байте.
            if report_id == 0x01 && report.len() > 30 {
                return ds4_battery(report[30], false);
            }

            // Некоторые геймпады в Bluetooth-режиме добавляют два байта
            // после идентификатора отчёта: тогда заряд лежит в 32-м байте.
            if matches!(report_id, 0x11..=0x19) && report.len() > 30 {
                if let Some(battery) = ds4_battery(report[30], true) {
                    return Some(battery);
                }
                if report.len() > 32 {
                    return ds4_battery(report[32], true);
                }
            }

            None
        }
        Family::DualSense => {
            // 0x01 — USB, 0x31 — Bluetooth; батарея в 53-м байте.
            if !matches!(report_id, 0x01 | 0x31) || report.len() <= 53 {
                return None;
            }

            let raw = report[53];
            let level = raw & 0x0F;
            let status = raw >> 4;
            let approximate = report_id == 0x31;

            Some(match status {
                0x02 => build(level, false, true, approximate),
                0x01 => build(level, true, false, approximate),
                _ => build(level, false, false, approximate),
            })
        }
    }
}

/// DualShock 4: младшие 4 бита — уровень 0..10, бит 0x10 — идёт зарядка.
fn ds4_battery(raw: u8, approximate: bool) -> Option<Battery> {
    let level = raw & 0x0F;

    // 0 — «нет данных»: так выглядит пустой отчёт без батареи.
    if raw == 0 || level > 10 {
        return None;
    }

    let charging = raw & 0x10 != 0;
    let charged = level == 10 && !charging;

    Some(build(level, charging, charged, approximate))
}

/// Уровень у DualShock/DualSense задан числом 0..10.
fn build(level: u8, charging: bool, charged: bool, approximate: bool) -> Battery {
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
        approximate,
    }
}
