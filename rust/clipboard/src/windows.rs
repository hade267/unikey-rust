//! Win32 clipboard adapter. Native handles stay in this module and are owned
//! by the OS only after a successful SetClipboardData call.

use crate::{Content, Input, RichText, invalid, prepare};
use std::{
    ffi::c_void,
    io,
    ptr::{self, NonNull},
    slice,
};
use unikey_encoding::{Charset, Options};

type Handle = *mut c_void;
const CF_TEXT: u32 = 1;
const CF_OEMTEXT: u32 = 7;
const CF_UNICODETEXT: u32 = 13;
const CF_LOCALE: u32 = 16;
const GMEM_MOVEABLE: u32 = 2;
const MAX_BYTES: usize = unikey_rtf::MAX_DOCUMENT_BYTES;

#[link(name = "user32")]
unsafe extern "system" {
    fn OpenClipboard(window: Handle) -> i32;
    fn CloseClipboard() -> i32;
    fn EmptyClipboard() -> i32;
    fn GetClipboardData(format: u32) -> Handle;
    fn SetClipboardData(format: u32, handle: Handle) -> Handle;
    fn GetClipboardSequenceNumber() -> u32;
    fn EnumClipboardFormats(format: u32) -> u32;
    fn RegisterClipboardFormatW(name: *const u16) -> u32;
    fn CreateWindowExW(
        ex_style: u32,
        class: *const u16,
        name: *const u16,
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
    fn DestroyWindow(window: Handle) -> i32;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GlobalAlloc(flags: u32, bytes: usize) -> Handle;
    fn GlobalFree(handle: Handle) -> Handle;
    fn GlobalSize(handle: Handle) -> usize;
    fn GlobalLock(handle: Handle) -> Handle;
    fn GlobalUnlock(handle: Handle) -> i32;
    fn SetLastError(code: u32);
}

#[derive(Clone, Copy)]
pub enum Mode {
    Plain,
    Rich,
    Extract,
}

enum SnapshotData {
    Unicode(Vec<u16>, bool),
    Encoded(Vec<u8>, Charset),
    Rich(Vec<u8>, Option<Charset>, RichText),
}

pub struct Snapshot {
    sequence: u32,
    data: SnapshotData,
}

impl Snapshot {
    pub fn prepare(&self, options: Options) -> io::Result<Content> {
        let utf16;
        let input = match &self.data {
            SnapshotData::Unicode(text, false) => Input::Unicode(text),
            SnapshotData::Unicode(text, true) => {
                utf16 = [0xff, 0xfe]
                    .into_iter()
                    .chain(text.iter().flat_map(|unit| unit.to_le_bytes()))
                    .collect::<Vec<_>>();
                Input::Encoded {
                    data: &utf16,
                    source: Charset::UnicodeComposite,
                }
            }
            SnapshotData::Encoded(data, source) => Input::Encoded {
                data,
                source: *source,
            },
            SnapshotData::Rich(data, source, mode) => Input::Rtf {
                data,
                source: *source,
                mode: *mode,
            },
        };
        prepare(input, options)
    }
}

pub struct Clipboard {
    window: NonNull<c_void>,
    rtf_format: u32,
}

impl Clipboard {
    /// Create a hidden owner on the current thread. No clipboard reads or writes
    /// take place until snapshot or publish is called explicitly.
    pub fn new() -> io::Result<Self> {
        let class: Vec<u16> = "STATIC\0".encode_utf16().collect();
        let name: Vec<u16> = "Rich Text Format\0".encode_utf16().collect();
        // The class and format names are NUL terminated across both calls.
        let rtf_format = unsafe { RegisterClipboardFormatW(name.as_ptr()) };
        if rtf_format == 0 {
            return Err(io::Error::last_os_error());
        }
        // A built-in STATIC window with no WS_VISIBLE is sufficient as owner.
        let window = unsafe {
            CreateWindowExW(
                0,
                class.as_ptr(),
                ptr::null(),
                0,
                0,
                0,
                0,
                0,
                ptr::null_mut(),
                ptr::null_mut(),
                ptr::null_mut(),
                ptr::null(),
            )
        };
        let window = NonNull::new(window).ok_or_else(io::Error::last_os_error)?;
        Ok(Self { window, rtf_format })
    }

    pub fn snapshot(&self, mode: Mode, source: Option<Charset>) -> io::Result<Snapshot> {
        let open = Open::new(self)?;
        let data = match mode {
            Mode::Rich | Mode::Extract => {
                let mut data = open.read(self.rtf_format)?;
                while data.last() == Some(&0) {
                    data.pop();
                }
                let mode = if matches!(mode, Mode::Rich) {
                    RichText::Retain
                } else {
                    RichText::Extract
                };
                SnapshotData::Rich(data, source, mode)
            }
            Mode::Plain => match source {
                None | Some(Charset::Utf8 | Charset::Unicode | Charset::UnicodeComposite) => {
                    let data = open.read(CF_UNICODETEXT)?;
                    let text = unicode_units(&data)?;
                    SnapshotData::Unicode(text, source == Some(Charset::UnicodeComposite))
                }
                Some(source) => {
                    let mut data = open.read(CF_TEXT)?;
                    let end = data
                        .iter()
                        .position(|&byte| byte == 0)
                        .ok_or_else(|| invalid("CF_TEXT is not NUL terminated"))?;
                    data.truncate(end);
                    SnapshotData::Encoded(data, source)
                }
            },
        };
        // Delayed rendering can advance the sequence while GetClipboardData runs.
        let sequence = open.sequence()?;
        Ok(Snapshot { sequence, data })
    }

    /// Publish only if the snapshot still describes the current clipboard.
    /// Unknown formats are refused because their handles cannot be backed up safely.
    pub fn publish(&self, snapshot: &Snapshot, content: &Content) -> io::Result<()> {
        let plain = content
            .text
            .iter()
            .copied()
            .chain([0])
            .flat_map(u16::to_le_bytes)
            .collect::<Vec<_>>();
        let mut output = vec![(CF_UNICODETEXT, Allocation::copy(&plain)?)];
        if let Some(rtf) = &content.rtf {
            let mut rtf = rtf.clone();
            rtf.push(0);
            output.push((self.rtf_format, Allocation::copy(&rtf)?));
        }
        let open = Open::new(self)?;
        if open.sequence()? != snapshot.sequence {
            return Err(io::Error::other(
                "clipboard changed during conversion; try again",
            ));
        }
        if matches!(&snapshot.data, SnapshotData::Unicode(original, false) if *original == content.text)
            && content.rtf.is_none()
        {
            return Ok(());
        }
        let mut backup = Vec::new();
        for format in open.formats()? {
            if !matches!(format, CF_TEXT | CF_OEMTEXT | CF_UNICODETEXT | CF_LOCALE)
                && format != self.rtf_format
            {
                return Err(io::Error::other(
                    "clipboard also contains another format; use -o to convert a copy",
                ));
            }
            backup.push((format, Allocation::copy(&open.read(format)?)?));
        }
        if open.sequence()? != snapshot.sequence {
            return Err(io::Error::other(
                "clipboard changed while preparing the backup; try again",
            ));
        }
        open.clear()?;
        if let Err(error) = open.write_all(output) {
            let rollback = open.clear().and_then(|()| open.write_all(backup));
            return match rollback {
                Ok(()) => Err(io::Error::other(format!(
                    "clipboard conversion could not be published; original restored: {error}"
                ))),
                Err(rollback_error) => Err(io::Error::other(format!(
                    "clipboard publication failed: {error}; could not restore original: {rollback_error}"
                ))),
            };
        }
        Ok(())
    }
}

impl Drop for Clipboard {
    fn drop(&mut self) {
        // The owner was created on this thread and owns no children.
        unsafe {
            DestroyWindow(self.window.as_ptr());
        }
    }
}

struct Open<'a>(&'a Clipboard);

