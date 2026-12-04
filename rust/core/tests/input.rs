use unikey_core::{Engine, Method};

#[test]
fn cooks_restores_the_english_word_on_space() {
    let mut engine = Engine::new(Method::Telex);
    let mut text = String::new();
    for key in "cooks ".chars() {
        apply(&mut text, engine.key(key));
        println!("{key:?} -> {text:?}");
    }
    assert_eq!(text, "cooks ");
}

#[test]
fn standalone_aa_space_does_not_duplicate_the_restored_text() {
    let mut engine = Engine::new(Method::Telex);
    let mut text = String::new();
    for key in "aa ".chars() {
        let edit = engine.key(key);
        apply(&mut text, edit);
    }
    assert_eq!(text, "â ");
}

#[test]
fn repeated_telex_shape_undo_stays_literal_at_a_word_boundary() {
    for (input, expected) in [
        ("aaa ", "aa "),
        ("eee ", "ee "),
        ("ooo ", "oo "),
        ("ddd ", "dd "),
        ("ww ", "w "),
        ("AAA ", "AA "),
        ("aaa,", "aa,"),
    ] {
        assert_eq!(
            type_word(Method::Telex, input),
            expected,
            "input: {input:?}"
        );
    }
}

#[test]
fn shape_undo_survives_boundary_backspace_and_resets_when_deleted() {
    let mut engine = Engine::new(Method::Telex);
    let mut text = String::new();
    for key in "aaa ".chars() {
        apply(&mut text, engine.key(key));
    }
    assert_eq!(text, "aa ");
    apply(&mut text, engine.backspace());
    apply(&mut text, engine.key(' '));
    assert_eq!(text, "aa ");
    apply(&mut text, engine.backspace());
    apply(&mut text, engine.backspace());
    apply(&mut text, engine.key('a'));
    apply(&mut text, engine.key(' '));
    assert_eq!(text, "â ");
    for key in "cafc ".chars() {
        apply(&mut text, engine.key(key));
    }
    assert_eq!(text, "â cafc ");
}

#[test]
fn vni_and_viqr_shape_undo_do_not_reinsert_the_modifier_on_space() {
    assert_eq!(type_word(Method::Vni, "a66 "), "a6 ");
    assert_eq!(type_word(Method::Viqr, "a^^ "), "a^ ");
}

#[test]
fn repeated_boundaries_keep_backspace_at_the_actual_word() {
    for separators in ["  ", " ,", "...", " \t "] {
        let mut engine = Engine::new(Method::Telex);
        let mut text = String::new();
        for ch in format!("hoa{separators}").chars() {
            apply(&mut text, engine.key(ch));
        }
        apply(&mut text, engine.backspace());
        apply(&mut text, engine.key('f'));
        let mut expected = format!("hoa{separators}");
        expected.pop();
        expected.push('f');
        assert_eq!(text, expected);
    }
}

#[test]
fn sourceforge_785_accepts_semicolon_as_the_dot_below_key() {
    let keys = unikey_core::parse_keymap("; description\n; = Tone5 ; dấu nặng\n").unwrap();
    let mut engine = Engine::new(Method::Telex);
    engine.set_keymap(keys);
    let mut result = String::new();
    for ch in "a;".chars() {
        apply(&mut result, engine.key(ch));
    }
    assert_eq!(result, "ạ");
}

#[test]
fn sourceforge_764_accepts_tones_on_inh() {
    for (keys, expected) in [("tinhs", "tính"), ("binhf", "bình"), ("dinhj", "dịnh")] {
        assert_eq!(type_word(Method::Telex, keys), expected);
    }
}

#[test]
fn failed_macro_import_preserves_the_active_table() {
    let mut engine = Engine::new(Method::Telex);
    engine.import_macros(&b"vn:Vie^.t Nam"[..]).unwrap();
    assert!(engine.import_macros(&b"invalid file"[..]).is_err());
    let mut result = String::new();
    for ch in "vn ".chars() {
        apply(&mut result, engine.key(ch));
    }
    assert_eq!(result, "Việt Nam ");
}

#[test]
fn macro_expansion_can_cross_the_legacy_1024_byte_boundary() {
    let expansion = "Việt ".repeat(400);
    let file = format!(";*** version=1 ***\nvn:{expansion}\n");
    let table = unikey_config::MacroTable::read(std::io::Cursor::new(file)).unwrap();
    let mut engine = Engine::new(Method::Telex);
    engine.set_macros(table);
    let mut result = String::new();
    for ch in "vn ".chars() {
        apply(&mut result, engine.key(ch));
    }
    assert_eq!(result, format!("{expansion} "));
}

