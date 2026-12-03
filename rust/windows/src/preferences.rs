use crate::win32::{Handle, wide};
use std::{
    io,
    os::windows::ffi::{OsStrExt, OsStringExt},
    path::PathBuf,
    ptr,
};
use unikey_core::Method;
use unikey_encoding::Charset;

const USER: Handle = -2_147_483_647_isize as Handle; // HKEY_CURRENT_USER
const MAGIC_V1: &[u8] = b"UKRP\x01";
const MAGIC_V2: &[u8] = b"UKRP\x02";
const MAX_VALUE: usize = 70_000;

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
        data: *const std::ffi::c_void,
        length: u32,
    ) -> i32;
    #[cfg(test)]
    fn RegDeleteKeyW(root: Handle, path: *const u16) -> i32;
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) enum SwitchKey {
    #[default]
    CtrlShift,
    AltZ,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct Preferences {
    pub method: Method,
    pub switch_key: SwitchKey,
    pub enabled: bool,
    pub modern: bool,
    pub external: bool,
    pub spell_check: bool,
    pub free_marking: bool,
    pub macro_enabled: bool,
    pub macro_in_english: bool,
    pub quick_telex: bool,
    pub smart_switch: bool,
    pub expanded: bool,
    pub clipboard_source: Option<Charset>,
    pub clipboard_mode: u8,
    pub macro_file: Option<PathBuf>,
    pub keymap_file: Option<PathBuf>,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            method: Method::Telex,
            switch_key: SwitchKey::CtrlShift,
            enabled: true,
            modern: false,
            external: true,
            spell_check: true,
            free_marking: true,
            macro_enabled: true,
            macro_in_english: false,
            quick_telex: false,
            smart_switch: true,
            expanded: false,
            clipboard_source: None,
            clipboard_mode: 0,
            macro_file: None,
            keymap_file: None,
        }
    }
}

impl Preferences {
    fn encode(&self) -> io::Result<Vec<u8>> {
        let mut result = MAGIC_V2.to_vec();
        let flags: u16 = u16::from(self.enabled)
            | (u16::from(self.modern) << 1)
            | (u16::from(self.switch_key == SwitchKey::AltZ) << 2)
            | (u16::from(self.external) << 3)
            | (u16::from(!self.spell_check) << 4)
            | (u16::from(!self.free_marking) << 5)
            | (u16::from(self.macro_in_english) << 6)
            | (u16::from(!self.macro_enabled) << 7)
            | (u16::from(self.quick_telex) << 8)
            | (u16::from(!self.smart_switch) << 9)
            | (u16::from(self.expanded) << 10);
        result.extend_from_slice(&flags.to_le_bytes());
        result.push(match self.method {
            Method::Telex => 0,
            Method::SimpleTelex => 1,
            Method::Vni => 2,
            Method::Viqr => 3,
            Method::Microsoft => 4,
        });
        result.push(self.clipboard_mode);
        let charset = self
            .clipboard_source
            .and_then(|source| {
                Charset::NAMES
                    .iter()
                    .find(|(_, charset)| *charset == source)
                    .map(|entry| entry.0)
            })
            .unwrap_or("");
        result.push(charset.len() as u8);
        result.extend(charset.as_bytes());
        encode_path(&mut result, self.macro_file.as_deref())?;
        encode_path(&mut result, self.keymap_file.as_deref())?;
        if result.len() > MAX_VALUE {
            return Err(bad("cấu hình vượt giới hạn kích thước"));
        }
        Ok(result)
    }

    fn decode(value: &[u8]) -> io::Result<Self> {
        if let Some(rest) = value.strip_prefix(MAGIC_V2) {
            return Self::decode_v2(rest);
        }
        if let Some(rest) = value.strip_prefix(MAGIC_V1) {
            return Self::decode_v1(rest);
        }
        Err(bad("phiên bản cấu hình không được hỗ trợ"))
    }

