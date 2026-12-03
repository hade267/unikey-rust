use unikey_clipboard::{Input, RichText, prepare};
use unikey_encoding::{Charset, LetterCase, Options};

#[test]
fn keeps_the_reported_copy_paste_data_unchanged() {
    let text = "MjYtMDQtMTNUMTc6NDM6MzUuNTMxWiJ9fQ";
    let before: Vec<_> = text.encode_utf16().collect();
    let after = prepare(Input::Unicode(&before), Options::default()).unwrap();
    assert_eq!(after.text, before);
    assert!(after.rtf.is_none());
}

#[test]
fn rich_conversion_produces_both_formats_from_the_same_text() {
    let input = br"{\rtf1{\b Vie^.t} Nam}";
    let after = prepare(
        Input::Rtf {
            data: input,
            source: Some(Charset::Viqr),
            mode: RichText::Retain,
        },
        Options {
            case: LetterCase::Upper,
            ..Options::default()
        },
    )
    .unwrap();
    assert_eq!(String::from_utf16(&after.text).unwrap(), "VIỆT NAM");
    let rich = after.rtf.unwrap();
    assert!(rich.windows(4).any(|p| p == b"{\\b "));
    assert_eq!(
        unikey_rtf::extract(&rich, None, Options::default()).unwrap(),
        "VIỆT NAM"
    );
}

#[test]
fn preparation_rejects_truncation_and_embedded_nuls() {
    assert!(prepare(Input::Unicode(&[0xd800]), Options::default()).is_err());
    assert!(
        prepare(
            Input::Unicode(&[b'a' as u16, 0, b'b' as u16]),
            Options::default()
        )
        .is_err()
    );
    assert!(
        prepare(
            Input::Rtf {
                data: br"{\rtf1",
                source: None,
                mode: RichText::Retain
            },
            Options::default()
        )
        .is_err()
    );
}
