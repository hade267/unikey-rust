use std::{io, ops::Range};

pub(crate) enum Token<'a> {
    Open,
    Close,
    Text(u8),
    Hex(u8),
    Symbol(u8),
    Word(&'a [u8], Option<i32>),
    Binary,
    Layout,
}

pub(crate) struct Tokens<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Tokens<'a> {
    pub(crate) fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }

    pub(crate) fn next(&mut self) -> io::Result<Option<(Token<'a>, Range<usize>)>> {
        let start = self.pos;
        let Some(byte) = self.take() else {
            return Ok(None);
        };
        let token = match byte {
            b'{' => Token::Open,
            b'}' => Token::Close,
            b'\r' | b'\n' => Token::Layout,
            b'\\' => match self
                .take()
                .ok_or_else(|| invalid(start, "unfinished control"))?
            {
                b'\'' => {
                    let high = self.take().and_then(hex);
                    let low = self.take().and_then(hex);
                    match (high, low) {
                        (Some(high), Some(low)) => Token::Hex(high * 16 + low),
                        _ => return Err(invalid(start, "invalid hexadecimal escape")),
                    }
                }
                ch if ch.is_ascii_alphabetic() => self.word(start)?,
                ch => Token::Symbol(ch),
            },
            ch => Token::Text(ch),
        };
        Ok(Some((token, start..self.pos)))
    }

    fn word(&mut self, start: usize) -> io::Result<Token<'a>> {
        let name_start = self.pos - 1;
        while self.peek().is_some_and(|ch| ch.is_ascii_alphabetic()) {
            self.pos += 1;
        }
        let name = &self.data[name_start..self.pos];
        let number_start = self.pos;
        if self.peek() == Some(b'-') && self.data.get(self.pos + 1).is_some_and(u8::is_ascii_digit)
        {
            self.pos += 1;
        }
        while self.peek().is_some_and(|ch| ch.is_ascii_digit()) {
            self.pos += 1;
        }
        let value = if number_start == self.pos {
            None
        } else {
            Some(
                std::str::from_utf8(&self.data[number_start..self.pos])
                    .ok()
                    .and_then(|number| number.parse::<i32>().ok())
                    .ok_or_else(|| invalid(start, "control argument is out of range"))?,
            )
        };
        if self.peek() == Some(b' ') {
            self.pos += 1;
        }
        if name == b"bin" {
            let size = value
                .and_then(|n| usize::try_from(n).ok())
                .ok_or_else(|| invalid(start, "invalid binary length"))?;
            self.pos = self
                .pos
                .checked_add(size)
                .filter(|&end| end <= self.data.len())
                .ok_or_else(|| invalid(start, "binary data is truncated"))?;
            return Ok(Token::Binary);
        }
        Ok(Token::Word(name, value))
    }

    fn peek(&self) -> Option<u8> {
        self.data.get(self.pos).copied()
    }

    fn take(&mut self) -> Option<u8> {
        let byte = self.peek()?;
        self.pos += 1;
        Some(byte)
    }
}

fn hex(ch: u8) -> Option<u8> {
    char::from(ch).to_digit(16).map(|x| x as u8)
}

pub(crate) fn invalid(pos: usize, message: &str) -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        format!("RTF byte {pos}: {message}"),
    )
}
