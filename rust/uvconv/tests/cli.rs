use std::fs;
use std::process::Command;

#[test]
fn converts_rtf_with_styles_and_extracts_unicode_text() {
    let dir = Scratch::new();
    let path = dir.0.join("nguồn.rtf");
    let dest = dir.0.join("đích.rtf");
    fs::write(&path, br"{\rtf1{\b Vie^.t} Nam\par}").unwrap();
    let result = Command::new(env!("CARGO_BIN_EXE_uvconv"))
        .args(["--rtf", "-f", "VIQR"])
        .arg(&path)
        .arg("-o")
        .arg(&dest)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let rich = fs::read_to_string(&dest).unwrap();
    assert!(rich.contains(r"{\b "));
    assert!(!rich.contains("Vie^.t"));
    let text = Command::new(env!("CARGO_BIN_EXE_uvconv"))
        .arg("--rtf-text")
        .arg(&dest)
        .output()
        .unwrap();
    assert!(
        text.status.success(),
        "{}",
        String::from_utf8_lossy(&text.stderr)
    );
    assert_eq!(text.stdout, "Việt Nam\n".as_bytes());
}

#[test]
fn converts_in_place_without_treating_filename_as_a_command() {
    let dir = Scratch::new();
    let path = dir.0.join("Việt & Nam.txt");
    fs::write(&path, b"Vie^.t Nam").unwrap();
    let result = Command::new(env!("CARGO_BIN_EXE_uvconv"))
        .args(["-f", "VIQR", "-t", "UTF-8"])
        .arg(&path)
        .arg("-o")
        .arg(&path)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert_eq!(fs::read(&path).unwrap(), "Việt Nam".as_bytes());
}

#[test]
fn truncated_input_preserves_existing_destination() {
    let dir = Scratch::new();
    let source = dir.0.join("input.txt");
    let destination = dir.0.join("output.txt");
    fs::write(&source, b"valid prefix\xe1\xba").unwrap();
    fs::write(&destination, b"original").unwrap();
    let result = Command::new(env!("CARGO_BIN_EXE_uvconv"))
        .args(["-f", "UTF-8"])
        .arg(&source)
        .arg("-o")
        .arg(&destination)
        .output()
        .unwrap();
    assert!(!result.status.success());
    assert_eq!(fs::read(&destination).unwrap(), b"original");
    assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 2);
}

#[test]
fn rejects_multiple_hard_links_without_replacing_any_name() {
    let dir = Scratch::new();
    let source = dir.0.join("original.txt");
    let another = dir.0.join("another.txt");
    fs::write(&source, b"Vie^.t Nam").unwrap();
    fs::hard_link(&source, &another).unwrap();
    let result = Command::new(env!("CARGO_BIN_EXE_uvconv"))
        .args(["-f", "VIQR"])
        .arg(&source)
        .arg("-o")
        .arg(&another)
        .output()
        .unwrap();
    assert!(!result.status.success());
    assert_eq!(fs::read(&another).unwrap(), b"Vie^.t Nam");
    assert_eq!(fs::read(&source).unwrap(), b"Vie^.t Nam");
}

#[cfg(windows)]
#[test]
fn blocked_replacement_preserves_the_original_and_the_completed_conversion() {
    use std::os::windows::fs::OpenOptionsExt;

    let dir = Scratch::new();
    let source = dir.0.join("input.txt");
    let destination = dir.0.join("output.txt");
    fs::write(&source, b"Vie^.t").unwrap();
    fs::write(&destination, b"original").unwrap();
    let _locked = fs::OpenOptions::new()
        .read(true)
        .share_mode(1)
        .open(&destination)
        .unwrap();
    let result = Command::new(env!("CARGO_BIN_EXE_uvconv"))
        .args(["-f", "VIQR"])
        .arg(&source)
        .arg("-o")
        .arg(&destination)
        .output()
        .unwrap();
    assert!(!result.status.success());
    assert_eq!(fs::read(&destination).unwrap(), b"original");
    let completed = fs::read_dir(&dir.0)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .find(|path| path.extension().is_some_and(|ext| ext == "tmp"))
        .unwrap();
    assert_eq!(fs::read(completed).unwrap(), "Việt".as_bytes());
}

struct Scratch(std::path::PathBuf);

impl Scratch {
    fn new() -> Self {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("uvconv-test-{}-{id}", std::process::id()));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        if let Ok(entries) = fs::read_dir(&self.0) {
            for entry in entries.flatten() {
                let _ = fs::remove_file(entry.path());
            }
        }
        let _ = fs::remove_dir(&self.0);
    }
}
