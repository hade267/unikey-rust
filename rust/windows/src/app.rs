use crate::{
    dialogs,
    keyboard::{
        HookConfig, Keyboard, WM_UNIKEY_OPEN_PANEL, WM_UNIKEY_OPEN_TOOLKIT,
        WM_UNIKEY_QUICK_CONVERT, WM_UNIKEY_SMART_SWITCH, WM_UNIKEY_TOGGLE,
    },
    preferences::{Preferences, Store, SwitchKey},
    system,
    tray::{self, Icon, MenuState, Tray},
    updater::{self, CheckResult},
    win32::*,
};
use std::{
    cell::{Cell, RefCell},
    collections::{BTreeMap, BTreeSet},
    io,
    path::PathBuf,
    ptr,
    sync::mpsc::{self, Receiver},
    time::Duration,
};
use unikey_clipboard::windows::{Clipboard, Mode};
use unikey_config::MacroTable;
use unikey_core::{KeyAction, Method};
use unikey_encoding::Options;

#[link(name = "user32")]
unsafe extern "system" {
    fn MessageBeep(kind: u32) -> i32;
    fn GetDlgCtrlID(window: Handle) -> i32;
    fn PostMessageW(window: Handle, msg: u32, wp: usize, lp: isize) -> i32;
    fn SetTimer(window: Handle, id: usize, elapse_ms: u32, callback: Handle) -> usize;
    fn KillTimer(window: Handle, id: usize) -> i32;
}

const TITLE: &str = "UniKey Rust";
const WINDOW_CLASS: &str = "UniKeyRust.Settings";
const INSTANCE_MUTEX: &str = r"Local\UniKeyRust.SingleInstance";
const WIDTH: i32 = 456;
const COMPACT_HEIGHT: i32 = 132;
const EXPANDED_HEIGHT: i32 = 330;
const ROOT_STYLE: u32 = 0x00ca_0000;
const ROOT_EX_STYLE: u32 = 0x0001_0000;

const METHOD: usize = 100;
const SW_CTRL_SHIFT: usize = 101;
const SW_ALT_Z: usize = 102;
const BTN_CLOSE: usize = 103;
const BTN_QUIT: usize = 104;
const BTN_EXPAND: usize = 105;

const MODERN: usize = 110;
const SPELL_CHECK: usize = 111;
const FREE_MARKING: usize = 112;
const QUICK_TELEX: usize = 113;
const SMART_SWITCH: usize = 114;
const MACRO_ENABLED: usize = 115;
const MACRO_EN: usize = 116;
const STARTUP: usize = 117;

const BTN_MACROS: usize = 120;
const BTN_EXCLUDED: usize = 121;
const BTN_KEYMAP: usize = 122;
const BTN_ADMIN: usize = 123;
const BTN_TOOLKIT: usize = 124;
const BTN_RESET: usize = 125;
const BTN_UPDATE: usize = 126;
const BTN_LICENSE: usize = 127;

const WM_TIMER: u32 = 0x0113;
const WM_UNIKEY_UPDATE_RESULT: u32 = 0x8007;
const TRAY_RETRY_TIMER: usize = 1;
const UPDATE_DOWNLOAD_TIMER: usize = 2;
const PANEL_ID: usize = 2;

const METHODS: &[(Method, &str)] = &[
    (Method::Telex, "Telex"),
    (Method::SimpleTelex, "Simple Telex"),
    (Method::Vni, "VNI"),
    (Method::Viqr, "VIQR"),
    (Method::Microsoft, "Microsoft"),
];

struct Theme {
    dark: bool,
    canvas_color: u32,
    card_color: u32,
    text_color: u32,
    vn_text: u32,
    en_text: u32,
    canvas: Brush,
    card: Brush,
    border: Pen,
    vn_bg: Brush,
    vn_border: Pen,
    en_bg: Brush,
    en_border: Pen,
    font: Font,
    badge_font: Font,
}

impl Theme {
    fn new(dpi: u32, dark: bool) -> io::Result<Self> {
        let s = |v: i32| v * dpi as i32 / 96;
        let (canvas_color, card_color, border_color, text_color) = if dark {
            (
                rgb(30, 30, 34),
                rgb(42, 42, 47),
                rgb(63, 63, 70),
                rgb(243, 244, 246),
            )
        } else {
            (
                rgb(244, 246, 249),
                rgb(255, 255, 255),
                rgb(226, 232, 240),
                rgb(15, 23, 42),
            )
        };
        let (vn_bg, vn_border, vn_text) = if dark {
            (rgb(127, 29, 29), rgb(220, 38, 38), rgb(254, 226, 226))
        } else {
            (rgb(254, 226, 226), rgb(252, 165, 165), rgb(185, 28, 28))
        };
        let (en_bg, en_border, en_text) = if dark {
            (rgb(30, 58, 138), rgb(59, 130, 246), rgb(219, 234, 254))
        } else {
            (rgb(219, 234, 254), rgb(147, 197, 253), rgb(29, 78, 216))
        };
        Ok(Self {
            dark,
            canvas_color,
            card_color,
            text_color,
            vn_text,
            en_text,
            canvas: Brush::solid(canvas_color)?,
            card: Brush::solid(card_color)?,
            border: Pen::solid(1, border_color)?,
            vn_bg: Brush::solid(vn_bg)?,
            vn_border: Pen::solid(1, vn_border)?,
            en_bg: Brush::solid(en_bg)?,
            en_border: Pen::solid(1, en_border)?,
            font: Font::new(s(14), 400)?,
            badge_font: Font::new(s(13), 700)?,
        })
    }
}

struct App {
    window: Window,
    panel: Box<Panel>,
}

struct Panel {
    dpi: u32,
    elevated: bool,
    method: Handle,
    sw_ctrl_shift: Handle,
    sw_alt_z: Handle,
    btn_expand: Handle,
    modern: Handle,
    spell_check: Handle,
    free_marking: Handle,
    quick_telex: Handle,
    smart_switch: Handle,
    macro_enabled: Handle,
    macro_en: Handle,
    startup: Handle,
    expanded_controls: Vec<Handle>,
    modal_open: Cell<bool>,
    update_in_flight: Cell<bool>,
    update_download: RefCell<Option<Receiver<Result<PathBuf, String>>>>,
    pending_update: RefCell<Option<PathBuf>>,
    relaunch_admin: Cell<bool>,
    tray: RefCell<Option<Tray>>,
    window_icon_on: Option<Icon>,
    window_icon_off: Option<Icon>,
    store: Option<Store>,
    prefs: RefCell<Preferences>,
    keyboard: RefCell<Option<Keyboard>>,
    macros: RefCell<MacroTable>,
    keymap: RefCell<Option<BTreeMap<char, KeyAction>>>,
    excluded: RefCell<BTreeSet<String>>,
    theme: RefCell<Theme>,
}

struct Layout {
    root: Handle,
    instance: Handle,
    dpi: u32,
}

impl Layout {
    fn scaled(&self, value: i32) -> i32 {
        value * self.dpi as i32 / 96
    }

    fn control(
        &self,
        class: &str,
        label: &str,
        id: usize,
        style: u32,
        bounds: [i32; 4],
        font: &Font,
    ) -> io::Result<Handle> {
        let class = wide(class);
        let label = wide(label);
        let [x, y, width, height] = bounds.map(|n| self.scaled(n));
        let child = unsafe {
            CreateWindowExW(
                0,
                class.as_ptr(),
                label.as_ptr(),
                WS_CHILD | WS_VISIBLE | style,
                x,
                y,
                width,
                height,
                self.root,
                id as Handle,
                self.instance,
                ptr::null(),
            )
        };
        if child.is_null() {
            return Err(io::Error::last_os_error());
        }
        send(child, WM_SETFONT, font.0 as usize, 1);
        Ok(child)
    }

