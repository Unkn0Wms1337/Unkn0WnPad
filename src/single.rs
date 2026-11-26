//! Одиночный экземпляр программы (именованный мьютекс Windows).

use std::ffi::c_void;

const ERROR_ALREADY_EXISTS: u32 = 183;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateMutexW(attributes: *mut c_void, owner: i32, name: *const u16) -> isize;
    fn GetLastError() -> u32;
    fn CloseHandle(handle: isize) -> i32;
}

fn mutex_name() -> Vec<u16> {
    "Local\\XboxPad.SingleInstance\0".encode_utf16().collect()
}

/// `true`, если это первый экземпляр. Мьютекс держится до выхода процесса.
pub fn is_first_instance() -> bool {
    let name = mutex_name();

    unsafe {
        let handle = CreateMutexW(std::ptr::null_mut(), 0, name.as_ptr());
        if handle == 0 {
            return true;
        }

        if GetLastError() == ERROR_ALREADY_EXISTS {
            CloseHandle(handle);
            return false;
        }

        true
    }
}

/// Запущен ли уже фоновый экземпляр.
pub fn is_running() -> bool {
    let name = mutex_name();

    unsafe {
        let handle = CreateMutexW(std::ptr::null_mut(), 0, name.as_ptr());
        if handle == 0 {
            return false;
        }
        let exists = GetLastError() == ERROR_ALREADY_EXISTS;
        CloseHandle(handle);
        exists
    }
}
