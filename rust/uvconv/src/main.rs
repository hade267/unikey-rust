mod files;

use std::ffi::{OsStr, OsString};
use std::fs::File;
use std::io::{self, BufRead, BufReader, BufWriter, Read, Write};
use std::path::PathBuf;
use std::process::ExitCode;
use unikey_encoding::{Charset, LetterCase, Options, convert};

const HELP: &str = "\
Usage: uvconv [FILE] [-f CHARSET] [-t CHARSET] [-o FILE]
  -f, --from       Source charset (default: TCVN3)
  -t, --to         Output charset (default: UTF-8)
  -o, --output     Output file (default: stdout)
  -l, --list       List supported charsets
  -h, --help       Print help
  -m, --mviqr      Preserve existing VIQR sequences in output
      --lossy      Substitute characters that cannot be represented
      --upper      Convert Vietnamese letters to uppercase
      --lower      Convert Vietnamese letters to lowercase
      --no-marks   Remove Vietnamese accents and diacritics
      --rtf        Convert RTF text to Unicode RTF, preserving formatting
      --rtf-text   Extract RTF text; use --to to choose its encoding
      --clipboard  Read the Windows clipboard; replace it unless -o is supplied
Use - for stdin/stdout, and -- before a filename starting with a dash.";

#[derive(Clone, Copy, Default)]
enum Format {
    #[default]
    Plain,
    Rich,
    Extract,
}

struct Conversion {
    input: Option<PathBuf>,
    output: Option<PathBuf>,
    from: Option<Charset>,
    to: Charset,
    options: Options,
    format: Format,
    clipboard: bool,
}

enum Command {
    Convert(Conversion),
    Help,
    List,
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("uvconv: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> io::Result<()> {
    let conversion = match parse(std::env::args_os().skip(1))? {
        Command::Help => return writeln!(io::stdout().lock(), "{HELP}"),
        Command::List => {
            let mut stdout = io::stdout().lock();
            for (name, _) in Charset::NAMES {
                writeln!(stdout, "{name}")?;
            }
            return stdout.flush();
        }
        Command::Convert(conversion) => conversion,
    };
    if conversion.clipboard {
        return convert_clipboard(&conversion);
    }
    let reader: Box<dyn BufRead> = match conversion.input.as_deref() {
        Some(path) if path != std::path::Path::new("-") => {
            Box::new(BufReader::new(File::open(path)?))
        }
        _ => Box::new(io::stdin().lock()),
    };
    let transcode = |output: &mut dyn Write| match conversion.format {
        Format::Plain => convert(
            reader,
            BufWriter::new(output),
            conversion.from.unwrap_or(Charset::Tcvn3),
            conversion.to,
            conversion.options,
        ),
        Format::Rich | Format::Extract => convert_rtf(reader, output, &conversion),
    };
    match conversion.output.as_deref() {
        Some(path) if path != std::path::Path::new("-") => files::write_file(path, transcode),
        _ => transcode(&mut io::stdout().lock()),
    }
}

#[cfg(windows)]
fn convert_clipboard(conversion: &Conversion) -> io::Result<()> {
    use unikey_clipboard::windows::{Clipboard, Mode};

    if conversion.input.is_some() {
        return Err(invalid("--clipboard cannot be combined with a file input"));
    }
    if conversion.output.is_none() && !matches!(conversion.to, Charset::Utf8 | Charset::Unicode) {
        return Err(invalid(
            "clipboard output is Unicode; use -o to select another encoding",
        ));
    }
    let mode = match conversion.format {
        Format::Plain => Mode::Plain,
        Format::Rich => Mode::Rich,
        Format::Extract => Mode::Extract,
    };
    let clipboard = Clipboard::new()?;
    let snapshot = clipboard.snapshot(mode, conversion.from)?;
    let content = snapshot.prepare(conversion.options)?;
    let Some(destination) = conversion.output.as_deref() else {
        return clipboard.publish(&snapshot, &content);
    };
    let write_copy = |output: &mut dyn Write| {
        if let Some(rtf) = &content.rtf {
            if !matches!(conversion.to, Charset::Utf8 | Charset::Unicode) {
                return Err(invalid(
                    "RTF output is Unicode; use --rtf-text for other output encodings",
                ));
            }
            output.write_all(rtf)?;
            return output.flush();
        }
        let text = String::from_utf16(&content.text)
            .map_err(|_| invalid("invalid converted clipboard text"))?;
        convert(
            text.as_bytes(),
            BufWriter::new(output),
            Charset::Utf8,
            conversion.to,
            Options {
                lossy: conversion.options.lossy,
                viqr_mixed: conversion.options.viqr_mixed,
                ..Options::default()
            },
        )
    };
    if destination == std::path::Path::new("-") {
        write_copy(&mut io::stdout().lock())
    } else {
        files::write_file(destination, write_copy)
    }
}

#[cfg(not(windows))]
fn convert_clipboard(_: &Conversion) -> io::Result<()> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "clipboard conversion currently requires Windows",
    ))
}

