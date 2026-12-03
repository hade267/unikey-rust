use std::collections::VecDeque;
use std::io::{self, BufRead};
use std::sync::LazyLock;

use crate::tables::{COMPOSITE, UNICODE, VIQR};
use crate::{Charset, Options, table_char};

pub(crate) fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}

pub(crate) struct Decoder<R> {
    reader: R,
    charset: Charset,
    lookahead: VecDeque<char>,
    bom_pending: bool,
    big_endian: bool,
    pending_unit: Option<u16>,
    options: Options,
}

static COMPOSITE_INDEX: LazyLock<Vec<(u32, usize)>> = LazyLock::new(|| {
    let mut pairs: Vec<_> = COMPOSITE
        .into_iter()
        .enumerate()
        .filter(|&(_, code)| code > 0xffff)
        .map(|(i, code)| (code, i))
        .collect();
    pairs.sort_unstable();
    pairs
});

static VIQR_INDEX: LazyLock<Vec<(u32, usize)>> = LazyLock::new(|| {
    let mut pairs: Vec<_> = VIQR
        .into_iter()
        .enumerate()
        .filter(|&(_, code)| code > 0xff)
        .map(|(i, code)| (code, i))
        .collect();
    pairs.sort_unstable();
    pairs
});

impl<R: BufRead> Decoder<R> {
    pub(crate) fn new(reader: R, charset: Charset, options: Options) -> Self {
        Self {
            reader,
            charset,
            lookahead: VecDeque::with_capacity(12),
            bom_pending: true,
            big_endian: false,
            pending_unit: None,
            options,
        }
    }

    pub(crate) fn next(&mut self) -> io::Result<Option<char>> {
        let Some(first) = self.take()? else {
            return Ok(None);
        };
        match self.charset {
            Charset::Viqr | Charset::Utf8Viqr => self.viqr(first).map(Some),
            Charset::NcrDecimal | Charset::NcrHex if first == '&' => self.reference().map(Some),
            Charset::CString if first == '\\' => self.c_string().map(Some),
            Charset::UnicodeComposite => self.composite(first).map(Some),
            _ => Ok(Some(first)),
        }
    }

    fn composite(&mut self, first: char) -> io::Result<char> {
        let Some(second) = self.peek(0)? else {
            return Ok(first);
        };
        if let Some(base) = shaped(first, second) {
            self.lookahead.pop_front();
            if let Some(ch) = self.peek(0)?.and_then(|mark| compose_tone(base, mark)) {
                self.lookahead.pop_front();
                return Ok(ch);
            }
            return Ok(base);
        }
        let Some(ch) = compose_tone(first, second) else {
            return Ok(first);
        };
        // A canonical decomposition can place the dot below before the shape mark.
        if second == '\u{323}'
            && let Some(base) = self.peek(1)?.and_then(|mark| shaped(first, mark))
            && let Some(composed) = compose_tone(base, second)
        {
            self.lookahead.drain(..2);
            return Ok(composed);
        }
        self.lookahead.pop_front();
        Ok(ch)
    }

    fn viqr(&mut self, first: char) -> io::Result<char> {
        if first == '\\' {
            return Ok(self.take()?.unwrap_or('\\'));
        }
        if !first.is_ascii() {
            return Ok(first);
        }
        let Some(second @ ('\'' | '\x60' | '?' | '~' | '.' | '(' | '^' | '+' | '*' | 'd' | 'D')) =
            self.peek(0)?
        else {
            return Ok(first);
        };
        let second = if second == '*' {
            '+'
        } else if matches!((first, second), ('d' | 'D', 'd' | 'D')) {
            first
        } else {
            second
        };
        let pair = u32::from(first) | (u32::from(second) << 8);
        if let Some(ch) = lookup(&VIQR_INDEX, pair) {
            self.lookahead.pop_front();
            if matches!(second, '(' | '^' | '+')
                && let Some(tone @ ('\'' | '\x60' | '?' | '~' | '.')) = self.peek(0)?
                && let Some(accented) = lookup(&VIQR_INDEX, pair | (u32::from(tone) << 16))
            {
                self.lookahead.pop_front();
                return Ok(accented);
            }
            return Ok(ch);
        }
        Ok(first)
    }

