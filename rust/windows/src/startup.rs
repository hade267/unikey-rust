use crate::{
    system,
    win32::{Handle, wide},
};
use std::{
    ffi::c_void,
    io,
    os::windows::{ffi::OsStrExt, process::CommandExt},
    path::Path,
    process::{Command, Stdio},
    ptr,
};

const USER: Handle = -2_147_483_647_isize as Handle; // HKEY_CURRENT_USER
const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const VALUE: &str = "UniKeyRust";
const TASK_NAME: &str = "UniKeyRustStartup";
const MAX_COMMAND: usize = 260;
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[link(name = "advapi32")]
unsafe extern "system" {
    fn RegSetKeyValueW(
        root: Handle,
        path: *const u16,
        name: *const u16,
        kind: u32,
        data: *const c_void,
        bytes: u32,
    ) -> i32;
    fn RegGetValueW(
        root: Handle,
        path: *const u16,
        name: *const u16,
        flags: u32,
        kind: *mut u32,
        data: Handle,
        length: *mut u32,
    ) -> i32;
    fn RegDeleteKeyValueW(root: Handle, path: *const u16, name: *const u16) -> i32;
    #[cfg(test)]
    fn RegDeleteKeyW(root: Handle, path: *const u16) -> i32;
}

pub(crate) fn enabled() -> io::Result<bool> {
    if task_exists() {
        return Ok(true);
    }
    read(RUN).map(|value| value.is_some())
}

pub(crate) fn set(enabled: bool) -> io::Result<()> {
    if enabled {
        let exe = std::env::current_exe()?;
        if system::is_elevated() && create_elevated_task(&exe).is_ok() {
            // Remove legacy HKCU\Run entry so Windows does not attempt a blocked duplicate launch.
            let _ = write(RUN, None);
            return Ok(());
        }
        write(RUN, Some(&command(&exe)?))
    } else {
        let _ = delete_elevated_task();
        write(RUN, None)
    }
}

fn task_exists() -> bool {
    Command::new("schtasks.exe")
        .args(["/Query", "/TN", TASK_NAME])
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

fn create_elevated_task(executable: &Path) -> io::Result<()> {
    let exe_str = executable
        .to_str()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "đường dẫn không hợp lệ"))?;
    let tr = format!("\"{exe_str}\" --startup");
    let status = Command::new("schtasks.exe")
        .args([
            "/Create", "/TN", TASK_NAME, "/SC", "ONLOGON", "/RL", "HIGHEST", "/TR", &tr, "/F",
        ])
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()?;
    if status.success() {
        Ok(())
    } else {
        Err(io::Error::other(
            "không thể tạo tác vụ khởi động nâng quyền",
        ))
    }
}

fn delete_elevated_task() -> io::Result<()> {
    let status = Command::new("schtasks.exe")
        .args(["/Delete", "/TN", TASK_NAME, "/F"])
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()?;
    if status.success() {
        Ok(())
    } else {
        Err(io::Error::other("không thể xóa tác vụ khởi động"))
    }
}

fn command(executable: &Path) -> io::Result<Vec<u16>> {
    let path: Vec<u16> = executable.as_os_str().encode_wide().collect();
    if !executable.is_absolute() || path.iter().any(|&unit| matches!(unit, 0 | 34)) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "đường dẫn UniKey không hợp lệ",
        ));
    }
    let value: Vec<_> = [b'"' as u16]
        .into_iter()
        .chain(path)
        .chain(wide("\" --startup"))
        .collect();
    if value.len() > MAX_COMMAND {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "đường dẫn UniKey quá dài để đăng ký khởi động",
        ));
    }
    Ok(value)
}

fn read(key: &str) -> io::Result<Option<Vec<u16>>> {
    let key = wide(key);
    let name = wide(VALUE);
    let mut data = [0u16; MAX_COMMAND + 1];
    let mut size = std::mem::size_of_val(&data) as u32;
    let status = unsafe {
        RegGetValueW(
            USER,
            key.as_ptr(),
            name.as_ptr(),
            2,
            ptr::null_mut(),
            data.as_mut_ptr().cast(),
            &mut size,
        )
    };
    match status {
        0 => Ok(Some(data[..size as usize / 2].to_vec())),
        2 => Ok(None),
        _ => Err(io::Error::from_raw_os_error(status)),
    }
}

fn write(key: &str, data: Option<&[u16]>) -> io::Result<()> {
    let key = wide(key);
    let name = wide(VALUE);
    let status = if let Some(data) = data {
        unsafe {
            RegSetKeyValueW(
                USER,
                key.as_ptr(),
                name.as_ptr(),
                1,
                data.as_ptr().cast(),
                std::mem::size_of_val(data) as u32,
            )
        }
    } else {
        unsafe { RegDeleteKeyValueW(USER, key.as_ptr(), name.as_ptr()) }
    };
    if status == 0 || (data.is_none() && status == 2) {
        Ok(())
    } else {
        Err(io::Error::from_raw_os_error(status))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn startup_command_round_trips_through_test_registry_key() {
        let key = format!(r"Software\UniKeyRustStartupTest-{}", std::process::id());
        struct Clean(String);
        impl Drop for Clean {
            fn drop(&mut self) {
                unsafe {
                    RegDeleteKeyW(USER, wide(&self.0).as_ptr());
                }
            }
        }
        let _clean = Clean(key.clone());
        let target = Path::new(r"C:\Ứng dụng\UniKey Rust\unikey.exe");
        let encoded = command(target).unwrap();
        assert_eq!(
            String::from_utf16(&encoded).unwrap(),
            "\"C:\\Ứng dụng\\UniKey Rust\\unikey.exe\" --startup\0"
        );
        assert!(command(Path::new("unikey.exe")).is_err());
        assert!(command(Path::new(&format!(r"C:\{}\unikey.exe", "a".repeat(260)))).is_err());
        assert_eq!(read(&key).unwrap(), None);
        write(&key, Some(&encoded)).unwrap();
        assert_eq!(read(&key).unwrap(), Some(encoded));
        write(&key, None).unwrap();
        assert_eq!(read(&key).unwrap(), None);
        write(&key, None).unwrap();
    }
}