    fn label(&self, label: &str, bounds: [i32; 4], font: &Font) -> io::Result<Handle> {
        self.control(
            "STATIC",
            label,
            0,
            SS_LEFTNOWORDWRAP | SS_NOPREFIX,
            bounds,
            font,
        )
    }

    fn select(
        &self,
        labels: impl IntoIterator<Item = &'static str>,
        id: usize,
        bounds: [i32; 4],
        font: &Font,
    ) -> io::Result<Handle> {
        let combo = self.control("COMBOBOX", "", id, WS_TABSTOP | 0x0020_0003, bounds, font)?;
        for label in labels {
            let text = wide(label);
            if send(combo, CB_ADDSTRING, 0, text.as_ptr() as isize) < 0 {
                return Err(io::Error::other("không thể tạo danh sách lựa chọn"));
            }
        }
        send(combo, CB_SETCURSEL, 0, 0);
        Ok(combo)
    }
}

pub(crate) fn show_startup_error(error: &io::Error) {
    let text = wide(&format!("Không thể mở UniKey Rust.\n{error}"));
    let caption = wide(TITLE);
    unsafe {
        MessageBoxW(NULL, text.as_ptr(), caption.as_ptr(), 0x10);
    }
}

pub(crate) fn run() -> io::Result<()> {
    let Some(instance_lock) = SingleInstance::acquire(INSTANCE_MUTEX)? else {
        let class = wide(WINDOW_CLASS);
        let existing = unsafe { FindWindowW(class.as_ptr(), ptr::null()) };
        if !existing.is_null() {
            tray::show(existing);
        }
        return Ok(());
    };
    unsafe {
        SetProcessDpiAwarenessContext((-4_isize) as Handle);
        let icc = InitCommonControls {
            size: std::mem::size_of::<InitCommonControls>() as u32,
            icc: 0x0000_4000,
        };
        InitCommonControlsEx(&icc);
    }
    let app = App::new(Some(Store::user()))?;
    app.panel.start_shell(app.window.0);
    let launch_hidden = std::env::args_os().any(|arg| arg == "--startup");
    if !launch_hidden {
        unsafe {
            ShowWindow(app.window.0, 5);
        }
    }
    let mut message = Message::default();
    loop {
        match unsafe { GetMessageW(&mut message, NULL, 0, 0) } {
            -1 => return Err(io::Error::last_os_error()),
            0 => break,
            _ => unsafe {
                if IsDialogMessageW(app.window.0, &mut message) == 0 {
                    TranslateMessage(&message);
                    DispatchMessageW(&message);
                }
            },
        }
    }
    let want_admin = app.panel.relaunch_admin.get();
    let staged_update = app.panel.pending_update.borrow_mut().take();
    drop(app);
    drop(instance_lock);
    if let Some(staged) = staged_update {
        let _ = updater::launch_self_replace(&staged);
    } else if want_admin {
        let _ = system::relaunch_as_admin();
    }
    Ok(())
}