impl<'a> Open<'a> {
    fn new(clipboard: &'a Clipboard) -> io::Result<Self> {
        // A live owner window is required for EmptyClipboard followed by SetClipboardData.
        if unsafe { OpenClipboard(clipboard.window.as_ptr()) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(Self(clipboard))
    }

    fn sequence(&self) -> io::Result<u32> {
        let seq = unsafe { GetClipboardSequenceNumber() };
        if seq == 0 {
            return Err(io::Error::other("clipboard sequence number is unavailable"));
        }
        Ok(seq)
    }

    fn formats(&self) -> io::Result<Vec<u32>> {
        let mut formats = Vec::new();
        let mut id = 0;
        loop {
            // EnumClipboardFormats returns zero at end and on error.
            unsafe {
                SetLastError(0);
            }
            id = unsafe { EnumClipboardFormats(id) };
            if id == 0 {
                let error = io::Error::last_os_error();
                return if error.raw_os_error() == Some(0) {
                    Ok(formats)
                } else {
                    Err(error)
                };
            }
            formats.push(id);
        }
    }

    fn read(&self, format: u32) -> io::Result<Vec<u8>> {
        let handle = unsafe { GetClipboardData(format) };
        let handle = NonNull::new(handle)
            .ok_or_else(|| io::Error::other(format!("clipboard format {format} is unavailable")))?;
        let size = unsafe { GlobalSize(handle.as_ptr()) };
        if size == 0 || size > MAX_BYTES {
            return Err(invalid("clipboard format is empty or too large"));
        }
        let lock = Locked::new(handle)?;
        // The format is backed by a movable memory block. The clipboard remains
        // open and the handle remains locked until the copy completes.
        Ok(unsafe { slice::from_raw_parts(lock.bytes.as_ptr(), size) }.to_vec())
    }

    fn clear(&self) -> io::Result<()> {
        if unsafe { EmptyClipboard() } != 0 {
            Ok(())
        } else {
            Err(io::Error::last_os_error())
        }
    }

    fn write_all(&self, formats: Vec<(u32, Allocation)>) -> io::Result<()> {
        for (format, data) in formats {
            // GlobalUnlock has already run. On failure Rust still owns data.
            if unsafe { SetClipboardData(format, data.0.as_ptr()) }.is_null() {
                return Err(io::Error::last_os_error());
            }
            std::mem::forget(data);
        }
        Ok(())
    }
}

impl Drop for Open<'_> {
    fn drop(&mut self) {
        // Each successful OpenClipboard call is closed on its opening thread.
        let _owner = self.0;
        unsafe {
            CloseClipboard();
        }
    }
}

