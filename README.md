# UniKey Rust

Bộ gõ tiếng Việt mã nguồn mở cho Windows viết hoàn toàn bằng Rust — chạy gọn trong **1 tệp `unikey-rust.exe` duy nhất** (~760 KB). Giữ trọn thao tác quen thuộc của UniKey gốc và sửa lỗi lặp chữ trên thanh địa chỉ trình duyệt.

[![CI](https://github.com/hade267/unikey-rust/actions/workflows/ci.yml/badge.svg)](https://github.com/hade267/unikey-rust/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/hade267/unikey-rust)](https://github.com/hade267/unikey-rust/releases/latest)
[![License: GPL v2](https://img.shields.io/badge/License-GPL%20v2-blue.svg)](LICENSE)

## Tính năng chính

- **Gõ dấu chuẩn UniKey** — hỗ trợ Telex, Simple Telex, VNI, VIQR, Microsoft, Keymap tùy chỉnh, kiểm tra chính tả tiếng Việt và gõ nhanh `Quick Telex`.
- **Sửa lỗi thanh địa chỉ trình duyệt** — xử lý mượt inline autocomplete trên Chrome, Edge, Brave, Firefox, Opera, Vivaldi...
- **Giao diện gọn + Auto Dark Mode** — bố cục Thu gọn / Mở rộng quen thuộc, tự đổi Sáng/Tối theo Windows 10/11.
- **Smart Switch & Loại trừ ứng dụng** — tự ghi nhớ chế độ V/E theo từng `.exe` và bỏ qua hook ở ứng dụng chỉ định.
- **Gõ tắt & Công cụ tích hợp** — sửa trực tiếp bảng gõ tắt (hỗ trợ `%date%`, `%time%`, `%datetime%`, `%year%`) và chuyển mã Clipboard.

## Bắt đầu nhanh

> Yêu cầu: **Windows 10/11 (x64)**. *(Chưa hỗ trợ Linux và macOS.)*

1. Tải **`unikey-rust.exe`** tại trang [Releases](https://github.com/hade267/unikey-rust/releases/latest).
2. Mở tệp và xác nhận quyền Administrator (UAC).
3. Nhấn `Ctrl + Shift` (hoặc `Alt + Z`) để chuyển nhanh Tiếng Việt / Tiếng Anh.

## Phím tắt

| Phím tắt | Chức năng |
| --- | --- |
| `Ctrl + Shift` / `Alt + Z` | Chuyển chế độ Tiếng Việt (V) / Tiếng Anh (E) |
| `Ctrl + Shift + F5` | Mở bảng điều khiển UniKey |
| `Ctrl + Shift + F6` | Mở Công cụ chuyển mã Clipboard |
| `Ctrl + Shift + F9` | Chuyển mã nhanh Clipboard |
| `Esc` | Khôi phục phím thô của từ đang gõ (`hòa` -> `hoaf`) |

## Tự biên dịch

Yêu cầu [Rust](https://www.rust-lang.org/) (`stable`, target `x86_64-pc-windows-gnu`):

```powershell
cd rust
cargo test --workspace
cargo build --release -p unikey-windows
# Tệp đầu ra: rust\target\release\unikey-rust.exe
```

Xem chi tiết kiến trúc crate, CLI `uvconv` và TSF IME tại [rust/README.md](rust/README.md). Lịch sử thay đổi xem tại [CHANGELOG.md](CHANGELOG.md).

## Giấy phép

Phát hành theo [GNU GPL v2.0](LICENSE). Thuật toán gõ và bảng mã tiếng Việt kế thừa/tham chiếu từ dự án gốc **UniKey** của tác giả **Phạm Kim Long**.
