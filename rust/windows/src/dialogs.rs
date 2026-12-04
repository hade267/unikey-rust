//! Native Win32 modal dialogs for UniKey Rust:
//! 1. Built-in Macro Editor (`Bảng gõ tắt`) with `%date%`/`%time%` support
//! 2. App Exclusion List (`Loại trừ ứng dụng`)
//! 3. Classic UniKey Toolkit (`Công cụ` / `Ctrl+Shift+F6`) with case & tone tools

use crate::{system, win32::*};
use std::{
    cell::{Cell, RefCell},
    collections::BTreeSet,
    io,
    path::{Path, PathBuf},
    ptr,
};
use unikey_clipboard::windows::{Clipboard, Mode};
use unikey_config::MacroTable;
use unikey_encoding::{Charset, LetterCase, Options};

#[link(name = "user32")]
unsafe extern "system" {
    fn SetFocus(window: Handle) -> Handle;
}

const DLG_STYLE: u32 = 0x10c8_0000; // WS_VISIBLE | WS_CAPTION | WS_SYSMENU
const DLG_EX_STYLE: u32 = 0x0001_0001; // WS_EX_CONTROLPARENT | WS_EX_DLGMODALFRAME
const SUBCLASS_ID: usize = 99;

struct Palette {
    dark: bool,
    dpi: u32,
    canvas_color: u32,
    input_color: u32,
    text_color: u32,
    canvas: Brush,
    input: Brush,
    font: Font,
}

impl Palette {
    fn new(dpi: u32, dark: bool) -> io::Result<Self> {
        let (canvas_color, input_color, text_color) = if dark {
            (rgb(30, 30, 34), rgb(43, 43, 48), rgb(243, 244, 246))
        } else {
            (rgb(244, 246, 249), rgb(255, 255, 255), rgb(15, 23, 42))
        };
        Ok(Self {
            dark,
            dpi,
            canvas_color,
            input_color,
            text_color,
            canvas: Brush::solid(canvas_color)?,
            input: Brush::solid(input_color)?,
            font: Font::new(14 * dpi as i32 / 96, 400)?,
        })
    }

    fn custom_draw(&self, lp: isize) -> Option<isize> {
        draw_custom_button(lp, self.dark, self.dpi, self.canvas_color, self.font.0)
    }

    fn ctl_color(&self, msg: u32, hdc: Handle) -> isize {
        let (bg, brush) = if msg == WM_CTLCOLOREDIT || msg == WM_CTLCOLORLISTBOX {
            (self.input_color, self.input.0)
        } else {
            (self.canvas_color, self.canvas.0)
        };
        unsafe {
            SetBkMode(hdc, 2);
            SetBkColor(hdc, bg);
            SetTextColor(hdc, self.text_color);
        }
        brush as isize
    }
}

struct ModalHost {
    window: Window,
    owner: Handle,
    dpi: u32,
    instance: Handle,
}

impl ModalHost {
    fn open(owner: Handle, class_name: &str, title: &str, w: i32, h: i32) -> io::Result<Self> {
        let instance = unsafe { GetModuleHandleW(ptr::null()) };
        let class = wide(class_name);
        let default_cursor = 32512_usize as *const u16;
        let wc = WindowClass {
            style: 0,
            procedure: Some(modal_base_proc),
            class_extra: 0,
            window_extra: 0,
            instance,
            icon: NULL,
            cursor: unsafe { LoadCursorW(NULL, default_cursor) },
            background: NULL,
            menu: ptr::null(),
            name: class.as_ptr(),
        };
        if unsafe { RegisterClassW(&wc) } == 0 {
            let err = io::Error::last_os_error();
            if err.raw_os_error() != Some(1410) {
                return Err(err);
            }
        }
        let title_w = wide(title);
        let hwnd = unsafe {
            CreateWindowExW(
                DLG_EX_STYLE,
                class.as_ptr(),
                title_w.as_ptr(),
                DLG_STYLE & !WS_VISIBLE,
                i32::MIN,
                i32::MIN,
                w,
                h,
                owner,
                NULL,
                instance,
                ptr::null(),
            )
        };
        if hwnd.is_null() {
            return Err(io::Error::last_os_error());
        }
        let window = Window(hwnd);
        let dark = system::is_dark_mode();
        apply_modern_window_chrome(window.0, dark);
        let dpi = unsafe { GetDpiForWindow(window.0) }.max(96);
        let s = |v: i32| v * dpi as i32 / 96;
        let mut outer = Rect {
            left: 0,
            top: 0,
            right: s(w),
            bottom: s(h),
        };
        unsafe {
            AdjustWindowRectExForDpi(&mut outer, DLG_STYLE, 0, DLG_EX_STYLE, dpi);
            SetWindowPos(
                window.0,
                NULL,
                0,
                0,
                outer.right - outer.left,
                outer.bottom - outer.top,
                0x16,
            );
            if !owner.is_null() {
                EnableWindow(owner, 0);
            }
        }
        Ok(Self {
            window,
            owner,
            dpi,
            instance,
        })
    }

