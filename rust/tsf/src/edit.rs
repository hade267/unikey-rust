use crate::{Lifetime, settings::SettingsSync};
use std::{
    cell::{Cell, RefCell},
    mem::ManuallyDrop,
    ptr,
    rc::Rc,
    slice,
};
use unikey_core::Engine;
use windows::{
    Win32::{
        Foundation::{BOOL, E_FAIL},
        System::Com::CoTaskMemFree,
        UI::TextServices::*,
    },
    core::{IUnknown, Interface, Result, implement},
};

const MAX_TAIL: usize = 256;

pub(crate) struct Document {
    engine: Engine,
    last: Option<(ITfContext, ITfRange)>,
    tail: Vec<u16>,
    settings: SettingsSync,
}

impl Document {
    pub(crate) fn new() -> Self {
        Self::with_settings(SettingsSync::new())
    }

    pub(crate) fn with_settings(mut settings: SettingsSync) -> Self {
        let initial = settings.poll();
        let current = settings.current().clone();
        let mut engine = Engine::new(current.method);
        engine.set_modern_tones(current.modern);
        engine.set_spell_check(current.spell_check);
        engine.set_free_marking(current.free_marking);
        engine.set_macro_in_english(current.macro_in_english);
        engine.set_macro_enabled(current.macro_enabled);
        engine.set_quick_telex(current.quick_telex);
        if let Some(keys) = settings.keymap() {
            engine.set_keymap(keys.clone());
        }
        if let Some((_, Some(macros))) = initial {
            engine.set_macros(macros);
        }
        Self {
            engine,
            last: None,
            tail: Vec::new(),
            settings,
        }
    }

    pub(crate) fn sync_settings(&mut self) {
        if let Some((next, macros)) = self.settings.poll() {
            self.engine.set_method(next.method);
            self.engine.set_modern_tones(next.modern);
            self.engine.set_spell_check(next.spell_check);
            self.engine.set_free_marking(next.free_marking);
            self.engine.set_macro_in_english(next.macro_in_english);
            self.engine.set_macro_enabled(next.macro_enabled);
            self.engine.set_quick_telex(next.quick_telex);
            if let Some(keys) = self.settings.keymap() {
                self.engine.set_keymap(keys.clone());
            }
            if let Some(table) = macros {
                self.engine.set_macros(table);
            }
            self.reset();
        }
    }

    pub(crate) fn invalidate_settings(&mut self) {
        self.settings.invalidate();
    }

    pub(crate) fn is_enabled(&mut self) -> bool {
        self.sync_settings();
        self.settings.current().enabled
    }

    pub(crate) fn has_active_word(&self) -> bool {
        self.last.is_some() && !self.tail.is_empty()
    }

    pub(crate) fn reset(&mut self) {
        self.engine.reset();
        self.last = None;
        self.tail.clear();
    }

