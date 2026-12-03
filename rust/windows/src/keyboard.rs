//! System-wide Windows keyboard adapter with:
//! - Direct `EM_REPLACESEL` on classic Win32 `Edit` controls
//! - Zero-allocation `SendInput` (`VK_BACK` + `KEYEVENTF_UNICODE`) for modern apps
//! - Browser omnibox inline autocomplete fix (`U+202F` + 1 extra `VK_BACK`)
//! - `WH_MOUSE_LL` click reset + `SetWinEventHook` per-app Smart Switch
//! - Per-app exclusion list + clean `Ctrl+Shift` switch-key detection

use crate::{
    preferences::SwitchKey,
    system::expand_dynamic_vars,
    win32::{
        CloseHandle, EM_GETSEL, EM_REPLACESEL, EM_SETSEL, GetModuleHandleW, Handle, NULL, Rect,
        wide,
    },
};
use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet},
    io, mem, ptr,
};
use unikey_config::MacroTable;
use unikey_core::{Edit, Engine, KeyAction, Method};

pub(crate) const WM_UNIKEY_TOGGLE: u32 = 0x8002;
pub(crate) const WM_UNIKEY_SMART_SWITCH: u32 = 0x8003;
pub(crate) const WM_UNIKEY_OPEN_PANEL: u32 = 0x8004;
pub(crate) const WM_UNIKEY_OPEN_TOOLKIT: u32 = 0x8005;
pub(crate) const WM_UNIKEY_QUICK_CONVERT: u32 = 0x8006;

const WH_KEYBOARD_LL: i32 = 13;
const WH_MOUSE_LL: i32 = 14;
const EVENT_SYSTEM_FOREGROUND: u32 = 0x0003;
const EM_GETPASSWORDCHAR: u32 = 0x00d2;
const EM_GETLIMITTEXT: u32 = 0x00d5;
const WM_GETTEXTLENGTH: u32 = 0x000e;
const ES_PASSWORD: i32 = 0x20;
const ES_READONLY: i32 = 0x800;
const VK_BACK: u32 = 8;
const VK_ESCAPE: u32 = 0x1b;
const VK_F5: u32 = 0x74;
const VK_F6: u32 = 0x75;
const VK_F9: u32 = 0x78;
#[cfg(not(test))]
const VK_MENU_MASK: u16 = 0xe8; // Unassigned VK to prevent Alt menu-bar focus on Alt+Z
const TIMEOUT_MS: u32 = 12;
const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;

const MOD_LCTRL: u8 = 1 << 0;
const MOD_RCTRL: u8 = 1 << 1;
const MOD_LSHIFT: u8 = 1 << 2;
const MOD_RSHIFT: u8 = 1 << 3;
const MOD_LALT: u8 = 1 << 4;
const MOD_RALT: u8 = 1 << 5;
const MOD_LWIN: u8 = 1 << 6;
const MOD_RWIN: u8 = 1 << 7;
const MOD_CTRL: u8 = MOD_LCTRL | MOD_RCTRL;
const MOD_SHIFT: u8 = MOD_LSHIFT | MOD_RSHIFT;
const MOD_ALT: u8 = MOD_LALT | MOD_RALT;
const MOD_WIN: u8 = MOD_LWIN | MOD_RWIN;

const INPUT_KEYBOARD: u32 = 1;
const KEYEVENTF_KEYUP: u32 = 0x0002;
const KEYEVENTF_UNICODE: u32 = 0x0004;
const BROWSER_BREAK_UNIT: u16 = 0x202f;
const UNIKEY_EXTRA_INFO: usize = 0x554b_5253; // "UKRS"

#[repr(C)]
struct KeyEvent {
    key: u32,
    scan: u32,
    flags: u32,
    time: u32,
    extra: usize,
}