#[test]
fn sourceforge_798_keeps_qu_outside_the_vowel_cluster() {
    for (method, keys) in [
        (Method::Telex, "quas"),
        (Method::Vni, "qua1"),
        (Method::Viqr, "qua'"),
    ] {
        assert_eq!(type_word(method, keys), "quá");
    }
}

#[test]
fn sourceforge_760_and_803_handle_gi_as_an_onset_without_losing_case() {
    assert_eq!(type_word(Method::Telex, "Giangf"), "Giàng");
    assert_eq!(type_word(Method::Telex, "Giowis"), "Giới");
    assert_eq!(type_word(Method::Telex, "gis"), "gí");
}

#[test]
fn sourceforge_286_viqr_tilde_is_a_tone() {
    assert_eq!(type_word(Method::Viqr, "go~ mo^~i"), "gõ mỗi");
}

#[test]
fn sourceforge_808_backspace_removes_one_visible_character() {
    for (keys, expected) in [("hoaf", "hò"), ("nguyeenx", "nguyễ"), ("coongj", "cộn")] {
        let mut engine = Engine::new(Method::Telex);
        let mut text = String::new();
        for ch in keys.chars() {
            apply(&mut text, engine.key(ch));
        }
        apply(&mut text, engine.backspace());
        assert_eq!(text, expected);
    }
}

#[test]
fn backspace_does_not_invent_a_utf16_length_for_text_outside_the_session() {
    let mut engine = Engine::new(Method::Telex);
    assert!(engine.backspace().native_backspace);
    engine.key('🦀');
    let edit = engine.backspace();
    assert!(!edit.native_backspace);
    assert_eq!((edit.remove_chars, edit.remove_utf16), (1, 2));
}

#[test]
fn telex_w_handles_standalone_u_horn_double_undo_and_ua_cluster() {
    assert_eq!(type_word(Method::Telex, "w"), "ư");
    assert_eq!(type_word(Method::Telex, "W"), "Ư");
    assert_eq!(type_word(Method::Telex, "ww"), "w");
    assert_eq!(type_word(Method::Telex, "WW"), "W");
    assert_eq!(type_word(Method::Telex, "twf"), "từ");
    assert_eq!(type_word(Method::SimpleTelex, "w"), "w");
    assert_eq!(type_word(Method::Telex, "muaw"), "mưa");
    assert_eq!(type_word(Method::Telex, "chuaw"), "chưa");
    assert_eq!(type_word(Method::Telex, "suawr"), "sửa");
    assert_eq!(type_word(Method::Telex, "quawng"), "quăng");
    assert_eq!(type_word(Method::Telex, "hoawcj"), "hoặc");
    assert_eq!(type_word(Method::Telex, "thuowng"), "thương");
}

#[test]
fn spell_check_blocks_diacritics_in_non_vietnamese_words_and_auto_restores() {
    // Invalid initial consonant clusters (`dx`, `cl`, `st`, `pr`, `f`) never receive marks.
    assert_eq!(type_word(Method::Telex, "dxcas"), "dxcas");
    assert_eq!(type_word(Method::Telex, "dxcasd"), "dxcasd");
    assert_eq!(type_word(Method::Telex, "class"), "class");
    assert_eq!(type_word(Method::Telex, "struct"), "struct");
    assert_eq!(type_word(Method::Telex, "function"), "function");
    assert_eq!(type_word(Method::Telex, "add"), "add");
    assert_eq!(type_word(Method::Telex, "arr[0]"), "arr[0]");

    // Stop codas (c, ch, p, t) reject huyền, hỏi, ngã and auto-restore on word boundary.
    assert_eq!(type_word(Method::Telex, "cacf"), "cacf");
    assert_eq!(type_word(Method::Telex, "cafc "), "cafc ");
    assert_eq!(type_word(Method::Telex, "cacs"), "các");
    assert_eq!(type_word(Method::Telex, "cacj"), "cạc");

    // Words that turn non-Vietnamese mid-syllable auto-restore on space.
    assert_eq!(type_word(Method::Telex, "const "), "const ");
    assert_eq!(type_word(Method::Telex, "windows "), "windows ");

    // Valid Vietnamese exceptions and abbreviations still work.
    assert_eq!(type_word(Method::Telex, "quynhf"), "quỳnh");
    assert_eq!(type_word(Method::Telex, "gieengs"), "giếng");
    assert_eq!(type_word(Method::Telex, "ginf"), "gìn");
    assert_eq!(type_word(Method::Telex, "thuwong"), "thương");
    assert_eq!(type_word(Method::Telex, "hdd"), "hđ");

    // Disabling spell check restores free marking behavior.
    let mut engine = Engine::new(Method::Telex);
    engine.set_spell_check(false);
    let mut out = String::new();
    for ch in "dxcas".chars() {
        apply(&mut out, engine.key(ch));
    }
    assert_eq!(out, "dxcá");
}

