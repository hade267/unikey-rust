use crate::{
    Lifetime,
    edit::{Document, KeyEdit},
};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};
use windows::{
    Win32::{
        Foundation::{BOOL, E_INVALIDARG, LPARAM, WPARAM},
        UI::{Input::KeyboardAndMouse::GetKeyboardState, TextServices::*},
    },
    core::{GUID, Interface, Result, implement},
};

#[implement(ITfTextInputProcessorEx)]
pub(crate) struct Processor {
    active: RefCell<Option<Active>>,
    _lifetime: Lifetime,
}

struct Active {
    manager: ITfKeystrokeMgr,
    id: u32,
}

impl Drop for Active {
    fn drop(&mut self) {
        // Keep the manager and sink relationship until the service is deactivated.
        let _ = unsafe { self.manager.UnadviseKeyEventSink(self.id) };
    }
}

impl Processor {
    pub(crate) fn new() -> Self {
        Self {
            active: RefCell::new(None),
            _lifetime: Lifetime::new(),
        }
    }

    fn make_document(&self) -> Document {
        Document::new()
    }
}

impl ITfTextInputProcessor_Impl for Processor_Impl {
    fn Activate(&self, manager: Option<&ITfThreadMgr>, id: u32) -> Result<()> {
        self.Deactivate()?;
        let manager: ITfKeystrokeMgr = manager.ok_or(E_INVALIDARG)?.cast()?;
        let sink: ITfKeyEventSink = KeySink {
            id,
            document: Rc::new(RefCell::new(self.make_document())),
            _lifetime: Lifetime::new(),
        }
        .into();
        // TSF keeps the sink reference until UnadviseKeyEventSink.
        unsafe {
            manager.AdviseKeyEventSink(id, &sink, true)?;
        }
        self.active.replace(Some(Active { manager, id }));
        Ok(())
    }

    fn Deactivate(&self) -> Result<()> {
        let previous = self.active.borrow_mut().take();
        drop(previous);
        Ok(())
    }
}

impl ITfTextInputProcessorEx_Impl for Processor_Impl {
    fn ActivateEx(&self, manager: Option<&ITfThreadMgr>, id: u32, _flags: u32) -> Result<()> {
        self.Activate(manager, id)
    }
}

#[implement(ITfKeyEventSink)]
pub(crate) struct KeySink {
    pub(crate) id: u32,
    pub(crate) document: Rc<RefCell<Document>>,
    pub(crate) _lifetime: Lifetime,
}

impl ITfKeyEventSink_Impl for KeySink_Impl {
    fn OnSetFocus(&self, _: BOOL) -> Result<()> {
        if let Ok(mut document) = self.document.try_borrow_mut() {
            document.reset();
            document.invalidate_settings();
        }
        Ok(())
    }

    fn OnTestKeyDown(&self, context: Option<&ITfContext>, key: WPARAM, _: LPARAM) -> Result<BOOL> {
        let enabled = self
            .document
            .try_borrow_mut()
            .is_ok_and(|mut doc| doc.is_enabled());
        if !enabled {
            clear(&self.document);
            return Ok(false.into());
        }
        let parsed = context.and_then(|_| letter(key));
        let accepted = match parsed {
            Some('\u{1b}') => self
                .document
                .try_borrow()
                .is_ok_and(|doc| doc.has_active_word()),
            Some(_) => true,
            None => false,
        };
        if !accepted && !matches!(key.0, 0x10 | 0xa0 | 0xa1) {
            clear(&self.document);
        }
        Ok(accepted.into())
    }

    fn OnTestKeyUp(&self, _: Option<&ITfContext>, _: WPARAM, _: LPARAM) -> Result<BOOL> {
        Ok(false.into())
    }

    fn OnKeyDown(&self, context: Option<&ITfContext>, key: WPARAM, _: LPARAM) -> Result<BOOL> {
        let Some((context, key)) = context.zip(letter(key)) else {
            return Ok(false.into());
        };
        let handled = Rc::new(Cell::new(false));
        let edit: ITfEditSession =
            KeyEdit::new(context.clone(), self.document.clone(), key, handled.clone()).into();
        // Only consume the key when the synchronous transaction wrote an edit.
        let _ = unsafe { context.RequestEditSession(self.id, &edit, TF_ES_SYNC | TF_ES_READWRITE) };
        if !handled.get() {
            clear(&self.document);
        }
        Ok(handled.get().into())
    }

    fn OnKeyUp(&self, _: Option<&ITfContext>, _: WPARAM, _: LPARAM) -> Result<BOOL> {
        Ok(false.into())
    }

    fn OnPreservedKey(&self, _: Option<&ITfContext>, _: *const GUID) -> Result<BOOL> {
        Ok(false.into())
    }
}

fn clear(document: &RefCell<Document>) {
    if let Ok(mut document) = document.try_borrow_mut() {
        document.reset();
    }
}

fn letter(key: WPARAM) -> Option<char> {
    let mut state = [0; 256];
    unsafe { GetKeyboardState(&mut state).ok()? };
    if [0x11, 0x12, 0x5b, 0x5c]
        .iter()
        .any(|&vk| state[vk] & 0x80 != 0)
    {
        return None;
    }
    let shift = state[0x10] & 0x80 != 0;
    ascii_key(key.0, shift, state[0x14] & 1 != 0)
}

fn ascii_key(key: usize, shift: bool, caps: bool) -> Option<char> {
    match key {
        8 => Some('\u{8}'),
        0x1b => Some('\u{1b}'),
        0x20 => Some(' '),
        0x41..=0x5a => Some(char::from((key as u8) + if shift ^ caps { 0 } else { 32 })),
        0x30..=0x39 => Some(char::from(if shift {
            b")!@#$%^&*("[key - 0x30]
        } else {
            key as u8
        })),
        _ => {
            let pair = match key {
                0xba => b";:",
                0xbb => b"=+",
                0xbc => b",<",
                0xbd => b"-_",
                0xbe => b".>",
                0xbf => b"/?",
                0xc0 => b"\x60~",
                0xdb => b"[{",
                0xdc => b"\\|",
                0xdd => b"]}",
                0xde => b"'\"",
                _ => return None,
            };
            Some(char::from(pair[usize::from(shift)]))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::ascii_key;

    #[test]
    fn base_keys_follow_shift_and_caps_for_telex() {
        assert_eq!(ascii_key(b'G' as usize, false, false), Some('g'));
        assert_eq!(ascii_key(b'G' as usize, true, true), Some('g'));
        assert_eq!(ascii_key(b'G' as usize, false, true), Some('G'));
        assert_eq!(ascii_key(0xdb, true, false), Some('{'));
        assert_eq!(ascii_key(0x1b, false, false), Some('\u{1b}'));
        assert_eq!(ascii_key(0x25, false, false), None);
    }
}