impl App {
    fn new(mut store: Option<Store>) -> io::Result<Self> {
        let prefs = match store.as_ref().map(Store::load).transpose() {
            Ok(prefs) => prefs.unwrap_or_default(),
            Err(_) => {
                store = None;
                Preferences::default()
            }
        };
        let method_index = METHODS
            .iter()
            .position(|item| item.0 == prefs.method)
            .unwrap_or(0);
        let elevated = system::is_elevated();
        let instance = unsafe { GetModuleHandleW(ptr::null()) };
        let class = wide(WINDOW_CLASS);
        let title_str = format!("UniKey Rust v{}", updater::CURRENT_VERSION);
        let title = wide(&title_str);
        let embedded_icon = unsafe { LoadIconW(instance, ptr::without_provenance(1)) };
        let default_icon = 32512_usize as *const u16;
        let icon = if embedded_icon.is_null() {
            unsafe { LoadIconW(NULL, default_icon) }
        } else {
            embedded_icon
        };
        let definition = WindowClass {
            style: 0,
            procedure: Some(window_proc),
            class_extra: 0,
            window_extra: 0,
            instance,
            icon,
            cursor: unsafe { LoadCursorW(NULL, default_icon) },
            background: NULL,
            menu: ptr::null(),
            name: class.as_ptr(),
        };
        if unsafe { RegisterClassW(&definition) } == 0 {
            let error = io::Error::last_os_error();
            if error.raw_os_error() != Some(1410) {
                return Err(error);
            }
        }
        let window = unsafe {
            CreateWindowExW(
                ROOT_EX_STYLE,
                class.as_ptr(),
                title.as_ptr(),
                ROOT_STYLE,
                i32::MIN,
                i32::MIN,
                WIDTH,
                COMPACT_HEIGHT,
                NULL,
                NULL,
                instance,
                ptr::null(),
            )
        };
        if window.is_null() {
            return Err(io::Error::last_os_error());
        }
        let window = Window(window);
        let dark = system::is_dark_mode();
        apply_modern_window_chrome(window.0, dark);
        let dpi = unsafe { GetDpiForWindow(window.0) }.max(96);
        let layout = Layout {
            root: window.0,
            instance,
            dpi,
        };
        let theme = Theme::new(dpi, dark)?;

        // === COMPACT AREA (Exact classic UniKey layout: left controls + right 3 buttons) ===
        layout.label("Chế độ:", [24, 24, 88, 20], &theme.font)?;
        layout.label("Kiểu gõ:", [24, 58, 88, 20], &theme.font)?;
        let method = layout.select(
            METHODS.iter().map(|item| item.1),
            METHOD,
            [114, 54, 212, 160],
            &theme.font,
        )?;
        send(method, CB_SETCURSEL, method_index, 0);
        apply_control_theme(method, dark, true);

        layout.label("Phím chuyển:", [24, 90, 92, 20], &theme.font)?;
        let sw_ctrl_shift = layout.control(
            "BUTTON",
            "CTRL + SHIFT",
            SW_CTRL_SHIFT,
            WS_GROUP | WS_TABSTOP | 9, // BS_AUTORADIOBUTTON
            [120, 88, 118, 22],
            &theme.font,
        )?;
        let sw_alt_z = layout.control(
            "BUTTON",
            "ALT + Z",
            SW_ALT_Z,
            WS_TABSTOP | 9,
            [242, 88, 84, 22],
            &theme.font,
        )?;
        send(
            sw_ctrl_shift,
            BM_SETCHECK,
            usize::from(prefs.switch_key == SwitchKey::CtrlShift),
            0,
        );
        send(
            sw_alt_z,
            BM_SETCHECK,
            usize::from(prefs.switch_key == SwitchKey::AltZ),
            0,
        );

        // Classic UniKey right-side 3-button column (aligned flush with Card 1: y=12..120)
        layout.control(
            "BUTTON",
            "Đóng",
            BTN_CLOSE,
            WS_TABSTOP | 1,
            [350, 12, 94, 30],
            &theme.font,
        )?;
        layout.control(
            "BUTTON",
            "Kết thúc",
            BTN_QUIT,
            WS_TABSTOP,
            [350, 51, 94, 30],
            &theme.font,
        )?;
        let btn_expand = layout.control(
            "BUTTON",
            if prefs.expanded {
                "Thu gọn <<"
            } else {
                "Mở rộng >>"
            },
            BTN_EXPAND,
            WS_TABSTOP,
            [350, 90, 94, 30],
            &theme.font,
        )?;

        // === EXPANDED AREA (Classic UniKey options + 7 new features) ===
        let mut expanded_controls = Vec::new();
        let modern = layout.control(
            "BUTTON",
            "Đặt dấu oà, uý",
            MODERN,
            WS_TABSTOP | 3,
            [24, 144, 196, 22],
            &theme.font,
        )?;
        send(modern, BM_SETCHECK, usize::from(prefs.modern), 0);
        expanded_controls.push(modern);

        let spell_check = layout.control(
            "BUTTON",
            "Kiểm tra chính tả",
            SPELL_CHECK,
            WS_TABSTOP | 3,
            [24, 170, 196, 22],
            &theme.font,
        )?;
        send(spell_check, BM_SETCHECK, usize::from(prefs.spell_check), 0);
        expanded_controls.push(spell_check);

        let free_marking = layout.control(
            "BUTTON",
            "Bỏ dấu tự do",
            FREE_MARKING,
            WS_TABSTOP | 3,
            [24, 196, 196, 22],
            &theme.font,
        )?;
        send(
            free_marking,
            BM_SETCHECK,
            usize::from(prefs.free_marking),
            0,
        );
        expanded_controls.push(free_marking);

        let quick_telex = layout.control(
            "BUTTON",
            "Gõ nhanh (cc→ch)",
            QUICK_TELEX,
            WS_TABSTOP | 3,
            [24, 222, 196, 22],
            &theme.font,
        )?;
        send(quick_telex, BM_SETCHECK, usize::from(prefs.quick_telex), 0);
        expanded_controls.push(quick_telex);

        let smart_switch = layout.control(
            "BUTTON",
            "Smart Switch",
            SMART_SWITCH,
            WS_TABSTOP | 3,
            [24, 248, 196, 22],
            &theme.font,
        )?;
        send(
            smart_switch,
            BM_SETCHECK,
            usize::from(prefs.smart_switch),
            0,
        );
        expanded_controls.push(smart_switch);

        let macro_enabled = layout.control(
            "BUTTON",
            "Cho phép gõ tắt",
            MACRO_ENABLED,
            WS_TABSTOP | 3,
            [228, 144, 204, 22],
            &theme.font,
        )?;
        send(
            macro_enabled,
            BM_SETCHECK,
            usize::from(prefs.macro_enabled),
            0,
        );
        expanded_controls.push(macro_enabled);

        let macro_en = layout.control(
            "BUTTON",
            "Gõ tắt khi tắt TV",
            MACRO_EN,
            WS_TABSTOP | 3,
            [228, 170, 204, 22],
            &theme.font,
        )?;
        send(
            macro_en,
            BM_SETCHECK,
            usize::from(prefs.macro_in_english),
            0,
        );
        expanded_controls.push(macro_en);

        let startup = layout.control(
            "BUTTON",
            "Khởi động cùng Win",
            STARTUP,
            WS_TABSTOP | 3,
            [228, 196, 204, 22],
            &theme.font,
        )?;
        expanded_controls.push(startup);

        let btn_macros = layout.control(
            "BUTTON",
            "Bảng gõ tắt…",
            BTN_MACROS,
            WS_TABSTOP,
            [228, 222, 102, 25],
            &theme.font,
        )?;
        let btn_excluded = layout.control(
            "BUTTON",
            "Loại trừ…",
            BTN_EXCLUDED,
            WS_TABSTOP,
            [336, 222, 96, 25],
            &theme.font,
        )?;
        let btn_keymap = layout.control(
            "BUTTON",
            "Keymap…",
            BTN_KEYMAP,
            WS_TABSTOP,
            [228, 251, 102, 25],
            &theme.font,
        )?;
        let btn_admin = layout.control(
            "BUTTON",
            if elevated {
                "Admin ✓"
            } else {
                "Quản trị"
            },
            BTN_ADMIN,
            WS_TABSTOP,
            [336, 251, 96, 25],
            &theme.font,
        )?;
        if elevated {
            unsafe {
                EnableWindow(btn_admin, 0);
            }
        }
        let btn_toolkit = layout.control(
            "BUTTON",
            "Công cụ",
            BTN_TOOLKIT,
            WS_TABSTOP,
            [12, 292, 100, 28],
            &theme.font,
        )?;
        let btn_reset = layout.control(
            "BUTTON",
            "Mặc định",
            BTN_RESET,
            WS_TABSTOP,
            [120, 292, 100, 28],
            &theme.font,
        )?;
        let btn_update = layout.control(
            "BUTTON",
            "Cập nhật",
            BTN_UPDATE,
            WS_TABSTOP,
            [344, 292, 100, 28],
            &theme.font,
        )?;
        let btn_license = layout.control(
            "BUTTON",
            "Giấy phép",
            BTN_LICENSE,
            WS_TABSTOP,
            [228, 292, 108, 28],
            &theme.font,
        )?;
        expanded_controls.extend([
            btn_macros,
            btn_excluded,
            btn_keymap,
            btn_admin,
            btn_toolkit,
            btn_reset,
            btn_update,
            btn_license,
        ]);

        // Load saved macros (user path or default %APPDATA%\UniKeyRust\macros.txt)
        let macro_path = prefs
            .macro_file
            .clone()
            .or_else(|| system::default_macro_path().ok().filter(|p| p.exists()));
        let macros = macro_path
            .as_ref()
            .and_then(|p| std::fs::File::open(p).ok())
            .and_then(|f| MacroTable::read(std::io::BufReader::new(f)).ok())
            .unwrap_or_default();

        // Load saved custom keymap if configured
        let keymap = prefs
            .keymap_file
            .as_ref()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .and_then(|s| unikey_core::parse_keymap(&s).ok());

        let excluded = system::load_excluded_apps();
        let window_icon_on = Icon::new(true).ok();
        let window_icon_off = Icon::new(false).ok();

        let panel = Box::new(Panel {
            dpi,
            elevated,
            method,
            sw_ctrl_shift,
            sw_alt_z,
            btn_expand,
            modern,
            spell_check,
            free_marking,
            quick_telex,
            smart_switch,
            macro_enabled,
            macro_en,
            startup,
            expanded_controls,
            modal_open: Cell::new(false),
            update_in_flight: Cell::new(false),
            update_download: RefCell::new(None),
            pending_update: RefCell::new(None),
            relaunch_admin: Cell::new(false),
            tray: RefCell::new(None),
            window_icon_on,
            window_icon_off,
            store,
            prefs: RefCell::new(prefs),
            keyboard: RefCell::new(None),
            macros: RefCell::new(macros),
            keymap: RefCell::new(keymap),
            excluded: RefCell::new(excluded),
            theme: RefCell::new(theme),
        });
        panel.apply_window_size(window.0, panel.prefs.borrow().expanded)?;
        panel.apply_window_icon(window.0, panel.prefs.borrow().enabled);

        let state = ptr::from_ref(panel.as_ref()) as usize;
        if unsafe { SetWindowSubclass(window.0, Some(panel_proc), PANEL_ID, state) } == 0 {
            return Err(io::Error::other("không thể kết nối các điều khiển"));
        }
        Ok(Self { window, panel })
    }
}

fn spawn_update_download(
    work: impl FnOnce() -> io::Result<PathBuf> + Send + 'static,
) -> io::Result<Receiver<Result<PathBuf, String>>> {
    let (sender, receiver) = mpsc::channel();
    std::thread::Builder::new()
        .name("unikey-download".into())
        .spawn(move || {
            let _ = sender.send(work().map_err(|error| error.to_string()));
        })?;
    Ok(receiver)
}

