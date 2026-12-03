#![forbid(unsafe_code)]

mod tokens;

use encoding_rs::Encoding;
use std::{collections::BTreeMap, io, ops::Range};
use tokens::{Token, Tokens, invalid};
use unikey_encoding::{Charset, Options, convert};

pub const MAX_DOCUMENT_BYTES: usize = 32 * 1024 * 1024;
const MAX_GROUP_DEPTH: usize = 256;

/// Decode visible plain text. A source override is for legacy text stored in
/// RTF runs. Explicit RTF Unicode escapes are always interpreted as UTF-16.
pub fn extract(input: &[u8], source: Option<Charset>, options: Options) -> io::Result<String> {
    let mut reader = Reader::new(input, source, options, false);
    reader.read()?;
    Ok(reader.plain)
}

/// Rewrite visible text as Unicode RTF while preserving formatting controls,
/// hidden destinations and binary payloads. Returns a complete document or an error.
pub fn rewrite_unicode(
    input: &[u8],
    source: Option<Charset>,
    options: Options,
) -> io::Result<Vec<u8>> {
    let mut reader = Reader::new(input, source, options, true);
    reader.read()?;
    Ok(reader.output)
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Destination {
    #[default]
    Text,
    Fonts,
    Opaque,
}

#[derive(Clone, Copy)]
struct State {
    destination: Destination,
    font: Option<i32>,
    fallback_count: usize,
    // Only a destination declaration at the start of a group changes its scope.
    prefix: bool,
    optional: bool,
    alternate_children: u8,
    expect_ud: bool,
}

impl Default for State {
    fn default() -> Self {
        Self {
            destination: Destination::Text,
            font: None,
            fallback_count: 1,
            prefix: true,
            optional: false,
            alternate_children: 0,
            expect_ud: false,
        }
    }
}

#[derive(Default)]
struct Font {
    explicit: Option<i32>,
    implied: Option<i32>,
}

#[derive(Default)]
enum Run {
    #[default]
    Empty,
    Bytes(Vec<u8>),
    Utf16(Vec<u16>),
}

struct Reader<'a> {
    input: &'a [u8],
    source: Option<Charset>,
    options: Options,
    groups: Vec<State>,
    fonts: BTreeMap<i32, Font>,
    codepage: i32,
    default_font: Option<i32>,
    skip: usize,
    run: Run,
    span: Range<usize>,
    rewrite: bool,
    copied: usize,
    output: Vec<u8>,
    plain: String,
}

impl<'a> Reader<'a> {
    fn new(input: &'a [u8], source: Option<Charset>, options: Options, rewrite: bool) -> Self {
        Self {
            input,
            source,
            options,
            groups: Vec::new(),
            fonts: BTreeMap::new(),
            codepage: 1252,
            default_font: None,
            skip: 0,
            run: Run::Empty,
            span: 0..0,
            rewrite,
            copied: 0,
            output: Vec::new(),
            plain: String::new(),
        }
    }

    fn read(&mut self) -> io::Result<()> {
        if self.input.len() > MAX_DOCUMENT_BYTES {
            return Err(invalid(0, "document exceeds the size limit"));
        }
        let mut tokens = Tokens::new(self.input);
        if !matches!(tokens.next()?, Some((Token::Open, _)))
            || !matches!(tokens.next()?, Some((Token::Word(b"rtf", Some(1)), _)))
        {
            return Err(invalid(0, "expected an RTF 1 document"));
        }
        self.groups.push(State {
            prefix: false,
            ..State::default()
        });
        while let Some((token, range)) = tokens.next()? {
            if self.groups.is_empty() {
                if matches!(token, Token::Layout | Token::Text(b' ' | b'\t' | 0)) {
                    continue;
                }
                return Err(invalid(range.start, "data after the outer group"));
            }
            match token {
                Token::Open => {
                    self.flush()?;
                    self.skip = 0;
                    if self.groups.len() == MAX_GROUP_DEPTH {
                        return Err(invalid(range.start, "groups nested too deeply"));
                    }
                    let parent = self.state_mut();
                    let alternate = parent.alternate_children;
                    parent.alternate_children = alternate.saturating_sub(1);
                    let destination = if alternate == 2 {
                        Destination::Opaque
                    } else {
                        parent.destination
                    };
                    let child = State {
                        prefix: true,
                        optional: false,
                        alternate_children: 0,
                        expect_ud: alternate == 1 && destination == Destination::Text,
                        destination,
                        ..*parent
                    };
                    self.groups.push(child);
                }
                Token::Close => {
                    self.flush()?;
                    self.skip = 0;
                    self.groups.pop();
                }
                Token::Layout => {}
                _ if self.skip > 0 => {
                    self.skip -= 1;
                    self.span.end = range.end;
                }
                Token::Word(name, value) => self.word(name, value, range)?,
                Token::Symbol(b'*') if self.state().prefix => self.state_mut().optional = true,
                _ => {
                    self.finish_prefix();
                    if self.state().destination != Destination::Text {
                        continue;
                    }
                    match token {
                        Token::Text(byte)
                        | Token::Hex(byte)
                        | Token::Symbol(byte @ (b'{' | b'}' | b'\\')) => {
                            self.byte(byte, range)?;
                        }
                        Token::Symbol(b'~') => self.literal('\u{a0}')?,
                        Token::Symbol(b'_') => self.literal('\u{2011}')?,
                        Token::Symbol(b'-') => self.literal('\u{ad}')?,
                        Token::Symbol(b'\r' | b'\n') => self.literal('\n')?,
                        _ => self.flush()?,
                    }
                }
            }
        }
        if !self.groups.is_empty() {
            return Err(invalid(self.input.len(), "unclosed group"));
        }
        if self.rewrite {
            self.output.extend_from_slice(&self.input[self.copied..]);
        }
        Ok(())
    }