    fn reference(&mut self) -> io::Result<char> {
        if self.peek(0)? != Some('#') {
            return Ok('&');
        }
        let (radix, start, max_digits) = if matches!(self.peek(1)?, Some('x' | 'X')) {
            (16, 2, 8)
        } else {
            (10, 1, 10)
        };
        let mut value = 0u32;
        for i in start..=start + max_digits {
            match self.peek(i)? {
                Some(';') if i > start => {
                    self.lookahead.drain(..=i);
                    return self.scalar(value, "invalid Unicode reference");
                }
                Some(ch) if i < start + max_digits => {
                    let Some(digit) = ch.to_digit(radix) else {
                        break;
                    };
                    let Some(total) = value.checked_mul(radix).and_then(|v| v.checked_add(digit))
                    else {
                        break;
                    };
                    value = total;
                }
                _ => break,
            }
        }
        Ok('&')
    }

    fn c_string(&mut self) -> io::Result<char> {
        if self.peek(0)? == Some('\\') {
            self.lookahead.pop_front();
            return Ok('\\');
        }
        let Some((first, len)) = self.hex_escape(0)? else {
            return Ok('\\');
        };
        self.lookahead.drain(..len);
        if (0xd800..=0xdbff).contains(&first)
            && self.peek(0)? == Some('\\')
            && let Some((second, len)) = self.hex_escape(1)?
            && (0xdc00..=0xdfff).contains(&second)
        {
            self.lookahead.drain(..len + 1);
            return self.scalar(
                0x10000 + ((first - 0xd800) << 10) + (second - 0xdc00),
                "invalid C string surrogate pair",
            );
        }
        self.scalar(first, "invalid Unicode scalar in C string")
    }

    fn hex_escape(&mut self, offset: usize) -> io::Result<Option<(u32, usize)>> {
        if !matches!(self.peek(offset)?, Some('x' | 'X')) {
            return Ok(None);
        }
        let mut value = 0;
        let mut size = 1;
        for i in 1..=4 {
            let Some(digit) = self.peek(offset + i)?.and_then(|ch| ch.to_digit(16)) else {
                break;
            };
            value = value * 16 + digit;
            size += 1;
        }
        Ok((size > 1).then_some((value, size)))
    }

    fn take(&mut self) -> io::Result<Option<char>> {
        match self.lookahead.pop_front() {
            Some(ch) => Ok(Some(ch)),
            None => self.raw(),
        }
    }

    fn peek(&mut self, index: usize) -> io::Result<Option<char>> {
        while self.lookahead.len() <= index {
            let Some(ch) = self.raw()? else {
                return Ok(None);
            };
            self.lookahead.push_back(ch);
        }
        Ok(self.lookahead.get(index).copied())
    }

    fn raw(&mut self) -> io::Result<Option<char>> {
        if matches!(self.charset, Charset::Unicode | Charset::UnicodeComposite) {
            return self.utf16();
        }
        let Some(first) = self.byte()? else {
            return Ok(None);
        };
        if let Some(table) = self.charset.legacy() {
            if table.pair_starters[usize::from(first)]
                && let Some(&second) = self.reader.fill_buf()?.first()
                && let Some(ch) = table.pair_char(u16::from_le_bytes([first, second]))
            {
                self.reader.consume(1);
                return Ok(Some(ch));
            }
            return Ok(Some(table.single_char(first)));
        }
        if self.charset == Charset::Viqr {
            return Ok(Some(char::from(first)));
        }
        self.utf8(first).map(Some)
    }

    fn byte(&mut self) -> io::Result<Option<u8>> {
        let byte = loop {
            match self.reader.fill_buf() {
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                other => break other?.first().copied(),
            }
        };
        if byte.is_some() {
            self.reader.consume(1);
        }
        Ok(byte)
    }