struct Allocation(NonNull<c_void>);

impl Allocation {
    fn copy(data: &[u8]) -> io::Result<Self> {
        if data.is_empty() || data.len() > MAX_BYTES {
            return Err(invalid("clipboard allocation size is out of range"));
        }
        let handle = unsafe { GlobalAlloc(GMEM_MOVEABLE, data.len()) };
        let result = Self(NonNull::new(handle).ok_or_else(io::Error::last_os_error)?);
        let lock = Locked::new(result.0)?;
        // This is a fresh, writable allocation of at least data.len() bytes.
        unsafe {
            ptr::copy_nonoverlapping(data.as_ptr(), lock.bytes.as_ptr(), data.len());
        }
        Ok(result)
    }
}

impl Drop for Allocation {
    fn drop(&mut self) {
        unsafe {
            GlobalFree(self.0.as_ptr());
        }
    }
}

struct Locked {
    handle: NonNull<c_void>,
    bytes: NonNull<u8>,
}

impl Locked {
    fn new(handle: NonNull<c_void>) -> io::Result<Self> {
        let bytes = unsafe { GlobalLock(handle.as_ptr()) }.cast::<u8>();
        Ok(Self {
            handle,
            bytes: NonNull::new(bytes).ok_or_else(io::Error::last_os_error)?,
        })
    }
}

impl Drop for Locked {
    fn drop(&mut self) {
        // Zero can mean the final lock was released, not failure.
        unsafe {
            GlobalUnlock(self.handle.as_ptr());
        }
    }
}