    fn decode_v1(rest: &[u8]) -> io::Result<Self> {
        let [flags, method, mode, name_len, rest @ ..] = rest else {
            return Err(bad("cấu hình bị cắt"));
        };
        let method = decode_method(*method)?;
        if *mode > 2 || *flags > 127 {
            return Err(bad("tùy chọn trong cấu hình không hợp lệ"));
        }
        let (name, path) = rest
            .split_at_checked(usize::from(*name_len))
            .ok_or_else(|| bad("cấu hình bị cắt"))?;
        let name = std::str::from_utf8(name).map_err(|_| bad("tên bảng mã không hợp lệ"))?;
        let macro_file = decode_path_bytes(path)?;
        Ok(Self {
            method,
            switch_key: if flags & 4 != 0 {
                SwitchKey::AltZ
            } else {
                SwitchKey::CtrlShift
            },
            enabled: flags & 1 != 0,
            modern: flags & 2 != 0,
            external: flags & 8 != 0,
            spell_check: flags & 16 == 0,
            free_marking: flags & 32 == 0,
            macro_in_english: flags & 64 != 0,
            clipboard_mode: *mode,
            clipboard_source: if name.is_empty() {
                None
            } else {
                Some(name.parse()?)
            },
            macro_file,
            ..Self::default()
        })
    }

    fn decode_v2(rest: &[u8]) -> io::Result<Self> {
        let [f0, f1, method, mode, name_len, rest @ ..] = rest else {
            return Err(bad("cấu hình bị cắt"));
        };
        let flags = u16::from_le_bytes([*f0, *f1]);
        if *mode > 2 || flags > 0x07ff {
            return Err(bad("tùy chọn trong cấu hình không hợp lệ"));
        }
        let method = decode_method(*method)?;
        let (name, rest) = rest
            .split_at_checked(usize::from(*name_len))
            .ok_or_else(|| bad("cấu hình bị cắt"))?;
        let name = std::str::from_utf8(name).map_err(|_| bad("tên bảng mã không hợp lệ"))?;
        let (macro_file, rest) = decode_len_path(rest)?;
        let (keymap_file, rest) = decode_len_path(rest)?;
        if !rest.is_empty() {
            return Err(bad("cấu hình có dữ liệu thừa"));
        }
        Ok(Self {
            method,
            switch_key: if flags & (1 << 2) != 0 {
                SwitchKey::AltZ
            } else {
                SwitchKey::CtrlShift
            },
            enabled: flags & 1 != 0,
            modern: flags & (1 << 1) != 0,
            external: flags & (1 << 3) != 0,
            spell_check: flags & (1 << 4) == 0,
            free_marking: flags & (1 << 5) == 0,
            macro_in_english: flags & (1 << 6) != 0,
            macro_enabled: flags & (1 << 7) == 0,
            quick_telex: flags & (1 << 8) != 0,
            smart_switch: flags & (1 << 9) == 0,
            expanded: flags & (1 << 10) != 0,
            clipboard_mode: *mode,
            clipboard_source: if name.is_empty() {
                None
            } else {
                Some(name.parse()?)
            },
            macro_file,
            keymap_file,
        })
    }
}

fn decode_method(code: u8) -> io::Result<Method> {
    match code {
        0 => Ok(Method::Telex),
        1 => Ok(Method::SimpleTelex),
        2 => Ok(Method::Vni),
        3 => Ok(Method::Viqr),
        4 => Ok(Method::Microsoft),
        _ => Err(bad("kiểu gõ trong cấu hình không hợp lệ")),
    }
}

fn encode_path(out: &mut Vec<u8>, path: Option<&std::path::Path>) -> io::Result<()> {
    let Some(path) = path else {
        out.extend_from_slice(&0u16.to_le_bytes());
        return Ok(());
    };
    let units: Vec<u16> = path.as_os_str().encode_wide().collect();
    let len = u16::try_from(units.len()).map_err(|_| bad("đường dẫn quá dài"))?;
    out.extend_from_slice(&len.to_le_bytes());
    for u in units {
        out.extend_from_slice(&u.to_le_bytes());
    }
    Ok(())
}

