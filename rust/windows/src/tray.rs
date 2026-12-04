use crate::win32::{DeleteObject, Handle, NULL, wide};
use std::{ffi::c_void, io, ptr};
use unikey_core::Method;

pub(crate) const CALLBACK: u32 = 0x8001;
const ICON_ID: u32 = 1;

const MF_STRING: u32 = 0x0000;
const MF_CHECKED: u32 = 0x0008;
const MF_RADIOCHECK: u32 = 0x0200;
const MF_SEPARATOR: u32 = 0x0800;

const WM_LBUTTONDOWN: u32 = 0x0201;
const WM_LBUTTONDBLCLK: u32 = 0x0203;
const WM_RBUTTONUP: u32 = 0x0205;

#[repr(C)]
struct NotifyIcon {
    size: u32,
    window: Handle,
    id: u32,
    flags: u32,
    callback: u32,
    icon: Handle,
    tip: [u16; 128],
    state: u32,
    state_mask: u32,
    info: [u16; 256],
    version: u32,
    info_title: [u16; 64],
    info_flags: u32,
    guid: [u32; 4],
    balloon_icon: Handle,
}

#[repr(C)]
#[derive(Default)]
struct Point {
    x: i32,
    y: i32,
}

#[repr(C)]
struct BitmapInfoHeader {
    size: u32,
    width: i32,
    height: i32,
    planes: u16,
    bit_count: u16,
    compression: u32,
    size_image: u32,
    x_pels: i32,
    y_pels: i32,
    clr_used: u32,
    clr_important: u32,
}

#[repr(C)]
struct IconInfo {
    is_icon: i32,
    x_hotspot: u32,
    y_hotspot: u32,
    mask: Handle,
    color: Handle,
}

#[link(name = "shell32")]
unsafe extern "system" {
    fn Shell_NotifyIconW(message: u32, data: *const NotifyIcon) -> i32;
}

#[link(name = "gdi32")]
unsafe extern "system" {
    fn CreateDIBSection(
        hdc: Handle,
        info: *const BitmapInfoHeader,
        usage: u32,
        bits: *mut *mut c_void,
        section: Handle,
        offset: u32,
    ) -> Handle;
    fn CreateBitmap(
        width: i32,
        height: i32,
        planes: u32,
        bits_per_pel: u32,
        bits: *const c_void,
    ) -> Handle;
}

#[link(name = "user32")]
unsafe extern "system" {
    fn CreateIconIndirect(info: *const IconInfo) -> Handle;
    fn DestroyIcon(icon: Handle) -> i32;
    fn RegisterWindowMessageW(name: *const u16) -> u32;
    fn CreatePopupMenu() -> Handle;
    fn AppendMenuW(menu: Handle, flags: u32, item: usize, text: *const u16) -> i32;
    fn SetMenuDefaultItem(menu: Handle, item: u32, by_pos: u32) -> i32;
    fn TrackPopupMenu(
        menu: Handle,
        flags: u32,
        x: i32,
        y: i32,
        reserved: i32,
        window: Handle,
        rect: *const c_void,
    ) -> i32;
    fn SetForegroundWindow(window: Handle) -> i32;
    fn GetCursorPos(point: *mut Point) -> i32;
    fn DestroyMenu(menu: Handle) -> i32;
    fn PostMessageW(window: Handle, msg: u32, wp: usize, lp: isize) -> i32;
    fn ChangeWindowMessageFilterEx(
        window: Handle,
        message: u32,
        action: u32,
        change_filter: Handle,
    ) -> i32;
}

pub(crate) struct Tray {
    owner: Handle,
    on: Icon,
    off: Icon,
    pub restart: u32,
    pub visible: bool,
}

#[derive(Clone, Copy)]
pub(crate) struct MenuState {
    pub enabled: bool,
    pub method: Method,
    pub spell_check: bool,
    pub smart_switch: bool,
    pub elevated: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Command {
    Open,
    OpenFromDoubleClick,
    OpenToolkit,
    OpenMacros,
    Toggle,
    ToggleSpellCheck,
    ToggleSmartSwitch,
    SetMethod(Method),
    ConvertClipboard,
    CheckUpdate,
    ElevateAdmin,
    Quit,
}

impl Tray {
    pub fn new(owner: Handle) -> io::Result<Self> {
        let restart = unsafe { RegisterWindowMessageW(wide("TaskbarCreated").as_ptr()) };
        if restart == 0 {
            return Err(io::Error::last_os_error());
        }
        // Allow TaskbarCreated from medium-integrity explorer.exe even when running elevated (UIPI).
        unsafe {
            ChangeWindowMessageFilterEx(owner, restart, 1, NULL);
        }
        Ok(Self {
            owner,
            on: Icon::new(true)?,
            off: Icon::new(false)?,
            restart,
            visible: false,
        })
    }