impl Panel {
    fn request_exit(&self, owner: Handle, as_admin: bool) -> bool {
        // Keep the owner and editor alive until its save/close operation finishes.
        if self.modal_open.get() {
            return false;
        }
        self.relaunch_admin.set(as_admin);
        unsafe {
            DestroyWindow(owner);
        }
        true
    }

    fn scaled(&self, value: i32) -> i32 {
        value * self.dpi as i32 / 96
    }

    fn pill_rect(&self) -> Rect {
        Rect {
            left: self.scaled(114),
            top: self.scaled(20),
            right: self.scaled(326),
            bottom: self.scaled(48),
        }
    }

    fn apply_window_size(&self, window: Handle, expanded: bool) -> io::Result<()> {
        for &ctrl in &self.expanded_controls {
            unsafe {
                ShowWindow(ctrl, if expanded { 5 } else { 0 });
            }
        }
        set_text(
            self.btn_expand,
            if expanded {
                "Thu gọn <<"
            } else {
                "Mở rộng >>"
            },
        );
        let h = if expanded {
            EXPANDED_HEIGHT
        } else {
            COMPACT_HEIGHT
        };
        let mut outer = Rect {
            left: 0,
            top: 0,
            right: self.scaled(WIDTH),
            bottom: self.scaled(h),
        };
        if unsafe { AdjustWindowRectExForDpi(&mut outer, ROOT_STYLE, 0, ROOT_EX_STYLE, self.dpi) }
            == 0
            || unsafe {
                SetWindowPos(
                    window,
                    NULL,
                    0,
                    0,
                    outer.right - outer.left,
                    outer.bottom - outer.top,
                    0x16,
                )
            } == 0
        {
            return Err(io::Error::last_os_error());
        }
        unsafe {
            InvalidateRect(window, ptr::null(), 1);
        }
        Ok(())
    }

    fn refresh_theme(&self, window: Handle) {
        let dark = system::is_dark_mode();
        if self.theme.borrow().dark == dark {
            return;
        }
        if let Ok(new_theme) = Theme::new(self.dpi, dark) {
            apply_modern_window_chrome(window, dark);
            apply_control_theme(self.method, dark, true);
            self.theme.replace(new_theme);
            unsafe {
                InvalidateRect(window, ptr::null(), 1);
            }
        }
    }

    fn apply_window_icon(&self, owner: Handle, enabled: bool) {
        let icon = if let Some(tray) = self.tray.borrow().as_ref() {
            Some(tray.icon_handle(enabled))
        } else if enabled {
            self.window_icon_on.as_ref().map(|i| i.0)
        } else {
            self.window_icon_off.as_ref().map(|i| i.0)
        };
        if let Some(handle) = icon {
            send(owner, WM_SETICON, ICON_SMALL, handle as isize);
            send(owner, WM_SETICON, ICON_BIG, handle as isize);
        }
    }

    fn start_shell(&self, owner: Handle) {
        if let Ok(mut tray) = Tray::new(owner) {
            let added = tray.add(self.prefs.borrow().enabled);
            self.tray.replace(Some(tray));
            self.apply_window_icon(owner, self.prefs.borrow().enabled);
            if !added {
                // Explorer's taskbar may still be initializing during Windows logon; retry every 1s.
                unsafe {
                    SetTimer(owner, TRAY_RETRY_TIMER, 1000, NULL);
                }
            }
        }
        self.attach_keyboard(owner);
        crate::startup::sync_if_enabled();
        if let Ok(enabled) = crate::startup::enabled() {
            send(self.startup, BM_SETCHECK, usize::from(enabled), 0);
        }
        self.start_update_check(owner, true);
    }

    fn start_update_check(&self, owner: Handle, silent: bool) {
        if self.update_in_flight.replace(true) {
            return;
        }
        let target = owner as usize;
        let _ = std::thread::Builder::new()
            .name("unikey-updater".into())
            .spawn(move || {
                if silent {
                    std::thread::sleep(Duration::from_secs(3));
                }
                let result: Result<CheckResult, String> =
                    updater::check_for_update().map_err(|e| e.to_string());
                let raw = Box::into_raw(Box::new(result));
                let posted = unsafe {
                    PostMessageW(
                        target as Handle,
                        WM_UNIKEY_UPDATE_RESULT,
                        usize::from(silent),
                        raw as isize,
                    )
                };
                if posted == 0 {
                    drop(unsafe { Box::from_raw(raw) });
                }
            });
    }

    fn handle_update_result(
        &self,
        owner: Handle,
        silent: bool,
        result: Result<CheckResult, String>,
    ) {
        self.update_in_flight.set(false);
        let caption = wide("Cập nhật UniKey Rust");
        match result {
            Ok(CheckResult::Available(release)) => {
                if self.modal_open.replace(true) {
                    return;
                }
                let preview = updater::format_changelog_preview(&release.changelog);
                let prompt = format!(
                    "Đã có phiên bản mới: v{} (hiện tại: v{}).\n\nThay đổi:\n{}\n\nBạn có muốn tải và cập nhật ngay không?",
                    release.version,
                    updater::CURRENT_VERSION,
                    preview
                );
                let text = wide(&prompt);
                // MB_YESNO (4) | MB_ICONINFORMATION (0x40)
                let answer = unsafe { MessageBoxW(owner, text.as_ptr(), caption.as_ptr(), 0x44) };
                if answer == 6 {
                    // IDYES
                    let download_release = release.clone();
                    match self.begin_update_download(owner, move || {
                        updater::download_and_stage(&download_release)
                    }) {
                        Ok(()) => {
                            self.modal_open.set(false);
                            return;
                        }
                        Err(err) => {
                            let msg = wide(&format!(
                                "Không thể tải bản cập nhật v{}.\nChi tiết: {err}",
                                release.version
                            ));
                            unsafe {
                                MessageBoxW(owner, msg.as_ptr(), caption.as_ptr(), 0x10);
                            }
                        }
                    }
                }
                self.modal_open.set(false);
            }
            Ok(CheckResult::UpToDate { current, .. }) => {
                if !silent {
                    let msg = wide(&format!("Bạn đang dùng phiên bản mới nhất (v{current})."));
                    unsafe {
                        MessageBoxW(owner, msg.as_ptr(), caption.as_ptr(), 0x40);
                    }
                }
            }
            Err(err) => {
                if !silent {
                    let msg = wide(&format!(
                        "Không thể kiểm tra cập nhật từ GitHub ({}).\nChi tiết: {err}",
                        updater::active_repo()
                    ));
                    unsafe {
                        MessageBoxW(owner, msg.as_ptr(), caption.as_ptr(), 0x30);
                    }
                }
            }
        }
    }

    fn begin_update_download(
        &self,
        owner: Handle,
        work: impl FnOnce() -> io::Result<PathBuf> + Send + 'static,
    ) -> io::Result<()> {
        if self.update_in_flight.get() {
            return Err(io::Error::other("đang xử lý cập nhật"));
        }
        if unsafe { SetTimer(owner, UPDATE_DOWNLOAD_TIMER, 100, NULL) } == 0 {
            return Err(io::Error::last_os_error());
        }
        match spawn_update_download(work) {
            Ok(receiver) => {
                self.update_download.replace(Some(receiver));
                self.update_in_flight.set(true);
                Ok(())
            }
            Err(error) => {
                unsafe {
                    KillTimer(owner, UPDATE_DOWNLOAD_TIMER);
                }
                Err(error)
            }
        }
    }

