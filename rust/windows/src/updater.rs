//! Self-contained GitHub Releases auto-updater using built-in Windows `winhttp.dll`.
//! Keeps `unikey-rust.exe` a single standalone executable with zero external crates or DLLs.

use crate::win32::{FreeLibrary, GetProcAddress, Handle, LoadLibraryW, NULL, wide};
use std::{
    ffi::c_void,
    fs, io,
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    ptr,
};

pub(crate) const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");
const DEFAULT_REPO: &str = match option_env!("UNIKEY_GITHUB_REPO") {
    Some(repo) => repo,
    None => "hade267/unikey-rust",
};
const ASSET_NAME: &str = "unikey-rust.exe";
const MAX_JSON_BYTES: usize = 256 * 1024;
const MAX_BINARY_BYTES: usize = 32 * 1024 * 1024;
const MIN_BINARY_BYTES: usize = 64 * 1024;
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

const WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY: u32 = 4;
const WINHTTP_ACCESS_TYPE_DEFAULT_PROXY: u32 = 0;
const WINHTTP_FLAG_SECURE: u32 = 0x0080_0000;
const WINHTTP_ADDREQ_FLAG_ADD: u32 = 0x2000_0000;
const WINHTTP_ADDREQ_FLAG_REPLACE: u32 = 0x8000_0000;
const WINHTTP_QUERY_STATUS_CODE: u32 = 19;
const WINHTTP_QUERY_FLAG_NUMBER: u32 = 0x2000_0000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ReleaseInfo {
    pub version: String,
    pub tag: String,
    pub changelog: String,
    pub download_url: String,
    pub html_url: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum CheckResult {
    UpToDate { current: String, latest: String },
    Available(ReleaseInfo),
}

pub(crate) fn active_repo() -> String {
    if let Ok(custom) = std::env::var("UNIKEY_UPDATE_REPO") {
        let trimmed = custom.trim();
        if is_valid_repo_slug(trimmed) {
            return trimmed.to_string();
        }
    }
    DEFAULT_REPO.to_string()
}

fn is_valid_repo_slug(slug: &str) -> bool {
    let Some((owner, repo)) = slug.split_once('/') else {
        return false;
    };
    !owner.is_empty()
        && !repo.is_empty()
        && !repo.contains('/')
        && owner
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
        && repo
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}

pub(crate) fn check_for_update() -> io::Result<CheckResult> {
    let repo = active_repo();
    let url = format!("https://api.github.com/repos/{repo}/releases/latest");
    let body = https_get(
        &url,
        "Accept: application/vnd.github+json\r\nX-GitHub-Api-Version: 2022-11-28\r\n",
        MAX_JSON_BYTES,
    )?;
    let text = String::from_utf8(body)
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "phản hồi GitHub không hợp lệ"))?;
    let release = parse_release_json(&text).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "không đọc được thông tin bản phát hành",
        )
    })?;
    if is_newer_version(CURRENT_VERSION, &release.version) {
        Ok(CheckResult::Available(release))
    } else {
        Ok(CheckResult::UpToDate {
            current: CURRENT_VERSION.to_string(),
            latest: release.version,
        })
    }
}

pub(crate) fn download_and_stage(release: &ReleaseInfo) -> io::Result<PathBuf> {
    let (host, _) = parse_https_url(&release.download_url)?;
    if !is_allowed_download_host(&host) {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "nguồn tải cập nhật không thuộc GitHub",
        ));
    }
    let bytes = https_get(
        &release.download_url,
        "Accept: application/octet-stream\r\n",
        MAX_BINARY_BYTES,
    )?;
    if bytes.len() < MIN_BINARY_BYTES || !bytes.starts_with(b"MZ") {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "tệp cập nhật tải về không phải tệp thực thi Windows hợp lệ",
        ));
    }
    let current = std::env::current_exe()?;
    let staged = staged_path(&current);
    fs::write(&staged, &bytes)?;
    Ok(staged)
}

pub(crate) fn launch_self_replace(staged: &Path) -> io::Result<()> {
    let current = std::env::current_exe()?;
    update_shell_command(
        "ping 127.0.0.1 -n 2 >nul & move /Y \"%UNIKEY_UPD_NEW%\" \"%UNIKEY_UPD_CUR%\" >nul 2>&1 || (ping 127.0.0.1 -n 3 >nul & move /Y \"%UNIKEY_UPD_NEW%\" \"%UNIKEY_UPD_CUR%\" >nul 2>&1) & start \"\" \"%UNIKEY_UPD_CUR%\"",
        &current,
        staged,
    )
        .spawn()?;
    Ok(())
}