    fn s(&self, v: i32) -> i32 {
        v * self.dpi as i32 / 96
    }

    fn ctrl(
        &self,
        class: &str,
        label: &str,
        id: usize,
        style: u32,
        bounds: [i32; 4],
        font: &Font,
    ) -> io::Result<Handle> {
        let class_name = class;
        let class = wide(class);
        let label = wide(label);
        let [x, y, w, h] = bounds.map(|n| self.s(n));
        let child = unsafe {
            CreateWindowExW(
                0,
                class.as_ptr(),
                label.as_ptr(),
                WS_CHILD | WS_VISIBLE | style,
                x,
                y,
                w,
                h,
                self.window.0,
                id as Handle,
                self.instance,
                ptr::null(),
            )
        };
        if child.is_null() {
            return Err(io::Error::last_os_error());
        }
        send(child, WM_SETFONT, font.0 as usize, 1);
        let dark = system::is_dark_mode();
        if class_name.eq_ignore_ascii_case("COMBOBOX") {
            apply_control_theme(child, dark, true);
        } else if class_name.eq_ignore_ascii_case("LISTBOX")
            || class_name.eq_ignore_ascii_case("EDIT")
        {
            apply_control_theme(child, dark, false);
        }
        Ok(child)
    }

    fn run_modal(&self, closed: &Cell<bool>) {
        unsafe {
            ShowWindow(self.window.0, 5);
        }
        let mut msg = Message::default();
        while !closed.get() {
            let ret = unsafe { GetMessageW(&mut msg, NULL, 0, 0) };
            if ret <= 0 {
                if ret == 0 {
                    unsafe {
                        PostQuitMessage(0);
                    }
                }
                break;
            }
            unsafe {
                if IsDialogMessageW(self.window.0, &mut msg) == 0 {
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
        }
        unsafe {
            if !self.owner.is_null() {
                EnableWindow(self.owner, 1);
            }
        }
    }
}

unsafe extern "system" fn modal_base_proc(hwnd: Handle, msg: u32, wp: usize, lp: isize) -> isize {
    unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
}

// ============================================================================
// 1. Built-in Macro Editor (`Bảng gõ tắt`)
// ============================================================================

struct MacroDlg {
    palette: Palette,
    table: RefCell<MacroTable>,
    keys: RefCell<Vec<String>>,
    path: RefCell<Option<PathBuf>>,
    edit_key: Handle,
    edit_val: Handle,
    list: Handle,
    closed: Cell<bool>,
}

fn persist_macro_table(table: &MacroTable, path: &Path) -> io::Result<()> {
    if let Some(parent) = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        std::fs::create_dir_all(parent)?;
    }
    table.write(std::io::BufWriter::new(std::fs::File::create(path)?))
}

fn show_macro_save_error(owner: Handle, error: &io::Error) {
    let text = wide(&format!("Không thể lưu bảng gõ tắt.\nChi tiết: {error}"));
    unsafe {
        MessageBoxW(owner, text.as_ptr(), wide("Bảng gõ tắt").as_ptr(), 0x10);
    }
}

impl MacroDlg {
    fn save(&self, destination: Option<PathBuf>) -> io::Result<()> {
        let path = destination.or_else(|| self.path.borrow().clone());
        let table = self.table.borrow();
        if path.is_none() && table.is_empty() {
            return Ok(());
        }
        let path = match path {
            Some(path) => path,
            None => system::default_macro_path()?,
        };
        persist_macro_table(&table, &path)?;
        self.path.replace(Some(path));
        Ok(())
    }

    fn try_close(&self, owner: Handle) {
        match self.save(None) {
            Ok(()) => self.closed.set(true),
            Err(error) => show_macro_save_error(owner, &error),
        }
    }