fn convert_rtf(
    reader: impl Read,
    output: &mut dyn Write,
    conversion: &Conversion,
) -> io::Result<()> {
    let mut rtf = Vec::new();
    reader
        .take((unikey_rtf::MAX_DOCUMENT_BYTES + 1) as u64)
        .read_to_end(&mut rtf)?;
    match conversion.format {
        Format::Rich => {
            if !matches!(conversion.to, Charset::Utf8 | Charset::Unicode) {
                return Err(invalid(
                    "RTF output is Unicode; use --rtf-text for other output encodings",
                ));
            }
            let result = unikey_rtf::rewrite_unicode(&rtf, conversion.from, conversion.options)?;
            output.write_all(&result)?;
            output.flush()
        }
        Format::Extract => {
            let result = unikey_rtf::extract(&rtf, conversion.from, conversion.options)?;
            convert(
                result.as_bytes(),
                BufWriter::new(output),
                Charset::Utf8,
                conversion.to,
                Options {
                    lossy: conversion.options.lossy,
                    viqr_mixed: conversion.options.viqr_mixed,
                    ..Options::default()
                },
            )
        }
        Format::Plain => unreachable!("plain text is handled by run"),
    }
}

fn parse(mut args: impl Iterator<Item = OsString>) -> io::Result<Command> {
    let mut conversion = Conversion {
        input: None,
        output: None,
        from: None,
        to: Charset::Utf8,
        options: Options::default(),
        format: Format::Plain,
        clipboard: false,
    };
    let mut positional = false;
    while let Some(arg) = args.next() {
        match (!positional).then(|| arg.to_str()).flatten() {
            Some("-h" | "--help") => return Ok(Command::Help),
            Some("-l" | "--list") => return Ok(Command::List),
            Some("-f" | "--from") => conversion.from = Some(charset_arg(&mut args, &arg)?),
            Some("-t" | "--to") => conversion.to = charset_arg(&mut args, &arg)?,
            Some("-o" | "--output") => conversion.output = Some(value(&mut args, &arg)?.into()),
            Some("--upper") => conversion.options.case = LetterCase::Upper,
            Some("--lower") => conversion.options.case = LetterCase::Lower,
            Some("--no-marks") => conversion.options.remove_marks = true,
            Some("--lossy") => conversion.options.lossy = true,
            Some("-m" | "--mviqr") => conversion.options.viqr_mixed = true,
            Some("--rtf") => conversion.format = Format::Rich,
            Some("--rtf-text") => conversion.format = Format::Extract,
            Some("--clipboard") => conversion.clipboard = true,
            Some("--") => positional = true,
            Some(text) if text.starts_with('-') && text != "-" => {
                return Err(invalid(format!("unknown option {text}")));
            }
            _ => {
                if conversion.input.is_some() {
                    return Err(invalid("only one input file may be specified"));
                }
                conversion.input = Some(arg.into());
            }
        }
    }
    Ok(Command::Convert(conversion))
}

fn charset_arg(args: &mut impl Iterator<Item = OsString>, flag: &OsStr) -> io::Result<Charset> {
    value(args, flag)?
        .to_str()
        .ok_or_else(|| invalid("charset name must be UTF-8"))?
        .parse()
}

fn value(args: &mut impl Iterator<Item = OsString>, flag: &OsStr) -> io::Result<OsString> {
    args.next()
        .ok_or_else(|| invalid(format!("missing value for {}", flag.to_string_lossy())))
}

fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message.into())
}
