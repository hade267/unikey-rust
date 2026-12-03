use unikey_encoding::{Charset, Options, convert};

fn transcode(input: &[u8], from: Charset, to: Charset) -> std::io::Result<Vec<u8>> {
    let mut out = Vec::new();
    convert(input, &mut out, from, to, Options::default())?;
    Ok(out)
}

#[test]
fn converts_legacy_charsets_and_preserves_unicode() {
    let phrase = "Việt Nam";
    for &(name, charset) in Charset::NAMES {
        let bytes = transcode(phrase.as_bytes(), Charset::Utf8, charset).unwrap();
        if charset != Charset::Utf8 {
            assert_ne!(bytes, phrase.as_bytes(), "{name}");
        }
        assert_eq!(
            transcode(&bytes, charset, Charset::Utf8).unwrap(),
            phrase.as_bytes(),
            "{name}"
        );
    }
    let unicode = "Tiếng Việt 🦀";
    let bytes = transcode(unicode.as_bytes(), Charset::Utf8, Charset::Unicode).unwrap();
    assert_eq!(&bytes[..2], &[0xff, 0xfe]);
    assert_eq!(
        transcode(&bytes, Charset::Unicode, Charset::Utf8).unwrap(),
        unicode.as_bytes()
    );
}

#[test]
fn rejects_incomplete_unicode() {
    for (input, charset) in [
        (&[0xe1, 0xba][..], Charset::Utf8),
        (&[0x61][..], Charset::Unicode),
    ] {
        assert_eq!(
            transcode(input, charset, Charset::Utf8).unwrap_err().kind(),
            std::io::ErrorKind::InvalidData
        );
    }
}

#[test]
fn sourceforge_228_composes_mixed_vietnamese_once() {
    let input =
        "pha\u{309}i nộp mô\u{323}t ngày, ha\u{300}nh đo\u{323}\u{302}ng, sư\u{323} viê\u{323}c";
    let expected = "phải nộp một ngày, hành động, sự việc";
    let utf16: Vec<u8> = input.encode_utf16().flat_map(u16::to_le_bytes).collect();
    assert_eq!(
        transcode(&utf16, Charset::UnicodeComposite, Charset::Utf8).unwrap(),
        expected.as_bytes()
    );
    let cp1258 = b"pha\xd2i n\xf4\xf2p m\xf4\xf2t ng\xe0y";
    assert_eq!(
        transcode(cp1258, Charset::Cp1258, Charset::Utf8).unwrap(),
        "phải nộp một ngày".as_bytes()
    );
}

#[test]
fn sourceforge_218_does_not_guess_a_different_encoding_for_valid_utf8() {
    // The reported mojibake is itself a legal UTF-8 string.
    let input = "Tá»•ng";
    assert_eq!(
        transcode(input.as_bytes(), Charset::Utf8, Charset::Utf8).unwrap(),
        input.as_bytes()
    );
}

#[test]
fn lossy_utf16_does_not_consume_the_character_after_a_bad_surrogate() {
    let input = [0x00, 0xd8, b'A', 0x00];
    let mut out = Vec::new();
    convert(
        &input[..],
        &mut out,
        Charset::Unicode,
        Charset::Utf8,
        Options {
            lossy: true,
            ..Options::default()
        },
    )
    .unwrap();
    assert_eq!(out, "�A".as_bytes());
}