    fn refresh_list(&self) {
        send(self.list, LB_RESETCONTENT, 0, 0);
        let table = self.table.borrow();
        let mut keys = self.keys.borrow_mut();
        keys.clear();
        for (k, v) in table.iter() {
            keys.push(k.to_owned());
            let row = wide(&format!("{k}  ->  {v}"));
            send(self.list, LB_ADDSTRING, 0, row.as_ptr() as isize);
        }
    }
}

pub(crate) fn open_macro_editor(
    owner: Handle,
    initial: MacroTable,
    current_path: Option<PathBuf>,
) -> io::Result<(MacroTable, Option<PathBuf>)> {
    let host = ModalHost::open(owner, "UniKeyRust.MacroDlg", "Bảng gõ tắt", 440, 296)?;
    let palette = Palette::new(host.dpi, system::is_dark_mode())?;

    host.ctrl("STATIC", "Thay thế", 0, 0, [14, 12, 76, 18], &palette.font)?;
    host.ctrl(
        "STATIC",
        "Bởi (%date%, %time%)",
        0,
        0,
        [106, 12, 220, 18],
        &palette.font,
    )?;
    let edit_key = host.ctrl(
        "EDIT",
        "",
        201,
        WS_TABSTOP | WS_BORDER | 0x0080,
        [14, 32, 84, 24],
        &palette.font,
    )?;
    let edit_val = host.ctrl(
        "EDIT",
        "",
        202,
        WS_TABSTOP | WS_BORDER | 0x0080,
        [106, 32, 224, 24],
        &palette.font,
    )?;
    let list = host.ctrl(
        "LISTBOX",
        "",
        203,
        WS_TABSTOP | WS_BORDER | WS_VSCROLL | 0x0001, // LBS_NOTIFY
        [14, 64, 316, 218],
        &palette.font,
    )?;

    host.ctrl(
        "BUTTON",
        "Thêm / Sửa",
        210,
        WS_TABSTOP | 1,
        [338, 32, 88, 26],
        &palette.font,
    )?;
    host.ctrl(
        "BUTTON",
        "Xóa",
        211,
        WS_TABSTOP,
        [338, 66, 88, 26],
        &palette.font,
    )?;
    host.ctrl(
        "BUTTON",
        "Nạp tệp…",
        212,
        WS_TABSTOP,
        [338, 120, 88, 26],
        &palette.font,
    )?;
    host.ctrl(
        "BUTTON",
        "Lưu tệp…",
        213,
        WS_TABSTOP,
        [338, 154, 88, 26],
        &palette.font,
    )?;
    host.ctrl(
        "BUTTON",
        "Đóng",
        214,
        WS_TABSTOP,
        [338, 254, 88, 26],
        &palette.font,
    )?;

    let dlg = Box::new(MacroDlg {
        palette,
        table: RefCell::new(initial),
        keys: RefCell::new(Vec::new()),
        path: RefCell::new(current_path),
        edit_key,
        edit_val,
        list,
        closed: Cell::new(false),
    });
    dlg.refresh_list();

    let ptr_data = ptr::from_ref(dlg.as_ref()) as usize;
    unsafe {
        SetWindowSubclass(host.window.0, Some(macro_proc), SUBCLASS_ID, ptr_data);
    }
    host.run_modal(&dlg.closed);
    unsafe {
        RemoveWindowSubclass(host.window.0, Some(macro_proc), SUBCLASS_ID);
    }

    Ok((dlg.table.into_inner(), dlg.path.into_inner()))
}

unsafe extern "system" fn macro_proc(
    hwnd: Handle,
    msg: u32,
    wp: usize,
    lp: isize,
    id: usize,
    data: usize,
) -> isize {
    if msg == WM_NCDESTROY {
        unsafe {
            RemoveWindowSubclass(hwnd, Some(macro_proc), id);
        }
        return unsafe { DefSubclassProc(hwnd, msg, wp, lp) };
    }
    let dlg = unsafe { &*(data as *const MacroDlg) };
    if msg == WM_PAINT {
        let mut ps = PaintStruct {
            hdc: NULL,
            erase: 0,
            paint: Rect::default(),
            restore: 0,
            inc_update: 0,
            reserved: [0; 32],
        };
        let hdc = unsafe { BeginPaint(hwnd, &mut ps) };
        if !hdc.is_null() {
            let mut client = Rect::default();
            unsafe {
                GetClientRect(hwnd, &mut client);
                FillRect(hdc, &client, dlg.palette.canvas.0);
                EndPaint(hwnd, &ps);
            }
        }
        return 0;
    }
    if matches!(
        msg,
        WM_CTLCOLORSTATIC | WM_CTLCOLORBTN | WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX
    ) {
        return dlg.palette.ctl_color(msg, wp as Handle);
    }
    if msg == WM_NOTIFY
        && let Some(res) = dlg.palette.custom_draw(lp)
    {
        return res;
    }
    if msg == WM_CLOSE {
        dlg.try_close(hwnd);
        return 0;
    }
    if msg == WM_COMMAND {
        match (wp & 0xffff, (wp >> 16) & 0xffff) {
            (203, 1) => {
                // LBN_SELCHANGE
                let idx = send(dlg.list, LB_GETCURSEL, 0, 0);
                if let Some(k) = usize::try_from(idx)
                    .ok()
                    .and_then(|i| dlg.keys.borrow().get(i).cloned())
                {
                    set_text(dlg.edit_key, &k);
                    if let Some(v) = dlg.table.borrow().get(&k) {
                        set_text(dlg.edit_val, v);
                    }
                }
                return 0;
            }
            (210, 0) => {
                let k = get_text(dlg.edit_key).trim().to_owned();
                let v = get_text(dlg.edit_val).trim().to_owned();
                if dlg.table.borrow_mut().insert(k, v).is_ok() {
                    set_text(dlg.edit_key, "");
                    set_text(dlg.edit_val, "");
                    dlg.refresh_list();
                }
                return 0;
            }
            (211, 0) => {
                let idx = send(dlg.list, LB_GETCURSEL, 0, 0);
                let key = usize::try_from(idx)
                    .ok()
                    .and_then(|i| dlg.keys.borrow().get(i).cloned())
                    .or_else(|| {
                        let t = get_text(dlg.edit_key).trim().to_owned();
                        (!t.is_empty()).then_some(t)
                    });
                if let Some(k) = key
                    && dlg.table.borrow_mut().remove(&k)
                {
                    set_text(dlg.edit_key, "");
                    set_text(dlg.edit_val, "");
                    dlg.refresh_list();
                }
                return 0;
            }
            (212, 0) => {
                if let Ok(Some(p)) = select_file(hwnd, "Nạp tệp gõ tắt", false)
                    && let Ok(file) = std::fs::File::open(&p)
                    && let Ok(loaded) = MacroTable::read(std::io::BufReader::new(file))
                {
                    dlg.table.replace(loaded);
                    dlg.path.replace(Some(p));
                    dlg.refresh_list();
                }
                return 0;
            }
            (213, 0) => {
                if let Ok(Some(p)) = select_file(hwnd, "Lưu tệp gõ tắt", true)
                    && let Err(error) = dlg.save(Some(p))
                {
                    show_macro_save_error(hwnd, &error);
                }
                return 0;
            }
            (214, 0) | (2, 0) => {
                dlg.try_close(hwnd);
                return 0;
            }
            _ => {}
        }
    }
    unsafe { DefSubclassProc(hwnd, msg, wp, lp) }
}

// ============================================================================
// 2. App Exclusion Dialog (`Loại trừ ứng dụng`)
// ============================================================================

struct ExclDlg {
    palette: Palette,
    apps: RefCell<BTreeSet<String>>,
    items: RefCell<Vec<String>>,
    edit: Handle,
    list: Handle,
    closed: Cell<bool>,
}

impl ExclDlg {
    fn refresh(&self) {
        send(self.list, LB_RESETCONTENT, 0, 0);
        let mut items = self.items.borrow_mut();
        items.clear();
        for exe in self.apps.borrow().iter() {
            items.push(exe.clone());
            let w = wide(exe);
            send(self.list, LB_ADDSTRING, 0, w.as_ptr() as isize);
        }
    }
}

pub(crate) fn open_exclusion_dialog(
    owner: Handle,
    initial: BTreeSet<String>,
    suggested: Option<String>,
) -> io::Result<BTreeSet<String>> {
    let host = ModalHost::open(owner, "UniKeyRust.ExclDlg", "Loại trừ ứng dụng", 360, 246)?;
    let palette = Palette::new(host.dpi, system::is_dark_mode())?;

    host.ctrl(
        "STATIC",
        "Tên tiến trình (.exe)",
        0,
        0,
        [14, 12, 220, 18],
        &palette.font,
    )?;
    let edit = host.ctrl(
        "EDIT",
        suggested.as_deref().unwrap_or(""),
        301,
        WS_TABSTOP | WS_BORDER | 0x0080,
        [14, 32, 234, 24],
        &palette.font,
    )?;
    let list = host.ctrl(
        "LISTBOX",
        "",
        302,
        WS_TABSTOP | WS_BORDER | WS_VSCROLL | 0x0001,
        [14, 64, 234, 168],
        &palette.font,
    )?;
    host.ctrl(
        "BUTTON",
        "Thêm",
        310,
        WS_TABSTOP | 1,
        [258, 32, 88, 26],
        &palette.font,
    )?;
    host.ctrl(
        "BUTTON",
        "Xóa",
        311,
        WS_TABSTOP,
        [258, 66, 88, 26],
        &palette.font,
    )?;
    host.ctrl(
        "BUTTON",
        "Đóng",
        312,
        WS_TABSTOP,
        [258, 206, 88, 26],
        &palette.font,
    )?;

    let dlg = Box::new(ExclDlg {
        palette,
        apps: RefCell::new(initial),
        items: RefCell::new(Vec::new()),
        edit,
        list,
        closed: Cell::new(false),
    });
    dlg.refresh();

    let ptr_data = ptr::from_ref(dlg.as_ref()) as usize;
    unsafe {
        SetWindowSubclass(host.window.0, Some(excl_proc), SUBCLASS_ID, ptr_data);
    }
    host.run_modal(&dlg.closed);
    unsafe {
        RemoveWindowSubclass(host.window.0, Some(excl_proc), SUBCLASS_ID);
    }
    Ok(dlg.apps.into_inner())
}

unsafe extern "system" fn excl_proc(
    hwnd: Handle,
    msg: u32,
    wp: usize,
    lp: isize,
    id: usize,
    data: usize,
) -> isize {
    if msg == WM_NCDESTROY {
        unsafe {
            RemoveWindowSubclass(hwnd, Some(excl_proc), id);
        }
        return unsafe { DefSubclassProc(hwnd, msg, wp, lp) };
    }
    let dlg = unsafe { &*(data as *const ExclDlg) };
    if msg == WM_PAINT {
        let mut ps = PaintStruct {
            hdc: NULL,
            erase: 0,
            paint: Rect::default(),
            restore: 0,
            inc_update: 0,
            reserved: [0; 32],
        };
        let hdc = unsafe { BeginPaint(hwnd, &mut ps) };
        if !hdc.is_null() {
            let mut client = Rect::default();
            unsafe {
                GetClientRect(hwnd, &mut client);
                FillRect(hdc, &client, dlg.palette.canvas.0);
                EndPaint(hwnd, &ps);
            }
        }
        return 0;
    }
    if matches!(
        msg,
        WM_CTLCOLORSTATIC | WM_CTLCOLORBTN | WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX
    ) {
        return dlg.palette.ctl_color(msg, wp as Handle);
    }
    if msg == WM_NOTIFY
        && let Some(res) = dlg.palette.custom_draw(lp)
    {
        return res;
    }
    if msg == WM_CLOSE {
        dlg.closed.set(true);
        return 0;
    }
    if msg == WM_COMMAND {
        match (wp & 0xffff, (wp >> 16) & 0xffff) {
            (310, 0) => {
                let exe = get_text(dlg.edit).trim().to_ascii_lowercase();
                if !exe.is_empty() {
                    dlg.apps.borrow_mut().insert(exe);
                    set_text(dlg.edit, "");
                    dlg.refresh();
                }
                return 0;
            }
            (311, 0) => {
                let idx = send(dlg.list, LB_GETCURSEL, 0, 0);
                if let Some(exe) = usize::try_from(idx)
                    .ok()
                    .and_then(|i| dlg.items.borrow().get(i).cloned())
                {
                    dlg.apps.borrow_mut().remove(&exe);
                    dlg.refresh();
                }
                return 0;
            }
            (312, 0) | (2, 0) => {
                dlg.closed.set(true);
                return 0;
            }
            _ => {}
        }
    }
    unsafe { DefSubclassProc(hwnd, msg, wp, lp) }
}

// ============================================================================
// 3. Classic UniKey Toolkit (`Công cụ` / `Ctrl+Shift+F6`)
// ============================================================================

struct ToolkitDlg {
    palette: Palette,
    source: Handle,
    mode: Handle,
    upper: Handle,
    lower: Handle,
    strip: Handle,
    status: Handle,
    selected_source: RefCell<Option<Charset>>,
    selected_mode: Cell<u8>,
    closed: Cell<bool>,
}

pub(crate) fn open_toolkit_dialog(
    owner: Handle,
    source_charset: Option<Charset>,
    content_mode: u8,
) -> io::Result<(Option<Charset>, u8)> {
    let host = ModalHost::open(owner, "UniKeyRust.ToolkitDlg", "UniKey Toolkit", 412, 200)?;
    let palette = Palette::new(host.dpi, system::is_dark_mode())?;

    host.ctrl(
        "STATIC",
        "Bảng mã nguồn",
        0,
        0,
        [14, 14, 120, 18],
        &palette.font,
    )?;
    let source = host.ctrl(
        "COMBOBOX",
        "",
        401,
        WS_TABSTOP | 0x0020_0003,
        [14, 34, 194, 220],
        &palette.font,
    )?;
    let auto = wide("Tự nhận");
    send(source, CB_ADDSTRING, 0, auto.as_ptr() as isize);
    for (name, _) in Charset::NAMES {
        let w = wide(name);
        send(source, CB_ADDSTRING, 0, w.as_ptr() as isize);
    }
    let src_idx = source_charset
        .and_then(|c| Charset::NAMES.iter().position(|e| e.1 == c))
        .map_or(0, |i| i + 1);
    send(source, CB_SETCURSEL, src_idx, 0);

    host.ctrl(
        "STATIC",
        "Chế độ clipboard",
        0,
        0,
        [14, 68, 120, 18],
        &palette.font,
    )?;
    let mode = host.ctrl(
        "COMBOBOX",
        "",
        402,
        WS_TABSTOP | 0x0020_0003,
        [14, 88, 194, 120],
        &palette.font,
    )?;
    for label in ["Văn bản", "Giữ RTF", "Trích văn bản RTF"] {
        let w = wide(label);
        send(mode, CB_ADDSTRING, 0, w.as_ptr() as isize);
    }
    send(mode, CB_SETCURSEL, usize::from(content_mode.min(2)), 0);

    let upper = host.ctrl(
        "BUTTON",
        "Sang chữ HOA",
        403,
        WS_TABSTOP | 3,
        [226, 34, 170, 22],
        &palette.font,
    )?;
    let lower = host.ctrl(
        "BUTTON",
        "Sang chữ thường",
        404,
        WS_TABSTOP | 3,
        [226, 62, 170, 22],
        &palette.font,
    )?;
    let strip = host.ctrl(
        "BUTTON",
        "Loại bỏ dấu",
        405,
        WS_TABSTOP | 3,
        [226, 90, 170, 22],
        &palette.font,
    )?;

    let status = host.ctrl("STATIC", "", 0, 0, [14, 126, 382, 20], &palette.font)?;
    host.ctrl(
        "BUTTON",
        "Chuyển mã",
        410,
        WS_TABSTOP | 1,
        [14, 156, 110, 28],
        &palette.font,
    )?;
    host.ctrl(
        "BUTTON",
        "Đóng",
        411,
        WS_TABSTOP,
        [288, 156, 110, 28],
        &palette.font,
    )?;

    let dlg = Box::new(ToolkitDlg {
        palette,
        source,
        mode,
        upper,
        lower,
        strip,
        status,
        selected_source: RefCell::new(source_charset),
        selected_mode: Cell::new(content_mode),
        closed: Cell::new(false),
    });

    let ptr_data = ptr::from_ref(dlg.as_ref()) as usize;
    unsafe {
        SetWindowSubclass(host.window.0, Some(toolkit_proc), SUBCLASS_ID, ptr_data);
    }
    host.run_modal(&dlg.closed);
    unsafe {
        RemoveWindowSubclass(host.window.0, Some(toolkit_proc), SUBCLASS_ID);
    }
    Ok((dlg.selected_source.into_inner(), dlg.selected_mode.get()))
}

unsafe extern "system" fn toolkit_proc(
    hwnd: Handle,
    msg: u32,
    wp: usize,
    lp: isize,
    id: usize,
    data: usize,
) -> isize {
    if msg == WM_NCDESTROY {
        unsafe {
            RemoveWindowSubclass(hwnd, Some(toolkit_proc), id);
        }
        return unsafe { DefSubclassProc(hwnd, msg, wp, lp) };
    }
    let dlg = unsafe { &*(data as *const ToolkitDlg) };
    if msg == WM_PAINT {
        let mut ps = PaintStruct {
            hdc: NULL,
            erase: 0,
            paint: Rect::default(),
            restore: 0,
            inc_update: 0,
            reserved: [0; 32],
        };
        let hdc = unsafe { BeginPaint(hwnd, &mut ps) };
        if !hdc.is_null() {
            let mut client = Rect::default();
            unsafe {
                GetClientRect(hwnd, &mut client);
                FillRect(hdc, &client, dlg.palette.canvas.0);
                EndPaint(hwnd, &ps);
            }
        }
        return 0;
    }
    if matches!(
        msg,
        WM_CTLCOLORSTATIC | WM_CTLCOLORBTN | WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX
    ) {
        return dlg.palette.ctl_color(msg, wp as Handle);
    }
    if msg == WM_NOTIFY
        && let Some(res) = dlg.palette.custom_draw(lp)
    {
        return res;
    }
    if msg == WM_CLOSE {
        dlg.closed.set(true);
        return 0;
    }
    if msg == WM_COMMAND {
        match (wp & 0xffff, (wp >> 16) & 0xffff) {
            (403, 0) => {
                if send(dlg.upper, BM_GETCHECK, 0, 0) == 1 {
                    send(dlg.lower, BM_SETCHECK, 0, 0);
                }
                return 0;
            }
            (404, 0) => {
                if send(dlg.lower, BM_GETCHECK, 0, 0) == 1 {
                    send(dlg.upper, BM_SETCHECK, 0, 0);
                }
                return 0;
            }
            (401 | 402, 1) => {
                let idx = send(dlg.source, CB_GETCURSEL, 0, 0);
                *dlg.selected_source.borrow_mut() = usize::try_from(idx - 1)
                    .ok()
                    .and_then(|i| Charset::NAMES.get(i))
                    .map(|e| e.1);
                dlg.selected_mode
                    .set(send(dlg.mode, CB_GETCURSEL, 0, 0).clamp(0, 2) as u8);
                return 0;
            }
            (410, 0) => {
                let case = if send(dlg.upper, BM_GETCHECK, 0, 0) == 1 {
                    LetterCase::Upper
                } else if send(dlg.lower, BM_GETCHECK, 0, 0) == 1 {
                    LetterCase::Lower
                } else {
                    LetterCase::Preserve
                };
                let remove_marks = send(dlg.strip, BM_GETCHECK, 0, 0) == 1;
                let mode = match dlg.selected_mode.get() {
                    1 => Mode::Rich,
                    2 => Mode::Extract,
                    _ => Mode::Plain,
                };
                let options = Options {
                    case,
                    remove_marks,
                    ..Options::default()
                };
                let res = Clipboard::new().and_then(|cb| {
                    let snap = cb.snapshot(mode, *dlg.selected_source.borrow())?;
                    let prepared = snap.prepare(options)?;
                    cb.publish(&snap, &prepared)
                });
                match res {
                    Ok(()) => set_text(dlg.status, "Đã chuyển mã clipboard."),
                    Err(e) => set_text(dlg.status, &format!("Lỗi: {e}")),
                }
                return 0;
            }
            (411, 0) | (2, 0) => {
                dlg.closed.set(true);
                return 0;
            }
            _ => {}
        }
    }
    unsafe { DefSubclassProc(hwnd, msg, wp, lp) }
}

const LICENSE_TEXT: &str = include_str!("../../../LICENSE");
const LICENSE_CLOSE: usize = 501;

struct LicenseDlg {
    host: ModalHost,
    palette: Palette,
    closed: Cell<bool>,
    text: Handle,
}

impl LicenseDlg {
    fn new(owner: Handle) -> io::Result<Box<Self>> {
        let host = ModalHost::open(
            owner,
            "UniKeyRust.License",
            "Giấy phép UniKey Rust",
            620,
            480,
        )?;
        let palette = Palette::new(host.dpi, system::is_dark_mode())?;
        let title = format!(
            "UniKey Rust v{} — GNU GPL v2",
            crate::updater::CURRENT_VERSION
        );
        host.ctrl("STATIC", &title, 0, 0, [16, 12, 588, 22], &palette.font)?;
        host.ctrl("STATIC", "UniKey gốc: Phạm Kim Long. Bản Rust: hade267.\r\nMã nguồn: https://github.com/hade267/unikey-rust", 0, 0, [16, 38, 588, 42], &palette.font)?;
        let text = host.ctrl(
            "EDIT",
            &LICENSE_TEXT.replace("\r\n", "\n").replace('\n', "\r\n"),
            500,
            WS_TABSTOP | WS_VSCROLL | 0x0080_0000 | 0x0004 | 0x0040 | 0x0800,
            [16, 88, 588, 336],
            &palette.font,
        )?;
        host.ctrl(
            "BUTTON",
            "Đóng",
            LICENSE_CLOSE,
            WS_TABSTOP | 1,
            [504, 440, 100, 28],
            &palette.font,
        )?;
        let dialog = Box::new(Self {
            host,
            palette,
            closed: Cell::new(false),
            text,
        });
        if unsafe {
            SetWindowSubclass(
                dialog.host.window.0,
                Some(license_proc),
                SUBCLASS_ID,
                ptr::from_ref(dialog.as_ref()) as usize,
            )
        } == 0
        {
            return Err(io::Error::last_os_error());
        }
        Ok(dialog)
    }
}

pub(crate) fn open_license_dialog(owner: Handle) -> io::Result<()> {
    let dialog = LicenseDlg::new(owner)?;
    unsafe {
        SetFocus(dialog.text);
    }
    dialog.host.run_modal(&dialog.closed);
    unsafe {
        RemoveWindowSubclass(dialog.host.window.0, Some(license_proc), SUBCLASS_ID);
    }
    Ok(())
}

unsafe extern "system" fn license_proc(
    hwnd: Handle,
    msg: u32,
    wp: usize,
    lp: isize,
    id: usize,
    data: usize,
) -> isize {
    if msg == WM_NCDESTROY {
        unsafe {
            RemoveWindowSubclass(hwnd, Some(license_proc), id);
        }
        return unsafe { DefSubclassProc(hwnd, msg, wp, lp) };
    }
    let dialog = unsafe { &*(data as *const LicenseDlg) };
    if msg == WM_CLOSE || (msg == WM_COMMAND && matches!(wp & 0xffff, LICENSE_CLOSE | 2)) {
        dialog.closed.set(true);
        return 0;
    }
    if matches!(msg, WM_CTLCOLORSTATIC | WM_CTLCOLORBTN | WM_CTLCOLOREDIT) {
        return dialog.palette.ctl_color(msg, wp as Handle);
    }
    if msg == WM_NOTIFY
        && let Some(result) = dialog.palette.custom_draw(lp)
    {
        return result;
    }
    if msg == 0x0014 {
        // WM_ERASEBKGND
        let mut rect = Rect::default();
        unsafe {
            GetClientRect(hwnd, &mut rect);
            FillRect(wp as Handle, &rect, dialog.palette.canvas.0);
        }
        return 1;
    }
    unsafe { DefSubclassProc(hwnd, msg, wp, lp) }
}

#[cfg(test)]
mod macro_persistence_tests {
    use super::*;

