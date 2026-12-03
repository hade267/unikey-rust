use std::{ffi::c_void, io, ptr};

pub(crate) type Handle = *mut c_void;
pub(crate) type Procedure = unsafe extern "system" fn(Handle, u32, usize, isize) -> isize;
pub(crate) type Subclass =
    unsafe extern "system" fn(Handle, u32, usize, isize, usize, usize) -> isize;

#[repr(C)]
pub(crate) struct WindowClass {
    pub style: u32,
    pub procedure: Option<Procedure>,
    pub class_extra: i32,
    pub window_extra: i32,
    pub instance: Handle,
    pub icon: Handle,
    pub cursor: Handle,
    pub background: Handle,
    pub menu: *const u16,
    pub name: *const u16,
}

#[repr(C)]
#[derive(Default)]
pub(crate) struct Message {
    pub window: Handle,
    pub message: u32,
    pub wparam: usize,
    pub lparam: isize,
    pub time: u32,
    pub x: i32,
    pub y: i32,
    pub private: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub(crate) struct Rect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

#[repr(C)]
pub(crate) struct PaintStruct {
    pub hdc: Handle,
    pub erase: i32,
    pub paint: Rect,
    pub restore: i32,
    pub inc_update: i32,
    pub reserved: [u8; 32],
}

#[repr(C)]
pub(crate) struct InitCommonControls {
    pub size: u32,
    pub icc: u32,
}

#[repr(C)]
pub(crate) struct NmHdr {
    pub hwnd_from: Handle,
    pub id_from: usize,
    pub code: u32,
}

#[repr(C)]
pub(crate) struct NmCustomDraw {
    pub hdr: NmHdr,
    pub draw_stage: u32,
    pub hdc: Handle,
    pub rc: Rect,
    pub item_spec: usize,
    pub item_state: u32,
    pub item_lparam: isize,
}

#[cfg(target_pointer_width = "64")]
const _: () = assert!(std::mem::size_of::<NmCustomDraw>() == 80);

#[link(name = "kernel32")]
unsafe extern "system" {
    pub(crate) fn GetModuleHandleW(name: *const u16) -> Handle;
    pub(crate) fn LoadLibraryW(name: *const u16) -> Handle;
    pub(crate) fn GetProcAddress(module: Handle, name: *const u8) -> Handle;
    pub(crate) fn FreeLibrary(module: Handle) -> i32;
    pub(crate) fn CreateMutexW(
        attributes: *const c_void,
        initial_owner: i32,
        name: *const u16,
    ) -> Handle;
    pub(crate) fn CloseHandle(handle: Handle) -> i32;
    pub(crate) fn GetLastError() -> u32;
}

#[link(name = "user32")]
unsafe extern "system" {
    pub(crate) fn FindWindowW(class: *const u16, title: *const u16) -> Handle;
    pub(crate) fn RegisterClassW(class: *const WindowClass) -> u16;
    pub(crate) fn CreateWindowExW(
        ex_style: u32,
        class: *const u16,
        title: *const u16,
        style: u32,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        parent: Handle,
        menu: Handle,
        instance: Handle,
        param: *const c_void,
    ) -> Handle;
    pub(crate) fn DefWindowProcW(hwnd: Handle, msg: u32, wp: usize, lp: isize) -> isize;
    pub(crate) fn LoadCursorW(instance: Handle, name: *const u16) -> Handle;
    pub(crate) fn LoadIconW(instance: Handle, name: *const u16) -> Handle;
    pub(crate) fn DestroyWindow(window: Handle) -> i32;
    pub(crate) fn ShowWindow(window: Handle, command: i32) -> i32;
    pub(crate) fn EnableWindow(window: Handle, enable: i32) -> i32;
    pub(crate) fn GetWindowLongW(window: Handle, index: i32) -> i32;
    pub(crate) fn GetMessageW(msg: *mut Message, window: Handle, first: u32, last: u32) -> i32;
    pub(crate) fn IsDialogMessageW(window: Handle, msg: *mut Message) -> i32;
    pub(crate) fn TranslateMessage(msg: *const Message) -> i32;
    pub(crate) fn DispatchMessageW(msg: *const Message) -> isize;
    pub(crate) fn PostQuitMessage(code: i32);
    pub(crate) fn SendMessageW(window: Handle, msg: u32, wp: usize, lp: isize) -> isize;
    pub(crate) fn SetWindowTextW(window: Handle, text: *const u16) -> i32;
    pub(crate) fn GetWindowTextW(window: Handle, text: *mut u16, capacity: i32) -> i32;
    pub(crate) fn MessageBoxW(
        owner: Handle,
        text: *const u16,
        caption: *const u16,
        style: u32,
    ) -> i32;
    pub(crate) fn SetProcessDpiAwarenessContext(context: Handle) -> i32;
    pub(crate) fn GetDpiForWindow(window: Handle) -> u32;
    pub(crate) fn AdjustWindowRectExForDpi(
        bounds: *mut Rect,
        style: u32,
        menu: i32,
        ex_style: u32,
        dpi: u32,
    ) -> i32;
    pub(crate) fn SetWindowPos(
        window: Handle,
        after: Handle,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        flags: u32,
    ) -> i32;
    pub(crate) fn BeginPaint(window: Handle, paint: *mut PaintStruct) -> Handle;
    pub(crate) fn EndPaint(window: Handle, paint: *const PaintStruct) -> i32;
    pub(crate) fn GetClientRect(window: Handle, rect: *mut Rect) -> i32;
    pub(crate) fn FillRect(hdc: Handle, rect: *const Rect, brush: Handle) -> i32;
    pub(crate) fn DrawTextW(
        hdc: Handle,
        text: *const u16,
        count: i32,
        rect: *mut Rect,
        format: u32,
    ) -> i32;
    pub(crate) fn InvalidateRect(window: Handle, rect: *const Rect, erase: i32) -> i32;
}

#[link(name = "gdi32")]
unsafe extern "system" {
    pub(crate) fn CreateFontW(
        height: i32,
        width: i32,
        escapement: i32,
        orientation: i32,
        weight: i32,
        italic: u32,
        underline: u32,
        strikeout: u32,
        charset: u32,
        out_precision: u32,
        clip_precision: u32,
        quality: u32,
        pitch_family: u32,
        face: *const u16,
    ) -> Handle;
    pub(crate) fn CreateSolidBrush(color: u32) -> Handle;
    pub(crate) fn CreatePen(style: i32, width: i32, color: u32) -> Handle;
    pub(crate) fn SelectObject(hdc: Handle, obj: Handle) -> Handle;
    pub(crate) fn RoundRect(
        hdc: Handle,
        left: i32,
        top: i32,
        right: i32,
        bottom: i32,
        width: i32,
        height: i32,
    ) -> i32;
    pub(crate) fn Ellipse(hdc: Handle, left: i32, top: i32, right: i32, bottom: i32) -> i32;
    pub(crate) fn MoveToEx(hdc: Handle, x: i32, y: i32, prev: Handle) -> i32;
    pub(crate) fn LineTo(hdc: Handle, x: i32, y: i32) -> i32;
    pub(crate) fn SetBkMode(hdc: Handle, mode: i32) -> i32;
    pub(crate) fn SetBkColor(hdc: Handle, color: u32) -> u32;
    pub(crate) fn SetTextColor(hdc: Handle, color: u32) -> u32;
    pub(crate) fn DeleteObject(object: Handle) -> i32;
}

#[link(name = "comctl32")]
unsafe extern "system" {
    pub(crate) fn InitCommonControlsEx(info: *const InitCommonControls) -> i32;
    pub(crate) fn SetWindowSubclass(
        window: Handle,
        procedure: Option<Subclass>,
        id: usize,
        data: usize,
    ) -> i32;
    pub(crate) fn RemoveWindowSubclass(
        window: Handle,
        procedure: Option<Subclass>,
        id: usize,
    ) -> i32;
    pub(crate) fn DefSubclassProc(window: Handle, msg: u32, wp: usize, lp: isize) -> isize;
}

pub(crate) const fn rgb(r: u8, g: u8, b: u8) -> u32 {
    (r as u32) | ((g as u32) << 8) | ((b as u32) << 16)
}

pub(crate) fn apply_modern_window_chrome(window: Handle, dark: bool) {
    type DwmSetAttr = unsafe extern "system" fn(Handle, u32, *const c_void, u32) -> i32;
    let dll = wide("dwmapi.dll");
    let module = unsafe { LoadLibraryW(dll.as_ptr()) };
    if module.is_null() {
        return;
    }
    let proc = unsafe { GetProcAddress(module, c"DwmSetWindowAttribute".as_ptr().cast()) };
    if !proc.is_null() {
        let set_attr: DwmSetAttr = unsafe { std::mem::transmute(proc) };
        let dark_val: u32 = u32::from(dark);
        let _ = unsafe {
            set_attr(
                window,
                20, // DWMWA_USE_IMMERSIVE_DARK_MODE
                ptr::from_ref(&dark_val).cast(),
                std::mem::size_of::<u32>() as u32,
            )
        };
        let round: u32 = 2; // DWMWCP_ROUND
        let _ = unsafe {
            set_attr(
                window,
                33, // DWMWA_WINDOW_CORNER_PREFERENCE
                ptr::from_ref(&round).cast(),
                std::mem::size_of::<u32>() as u32,
            )
        };
        let caption = if dark {
            rgb(30, 30, 34)
        } else {
            rgb(244, 246, 249)
        };
        let _ = unsafe {
            set_attr(
                window,
                35, // DWMWA_CAPTION_COLOR
                ptr::from_ref(&caption).cast(),
                std::mem::size_of::<u32>() as u32,
            )
        };
    }
    unsafe {
        FreeLibrary(module);
    }
    apply_uxtheme_app_mode(window, dark);
}

fn apply_uxtheme_app_mode(window: Handle, dark: bool) {
    type SetPreferredAppMode = unsafe extern "system" fn(i32) -> i32;
    type AllowDarkModeForWindow = unsafe extern "system" fn(Handle, i32) -> i32;
    let dll = wide("uxtheme.dll");
    let module = unsafe { LoadLibraryW(dll.as_ptr()) };
    if module.is_null() {
        return;
    }
    let set_mode = unsafe { GetProcAddress(module, ptr::without_provenance(135)) };
    if !set_mode.is_null() {
        let f: SetPreferredAppMode = unsafe { std::mem::transmute(set_mode) };
        let _ = unsafe { f(if dark { 2 } else { 3 }) }; // ForceDark / ForceLight
    }
    let allow = unsafe { GetProcAddress(module, ptr::without_provenance(133)) };
    if !allow.is_null() {
        let f: AllowDarkModeForWindow = unsafe { std::mem::transmute(allow) };
        let _ = unsafe { f(window, i32::from(dark)) };
    }
    unsafe {
        FreeLibrary(module);
    }
}

pub(crate) fn apply_control_theme(control: Handle, dark: bool, combobox: bool) {
    type SetWindowTheme = unsafe extern "system" fn(Handle, *const u16, *const u16) -> i32;
    type AllowDarkModeForWindow = unsafe extern "system" fn(Handle, i32) -> i32;
    let dll = wide("uxtheme.dll");
    let module = unsafe { LoadLibraryW(dll.as_ptr()) };
    if module.is_null() {
        return;
    }
    let allow = unsafe { GetProcAddress(module, ptr::without_provenance(133)) };
    if !allow.is_null() {
        let f: AllowDarkModeForWindow = unsafe { std::mem::transmute(allow) };
        let _ = unsafe { f(control, i32::from(dark)) };
    }
    let set_theme = unsafe { GetProcAddress(module, c"SetWindowTheme".as_ptr().cast()) };
    if !set_theme.is_null() {
        let f: SetWindowTheme = unsafe { std::mem::transmute(set_theme) };
        let name = match (dark, combobox) {
            (true, true) => wide("DarkMode_CFD"),
            (false, true) => wide("CFD"),
            (true, false) => wide("DarkMode_Explorer"),
            (false, false) => wide("Explorer"),
        };
        let _ = unsafe { f(control, name.as_ptr(), ptr::null()) };
    }
    unsafe {
        FreeLibrary(module);
        InvalidateRect(control, ptr::null(), 1);
    }
}

/// Custom-draws Win32 push buttons, checkboxes, and radio buttons via `NM_CUSTOMDRAW`
/// so Dark Mode and Light Mode always render crisp, readable controls without black-on-dark text.
pub(crate) fn draw_custom_button(
    lp: isize,
    dark: bool,
    dpi: u32,
    parent_bg: u32,
    font: Handle,
) -> Option<isize> {
    if lp == 0 {
        return None;
    }
    let nm = unsafe { &*(lp as *const NmCustomDraw) };
    if nm.hdr.code != NM_CUSTOMDRAW || nm.draw_stage != CDDS_PREPAINT {
        return None;
    }
    let hwnd = nm.hdr.hwnd_from;
    let style = unsafe { GetWindowLongW(hwnd, -16) } as u32;
    let bs_type = style & 0x000f;
    if !matches!(bs_type, 0 | 1 | 2 | 3 | 4 | 9) {
        return None;
    }
    let s = |v: i32| (v * dpi as i32 / 96).max(1);
    let hdc = nm.hdc;
    let rc = nm.rc;
    let disabled = nm.item_state & CDIS_DISABLED != 0;
    let pressed = nm.item_state & CDIS_SELECTED != 0;
    let hot = nm.item_state & CDIS_HOT != 0;
    let focused = nm.item_state & CDIS_FOCUS != 0;

    if let Ok(clear_brush) = Brush::solid(parent_bg) {
        unsafe {
            FillRect(hdc, &rc, clear_brush.0);
        }
    }
    let text = get_text(hwnd);
    let text_w = wide(&text);
    let old_font = unsafe { SelectObject(hdc, font) };
    unsafe {
        SetBkMode(hdc, 1); // TRANSPARENT
    }

    let accent = if dark {
        rgb(59, 130, 246)
    } else {
        rgb(37, 99, 235)
    };
    let text_color = if disabled {
        if dark {
            rgb(113, 113, 122)
        } else {
            rgb(148, 163, 184)
        }
    } else if dark {
        rgb(243, 244, 246)
    } else {
        rgb(15, 23, 42)
    };

    match bs_type {
        // Push button / default push button
        0 | 1 => {
            let is_primary = bs_type == 1 && !disabled;
            let (bg, border, fg) = if is_primary {
                let bg = if pressed {
                    rgb(29, 78, 216)
                } else if hot {
                    rgb(59, 130, 246)
                } else {
                    rgb(37, 99, 235)
                };
                (bg, rgb(96, 165, 250), rgb(255, 255, 255))
            } else if dark {
                if disabled {
                    (rgb(44, 44, 51), rgb(63, 63, 72), rgb(113, 113, 122))
                } else if pressed {
                    (rgb(42, 42, 49), rgb(96, 165, 250), rgb(243, 244, 246))
                } else if hot {
                    (rgb(68, 68, 78), rgb(100, 100, 114), rgb(255, 255, 255))
                } else {
                    (
                        rgb(54, 54, 62),
                        if focused {
                            rgb(96, 165, 250)
                        } else {
                            rgb(82, 82, 92)
                        },
                        rgb(243, 244, 246),
                    )
                }
            } else if disabled {
                (rgb(241, 245, 249), rgb(226, 232, 240), rgb(148, 163, 184))
            } else if pressed {
                (rgb(226, 232, 240), rgb(148, 163, 184), rgb(15, 23, 42))
            } else if hot {
                (rgb(241, 245, 249), rgb(148, 163, 184), rgb(15, 23, 42))
            } else {
                (
                    rgb(255, 255, 255),
                    if focused {
                        rgb(37, 99, 235)
                    } else {
                        rgb(203, 213, 225)
                    },
                    rgb(15, 23, 42),
                )
            };
            if let (Ok(brush), Ok(pen)) = (Brush::solid(bg), Pen::solid(1, border)) {
                let rad = s(6);
                unsafe {
                    let ob = SelectObject(hdc, brush.0);
                    let op = SelectObject(hdc, pen.0);
                    RoundRect(hdc, rc.left, rc.top, rc.right, rc.bottom, rad, rad);
                    SelectObject(hdc, ob);
                    SelectObject(hdc, op);
                }
            }
            let mut text_rc = rc;
            unsafe {
                SetTextColor(hdc, fg);
                DrawTextW(
                    hdc,
                    text_w.as_ptr(),
                    (text_w.len() - 1) as i32,
                    &mut text_rc,
                    0x0825, // DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX
                );
            }
        }
        // Checkbox
        2 | 3 => {
            let checked = send(hwnd, BM_GETCHECK, 0, 0) == 1;
            let box_sz = s(15);
            let top = rc.top + (rc.bottom - rc.top - box_sz) / 2;
            let bx = Rect {
                left: rc.left + s(1),
                top,
                right: rc.left + s(1) + box_sz,
                bottom: top + box_sz,
            };
            let (fill, border) = if checked {
                (accent, accent)
            } else if dark {
                (
                    rgb(34, 34, 40),
                    if hot || focused {
                        rgb(148, 163, 184)
                    } else {
                        rgb(100, 100, 112)
                    },
                )
            } else {
                (
                    rgb(255, 255, 255),
                    if hot || focused {
                        rgb(71, 85, 105)
                    } else {
                        rgb(148, 163, 184)
                    },
                )
            };
            if let (Ok(brush), Ok(pen)) = (Brush::solid(fill), Pen::solid(1, border)) {
                let rad = s(4);
                unsafe {
                    let ob = SelectObject(hdc, brush.0);
                    let op = SelectObject(hdc, pen.0);
                    RoundRect(hdc, bx.left, bx.top, bx.right, bx.bottom, rad, rad);
                    SelectObject(hdc, ob);
                    SelectObject(hdc, op);
                }
            }
            if checked && let Ok(check_pen) = Pen::solid(s(2).min(2), rgb(255, 255, 255)) {
                let x1 = bx.left + box_sz * 24 / 100;
                let y1 = bx.top + box_sz * 52 / 100;
                let x2 = bx.left + box_sz * 44 / 100;
                let y2 = bx.top + box_sz * 72 / 100;
                let x3 = bx.left + box_sz * 78 / 100;
                let y3 = bx.top + box_sz * 30 / 100;
                unsafe {
                    let op = SelectObject(hdc, check_pen.0);
                    MoveToEx(hdc, x1, y1, NULL);
                    LineTo(hdc, x2, y2);
                    LineTo(hdc, x3, y3);
                    SelectObject(hdc, op);
                }
            }
            let mut text_rc = Rect {
                left: bx.right + s(7),
                top: rc.top,
                right: rc.right,
                bottom: rc.bottom,
            };
            unsafe {
                SetTextColor(hdc, text_color);
                DrawTextW(
                    hdc,
                    text_w.as_ptr(),
                    (text_w.len() - 1) as i32,
                    &mut text_rc,
                    0x0824, // DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX
                );
            }
        }
        // Radio button
        4 | 9 => {
            let checked = send(hwnd, BM_GETCHECK, 0, 0) == 1;
            let sz = s(15);
            let top = rc.top + (rc.bottom - rc.top - sz) / 2;
            let cx = Rect {
                left: rc.left + s(1),
                top,
                right: rc.left + s(1) + sz,
                bottom: top + sz,
            };
            let (fill, border) = if checked {
                (accent, accent)
            } else if dark {
                (
                    rgb(34, 34, 40),
                    if hot || focused {
                        rgb(148, 163, 184)
                    } else {
                        rgb(100, 100, 112)
                    },
                )
            } else {
                (
                    rgb(255, 255, 255),
                    if hot || focused {
                        rgb(71, 85, 105)
                    } else {
                        rgb(148, 163, 184)
                    },
                )
            };
            if let (Ok(brush), Ok(pen)) = (Brush::solid(fill), Pen::solid(1, border)) {
                unsafe {
                    let ob = SelectObject(hdc, brush.0);
                    let op = SelectObject(hdc, pen.0);
                    Ellipse(hdc, cx.left, cx.top, cx.right, cx.bottom);
                    SelectObject(hdc, ob);
                    SelectObject(hdc, op);
                }
            }
            if checked
                && let (Ok(dot_brush), Ok(dot_pen)) = (
                    Brush::solid(rgb(255, 255, 255)),
                    Pen::solid(1, rgb(255, 255, 255)),
                )
            {
                let inset = (sz * 28 / 100).max(3);
                unsafe {
                    let ob = SelectObject(hdc, dot_brush.0);
                    let op = SelectObject(hdc, dot_pen.0);
                    Ellipse(
                        hdc,
                        cx.left + inset,
                        cx.top + inset,
                        cx.right - inset,
                        cx.bottom - inset,
                    );
                    SelectObject(hdc, ob);
                    SelectObject(hdc, op);
                }
            }
            let mut text_rc = Rect {
                left: cx.right + s(7),
                top: rc.top,
                right: rc.right,
                bottom: rc.bottom,
            };
            unsafe {
                SetTextColor(hdc, text_color);
                DrawTextW(
                    hdc,
                    text_w.as_ptr(),
                    (text_w.len() - 1) as i32,
                    &mut text_rc,
                    0x0824, // DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX
                );
            }
        }
        _ => {}
    }

    unsafe {
        SelectObject(hdc, old_font);
    }
    Some(CDRF_SKIPDEFAULT)
}

pub(crate) const WM_DESTROY: u32 = 0x0002;
pub(crate) const WM_PAINT: u32 = 0x000f;
pub(crate) const WM_CLOSE: u32 = 0x0010;
pub(crate) const WM_SETTINGCHANGE: u32 = 0x001a;
pub(crate) const WM_SETFONT: u32 = 0x0030;
pub(crate) const WM_NOTIFY: u32 = 0x004e;
pub(crate) const WM_SETICON: u32 = 0x0080;
pub(crate) const NM_CUSTOMDRAW: u32 = (-12_i32) as u32;
pub(crate) const CDDS_PREPAINT: u32 = 1;
pub(crate) const CDRF_SKIPDEFAULT: isize = 4;
pub(crate) const CDIS_SELECTED: u32 = 0x0001;
pub(crate) const CDIS_DISABLED: u32 = 0x0004;
pub(crate) const CDIS_FOCUS: u32 = 0x0010;
pub(crate) const CDIS_HOT: u32 = 0x0040;
pub(crate) const SS_LEFTNOWORDWRAP: u32 = 0x000c;
pub(crate) const SS_NOPREFIX: u32 = 0x0080;
pub(crate) const WM_NCDESTROY: u32 = 0x0082;
pub(crate) const WM_COMMAND: u32 = 0x0111;
pub(crate) const WM_CTLCOLOREDIT: u32 = 0x0133;
pub(crate) const WM_CTLCOLORLISTBOX: u32 = 0x0134;
pub(crate) const WM_CTLCOLORBTN: u32 = 0x0135;
pub(crate) const WM_CTLCOLORSTATIC: u32 = 0x0138;
pub(crate) const WM_LBUTTONDOWN: u32 = 0x0201;
pub(crate) const EM_GETSEL: u32 = 0x00b0;
pub(crate) const EM_SETSEL: u32 = 0x00b1;
pub(crate) const EM_REPLACESEL: u32 = 0x00c2;
pub(crate) const CB_ADDSTRING: u32 = 0x0143;
pub(crate) const CB_GETCURSEL: u32 = 0x0147;
pub(crate) const CB_SETCURSEL: u32 = 0x014e;
pub(crate) const LB_ADDSTRING: u32 = 0x0180;
pub(crate) const LB_RESETCONTENT: u32 = 0x0184;
pub(crate) const LB_GETCURSEL: u32 = 0x0188;
pub(crate) const BM_GETCHECK: u32 = 0x00f0;
pub(crate) const BM_SETCHECK: u32 = 0x00f1;
pub(crate) const WS_TABSTOP: u32 = 0x0001_0000;
pub(crate) const WS_GROUP: u32 = 0x0002_0000;
pub(crate) const WS_VSCROLL: u32 = 0x0020_0000;
pub(crate) const WS_BORDER: u32 = 0x0080_0000;
pub(crate) const WS_VISIBLE: u32 = 0x1000_0000;
pub(crate) const WS_CHILD: u32 = 0x4000_0000;
pub(crate) const ICON_SMALL: usize = 0;
pub(crate) const ICON_BIG: usize = 1;

pub(crate) fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

pub(crate) fn send(window: Handle, message: u32, wparam: usize, lparam: isize) -> isize {
    unsafe { SendMessageW(window, message, wparam, lparam) }
}

pub(crate) fn set_text(window: Handle, text: &str) {
    let text = wide(text);
    unsafe {
        SetWindowTextW(window, text.as_ptr());
    }
}

pub(crate) fn get_text(window: Handle) -> String {
    let mut buf = vec![0u16; 4096];
    let len = unsafe { GetWindowTextW(window, buf.as_mut_ptr(), buf.len() as i32) };
    if len <= 0 {
        return String::new();
    }
    String::from_utf16_lossy(&buf[..len as usize])
}

pub(crate) struct Window(pub Handle);

impl Drop for Window {
    fn drop(&mut self) {
        unsafe {
            DestroyWindow(self.0);
        }
    }
}

pub(crate) struct Brush(pub Handle);

impl Brush {
    pub(crate) fn solid(color: u32) -> io::Result<Self> {
        let handle = unsafe { CreateSolidBrush(color) };
        if handle.is_null() {
            Err(io::Error::last_os_error())
        } else {
            Ok(Self(handle))
        }
    }
}

impl Drop for Brush {
    fn drop(&mut self) {
        unsafe {
            DeleteObject(self.0);
        }
    }
}

pub(crate) struct Pen(pub Handle);

impl Pen {
    pub(crate) fn solid(width: i32, color: u32) -> io::Result<Self> {
        let handle = unsafe { CreatePen(0, width, color) };
        if handle.is_null() {
            Err(io::Error::last_os_error())
        } else {
            Ok(Self(handle))
        }
    }
}

impl Drop for Pen {
    fn drop(&mut self) {
        unsafe {
            DeleteObject(self.0);
        }
    }
}

pub(crate) struct Font(pub Handle);

impl Font {
    pub(crate) fn new(height: i32, weight: i32) -> io::Result<Self> {
        let face = wide("Segoe UI");
        let font = unsafe {
            CreateFontW(
                -height,
                0,
                0,
                0,
                weight,
                0,
                0,
                0,
                1,
                0,
                0,
                5,
                0,
                face.as_ptr(),
            )
        };
        if font.is_null() {
            Err(io::Error::last_os_error())
        } else {
            Ok(Self(font))
        }
    }
}

impl Drop for Font {
    fn drop(&mut self) {
        unsafe {
            DeleteObject(self.0);
        }
    }
}

pub(crate) struct SingleInstance(Handle);

impl SingleInstance {
    pub(crate) fn acquire(name: &str) -> io::Result<Option<Self>> {
        let wide_name = wide(name);
        let handle = unsafe { CreateMutexW(ptr::null(), 0, wide_name.as_ptr()) };
        if handle.is_null() {
            return Err(io::Error::last_os_error());
        }
        if unsafe { GetLastError() } == 183 {
            unsafe {
                CloseHandle(handle);
            }
            return Ok(None);
        }
        Ok(Some(Self(handle)))
    }
}

impl Drop for SingleInstance {
    fn drop(&mut self) {
        unsafe {
            CloseHandle(self.0);
        }
    }
}

pub(crate) const NULL: Handle = ptr::null_mut();

#[repr(C)]
#[derive(Default)]
struct OpenFilename {
    size: u32,
    owner: Handle,
    instance: Handle,
    filter: *const u16,
    custom_filter: *mut u16,
    custom_capacity: u32,
    filter_index: u32,
    file: *mut u16,
    capacity: u32,
    file_title: *mut u16,
    file_title_capacity: u32,
    initial_dir: *const u16,
    title: *const u16,
    flags: u32,
    file_offset: u16,
    extension_offset: u16,
    default_extension: *const u16,
    data: isize,
    hook: Handle,
    template: *const u16,
    reserved: Handle,
    reserved_flags: u32,
    flags_ex: u32,
}

#[link(name = "comdlg32")]
unsafe extern "system" {
    fn GetOpenFileNameW(info: *mut OpenFilename) -> i32;
    fn GetSaveFileNameW(info: *mut OpenFilename) -> i32;
    fn CommDlgExtendedError() -> u32;
}

pub(crate) fn select_file(
    owner: Handle,
    title_text: &str,
    save: bool,
) -> io::Result<Option<std::path::PathBuf>> {
    use std::os::windows::ffi::OsStringExt;
    let mut path = vec![0u16; 32_768];
    let title = wide(title_text);
    let filter = wide("Tệp văn bản\0*.txt\0Tất cả tệp\0*.*\0");
    let def_ext = wide("txt");
    let mut dialog = OpenFilename {
        size: std::mem::size_of::<OpenFilename>() as u32,
        owner,
        filter: filter.as_ptr(),
        filter_index: 1,
        file: path.as_mut_ptr(),
        capacity: path.len() as u32,
        title: title.as_ptr(),
        default_extension: def_ext.as_ptr(),
        flags: if save { 0x0008_080a } else { 0x0008_1808 },
        ..OpenFilename::default()
    };
    let ok = if save {
        unsafe { GetSaveFileNameW(&mut dialog) }
    } else {
        unsafe { GetOpenFileNameW(&mut dialog) }
    };
    if ok == 0 {
        let code = unsafe { CommDlgExtendedError() };
        return if code == 0 {
            Ok(None)
        } else {
            Err(io::Error::other(format!("Windows dialog error 0x{code:x}")))
        };
    }
    let end = path
        .iter()
        .position(|&unit| unit == 0)
        .ok_or_else(|| io::Error::other("dialog returned an unterminated path"))?;
    Ok(Some(std::ffi::OsString::from_wide(&path[..end]).into()))
}
