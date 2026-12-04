use std::{
    collections::BTreeMap,
    ffi::OsString,
    fs,
    io::BufReader,
    os::windows::ffi::OsStringExt,
    path::PathBuf,
    ptr,
    time::{Duration, Instant, SystemTime},
};
use unikey_config::MacroTable;
use unikey_core::{KeyAction, Method, parse_keymap};
use windows::{
    Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_BINARY, RegGetValueW},
    core::PCWSTR,
};

const MAGIC_V1: &[u8] = b"UKRP\x01";
const MAGIC_V2: &[u8] = b"UKRP\x02";
const MAX_VALUE: usize = 70_000;
const REFRESH_INTERVAL: Duration = Duration::from_millis(250);
const SUBKEY: &str = r"Software\UniKeyRust";

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct Settings {
    pub method: Method,
    pub enabled: bool,
    pub modern: bool,
    pub spell_check: bool,
    pub free_marking: bool,
    pub macro_in_english: bool,
    pub macro_enabled: bool,
    pub quick_telex: bool,
    pub macro_file: Option<PathBuf>,
    pub keymap_file: Option<PathBuf>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            method: Method::Telex,
            enabled: true,
            modern: false,
            spell_check: true,
            free_marking: true,
            macro_in_english: false,
            macro_enabled: true,
            quick_telex: false,
            macro_file: None,
            keymap_file: None,
        }
    }
}

impl Settings {
    pub(crate) fn decode(value: &[u8]) -> Option<Self> {
        if let Some(rest) = value.strip_prefix(MAGIC_V2) {
            return Self::decode_v2(rest);
        }
        if let Some(rest) = value.strip_prefix(MAGIC_V1) {
            return Self::decode_v1(rest);
        }
        None
    }

    fn decode_v1(rest: &[u8]) -> Option<Self> {
        let [flags, method, mode, name_len, rest @ ..] = rest else {
            return None;
        };
        let method = decode_method(*method)?;
        if *mode > 2 || *flags > 127 {
            return None;
        }
        let (name, path) = rest.split_at_checked(usize::from(*name_len))?;
        if std::str::from_utf8(name).is_err() {
            return None;
        }
        let macro_file = decode_path_bytes(path)?;
        Some(Self {
            method,
            enabled: flags & 1 != 0,
            modern: flags & 2 != 0,
            spell_check: flags & 16 == 0,
            free_marking: flags & 32 == 0,
            macro_in_english: flags & 64 != 0,
            macro_file,
            ..Self::default()
        })
    }

    fn decode_v2(rest: &[u8]) -> Option<Self> {
        let [f0, f1, method, mode, name_len, rest @ ..] = rest else {
            return None;
        };
        let flags = u16::from_le_bytes([*f0, *f1]);
        if *mode > 2 || flags > 0x07ff {
            return None;
        }
        let method = decode_method(*method)?;
        let (name, rest) = rest.split_at_checked(usize::from(*name_len))?;
        if std::str::from_utf8(name).is_err() {
            return None;
        }
        let (macro_file, rest) = decode_len_path(rest)?;
        let (keymap_file, rest) = decode_len_path(rest)?;
        if !rest.is_empty() {
            return None;
        }
        Some(Self {
            method,
            enabled: flags & 1 != 0,
            modern: flags & (1 << 1) != 0,
            spell_check: flags & (1 << 4) == 0,
            free_marking: flags & (1 << 5) == 0,
            macro_in_english: flags & (1 << 6) != 0,
            macro_enabled: flags & (1 << 7) == 0,
            quick_telex: flags & (1 << 8) != 0,
            macro_file,
            keymap_file,
        })
    }
}

fn decode_method(code: u8) -> Option<Method> {
    match code {
        0 => Some(Method::Telex),
        1 => Some(Method::SimpleTelex),
        2 => Some(Method::Vni),
        3 => Some(Method::Viqr),
        4 => Some(Method::Microsoft),
        _ => None,
    }
}

fn decode_len_path(data: &[u8]) -> Option<(Option<PathBuf>, &[u8])> {
    let [l0, l1, rest @ ..] = data else {
        return None;
    };
    let units = usize::from(u16::from_le_bytes([*l0, *l1]));
    let (raw, tail) = rest.split_at_checked(units * 2)?;
    Some((decode_path_bytes(raw)?, tail))
}

