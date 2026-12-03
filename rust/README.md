# UniKey Rust Workspace

Xem tài liệu đầy đủ tại [README.md](../README.md).

## Lệnh phát triển nhanh (Windows)

```powershell
# Kiểm tra định dạng, lint và chạy toàn bộ test
cargo fmt --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace

# Biên dịch bản phát hành đơn tệp unikey-rust.exe
cargo build --release -p unikey-windows
.\target\release\unikey-rust.exe

# Công cụ chuyển mã dòng lệnh uvconv
cargo build --release -p uvconv
.\target\release\uvconv.exe --list
.\target\release\uvconv.exe input.txt -f VNI-WIN -t UTF-8 -o output.txt
.\target\release\uvconv.exe input.rtf --rtf -f VNI-WIN -o output.rtf
.\target\release\uvconv.exe --clipboard -f VNI-WIN
```

## Mô-đun Windows TSF IME (`unikey_tsf.dll`)

`target\release\unikey_tsf.dll` cung cấp dịch vụ văn bản Windows TSF (`ITfTextInputProcessorEx`) dùng chung `unikey-core` và đồng bộ cài đặt từ `HKCU\Software\UniKeyRust` (hỗ trợ cả định dạng `UKRP\x01` và `UKRP\x02`).

```powershell
# Đăng ký / gỡ đăng ký (chạy PowerShell quyền Administrator)
regsvr32 .\target\release\unikey_tsf.dll
regsvr32 /u .\target\release\unikey_tsf.dll
```
