use crate::{KeyAction, Method, ShapeAction};
use std::collections::BTreeMap;
use std::io::{self, ErrorKind};

pub(crate) fn action(method: Method, ch: char) -> Option<KeyAction> {
    use KeyAction::{DMark, Escape, Map, Shape, Tone};
    use ShapeAction::{Bowl, Horn, HornOrBowl, Roof, TelexW};

    Some(match method {
        Method::Telex | Method::SimpleTelex => match ch.to_ascii_lowercase() {
            'z' => Tone(0),
            's' => Tone(1),
            'f' => Tone(2),
            'r' => Tone(3),
            'x' => Tone(4),
            'j' => Tone(5),
            base @ ('a' | 'e' | 'o') => Shape(Roof(Some(base))),
            'w' if method == Method::Telex => Shape(TelexW),
            'w' => Shape(HornOrBowl),
            'd' => DMark,
            '[' if method == Method::Telex => Map('ơ'),
            ']' if method == Method::Telex => Map('ư'),
            '{' if method == Method::Telex => Map('Ơ'),
            '}' if method == Method::Telex => Map('Ư'),
            _ => return None,
        },
        Method::Vni => match ch {
            '0'..='5' => Tone(ch as u8 - b'0'),
            '6' => Shape(Roof(None)),
            '7' => Shape(Horn(None)),
            '8' => Shape(Bowl),
            '9' => DMark,
            _ => return None,
        },
        Method::Viqr => match ch {
            '0' => Tone(0),
            '\'' => Tone(1),
            '\x60' => Tone(2),
            '?' => Tone(3),
            '~' => Tone(4),
            '.' => Tone(5),
            '^' => Shape(Roof(None)),
            '+' | '*' => Shape(Horn(None)),
            '(' => Shape(Bowl),
            'd' | 'D' => DMark,
            '\\' => Escape,
            _ => return None,
        },
        Method::Microsoft => match ch {
            '8' | '*' => Tone(1),
            '5' | '%' => Tone(2),
            '6' | '^' => Tone(3),
            '7' | '&' => Tone(4),
            '9' | '(' => Tone(5),
            '1' => Map('ă'),
            '!' => Map('Ă'),
            '2' => Map('â'),
            '@' => Map('Â'),
            '3' => Map('ê'),
            '#' => Map('Ê'),
            '4' => Map('ô'),
            '$' => Map('Ô'),
            '0' => Map('đ'),
            ')' => Map('Đ'),
            '[' => Map('ư'),
            '{' => Map('Ư'),
            ']' => Map('ơ'),
            '}' => Map('Ơ'),
            _ => return None,
        },
    })
}

/// Parse the legacy per-key format. A semicolon starts a comment except when
/// it is itself the key immediately preceding the equals sign.
pub fn parse_keymap(text: &str) -> io::Result<BTreeMap<char, KeyAction>> {
    let mut keys = BTreeMap::new();
    for (index, line) in text.trim_start_matches('\u{feff}').lines().enumerate() {
        let mut chars = line.trim().chars();
        let Some(key) = chars.next() else { continue };
        let definition = chars.as_str().trim_start().strip_prefix('=');
        if key == ';' && definition.is_none() {
            continue;
        }
        let error = |message: &str| {
            io::Error::new(
                ErrorKind::InvalidData,
                format!("keymap line {}: {message}", index + 1),
            )
        };
        let label = definition.ok_or_else(|| error("expected a single key followed by '='"))?;
        let label = label.split(';').next().unwrap_or("").trim();
        let action = parse_action(label).ok_or_else(|| error("unknown key action"))?;
        let key = if matches!(action, KeyAction::Map(_)) {
            key
        } else {
            key.to_ascii_lowercase()
        };
        if keys.insert(key, action).is_some() {
            return Err(error("duplicate key"));
        }
    }
    Ok(keys)
}

fn parse_action(label: &str) -> Option<KeyAction> {
    use KeyAction::{DMark, Escape, Map, Shape, Tone};
    use ShapeAction::{Bowl, Horn, HornOrBowl, Roof, TelexW};

    Some(match label {
        "Roof-All" => Shape(Roof(None)),
        "Roof-A" => Shape(Roof(Some('a'))),
        "Roof-E" => Shape(Roof(Some('e'))),
        "Roof-O" => Shape(Roof(Some('o'))),
        "Hook-Bowl" => Shape(HornOrBowl),
        "Hook-UO" => Shape(Horn(None)),
        "Hook-U" => Shape(Horn(Some('u'))),
        "Hook-O" => Shape(Horn(Some('o'))),
        "Bowl" => Shape(Bowl),
        "D-Mark" => DMark,
        "Telex-W" => Shape(TelexW),
        "Escape" => Escape,
        "DD" => Map('Đ'),
        "dd" => Map('đ'),
        "A^" => Map('Â'),
        "a^" => Map('â'),
        "A(" => Map('Ă'),
        "a(" => Map('ă'),
        "E^" => Map('Ê'),
        "e^" => Map('ê'),
        "O^" => Map('Ô'),
        "o^" => Map('ô'),
        "O+" => Map('Ơ'),
        "o+" => Map('ơ'),
        "U+" => Map('Ư'),
        "u+" => Map('ư'),
        _ => {
            let tone = label.strip_prefix("Tone")?.as_bytes();
            let [digit @ b'0'..=b'5'] = tone else {
                return None;
            };
            Tone(digit - b'0')
        }
    })
}
