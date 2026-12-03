use unikey_encoding::{Charset, LetterCase, Options};
use unikey_rtf::{extract, rewrite_unicode};

#[test]
fn decodes_fonts_unicode_fallback_and_table_text() {
    let document = br"{\rtf1\ansi\ansicpg1252\deff0{\fonttbl{\f0\fcharset0 Arial;}{\f1\fcharset163 Times;}}caf\'e9\par \f1 Vi\'ea\'f2t\cell \f0 Nam\row \uc2\u-10178??\u-8832\'3f\'3f \{x\}\\}";
    assert_eq!(
        extract(document, None, Options::default()).unwrap(),
        "café\nViệt\tNam\n🦀 {x}\\"
    );
}

#[test]
fn rewrite_keeps_formatting_and_opaque_destinations() {
    let document = br"{\rtf1\ansi{\fonttbl{\f0 Arial;}}{\info{\title Vie^.t}}{\b Vie^.t} Nam{\*\unknown Vie^.t}{\pict\bin3 {\}}}";
    let result = rewrite_unicode(document, Some(Charset::Viqr), Options::default()).unwrap();
    let rtf = std::str::from_utf8(&result).unwrap();
    assert!(rtf.contains(r"{\b "));
    assert!(rtf.contains(r"{\info{\title Vie^.t}}"));
    assert!(rtf.contains(r"{\*\unknown Vie^.t}"));
    assert!(rtf.contains(r"{\pict\bin3 {\}}"));
    assert_eq!(
        extract(&result, None, Options::default()).unwrap(),
        "Việt Nam"
    );
}

#[test]
fn rewrites_unicode_runs_and_applies_case_once() {
    let document = br"{\rtf1{\i Vi\u7879?t} Nam}";
    let options = Options {
        case: LetterCase::Upper,
        ..Options::default()
    };
    let result = rewrite_unicode(document, None, options).unwrap();
    assert_eq!(
        extract(&result, None, Options::default()).unwrap(),
        "VIỆT NAM"
    );
}

#[test]
fn uses_unicode_alternative_without_importing_the_ansi_fallback() {
    let document = br"{\rtf1{\upr{Viet}{\*\ud Vi\u7879?t}} Nam}";
    assert_eq!(
        extract(document, None, Options::default()).unwrap(),
        "Việt Nam"
    );
    let result = rewrite_unicode(document, None, Options::default()).unwrap();
    assert_eq!(
        extract(&result, None, Options::default()).unwrap(),
        "Việt Nam"
    );
    assert!(
        std::str::from_utf8(&result)
            .unwrap()
            .contains(r"{\upr{Viet}{\*\ud ")
    );
}

#[test]
fn rejects_truncated_binary_unbalanced_groups_invalid_unicode_and_excess_depth() {
    for input in [
        &br"{\rtf1{\pict\bin50 AB}}"[..],
        br"{\rtf1{\b text}",
        br"{\rtf1\u-10178?}",
        br"{\rtf1\'GZ}",
        br"{\rtf1}more",
    ] {
        assert!(
            extract(input, None, Options::default()).is_err(),
            "{input:?}"
        );
    }
    let deep = format!("{{\\rtf1{}{}}}", "{".repeat(300), "}".repeat(300));
    assert!(extract(deep.as_bytes(), None, Options::default()).is_err());
}
