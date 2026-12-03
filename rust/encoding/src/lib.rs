#![forbid(unsafe_code)]

mod reader;
mod tables;

use std::io::{self, BufRead, Write};
use std::str::FromStr;
use std::sync::LazyLock;

use reader::{Decoder, invalid};
use tables::*;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Charset {
    Utf8,
    Unicode,
    UnicodeComposite,
    NcrDecimal,
    NcrHex,
    CString,
    Viqr,
    Utf8Viqr,
    Tcvn3,
    Vps,
    Viscii,
    Bkhcm1,
    VietwareF,
    Isc,
    VniWin,
    Bkhcm2,
    VietwareX,
    VniMac,
    Cp1258,
}

impl Charset {
    pub const NAMES: &[(&str, Self)] = &[
        ("UTF-8", Self::Utf8),
        ("UNICODE", Self::Unicode),
        ("UNI-COMP", Self::UnicodeComposite),
        ("NCR-DEC", Self::NcrDecimal),
        ("NCR-HEX", Self::NcrHex),
        ("UNI-CSTRING", Self::CString),
        ("VIQR", Self::Viqr),
        ("UVIQR", Self::Utf8Viqr),
        ("TCVN3", Self::Tcvn3),
        ("VPS", Self::Vps),
        ("VISCII", Self::Viscii),
        ("BKHCM1", Self::Bkhcm1),
        ("VIETWARE-F", Self::VietwareF),
        ("ISC", Self::Isc),
        ("VNI-WIN", Self::VniWin),
        ("BKHCM2", Self::Bkhcm2),
        ("VIETWARE-X", Self::VietwareX),
        ("VNI-MAC", Self::VniMac),
        ("WINCP-1258", Self::Cp1258),
    ];

    fn legacy(self) -> Option<&'static Legacy> {
        let index = match self {
            Self::Tcvn3 => 0,
            Self::Vps => 1,
            Self::Viscii => 2,
            Self::Bkhcm1 => 3,
            Self::VietwareF => 4,
            Self::Isc => 5,
            Self::VniWin => 6,
            Self::Bkhcm2 => 7,
            Self::VietwareX => 8,
            Self::VniMac => 9,
            Self::Cp1258 => 10,
            _ => return None,
        };
        Some(&LEGACY[index])
    }
}

impl FromStr for Charset {
    type Err = io::Error;