    pub fn icon_handle(&self, enabled: bool) -> Handle {
        if enabled { self.on.0 } else { self.off.0 }
    }

    pub fn add(&mut self, enabled: bool) -> bool {
        let data = self.data(enabled);
        self.visible = unsafe { Shell_NotifyIconW(0, &data) } != 0;
        self.visible
    }

    pub fn update(&self, enabled: bool) {
        if self.visible {
            unsafe {
                Shell_NotifyIconW(1, &self.data(enabled));
            }
        }
    }

    pub fn remove(&mut self) {
        if self.visible {
            unsafe {
                Shell_NotifyIconW(2, &self.data(false));
            }
            self.visible = false;
        }
    }

    fn data(&self, enabled: bool) -> NotifyIcon {
        let tip = wide(if enabled {
            "UniKey Rust - Tiếng Việt"
        } else {
            "UniKey Rust - Tiếng Anh"
        });
        let mut data = NotifyIcon {
            size: std::mem::size_of::<NotifyIcon>() as u32,
            window: self.owner,
            id: ICON_ID,
            flags: 1 | 2 | 4, // NIF_MESSAGE | NIF_ICON | NIF_TIP
            callback: CALLBACK,
            icon: if enabled { self.on.0 } else { self.off.0 },
            tip: [0; 128],
            state: 0,
            state_mask: 0,
            info: [0; 256],
            version: 0,
            info_title: [0; 64],
            info_flags: 0,
            guid: [0; 4],
            balloon_icon: NULL,
        };
        let len = tip.len().min(data.tip.len());
        data.tip[..len].copy_from_slice(&tip[..len]);
        data
    }

    pub fn command(owner: Handle, lparam: isize, state: MenuState) -> Option<Command> {
        match (lparam as u32) & 0xffff {
            WM_LBUTTONDOWN => Some(Command::Toggle),
            WM_LBUTTONDBLCLK => Some(Command::OpenFromDoubleClick),
            WM_RBUTTONUP => Self::menu(owner, state),
            _ => None,
        }
    }