fn update_shell_command(script: &str, current: &Path, staged: &Path) -> Command {
    let mut command = Command::new("cmd.exe");
    command
        // cmd.exe does not understand Rust's normal backslash-escaped quotes.
        // /S strips the outer pair; keep the script's inner quotes verbatim.
        // Paths stay in environment variables so shell characters remain data.
        .args(["/D", "/V:OFF", "/S", "/C"])
        .raw_arg(format!("\"{script}\""))
        .env("UNIKEY_UPD_NEW", staged)
        .env("UNIKEY_UPD_CUR", &current)
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    command
}

pub(crate) fn format_changelog_preview(changelog: &str) -> String {
    let trimmed = changelog.trim();
    if trimmed.is_empty() {
        return String::from("(Không có ghi chú thay đổi)");
    }
    let mut out = String::new();
    for (idx, line) in trimmed.lines().enumerate() {
        if idx >= 12 || out.len() >= 520 {
            out.push_str("\n...");
            break;
        }
        if idx > 0 {
            out.push('\n');
        }
        out.push_str(line.trim_end());
    }
    out
}

fn staged_path(current: &Path) -> PathBuf {
    let mut name = current
        .file_name()
        .map(|n| n.to_os_string())
        .unwrap_or_else(|| "unikey-rust.exe".into());
    name.push(".new");
    current.with_file_name(name)
}

fn is_allowed_download_host(host: &str) -> bool {
    let lower = host.to_ascii_lowercase();
    lower == "github.com" || lower == "api.github.com" || lower.ends_with(".githubusercontent.com")
}

fn parse_https_url(url: &str) -> io::Result<(String, String)> {
    let rest = url
        .strip_prefix("https://")
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "chỉ hỗ trợ đường dẫn HTTPS"))?;
    let (host, path) = match rest.find('/') {
        Some(idx) => (&rest[..idx], &rest[idx..]),
        None => (rest, "/"),
    };
    if host.is_empty() || host.contains('@') || host.contains(':') {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "tên miền HTTPS không hợp lệ",
        ));
    }
    Ok((host.to_string(), path.to_string()))
}

pub(crate) fn parse_semver(raw: &str) -> Option<(u32, u32, u32)> {
    let s = raw.trim().trim_start_matches(['v', 'V']);
    let core = s.split(['-', '+']).next()?;
    let mut parts = core.split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next().unwrap_or("0").parse().ok()?;
    let patch = parts.next().unwrap_or("0").parse().ok()?;
    Some((major, minor, patch))
}

pub(crate) fn is_newer_version(current: &str, candidate: &str) -> bool {
    match (parse_semver(current), parse_semver(candidate)) {
        (Some(cur), Some(cand)) => cand > cur,
        _ => false,
    }
}

/// Minimal zero-dependency extractor for GitHub's `/releases/latest` JSON payload.
pub(crate) fn parse_release_json(json: &str) -> Option<ReleaseInfo> {
    let tag = extract_top_level_string(json, "tag_name")?;
    let version = tag.trim().trim_start_matches(['v', 'V']).to_string();
    let html_url = extract_top_level_string(json, "html_url").unwrap_or_default();
    let changelog = extract_top_level_string(json, "body").unwrap_or_default();
    let download_url = extract_asset_download_url(json, ASSET_NAME)?;
    Some(ReleaseInfo {
        version,
        tag,
        changelog,
        download_url,
        html_url,
    })
}

fn extract_top_level_string(json: &str, wanted_key: &str) -> Option<String> {
    let bytes = json.as_bytes();
    let mut i = 0;
    let mut depth = 0usize;
    while i < bytes.len() {
        match bytes[i] {
            b'{' | b'[' => {
                depth += 1;
                i += 1;
            }
            b'}' | b']' => {
                depth = depth.saturating_sub(1);
                i += 1;
            }
            b'"' => {
                let (text, next) = parse_json_string(json, i)?;
                i = skip_ws(bytes, next);
                if depth == 1 && i < bytes.len() && bytes[i] == b':' {
                    i = skip_ws(bytes, i + 1);
                    if text == wanted_key {
                        if i < bytes.len() && bytes[i] == b'"' {
                            return parse_json_string(json, i).map(|(v, _)| v);
                        }
                        return None;
                    }
                }
            }
            _ => i += 1,
        }
    }
    None
}

