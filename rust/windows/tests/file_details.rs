#![cfg(windows)]

use std::process::Command;

#[test]
fn windows_reads_product_and_numeric_versions_from_the_built_executable() {
    let output = Command::new("powershell.exe")
        .args([
            "-NoProfile", "-NonInteractive", "-Command",
            "[Console]::OutputEncoding=[Text.UTF8Encoding]::new($false); $v=[Diagnostics.FileVersionInfo]::GetVersionInfo($env:UNIKEY_TEST_EXE); $v.FileDescription; $v.ProductName; $v.FileVersion; $v.ProductVersion; $v.LegalCopyright; $v.OriginalFilename; ('{0}.{1}.{2}.{3}' -f $v.FileMajorPart,$v.FileMinorPart,$v.FileBuildPart,$v.FilePrivatePart); $v.Language",
        ])
        .env("UNIKEY_TEST_EXE", env!("CARGO_BIN_EXE_unikey-rust"))
        .output().unwrap();
    assert!(output.status.success(), "{output:?}");
    let text = String::from_utf8(output.stdout).unwrap();
    let fields: Vec<_> = text.lines().collect();
    assert_eq!(fields.len(), 8, "missing Windows file details: {text:?}");
    assert_eq!(fields[0], "UniKey Rust Vietnamese Input Method");
    assert_eq!(fields[1], "UniKey Rust");
    assert_eq!(fields[2], env!("CARGO_PKG_VERSION"));
    assert_eq!(fields[3], env!("CARGO_PKG_VERSION"));
    assert!(fields[4].contains("Phạm Kim Long") && fields[4].contains("GPL v2"));
    assert_eq!(fields[5], "unikey-rust.exe");
    assert_eq!(
        fields[6],
        concat!(
            env!("CARGO_PKG_VERSION_MAJOR"),
            ".",
            env!("CARGO_PKG_VERSION_MINOR"),
            ".",
            env!("CARGO_PKG_VERSION_PATCH"),
            ".0"
        )
    );
    assert!(!fields[7].is_empty());
}