fn decode_len_path(data: &[u8]) -> io::Result<(Option<PathBuf>, &[u8])> {
    let [l0, l1, rest @ ..] = data else {
        return Err(bad("cấu hình bị cắt"));
    };
    let units = usize::from(u16::from_le_bytes([*l0, *l1]));
    let (raw, tail) = rest
        .split_at_checked(units * 2)
        .ok_or_else(|| bad("đường dẫn trong cấu hình bị cắt"))?;
    Ok((decode_path_bytes(raw)?, tail))
}

fn decode_path_bytes(raw: &[u8]) -> io::Result<Option<PathBuf>> {
    let (units, remainder) = raw.as_chunks::<2>();
    if !remainder.is_empty() {
        return Err(bad("đường dẫn trong cấu hình bị cắt"));
    }
    let path: Vec<_> = units.iter().copied().map(u16::from_le_bytes).collect();
    if path.contains(&0) {
        return Err(bad("đường dẫn trong cấu hình không hợp lệ"));
    }
    Ok((!path.is_empty()).then(|| std::ffi::OsString::from_wide(&path).into()))
}

pub(crate) struct Store(Vec<u16>);

impl Store {
    pub fn user() -> Self {
        Self(wide(r"Software\UniKeyRust"))
    }

    pub fn load(&self) -> io::Result<Preferences> {
        let name = wide("Preferences");
        let mut size = 0u32;
        let status = unsafe {
            RegGetValueW(
                USER,
                self.0.as_ptr(),
                name.as_ptr(),
                8,
                ptr::null_mut(),
                ptr::null_mut(),
                &mut size,
            )
        };
        match status {
            2 => return Ok(Preferences::default()),
            0 => {}
            _ => return Err(io::Error::from_raw_os_error(status)),
        }
        if size as usize > MAX_VALUE {
            return Err(bad("cấu hình vượt giới hạn kích thước"));
        }
        let mut bytes = vec![0; size as usize];
        let status = unsafe {
            RegGetValueW(
                USER,
                self.0.as_ptr(),
                name.as_ptr(),
                8,
                ptr::null_mut(),
                bytes.as_mut_ptr().cast(),
                &mut size,
            )
        };
        if status != 0 {
            return Err(io::Error::from_raw_os_error(status));
        }
        Preferences::decode(&bytes[..size as usize])
    }

    pub fn save(&self, prefs: &Preferences) -> io::Result<()> {
        let value = prefs.encode()?;
        let name = wide("Preferences");
        let status = unsafe {
            RegSetKeyValueW(
                USER,
                self.0.as_ptr(),
                name.as_ptr(),
                3,
                value.as_ptr().cast(),
                value.len() as u32,
            )
        };
        if status == 0 {
            Ok(())
        } else {
            Err(io::Error::from_raw_os_error(status))
        }
    }
}

fn bad(text: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registry_round_trip_retains_unicode_paths_and_app_settings() {
        let test = Store(wide(&format!(
            r"Software\UniKeyRustTest-{}",
            std::process::id()
        )));
        struct Remove<'a>(&'a Store);
        impl Drop for Remove<'_> {
            fn drop(&mut self) {
                unsafe {
                    RegDeleteKeyW(USER, self.0.0.as_ptr());
                }
            }
        }
        let _remove = Remove(&test);
        assert_eq!(test.load().unwrap(), Preferences::default());
        let prefs = Preferences {
            method: Method::Vni,
            switch_key: SwitchKey::AltZ,
            enabled: false,
            modern: true,
            external: true,
            spell_check: false,
            free_marking: false,
            macro_enabled: false,
            macro_in_english: true,
            quick_telex: true,
            smart_switch: false,
            expanded: true,
            clipboard_source: Some(Charset::VniWin),
            clipboard_mode: 2,
            macro_file: Some(PathBuf::from(r"C:\Dữ liệu\gõ tắt.txt")),
            keymap_file: Some(PathBuf::from(r"C:\Dữ liệu\keymap.txt")),
        };
        test.save(&prefs).unwrap();
        assert_eq!(test.load().unwrap(), prefs);
        let mut invalid = prefs.encode().unwrap();
        invalid[6] = 0xff;
        assert!(Preferences::decode(&invalid).is_err());
    }
}