    fn menu(owner: Handle, state: MenuState) -> Option<Command> {
        let menu = unsafe { CreatePopupMenu() };
        if menu.is_null() {
            return None;
        }
        let append = |flags: u32, id: usize, label: &str| -> bool {
            let label = wide(label);
            unsafe { AppendMenuW(menu, flags, id, label.as_ptr()) != 0 }
        };
        let command = (|| {
            if !append(MF_STRING, 1, "Bảng điều khiển... [CS+F5]") {
                return None;
            }
            unsafe {
                SetMenuDefaultItem(menu, 1, 0);
            }
            if !append(MF_STRING, 21, "Công cụ... [CS+F6]")
                || !append(MF_STRING, 20, "Chuyển mã nhanh [CS+F9]")
                || !append(MF_STRING, 22, "Bảng gõ tắt...")
                || !append(MF_SEPARATOR, 0, "")
            {
                return None;
            }
            let lang_flags = MF_STRING | if state.enabled { MF_CHECKED } else { 0 };
            let spell_flags = MF_STRING | if state.spell_check { MF_CHECKED } else { 0 };
            let smart_flags = MF_STRING | if state.smart_switch { MF_CHECKED } else { 0 };
            if !append(lang_flags, 2, "Gõ tiếng Việt")
                || !append(spell_flags, 3, "Kiểm tra chính tả")
                || !append(smart_flags, 4, "Smart Switch")
                || !append(MF_SEPARATOR, 0, "")
            {
                return None;
            }
            let methods = [
                (10, Method::Telex, "Telex"),
                (11, Method::SimpleTelex, "Simple Telex"),
                (12, Method::Vni, "VNI"),
                (13, Method::Viqr, "VIQR"),
                (14, Method::Microsoft, "Microsoft"),
            ];
            for (id, method, label) in methods {
                let flags = MF_STRING
                    | if state.method == method {
                        MF_CHECKED | MF_RADIOCHECK
                    } else {
                        0
                    };
                if !append(flags, id, label) {
                    return None;
                }
            }
            if !append(MF_SEPARATOR, 0, "") {
                return None;
            }
            if !append(MF_STRING, 29, "Kiểm tra cập nhật...") {
                return None;
            }
            if !state.elevated && !append(MF_STRING, 30, "Chạy quyền Quản trị") {
                return None;
            }
            if !append(MF_STRING, 99, "Kết thúc") {
                return None;
            }
            let mut point = Point::default();
            unsafe {
                GetCursorPos(&mut point);
                SetForegroundWindow(owner);
            }
            match unsafe { TrackPopupMenu(menu, 0x0102, point.x, point.y, 0, owner, ptr::null()) } {
                1 => Some(Command::Open),
                2 => Some(Command::Toggle),
                3 => Some(Command::ToggleSpellCheck),
                4 => Some(Command::ToggleSmartSwitch),
                10 => Some(Command::SetMethod(Method::Telex)),
                11 => Some(Command::SetMethod(Method::SimpleTelex)),
                12 => Some(Command::SetMethod(Method::Vni)),
                13 => Some(Command::SetMethod(Method::Viqr)),
                14 => Some(Command::SetMethod(Method::Microsoft)),
                20 => Some(Command::ConvertClipboard),
                21 => Some(Command::OpenToolkit),
                22 => Some(Command::OpenMacros),
                29 => Some(Command::CheckUpdate),
                30 => Some(Command::ElevateAdmin),
                99 => Some(Command::Quit),
                _ => None,
            }
        })();
        unsafe {
            DestroyMenu(menu);
            PostMessageW(owner, 0, 0, 0);
        }
        command
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        self.remove();
    }
}

pub(crate) fn show(owner: Handle) {
    unsafe {
        crate::win32::ShowWindow(owner, 9);
        SetForegroundWindow(owner);
    }
}

pub(crate) struct Icon(pub Handle);

impl Icon {
    pub(crate) fn new(enabled: bool) -> io::Result<Self> {
        const SIZE: usize = 32;
        let pixels = render_badge(enabled);
        let header = BitmapInfoHeader {
            size: std::mem::size_of::<BitmapInfoHeader>() as u32,
            width: SIZE as i32,
            height: -(SIZE as i32), // top-down DIB
            planes: 1,
            bit_count: 32,
            compression: 0, // BI_RGB
            size_image: 0,
            x_pels: 0,
            y_pels: 0,
            clr_used: 0,
            clr_important: 0,
        };
        let mut bits: *mut c_void = ptr::null_mut();
        let color = unsafe { CreateDIBSection(NULL, &header, 0, &mut bits, NULL, 0) };
        if color.is_null() || bits.is_null() {
            if !color.is_null() {
                unsafe {
                    DeleteObject(color);
                }
            }
            return Err(io::Error::last_os_error());
        }
        unsafe {
            ptr::copy_nonoverlapping(pixels.as_ptr(), bits.cast::<u32>(), pixels.len());
        }
        let mask_bytes = [0u8; SIZE * (SIZE / 8)];
        let mask =
            unsafe { CreateBitmap(SIZE as i32, SIZE as i32, 1, 1, mask_bytes.as_ptr().cast()) };
        if mask.is_null() {
            unsafe {
                DeleteObject(color);
            }
            return Err(io::Error::last_os_error());
        }
        let info = IconInfo {
            is_icon: 1,
            x_hotspot: 0,
            y_hotspot: 0,
            mask,
            color,
        };
        let handle = unsafe { CreateIconIndirect(&info) };
        unsafe {
            DeleteObject(mask);
            DeleteObject(color);
        }
        if handle.is_null() {
            Err(io::Error::last_os_error())
        } else {
            Ok(Self(handle))
        }
    }
}

impl Drop for Icon {
    fn drop(&mut self) {
        unsafe {
            DestroyIcon(self.0);
        }
    }
}

fn render_badge(enabled: bool) -> [u32; 32 * 32] {
    const SIZE: usize = 32;
    let mut out = [0u32; SIZE * SIZE];
    let (top, bot, rim) = if enabled {
        (
            (239.0f32, 68.0, 68.0),
            (185.0f32, 28.0, 28.0),
            (153.0f32, 27.0, 27.0),
        )
    } else {
        (
            (59.0f32, 130.0, 246.0),
            (29.0f32, 78.0, 216.0),
            (30.0f32, 64.0, 175.0),
        )
    };

    for y in 0..SIZE {
        for x in 0..SIZE {
            let mut r_acc = 0.0f32;
            let mut g_acc = 0.0f32;
            let mut b_acc = 0.0f32;
            let mut a_acc = 0.0f32;

            for sy in 0..4 {
                for sx in 0..4 {
                    let px = x as f32 + (sx as f32 + 0.5) * 0.25;
                    let py = y as f32 + (sy as f32 + 0.5) * 0.25;
                    let d = sd_rounded_box(px - 16.0, py - 16.0, 14.5, 14.5, 6.5);
                    if d <= 0.0 {
                        let t = (py / 32.0).clamp(0.0, 1.0);
                        let (mut r, mut g, mut b) = if d > -1.2 {
                            rim
                        } else {
                            (
                                top.0 + (bot.0 - top.0) * t,
                                top.1 + (bot.1 - top.1) * t,
                                top.2 + (bot.2 - top.2) * t,
                            )
                        };
                        let in_glyph = if enabled {
                            glyph_v(px, py)
                        } else {
                            glyph_e(px, py)
                        };
                        if in_glyph {
                            r = 255.0;
                            g = 255.0;
                            b = 255.0;
                        }
                        r_acc += r;
                        g_acc += g;
                        b_acc += b;
                        a_acc += 1.0;
                    }
                }
            }
            if a_acc > 0.0 {
                let alpha = (a_acc / 16.0).clamp(0.0, 1.0);
                let r = ((r_acc / 16.0).round() as u32).min(255);
                let g = ((g_acc / 16.0).round() as u32).min(255);
                let b = ((b_acc / 16.0).round() as u32).min(255);
                let a = ((alpha * 255.0).round() as u32).min(255);
                out[y * SIZE + x] = (a << 24) | (r << 16) | (g << 8) | b;
            }
        }
    }
    out
}

fn sd_rounded_box(px: f32, py: f32, bx: f32, by: f32, radius: f32) -> f32 {
    let qx = px.abs() - bx + radius;
    let qy = py.abs() - by + radius;
    let outside = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt();
    let inside = qx.max(qy).min(0.0);
    outside + inside - radius
}

fn dist_segment(px: f32, py: f32, ax: f32, ay: f32, bx: f32, by: f32) -> f32 {
    let pax = px - ax;
    let pay = py - ay;
    let bax = bx - ax;
    let bay = by - ay;
    let h = ((pax * bax + pay * bay) / (bax * bax + bay * bay)).clamp(0.0, 1.0);
    let dx = pax - bax * h;
    let dy = pay - bay * h;
    (dx * dx + dy * dy).sqrt()
}

fn glyph_v(x: f32, y: f32) -> bool {
    if !(7.5..=24.5).contains(&y) {
        return false;
    }
    let left = dist_segment(x, y, 9.6, 8.8, 16.0, 23.4);
    let right = dist_segment(x, y, 22.4, 8.8, 16.0, 23.4);
    left.min(right) <= 2.15
}

fn glyph_e(x: f32, y: f32) -> bool {
    let stem = (9.5..=13.3).contains(&x) && (8.0..=24.0).contains(&y);
    let top = (9.5..=22.5).contains(&x) && (8.0..=11.4).contains(&y);
    let mid = (9.5..=20.8).contains(&x) && (14.3..=17.5).contains(&y);
    let bot = (9.5..=22.5).contains(&x) && (20.6..=24.0).contains(&y);
    stem || top || mid || bot
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tray_has_distinct_native_icons_for_english_and_vietnamese() {
        assert_ne!(render_badge(true), render_badge(false));
        assert_ne!(Icon::new(true).unwrap().0, NULL);
        assert_ne!(Icon::new(false).unwrap().0, NULL);
    }

    #[test]
    fn tray_left_click_toggles_and_double_click_opens_panel() {
        let state = MenuState {
            enabled: true,
            method: Method::Telex,
            spell_check: true,
            smart_switch: true,
            elevated: false,
        };
        assert_eq!(
            Tray::command(NULL, WM_LBUTTONDOWN as isize, state),
            Some(Command::Toggle)
        );
        // WM_LBUTTONUP (0x0202) must be ignored so double-click doesn't toggle a 3rd time!
        assert_eq!(Tray::command(NULL, 0x0202, state), None);
        assert_eq!(
            Tray::command(NULL, WM_LBUTTONDBLCLK as isize, state),
            Some(Command::OpenFromDoubleClick)
        );
    }
}