    fn update(
        &mut self,
        context: &ITfContext,
        cookie: u32,
        key: char,
        handled: &Cell<bool>,
    ) -> Result<()> {
        if !self.is_enabled() {
            self.reset();
            return Ok(());
        }
        if !editable(context)? {
            self.reset();
            return Ok(());
        }
        let Some(range) = selection(context, cookie)? else {
            self.reset();
            return Ok(());
        };
        if sensitive(context, &range, cookie)? {
            self.reset();
            return Ok(());
        }
        let typing_at_end = if let Some((previous, caret)) = &self.last {
            context == previous
                && unsafe { range.IsEmpty(cookie)? }.as_bool()
                && unsafe { range.IsEqualEnd(cookie, caret, TF_ANCHOR_END)? }.as_bool()
        } else {
            false
        };
        if !typing_at_end {
            self.reset();
        }
        let edit = match key {
            '\u{8}' => self.engine.backspace(),
            '\u{1b}' => {
                let restore = self.engine.restore_keystrokes();
                if restore.remove_utf16 == 0 && restore.insert.is_empty() {
                    self.reset();
                    return Ok(());
                }
                restore
            }
            _ => self.engine.key(key),
        };
        if edit.native_backspace {
            self.reset();
            return Ok(());
        }
        if edit.remove_utf16 != 0 {
            // Validate only the suffix produced by this service. If another
            // edit changed it, leave the key and document to the application.
            if edit.remove_utf16 > self.tail.len() {
                self.reset();
                return Ok(());
            }
            let units = edit.remove_utf16 as i32;
            let mut moved = 0;
            unsafe {
                range.ShiftStart(cookie, -units, &mut moved, ptr::null())?;
            }
            if moved != -units {
                self.reset();
                return Ok(());
            }
            let mut existing = vec![0; edit.remove_utf16];
            let mut got = 0;
            unsafe {
                range.GetText(cookie, 0, &mut existing, &mut got)?;
            }
            if got as usize != existing.len() || !self.tail.ends_with(&existing) {
                self.reset();
                return Ok(());
            }
        }
        let insert = edit.insert.encode_utf16().collect::<Vec<_>>();
        unsafe {
            range.SetText(cookie, 0, &insert)?;
        }
        // A subsequent caret failure must not replay the already-written key.
        handled.set(true);
        unsafe {
            range.Collapse(cookie, TF_ANCHOR_END)?;
        }
        let caret = unsafe { range.Clone()? };
        let mut selection = TF_SELECTION {
            range: ManuallyDrop::new(Some(range)),
            style: TF_SELECTIONSTYLE {
                ase: TF_AE_NONE,
                fInterimChar: BOOL(0),
            },
        };
        let result = unsafe { context.SetSelection(cookie, slice::from_ref(&selection)) };
        // The Windows bindings do not own this union-style field automatically.
        unsafe {
            ManuallyDrop::drop(&mut selection.range);
        }
        result?;
        self.tail.truncate(self.tail.len() - edit.remove_utf16);
        if insert.len() >= MAX_TAIL {
            self.tail.clear();
            self.tail
                .extend_from_slice(&insert[insert.len() - MAX_TAIL..]);
        } else {
            let excess = (self.tail.len() + insert.len()).saturating_sub(MAX_TAIL);
            self.tail.drain(..excess);
            self.tail.extend_from_slice(&insert);
        }
        self.last = Some((context.clone(), caret));
        Ok(())
    }
}

fn selection(context: &ITfContext, cookie: u32) -> Result<Option<ITfRange>> {
    let mut selection = TF_SELECTION::default();
    let mut count = 0;
    let result = unsafe {
        context.GetSelection(
            cookie,
            TF_DEFAULT_SELECTION,
            slice::from_mut(&mut selection),
            &mut count,
        )
    };
    let range = unsafe { ManuallyDrop::take(&mut selection.range) };
    result?;
    Ok(if count == 1 && !selection.style.fInterimChar.as_bool() {
        range
    } else {
        None
    })
}

fn editable(context: &ITfContext) -> Result<bool> {
    let status = unsafe { context.GetStatus()? };
    if status.dwDynamicFlags & (TS_SD_READONLY | TS_SD_LOADING) != 0 {
        return Ok(false);
    }
    if let Ok(manager) = context.cast::<ITfCompartmentMgr>()
        && let Ok(compartment) =
            unsafe { manager.GetCompartment(&GUID_COMPARTMENT_KEYBOARD_DISABLED) }
        && let Ok(value) = unsafe { compartment.GetValue() }
        && i32::try_from(&value).is_ok_and(|value| value != 0)
    {
        return Ok(false);
    }
    Ok(true)
}

fn sensitive(context: &ITfContext, selection: &ITfRange, cookie: u32) -> Result<bool> {
    let Ok(property) = (unsafe { context.GetAppProperty(&GUID_PROP_INPUTSCOPE) }) else {
        return Ok(false);
    };
    let Ok(value) = (unsafe { property.GetValue(cookie, selection) }) else {
        return Ok(false);
    };
    if value.is_empty() {
        return Ok(false);
    }
    let scopes: ITfInputScope = IUnknown::try_from(&value)?.cast()?;
    let mut values = ptr::null_mut();
    let mut count = 0;
    let result = unsafe { scopes.GetInputScopes(&mut values, &mut count) };
    let private = if result.is_ok() && !values.is_null() && count <= 256 {
        unsafe { slice::from_raw_parts(values, count as usize) }
            .iter()
            .any(|scope| {
                matches!(
                    *scope,
                    IS_PASSWORD
                        | IS_NUMERIC_PASSWORD
                        | IS_NUMERIC_PIN
                        | IS_ALPHANUMERIC_PIN
                        | IS_ALPHANUMERIC_PIN_SET
                )
            })
    } else {
        count != 0 || result.is_err()
    };
    if !values.is_null() {
        unsafe {
            CoTaskMemFree(Some(values.cast()));
        }
    }
    Ok(private)
}