fn decode_path_bytes(path: &[u8]) -> Option<Option<PathBuf>> {
    let (units, remainder) = path.as_chunks::<2>();
    if !remainder.is_empty() {
        return None;
    }
    let wide: Vec<u16> = units.iter().copied().map(u16::from_le_bytes).collect();
    if wide.contains(&0) {
        return None;
    }
    Some((!wide.is_empty()).then(|| OsString::from_wide(&wide).into()))
}

pub(crate) struct SettingsSync {
    current: Settings,
    last_check: Option<Instant>,
    macro_stamp: Option<(PathBuf, Option<SystemTime>, u64)>,
    keymap_stamp: Option<(PathBuf, Option<SystemTime>, u64)>,
    keymap: Option<BTreeMap<char, KeyAction>>,
    locked: bool,
    #[cfg(test)]
    pub(crate) pending: Option<Settings>,
}

impl SettingsSync {
    pub(crate) fn new() -> Self {
        Self {
            current: Settings::default(),
            last_check: None,
            macro_stamp: None,
            keymap_stamp: None,
            keymap: None,
            locked: false,
            #[cfg(test)]
            pending: None,
        }
    }

    #[cfg(test)]
    pub(crate) fn fixed(settings: Settings) -> Self {
        Self {
            current: settings.clone(),
            last_check: Some(Instant::now()),
            macro_stamp: None,
            keymap_stamp: None,
            keymap: None,
            locked: true,
            pending: Some(settings),
        }
    }

    pub(crate) fn invalidate(&mut self) {
        if !self.locked {
            self.last_check = None;
        }
    }

    pub(crate) fn current(&self) -> &Settings {
        &self.current
    }

    pub(crate) fn keymap(&self) -> Option<&BTreeMap<char, KeyAction>> {
        self.keymap.as_ref()
    }

    /// Refreshes settings from `HKCU\Software\UniKeyRust` if stale.
    /// Returns `Some((new_settings, optional_new_macros))` when anything changed.
    pub(crate) fn poll(&mut self) -> Option<(Settings, Option<MacroTable>)> {
        #[cfg(test)]
        if let Some(next) = self.pending.take() {
            return self.refresh(next);
        }
        if self.locked {
            return None;
        }
        let now = Instant::now();
        if self
            .last_check
            .is_some_and(|checked| now.duration_since(checked) < REFRESH_INTERVAL)
        {
            return None;
        }
        self.last_check = Some(now);
        let next = read_registry(SUBKEY).unwrap_or_default();
        self.refresh(next)
    }

    fn refresh(&mut self, next: Settings) -> Option<(Settings, Option<MacroTable>)> {
        let macros = self.refresh_macros(next.macro_file.as_ref());
        let keymap_changed = self.refresh_keymap(next.keymap_file.as_ref());
        if next != self.current || macros.is_some() || keymap_changed {
            self.current = next.clone();
            Some((next, macros))
        } else {
            None
        }
    }

    fn refresh_keymap(&mut self, path: Option<&PathBuf>) -> bool {
        let Some(path) = path else {
            self.keymap_stamp = None;
            return self.keymap.take().is_some();
        };
        let loaded = (|| {
            let meta = fs::metadata(path).ok()?;
            let stamp = (path.clone(), meta.modified().ok(), meta.len());
            if self.keymap_stamp.as_ref() == Some(&stamp) {
                return Some((stamp, None));
            }
            let text = fs::read_to_string(path).ok()?;
            let keys = parse_keymap(&text).ok()?;
            Some((stamp, Some(keys)))
        })();
        match loaded {
            Some((stamp, Some(keys))) => {
                self.keymap_stamp = Some(stamp);
                self.keymap = Some(keys);
                true
            }
            Some((_, None)) => false,
            None => {
                self.keymap_stamp = None;
                self.keymap.take().is_some()
            }
        }
    }

    fn refresh_macros(&mut self, path: Option<&PathBuf>) -> Option<MacroTable> {
        let Some(path) = path else {
            return self.macro_stamp.take().map(|_| MacroTable::default());
        };
        let meta = fs::metadata(path).ok()?;
        let stamp = (path.clone(), meta.modified().ok(), meta.len());
        if self.macro_stamp.as_ref() == Some(&stamp) {
            return None;
        }
        let file = fs::File::open(path).ok()?;
        let table = MacroTable::read(BufReader::new(file)).ok()?;
        self.macro_stamp = Some(stamp);
        Some(table)
    }
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(Some(0)).collect()
}

