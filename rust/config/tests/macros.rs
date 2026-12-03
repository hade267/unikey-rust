use std::io::Cursor;
use unikey_config::MacroTable;

#[test]
fn sourceforge_227_preserves_entries_after_1024() {
    let mut value = String::from(";DO NOT DELETE THIS LINE*** version=1 ***\n");
    for i in 0..1100 {
        value.push_str(&format!("key{i}:Nội dung {i}\n"));
    }
    let macros = MacroTable::read(Cursor::new(value)).unwrap();
    assert_eq!(macros.len(), 1100);
    assert_eq!(macros.get("key1024"), Some("Nội dung 1024"));
    assert_eq!(macros.get("key1099"), Some("Nội dung 1099"));
    let mut saved = Vec::new();
    macros.write(&mut saved).unwrap();
    assert_eq!(MacroTable::read(Cursor::new(saved)).unwrap(), macros);
}

#[test]
fn preserves_long_expansions_and_colons() {
    let text = "https://ví-dụ:443/".repeat(100);
    let input = format!("\u{feff}DO NOT DELETE THIS LINE*** version=1 ***\r\nurl:{text}\r\n");
    let macros = MacroTable::read(Cursor::new(input)).unwrap();
    assert_eq!(macros.get("url"), Some(text.as_str()));
}

#[test]
fn reads_legacy_viqr_and_empty_files_and_rejects_bad_data() {
    let macros = MacroTable::read(Cursor::new(b"vn:Vie^.t Nam")).unwrap();
    assert_eq!(macros.get("vn"), Some("Việt Nam"));
    assert_eq!(MacroTable::read(Cursor::new(b"")).unwrap().len(), 0);
    for data in [
        &b";*** version=2 ***\nkey:value"[..],
        &b";*** version=1 ***\nkey:\xff"[..],
        &b";*** version=1 ***\nkey:one\nkey:two"[..],
    ] {
        assert!(MacroTable::read(Cursor::new(data)).is_err());
    }
}
