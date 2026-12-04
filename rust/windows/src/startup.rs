use crate::{
    system,
    win32::{CloseHandle, Handle, wide},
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
const LEGACY_TASK_NAME: &str = "UniKeyRustStartup";
const MAX_COMMAND: usize = 260;
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[link(name = "advapi32")]
unsafe extern "system" {
    fn OpenProcessToken(process: Handle, access: u32, token: *mut Handle) -> i32;
    fn GetTokenInformation(
        token: Handle,
        class: u32,
        info: *mut c_void,
        len: u32,
        needed: *mut u32,
    ) -> i32;
    fn ConvertSidToStringSidW(sid: *const c_void, text: *mut *mut u16) -> i32;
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

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetCurrentProcess() -> Handle;
    fn LocalFree(memory: Handle) -> Handle;
}

fn current_user_sid() -> io::Result<String> {
    let mut token = ptr::null_mut();
    if unsafe { OpenProcessToken(GetCurrentProcess(), 0x0008, &mut token) } == 0 {
        return Err(io::Error::last_os_error());
    }
    let mut needed = 0;
    unsafe { GetTokenInformation(token, 1, ptr::null_mut(), 0, &mut needed) };
    // TokenUser begins with SID_AND_ATTRIBUTES; usize storage provides pointer alignment.
    let mut info = vec![0usize; (needed as usize).div_ceil(std::mem::size_of::<usize>())];
    let ok =
        unsafe { GetTokenInformation(token, 1, info.as_mut_ptr().cast(), needed, &mut needed) };
    let error = io::Error::last_os_error();
    unsafe { CloseHandle(token) };
    if ok == 0 || info.is_empty() {
        return Err(error);
    }
    let sid = info[0] as *const c_void;
    let mut text = ptr::null_mut();
    if unsafe { ConvertSidToStringSidW(sid, &mut text) } == 0 {
        return Err(io::Error::last_os_error());
    }
    let mut len = 0;
    while unsafe { *text.add(len) } != 0 {
        len += 1;
    }
    let value = String::from_utf16(unsafe { std::slice::from_raw_parts(text, len) });
    unsafe { LocalFree(text.cast()) };
    value.map_err(|_| io::Error::other("không đọc được SID người dùng"))
}

fn task_name_for_sid(sid: &str) -> String {
    format!("{LEGACY_TASK_NAME}-{sid}")
}

fn task_owned_by(xml: &str, sid: &str) -> bool {
    let Some(principals) = xml
        .split_once("<Principals>")
        .and_then(|(_, tail)| tail.split_once("</Principals>").map(|(body, _)| body))
    else {
        return false;
    };
    principals
        .split_once("<UserId>")
        .and_then(|(_, tail)| tail.split_once("</UserId>"))
        .is_some_and(|(owner, _)| owner.trim() == sid)
}

fn owned_legacy_task(sid: &str) -> io::Result<Option<String>> {
    Ok(query_task_xml(LEGACY_TASK_NAME)?.filter(|xml| task_owned_by(xml, sid)))
}

pub(crate) fn enabled() -> io::Result<bool> {
    let sid = current_user_sid()?;
    if query_task_xml(&task_name_for_sid(&sid))?.is_some() || owned_legacy_task(&sid)?.is_some() {
        return Ok(true);
    }
    read(RUN).map(|value| value.is_some())
}

/// Migrate only this token user's legacy task; never alter another account's task.
pub(crate) fn sync_if_enabled() {
    if !system::is_elevated() {
        return;
    }
    let _ = sync_current_user();
}

fn sync_current_user() -> io::Result<()> {
    let sid = current_user_sid()?;
    let exe = std::env::current_exe()?;
    let current = query_task_xml(&task_name_for_sid(&sid))?;
    let legacy = owned_legacy_task(&sid)?;
    let configured = current.as_ref().or(legacy.as_ref());
    if let Some(xml) = configured {
        let exe_str = exe
            .to_str()
            .ok_or_else(|| io::Error::other("đường dẫn không hợp lệ"))?;
        let needs_repair = current.is_none()
            || xml.contains("<DisallowStartIfOnBatteries>true</DisallowStartIfOnBatteries>")
            || xml.contains("<StopIfGoingOnBatteries>true</StopIfGoingOnBatteries>")
            || !xml.contains("<ExecutionTimeLimit>PT0S</ExecutionTimeLimit>")
            || !xml.contains("<Delay>PT3S</Delay>")
            || !xml.contains(&xml_escape(exe_str));
        if needs_repair {
            create_elevated_task(&exe, &sid)?;
        }
    } else if read(RUN)?.is_some() {
        create_elevated_task(&exe, &sid)?;
    } else {
        return Ok(());
    }
    if legacy.is_some() {
        delete_task(LEGACY_TASK_NAME)?;
    }
    write(RUN, None)
}

pub(crate) fn set(enabled: bool) -> io::Result<()> {
    let sid = current_user_sid()?;
    if enabled {
        let exe = std::env::current_exe()?;
        if system::is_elevated() {
            create_elevated_task(&exe, &sid)?;
            if owned_legacy_task(&sid)?.is_some() {
                delete_task(LEGACY_TASK_NAME)?;
            }
            return write(RUN, None);
        }
        write(RUN, Some(&command(&exe)?))
    } else {
        disable_with(
            || {
                delete_task(&task_name_for_sid(&sid))?;
                if owned_legacy_task(&sid)?.is_some() {
                    delete_task(LEGACY_TASK_NAME)?;
                }
                Ok(())
            },
            || write(RUN, None),
        )
    }
}

fn disable_with(
    delete: impl FnOnce() -> io::Result<()>,
    clear_run: impl FnOnce() -> io::Result<()>,
) -> io::Result<()> {
    delete()?;
    clear_run()
}

fn task_missing(task_name: &str) -> io::Result<bool> {
    let root = std::env::var_os("SystemRoot")
        .ok_or_else(|| io::Error::other("không tìm thấy SystemRoot"))?;
    match fs::metadata(
        Path::new(&root)
            .join("System32")
            .join("Tasks")
            .join(task_name),
    ) {
        Ok(_) => Ok(false),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(true),
        Err(e) => Err(e),
    }
}

fn query_task_xml(task_name: &str) -> io::Result<Option<String>> {
    let out = Command::new("schtasks.exe")
        .args(["/Query", "/TN", task_name, "/XML"])
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::null())
        .output()?;
    if !out.status.success() {
        if task_missing(task_name)? {
            return Ok(None);
        }
        return Err(io::Error::other("không thể đọc tác vụ khởi động"));
    }
    Ok(Some(String::from_utf8_lossy(&out.stdout).into_owned()))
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
    let task_name = task_name_for_sid(user_id.unwrap_or_default());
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
    <URI>\{task_name}</URI>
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

fn create_elevated_task(executable: &Path, sid: &str) -> io::Result<()> {
    let task_name = task_name_for_sid(sid);
    let xml = build_task_xml(executable, Some(sid))?;
    let xml_path =
        std::env::temp_dir().join(format!("unikey_rust_task_{}.xml", std::process::id()));
    fs::write(&xml_path, encode_utf16le_bom(&xml))?;
    let status = Command::new("schtasks.exe")
        .arg("/Create")
        .arg("/TN")
        .arg(&task_name)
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

fn delete_task(task_name: &str) -> io::Result<()> {
    let status = Command::new("schtasks.exe")
        .args(["/Delete", "/TN", task_name, "/F"])
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()?;
    task_deletion_result(status.success(), || task_missing(task_name))
}

fn task_deletion_result(
    success: bool,
    missing: impl FnOnce() -> io::Result<bool>,
) -> io::Result<()> {
    if success || missing()? {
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
    fn startup_tasks_for_two_accounts_do_not_replace_each_other() {
        let a = build_task_xml(Path::new(r"C:\Apps\unikey.exe"), Some("S-1-5-21-1001")).unwrap();
        let b = build_task_xml(Path::new(r"C:\Apps\unikey.exe"), Some("S-1-5-21-1002")).unwrap();
        assert!(a.contains("<URI>\\UniKeyRustStartup-S-1-5-21-1001</URI>"));
        assert!(b.contains("<URI>\\UniKeyRustStartup-S-1-5-21-1002</URI>"));
    }

    #[test]
    fn failed_task_deletion_does_not_report_disabled() {
        let cleared = std::cell::Cell::new(false);
        let result = disable_with(
            || Err(io::Error::from(io::ErrorKind::PermissionDenied)),
            || {
                cleared.set(true);
                Ok(())
            },
        );
        assert_eq!(result.unwrap_err().kind(), io::ErrorKind::PermissionDenied);
        assert!(!cleared.get());
    }

    #[test]
    fn legacy_migration_requires_principal_sid_not_trigger_or_environment_name() {
        let xml = r#"<Task><Triggers><LogonTrigger><UserId>S-1-5-21-1001</UserId></LogonTrigger></Triggers><Principals><Principal id="Author"><UserId>S-1-5-21-1002</UserId><LogonType>InteractiveToken</LogonType></Principal></Principals></Task>"#;
        assert!(!task_owned_by(xml, "S-1-5-21-1001"));
        assert!(task_owned_by(xml, "S-1-5-21-1002"));
        assert!(!task_owned_by(
            "<Task><Principals><Principal><UserId>PC\\Alice</UserId></Principal></Principals></Task>",
            "S-1-5-21-1001"
        ));
        assert!(!task_owned_by("<Task/>", "S-1-5-21-1001"));
    }

    #[test]
    fn task_deletion_is_idempotent_but_preserves_probe_and_service_failures() {
        assert!(task_deletion_result(false, || Ok(true)).is_ok());
        assert!(task_deletion_result(false, || Ok(false)).is_err());
        assert_eq!(
            task_deletion_result(false, || Err(io::Error::from(
                io::ErrorKind::PermissionDenied
            )))
            .unwrap_err()
            .kind(),
            io::ErrorKind::PermissionDenied
        );
        assert!(
            task_deletion_result(true, || panic!("successful deletion needs no probe")).is_ok()
        );
        let cleared = std::cell::Cell::new(false);
        disable_with(
            || Ok(()),
            || {
                cleared.set(true);
                Ok(())
            },
        )
        .unwrap();
        assert!(cleared.get());
    }

    #[test]
    fn token_sid_can_be_read_without_modifying_startup_configuration() {
        let sid = current_user_sid().unwrap();
        assert!(sid.starts_with("S-1-"));
        assert!(
            sid.bytes()
                .all(|b| b.is_ascii_digit() || b == b'-' || b == b'S')
        );
        let xml = build_task_xml(Path::new(r"C:\Apps\unikey.exe"), Some(&sid)).unwrap();
        assert!(task_owned_by(&xml, &sid));
    }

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