fn unicode_units(bytes: &[u8]) -> io::Result<Vec<u16>> {
    let mut result = Vec::new();
    for &pair in bytes.as_chunks::<2>().0 {
        let unit = u16::from_le_bytes(pair);
        if unit == 0 {
            return Ok(result);
        }
        result.push(unit);
    }
    Err(invalid("CF_UNICODETEXT is not NUL terminated"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use unikey_encoding::LetterCase;

    #[link(name = "user32")]
    unsafe extern "system" {
        fn GetProcessWindowStation() -> Handle;
        fn CreateWindowStationW(
            name: *const u16,
            flags: u32,
            access: u32,
            security: *const c_void,
        ) -> Handle;
        fn SetProcessWindowStation(station: Handle) -> i32;
        fn CloseWindowStation(station: Handle) -> i32;
        fn GetThreadDesktop(thread: u32) -> Handle;
        fn CreateDesktopW(
            name: *const u16,
            device: *const u16,
            devmode: *const c_void,
            flags: u32,
            access: u32,
            security: *const c_void,
        ) -> Handle;
        fn SetThreadDesktop(desktop: Handle) -> i32;
        fn CloseDesktop(desktop: Handle) -> i32;
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentThreadId() -> u32;
    }

    struct PrivateDesktop {
        old_station: Handle,
        old_desktop: Handle,
        station: NonNull<c_void>,
        desktop: Option<NonNull<c_void>>,
    }

    impl PrivateDesktop {
        fn new() -> io::Result<Self> {
            // A nameless window station is separate from the interactive station.
            let old_station = unsafe { GetProcessWindowStation() };
            let old_desktop = unsafe { GetThreadDesktop(GetCurrentThreadId()) };
            let new = unsafe { CreateWindowStationW(ptr::null(), 0, 0x37f, ptr::null()) };
            let station = NonNull::new(new).ok_or_else(io::Error::last_os_error)?;
            let mut context = Self {
                old_station,
                old_desktop,
                station,
                desktop: None,
            };
            if unsafe { SetProcessWindowStation(new) } == 0
                || unsafe { GetProcessWindowStation() } != new
            {
                return Err(io::Error::last_os_error());
            }
            let name = "UniKeyClipboardTest\0".encode_utf16().collect::<Vec<_>>();
            let desktop = unsafe {
                CreateDesktopW(
                    name.as_ptr(),
                    ptr::null(),
                    ptr::null(),
                    0,
                    0x1ff,
                    ptr::null(),
                )
            };
            context.desktop = Some(NonNull::new(desktop).ok_or_else(io::Error::last_os_error)?);
            if unsafe { SetThreadDesktop(desktop) } == 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(context)
        }
    }

    impl Drop for PrivateDesktop {
        fn drop(&mut self) {
            // The clipboard window is destroyed before this scope ends.
            unsafe {
                if let Some(desktop) = self.desktop {
                    SetThreadDesktop(self.old_desktop);
                    CloseDesktop(desktop.as_ptr());
                }
                SetProcessWindowStation(self.old_station);
                CloseWindowStation(self.station.as_ptr());
            }
        }
    }

    fn seed(clipboard: &Clipboard, formats: &[(u32, &[u8])]) {
        let open = Open::new(clipboard).unwrap();
        open.clear().unwrap();
        open.write_all(
            formats
                .iter()
                .map(|&(format, bytes)| (format, Allocation::copy(bytes).unwrap()))
                .collect(),
        )
        .unwrap();
    }

    #[test]
    fn clipboard_preserves_unchanged_text_and_rejects_a_stale_snapshot() {
        let _isolated =
            PrivateDesktop::new().expect("test needs its own window station and desktop");
        let clipboard = Clipboard::new().unwrap();
        let text = "Việt Nam";
        let bytes: Vec<_> = text
            .encode_utf16()
            .chain([0])
            .flat_map(u16::to_le_bytes)
            .collect();
        seed(&clipboard, &[(CF_UNICODETEXT, &bytes)]);
        let snapshot = clipboard.snapshot(Mode::Plain, None).unwrap();
        let unchanged = snapshot.prepare(Options::default()).unwrap();
        clipboard.publish(&snapshot, &unchanged).unwrap();
        assert_eq!(
            clipboard.snapshot(Mode::Plain, None).unwrap().sequence,
            snapshot.sequence
        );

        let upper = snapshot
            .prepare(Options {
                case: LetterCase::Upper,
                ..Options::default()
            })
            .unwrap();
        clipboard.publish(&snapshot, &upper).unwrap();
        let current = clipboard
            .snapshot(Mode::Plain, None)
            .unwrap()
            .prepare(Options::default())
            .unwrap();
        assert_eq!(String::from_utf16(&current.text).unwrap(), "VIỆT NAM");
        assert!(
            clipboard
                .publish(&snapshot, &unchanged)
                .unwrap_err()
                .to_string()
                .contains("changed")
        );

        let rich = br"{\rtf1{\b Vie^.t} Nam}";
        seed(&clipboard, &[(clipboard.rtf_format, rich)]);
        let rich_snapshot = clipboard.snapshot(Mode::Rich, Some(Charset::Viqr)).unwrap();
        let rich_output = rich_snapshot.prepare(Options::default()).unwrap();
        clipboard.publish(&rich_snapshot, &rich_output).unwrap();
        let expected = "Việt Nam".encode_utf16().collect::<Vec<_>>();
        let plain = clipboard
            .snapshot(Mode::Plain, None)
            .unwrap()
            .prepare(Options::default())
            .unwrap();
        assert_eq!(plain.text, expected);
        let converted = clipboard
            .snapshot(Mode::Extract, None)
            .unwrap()
            .prepare(Options::default())
            .unwrap();
        assert_eq!(converted.text, expected);

        let extra_name = "UniKeyClipboardTestExtra\0"
            .encode_utf16()
            .collect::<Vec<_>>();
        let extra_format = unsafe { RegisterClipboardFormatW(extra_name.as_ptr()) };
        assert_ne!(extra_format, 0);
        seed(
            &clipboard,
            &[
                (CF_UNICODETEXT, &bytes),
                (extra_format, b"keep this format"),
            ],
        );
        let snapshot = clipboard.snapshot(Mode::Plain, None).unwrap();
        let upper = snapshot
            .prepare(Options {
                case: LetterCase::Upper,
                ..Options::default()
            })
            .unwrap();
        assert!(
            clipboard
                .publish(&snapshot, &upper)
                .unwrap_err()
                .to_string()
                .contains("another format")
        );
        let open = Open::new(&clipboard).unwrap();
        assert!(
            open.read(extra_format)
                .unwrap()
                .starts_with(b"keep this format")
        );
        assert_eq!(
            unicode_units(&open.read(CF_UNICODETEXT).unwrap()).unwrap(),
            expected
        );
    }
}