fn extract_asset_download_url(json: &str, preferred_name: &str) -> Option<String> {
    let assets_slice = find_assets_array(json)?;
    let bytes = assets_slice.as_bytes();
    let mut i = 0;
    let mut fallback: Option<String> = None;
    while i < bytes.len() {
        if bytes[i] == b'{' {
            let end = find_matching_brace(bytes, i)?;
            let obj = &assets_slice[i..=end];
            if let (Some(name), Some(url)) = (
                extract_top_level_string(obj, "name"),
                extract_top_level_string(obj, "browser_download_url"),
            ) {
                if name.eq_ignore_ascii_case(preferred_name) {
                    return Some(url);
                }
                if fallback.is_none() && name.to_ascii_lowercase().ends_with(".exe") {
                    fallback = Some(url);
                }
            }
            i = end + 1;
        } else {
            i += 1;
        }
    }
    fallback
}

fn find_assets_array(json: &str) -> Option<&str> {
    let bytes = json.as_bytes();
    let mut i = 0;
    let mut depth = 0usize;
    while i < bytes.len() {
        match bytes[i] {
            b'{' | b'[' => {
                depth += 1;
                i += 1;
            }
            b'}' | b']' => {
                depth = depth.saturating_sub(1);
                i += 1;
            }
            b'"' => {
                let (key, next) = parse_json_string(json, i)?;
                i = skip_ws(bytes, next);
                if depth == 1 && key == "assets" && i < bytes.len() && bytes[i] == b':' {
                    i = skip_ws(bytes, i + 1);
                    if i < bytes.len() && bytes[i] == b'[' {
                        let end = find_matching_bracket(bytes, i)?;
                        return Some(&json[i..=end]);
                    }
                }
            }
            _ => i += 1,
        }
    }
    None
}

fn find_matching_brace(bytes: &[u8], start: usize) -> Option<usize> {
    find_matching_pair(bytes, start, b'{', b'}')
}

fn find_matching_bracket(bytes: &[u8], start: usize) -> Option<usize> {
    find_matching_pair(bytes, start, b'[', b']')
}

fn find_matching_pair(bytes: &[u8], start: usize, open: u8, close: u8) -> Option<usize> {
    let mut depth = 0usize;
    let mut i = start;
    let mut in_str = false;
    while i < bytes.len() {
        let b = bytes[i];
        if in_str {
            if b == b'\\' {
                i += 2;
                continue;
            }
            if b == b'"' {
                in_str = false;
            }
        } else if b == b'"' {
            in_str = true;
        } else if b == open {
            depth += 1;
        } else if b == close {
            depth -= 1;
            if depth == 0 {
                return Some(i);
            }
        }
        i += 1;
    }
    None
}

fn skip_ws(bytes: &[u8], mut i: usize) -> usize {
    while i < bytes.len() && bytes[i].is_ascii_whitespace() {
        i += 1;
    }
    i
}

fn parse_json_string(src: &str, start: usize) -> Option<(String, usize)> {
    let bytes = src.as_bytes();
    if bytes.get(start) != Some(&b'"') {
        return None;
    }
    let mut out = String::new();
    let mut i = start + 1;
    while i < bytes.len() {
        match bytes[i] {
            b'"' => return Some((out, i + 1)),
            b'\\' => {
                i += 1;
                let esc = *bytes.get(i)?;
                match esc {
                    b'"' => out.push('"'),
                    b'\\' => out.push('\\'),
                    b'/' => out.push('/'),
                    b'b' => out.push('\u{0008}'),
                    b'f' => out.push('\u{000c}'),
                    b'n' => out.push('\n'),
                    b'r' => out.push('\r'),
                    b't' => out.push('\t'),
                    b'u' => {
                        let hex = src.get(i + 1..i + 5)?;
                        let code = u16::from_str_radix(hex, 16).ok()?;
                        i += 4;
                        if (0xd800..=0xdbff).contains(&code)
                            && src.get(i + 1..i + 3) == Some("\\u")
                            && let Some(low_hex) = src.get(i + 3..i + 7)
                            && let Ok(low) = u16::from_str_radix(low_hex, 16)
                            && (0xdc00..=0xdfff).contains(&low)
                        {
                            let cp = 0x10000
                                + ((u32::from(code) - 0xd800) << 10)
                                + (u32::from(low) - 0xdc00);
                            if let Some(ch) = char::from_u32(cp) {
                                out.push(ch);
                            }
                            i += 6;
                        } else if let Some(ch) = char::from_u32(u32::from(code)) {
                            out.push(ch);
                        }
                    }
                    _ => return None,
                }
                i += 1;
            }
            _ => {
                let ch = src[i..].chars().next()?;
                out.push(ch);
                i += ch.len_utf8();
            }
        }
    }
    None
}