    fn state(&self) -> State {
        *self.groups.last().expect("group is open")
    }

    fn state_mut(&mut self) -> &mut State {
        self.groups.last_mut().expect("group is open")
    }

    fn finish_prefix(&mut self) {
        let state = self.state_mut();
        if state.prefix && (state.optional || state.expect_ud) {
            state.destination = Destination::Opaque;
        }
        state.prefix = false;
    }

    fn word(&mut self, name: &[u8], value: Option<i32>, range: Range<usize>) -> io::Result<()> {
        let state = self.state();
        if state.prefix {
            if state.destination == Destination::Text {
                self.state_mut().destination = if state.expect_ud {
                    if name == b"ud" {
                        Destination::Text
                    } else {
                        Destination::Opaque
                    }
                } else if name == b"fonttbl" {
                    Destination::Fonts
                } else if state.optional || opaque(name) {
                    Destination::Opaque
                } else {
                    Destination::Text
                };
            }
            self.state_mut().prefix = false;
        }
        match self.state().destination {
            Destination::Opaque => return Ok(()),
            Destination::Fonts => {
                if name == b"f" {
                    self.state_mut().font = value;
                } else if let Some((font, value)) = self.state().font.zip(value) {
                    match name {
                        b"cpg" => self.fonts.entry(font).or_default().explicit = Some(value),
                        b"fcharset" => {
                            self.fonts.entry(font).or_default().implied = font_codepage(value)
                        }
                        _ => {}
                    }
                }
                return Ok(());
            }
            Destination::Text => {}
        }
        if name == b"u" {
            let unit = value
                .filter(|&v| (-32768..=65535).contains(&v))
                .ok_or_else(|| invalid(range.start, "invalid Unicode unit"))?
                as u16;
            if !matches!(self.run, Run::Utf16(_)) {
                self.flush()?;
                self.span.start = range.start;
                self.run = Run::Utf16(Vec::new());
            }
            if let Run::Utf16(units) = &mut self.run {
                units.push(unit);
            }
            self.span.end = range.end;
            self.skip = self.state().fallback_count;
            return Ok(());
        }
        self.flush()?;
        match name {
            b"upr" => self.state_mut().alternate_children = 2,
            b"uc" => {
                self.state_mut().fallback_count = value
                    .and_then(|n| usize::try_from(n).ok())
                    .filter(|&n| n <= 255)
                    .ok_or_else(|| invalid(range.start, "invalid Unicode fallback length"))?
            }
            b"ansicpg" => {
                self.codepage = value
                    .filter(|&n| n > 0)
                    .ok_or_else(|| invalid(range.start, "invalid document code page"))?
            }
            b"mac" => self.codepage = 10000,
            b"pc" => self.codepage = 437,
            b"pca" => self.codepage = 850,
            b"deff" => self.default_font = value,
            b"f" => self.state_mut().font = value,
            b"plain" => self.state_mut().font = None,
            b"par" | b"line" | b"row" | b"nestrow" => self.literal('\n')?,
            b"tab" | b"cell" | b"nestcell" => self.literal('\t')?,
            b"emdash" => self.literal('—')?,
            b"endash" => self.literal('–')?,
            b"bullet" => self.literal('•')?,
            b"lquote" => self.literal('‘')?,
            b"rquote" => self.literal('’')?,
            b"ldblquote" => self.literal('“')?,
            b"rdblquote" => self.literal('”')?,
            _ => {}
        }
        Ok(())
    }