    fn from_str(name: &str) -> io::Result<Self> {
        let alias = match name.to_ascii_uppercase().as_str() {
            "UTF8" => "UTF-8",
            "VNI" => "VNI-WIN",
            "CP1258" | "WINDOWS-1258" => "WINCP-1258",
            "UTF-16" | "UTF-16LE" => "UNICODE",
            _ => name,
        };
        Self::NAMES
            .iter()
            .find(|(label, _)| label.eq_ignore_ascii_case(alias))
            .map(|(_, charset)| *charset)
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidInput,
                    format!("unknown charset: {name}"),
                )
            })
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum LetterCase {
    #[default]
    Preserve,
    Upper,
    Lower,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Options {
    pub case: LetterCase,
    pub remove_marks: bool,
    pub lossy: bool,
    pub viqr_mixed: bool,
}

const UNMAPPED: u16 = u16::MAX;
const ALPHA_COUNT: usize = 186;

struct Legacy {
    encode: &'static [u16; 213],
    single: [u16; 256],
    pair_starters: [bool; 256],
    pairs: Vec<(u16, u16)>,
}

impl Legacy {
    fn build(table: &'static [u16; 213], aliases: Option<&[u16; 213]>, wide: bool) -> Self {
        let mut result = Self {
            encode: table,
            single: [UNMAPPED; 256],
            pair_starters: [false; 256],
            pairs: Vec::new(),
        };
        for (row, is_alias) in [(table, false)]
            .into_iter()
            .chain(aliases.map(|row| (row, true)))
        {
            for (index, &code) in row.iter().enumerate() {
                if code == 0 || (is_alias && code == table[index]) {
                    continue;
                }
                let [lo, hi] = code.to_le_bytes();
                let slot = &mut result.single[usize::from(lo)];
                if hi != 0 {
                    result.pairs.push((code, index as u16));
                    result.pair_starters[usize::from(lo)] = true;
                } else if !wide || *slot == UNMAPPED {
                    *slot = index as u16;
                }
            }
        }
        result.pairs.sort_unstable();
        result.pairs.dedup_by_key(|item| item.0);
        // In the legacy multi-byte formats a trailing mark is not a character.
        for &(code, _) in &result.pairs {
            result.single[usize::from(code >> 8)] = UNMAPPED;
        }
        result
    }

    fn single_char(&self, byte: u8) -> char {
        UNICODE
            .get(usize::from(self.single[usize::from(byte)]))
            .map_or(char::from(byte), |&code| table_char(u32::from(code)))
    }

    fn pair_char(&self, code: u16) -> Option<char> {
        self.pairs
            .binary_search_by_key(&code, |item| item.0)
            .ok()
            .map(|i| table_char(u32::from(UNICODE[usize::from(self.pairs[i].1)])))
    }
}

static LEGACY: LazyLock<[Legacy; 11]> = LazyLock::new(|| {
    [
        Legacy::build(&TCVN3, None, false),
        Legacy::build(&VPS, None, false),
        Legacy::build(&VISCII, None, false),
        Legacy::build(&BKHCM1, None, false),
        Legacy::build(&VIETWARE_F, None, false),
        Legacy::build(&ISC, None, false),
        Legacy::build(&VNI_WIN, None, true),
        Legacy::build(&BKHCM2, None, true),
        Legacy::build(&VIETWARE_X, None, true),
        Legacy::build(&VNI_MAC, None, true),
        Legacy::build(&CP1258, Some(&CP1258_PRE), true),
    ]
});

static UNICODE_INDEX: LazyLock<Vec<(u16, usize)>> = LazyLock::new(|| {
    let mut entries: Vec<_> = UNICODE
        .into_iter()
        .enumerate()
        .map(|(i, ch)| (ch, i))
        .collect();
    entries.sort_unstable();
    entries
});

fn index_of(ch: char) -> Option<usize> {
    let code = u16::try_from(u32::from(ch)).ok()?;
    UNICODE_INDEX
        .binary_search_by_key(&code, |entry| entry.0)
        .ok()
        .map(|index| UNICODE_INDEX[index].1)
}

fn table_char(value: u32) -> char {
    char::from_u32(value).expect("bundled table contains only valid Unicode characters")
}

fn transform(ch: char, options: Options) -> char {
    let Some(mut index) = index_of(ch) else {
        return ch;
    };
    if options.remove_marks {
        index = ROOT[index];
    }
    if index < ALPHA_COUNT {
        index = match options.case {
            LetterCase::Upper => index & !1,
            LetterCase::Lower => index | 1,
            LetterCase::Preserve => index,
        };
    }
    table_char(u32::from(UNICODE[index]))
}

/// Transcode from a buffered input. The caller commits a file only on success.
pub fn convert(
    input: impl BufRead,
    mut output: impl Write,
    from: Charset,
    to: Charset,
    options: Options,
) -> io::Result<()> {
    let mut input = Decoder::new(input, from, options);
    if to == Charset::Unicode {
        output.write_all(&[0xff, 0xfe])?;
    }
    let mut previous = None;
    let mut c_escape = false;
    while let Some(ch) = input.next()? {
        let ch = transform(ch, options);
        let index = index_of(ch);
        if let Some(table) = to.legacy() {
            let encoded = index.map_or_else(
                || {
                    u8::try_from(u32::from(ch))
                        .ok()
                        .filter(|&b| table.single_char(b) == ch)
                        .map(u16::from)
                },
                |i| Some(table.encode[i]).filter(|&n| n != 0),
            );
            let code = match encoded {
                Some(code) => code,
                None if options.lossy => u16::from(match ch {
                    '‘' | '’' => b'\'',
                    '“' | '”' => b'"',
                    '…' => b'.',
                    _ => b'#',
                }),
                None => return Err(invalid(format!("{ch:?} cannot be represented in {to:?}"))),
            };
            write_packed(&mut output, u32::from(code))?;
        } else {
            match to {
                Charset::Unicode | Charset::UnicodeComposite => {
                    if to == Charset::UnicodeComposite
                        && let Some(i) = index
                    {
                        let code = COMPOSITE[i];
                        output.write_all(&(code as u16).to_le_bytes())?;
                        if code >> 16 != 0 {
                            output.write_all(&((code >> 16) as u16).to_le_bytes())?;
                        }
                    } else {
                        for unit in ch.encode_utf16(&mut [0; 2]) {
                            output.write_all(&unit.to_le_bytes())?;
                        }
                    }
                }
                Charset::Viqr | Charset::Utf8Viqr => {
                    if let Some(code) = index
                        .map(|i| VIQR[i])
                        .filter(|&code| code > 0 && code & 0xff < 128)
                    {
                        if !options.viqr_mixed
                            && matches!((previous, ch), (Some('d' | 'D'), 'd' | 'D'))
                            && code < 256
                        {
                            output.write_all(b"\\")?;
                        }
                        write_packed(&mut output, code)?;
                    } else if ch.is_ascii() || to == Charset::Utf8Viqr {
                        if ch == '\\'
                            || (!options.viqr_mixed
                                && matches!(
                                    ch,
                                    '\'' | '\x60' | '?' | '~' | '.' | '(' | '^' | '+' | '*'
                                )
                                && previous.is_some_and(is_viqr_vowel))
                        {
                            output.write_all(b"\\")?;
                        }
                        write_utf8(&mut output, ch)?;
                    } else if options.lossy {
                        output.write_all(b"#")?;
                    } else {
                        return Err(invalid(format!("{ch:?} cannot be represented in VIQR")));
                    }
                }
                Charset::NcrDecimal if !ch.is_ascii() => write!(output, "&#{};", u32::from(ch))?,
                Charset::NcrHex if !ch.is_ascii() => write!(output, "&#x{:X};", u32::from(ch))?,
                Charset::CString => {
                    if ch == '\\' {
                        output.write_all(b"\\\\")?;
                        c_escape = false;
                    } else if !ch.is_ascii() || (c_escape && ch.is_ascii_hexdigit()) {
                        for unit in ch.encode_utf16(&mut [0; 2]) {
                            write!(output, "\\x{unit:X}")?;
                        }
                        c_escape = true;
                    } else {
                        write_utf8(&mut output, ch)?;
                        c_escape = false;
                    }
                }
                _ => write_utf8(&mut output, ch)?,
            }
        }
        previous = Some(ch);
    }
    output.flush()
}

fn write_utf8(output: &mut impl Write, ch: char) -> io::Result<()> {
    output.write_all(ch.encode_utf8(&mut [0; 4]).as_bytes())
}

fn write_packed(output: &mut impl Write, code: u32) -> io::Result<()> {
    let bytes = code.to_le_bytes();
    let size = bytes
        .iter()
        .rposition(|&byte| byte != 0)
        .map_or(1, |i| i + 1);
    output.write_all(&bytes[..size])
}

fn is_viqr_vowel(ch: char) -> bool {
    let ch = index_of(ch).map_or(ch, |i| table_char(u32::from(UNICODE[ROOT[i]])));
    matches!(ch.to_ascii_lowercase(), 'a' | 'e' | 'i' | 'o' | 'u' | 'y')
}