#[repr(C)]
struct GuiThread {
    size: u32,
    flags: u32,
    active: Handle,
    focus: Handle,
    capture: Handle,
    menu: Handle,
    move_size: Handle,
    caret: Handle,
    caret_rect: Rect,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct MouseInput {
    dx: i32,
    dy: i32,
    mouse_data: u32,
    flags: u32,
    time: u32,
    extra: usize,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct KeybdInput {
    vk: u16,
    scan: u16,
    flags: u32,
    time: u32,
    extra: usize,
}

#[repr(C)]
#[derive(Clone, Copy)]
union InputUnion {
    mouse: MouseInput,
    kbd: KeybdInput,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Input {
    kind: u32,
    data: InputUnion,
}

impl Input {
    const ZERO: Self = Self {
        kind: 0,
        data: InputUnion {
            mouse: MouseInput {
                dx: 0,
                dy: 0,
                mouse_data: 0,
                flags: 0,
                time: 0,
                extra: 0,
            },
        },
    };

    const fn kbd(vk: u16, scan: u16, flags: u32) -> Self {
        Self {
            kind: INPUT_KEYBOARD,
            data: InputUnion {
                kbd: KeybdInput {
                    vk,
                    scan,
                    flags,
                    time: 0,
                    extra: UNIKEY_EXTRA_INFO,
                },
            },
        }
    }
}

#[cfg(target_pointer_width = "64")]
const _: () = assert!(mem::size_of::<Input>() == 40);
#[cfg(target_pointer_width = "32")]
const _: () = assert!(mem::size_of::<Input>() == 28);

type HookProc = unsafe extern "system" fn(i32, usize, isize) -> isize;
type WinEventProc = unsafe extern "system" fn(Handle, u32, Handle, i32, i32, u32, u32);

#[link(name = "user32")]
unsafe extern "system" {
    fn SetWindowsHookExW(
        kind: i32,
        procedure: Option<HookProc>,
        module: Handle,
        thread: u32,
    ) -> Handle;
    fn UnhookWindowsHookEx(hook: Handle) -> i32;
    fn CallNextHookEx(hook: Handle, code: i32, message: usize, data: isize) -> isize;
    fn SetWinEventHook(
        min: u32,
        max: u32,
        module: Handle,
        callback: Option<WinEventProc>,
        pid: u32,
        tid: u32,
        flags: u32,
    ) -> Handle;
    fn UnhookWinEvent(hook: Handle) -> i32;
    fn PostMessageW(window: Handle, msg: u32, wp: usize, lp: isize) -> i32;
    fn GetForegroundWindow() -> Handle;
    fn GetWindowThreadProcessId(window: Handle, process: *mut u32) -> u32;
    fn GetGUIThreadInfo(thread: u32, info: *mut GuiThread) -> i32;
    fn GetClassNameW(window: Handle, name: *mut u16, capacity: i32) -> i32;
    fn GetWindowLongW(window: Handle, index: i32) -> i32;
    fn IsWindowUnicode(window: Handle) -> i32;
    fn GetAsyncKeyState(key: i32) -> i16;
    fn GetKeyState(key: i32) -> i16;
    fn GetKeyboardLayout(thread: u32) -> Handle;
    fn ToUnicodeEx(
        key: u32,
        scan: u32,
        state: *const u8,
        output: *mut u16,
        length: i32,
        flags: u32,
        layout: Handle,
    ) -> i32;
    fn SendMessageTimeoutW(
        window: Handle,
        message: u32,
        wparam: usize,
        lparam: isize,
        flags: u32,
        timeout: u32,
        result: *mut usize,
    ) -> isize;
    fn SendInput(count: u32, inputs: *const Input, size: i32) -> u32;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetCurrentProcessId() -> u32;
    fn OpenProcess(access: u32, inherit: i32, pid: u32) -> Handle;
    fn QueryFullProcessImageNameW(
        process: Handle,
        flags: u32,
        name: *mut u16,
        size: *mut u32,
    ) -> i32;
}

thread_local! {
    static ACTIVE: RefCell<Option<Session>> = const { RefCell::new(None) };
}

pub(crate) struct HookConfig {
    pub owner: Handle,
    pub method: Method,
    pub switch_key: SwitchKey,
    pub modern: bool,
    pub spell_check: bool,
    pub free_marking: bool,
    pub macro_enabled: bool,
    pub macro_in_english: bool,
    pub quick_telex: bool,
    pub smart_switch: bool,
    pub enabled: bool,
}

pub(crate) struct Keyboard {
    keyboard_hook: Handle,
    mouse_hook: Handle,
    win_event_hook: Handle,
}

impl Keyboard {
    pub fn attach(
        config: HookConfig,
        macros: MacroTable,
        keymap: Option<BTreeMap<char, KeyAction>>,
        smart_map: BTreeMap<String, bool>,
        excluded: BTreeSet<String>,
    ) -> io::Result<Self> {
        let installed = ACTIVE.with(|slot| {
            let mut slot = slot.borrow_mut();
            if slot.is_some() {
                return false;
            }
            let mut session = Session::new(config.method);
            session.owner = config.owner;
            session.enabled = config.enabled;
            session.switch_key = config.switch_key;
            session.macro_enabled = config.macro_enabled;
            session.macro_in_english = config.macro_in_english;
            session.smart_switch = config.smart_switch;
            session.smart_map = smart_map;
            session.excluded = excluded;
            session.engine.set_modern_tones(config.modern);
            session.engine.set_spell_check(config.spell_check);
            session.engine.set_free_marking(config.free_marking);
            session.engine.set_macro_enabled(config.macro_enabled);
            session.engine.set_macro_in_english(config.macro_in_english);
            session.engine.set_quick_telex(config.quick_telex);
            session.engine.set_macro_expander(Some(expand_dynamic_vars));
            session.engine.set_macros(macros);
            if let Some(keys) = keymap {
                session.engine.set_keymap(keys);
            }
            *slot = Some(session);
            true
        });
        if !installed {
            return Err(io::Error::other(
                "UniKey đã có một phiên nhập trên luồng này",
            ));
        }
        let module = unsafe { GetModuleHandleW(ptr::null()) };
        let keyboard_hook =
            unsafe { SetWindowsHookExW(WH_KEYBOARD_LL, Some(hook_proc), module, 0) };
        if keyboard_hook.is_null() {
            let error = io::Error::last_os_error();
            ACTIVE.with(|slot| slot.borrow_mut().take());
            return Err(error);
        }
        let mouse_hook = unsafe { SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_proc), module, 0) };
        if mouse_hook.is_null() {
            let error = io::Error::last_os_error();
            unsafe {
                UnhookWindowsHookEx(keyboard_hook);
            }
            ACTIVE.with(|slot| slot.borrow_mut().take());
            return Err(error);
        }
        let win_event_hook = unsafe {
            SetWinEventHook(
                EVENT_SYSTEM_FOREGROUND,
                EVENT_SYSTEM_FOREGROUND,
                NULL,
                Some(foreground_proc),
                0,
                0,
                0, // WINEVENT_OUTOFCONTEXT
            )
        };
        Ok(Self {
            keyboard_hook,
            mouse_hook,
            win_event_hook,
        })
    }

    pub fn set_method(&self, method: Method) {
        self.update(|session| session.engine.set_method(method));
    }

    pub fn set_switch_key(&self, key: SwitchKey) {
        self.update(|session| {
            session.switch_key = key;
            session.pending_switch = false;
            session.alt_z_down = false;
        });
    }

    pub fn set_modern(&self, modern: bool) {
        self.update(|session| session.engine.set_modern_tones(modern));
    }

    pub fn set_spell_check(&self, spell_check: bool) {
        self.update(|session| session.engine.set_spell_check(spell_check));
    }

    pub fn set_free_marking(&self, free_marking: bool) {
        self.update(|session| session.engine.set_free_marking(free_marking));
    }

    pub fn set_macro_enabled(&self, enabled: bool) {
        self.update(|session| {
            session.macro_enabled = enabled;
            session.engine.set_macro_enabled(enabled);
        });
    }

    pub fn set_macro_in_english(&self, enabled: bool) {
        self.update(|session| {
            session.macro_in_english = enabled;
            session.engine.set_macro_in_english(enabled);
        });
    }

    pub fn set_quick_telex(&self, enabled: bool) {
        self.update(|session| session.engine.set_quick_telex(enabled));
    }

    pub fn set_smart_switch(&self, enabled: bool) {
        self.update(|session| session.smart_switch = enabled);
    }

    pub fn set_enabled(
        &self,
        enabled: bool,
        record_for_app: bool,
    ) -> Option<BTreeMap<String, bool>> {
        let mut updated = None;
        self.update(|session| {
            session.enabled = enabled;
            if record_for_app
                && session.smart_switch
                && let Some(exe) = session.last_app.clone().or_else(foreground_exe_name)
            {
                session.smart_map.insert(exe, enabled);
                updated = Some(session.smart_map.clone());
            }
        });
        updated
    }

    pub fn set_macros(&self, macros: MacroTable) {
        self.update(|session| session.engine.set_macros(macros));
    }

    pub fn set_keymap(&self, method: Method, keymap: Option<BTreeMap<char, KeyAction>>) {
        self.update(|session| {
            if let Some(keys) = keymap {
                session.engine.set_keymap(keys);
            } else {
                session.engine.set_method(method);
            }
        });
    }

    pub fn set_excluded(&self, excluded: BTreeSet<String>) {
        self.update(|session| {
            session.excluded = excluded;
            session.process_cache = None;
        });
    }

    pub fn last_external_app(&self) -> Option<String> {
        ACTIVE.with(|slot| {
            slot.borrow()
                .as_ref()
                .and_then(|session| session.last_app.clone())
        })
    }

    fn update(&self, f: impl FnOnce(&mut Session)) {
        ACTIVE.with(|slot| {
            if let Some(session) = slot.borrow_mut().as_mut() {
                session.clear();
                f(session);
            }
        });
    }
}

impl Drop for Keyboard {
    fn drop(&mut self) {
        unsafe {
            if !self.win_event_hook.is_null() {
                UnhookWinEvent(self.win_event_hook);
            }
            UnhookWindowsHookEx(self.mouse_hook);
            UnhookWindowsHookEx(self.keyboard_hook);
        }
        ACTIVE.with(|slot| {
            slot.borrow_mut().take();
        });
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TargetKind {
    Win32Edit,
    Universal,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Target {
    foreground: Handle,
    window: Handle,
    thread: u32,
    process: u32,
    kind: TargetKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Caret {
    start: u16,
    end: u16,
}

#[derive(Clone, Copy)]
struct ProcessInfo {
    pid: u32,
    is_browser: bool,
    is_excluded: bool,
}

struct Session {
    owner: Handle,
    engine: Engine,
    enabled: bool,
    switch_key: SwitchKey,
    macro_enabled: bool,
    macro_in_english: bool,
    smart_switch: bool,
    smart_map: BTreeMap<String, bool>,
    excluded: BTreeSet<String>,
    last_app: Option<String>,
    expected: Option<(Target, Caret)>,
    universal_target: Option<Target>,
    process_cache: Option<ProcessInfo>,
    mods: u8,
    pending_switch: bool,
    alt_z_down: bool,
    pending_fly_convert: bool,
    suppressed: [bool; 256],
}

impl Session {
    fn new(method: Method) -> Self {
        Self {
            owner: NULL,
            engine: Engine::new(method),
            enabled: true,
            switch_key: SwitchKey::CtrlShift,
            macro_enabled: true,
            macro_in_english: false,
            smart_switch: true,
            smart_map: BTreeMap::new(),
            excluded: BTreeSet::new(),
            last_app: None,
            expected: None,
            universal_target: None,
            process_cache: None,
            mods: 0,
            pending_switch: false,
            alt_z_down: false,
            pending_fly_convert: false,
            suppressed: [false; 256],
        }
    }

    fn clear(&mut self) {
        self.engine.reset();
        self.expected = None;
        self.universal_target = None;
    }

    fn process_info(&mut self, pid: u32) -> ProcessInfo {
        if let Some(cached) = self.process_cache
            && cached.pid == pid
        {
            return cached;
        }
        let info = if let Some(exe) = query_exe_name(pid) {
            let is_browser = is_browser_exe(&exe);
            let is_excluded = self.excluded.contains(&exe);
            self.last_app = Some(exe);
            ProcessInfo {
                pid,
                is_browser,
                is_excluded,
            }
        } else {
            ProcessInfo {
                pid,
                is_browser: false,
                is_excluded: false,
            }
        };
        self.process_cache = Some(info);
        info
    }

    fn on_foreground_changed(&mut self, hwnd: Handle) {
        self.clear();
        if hwnd.is_null() {
            return;
        }
        let mut pid = 0;
        unsafe {
            GetWindowThreadProcessId(hwnd, &mut pid);
        }
        if pid == 0 || pid == unsafe { GetCurrentProcessId() } {
            return;
        }
        let Some(exe) = query_exe_name(pid) else {
            return;
        };
        self.last_app = Some(exe.clone());
        if self.smart_switch
            && let Some(&desired) = self.smart_map.get(&exe)
            && desired != self.enabled
            && !self.owner.is_null()
        {
            self.enabled = desired;
            unsafe {
                PostMessageW(self.owner, WM_UNIKEY_SMART_SWITCH, usize::from(desired), 0);
            }
        }
    }

    /// Updates exact left/right modifier tracking and reconciles stale bits
    /// (e.g. after UAC or Lock Screen where a key-up wasn't delivered to the hook).
    fn update_modifiers(&mut self, vk: u32, is_down: bool, is_up: bool) {
        let bit = modifier_bit(vk);
        if bit != 0 {
            if is_down {
                self.mods |= bit;
            } else if is_up {
                self.mods &= !bit;
            }
        }
        #[cfg(not(test))]
        if is_down && self.mods != 0 {
            const PAIRS: [(u8, i32); 8] = [
                (MOD_LCTRL, 0xa2),
                (MOD_RCTRL, 0xa3),
                (MOD_LSHIFT, 0xa0),
                (MOD_RSHIFT, 0xa1),
                (MOD_LALT, 0xa4),
                (MOD_RALT, 0xa5),
                (MOD_LWIN, 0x5b),
                (MOD_RWIN, 0x5c),
            ];
            for (mask, key) in PAIRS {
                if self.mods & mask != 0 && mask != bit && unsafe { GetAsyncKeyState(key) } >= 0 {
                    self.mods &= !mask;
                }
            }
        }
    }

    /// Original UniKey hook-based switch key (`CheckSwitchKey`) and global shortcuts (`CheckShortcuts`).
    /// Returns `Some(suppress)` if the event was handled as a hotkey or switch key.
    fn handle_shortcuts(&mut self, message: usize, vk: u32) -> Option<bool> {
        let is_down = matches!(message, 0x100 | 0x104);
        let is_up = matches!(message, 0x101 | 0x105);
        if !is_down && !is_up {
            return None;
        }
        self.update_modifiers(vk, is_down, is_up);

        let ctrl = self.mods & MOD_CTRL != 0;
        let shift = self.mods & MOD_SHIFT != 0;
        let alt = self.mods & MOD_ALT != 0;
        let win = self.mods & MOD_WIN != 0;

        // 1. Original UniKey global shortcuts: Ctrl+Shift+F5 (Panel), F6 (Toolkit), F9 (Quick Convert)
        if is_down && ctrl && shift && !alt && !win {
            match vk {
                VK_F5 => {
                    self.pending_switch = false;
                    self.clear();
                    if !self.suppressed[VK_F5 as usize] {
                        self.suppressed[VK_F5 as usize] = true;
                        self.post_owner(WM_UNIKEY_OPEN_PANEL);
                    }
                    return Some(true);
                }
                VK_F6 => {
                    self.pending_switch = false;
                    self.clear();
                    if !self.suppressed[VK_F6 as usize] {
                        self.suppressed[VK_F6 as usize] = true;
                        self.post_owner(WM_UNIKEY_OPEN_TOOLKIT);
                    }
                    return Some(true);
                }
                VK_F9 => {
                    self.pending_switch = false;
                    self.clear();
                    self.pending_fly_convert = true;
                    self.suppressed[VK_F9 as usize] = true;
                    return Some(true);
                }
                _ => {}
            }
        }
        if is_up && vk == VK_F9 && self.pending_fly_convert {
            self.pending_fly_convert = false;
            if ctrl && shift {
                self.post_owner(WM_UNIKEY_QUICK_CONVERT);
            }
            self.suppressed[VK_F9 as usize] = false;
            return Some(true);
        }

        // 2. Switch keys (exact UniKey behavior: fire on first key release, cancel on any intervening key)
        match self.switch_key {
            SwitchKey::CtrlShift => {
                let is_ctrl = matches!(vk, 0x11 | 0xa2 | 0xa3);
                let is_shift = matches!(vk, 0x10 | 0xa0 | 0xa1);
                if is_ctrl || is_shift {
                    if is_down {
                        if ctrl && shift && !alt && !win {
                            self.pending_switch = true;
                        } else if alt || win {
                            self.pending_switch = false;
                        }
                    } else if is_up && self.pending_switch {
                        self.pending_switch = false;
                        self.clear();
                        self.post_owner(WM_UNIKEY_TOGGLE);
                    }
                } else if is_down {
                    self.pending_switch = false;
                }
                None
            }
            SwitchKey::AltZ => {
                let is_alt = matches!(vk, 0x12 | 0xa4 | 0xa5);
                let is_z = vk == u32::from(b'Z');
                if is_z {
                    if is_down {
                        if alt && !ctrl && !shift && !win {
                            if !self.alt_z_down {
                                self.alt_z_down = true;
                                self.pending_switch = true;
                                mask_alt_menu_activation();
                            }
                            self.suppressed[vk as usize] = true;
                            return Some(true);
                        }
                        self.pending_switch = false;
                    } else if is_up && self.alt_z_down {
                        self.alt_z_down = false;
                        if self.pending_switch {
                            self.pending_switch = false;
                            self.clear();
                            self.post_owner(WM_UNIKEY_TOGGLE);
                        }
                        self.suppressed[vk as usize] = false;
                        return Some(true);
                    }
                } else if is_alt {
                    if is_up && self.pending_switch {
                        self.pending_switch = false;
                        self.alt_z_down = false;
                        self.clear();
                        self.post_owner(WM_UNIKEY_TOGGLE);
                    } else if is_down && (ctrl || shift || win) {
                        self.pending_switch = false;
                    }
                } else if is_down {
                    self.pending_switch = false;
                }
                None
            }
        }
    }

    fn post_owner(&self, msg: u32) {
        if !self.owner.is_null() {
            unsafe {
                PostMessageW(self.owner, msg, 0, 0);
            }
        }
    }

    fn compose_edit(&mut self, target: Target, cursor: Caret, key: char) -> Edit {
        if self.expected != Some((target, cursor)) || cursor.start != cursor.end {
            self.clear();
        }
        let edit = self.feed_engine(key);
        let position = u16::try_from(edit.remove_utf16)
            .ok()
            .and_then(|remove| cursor.start.checked_sub(remove))
            .and_then(|start| {
                u16::try_from(edit.insert.encode_utf16().count())
                    .ok()
                    .and_then(|size| start.checked_add(size))
            });
        self.expected = position.filter(|_| !edit.native_backspace).map(|position| {
            (
                target,
                Caret {
                    start: position,
                    end: position,
                },
            )
        });
        edit
    }

    fn compose_universal(&mut self, target: Target, key: char) -> Edit {
        if self.universal_target != Some(target) {
            self.clear();
            self.universal_target = Some(target);
        }
        let edit = self.feed_engine(key);
        if edit.native_backspace {
            self.clear();
        }
        edit
    }

    fn feed_engine(&mut self, key: char) -> Edit {
        if !self.enabled {
            return match key {
                '\u{8}' => self.engine.backspace(),
                '\u{1b}' => {
                    self.engine.reset();
                    Edit::default()
                }
                _ => self.engine.key_english(key),
            };
        }
        match key {
            '\u{8}' => self.engine.backspace(),
            '\u{1b}' => self.engine.restore_keystrokes(),
            _ => self.engine.key(key),
        }
    }

    fn apply_event(&mut self, message: usize, event: &KeyEvent) -> bool {
        if event.flags & 0x10 != 0 {
            if event.extra == UNIKEY_EXTRA_INFO {
                return false;
            }
            self.clear();
            return false;
        }
        if let Some(suppress) = self.handle_shortcuts(message, event.key) {
            return suppress;
        }
        let index = event.key as usize;
        if matches!(message, 0x101 | 0x105) {
            return self.suppressed.get_mut(index).is_some_and(mem::take);
        }
        let active = self.enabled || (self.macro_enabled && self.macro_in_english);
        if !active
            || message != 0x100
            || event.flags & 0x20 != 0
            || modifiers_down()
            || !matches!(
                event.key,
                VK_BACK | VK_ESCAPE | 0x20 | 0x30..=0x5a | 0xba..=0xc0 | 0xdb..=0xde
            )
        {
            if !matches!(event.key, 0x10 | 0xa0 | 0xa1 | 0x14) || !active {
                self.clear();
            }
            return false;
        }
        let Some(target) = foreground_target() else {
            self.clear();
            return false;
        };
        let proc_info = self.process_info(target.process);
        if proc_info.is_excluded {
            self.clear();
            return false;
        }
        let Some(key) = character(event, target.thread) else {
            self.clear();
            return false;
        };
        let applied = match target.kind {
            TargetKind::Win32Edit => {
                let Some(cursor) = selection(target.window) else {
                    self.clear();
                    return false;
                };
                let edit = self.compose_edit(target, cursor, key);
                if key == '\u{1b}' && edit.remove_utf16 == 0 && edit.insert.is_empty() {
                    self.clear();
                    return false;
                }
                if unchanged(key, &edit) {
                    return false;
                }
                if foreground_target() != Some(target) || !replace(target.window, cursor, &edit) {
                    self.clear();
                    return false;
                }
                true
            }
            TargetKind::Universal => {
                let edit = self.compose_universal(target, key);
                if key == '\u{1b}' && edit.remove_chars == 0 && edit.insert.is_empty() {
                    self.clear();
                    return false;
                }
                if unchanged(key, &edit) {
                    return false;
                }
                if foreground_target() != Some(target) || !send_edit(&edit, proc_info.is_browser) {
                    self.clear();
                    return false;
                }
                true
            }
        };
        if applied && let Some(slot) = self.suppressed.get_mut(index) {
            *slot = true;
        }
        applied
    }
}

unsafe extern "system" fn hook_proc(code: i32, message: usize, data: isize) -> isize {
    if code == 0 && data != 0 {
        let event = unsafe { &*(data as *const KeyEvent) };
        let handled = ACTIVE
            .try_with(|slot| {
                slot.try_borrow_mut().ok().is_some_and(|mut state| {
                    state
                        .as_mut()
                        .is_some_and(|session| session.apply_event(message, event))
                })
            })
            .unwrap_or(false);
        if handled {
            return 1;
        }
    }
    unsafe { CallNextHookEx(NULL, code, message, data) }
}

unsafe extern "system" fn mouse_proc(code: i32, message: usize, data: isize) -> isize {
    if code == 0 && matches!(message, 0x0201 | 0x0204 | 0x0207) {
        let _ = ACTIVE.try_with(|slot| {
            if let Ok(mut state) = slot.try_borrow_mut()
                && let Some(session) = state.as_mut()
            {
                session.clear();
            }
        });
    }
    unsafe { CallNextHookEx(NULL, code, message, data) }
}

unsafe extern "system" fn foreground_proc(
    _hook: Handle,
    _event: u32,
    hwnd: Handle,
    _obj: i32,
    _child: i32,
    _thread: u32,
    _time: u32,
) {
    let _ = ACTIVE.try_with(|slot| {
        if let Ok(mut state) = slot.try_borrow_mut()
            && let Some(session) = state.as_mut()
        {
            session.on_foreground_changed(hwnd);
        }
    });
}

fn fill_send_input_events(edit: &Edit, browser_fix: bool, mut push: impl FnMut(Input)) {
    let break_autocomplete = browser_fix && edit.remove_chars > 0;
    if break_autocomplete {
        push(Input::kbd(0, BROWSER_BREAK_UNIT, KEYEVENTF_UNICODE));
        push(Input::kbd(
            0,
            BROWSER_BREAK_UNIT,
            KEYEVENTF_UNICODE | KEYEVENTF_KEYUP,
        ));
    }
    let backspaces = edit.remove_chars + usize::from(break_autocomplete);
    for _ in 0..backspaces {
        push(Input::kbd(VK_BACK as u16, 0, 0));
        push(Input::kbd(VK_BACK as u16, 0, KEYEVENTF_KEYUP));
    }
    for unit in edit.insert.encode_utf16() {
        push(Input::kbd(0, unit, KEYEVENTF_UNICODE));
        push(Input::kbd(0, unit, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP));
    }
}

fn send_edit(edit: &Edit, browser_fix: bool) -> bool {
    let extra_pair = usize::from(browser_fix && edit.remove_chars > 0);
    let insert_units = edit.insert.encode_utf16().count();
    let total = (edit.remove_chars + extra_pair * 2 + insert_units) * 2;
    if total == 0 {
        return true;
    }
    if total <= 32 {
        let mut stack = [Input::ZERO; 32];
        let mut len = 0;
        fill_send_input_events(edit, browser_fix, |ev| {
            stack[len] = ev;
            len += 1;
        });
        let sent = unsafe { SendInput(len as u32, stack.as_ptr(), mem::size_of::<Input>() as i32) };
        return sent as usize == len;
    }
    let mut heap = Vec::with_capacity(total);
    fill_send_input_events(edit, browser_fix, |ev| heap.push(ev));
    let Ok(count) = u32::try_from(heap.len()) else {
        return false;
    };
    let sent = unsafe { SendInput(count, heap.as_ptr(), mem::size_of::<Input>() as i32) };
    sent == count
}

fn is_browser_exe(lower_exe: &str) -> bool {
    matches!(
        lower_exe,
        "chrome.exe"
            | "msedge.exe"
            | "brave.exe"
            | "firefox.exe"
            | "opera.exe"
            | "vivaldi.exe"
            | "browser.exe"
            | "arc.exe"
            | "zen.exe"
            | "waterfox.exe"
            | "thorium.exe"
            | "chromium.exe"
            | "floorp.exe"
            | "librewolf.exe"
            | "whale.exe"
    )
}

fn foreground_exe_name() -> Option<String> {
    let hwnd = unsafe { GetForegroundWindow() };
    if hwnd.is_null() {
        return None;
    }
    let mut pid = 0;
    unsafe {
        GetWindowThreadProcessId(hwnd, &mut pid);
    }
    if pid == 0 || pid == unsafe { GetCurrentProcessId() } {
        return None;
    }
    query_exe_name(pid)
}

fn query_exe_name(pid: u32) -> Option<String> {
    let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if process.is_null() {
        return None;
    }
    let mut path = [0u16; 260];
    let mut size = path.len() as u32;
    let ok = unsafe { QueryFullProcessImageNameW(process, 0, path.as_mut_ptr(), &mut size) } != 0;
    unsafe {
        CloseHandle(process);
    }
    if !ok || size == 0 {
        return None;
    }
    let slice = &path[..size as usize];
    let start = slice
        .iter()
        .rposition(|&u| u == b'\\' as u16 || u == b'/' as u16)
        .map_or(0, |pos| pos + 1);
    let name = String::from_utf16(&slice[start..]).ok()?;
    Some(name.to_ascii_lowercase())
}

fn wide_eq_ascii_ignore_case(units: &[u16], ascii: &[u8]) -> bool {
    units.len() == ascii.len()
        && units
            .iter()
            .zip(ascii)
            .all(|(&u, &b)| u <= 0x7f && (u as u8).eq_ignore_ascii_case(&b))
}

fn wide_starts_with_ascii_ignore_case(units: &[u16], prefix: &[u8]) -> bool {
    units.len() >= prefix.len() && wide_eq_ascii_ignore_case(&units[..prefix.len()], prefix)
}

fn unchanged(key: char, edit: &Edit) -> bool {
    edit.native_backspace
        || (key == '\u{8}' && edit.remove_utf16 == 1 && edit.insert.is_empty())
        || (key != '\u{1b}'
            && edit.remove_utf16 == 0
            && edit.insert.as_str() == &*key.encode_utf8(&mut [0; 4]))
}

fn call(window: Handle, message: u32, wparam: usize, lparam: isize) -> Option<usize> {
    let mut result = 0;
    (unsafe {
        SendMessageTimeoutW(
            window,
            message,
            wparam,
            lparam,
            0x23,
            TIMEOUT_MS,
            &mut result,
        )
    } != 0)
        .then_some(result)
}

fn selection(window: Handle) -> Option<Caret> {
    let packed = u32::try_from(call(window, EM_GETSEL, 0, 0)?).ok()?;
    if packed == u32::MAX {
        return None;
    }
    Some(Caret {
        start: packed as u16,
        end: (packed >> 16) as u16,
    })
}

fn replace(window: Handle, previous: Caret, edit: &Edit) -> bool {
    let Some(left) = u16::try_from(edit.remove_utf16)
        .ok()
        .and_then(|remove| previous.start.checked_sub(remove))
    else {
        return false;
    };
    if !is_public_edit(window) || selection(window) != Some(previous) {
        return false;
    }
    let replacement = wide(&edit.insert);
    let (Some(limit), Some(length)) = (
        call(window, EM_GETLIMITTEXT, 0, 0),
        call(window, WM_GETTEXTLENGTH, 0, 0),
    ) else {
        return false;
    };
    let removed = usize::from(previous.end - left);
    if length
        .saturating_sub(removed)
        .saturating_add(replacement.len() - 1)
        > limit
    {
        return false;
    }
    if call(window, EM_SETSEL, usize::from(left), previous.end as isize).is_none() {
        return false;
    }
    if call(window, EM_REPLACESEL, 1, replacement.as_ptr() as isize).is_some() {
        true
    } else {
        let _ = call(
            window,
            EM_SETSEL,
            usize::from(previous.start),
            previous.end as isize,
        );
        false
    }
}

fn foreground_target() -> Option<Target> {
    let foreground = unsafe { GetForegroundWindow() };
    if foreground.is_null() {
        return None;
    }
    let mut process = 0;
    let thread = unsafe { GetWindowThreadProcessId(foreground, &mut process) };
    if thread == 0 || process == unsafe { GetCurrentProcessId() } {
        return None;
    }
    let mut info = GuiThread {
        size: mem::size_of::<GuiThread>() as u32,
        flags: 0,
        active: NULL,
        focus: NULL,
        capture: NULL,
        menu: NULL,
        move_size: NULL,
        caret: NULL,
        caret_rect: Rect {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        },
    };
    if unsafe { GetGUIThreadInfo(thread, &mut info) } == 0
        || info.flags & 0x1e != 0
        || !info.capture.is_null()
    {
        return None;
    }
    let focus = if info.focus.is_null() {
        foreground
    } else {
        info.focus
    };
    if is_sensitive_control(focus) {
        return None;
    }
    let kind = if is_public_edit(focus) {
        TargetKind::Win32Edit
    } else {
        TargetKind::Universal
    };
    Some(Target {
        foreground,
        window: focus,
        thread,
        process,
        kind,
    })
}

fn read_class_name(window: Handle, buf: &mut [u16; 64]) -> usize {
    let len = unsafe { GetClassNameW(window, buf.as_mut_ptr(), buf.len() as i32) };
    usize::try_from(len).unwrap_or(0)
}

fn is_sensitive_control(window: Handle) -> bool {
    if window.is_null() {
        return false;
    }
    let mut buf = [0u16; 64];
    let len = read_class_name(window, &mut buf);
    let class = &buf[..len];
    let is_edit_like = wide_eq_ascii_ignore_case(class, b"edit")
        || wide_starts_with_ascii_ignore_case(class, b"richedit");
    if !is_edit_like {
        return false;
    }
    let style = unsafe { GetWindowLongW(window, -16) };
    if style & (ES_PASSWORD | ES_READONLY) != 0 {
        return true;
    }
    call(window, EM_GETPASSWORDCHAR, 0, 0).is_some_and(|ch| ch != 0)
}

fn is_public_edit(window: Handle) -> bool {
    if window.is_null() || unsafe { IsWindowUnicode(window) } == 0 {
        return false;
    }
    let mut buf = [0u16; 64];
    let len = read_class_name(window, &mut buf);
    if !wide_eq_ascii_ignore_case(&buf[..len], b"edit") {
        return false;
    }
    !is_sensitive_control(window)
}

fn modifier_bit(vk: u32) -> u8 {
    match vk {
        0x11 | 0xa2 => MOD_LCTRL,
        0xa3 => MOD_RCTRL,
        0x10 | 0xa0 => MOD_LSHIFT,
        0xa1 => MOD_RSHIFT,
        0x12 | 0xa4 => MOD_LALT,
        0xa5 => MOD_RALT,
        0x5b => MOD_LWIN,
        0x5c => MOD_RWIN,
        _ => 0,
    }
}

fn mask_alt_menu_activation() {
    #[cfg(not(test))]
    {
        let mask = [
            Input::kbd(VK_MENU_MASK, 0, 0),
            Input::kbd(VK_MENU_MASK, 0, KEYEVENTF_KEYUP),
        ];
        unsafe {
            SendInput(
                mask.len() as u32,
                mask.as_ptr(),
                mem::size_of::<Input>() as i32,
            );
        }
    }
}

fn modifiers_down() -> bool {
    [0x11, 0x12, 0x5b, 0x5c]
        .into_iter()
        .any(|vk| unsafe { GetAsyncKeyState(vk) } < 0)
}

fn is_supported_layout(layout: Handle) -> bool {
    let raw = layout as usize;
    let low = raw & 0xffff;
    let high = (raw >> 16) & 0x0fff;
    (low == 0x0409 && high == 0x0409) || high == 0x0409
}

fn character(event: &KeyEvent, thread: u32) -> Option<char> {
    if event.key == VK_BACK {
        return Some('\u{8}');
    }
    if event.key == VK_ESCAPE {
        return Some('\u{1b}');
    }
    let layout = unsafe { GetKeyboardLayout(thread) };
    if !is_supported_layout(layout) {
        return None;
    }
    let mut state = [0u8; 256];
    state[0x10] = if unsafe { GetAsyncKeyState(0x10) } < 0 {
        0x80
    } else {
        0
    };
    state[0x14] = (unsafe { GetKeyState(0x14) } & 1) as u8;
    state[0x90] = (unsafe { GetKeyState(0x90) } & 1) as u8;
    let mut buffer = [0; 4];
    let size = unsafe {
        ToUnicodeEx(
            event.key,
            event.scan,
            state.as_ptr(),
            buffer.as_mut_ptr(),
            4,
            4,
            layout,
        )
    };
    (size == 1 && (0x20..=0x7e).contains(&buffer[0])).then(|| char::from(buffer[0] as u8))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::win32::{CreateWindowExW, DispatchMessageW, GetMessageW, Message, Window};
    use std::{
        io::{BufRead, BufReader, Write},
        os::windows::process::CommandExt,
        process::{Child, Command, Stdio},
    };

    const CHILD_ENV: &str = "UNIKEY_RUST_EDIT_TEST_CHILD";

    #[test]
    fn updates_native_edit_in_a_separate_process_and_skips_password_fields() {
        struct Guard(Child);
        impl Drop for Guard {
            fn drop(&mut self) {
                let _ = self.0.kill();
                let _ = self.0.wait();
            }
        }
        let mut child = Guard(
            Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "keyboard::tests::child_edit_service",
                    "--nocapture",
                ])
                .env(CHILD_ENV, "1")
                .creation_flags(0x0800_0000)
                .stdout(Stdio::piped())
                .spawn()
                .unwrap(),
        );
        let mut reply = BufReader::new(child.0.stdout.take().unwrap());
        let mut line = String::new();
        let (edit, password) = loop {
            line.clear();
            assert_ne!(
                reply.read_line(&mut line).unwrap(),
                0,
                "edit test child did not start"
            );
            if let Some((_, handles)) = line.trim().split_once("UNIKEY_EDIT_TEST_HANDLES ") {
                let (edit, password) = handles.split_once(' ').unwrap();
                break (
                    edit.parse::<usize>().unwrap() as Handle,
                    password.parse::<usize>().unwrap() as Handle,
                );
            }
        };
        assert!(is_public_edit(edit));
        assert!(!is_public_edit(password));
        assert!(is_sensitive_control(password));
        assert!(call(edit, EM_SETSEL, 1, 1).is_some());
        let edit_result = Edit {
            remove_chars: 1,
            remove_utf16: 1,
            insert: "á".into(),
            native_backspace: false,
        };
        assert!(replace(edit, caret(1), &edit_result));
        assert_eq!(selection(edit).map(|caret| caret.start), Some(1));
        let mut text = [0u16; 8];
        let len = call(edit, 0x000d, text.len(), text.as_mut_ptr() as isize).unwrap();
        assert_eq!(String::from_utf16(&text[..len]).unwrap(), "á");
        assert!(call(password, EM_SETSEL, 1, 1).is_some());
        assert!(!replace(password, caret(1), &edit_result));
        assert!(call(edit, 0x00c5, 1, 0).is_some());
        let oversized = Edit {
            insert: "abcd".into(),
            ..edit_result
        };
        assert!(!replace(edit, caret(1), &oversized));
        assert_eq!(selection(edit).map(|caret| caret.start), Some(1));
    }

    #[test]
    fn child_edit_service() {
        if std::env::var_os(CHILD_ENV).is_none() {
            return;
        }
        let open = |style| {
            let name = wide("EDIT");
            let text = wide("a");
            let window = unsafe {
                CreateWindowExW(
                    0,
                    name.as_ptr(),
                    text.as_ptr(),
                    style,
                    0,
                    0,
                    200,
                    50,
                    NULL,
                    NULL,
                    GetModuleHandleW(ptr::null()),
                    ptr::null(),
                )
            };
            assert!(!window.is_null());
            Window(window)
        };
        let edit = open(0);
        let password = open(ES_PASSWORD as u32);
        println!(
            "UNIKEY_EDIT_TEST_HANDLES {} {}",
            edit.0 as usize, password.0 as usize
        );
        std::io::stdout().flush().unwrap();
        let mut message = Message::default();
        while unsafe { GetMessageW(&mut message, NULL, 0, 0) } > 0 {
            unsafe {
                DispatchMessageW(&message);
            }
        }
    }

    fn caret(at: u16) -> Caret {
        Caret { start: at, end: at }
    }

    fn make_target(id: usize, kind: TargetKind) -> Target {
        Target {
            foreground: id as Handle,
            window: id as Handle,
            thread: 1,
            process: id as u32,
            kind,
        }
    }

    #[test]
    fn composes_one_control_at_a_time_and_resets_after_a_caret_move() {
        let first = make_target(1, TargetKind::Win32Edit);
        let second = make_target(2, TargetKind::Win32Edit);
        let mut session = Session::new(Method::Telex);
        assert!(unchanged('a', &session.compose_edit(first, caret(0), 'a')));
        assert!(unchanged('s', &session.compose_edit(second, caret(1), 's')));
        assert!(unchanged('a', &session.compose_edit(first, caret(1), 'a')));
        let accent = session.compose_edit(first, caret(2), 's');
        assert_eq!((accent.remove_utf16, accent.insert.as_str()), (1, "á"));
        assert!(unchanged('f', &session.compose_edit(first, caret(0), 'f')));
    }

    #[test]
    fn universal_mode_composes_restores_on_escape_and_ignores_own_injected_events() {
        let browser = make_target(10, TargetKind::Universal);
        let terminal = make_target(11, TargetKind::Universal);
        let mut session = Session::new(Method::Telex);

        assert!(unchanged('h', &session.compose_universal(browser, 'h')));
        assert!(unchanged('o', &session.compose_universal(browser, 'o')));
        assert!(unchanged('a', &session.compose_universal(browser, 'a')));
        let accent = session.compose_universal(browser, 'f');
        assert_eq!((accent.remove_chars, accent.insert.as_str()), (2, "òa"));

        let own = KeyEvent {
            key: VK_BACK,
            scan: 0,
            flags: 0x10,
            time: 0,
            extra: UNIKEY_EXTRA_INFO,
        };
        assert!(!session.apply_event(0x100, &own));

        let restore = session.compose_universal(browser, '\u{1b}');
        assert_eq!((restore.remove_chars, restore.insert.as_str()), (2, "oaf"));

        let foreign = KeyEvent {
            key: b'A' as u32,
            scan: 0,
            flags: 0x10,
            time: 0,
            extra: 0,
        };
        assert!(unchanged('a', &session.compose_universal(browser, 'a')));
        assert!(!session.apply_event(0x100, &foreign));
        assert!(unchanged('s', &session.compose_universal(browser, 's')));

        assert!(unchanged('a', &session.compose_universal(browser, 'a')));
        assert!(unchanged('s', &session.compose_universal(terminal, 's')));
    }

    #[test]
    fn shortcuts_match_classic_unikey_switch_and_function_keys() {
        let mut session = Session::new(Method::Telex);
        session.switch_key = SwitchKey::CtrlShift;

        // Ctrl+Shift+T disarms Ctrl+Shift toggle.
        assert_eq!(session.handle_shortcuts(0x100, 0xa2), None); // LCtrl down
        assert_eq!(session.handle_shortcuts(0x100, 0xa0), None); // LShift down
        assert!(session.pending_switch);
        assert_eq!(session.handle_shortcuts(0x100, b'T' as u32), None);
        assert!(!session.pending_switch);
        assert_eq!(session.handle_shortcuts(0x101, 0xa0), None);
        assert_eq!(session.handle_shortcuts(0x101, 0xa2), None);

        // Clean Ctrl+Shift fires on FIRST modifier release (classic UniKey behavior).
        assert_eq!(session.handle_shortcuts(0x100, 0xa2), None);
        assert_eq!(session.handle_shortcuts(0x100, 0xa0), None);
        assert!(session.pending_switch);
        assert_eq!(session.handle_shortcuts(0x101, 0xa0), None); // first release triggers & clears
        assert!(!session.pending_switch);
        assert_eq!(session.handle_shortcuts(0x101, 0xa2), None);

        // Ctrl+Shift+F5 / F6 / F9 suppress the function key and disarm switch.
        session.handle_shortcuts(0x100, 0xa2);
        session.handle_shortcuts(0x100, 0xa0);
        assert_eq!(session.handle_shortcuts(0x100, VK_F5), Some(true));
        assert!(!session.pending_switch);
        assert_eq!(session.handle_shortcuts(0x100, VK_F6), Some(true));
        assert_eq!(session.handle_shortcuts(0x100, VK_F9), Some(true));
        assert!(session.pending_fly_convert);
        assert_eq!(session.handle_shortcuts(0x101, VK_F9), Some(true));
        assert!(!session.pending_fly_convert);
        session.handle_shortcuts(0x101, 0xa0);
        session.handle_shortcuts(0x101, 0xa2);

        // Alt+Z suppresses 'Z' down & up and disarms cleanly.
        session.switch_key = SwitchKey::AltZ;
        assert_eq!(session.handle_shortcuts(0x104, 0xa4), None); // LAlt down
        assert_eq!(session.handle_shortcuts(0x104, b'Z' as u32), Some(true));
        assert!(session.pending_switch);
        assert_eq!(session.handle_shortcuts(0x105, b'Z' as u32), Some(true));
        assert!(!session.pending_switch);
        assert_eq!(session.handle_shortcuts(0x101, 0xa4), None);
    }

    #[test]
    fn send_input_batch_encodes_normal_and_browser_autocomplete_fix() {
        let edit = Edit {
            remove_chars: 1,
            remove_utf16: 1,
            insert: "â".into(),
            native_backspace: false,
        };
        let mut normal = Vec::new();
        fill_send_input_events(&edit, false, |ev| normal.push(ev));
        assert_eq!(normal.len(), 4);

        let mut browser = Vec::new();
        fill_send_input_events(&edit, true, |ev| browser.push(ev));
        assert_eq!(browser.len(), 8);
        let first = unsafe { browser[0].data.kbd };
        assert_eq!(first.scan, BROWSER_BREAK_UNIT);
        assert_eq!(first.flags, KEYEVENTF_UNICODE);
        assert_eq!(first.extra, UNIKEY_EXTRA_INFO);
        let bs1 = unsafe { browser[2].data.kbd };
        let bs2 = unsafe { browser[4].data.kbd };
        assert_eq!((bs1.vk, bs2.vk), (VK_BACK as u16, VK_BACK as u16));
        let out = unsafe { browser[6].data.kbd };
        assert_eq!(out.scan, 'â' as u16);

        assert!(is_browser_exe("chrome.exe"));
        assert!(is_browser_exe("msedge.exe"));
        assert!(!is_browser_exe("notepad.exe"));
    }
}
