//! Работа с драйвером ViGEmBus: проверка, запуск службы, скачивание и установка.

use std::ffi::c_void;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const SERVICE: &str = "ViGEmBus";

/// Прямая ссылка на актуальный установщик (запасной вариант).
const FALLBACK_URL: &str =
    "https://github.com/nefarius/ViGEmBus/releases/download/v1.22.0/ViGEmBus_1.22.0_x64_x86_arm64.exe";

/// Служба ViGEmBus зарегистрирована в системе.
pub fn installed() -> bool {
    Command::new("sc")
        .args(["query", SERVICE])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|status| status.success())
        .unwrap_or(false)
}

/// Служба сейчас работает.
pub fn running() -> bool {
    match Command::new("sc").args(["query", SERVICE]).output() {
        Ok(output) => String::from_utf8_lossy(&output.stdout).contains("RUNNING"),
        Err(_) => false,
    }
}

/// Пытается запустить службу (если она остановлена).
pub fn start_service() {
    let _ = Command::new("sc")
        .args(["start", SERVICE])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

fn setup_path() -> PathBuf {
    std::env::temp_dir().join("ViGEmBusSetup.exe")
}

/// Скачивает установщик с GitHub. Возвращает путь к файлу.
pub fn download() -> Result<PathBuf, String> {
    let path = setup_path();
    let _ = std::fs::remove_file(&path);

    let script = format!(
        "[Net.ServicePointManager]::SecurityProtocol='Tls12'; \
         $ProgressPreference='SilentlyContinue'; \
         $url='{FALLBACK_URL}'; \
         try {{ \
            $r=Invoke-RestMethod -Uri 'https://api.github.com/repos/nefarius/ViGEmBus/releases/latest' \
                 -Headers @{{'User-Agent'='XboxPad'}}; \
            $a=@($r.assets) | Where-Object {{ $_.name -like '*.exe' }} | Select-Object -First 1; \
            if ($a) {{ $url=$a.browser_download_url }} \
         }} catch {{ }}; \
         Invoke-WebRequest -Uri $url -OutFile '{}'",
        path.display()
    );

    let status = Command::new("powershell")
        .args([
            "-NoProfile",
            "-ExecutionPolicy",
            "Bypass",
            "-Command",
            &script,
        ])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map_err(|err| format!("Не удалось запустить PowerShell: {err}"))?;

    if !status.success() || !path.exists() {
        return Err("Не удалось скачать драйвер. Проверьте подключение к интернету.".to_owned());
    }

    Ok(path)
}

/// Устанавливает драйвер, запросив права администратора (окно UAC).
pub fn install(path: &PathBuf) -> Result<(), String> {
    let code = shell_execute_runas(path, "/qn /norestart")?;
    match code {
        0 | 3010 | 1641 => Ok(()),
        other => Err(format!(
            "Установщик завершился с кодом {other}. Установите ViGEmBus вручную: \
             https://github.com/nefarius/ViGEmBus/releases"
        )),
    }
}

/// Ждёт, пока служба появится в системе (после установки).
pub fn wait_until_installed() -> bool {
    let started = Instant::now();
    while started.elapsed() < Duration::from_secs(20) {
        if installed() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    false
}

pub fn cleanup() {
    let _ = std::fs::remove_file(setup_path());
}

// --- ShellExecuteW с повышением прав ---

const SEE_MASK_NOCLOSEPROCESS: u32 = 0x40;
const SW_HIDE: i32 = 0;
const INFINITE: u32 = 0xFFFF_FFFF;

#[repr(C)]
#[allow(dead_code)]
struct ShellExecuteInfoW {
    cb_size: u32,
    f_mask: u32,
    hwnd: isize,
    lp_verb: *const u16,
    lp_file: *const u16,
    lp_parameters: *const u16,
    lp_directory: *const u16,
    n_show: i32,
    h_inst_app: isize,
    lp_id_list: *mut c_void,
    lp_class: *const u16,
    hkey_class: isize,
    dw_hot_key: u32,
    h_icon_or_monitor: isize,
    h_process: isize,
}

#[link(name = "shell32")]
unsafe extern "system" {
    fn ShellExecuteExW(info: *mut ShellExecuteInfoW) -> i32;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn WaitForSingleObject(handle: isize, milliseconds: u32) -> u32;
    fn GetExitCodeProcess(handle: isize, code: *mut u32) -> i32;
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Запускает установщик от имени администратора и ждёт его завершения.
fn shell_execute_runas(file: &PathBuf, args: &str) -> Result<u32, String> {
    let verb = wide("runas");
    let file = wide(&file.display().to_string());
    let params = wide(args);

    let mut code = 1u32;

    unsafe {
        // ShellExecuteExW — единственный способ получить код выхода
        // повышенного процесса, поэтому вызываем его ради hProcess.
        let mut info: ShellExecuteInfoW = std::mem::zeroed();
        info.cb_size = std::mem::size_of::<ShellExecuteInfoW>() as u32;
        info.f_mask = SEE_MASK_NOCLOSEPROCESS;
        info.lp_verb = verb.as_ptr();
        info.lp_file = file.as_ptr();
        info.lp_parameters = params.as_ptr();
        info.n_show = SW_HIDE;

        let ok = ShellExecuteExW(&mut info as *mut ShellExecuteInfoW);
        if ok == 0 {
            let err = std::io::Error::last_os_error();
            return Err(format!("Установка отменена или не разрешена ({err})."));
        }

        if info.h_process != 0 {
            WaitForSingleObject(info.h_process, INFINITE);
            GetExitCodeProcess(info.h_process, &mut code);
        } else {
            return Err("Не удалось дождаться установщика.".to_owned());
        }
    }

    Ok(code)
}
