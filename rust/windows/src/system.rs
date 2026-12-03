//! Windows platform helpers: Auto Dark Mode, Admin elevation, local date/time
//! macro expansion, and Registry persistence for Smart Switch & Excluded Apps.

use crate::win32::{CloseHandle, Handle, NULL, wide};
use std::{
    collections::{BTreeMap, BTreeSet},
    ffi::c_void,
    io,
    path::PathBuf,
    ptr,
};

const HKEY_CURRENT_USER: Handle = -2_147_483_647_isize as Handle;
const SUBKEY: &str = r"Software\UniKeyRust";
const PERSONALIZE: &str = r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize";

#[repr(C)]
#[derive(Default)]
struct SystemTime {
    year: u16,
    month: u16,
    day_of_week: u16,
    day: u16,
    hour: u16,
    minute: u16,
    second: u16,
    millis: u16,
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetLocalTime(time: *mut SystemTime);
    fn GetCurrentProcess() -> Handle;
}

#[link(name = "advapi32")]
unsafe extern "system" {
    fn RegGetValueW(
        root: Handle,
        path: *const u16,
        name: *const u16,
        flags: u32,
        kind: *mut u32,
        data: Handle,
        length: *mut u32,
    ) -> i32;
    fn RegSetKeyValueW(
        root: Handle,
        path: *const u16,
        name: *const u16,
        kind: u32,
        data: *const c_void,
        bytes: u32,
    ) -> i32;
    fn OpenProcessToken(process: Handle, access: u32, token: *mut Handle) -> i32;
    fn GetTokenInformation(
        token: Handle,
        class: u32,
        info: *mut c_void,
        len: u32,
        return_len: *mut u32,
    ) -> i32;
}

#[link(name = "shell32")]
unsafe extern "system" {
    fn ShellExecuteW(
        hwnd: Handle,
        operation: *const u16,
        file: *const u16,
        parameters: *const u16,
        directory: *const u16,
        show: i32,
    ) -> isize;
}

/// Returns true when Windows is configured for Dark Mode (`AppsUseLightTheme == 0`).
pub(crate) fn is_dark_mode() -> bool {
    let key = wide(PERSONALIZE);
    let name = wide("AppsUseLightTheme");
    let mut value: u32 = 1;
    let mut size = std::mem::size_of::<u32>() as u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            key.as_ptr(),
            name.as_ptr(),
            0x0000_0010, // RRF_RT_REG_DWORD
            ptr::null_mut(),
            ptr::from_mut(&mut value).cast(),
            &mut size,
        )
    };
    status == 0 && value == 0
}

/// Returns true if the current process is already running with Administrator elevation.
pub(crate) fn is_elevated() -> bool {
    let mut token = NULL;
    if unsafe { OpenProcessToken(GetCurrentProcess(), 0x0008, &mut token) } == 0 || token.is_null()
    {
        return false;
    }
    let mut elevation: u32 = 0;
    let mut size: u32 = 0;
    let ok = unsafe {
        GetTokenInformation(
            token,
            20, // TokenElevation
            ptr::from_mut(&mut elevation).cast(),
            std::mem::size_of::<u32>() as u32,
            &mut size,
        )
    } != 0;
    unsafe {
        CloseHandle(token);
    }
    ok && elevation != 0
}

/// Launches a new elevated copy of the current executable via UAC (`runas`).
pub(crate) fn relaunch_as_admin() -> io::Result<()> {
    let exe = std::env::current_exe()?;
    let verb = wide("runas");
    let file: Vec<u16> = exe
        .as_os_str()
        .to_string_lossy()
        .encode_utf16()
        .chain([0])
        .collect();
    let result = unsafe {
        ShellExecuteW(
            NULL,
            verb.as_ptr(),
            file.as_ptr(),
            ptr::null(),
            ptr::null(),
            1, // SW_SHOWNORMAL
        )
    };
    if result <= 32 {
        return Err(io::Error::other(format!(
            "UAC bị từ chối hoặc lỗi ({result})"
        )));
    }
    Ok(())
}