fn read_registry(subkey: &str) -> Option<Settings> {
    let key = wide(subkey);
    let name = wide("Preferences");
    let mut size = 0u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            PCWSTR(key.as_ptr()),
            PCWSTR(name.as_ptr()),
            RRF_RT_REG_BINARY,
            None,
            None,
            Some(&mut size),
        )
    };
    if status.is_err() || size == 0 || size as usize > MAX_VALUE {
        return None;
    }
    let mut bytes = vec![0u8; size as usize];
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            PCWSTR(key.as_ptr()),
            PCWSTR(name.as_ptr()),
            RRF_RT_REG_BINARY,
            None,
            Some(bytes.as_mut_ptr().cast()),
            Some(&mut size),
        )
    };
    if status.is_err() {
        return None;
    }
    let _ = ptr::null::<u8>();
    Settings::decode(&bytes[..size as usize])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v2(flags: u16, keymap: &str) -> Vec<u8> {
        let mut bytes = Vec::from(MAGIC_V2);
        bytes.extend_from_slice(&flags.to_le_bytes());
        bytes.extend_from_slice(&[0, 0, 0, 0, 0]); // method, mode, charset, macro length
        let units: Vec<_> = keymap.encode_utf16().collect();
        bytes.extend_from_slice(&(units.len() as u16).to_le_bytes());
        for unit in units {
            bytes.extend_from_slice(&unit.to_le_bytes());
        }
        bytes
    }

    #[test]
    fn v2_preserves_macro_quick_telex_and_keymap_preferences() {
        let base = Settings::decode(&v2(1, "")).unwrap();
        assert_ne!(Settings::decode(&v2(1 | (1 << 7), "")).unwrap(), base);
        assert_ne!(Settings::decode(&v2(1 | (1 << 8), "")).unwrap(), base);
        assert_ne!(Settings::decode(&v2(1, r"C:\keys.txt")).unwrap(), base);
    }

    #[test]
    fn decodes_shared_windows_preferences_format() {
        let mut bytes = Vec::from(MAGIC_V1);
        bytes.push(0b0111); // enabled=true, modern=true, hotkey=true, external=false
        bytes.push(2); // VNI
        bytes.push(1); // clipboard_mode=1
        bytes.push(7); // "VNI-WIN"
        bytes.extend_from_slice(b"VNI-WIN");
        for unit in r"C:\Dữ liệu\macro.txt".encode_utf16() {
            bytes.extend_from_slice(&unit.to_le_bytes());
        }
        let parsed = Settings::decode(&bytes).unwrap();
        assert_eq!(parsed.method, Method::Vni);
        assert!(parsed.enabled);
        assert!(parsed.modern);
        assert_eq!(
            parsed.macro_file,
            Some(PathBuf::from(r"C:\Dữ liệu\macro.txt"))
        );

        bytes[4] = 0x80;
        assert!(Settings::decode(&bytes).is_none());

        // V2 format with length-prefixed macro + keymap paths
        let mut v2 = Vec::from(MAGIC_V2);
        v2.extend_from_slice(&0b0000_0000_0100_0011u16.to_le_bytes());
        v2.push(0); // Telex
        v2.push(0); // mode=0
        v2.push(0); // empty charset
        let macro_units: Vec<u16> = r"C:\m.txt".encode_utf16().collect();
        v2.extend_from_slice(&(macro_units.len() as u16).to_le_bytes());
        for unit in macro_units {
            v2.extend_from_slice(&unit.to_le_bytes());
        }
        v2.extend_from_slice(&0u16.to_le_bytes()); // no keymap
        let parsed_v2 = Settings::decode(&v2).unwrap();
        assert_eq!(parsed_v2.method, Method::Telex);
        assert!(parsed_v2.enabled);
        assert!(parsed_v2.modern);
        assert!(parsed_v2.macro_in_english);
        assert_eq!(parsed_v2.macro_file, Some(PathBuf::from(r"C:\m.txt")));
    }
}