    fn take_download_result(&self) -> Option<Result<PathBuf, String>> {
        let result = match self.update_download.borrow().as_ref()?.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => return None,
            Err(mpsc::TryRecvError::Disconnected) => Err("luồng tải cập nhật đã dừng".into()),
        };
        self.update_download.borrow_mut().take();
        self.update_in_flight.set(false);
        Some(result)
    }

    fn attach_keyboard(&self, owner: Handle) {
        if self.keyboard.borrow().is_some() {
            return;
        }
        let config = {
            let p = self.prefs.borrow();
            HookConfig {
                owner,
                method: p.method,
                switch_key: p.switch_key,
                modern: p.modern,
                spell_check: p.spell_check,
                free_marking: p.free_marking,
                macro_enabled: p.macro_enabled,
                macro_in_english: p.macro_in_english,
                quick_telex: p.quick_telex,
                smart_switch: p.smart_switch,
                enabled: p.enabled,
            }
        };
        let smart_map = system::load_smart_switch();
        if let Ok(hook) = Keyboard::attach(
            config,
            self.macros.borrow().clone(),
            self.keymap.borrow().clone(),
            smart_map,
            self.excluded.borrow().clone(),
        ) {
            self.keyboard.replace(Some(hook));
        }
    }

    fn sync_switch_hotkey(&self, _owner: Handle, key: SwitchKey) {
        if let Some(kb) = self.keyboard.borrow().as_ref() {
            kb.set_switch_key(key);
        }
    }

    fn set_enabled(&self, owner: Handle, enabled: bool, record_smart_switch: bool) {
        self.prefs.borrow_mut().enabled = enabled;
        if let Some(kb) = self.keyboard.borrow().as_ref()
            && let Some(updated_map) = kb.set_enabled(enabled, record_smart_switch)
        {
            let _ = system::save_smart_switch(&updated_map);
        }
        if let Some(tray) = self.tray.borrow().as_ref() {
            tray.update(enabled);
        }
        self.apply_window_icon(owner, enabled);
        unsafe {
            InvalidateRect(owner, ptr::null(), 1);
        }
        self.persist();
    }

    fn set_method(&self, method: Method) {
        let index = METHODS
            .iter()
            .position(|item| item.0 == method)
            .unwrap_or(0);
        send(self.method, CB_SETCURSEL, index, 0);
        self.keymap.borrow_mut().take();
        self.prefs.borrow_mut().keymap_file = None;
        if let Some(kb) = self.keyboard.borrow().as_ref() {
            kb.set_method(method);
        }
        self.prefs.borrow_mut().method = method;
        self.persist();
    }

    fn set_spell_check(&self, enabled: bool) {
        send(self.spell_check, BM_SETCHECK, usize::from(enabled), 0);
        if let Some(kb) = self.keyboard.borrow().as_ref() {
            kb.set_spell_check(enabled);
        }
        self.prefs.borrow_mut().spell_check = enabled;
        self.persist();
    }

    fn set_smart_switch(&self, enabled: bool) {
        send(self.smart_switch, BM_SETCHECK, usize::from(enabled), 0);
        if let Some(kb) = self.keyboard.borrow().as_ref() {
            kb.set_smart_switch(enabled);
        }
        self.prefs.borrow_mut().smart_switch = enabled;
        self.persist();
    }

    fn open_macros(&self, owner: Handle) {
        if self.modal_open.replace(true) {
            return;
        }
        let current = self.macros.borrow().clone();
        let path = self.prefs.borrow().macro_file.clone();
        if let Ok((updated, new_path)) = dialogs::open_macro_editor(owner, current, path) {
            if let Some(kb) = self.keyboard.borrow().as_ref() {
                kb.set_macros(updated.clone());
            }
            self.macros.replace(updated);
            self.prefs.borrow_mut().macro_file = new_path;
            self.persist();
        }
        self.modal_open.set(false);
    }

    fn open_excluded(&self, owner: Handle) {
        if self.modal_open.replace(true) {
            return;
        }
        let current = self.excluded.borrow().clone();
        let last_app = self
            .keyboard
            .borrow()
            .as_ref()
            .and_then(Keyboard::last_external_app);
        if let Ok(updated) = dialogs::open_exclusion_dialog(owner, current, last_app) {
            let _ = system::save_excluded_apps(&updated);
            if let Some(kb) = self.keyboard.borrow().as_ref() {
                kb.set_excluded(updated.clone());
            }
            self.excluded.replace(updated);
        }
        self.modal_open.set(false);
    }

    fn open_toolkit(&self, owner: Handle) {
        if self.modal_open.replace(true) {
            return;
        }
        let (src, mode) = {
            let p = self.prefs.borrow();
            (p.clipboard_source, p.clipboard_mode)
        };
        if let Ok((new_src, new_mode)) = dialogs::open_toolkit_dialog(owner, src, mode) {
            {
                let mut p = self.prefs.borrow_mut();
                p.clipboard_source = new_src;
                p.clipboard_mode = new_mode;
            }
            self.persist();
        }
        self.modal_open.set(false);
    }

    fn open_license(&self, owner: Handle) {
        if self.modal_open.replace(true) {
            return;
        }
        if let Err(error) = dialogs::open_license_dialog(owner) {
            let text = wide(&format!("Không thể mở giấy phép.\nChi tiết: {error}"));
            unsafe {
                MessageBoxW(owner, text.as_ptr(), wide("Giấy phép").as_ptr(), 0x10);
            }
        }
        self.modal_open.set(false);
    }

    fn quick_convert_clipboard(&self) {
        let (src, mode_val) = {
            let p = self.prefs.borrow();
            (p.clipboard_source, p.clipboard_mode)
        };
        let mode = match mode_val {
            1 => Mode::Rich,
            2 => Mode::Extract,
            _ => Mode::Plain,
        };
        let ok = Clipboard::new()
            .and_then(|cb| {
                let snap = cb.snapshot(mode, src)?;
                let prepared = snap.prepare(Options::default())?;
                cb.publish(&snap, &prepared)
            })
            .is_ok();
        if ok {
            unsafe {
                MessageBeep(0x40); // MB_ICONASTERISK, matching original UniKey Ctrl+Shift+F9
            }
        }
    }

    fn load_keymap(&self, owner: Handle) {
        if let Ok(Some(path)) = select_file(owner, "Chọn tệp keymap", false)
            && let Ok(text) = std::fs::read_to_string(&path)
            && let Ok(parsed) = unikey_core::parse_keymap(&text)
        {
            if let Some(kb) = self.keyboard.borrow().as_ref() {
                kb.set_keymap(self.prefs.borrow().method, Some(parsed.clone()));
            }
            self.keymap.replace(Some(parsed));
            self.prefs.borrow_mut().keymap_file = Some(path);
            self.persist();
        }
    }

    fn reset_defaults(&self, owner: Handle) {
        let defaults = Preferences::default();
        self.set_method(defaults.method);
        send(
            self.sw_ctrl_shift,
            BM_SETCHECK,
            usize::from(defaults.switch_key == SwitchKey::CtrlShift),
            0,
        );
        send(
            self.sw_alt_z,
            BM_SETCHECK,
            usize::from(defaults.switch_key == SwitchKey::AltZ),
            0,
        );
        self.prefs.borrow_mut().switch_key = defaults.switch_key;
        self.sync_switch_hotkey(owner, defaults.switch_key);

        send(self.modern, BM_SETCHECK, usize::from(defaults.modern), 0);
        send(
            self.free_marking,
            BM_SETCHECK,
            usize::from(defaults.free_marking),
            0,
        );
        send(
            self.quick_telex,
            BM_SETCHECK,
            usize::from(defaults.quick_telex),
            0,
        );
        send(
            self.macro_enabled,
            BM_SETCHECK,
            usize::from(defaults.macro_enabled),
            0,
        );
        send(
            self.macro_en,
            BM_SETCHECK,
            usize::from(defaults.macro_in_english),
            0,
        );
        if let Some(kb) = self.keyboard.borrow().as_ref() {
            kb.set_modern(defaults.modern);
            kb.set_free_marking(defaults.free_marking);
            kb.set_quick_telex(defaults.quick_telex);
            kb.set_macro_enabled(defaults.macro_enabled);
            kb.set_macro_in_english(defaults.macro_in_english);
        }
        {
            let mut p = self.prefs.borrow_mut();
            p.modern = defaults.modern;
            p.free_marking = defaults.free_marking;
            p.quick_telex = defaults.quick_telex;
            p.macro_enabled = defaults.macro_enabled;
            p.macro_in_english = defaults.macro_in_english;
            p.clipboard_source = None;
            p.clipboard_mode = 0;
        }
        self.set_spell_check(defaults.spell_check);
        self.set_smart_switch(defaults.smart_switch);
        self.set_enabled(owner, defaults.enabled, false);
    }

    fn persist(&self) {
        if let Some(store) = &self.store {
            let _ = store.save(&self.prefs.borrow());
        }
    }

    fn paint(&self, window: Handle) {
        let mut ps = PaintStruct {
            hdc: NULL,
            erase: 0,
            paint: Rect::default(),
            restore: 0,
            inc_update: 0,
            reserved: [0; 32],
        };
        let hdc = unsafe { BeginPaint(window, &mut ps) };
        if hdc.is_null() {
            return;
        }
        let theme = self.theme.borrow();
        let mut client = Rect::default();
        unsafe {
            GetClientRect(window, &mut client);
            FillRect(hdc, &client, theme.canvas.0);
        }
        let radius = self.scaled(8);
        let draw_card = |left: i32, top: i32, right: i32, bottom: i32| unsafe {
            let old_brush = SelectObject(hdc, theme.card.0);
            let old_pen = SelectObject(hdc, theme.border.0);
            RoundRect(
                hdc,
                self.scaled(left),
                self.scaled(top),
                self.scaled(right),
                self.scaled(bottom),
                radius,
                radius,
            );
            SelectObject(hdc, old_brush);
            SelectObject(hdc, old_pen);
        };
        // Card 1: Điều khiển
        draw_card(12, 12, 338, 120);
        // Card 2: Tùy chọn (only when expanded)
        if self.prefs.borrow().expanded {
            draw_card(12, 132, 444, 282);
        }

        // Clickable V / E mode pill inside Card 1 Row 1
        let enabled = self.prefs.borrow().enabled;
        let (bg, border, fg, label) = if enabled {
            (
                theme.vn_bg.0,
                theme.vn_border.0,
                theme.vn_text,
                "V   Tiếng Việt",
            )
        } else {
            (
                theme.en_bg.0,
                theme.en_border.0,
                theme.en_text,
                "E   Tiếng Anh",
            )
        };
        let mut pill = self.pill_rect();
        let pill_radius = self.scaled(6);
        let label_wide = wide(label);
        unsafe {
            let old_brush = SelectObject(hdc, bg);
            let old_pen = SelectObject(hdc, border);
            RoundRect(
                hdc,
                pill.left,
                pill.top,
                pill.right,
                pill.bottom,
                pill_radius,
                pill_radius,
            );
            SelectObject(hdc, old_brush);
            SelectObject(hdc, old_pen);

            let old_font = SelectObject(hdc, theme.badge_font.0);
            SetBkMode(hdc, 1); // TRANSPARENT
            SetTextColor(hdc, fg);
            DrawTextW(
                hdc,
                label_wide.as_ptr(),
                (label_wide.len() - 1) as i32,
                &mut pill,
                0x25, // DT_CENTER | DT_VCENTER | DT_SINGLELINE
            );
            SelectObject(hdc, old_font);
            EndPaint(window, &ps);
        }
    }

    fn ctl_color(&self, hdc: Handle, control: Handle) -> isize {
        let theme = self.theme.borrow();
        let id = unsafe { GetDlgCtrlID(control) } as usize;
        let on_canvas = matches!(
            id,
            BTN_CLOSE | BTN_QUIT | BTN_EXPAND | BTN_TOOLKIT | BTN_RESET | BTN_UPDATE | BTN_LICENSE
        );
        let (bg, brush) = if on_canvas {
            (theme.canvas_color, theme.canvas.0)
        } else {
            (theme.card_color, theme.card.0)
        };
        unsafe {
            SetBkMode(hdc, 2);
            SetBkColor(hdc, bg);
            SetTextColor(hdc, theme.text_color);
        }
        brush as isize
    }
}