type WinHttpOpenFn =
    unsafe extern "system" fn(*const u16, u32, *const u16, *const u16, u32) -> Handle;
type WinHttpSetTimeoutsFn = unsafe extern "system" fn(Handle, i32, i32, i32, i32) -> i32;
type WinHttpConnectFn = unsafe extern "system" fn(Handle, *const u16, u16, u32) -> Handle;
type WinHttpOpenRequestFn = unsafe extern "system" fn(
    Handle,
    *const u16,
    *const u16,
    *const u16,
    *const u16,
    *const *const u16,
    u32,
) -> Handle;
type WinHttpAddRequestHeadersFn = unsafe extern "system" fn(Handle, *const u16, u32, u32) -> i32;
type WinHttpSendRequestFn =
    unsafe extern "system" fn(Handle, *const u16, u32, *const c_void, u32, u32, usize) -> i32;
type WinHttpReceiveResponseFn = unsafe extern "system" fn(Handle, *mut c_void) -> i32;
type WinHttpQueryHeadersFn =
    unsafe extern "system" fn(Handle, u32, *const u16, *mut c_void, *mut u32, *mut u32) -> i32;
type WinHttpQueryDataAvailableFn = unsafe extern "system" fn(Handle, *mut u32) -> i32;
type WinHttpReadDataFn = unsafe extern "system" fn(Handle, *mut c_void, u32, *mut u32) -> i32;
type WinHttpCloseHandleFn = unsafe extern "system" fn(Handle) -> i32;

struct WinHttp {
    module: Handle,
    open: WinHttpOpenFn,
    set_timeouts: WinHttpSetTimeoutsFn,
    connect: WinHttpConnectFn,
    open_request: WinHttpOpenRequestFn,
    add_headers: WinHttpAddRequestHeadersFn,
    send_request: WinHttpSendRequestFn,
    receive_response: WinHttpReceiveResponseFn,
    query_headers: WinHttpQueryHeadersFn,
    query_available: WinHttpQueryDataAvailableFn,
    read_data: WinHttpReadDataFn,
    close: WinHttpCloseHandleFn,
}

impl WinHttp {
    fn load() -> io::Result<Self> {
        let dll = wide("winhttp.dll");
        let module = unsafe { LoadLibraryW(dll.as_ptr()) };
        if module.is_null() {
            return Err(io::Error::last_os_error());
        }
        macro_rules! sym {
            ($name:literal, $ty:ty) => {{
                let p = unsafe { GetProcAddress(module, $name.as_ptr().cast()) };
                if p.is_null() {
                    unsafe {
                        FreeLibrary(module);
                    }
                    return Err(io::Error::other("không nạp được winhttp.dll"));
                }
                unsafe { std::mem::transmute::<Handle, $ty>(p) }
            }};
        }
        Ok(Self {
            module,
            open: sym!(c"WinHttpOpen", WinHttpOpenFn),
            set_timeouts: sym!(c"WinHttpSetTimeouts", WinHttpSetTimeoutsFn),
            connect: sym!(c"WinHttpConnect", WinHttpConnectFn),
            open_request: sym!(c"WinHttpOpenRequest", WinHttpOpenRequestFn),
            add_headers: sym!(c"WinHttpAddRequestHeaders", WinHttpAddRequestHeadersFn),
            send_request: sym!(c"WinHttpSendRequest", WinHttpSendRequestFn),
            receive_response: sym!(c"WinHttpReceiveResponse", WinHttpReceiveResponseFn),
            query_headers: sym!(c"WinHttpQueryHeaders", WinHttpQueryHeadersFn),
            query_available: sym!(c"WinHttpQueryDataAvailable", WinHttpQueryDataAvailableFn),
            read_data: sym!(c"WinHttpReadData", WinHttpReadDataFn),
            close: sym!(c"WinHttpCloseHandle", WinHttpCloseHandleFn),
        })
    }
}