/// Expands `%date%`, `%time%`, `%datetime%`, and `%year%` placeholders using Windows local time.
pub(crate) fn expand_dynamic_vars(text: &str) -> String {
    if !text.contains('%') {
        return text.to_owned();
    }
    let mut st = SystemTime::default();
    unsafe {
        GetLocalTime(&mut st);
    }
    let date = format!("{:02}/{:02}/{:04}", st.day, st.month, st.year);
    let time = format!("{:02}:{:02}", st.hour, st.minute);
    let datetime = format!("{date} {time}");
    let year = format!("{:04}", st.year);
    text.replace("%datetime%", &datetime)
        .replace("%date%", &date)
        .replace("%time%", &time)
        .replace("%year%", &year)
}

pub(crate) fn default_macro_path() -> io::Result<PathBuf> {
    let base = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "không tìm thấy APPDATA"))?;
    Ok(base.join("UniKeyRust").join("macros.txt"))
}

fn read_reg_string(subkey: &str, name: &str) -> Option<String> {
    let key = wide(subkey);
    let name = wide(name);
    let mut bytes: u32 = 0;
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            key.as_ptr(),
            name.as_ptr(),
            2, // RRF_RT_REG_SZ
            ptr::null_mut(),
            NULL,
            &mut bytes,
        )
    };
    if status != 0 || bytes == 0 || bytes > 65_536 {
        return None;
    }
    let mut buf = vec![0u16; (bytes as usize).div_ceil(2)];
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            key.as_ptr(),
            name.as_ptr(),
            2,
            ptr::null_mut(),
            buf.as_mut_ptr().cast(),
            &mut bytes,
        )
    };
    if status != 0 {
        return None;
    }
    let len = buf.iter().position(|&u| u == 0).unwrap_or(buf.len());
    String::from_utf16(&buf[..len]).ok()
}

fn write_reg_string(subkey: &str, name: &str, value: &str) -> io::Result<()> {
    let key = wide(subkey);
    let name = wide(name);
    let data = wide(value);
    let status = unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            key.as_ptr(),
            name.as_ptr(),
            1, // REG_SZ
            data.as_ptr().cast(),
            std::mem::size_of_val(data.as_slice()) as u32,
        )
    };
    if status == 0 {
        Ok(())
    } else {
        Err(io::Error::from_raw_os_error(status))
    }
}

pub(crate) fn load_smart_switch() -> BTreeMap<String, bool> {
    let mut map = BTreeMap::new();
    let Some(raw) = read_reg_string(SUBKEY, "SmartSwitch") else {
        return map;
    };
    for line in raw.lines() {
        if let Some((exe, val)) = line.split_once('=') {
            let exe = exe.trim().to_ascii_lowercase();
            if !exe.is_empty() {
                map.insert(exe, val.trim() == "1");
            }
        }
    }
    map
}

pub(crate) fn save_smart_switch(map: &BTreeMap<String, bool>) -> io::Result<()> {
    let mut out = String::new();
    for (exe, &enabled) in map.iter().take(256) {
        out.push_str(exe);
        out.push('=');
        out.push(if enabled { '1' } else { '0' });
        out.push('\n');
    }
    write_reg_string(SUBKEY, "SmartSwitch", &out)
}

pub(crate) fn load_excluded_apps() -> BTreeSet<String> {
    let mut set = BTreeSet::new();
    let Some(raw) = read_reg_string(SUBKEY, "ExcludedApps") else {
        return set;
    };
    for line in raw.lines() {
        let exe = line.trim().to_ascii_lowercase();
        if !exe.is_empty() {
            set.insert(exe);
        }
    }
    set
}

pub(crate) fn save_excluded_apps(set: &BTreeSet<String>) -> io::Result<()> {
    let mut out = String::new();
    for exe in set.iter().take(256) {
        out.push_str(exe);
        out.push('\n');
    }
    write_reg_string(SUBKEY, "ExcludedApps", &out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expands_dynamic_date_time_placeholders_and_passes_plain_text_through() {
        assert_eq!(expand_dynamic_vars("Việt Nam"), "Việt Nam");
        let out = expand_dynamic_vars("Ngày %date% lúc %time% (%year%)");
        assert!(!out.contains("%date%"));
        assert!(!out.contains("%time%"));
        assert!(!out.contains("%year%"));
        assert!(out.contains('/'));
        assert!(out.contains(':'));
    }
}
