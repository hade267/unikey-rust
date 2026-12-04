use crate::{
    system,
    win32::{Handle, wide},
};
use std::{
    ffi::c_void,
    fs, io,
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

/// Automatically upgrades an existing startup task (or legacy HKCU\Run entry) so
/// battery limits, 72-hour execution timeout, logon delay, and moved executable paths
/// are repaired transparently on launch.
pub(crate) fn sync_if_enabled() {
    if !system::is_elevated() {
        return;
    }
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    if let Some(xml) = query_task_xml() {
        let Some(exe_str) = exe.to_str() else {
            return;
        };
        let needs_repair = xml
            .contains("<DisallowStartIfOnBatteries>true</DisallowStartIfOnBatteries>")
            || xml.contains("<StopIfGoingOnBatteries>true</StopIfGoingOnBatteries>")
            || !xml.contains("<ExecutionTimeLimit>PT0S</ExecutionTimeLimit>")
            || !xml.contains("<Delay>PT3S</Delay>")
            || !xml.contains(&xml_escape(exe_str));
        if needs_repair {
            let _ = create_elevated_task(&exe);
        }
        let _ = write(RUN, None);
    } else if read(RUN).ok().flatten().is_some() && create_elevated_task(&exe).is_ok() {
        let _ = write(RUN, None);
    }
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

fn query_task_xml() -> Option<String> {
    let out = Command::new("schtasks.exe")
        .args(["/Query", "/TN", TASK_NAME, "/XML"])
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&out.stdout).into_owned())
}

fn current_user_id() -> Option<String> {
    let user = std::env::var("USERNAME").ok()?;
    let user = user.trim();
    if user.is_empty() {
        return None;
    }
    if let Ok(domain) = std::env::var("USERDOMAIN") {
        let domain = domain.trim();
        if !domain.is_empty() {
            return Some(format!("{domain}\\{user}"));
        }
    }
    Some(user.to_string())
}

fn xml_escape(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(ch),
        }
    }
    out
}

fn build_task_xml(executable: &Path, user_id: Option<&str>) -> io::Result<String> {
    let exe_str = executable
        .to_str()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "đường dẫn không hợp lệ"))?;
    if !executable.is_absolute() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "đường dẫn UniKey phải là đường dẫn tuyệt đối",
        ));
    }
    let cmd_xml = xml_escape(exe_str);
    let dir_xml = executable
        .parent()
        .and_then(Path::to_str)
        .map(xml_escape)
        .unwrap_or_default();
    let user_tag = user_id
        .map(|u| format!("\n      <UserId>{}</UserId>", xml_escape(u)))
        .unwrap_or_default();
    let workdir_tag = if dir_xml.is_empty() {
        String::new()
    } else {
        format!("\n      <WorkingDirectory>{dir_xml}</WorkingDirectory>")
    };

    Ok(format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo>
    <Description>Khởi động UniKey Rust cùng Windows với quyền quản trị</Description>
    <URI>\{TASK_NAME}</URI>
  </RegistrationInfo>
  <Triggers>
    <LogonTrigger>
      <Enabled>true</Enabled>
      <Delay>PT3S</Delay>{user_tag}
    </LogonTrigger>
  </Triggers>
  <Principals>
    <Principal id="Author">{user_tag}
      <LogonType>InteractiveToken</LogonType>
      <RunLevel>HighestAvailable</RunLevel>
    </Principal>
  </Principals>
  <Settings>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <AllowHardTerminate>false</AllowHardTerminate>
    <StartWhenAvailable>true</StartWhenAvailable>
    <RunOnlyIfNetworkAvailable>false</RunOnlyIfNetworkAvailable>
    <IdleSettings>
      <StopOnIdleEnd>false</StopOnIdleEnd>
      <RestartOnIdle>false</RestartOnIdle>
    </IdleSettings>
    <AllowStartOnDemand>true</AllowStartOnDemand>
    <Enabled>true</Enabled>
    <Hidden>false</Hidden>
    <RunOnlyIfIdle>false</RunOnlyIfIdle>
    <WakeToRun>false</WakeToRun>
    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>
    <Priority>4</Priority>
  </Settings>
  <Actions Context="Author">
    <Exec>
      <Command>{cmd_xml}</Command>
      <Arguments>--startup</Arguments>{workdir_tag}
    </Exec>
  </Actions>
</Task>
"#
    ))
}

fn encode_utf16le_bom(text: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(2 + text.len() * 2);
    out.extend_from_slice(&[0xff, 0xfe]);
    for unit in text.encode_utf16() {
        out.extend_from_slice(&unit.to_le_bytes());
    }
    out
}

fn create_elevated_task(executable: &Path) -> io::Result<()> {
    let user = current_user_id();
    let xml = build_task_xml(executable, user.as_deref())?;
    let xml_path =
        std::env::temp_dir().join(format!("unikey_rust_task_{}.xml", std::process::id()));
    fs::write(&xml_path, encode_utf16le_bom(&xml))?;
    let status = Command::new("schtasks.exe")
        .arg("/Create")
        .arg("/TN")
        .arg(TASK_NAME)
        .arg("/XML")
        .arg(&xml_path)
        .arg("/F")
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    let _ = fs::remove_file(&xml_path);
    match status {
        Ok(s) if s.success() => Ok(()),
        Ok(_) => Err(io::Error::other(
            "không thể tạo tác vụ khởi động nâng quyền",
        )),
        Err(e) => Err(e),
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
        let target = Path::new(r"C:\Ứng dụng\UniKey Rust\unikey-rust.exe");
        let encoded = command(target).unwrap();
        assert_eq!(
            String::from_utf16(&encoded).unwrap(),
            "\"C:\\Ứng dụng\\UniKey Rust\\unikey-rust.exe\" --startup\0"
        );
        assert!(command(Path::new("unikey-rust.exe")).is_err());
        assert!(command(Path::new(&format!(r"C:\{}\unikey.exe", "a".repeat(260)))).is_err());
        assert_eq!(read(&key).unwrap(), None);
        write(&key, Some(&encoded)).unwrap();
        assert_eq!(read(&key).unwrap(), Some(encoded));
        write(&key, None).unwrap();
        assert_eq!(read(&key).unwrap(), None);
        write(&key, None).unwrap();
    }

    #[test]
    fn task_xml_allows_battery_unlimited_runtime_logon_delay_and_escapes_paths() {
        let target = Path::new(r"E:\Apps & Tools\UniKey\unikey-rust.exe");
        let xml = build_task_xml(target, Some(r"PC\nam26")).unwrap();
        assert!(xml.contains("<DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>"));
        assert!(xml.contains("<StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>"));
        assert!(xml.contains("<ExecutionTimeLimit>PT0S</ExecutionTimeLimit>"));
        assert!(xml.contains("<Delay>PT3S</Delay>"));
        assert!(xml.contains("<RunLevel>HighestAvailable</RunLevel>"));
        assert!(xml.contains("<UserId>PC\\nam26</UserId>"));
        assert!(xml.contains("<Command>E:\\Apps &amp; Tools\\UniKey\\unikey-rust.exe</Command>"));
        assert!(xml.contains("<WorkingDirectory>E:\\Apps &amp; Tools\\UniKey</WorkingDirectory>"));
        assert!(xml.contains("<Arguments>--startup</Arguments>"));
        assert!(build_task_xml(Path::new("relative.exe"), None).is_err());
    }
}