#[test]
fn multi_word_backspace_tone_relocation_free_marking_and_smart_macros() {
    // 1. Backspacing across a word boundary resumes editing the previous word.
    let mut engine = Engine::new(Method::Telex);
    let mut text = String::new();
    for ch in "tieesng Viet ".chars() {
        apply(&mut text, engine.key(ch));
    }
    assert_eq!(text, "tiếng Viet ");
    apply(&mut text, engine.backspace()); // deletes space, restores "Viet"
    assert_eq!(text, "tiếng Viet");
    for ch in "ej".chars() {
        apply(&mut text, engine.key(ch));
    }
    assert_eq!(text, "tiếng Việt");

    // 2. Backspace re-relocates tone in classic mode (`hoàn` -> Backspace -> `hòa`).
    let mut classic = Engine::new(Method::Telex);
    let mut out = String::new();
    for ch in "hoafn".chars() {
        apply(&mut out, classic.key(ch));
    }
    assert_eq!(out, "hoàn");
    apply(&mut out, classic.backspace());
    assert_eq!(out, "hòa");

    // 3. Strict marking (`free_marking = false`) rejects delayed marks.
    let mut strict = Engine::new(Method::Telex);
    strict.set_free_marking(false);
    let mut strict_out = String::new();
    for ch in "dod".chars() {
        apply(&mut strict_out, strict.key(ch));
    }
    assert_eq!(strict_out, "dod");

    // 4. Smart macro case adaptation + macro when Vietnamese is off.
    let mut mac = Engine::new(Method::Telex);
    mac.import_macros(&b";*** version=1 ***\nko:kh\xC3\xB4ng\n"[..])
        .unwrap();
    mac.set_macro_in_english(true);
    let mut m_out = String::new();
    for ch in "ko Ko KO ".chars() {
        apply(&mut m_out, mac.key(ch));
    }
    assert_eq!(m_out, "không Không KHÔNG ");

    let mut eng_out = String::new();
    for ch in "tieesng Ko ".chars() {
        apply(&mut eng_out, mac.key_english(ch));
    }
    assert_eq!(eng_out, "tieesng Không ");
}

#[test]
fn quick_telex_and_dynamic_macro_expander_work() {
    let mut engine = Engine::new(Method::Telex);
    engine.set_quick_telex(true);
    let mut out = String::new();
    for ch in "ccaof gguwax nnuyeenx ppas ttichs kkoong qqas ".chars() {
        apply(&mut out, engine.key(ch));
    }
    assert_eq!(out, "chào giữa nguyễn phá thích không quá ");

    // Triple-press undoes quick telex (`ccc` -> `cc`).
    let mut undo = String::new();
    for ch in "ccc".chars() {
        apply(&mut undo, engine.key(ch));
    }
    assert_eq!(undo, "cc");

    // Dynamic macro expander (`%date%`) + macro_enabled toggle.
    engine.reset();
    engine
        .import_macros(&b";*** version=1 ***\nngay:H\xC3\xB4m nay %date%\n"[..])
        .unwrap();
    engine.set_macro_expander(Some(|text| text.replace("%date%", "03/12/2026")));
    let mut expanded = String::new();
    for ch in "ngay ".chars() {
        apply(&mut expanded, engine.key(ch));
    }
    assert_eq!(expanded, "Hôm nay 03/12/2026 ");

    engine.set_macro_enabled(false);
    let mut disabled = String::new();
    for ch in "ngay ".chars() {
        apply(&mut disabled, engine.key(ch));
    }
    assert_eq!(disabled, "ngay ");
}

fn type_word(method: Method, input: &str) -> String {
    let mut engine = Engine::new(method);
    let mut result = String::new();
    for ch in input.chars() {
        apply(&mut result, engine.key(ch));
    }
    result
}

fn apply(text: &mut String, edit: unikey_core::Edit) {
    for _ in 0..edit.remove_chars {
        text.pop()
            .expect("edit cannot remove beyond the visible text");
    }
    text.push_str(&edit.insert);
}