    fn utf8(&mut self, first: u8) -> io::Result<char> {
        let size = match first {
            0x00..=0x7f => return Ok(char::from(first)),
            0xc2..=0xdf => 2,
            0xe0..=0xef => 3,
            0xf0..=0xf4 => 4,
            _ => return self.replacement("invalid UTF-8 leading byte"),
        };
        let mut bytes = [first, 0, 0, 0];
        for byte in &mut bytes[1..size] {
            let Some(&next @ 0x80..=0xbf) = self.reader.fill_buf()?.first() else {
                return self.replacement("truncated or malformed UTF-8 sequence");
            };
            self.reader.consume(1);
            *byte = next;
        }
        match std::str::from_utf8(&bytes[..size]) {
            Ok(s) => Ok(s.chars().next().expect("UTF-8 sequence is not empty")),
            Err(_) => self.replacement("invalid UTF-8 sequence"),
        }
    }

    fn utf16(&mut self) -> io::Result<Option<char>> {
        let Some(mut first) = self.unit()? else {
            return Ok(None);
        };
        if self.bom_pending {
            self.bom_pending = false;
            if matches!(first, 0xfffe | 0xfeff) {
                self.big_endian = first == 0xfffe;
                let Some(after_bom) = self.unit()? else {
                    return Ok(None);
                };
                first = after_bom;
            }
        }
        if (0xd800..=0xdbff).contains(&first) {
            let second = self.unit()?;
            let Some(second @ 0xdc00..=0xdfff) = second else {
                self.pending_unit = second;
                return self.replacement("missing UTF-16 low surrogate").map(Some);
            };
            let value = 0x10000 + ((u32::from(first) - 0xd800) << 10) + u32::from(second) - 0xdc00;
            return Ok(Some(table_char(value)));
        }
        self.scalar(u32::from(first), "unpaired UTF-16 low surrogate")
            .map(Some)
    }

    fn unit(&mut self) -> io::Result<Option<u16>> {
        if let Some(unit) = self.pending_unit.take() {
            return Ok(Some(unit));
        }
        let Some(first) = self.byte()? else {
            return Ok(None);
        };
        let Some(second) = self.byte()? else {
            return if self.options.lossy {
                Ok(Some(0xfffd))
            } else {
                Err(invalid("UTF-16 ends in a partial code unit"))
            };
        };
        let bytes = [first, second];
        Ok(Some(if self.big_endian {
            u16::from_be_bytes(bytes)
        } else {
            u16::from_le_bytes(bytes)
        }))
    }

    fn scalar(&self, value: u32, message: &str) -> io::Result<char> {
        match char::from_u32(value) {
            Some(ch) => Ok(ch),
            None => self.replacement(message),
        }
    }

    fn replacement(&self, message: &str) -> io::Result<char> {
        if self.options.lossy {
            Ok('\u{fffd}')
        } else {
            Err(invalid(message))
        }
    }
}

fn lookup(entries: &[(u32, usize)], code: u32) -> Option<char> {
    entries
        .binary_search_by_key(&code, |entry| entry.0)
        .ok()
        .map(|index| table_char(u32::from(UNICODE[entries[index].1])))
}

fn compose_tone(base: char, mark: char) -> Option<char> {
    let base = u16::try_from(u32::from(base)).ok()?;
    let mark = u16::try_from(u32::from(mark)).ok()?;
    lookup(&COMPOSITE_INDEX, u32::from(base) | (u32::from(mark) << 16))
}

fn shaped(base: char, mark: char) -> Option<char> {
    let result = match (base.to_ascii_lowercase(), mark) {
        ('a', '\u{302}') => ('â', 'Â'),
        ('a', '\u{306}') => ('ă', 'Ă'),
        ('e', '\u{302}') => ('ê', 'Ê'),
        ('o', '\u{302}') => ('ô', 'Ô'),
        ('o', '\u{31b}') => ('ơ', 'Ơ'),
        ('u', '\u{31b}') => ('ư', 'Ư'),
        _ => return None,
    };
    Some(if base.is_ascii_uppercase() {
        result.1
    } else {
        result.0
    })
}
