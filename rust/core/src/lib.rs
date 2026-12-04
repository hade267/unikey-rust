#![forbid(unsafe_code)]

mod mapping;
mod syllable;
mod vowels;

use mapping::action;
pub use mapping::parse_keymap;
use syllable::{Cons, V, is_valid_cvc, parse_syllable};
use unikey_config::MacroTable;
use vowels::{Shape, vowel, with_tone};

const MAX_HISTORY_WORDS: usize = 16;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Method {
    #[default]
    Telex,
    SimpleTelex,
    Vni,
    Viqr,
    Microsoft,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum KeyAction {
    Tone(u8),
    Shape(ShapeAction),
    DMark,
    Map(char),
    Escape,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ShapeAction {
    Roof(Option<char>),
    Horn(Option<char>),
    Bowl,
    HornOrBowl,
    TelexW,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Edit {
    pub remove_chars: usize,
    pub remove_utf16: usize,
    pub insert: String,
    /// The engine does not own the preceding text. Forward one native Backspace.
    pub native_backspace: bool,
}

impl Edit {
    fn between(old: &[char], new: &[char]) -> Self {
        let prefix = old.iter().zip(new).take_while(|(a, b)| a == b).count();
        Self {
            remove_chars: old.len() - prefix,
            remove_utf16: old[prefix..].iter().map(|ch| ch.len_utf16()).sum(),
            insert: new[prefix..].iter().collect(),
            native_backspace: false,
        }
    }
}

struct WordFrame {
    word: Vec<char>,
    raw: Vec<char>,
    raw_offsets: Vec<usize>,
    literal_undo_at: Option<usize>,
    separator: char,
}

pub struct Engine {
    method: Method,
    modern_tones: bool,
    spell_check: bool,
    auto_non_vn_restore: bool,
    free_marking: bool,
    macro_enabled: bool,
    macro_in_english: bool,
    quick_telex: bool,
    macro_expander: Option<fn(&str) -> String>,
    word: Vec<char>,
    before: Vec<char>,
    raw: Vec<char>,
    raw_offsets: Vec<usize>,
    literal_undo_at: Option<usize>,
    history: Vec<WordFrame>,
    escape: bool,
    telex_w_mapped: bool,
    quick_telex_pair: Option<char>,
    custom: Option<std::collections::BTreeMap<char, KeyAction>>,
    macros: MacroTable,
}

impl Default for Engine {
    fn default() -> Self {
        Self {
            method: Method::default(),
            modern_tones: false,
            spell_check: true,
            auto_non_vn_restore: true,
            free_marking: true,
            macro_enabled: true,
            macro_in_english: false,
            quick_telex: false,
            macro_expander: None,
            word: Vec::new(),
            before: Vec::new(),
            raw: Vec::new(),
            raw_offsets: Vec::new(),
            literal_undo_at: None,
            history: Vec::new(),
            escape: false,
            telex_w_mapped: false,
            quick_telex_pair: None,
            custom: None,
            macros: MacroTable::default(),
        }
    }
}

impl Engine {
    pub fn new(method: Method) -> Self {
        Self {
            method,
            ..Self::default()
        }
    }

    pub fn set_modern_tones(&mut self, enabled: bool) {
        self.modern_tones = enabled;
    }

    pub fn set_spell_check(&mut self, enabled: bool) {
        self.spell_check = enabled;
    }

    pub fn set_auto_non_vn_restore(&mut self, enabled: bool) {
        self.auto_non_vn_restore = enabled;
    }

    pub fn set_free_marking(&mut self, enabled: bool) {
        self.free_marking = enabled;
    }

    pub fn set_macro_enabled(&mut self, enabled: bool) {
        self.macro_enabled = enabled;
    }

    pub fn set_macro_in_english(&mut self, enabled: bool) {
        self.macro_in_english = enabled;
    }

    pub fn set_quick_telex(&mut self, enabled: bool) {
        self.quick_telex = enabled;
    }

    pub fn set_macro_expander(&mut self, expander: Option<fn(&str) -> String>) {
        self.macro_expander = expander;
    }

    pub fn set_method(&mut self, method: Method) {
        self.reset();
        self.method = method;
        self.custom = None;
    }

    pub fn set_macros(&mut self, macros: MacroTable) {
        self.macros = macros;
    }

    pub fn import_macros(&mut self, reader: impl std::io::BufRead) -> std::io::Result<usize> {
        let table = MacroTable::read(reader)?;
        let count = table.len();
        self.set_macros(table);
        Ok(count)
    }

    pub fn set_keymap(&mut self, keys: std::collections::BTreeMap<char, KeyAction>) {
        self.reset();
        self.custom = Some(keys);
    }

    pub fn reset(&mut self) {
        self.clear_current_word();
        self.history.clear();
    }

    fn clear_current_word(&mut self) {
        self.word.clear();
        self.raw.clear();
        self.raw_offsets.clear();
        self.literal_undo_at = None;
        self.escape = false;
        self.telex_w_mapped = false;
        self.quick_telex_pair = None;
    }

    /// Handles a key while Vietnamese typing is disabled, expanding macros on word
    /// boundaries when `macro_enabled` and `macro_in_english` are enabled.
    pub fn key_english(&mut self, key: char) -> Edit {
        self.before.clone_from(&self.word);
        if !self.macro_enabled || !self.macro_in_english || self.macros.is_empty() {
            self.reset();
            return Edit {
                remove_chars: 0,
                remove_utf16: 0,
                insert: key.to_string(),
                native_backspace: false,
            };
        }
        if is_boundary(key) {
            let expanded = self.lookup_macro();
            let edit = match expanded {
                Some(expansion) => {
                    let mut insert = String::with_capacity(expansion.len() + key.len_utf8());
                    insert.push_str(&expansion);
                    insert.push(key);
                    self.history.clear();
                    Edit {
                        remove_chars: self.before.len(),
                        remove_utf16: self.before.iter().map(|ch| ch.len_utf16()).sum(),
                        insert,
                        native_backspace: false,
                    }
                }
                None => {
                    self.push_history(key);
                    Edit {
                        remove_chars: 0,
                        remove_utf16: 0,
                        insert: key.to_string(),
                        native_backspace: false,
                    }
                }
            };
            self.clear_current_word();
            return edit;
        }
        self.word.push(key);
        self.raw.push(key);
        self.raw_offsets.push(self.raw.len());
        self.finish_edit()
    }

    pub fn key(&mut self, key: char) -> Edit {
        self.before.clone_from(&self.word);
        if self.escape {
            self.escape = false;
            self.telex_w_mapped = false;
            self.quick_telex_pair = None;
            self.word.pop();
            self.raw_offsets.pop();
            return self.finish_key(key, false);
        }
        if self.quick_telex
            && let Some(edit) = self.try_quick_telex(key)
        {
            return edit;
        }
        self.quick_telex_pair = None;
        let operation = match &self.custom {
            Some(map) => map
                .get(&key)
                .copied()
                .or_else(|| map.get(&key.to_ascii_lowercase()).copied()),
            None => action(self.method, key),
        };
        if !matches!(operation, Some(KeyAction::Shape(ShapeAction::TelexW))) {
            self.telex_w_mapped = false;
        }
        let consumed = match operation {
            Some(KeyAction::Tone(tone)) => self.adjust_tone(tone),
            Some(KeyAction::DMark) => self.d_mark(),
            Some(KeyAction::Shape(ShapeAction::TelexW)) => return self.telex_w(key),
            Some(KeyAction::Shape(shape)) => self.adjust_shape(shape),
            Some(KeyAction::Map(value)) => return self.append_mapped(key, value),
            Some(KeyAction::Escape) => {
                self.escape = true;
                self.word.push(key);
                self.raw.push(key);
                self.raw_offsets.push(self.raw.len());
                return self.finish_edit();
            }
            None => false,
        };
        if consumed {
            self.raw.push(key);
            return self.finish_edit();
        }
        self.finish_key(key, operation.is_none())
    }

    pub fn backspace(&mut self) -> Edit {
        self.escape = false;
        self.telex_w_mapped = false;
        if self.word.is_empty() {
            if let Some(previous) = self.history.pop() {
                self.word = previous.word;
                self.raw = previous.raw;
                self.raw_offsets = previous.raw_offsets;
                self.literal_undo_at = previous.literal_undo_at;
                return Edit {
                    remove_chars: 1,
                    remove_utf16: previous.separator.len_utf16(),
                    insert: String::new(),
                    native_backspace: false,
                };
            }
            return Edit {
                native_backspace: true,
                ..Edit::default()
            };
        }
        self.before.clone_from(&self.word);
        let popped = self.word.pop();
        self.raw_offsets.pop();
        self.raw
            .truncate(self.raw_offsets.last().copied().unwrap_or(0));
        if self
            .literal_undo_at
            .is_some_and(|position| position > self.raw.len())
        {
            self.literal_undo_at = None;
        }
        // Mirror `UkEngine::processBackspace`: when removing a trailing character that
        // did not carry the tone (e.g. `hoàn` -> Backspace -> `hòa` in classic mode),
        // re-relocate the remaining tone to its proper position.
        if popped.is_some_and(|ch| vowel(ch).is_none_or(|v| v.tone == 0))
            && (!self.spell_check || parse_syllable(&self.word).is_some())
        {
            self.relocate_tone();
        }
        Edit::between(&self.before, &self.word)
    }

    pub fn restore_keystrokes(&mut self) -> Edit {
        let edit = Edit::between(&self.word, &self.raw);
        self.clear_current_word();
        edit
    }

    fn push_history(&mut self, separator: char) {
        if self.history.len() >= MAX_HISTORY_WORDS {
            self.history.remove(0);
        }
        self.history.push(WordFrame {
            word: std::mem::take(&mut self.word),
            raw: std::mem::take(&mut self.raw),
            raw_offsets: std::mem::take(&mut self.raw_offsets),
            literal_undo_at: self.literal_undo_at.take(),
            separator,
        });
    }

    fn try_quick_telex(&mut self, key: char) -> Option<Edit> {
        let lower = key.to_ascii_lowercase();
        let second = match lower {
            'c' => 'h',
            'g' => 'i',
            'k' => 'h',
            'n' => 'g',
            'p' => 'h',
            'q' => 'u',
            't' => 'h',
            _ => return None,
        };
        // Undo triple-press (`ccc` -> `cc`).
        if self.quick_telex_pair == Some(lower) && self.word.len() == 2 {
            self.quick_telex_pair = None;
            self.word[1] = if self.word[1].is_uppercase() {
                lower.to_ascii_uppercase()
            } else {
                lower
            };
            self.raw.push(key);
            return Some(self.finish_edit());
        }
        if self.word.len() == 1 && self.word[0].to_ascii_lowercase() == lower {
            self.quick_telex_pair = Some(lower);
            let mapped = if key.is_uppercase() {
                second.to_ascii_uppercase()
            } else {
                second
            };
            return Some(self.append_mapped_inner(key, mapped, false));
        }
        None
    }

    fn lookup_macro(&self) -> Option<String> {
        if !self.macro_enabled || self.macros.is_empty() || self.word.is_empty() {
            return None;
        }
        let resolve = |text: String| -> String {
            match self.macro_expander {
                Some(expander) => expander(&text),
                None => text,
            }
        };
        let exact: String = self.word.iter().collect();
        if let Some(expansion) = self.macros.get(&exact) {
            return Some(resolve(expansion.to_owned()));
        }
        let lower = exact.to_lowercase();
        if lower == exact {
            return None;
        }
        let expansion = resolve(self.macros.get(&lower)?.to_owned());
        let mut letters = exact.chars().filter(|ch| ch.is_alphabetic());
        let first_upper = letters.next().is_some_and(char::is_uppercase);
        let rest_all_upper = letters.clone().next().is_some() && letters.all(char::is_uppercase);
        if first_upper && rest_all_upper {
            Some(expansion.to_uppercase())
        } else if first_upper {
            let mut chars = expansion.chars();
            let Some(first) = chars.next() else {
                return Some(String::new());
            };
            let mut adapted = String::with_capacity(expansion.len());
            for ch in first.to_uppercase() {
                adapted.push(ch);
            }
            adapted.push_str(chars.as_str());
            Some(adapted)
        } else {
            Some(expansion)
        }
    }

    fn finish_key(&mut self, key: char, relocate: bool) -> Edit {
        if is_boundary(key) {
            let macro_hit = self.lookup_macro();
            let edit = match macro_hit {
                Some(expansion) => {
                    let mut insert = String::with_capacity(expansion.len() + key.len_utf8());
                    insert.push_str(&expansion);
                    insert.push(key);
                    self.history.clear();
                    Edit {
                        remove_chars: self.before.len(),
                        remove_utf16: self.before.iter().map(|ch| ch.len_utf16()).sum(),
                        insert,
                        native_backspace: false,
                    }
                }
                None => {
                    if self.should_auto_restore() {
                        let mut restored = self.raw.clone();
                        restored.push(key);
                        let edit = Edit::between(&self.before, &restored);
                        self.word.clone_from(&self.raw);
                        self.raw_offsets.clear();
                        self.raw_offsets.extend(1..=self.raw.len());
                        self.push_history(key);
                        edit
                    } else {
                        let mut next = self.word.clone();
                        next.push(key);
                        let edit = Edit::between(&self.before, &next);
                        self.push_history(key);
                        edit
                    }
                }
            };
            self.clear_current_word();
            return edit;
        }
        self.append_mapped_inner(key, key, relocate)
    }

    fn should_auto_restore(&self) -> bool {
        if !self.spell_check || !self.auto_non_vn_restore || self.word.is_empty() {
            return false;
        }
        if self.word == self.raw {
            return false;
        }
        // Explicitly undoing a shape (aaa -> aa) commits literal text. Do not
        // reinsert the consumed modifier at a boundary once no marks remain.
        // Keep normal non-Vietnamese restoration (e.g. arr[0]) unchanged.
        if self.literal_undo_at.is_some()
            && !self.word.iter().any(|&ch| {
                matches!(ch, 'đ' | 'Đ')
                    || vowel(ch).is_some_and(|v| v.shape != Shape::Plain || v.tone != 0)
            })
        {
            return false;
        }
        match parse_syllable(&self.word) {
            Some(syllable) => !syllable.is_complete_word(&self.word),
            None => true,
        }
    }

    fn append_mapped(&mut self, key: char, value: char) -> Edit {
        // Mirror `UkEngine::processMapChar`: undo repeated mapped char (`[[` -> `[`)
        // and refuse mapping when it would produce an invalid non-Vietnamese syllable
        // (e.g. `arr[0]` stays `arr[0]` instead of `arrơ0]`).
        if self.word.last() == Some(&value) && self.raw.last() == Some(&key) {
            self.word.pop();
            self.raw_offsets.pop();
            self.raw.pop();
            return self.finish_key(key, false);
        }
        if self.spell_check {
            self.word.push(value);
            let valid = parse_syllable(&self.word).is_some();
            self.word.pop();
            if !valid {
                return self.finish_key(key, false);
            }
        }
        self.append_mapped_inner(key, value, true)
    }

    fn append_mapped_inner(&mut self, key: char, value: char, relocate: bool) -> Edit {
        // If `gi` had a tone on `i` (e.g. `gí`) and a vowel follows (`a` -> `giá`),
        // transfer that tone to the new vowel just like `ukengine.cpp:1481-1487`.
        let transferred_gi_tone = if self.word.len() == 2
            && self.word[0].eq_ignore_ascii_case(&'g')
            && vowel(value).is_some()
            && let Some(i_info) = vowel(self.word[1])
            && i_info.base == 'i'
            && i_info.tone != 0
        {
            self.word[1] = with_tone(self.word[1], 0);
            Some(i_info.tone)
        } else {
            None
        };

        self.word.push(value);
        self.raw.push(key);
        self.raw_offsets.push(self.raw.len());

        if let Some(tone) = transferred_gi_tone
            && let Some(last) = self.word.last_mut()
            && vowel(*last).is_some_and(|v| v.tone == 0)
        {
            *last = with_tone(*last, tone);
        }

        // Auto-complete `ưo` / `uơ` -> `ươ` when followed by a valid coda consonant
        // (e.g. `thuwon` -> `thươn`, mirroring `ukengine.cpp:1556-1581`).
        self.autocomplete_uo_with_coda();

        if relocate && (!self.spell_check || parse_syllable(&self.word).is_some()) {
            self.relocate_tone();
        }
        self.finish_edit()
    }

    fn autocomplete_uo_with_coda(&mut self) {
        let len = self.word.len();
        if len < 3 {
            return;
        }
        // Only trigger when the newly appended character is a consonant right after `ưo` or `uơ`.
        if vowel(self.word[len - 1]).is_some() {
            return;
        }
        let Some(u_info) = vowel(self.word[len - 3]) else {
            return;
        };
        let Some(o_info) = vowel(self.word[len - 2]) else {
            return;
        };
        let is_uho = u_info.base == 'u'
            && u_info.shape == Shape::Horn
            && o_info.base == 'o'
            && o_info.shape == Shape::Plain;
        let is_uoh = u_info.base == 'u'
            && u_info.shape == Shape::Plain
            && o_info.base == 'o'
            && o_info.shape == Shape::Horn;
        if !is_uho && !is_uoh {
            return;
        }
        let saved_u = self.word[len - 3];
        let saved_o = self.word[len - 2];
        self.word[len - 3] = u_info.with_shape(Shape::Horn);
        self.word[len - 2] = o_info.with_shape(Shape::Horn);
        if self.spell_check && parse_syllable(&self.word).is_none() {
            self.word[len - 3] = saved_u;
            self.word[len - 2] = saved_o;
        }
    }

    fn finish_edit(&mut self) -> Edit {
        let edit = Edit::between(&self.before, &self.word);
        if self.raw.len() > 256 {
            self.reset();
        }
        edit
    }

    fn current_tone(&self) -> Option<(usize, u8)> {
        self.word.iter().enumerate().find_map(|(index, &ch)| {
            let info = vowel(ch)?;
            (info.tone != 0).then_some((index, info.tone))
        })
    }

    fn tone_position(&self) -> Option<usize> {
        let vowels = self
            .word
            .iter()
            .enumerate()
            .filter_map(|(i, &ch)| Some((i, vowel(ch)?)));
        let mut selected = [(0, vowels::Vowel::default()); 3];
        let mut len = 0;
        for (index, info) in vowels {
            if len == 0
                && index == 1
                && matches!(
                    (self.word[0].to_ascii_lowercase(), info.base),
                    ('q', 'u') | ('g', 'i')
                )
                && self.word.get(index + 1).and_then(|&ch| vowel(ch)).is_some()
            {
                continue;
            }
            if len == 3 || (len > 0 && selected[len - 1].0 + 1 != index) {
                return None;
            }
            selected[len] = (index, info);
            len += 1;
        }
        let selected = &selected[..len];
        match selected {
            [] => None,
            [(index, _)] => Some(*index),
            _ => {
                if let Some((index, _)) = selected.iter().find(|(_, v)| v.shape == Shape::Roof) {
                    return Some(*index);
                }
                if let Some((index, _)) =
                    selected.iter().rev().find(|(_, v)| v.shape != Shape::Plain)
                {
                    return Some(*index);
                }
                let last = selected[len - 1].0;
                let use_second = len == 3
                    || last + 1 < self.word.len()
                    || (self.modern_tones
                        && matches!(
                            (selected[0].1.base, selected[1].1.base),
                            ('o', 'a' | 'e') | ('u', 'y')
                        ));
                Some(selected[usize::from(use_second)].0)
            }
        }
    }

    fn adjust_tone(&mut self, requested: u8) -> bool {
        if requested > 5 {
            return false;
        }
        if self.spell_check {
            let Some(syllable) = parse_syllable(&self.word) else {
                // Non-Vietnamese sequences like "dxcas" must not receive tones.
                return false;
            };
            if !self.free_marking && !syllable.complete {
                return false;
            }
            // Stop codas (c, ch, p, t) only permit sắc (1), nặng (5), or removal (0).
            if let Some(c2) = syllable.c2
                && c2.is_stop_coda()
                && matches!(requested, 2..=4)
            {
                return false;
            }
            // Standalone `gi` / `gin` can receive tone directly on `i`.
            if syllable.v_start == syllable.v_end
                && !matches!(syllable.c1, Some(Cons::Gi | Cons::Gin))
            {
                return false;
            }
        }
        let Some(position) = self.tone_position() else {
            return false;
        };
        let current = self.current_tone();
        if let Some((old, tone)) = current {
            self.word[old] = with_tone(self.word[old], 0);
            if tone == requested {
                return false;
            }
        } else if requested == 0 {
            return false;
        }
        self.word[position] = with_tone(self.word[position], requested);
        true
    }

    fn relocate_tone(&mut self) {
        if let Some((old, tone)) = self.current_tone()
            && let Some(position) = self.tone_position()
            && position != old
        {
            self.word[old] = with_tone(self.word[old], 0);
            self.word[position] = with_tone(self.word[position], tone);
        }
    }

    fn d_mark(&mut self) -> bool {
        if self.spell_check {
            match parse_syllable(&self.word) {
                Some(syllable) => {
                    if !matches!(syllable.c1, Some(Cons::D | Cons::Dd)) {
                        return false;
                    }
                    if !self.free_marking && self.word.len() != 1 {
                        return false;
                    }
                    let ch = &mut self.word[0];
                    let (replacement, used) = match *ch {
                        'd' => ('đ', true),
                        'D' => ('Đ', true),
                        'đ' => ('d', false),
                        'Đ' => ('D', false),
                        _ => return false,
                    };
                    *ch = replacement;
                    if !used {
                        self.literal_undo_at.get_or_insert(self.raw.len() + 1);
                    }
                    return used;
                }
                None => {
                    // Mirror `ukengine.cpp:1022-1038`: allow `dd` -> `đ` in abbreviations
                    // only when `d` is the last character and preceded by a non-vowel
                    // (e.g. `hdd` -> `hđ`, while `add` stays `add` and `dxcasd` stays `dxcasd`).
                    let len = self.word.len();
                    if len >= 2
                        && matches!(self.word[len - 1], 'd' | 'D')
                        && vowel(self.word[len - 2]).is_none()
                    {
                        self.word[len - 1] = if self.word[len - 1] == 'D' {
                            'Đ'
                        } else {
                            'đ'
                        };
                        return true;
                    }
                    return false;
                }
            }
        }
        if let Some(ch) = self
            .word
            .iter_mut()
            .rfind(|&&mut ch| matches!(ch, 'd' | 'D' | 'đ' | 'Đ'))
        {
            let (replacement, used) = match *ch {
                'd' => ('đ', true),
                'D' => ('Đ', true),
                'đ' => ('d', false),
                'Đ' => ('D', false),
                _ => unreachable!(),
            };
            *ch = replacement;
            if !used {
                self.literal_undo_at.get_or_insert(self.raw.len() + 1);
            }
            return used;
        }
        false
    }

    fn telex_w(&mut self, key: char) -> Edit {
        if self.telex_w_mapped {
            self.telex_w_mapped = false;
            if let Some(last) = self.word.last_mut()
                && matches!(*last, 'ư' | 'Ư')
            {
                *last = key;
                self.raw.push(key);
                self.literal_undo_at.get_or_insert(self.raw.len());
                return self.finish_edit();
            }
        }
        match self.adjust_shape_status(ShapeAction::TelexW) {
            ShapeResult::Applied => {
                self.raw.push(key);
                self.finish_edit()
            }
            ShapeResult::Undone => self.finish_key(key, false),
            ShapeResult::None => {
                let mapped = if key.is_uppercase() { 'Ư' } else { 'ư' };
                if self.spell_check {
                    self.word.push(mapped);
                    let valid = parse_syllable(&self.word).is_some();
                    self.word.pop();
                    if !valid {
                        return self.finish_key(key, false);
                    }
                }
                self.telex_w_mapped = true;
                self.append_mapped_inner(key, mapped, true)
            }
        }
    }

    fn adjust_shape(&mut self, action: ShapeAction) -> bool {
        matches!(self.adjust_shape_status(action), ShapeResult::Applied)
    }

    fn adjust_shape_status(&mut self, action: ShapeAction) -> ShapeResult {
        if self.spell_check && parse_syllable(&self.word).is_none() {
            return ShapeResult::None;
        }
        // In Vietnamese, `ua` + horn/TelexW produces `ưa` (e.g. mưa, chưa, sửa),
        // except after initial `qu` where `u` belongs to the onset (quăng, quăn).
        let prefer_u_in_ua = |index: usize, base: char| -> bool {
            base == 'a'
                && matches!(action, ShapeAction::HornOrBowl | ShapeAction::TelexW)
                && index > 0
                && vowel(self.word[index - 1]).is_some_and(|prev| prev.base == 'u')
                && !(index == 2 && self.word[0].eq_ignore_ascii_case(&'q'))
        };
        let Some((index, info, shape)) = self.word.iter().enumerate().rev().find_map(|(i, &ch)| {
            let info = vowel(ch)?;
            if prefer_u_in_ua(i, info.base) {
                return None;
            }
            let shape = match (action, info.base) {
                (ShapeAction::Roof(base), 'a' | 'e' | 'o')
                    if base.is_none_or(|ch| ch == info.base) =>
                {
                    Shape::Roof
                }
                (ShapeAction::Horn(target), 'o' | 'u')
                    if target.is_none_or(|ch| ch == info.base) =>
                {
                    Shape::Horn
                }
                (ShapeAction::HornOrBowl | ShapeAction::TelexW, 'o' | 'u') => Shape::Horn,
                (ShapeAction::Bowl | ShapeAction::HornOrBowl | ShapeAction::TelexW, 'a') => {
                    Shape::Bowl
                }
                _ => return None,
            };
            Some((i, info, shape))
        }) else {
            return ShapeResult::None;
        };

        if !self.free_marking && index + 1 != self.word.len() {
            return ShapeResult::None;
        }

        let enabled = info.shape != shape;
        let after = if enabled { shape } else { Shape::Plain };
        let saved_curr = self.word[index];
        let saved_prev = (index > 0).then(|| self.word[index - 1]);

        self.word[index] = info.with_shape(after);
        if shape == Shape::Horn
            && info.base == 'o'
            && index > 0
            && let Some(u) = vowel(self.word[index - 1])
            && u.base == 'u'
            && !(index == 2 && self.word[0].eq_ignore_ascii_case(&'q'))
        {
            self.word[index - 1] = u.with_shape(after);
        }

        // Special case from `ukengine.cpp:520`: applying roof to `ươ`/`ưo` turns it into `uô`.
        if enabled
            && matches!(action, ShapeAction::Roof(_))
            && info.base == 'o'
            && index > 0
            && let Some(u) = vowel(self.word[index - 1])
            && u.base == 'u'
            && u.shape == Shape::Horn
        {
            self.word[index - 1] = u.with_shape(Shape::Plain);
        }

        if self.spell_check && enabled {
            let valid = parse_syllable(&self.word).is_some_and(|s| {
                let mut v_buf = [V::A; 3];
                let v_len = s.v_end - s.v_start;
                for (slot, &ch) in v_buf[..v_len]
                    .iter_mut()
                    .zip(&self.word[s.v_start..s.v_end])
                {
                    if let Some(vi) = vowel(ch) {
                        *slot = V::from_vowel(vi);
                    }
                }
                is_valid_cvc(s.c1, &v_buf[..v_len], s.c2)
            });
            if !valid {
                self.word[index] = saved_curr;
                if let Some(prev) = saved_prev {
                    self.word[index - 1] = prev;
                }
                return ShapeResult::None;
            }
        }

        self.relocate_tone();
        if enabled {
            ShapeResult::Applied
        } else {
            self.literal_undo_at.get_or_insert(self.raw.len() + 1);
            ShapeResult::Undone
        }
    }
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum ShapeResult {
    Applied,
    Undone,
    None,
}

fn is_boundary(ch: char) -> bool {
    ch.is_whitespace()
        || matches!(
            ch,
            ',' | ';'
                | ':'
                | '.'
                | '"'
                | '\''
                | '!'
                | '?'
                | '<'
                | '>'
                | '='
                | '+'
                | '-'
                | '*'
                | '/'
                | '\\'
                | '_'
                | '@'
                | '#'
                | '$'
                | '%'
                | '&'
                | '('
                | ')'
                | '{'
                | '}'
                | '['
                | ']'
                | '|'
        )
}