unsafe extern "system" fn window_proc(window: Handle, msg: u32, wp: usize, lp: isize) -> isize {
    if msg == WM_DESTROY {
        unsafe {
            PostQuitMessage(0);
        }
    }
    unsafe { DefWindowProcW(window, msg, wp, lp) }
}

unsafe extern "system" fn panel_proc(
    window: Handle,
    msg: u32,
    wp: usize,
    lp: isize,
    id: usize,
    data: usize,
) -> isize {
    if msg == WM_NCDESTROY {
        unsafe {
            RemoveWindowSubclass(window, Some(panel_proc), id);
        }
        return unsafe { DefSubclassProc(window, msg, wp, lp) };
    }
    let panel = unsafe { &*(data as *const Panel) };
    if msg == WM_PAINT {
        panel.paint(window);
        return 0;
    }
    if msg == WM_SETTINGCHANGE {
        panel.refresh_theme(window);
        return 0;
    }
    if msg == WM_CTLCOLORSTATIC
        || msg == WM_CTLCOLORBTN
        || msg == WM_CTLCOLORLISTBOX
        || msg == WM_CTLCOLOREDIT
    {
        return panel.ctl_color(wp as Handle, lp as Handle);
    }
    if msg == WM_NOTIFY && lp != 0 {
        let nm = unsafe { &*(lp as *const NmHdr) };
        let on_canvas = matches!(
            nm.id_from,
            BTN_CLOSE | BTN_QUIT | BTN_EXPAND | BTN_TOOLKIT | BTN_RESET | BTN_UPDATE | BTN_LICENSE
        );
        let theme = panel.theme.borrow();
        let parent_bg = if on_canvas {
            theme.canvas_color
        } else {
            theme.card_color
        };
        if let Some(res) = draw_custom_button(lp, theme.dark, panel.dpi, parent_bg, theme.font.0) {
            return res;
        }
    }
    if msg == WM_LBUTTONDOWN {
        let x = i32::from(lp as i16);
        let y = i32::from((lp >> 16) as i16);
        let pill = panel.pill_rect();
        if x >= pill.left && x <= pill.right && y >= pill.top && y <= pill.bottom {
            let enabled = panel.prefs.borrow().enabled;
            panel.set_enabled(window, !enabled, false);
            return 0;
        }
    }
    if msg == WM_DESTROY {
        unsafe {
            KillTimer(window, TRAY_RETRY_TIMER);
            KillTimer(window, UPDATE_DOWNLOAD_TIMER);
        }
        panel.tray.borrow_mut().take();
        panel.keyboard.borrow_mut().take();
    }
    if msg == WM_TIMER && wp == UPDATE_DOWNLOAD_TIMER {
        // A nested settings dialog owns its own message loop; finish only after it closes.
        if panel.modal_open.get() {
            return 0;
        }
        if let Some(result) = panel.take_download_result() {
            unsafe {
                KillTimer(window, UPDATE_DOWNLOAD_TIMER);
            }
            match result {
                Ok(staged) => {
                    panel.pending_update.replace(Some(staged));
                    unsafe {
                        DestroyWindow(window);
                    }
                }
                Err(error) => {
                    let text = wide(&format!("Không thể tải bản cập nhật.\nChi tiết: {error}"));
                    unsafe {
                        MessageBoxW(
                            window,
                            text.as_ptr(),
                            wide("Cập nhật UniKey Rust").as_ptr(),
                            0x10,
                        );
                    }
                }
            }
        }
        return 0;
    }
    if msg == WM_TIMER && wp == TRAY_RETRY_TIMER {
        let added = panel
            .tray
            .borrow_mut()
            .as_mut()
            .is_some_and(|tray| tray.visible || tray.add(panel.prefs.borrow().enabled));
        if added {
            unsafe {
                KillTimer(window, TRAY_RETRY_TIMER);
            }
        }
        return 0;
    }
    if msg == WM_CLOSE && panel.modal_open.get() {
        return 0;
    }
    if msg == WM_CLOSE
        && panel
            .tray
            .borrow()
            .as_ref()
            .is_some_and(|tray| tray.visible)
    {
        unsafe {
            ShowWindow(window, 0);
        }
        return 0;
    }
    if msg == WM_UNIKEY_TOGGLE {
        let enabled = panel.prefs.borrow().enabled;
        panel.set_enabled(window, !enabled, true);
        return 0;
    }
    if msg == WM_UNIKEY_SMART_SWITCH {
        panel.set_enabled(window, wp != 0, false);
        return 0;
    }
    if msg == WM_UNIKEY_OPEN_PANEL {
        tray::show(window);
        return 0;
    }
    if msg == WM_UNIKEY_OPEN_TOOLKIT {
        panel.open_toolkit(window);
        return 0;
    }
    if msg == WM_UNIKEY_QUICK_CONVERT {
        panel.quick_convert_clipboard();
        return 0;
    }
    if msg == WM_UNIKEY_UPDATE_RESULT && lp != 0 {
        let result = unsafe { *Box::from_raw(lp as *mut Result<CheckResult, String>) };
        panel.handle_update_result(window, wp != 0, result);
        return 0;
    }
    if msg == tray::CALLBACK
        && panel
            .tray
            .borrow()
            .as_ref()
            .is_some_and(|tray| tray.visible)
    {
        let menu_state = {
            let prefs = panel.prefs.borrow();
            MenuState {
                enabled: prefs.enabled,
                method: prefs.method,
                spell_check: prefs.spell_check,
                smart_switch: prefs.smart_switch,
                elevated: panel.elevated,
            }
        };
        match Tray::command(window, lp, menu_state) {
            Some(tray::Command::Open) => tray::show(window),
            Some(tray::Command::OpenFromDoubleClick) => {
                panel.set_enabled(window, !menu_state.enabled, true);
                tray::show(window);
            }
            Some(tray::Command::OpenToolkit) => panel.open_toolkit(window),
            Some(tray::Command::OpenMacros) => panel.open_macros(window),
            Some(tray::Command::Toggle) => panel.set_enabled(window, !menu_state.enabled, true),
            Some(tray::Command::ToggleSpellCheck) => panel.set_spell_check(!menu_state.spell_check),
            Some(tray::Command::ToggleSmartSwitch) => {
                panel.set_smart_switch(!menu_state.smart_switch)
            }
            Some(tray::Command::SetMethod(method)) => panel.set_method(method),
            Some(tray::Command::ConvertClipboard) => panel.quick_convert_clipboard(),
            Some(tray::Command::CheckUpdate) => panel.start_update_check(window, false),
            Some(tray::Command::ElevateAdmin) => {
                panel.request_exit(window, true);
            }
            Some(tray::Command::Quit) => {
                panel.request_exit(window, false);
            }
            None => {}
        }
        return 0;
    }
    if panel
        .tray
        .borrow()
        .as_ref()
        .is_some_and(|tray| msg == tray.restart)
    {
        let restored = panel
            .tray
            .borrow_mut()
            .as_mut()
            .is_some_and(|tray| tray.add(panel.prefs.borrow().enabled));
        if restored {
            unsafe {
                KillTimer(window, TRAY_RETRY_TIMER);
            }
        } else {
            unsafe {
                SetTimer(window, TRAY_RETRY_TIMER, 1000, NULL);
            }
        }
        return 0;
    }
    if msg == WM_COMMAND {
        match (wp & 0xffff, (wp >> 16) & 0xffff) {
            (METHOD, 1) => {
                let index = send(panel.method, CB_GETCURSEL, 0, 0);
                if let Some(&(method, _)) = usize::try_from(index).ok().and_then(|i| METHODS.get(i))
                {
                    panel.set_method(method);
                }
                return 0;
            }
            (SW_CTRL_SHIFT, 0) => {
                panel.prefs.borrow_mut().switch_key = SwitchKey::CtrlShift;
                panel.sync_switch_hotkey(window, SwitchKey::CtrlShift);
                panel.persist();
                return 0;
            }
            (SW_ALT_Z, 0) => {
                panel.prefs.borrow_mut().switch_key = SwitchKey::AltZ;
                panel.sync_switch_hotkey(window, SwitchKey::AltZ);
                panel.persist();
                return 0;
            }
            (BTN_CLOSE | 2, 0) => {
                send(window, WM_CLOSE, 0, 0);
                return 0;
            }
            (BTN_QUIT, 0) => {
                panel.request_exit(window, false);
                return 0;
            }
            (BTN_EXPAND, 0) => {
                let next = !panel.prefs.borrow().expanded;
                panel.prefs.borrow_mut().expanded = next;
                let _ = panel.apply_window_size(window, next);
                panel.persist();
                return 0;
            }
            (MODERN, 0) => {
                let modern = send(panel.modern, BM_GETCHECK, 0, 0) == 1;
                if let Some(kb) = panel.keyboard.borrow().as_ref() {
                    kb.set_modern(modern);
                }
                panel.prefs.borrow_mut().modern = modern;
                panel.persist();
                return 0;
            }
            (SPELL_CHECK, 0) => {
                panel.set_spell_check(send(panel.spell_check, BM_GETCHECK, 0, 0) == 1);
                return 0;
            }
            (FREE_MARKING, 0) => {
                let val = send(panel.free_marking, BM_GETCHECK, 0, 0) == 1;
                if let Some(kb) = panel.keyboard.borrow().as_ref() {
                    kb.set_free_marking(val);
                }
                panel.prefs.borrow_mut().free_marking = val;
                panel.persist();
                return 0;
            }
            (QUICK_TELEX, 0) => {
                let val = send(panel.quick_telex, BM_GETCHECK, 0, 0) == 1;
                if let Some(kb) = panel.keyboard.borrow().as_ref() {
                    kb.set_quick_telex(val);
                }
                panel.prefs.borrow_mut().quick_telex = val;
                panel.persist();
                return 0;
            }
            (SMART_SWITCH, 0) => {
                panel.set_smart_switch(send(panel.smart_switch, BM_GETCHECK, 0, 0) == 1);
                return 0;
            }
            (MACRO_ENABLED, 0) => {
                let val = send(panel.macro_enabled, BM_GETCHECK, 0, 0) == 1;
                if let Some(kb) = panel.keyboard.borrow().as_ref() {
                    kb.set_macro_enabled(val);
                }
                panel.prefs.borrow_mut().macro_enabled = val;
                panel.persist();
                return 0;
            }
            (MACRO_EN, 0) => {
                let val = send(panel.macro_en, BM_GETCHECK, 0, 0) == 1;
                if let Some(kb) = panel.keyboard.borrow().as_ref() {
                    kb.set_macro_in_english(val);
                }
                panel.prefs.borrow_mut().macro_in_english = val;
                panel.persist();
                return 0;
            }
            (STARTUP, 0) => {
                let desired = send(panel.startup, BM_GETCHECK, 0, 0) == 1;
                if crate::startup::set(desired).is_err() {
                    let previous = crate::startup::enabled().unwrap_or(!desired);
                    send(panel.startup, BM_SETCHECK, usize::from(previous), 0);
                }
                return 0;
            }
            (BTN_MACROS, 0) => {
                panel.open_macros(window);
                return 0;
            }
            (BTN_EXCLUDED, 0) => {
                panel.open_excluded(window);
                return 0;
            }
            (BTN_KEYMAP, 0) => {
                panel.load_keymap(window);
                return 0;
            }
            (BTN_ADMIN, 0) => {
                if !panel.elevated {
                    panel.request_exit(window, true);
                }
                return 0;
            }
            (BTN_TOOLKIT, 0) => {
                panel.open_toolkit(window);
                return 0;
            }
            (BTN_LICENSE, 0) => {
                panel.open_license(window);
                return 0;
            }
            (BTN_RESET, 0) => {
                panel.reset_defaults(window);
                return 0;
            }
            (BTN_UPDATE, 0) => {
                panel.start_update_check(window, false);
                return 0;
            }
            _ => {}
        }
    }
    unsafe { DefSubclassProc(window, msg, wp, lp) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn update_download_runs_off_the_window_thread() {
        let window_thread = std::thread::current().id();
        let (sender, receiver) = mpsc::channel();
        let result = spawn_update_download(move || {
            sender.send(std::thread::current().id()).unwrap();
            Err(io::Error::other("controlled download failure"))
        })
        .unwrap();
        assert_ne!(
            receiver.recv_timeout(Duration::from_secs(2)).unwrap(),
            window_thread
        );
        assert_eq!(
            result
                .recv_timeout(Duration::from_secs(2))
                .unwrap()
                .unwrap_err(),
            "controlled download failure"
        );
    }

    #[test]
    fn window_keeps_handling_commands_during_download_and_recovers_from_failure() {
        let app = App::new(None).unwrap();
        let panel = &app.panel;
        let (release, wait) = mpsc::channel();
        panel
            .begin_update_download(app.window.0, move || {
                wait.recv_timeout(Duration::from_secs(5)).unwrap();
                Err(io::Error::other("test network failure"))
            })
            .unwrap();
        assert!(panel.update_in_flight.get());
        let enabled = panel.prefs.borrow().enabled;
        send(app.window.0, WM_UNIKEY_TOGGLE, 0, 0);
        assert_eq!(panel.prefs.borrow().enabled, !enabled);
        assert!(panel.take_download_result().is_none());
        release.send(()).unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        let result = loop {
            if let Some(result) = panel.take_download_result() {
                break result;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "download never finished"
            );
            std::thread::yield_now();
        };
        assert_eq!(result.unwrap_err(), "test network failure");
        assert!(!panel.update_in_flight.get());
        assert!(panel.update_download.borrow().is_none());
        assert!(panel.pending_update.borrow().is_none());
        send(app.window.0, WM_UNIKEY_TOGGLE, 0, 0);
        assert_eq!(panel.prefs.borrow().enabled, enabled);
    }

    #[test]
    fn completed_download_waits_for_modal_dialog_before_restarting() {
        let app = App::new(None).unwrap();
        let panel = &app.panel;
        let (sender, receiver) = mpsc::channel();
        let staged = PathBuf::from(r"C:\test\unikey-rust.exe.new");
        panel.update_download.replace(Some(receiver));
        panel.update_in_flight.set(true);
        sender.send(Ok(staged.clone())).unwrap();
        panel.modal_open.set(true);
        send(app.window.0, WM_TIMER, UPDATE_DOWNLOAD_TIMER, 0);
        assert!(panel.pending_update.borrow().is_none());
        assert!(panel.update_in_flight.get());
        panel.modal_open.set(false);
        send(app.window.0, WM_TIMER, UPDATE_DOWNLOAD_TIMER, 0);
        assert_eq!(*panel.pending_update.borrow(), Some(staged));
        assert!(!panel.update_in_flight.get());
    }

    #[test]
    fn quit_and_elevation_do_not_interrupt_a_modal_editor() {
        let app = App::new(None).unwrap();
        app.panel.modal_open.set(true);
        assert!(!app.panel.request_exit(app.window.0, false));
        assert!(!app.panel.request_exit(app.window.0, true));
        assert!(!app.panel.relaunch_admin.get());
        // The native window still processes commands after both exit attempts.
        let enabled = app.panel.prefs.borrow().enabled;
        send(app.window.0, WM_UNIKEY_TOGGLE, 0, 0);
        assert_eq!(app.panel.prefs.borrow().enabled, !enabled);
    }

    #[test]
    fn classic_unikey_panel_handles_expand_switch_keys_options_and_reset() {
        let app = App::new(None).unwrap();
        let panel = &app.panel;

        assert!(!panel.prefs.borrow().expanded);
        send(app.window.0, WM_COMMAND, BTN_EXPAND, 0);
        assert!(panel.prefs.borrow().expanded);

        send(panel.method, CB_SETCURSEL, 2, 0);
        send(
            app.window.0,
            WM_COMMAND,
            METHOD | (1 << 16),
            panel.method as isize,
        );
        assert_eq!(panel.prefs.borrow().method, Method::Vni);

        send(app.window.0, WM_COMMAND, SW_ALT_Z, 0);
        assert_eq!(panel.prefs.borrow().switch_key, SwitchKey::AltZ);

        send(app.window.0, WM_UNIKEY_TOGGLE, 0, 0);
        assert!(!panel.prefs.borrow().enabled);
        send(app.window.0, WM_UNIKEY_SMART_SWITCH, 1, 0);
        assert!(panel.prefs.borrow().enabled);

        send(panel.quick_telex, BM_SETCHECK, 1, 0);
        send(app.window.0, WM_COMMAND, QUICK_TELEX, 0);
        assert!(panel.prefs.borrow().quick_telex);

        send(panel.smart_switch, BM_SETCHECK, 0, 0);
        send(app.window.0, WM_COMMAND, SMART_SWITCH, 0);
        assert!(!panel.prefs.borrow().smart_switch);

        send(app.window.0, WM_COMMAND, BTN_RESET, 0);
        assert_eq!(panel.prefs.borrow().method, Method::Telex);
        assert_eq!(panel.prefs.borrow().switch_key, SwitchKey::CtrlShift);
        assert!(!panel.prefs.borrow().quick_telex);
        assert!(panel.prefs.borrow().smart_switch);
    }

    #[test]
    fn single_instance_mutex_blocks_second_acquire_until_dropped() {
        let name = format!(r"Local\UniKeyRustSingleInstanceTest-{}", std::process::id());
        let first = SingleInstance::acquire(&name).unwrap();
        assert!(first.is_some());
        assert!(SingleInstance::acquire(&name).unwrap().is_none());
        drop(first);
        assert!(SingleInstance::acquire(&name).unwrap().is_some());
    }
}