impl Drop for WinHttp {
    fn drop(&mut self) {
        unsafe {
            FreeLibrary(self.module);
        }
    }
}

struct HttpHandle<'a>(&'a WinHttp, Handle);

impl Drop for HttpHandle<'_> {
    fn drop(&mut self) {
        if !self.1.is_null() {
            unsafe {
                (self.0.close)(self.1);
            }
        }
    }
}

fn https_get(url: &str, headers: &str, max_bytes: usize) -> io::Result<Vec<u8>> {
    let (host, path) = parse_https_url(url)?;
    let http = WinHttp::load()?;
    let agent = wide(&format!("UniKey-Rust/{CURRENT_VERSION}"));
    let mut session = unsafe {
        (http.open)(
            agent.as_ptr(),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            ptr::null(),
            ptr::null(),
            0,
        )
    };
    if session.is_null() {
        session = unsafe {
            (http.open)(
                agent.as_ptr(),
                WINHTTP_ACCESS_TYPE_DEFAULT_PROXY,
                ptr::null(),
                ptr::null(),
                0,
            )
        };
    }
    if session.is_null() {
        return Err(io::Error::last_os_error());
    }
    let session = HttpHandle(&http, session);
    unsafe {
        (http.set_timeouts)(session.1, 5_000, 8_000, 15_000, 30_000);
    }

    let host_w = wide(&host);
    let conn = unsafe { (http.connect)(session.1, host_w.as_ptr(), 443, 0) };
    if conn.is_null() {
        return Err(io::Error::last_os_error());
    }
    let conn = HttpHandle(&http, conn);

    let verb = wide("GET");
    let path_w = wide(&path);
    let req = unsafe {
        (http.open_request)(
            conn.1,
            verb.as_ptr(),
            path_w.as_ptr(),
            ptr::null(),
            ptr::null(),
            ptr::null(),
            WINHTTP_FLAG_SECURE,
        )
    };
    if req.is_null() {
        return Err(io::Error::last_os_error());
    }
    let req = HttpHandle(&http, req);

    if !headers.is_empty() {
        let hdr_w = wide(headers);
        unsafe {
            (http.add_headers)(
                req.1,
                hdr_w.as_ptr(),
                (hdr_w.len() - 1) as u32,
                WINHTTP_ADDREQ_FLAG_ADD | WINHTTP_ADDREQ_FLAG_REPLACE,
            );
        }
    }

    if unsafe { (http.send_request)(req.1, ptr::null(), 0, ptr::null(), 0, 0, 0) } == 0
        || unsafe { (http.receive_response)(req.1, NULL) } == 0
    {
        return Err(io::Error::last_os_error());
    }

    let mut status: u32 = 0;
    let mut status_len = std::mem::size_of::<u32>() as u32;
    let mut idx: u32 = 0;
    if unsafe {
        (http.query_headers)(
            req.1,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            ptr::null(),
            ptr::from_mut(&mut status).cast(),
            &mut status_len,
            &mut idx,
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    if status != 200 {
        return Err(io::Error::other(format!("máy chủ trả mã HTTP {status}")));
    }

    let mut out = Vec::new();
    loop {
        let mut avail: u32 = 0;
        if unsafe { (http.query_available)(req.1, &mut avail) } == 0 {
            return Err(io::Error::last_os_error());
        }
        if avail == 0 {
            break;
        }
        if out.len().saturating_add(avail as usize) > max_bytes {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "kích thước tệp cập nhật vượt giới hạn cho phép",
            ));
        }
        let start = out.len();
        out.resize(start + avail as usize, 0);
        let mut read: u32 = 0;
        if unsafe { (http.read_data)(req.1, out[start..].as_mut_ptr().cast(), avail, &mut read) }
            == 0
        {
            return Err(io::Error::last_os_error());
        }
        out.truncate(start + read as usize);
        if read == 0 {
            break;
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn update_shell_preserves_quotes_and_literal_path_characters() {
        let current = Path::new(r"C:\Apps & Tools\100%ready!\unikey-rust.exe");
        let staged = staged_path(current);
        let output = update_shell_command(
            "echo \"%UNIKEY_UPD_NEW%\" & echo \"%UNIKEY_UPD_CUR%\"",
            current,
            &staged,
        )
        .stdout(Stdio::piped())
        .output()
        .unwrap();
        assert!(output.status.success());
        let stdout = String::from_utf8(output.stdout).unwrap();
        let lines: Vec<_> = stdout.lines().map(str::trim).collect();
        assert_eq!(
            lines,
            [
                format!("\"{}\"", staged.display()),
                format!("\"{}\"", current.display())
            ]
        );
    }

    #[test]
    fn update_shell_replaces_and_relaunches_a_path_with_spaces() {
        let dir = std::env::temp_dir().join(format!(
            "unikey updater {} & 100%ready! Ứng dụng",
            std::process::id()
        ));
        fs::create_dir_all(&dir).unwrap();
        let current = dir.join("updated app.exe");
        let staged = staged_path(&current);
        let fixture = PathBuf::from(std::env::var_os("SystemRoot").unwrap())
            .join("System32")
            .join("whoami.exe");
        let expected = Command::new(&fixture).output().unwrap();
        assert!(expected.status.success());
        fs::write(&current, b"old version").unwrap();
        fs::copy(&fixture, &staged).unwrap();
        // /B /WAIT keeps the harmless executable fixture hidden and captures its output.
        let output = update_shell_command(
            "move /Y \"%UNIKEY_UPD_NEW%\" \"%UNIKEY_UPD_CUR%\" >nul 2>&1 && start \"\" /B /WAIT \"%UNIKEY_UPD_CUR%\"",
            &current,
            &staged,
        )
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .unwrap();
        let staged_exists = staged.exists();
        fs::remove_dir_all(&dir).unwrap();
        assert!(output.status.success(), "{output:?}");
        assert!(!staged_exists, "staged update was not moved");
        assert_eq!(
            output.stdout, expected.stdout,
            "updated executable did not run: {output:?}"
        );
    }

    #[test]
    fn semver_comparison_handles_v_prefix_and_prerelease() {
        assert_eq!(parse_semver("v1.2.3"), Some((1, 2, 3)));
        assert_eq!(parse_semver("0.1.0-beta.1"), Some((0, 1, 0)));
        assert!(is_newer_version("0.1.0", "v0.1.1"));
        assert!(is_newer_version("0.1.0", "0.2.0"));
        assert!(is_newer_version("0.9.9", "1.0.0"));
        assert!(!is_newer_version("0.2.0", "v0.2.0"));
        assert!(!is_newer_version("0.2.0", "v0.1.9"));
    }

    #[test]
    fn parses_github_release_json_and_picks_unikey_rust_asset() {
        let sample = r###"{
            "url": "https://api.github.com/repos/hade267/unikey-rust/releases/1",
            "html_url": "https://github.com/hade267/unikey-rust/releases/tag/v0.2.0",
            "tag_name": "v0.2.0",
            "name": "UniKey Rust v0.2.0",
            "body": "## Thay \u0111\u1ed5i\r\n- S\u1eeda l\u1ed7i g\u00f5\r\n- T\u1ef1 \u0111\u1ed9ng c\u1eadp nh\u1eadt",
            "assets": [
                {
                    "name": "SHA256SUMS.txt",
                    "browser_download_url": "https://github.com/hade267/unikey-rust/releases/download/v0.2.0/SHA256SUMS.txt"
                },
                {
                    "name": "unikey-rust.exe",
                    "browser_download_url": "https://github.com/hade267/unikey-rust/releases/download/v0.2.0/unikey-rust.exe"
                }
            ]
        }"###;
        let parsed = parse_release_json(sample).unwrap();
        assert_eq!(parsed.tag, "v0.2.0");
        assert_eq!(parsed.version, "0.2.0");
        assert_eq!(
            parsed.download_url,
            "https://github.com/hade267/unikey-rust/releases/download/v0.2.0/unikey-rust.exe"
        );
        assert!(parsed.changelog.contains("Thay đổi"));
        assert!(parsed.changelog.contains("Tự động cập nhật"));
    }

    #[test]
    fn validates_github_hosts_and_repo_slugs() {
        assert!(is_valid_repo_slug("hade267/unikey-rust"));
        assert!(!is_valid_repo_slug("hade267/unikey-rust/extra"));
        assert!(!is_valid_repo_slug("invalid slug"));
        assert!(is_allowed_download_host("github.com"));
        assert!(is_allowed_download_host("objects.githubusercontent.com"));
        assert!(!is_allowed_download_host("evil-github.com"));
    }
}
