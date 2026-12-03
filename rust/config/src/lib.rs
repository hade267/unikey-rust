#![forbid(unsafe_code)]

use std::collections::BTreeMap;
use std::io::{self, BufRead, Read, Write};
use unikey_encoding::{Charset, Options, convert};

const MAX_FILE_BYTES: usize = 16 * 1024 * 1024;
const MAX_LINE_BYTES: usize = 64 * 1024;
const HEADER: &str = ";DO NOT DELETE THIS LINE*** version=1 ***";

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct MacroTable(BTreeMap<String, String>);

impl MacroTable {
    pub fn read(mut reader: impl BufRead) -> io::Result<Self> {
        let mut result = Self::default();
        let mut line = Vec::new();
        let mut charset = Charset::Viqr;
        let mut total = 0;
        for number in 1.. {
            line.clear();
            if (&mut reader)
                .take((MAX_LINE_BYTES + 1) as u64)
                .read_until(b'\n', &mut line)?
                == 0
            {
                break;
            }
            total += line.len();
            if total > MAX_FILE_BYTES || line.len() > MAX_LINE_BYTES {
                return Err(line_error(
                    number,
                    "file or line exceeds the macro size limit",
                ));
            }
            let bytes = line.strip_suffix(b"\n").unwrap_or(&line);
            let bytes = bytes.strip_suffix(b"\r").unwrap_or(bytes);
            let bytes = if number == 1 {
                if let Some(bytes) = bytes.strip_prefix(b"\xef\xbb\xbf") {
                    charset = Charset::Utf8;
                    bytes
                } else {
                    bytes
                }
            } else {
                bytes
            };
            if number == 1
                && let Ok(header) = std::str::from_utf8(bytes)
                && let Some((_, version)) = header.split_once("***")
                && let Some(version) = version.trim_start().strip_prefix("version=")
            {
                match version.split_whitespace().next() {
                    Some("1") => charset = Charset::Utf8,
                    Some("0") => charset = Charset::Viqr,
                    _ => return Err(line_error(number, "unknown macro format version")),
                }
                continue;
            }
            if bytes.is_empty() || bytes.starts_with(b";") {
                continue;
            }
            let split = bytes
                .iter()
                .position(|&b| b == b':')
                .ok_or_else(|| line_error(number, "expected key:text"))?;
            let key = decode(&bytes[..split], charset, number)?;
            let text = decode(&bytes[split + 1..], charset, number)?;
            if key.is_empty() || text.is_empty() || key.contains('\0') || text.contains('\0') {
                return Err(line_error(
                    number,
                    "macro key and text must be non-empty and cannot contain NUL",
                ));
            }
            if result.0.contains_key(&key) {
                return Err(line_error(number, format!("duplicate macro key {key:?}")));
            }
            result.0.insert(key, text);
        }
        Ok(result)
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn get(&self, key: &str) -> Option<&str> {
        self.0.get(key).map(String::as_str)
    }

    pub fn insert(&mut self, key: String, text: String) -> io::Result<()> {
        if key.is_empty()
            || text.is_empty()
            || key.contains(':')
            || key.contains('\n')
            || key.contains('\r')
            || key.contains('\0')
            || text.contains('\n')
            || text.contains('\r')
            || text.contains('\0')
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "từ gõ tắt và nội dung thay thế không được rỗng hoặc chứa ký tự xuống dòng/':'",
            ));
        }
        self.0.insert(key, text);
        Ok(())
    }

    pub fn remove(&mut self, key: &str) -> bool {
        self.0.remove(key).is_some()
    }

    pub fn iter(&self) -> impl Iterator<Item = (&str, &str)> {
        self.0.iter().map(|(k, v)| (k.as_str(), v.as_str()))
    }

    pub fn write(&self, mut writer: impl Write) -> io::Result<()> {
        let lines = self.0.iter().map(|(key, text)| key.len() + text.len() + 2);
        if lines.clone().any(|size| size > MAX_LINE_BYTES)
            || lines.sum::<usize>() + HEADER.len() + 4 > MAX_FILE_BYTES
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "UTF-8 macro output exceeds the macro size limit",
            ));
        }
        writeln!(writer, "\u{feff}{HEADER}")?;
        for (key, text) in &self.0 {
            writeln!(writer, "{key}:{text}")?;
        }
        writer.flush()
    }
}

fn decode(bytes: &[u8], charset: Charset, number: usize) -> io::Result<String> {
    let mut out = Vec::with_capacity(bytes.len());
    convert(bytes, &mut out, charset, Charset::Utf8, Options::default())
        .map_err(|error| line_error(number, error.to_string()))?;
    String::from_utf8(out).map_err(|error| line_error(number, error.to_string()))
}

fn line_error(number: usize, message: impl std::fmt::Display) -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        format!("macro line {number}: {message}"),
    )
}
