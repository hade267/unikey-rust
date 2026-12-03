#![deny(unsafe_code)]

use std::io;
use unikey_encoding::{Charset, Options, convert};

#[cfg(windows)]
#[allow(unsafe_code)]
pub mod windows;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RichText {
    Retain,
    Extract,
}

pub enum Input<'a> {
    Unicode(&'a [u16]),
    Encoded {
        data: &'a [u8],
        source: Charset,
    },
    Rtf {
        data: &'a [u8],
        source: Option<Charset>,
        mode: RichText,
    },
}

#[derive(Debug, PartialEq, Eq)]
pub struct Content {
    pub text: Vec<u16>,
    pub rtf: Option<Vec<u8>>,
}

pub fn prepare(input: Input<'_>, options: Options) -> io::Result<Content> {
    let mut rtf = None;
    let text = match input {
        Input::Unicode(units) => {
            let text = if options.lossy {
                String::from_utf16_lossy(units)
            } else {
                String::from_utf16(units)
                    .map_err(|_| invalid("clipboard contains invalid UTF-16"))?
            };
            transcode(text.as_bytes(), Charset::Utf8, options)?
        }
        Input::Encoded { data, source } => transcode(data, source, options)?,
        Input::Rtf {
            data,
            source,
            mode: RichText::Extract,
        } => unikey_rtf::extract(data, source, options)?,
        Input::Rtf {
            data,
            source,
            mode: RichText::Retain,
        } => {
            let output = unikey_rtf::rewrite_unicode(data, source, options)?;
            let text = unikey_rtf::extract(&output, None, Options::default())?;
            rtf = Some(output);
            text
        }
    };
    if text.contains('\0') {
        return Err(invalid("clipboard text contains an embedded NUL"));
    }
    Ok(Content {
        text: text.encode_utf16().collect(),
        rtf,
    })
}

fn transcode(data: &[u8], source: Charset, options: Options) -> io::Result<String> {
    let mut result = Vec::new();
    convert(data, &mut result, source, Charset::Utf8, options)?;
    String::from_utf8(result).map_err(|_| invalid("converter returned invalid UTF-8"))
}

fn invalid(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}