    fn byte(&mut self, byte: u8, range: Range<usize>) -> io::Result<()> {
        if !matches!(self.run, Run::Bytes(_)) {
            self.flush()?;
            self.span.start = range.start;
            self.run = Run::Bytes(Vec::new());
        }
        if let Run::Bytes(bytes) = &mut self.run {
            bytes.push(byte);
        }
        self.span.end = range.end;
        Ok(())
    }

    fn literal(&mut self, ch: char) -> io::Result<()> {
        self.flush()?;
        if !self.rewrite {
            self.plain.push(ch);
        }
        Ok(())
    }

    fn flush(&mut self) -> io::Result<()> {
        let text = match std::mem::take(&mut self.run) {
            Run::Empty => return Ok(()),
            Run::Bytes(bytes) => self.decode(&bytes)?,
            Run::Utf16(units) => {
                let text = if self.options.lossy {
                    String::from_utf16_lossy(&units)
                } else {
                    String::from_utf16(&units)
                        .map_err(|_| invalid(self.span.start, "invalid UTF-16 run"))?
                };
                transcode(text.as_bytes(), Charset::Utf8, self.options)?
            }
        };
        if self.rewrite {
            self.output
                .extend_from_slice(&self.input[self.copied..self.span.start]);
            self.output.extend_from_slice(b"{\\uc1 ");
            for ch in text.chars() {
                match ch {
                    '\\' | '{' | '}' => self.output.extend_from_slice(&[b'\\', ch as u8]),
                    ' '..='~' => self.output.push(ch as u8),
                    _ => {
                        use std::io::Write;
                        for unit in ch.encode_utf16(&mut [0; 2]) {
                            write!(&mut self.output, "\\u{}?", *unit as i16)?;
                        }
                    }
                }
            }
            self.output.push(b'}');
            self.copied = self.span.end;
        } else {
            self.plain.push_str(&text);
        }
        Ok(())
    }

    fn decode(&self, bytes: &[u8]) -> io::Result<String> {
        if let Some(source) = self.source {
            return transcode(bytes, source, self.options);
        }
        let page = self
            .state()
            .font
            .or(self.default_font)
            .and_then(|id| self.fonts.get(&id))
            .and_then(|font| font.explicit.or(font.implied))
            .unwrap_or(self.codepage);
        if page == 1258 {
            return transcode(bytes, Charset::Cp1258, self.options);
        }
        if bytes.is_ascii() {
            return transcode(bytes, Charset::Utf8, self.options);
        }
        let label = match page {
            65001 => "utf-8".into(),
            10000 => "macintosh".into(),
            874 => "windows-874".into(),
            932 => "shift_jis".into(),
            936 => "gbk".into(),
            949 => "euc-kr".into(),
            950 => "big5".into(),
            1361 => "johab".into(),
            _ => format!("windows-{page}"),
        };
        let encoding = Encoding::for_label(label.as_bytes())
            .ok_or_else(|| invalid(self.span.start, &format!("unsupported code page {page}")))?;
        let (text, errors) = encoding.decode_without_bom_handling(bytes);
        if errors && !self.options.lossy {
            return Err(invalid(
                self.span.start,
                "invalid bytes for the selected code page",
            ));
        }
        transcode(text.as_bytes(), Charset::Utf8, self.options)
    }
}

fn transcode(bytes: &[u8], from: Charset, options: Options) -> io::Result<String> {
    let mut output = Vec::new();
    convert(bytes, &mut output, from, Charset::Utf8, options)?;
    String::from_utf8(output).map_err(|_| invalid(0, "converter returned invalid UTF-8"))
}

fn font_codepage(charset: i32) -> Option<i32> {
    Some(match charset {
        77 => 10000,
        128 => 932,
        129 => 949,
        130 => 1361,
        134 => 936,
        136 => 950,
        161 => 1253,
        162 => 1254,
        163 => 1258,
        177 => 1255,
        178 => 1256,
        186 => 1257,
        204 => 1251,
        222 => 874,
        238 => 1250,
        255 => 437,
        _ => return None,
    })
}

fn opaque(name: &[u8]) -> bool {
    matches!(
        name,
        b"colortbl"
            | b"stylesheet"
            | b"info"
            | b"pict"
            | b"object"
            | b"objdata"
            | b"listtable"
            | b"listoverridetable"
            | b"filetbl"
            | b"revtbl"
            | b"rsidtbl"
            | b"generator"
            | b"fldinst"
            | b"themedata"
            | b"datastore"
            | b"xmlnstbl"
            | b"latentstyles"
            | b"header"
            | b"headerl"
            | b"headerr"
            | b"headerf"
            | b"footer"
            | b"footerl"
            | b"footerr"
            | b"footerf"
            | b"annotation"
            | b"listtext"
            | b"pntext"
    )
}