    #[test]
    fn license_dialog_contains_the_complete_embedded_license_and_closes() {
        let dialog = LicenseDlg::new(NULL).unwrap();
        let mut buffer = vec![0u16; LICENSE_TEXT.len() * 2 + 1];
        let length =
            unsafe { GetWindowTextW(dialog.text, buffer.as_mut_ptr(), buffer.len() as i32) };
        let content = String::from_utf16(&buffer[..length as usize]).unwrap();
        assert_eq!(
            content.replace("\r\n", "\n"),
            LICENSE_TEXT.replace("\r\n", "\n")
        );
        send(dialog.host.window.0, WM_COMMAND, LICENSE_CLOSE, 0);
        assert!(dialog.closed.get());
    }

    #[test]
    fn deleting_all_macros_persists_an_empty_table() {
        let path =
            std::env::temp_dir().join(format!("unikey-empty-macros-{}.txt", std::process::id()));
        let mut table = MacroTable::default();
        table.insert("abc".into(), "old expansion".into()).unwrap();
        persist_macro_table(&table, &path).unwrap();
        table.remove("abc");
        persist_macro_table(&table, &path).unwrap();
        let reloaded =
            MacroTable::read(std::io::BufReader::new(std::fs::File::open(&path).unwrap())).unwrap();
        std::fs::remove_file(&path).unwrap();
        assert!(reloaded.is_empty());
    }

    #[test]
    fn macro_save_reports_an_unwritable_destination() {
        // A directory cannot be opened as the destination file, even when elevated.
        let error = persist_macro_table(&MacroTable::default(), &std::env::temp_dir());
        assert!(error.is_err());
    }
}
