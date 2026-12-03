use std::fs::{self, File, Metadata, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

pub(crate) fn write_file(
    path: &Path,
    convert: impl FnOnce(&mut dyn Write) -> io::Result<()>,
) -> io::Result<()> {
    let name = path
        .file_name()
        .ok_or_else(|| super::invalid("invalid output filename"))?;
    let parent = fs::canonicalize(
        path.parent()
            .filter(|dir| !dir.as_os_str().is_empty())
            .unwrap_or(Path::new(".")),
    )?;
    let destination = parent.join(name);
    let metadata = target_metadata(&destination)?;
    let (mut staging, mut file) = Staging::create(&parent)?;
    convert(&mut file)?;
    #[cfg(unix)]
    if let Some(info) = &metadata {
        file.set_permissions(info.permissions())?;
    }
    file.sync_all()?;
    drop(file);

    // Re-check the destination after conversion so ordinary concurrent edits are detected.
    let current = target_metadata(&destination)?;
    if !same_metadata(metadata.as_ref(), current.as_ref()) {
        staging.keep = true;
        return Err(io::Error::other(format!(
            "output changed during conversion; result kept at {}",
            staging.path.display()
        )));
    }
    if let Err(error) = commit(&staging.path, &destination, metadata.is_some()) {
        staging.keep = true;
        return Err(io::Error::new(
            error.kind(),
            format!(
                "{error}; converted data location: {}",
                staging.path.display()
            ),
        ));
    }
    #[cfg(unix)]
    File::open(parent)?.sync_all().map_err(|e| {
        io::Error::other(format!("output replaced, but directory sync failed: {e}"))
    })?;
    Ok(())
}

fn same_metadata(before: Option<&Metadata>, after: Option<&Metadata>) -> bool {
    match (before, after) {
        (None, None) => true,
        (Some(before), Some(after)) => {
            before.len() == after.len() && before.modified().ok() == after.modified().ok()
        }
        _ => false,
    }
}

fn target_metadata(path: &Path) -> io::Result<Option<Metadata>> {
    let metadata = match fs::symlink_metadata(path) {
        Ok(data) => data,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    if !metadata.is_file() || is_reparse_point(&metadata) {
        return Err(super::invalid(
            "output must be a regular file, without a symbolic link or reparse point",
        ));
    }
    if metadata.permissions().readonly() {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "output is read-only",
        ));
    }
    if links(path, &metadata)? > 1 {
        return Err(super::invalid("output has multiple hard links"));
    }
    Ok(Some(metadata))
}

struct Staging {
    path: PathBuf,
    keep: bool,
}

impl Staging {
    fn create(parent: &Path) -> io::Result<(Self, File)> {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_nanos());
        for _ in 0..32 {
            let index = NEXT.fetch_add(1, Ordering::Relaxed);
            let path = parent.join(format!(
                ".uvconv-{}-{nonce:x}-{index:x}.tmp",
                std::process::id()
            ));
            let mut options = OpenOptions::new();
            options.write(true).create_new(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                options.mode(0o600);
            }
            match options.open(&path) {
                Ok(file) => return Ok((Self { path, keep: false }, file)),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                Err(error) => return Err(error),
            }
        }
        Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "unable to reserve a temporary output file",
        ))
    }
}

impl Drop for Staging {
    fn drop(&mut self) {
        if !self.keep {
            let _ = fs::remove_file(&self.path);
        }
    }
}

fn commit(staging: &Path, path: &Path, exists: bool) -> io::Result<()> {
    if !exists {
        // A new file must not replace a destination created during conversion.
        return fs::hard_link(staging, path);
    }
    #[cfg(windows)]
    return windows::replace(staging, path);
    #[cfg(unix)]
    return fs::rename(staging, path);
}

#[cfg(unix)]
fn is_reparse_point(_: &Metadata) -> bool {
    false
}

#[cfg(unix)]
fn links(_: &Path, metadata: &Metadata) -> io::Result<u64> {
    use std::os::unix::fs::MetadataExt;
    Ok(metadata.nlink())
}

#[cfg(windows)]
fn is_reparse_point(metadata: &Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    metadata.file_attributes() & 0x400 != 0
}

#[cfg(windows)]
fn links(path: &Path, _: &Metadata) -> io::Result<u64> {
    windows::links(path)
}

#[cfg(windows)]
mod windows {
    use super::*;
    use std::ffi::c_void;
    use std::os::windows::{ffi::OsStrExt, io::AsRawHandle};
    use std::ptr::null_mut;

    #[repr(C)]
    #[derive(Default)]
    struct FileInformation {
        attributes: u32,
        creation: [u32; 2],
        access: [u32; 2],
        write: [u32; 2],
        volume: u32,
        size_high: u32,
        size_low: u32,
        links: u32,
        index_high: u32,
        index_low: u32,
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetFileInformationByHandle(file: *mut c_void, info: *mut FileInformation) -> i32;
        fn ReplaceFileW(
            path: *const u16,
            replacement: *const u16,
            backup: *const u16,
            flags: u32,
            exclude: *mut c_void,
            reserved: *mut c_void,
        ) -> i32;
    }

    pub(super) fn links(path: &Path) -> io::Result<u64> {
        let file = File::open(path)?;
        let mut info = FileInformation::default();
        // The handle remains open, and info matches BY_HANDLE_FILE_INFORMATION.
        if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(u64::from(info.links))
    }

    fn wide(path: &Path) -> Vec<u16> {
        path.as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect()
    }

    pub(super) fn replace(staging: &Path, destination: &Path) -> io::Result<()> {
        let backup = staging.with_extension("original");
        let (destination_w, staging_w, backup_w) =
            (wide(destination), wide(staging), wide(&backup));
        // The paths are owned, terminated UTF-16 buffers. Flags zero requires ACL preservation.
        let result = unsafe {
            ReplaceFileW(
                destination_w.as_ptr(),
                staging_w.as_ptr(),
                backup_w.as_ptr(),
                0,
                null_mut(),
                null_mut(),
            )
        };
        if result != 0 {
            return fs::remove_file(&backup).map_err(|error| {
                io::Error::other(format!(
                    "output replaced; backup {} could not be removed: {error}",
                    backup.display()
                ))
            });
        }
        let error = io::Error::last_os_error();
        if backup.exists() {
            if !destination.exists() && fs::hard_link(&backup, destination).is_ok() {
                let _ = fs::remove_file(&backup);
            } else {
                return Err(io::Error::new(
                    error.kind(),
                    format!("{error}; original backup at {}", backup.display()),
                ));
            }
        }
        Err(error)
    }
}