#[implement(ITfEditSession)]
pub(crate) struct KeyEdit {
    context: ITfContext,
    document: Rc<RefCell<Document>>,
    key: char,
    handled: Rc<Cell<bool>>,
    _lifetime: Lifetime,
}

impl KeyEdit {
    pub(crate) fn new(
        context: ITfContext,
        document: Rc<RefCell<Document>>,
        key: char,
        handled: Rc<Cell<bool>>,
    ) -> Self {
        Self {
            context,
            document,
            key,
            handled,
            _lifetime: Lifetime::new(),
        }
    }
}

impl ITfEditSession_Impl for KeyEdit_Impl {
    fn DoEditSession(&self, cookie: u32) -> Result<()> {
        let mut document = self.document.try_borrow_mut().map_err(|_| E_FAIL)?;
        let result = document.update(&self.context, cookie, self.key, &self.handled);
        if result.is_err() {
            document.reset();
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::Settings;
    use std::{fs, path::PathBuf};

    struct Files(PathBuf);

    impl Drop for Files {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn type_text(doc: &mut Document, keys: &str) -> String {
        doc.reset();
        let mut text = String::new();
        for key in keys.chars() {
            let edit = doc.engine.key(key);
            for _ in 0..edit.remove_chars {
                text.pop();
            }
            text.push_str(&edit.insert);
        }
        text
    }

    #[test]
    fn initial_and_changed_settings_apply_macro_quick_telex_and_keymaps() {
        let directory =
            std::env::temp_dir().join(format!("unikey-tsf-settings-{}", std::process::id()));
        fs::create_dir_all(&directory).unwrap();
        let _files = Files(directory.clone());
        let macro_file = directory.join("macros.txt");
        let keymap_file = directory.join("keys.txt");
        fs::write(&macro_file, "vn:Vietnam\n").unwrap();
        fs::write(&keymap_file, ";=Tone5\n").unwrap();
        let mut settings = Settings {
            macro_enabled: false,
            quick_telex: true,
            macro_file: Some(macro_file),
            keymap_file: Some(keymap_file.clone()),
            ..Settings::default()
        };
        let mut doc = Document::with_settings(SettingsSync::fixed(settings.clone()));
        assert_eq!(type_text(&mut doc, "vn "), "vn ");
        assert_eq!(type_text(&mut doc, "cc"), "ch");
        assert_eq!(type_text(&mut doc, "a;"), "ạ");

        settings.macro_enabled = true;
        settings.quick_telex = false;
        doc.settings.pending = Some(settings.clone());
        doc.sync_settings();
        assert_eq!(type_text(&mut doc, "vn "), "Vietnam ");
        assert_eq!(type_text(&mut doc, "cc"), "cc");
        assert_eq!(type_text(&mut doc, "a;"), "ạ");

        // Reload a changed file, then clear it when the preference is removed.
        fs::write(&keymap_file, "; = Tone1 ; changed length\n").unwrap();
        doc.settings.pending = Some(settings.clone());
        doc.sync_settings();
        assert_eq!(type_text(&mut doc, "a;"), "á");
        settings.keymap_file = None;
        doc.settings.pending = Some(settings.clone());
        doc.sync_settings();
        assert_eq!(type_text(&mut doc, "as"), "á");
        assert_eq!(type_text(&mut doc, "a;"), "a;");

        // A missing selected keymap also removes the previous custom mapping.
        settings.keymap_file = Some(keymap_file.clone());
        doc.settings.pending = Some(settings.clone());
        doc.sync_settings();
        assert_eq!(type_text(&mut doc, "a;"), "á");
        fs::remove_file(keymap_file).unwrap();
        doc.settings.pending = Some(settings.clone());
        doc.sync_settings();
        assert_eq!(type_text(&mut doc, "as"), "á");

        let mut initial_macros = Document::with_settings(SettingsSync::fixed(settings));
        assert_eq!(type_text(&mut initial_macros, "vn "), "Vietnam ");
    }
}
