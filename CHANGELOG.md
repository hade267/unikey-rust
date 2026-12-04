# Changelog

Mọi thay đổi đáng chú ý của **UniKey Rust** đều được ghi nhận tại tệp này.
Định dạng theo [Keep a Changelog](https://keepachangelog.com/vi/1.1.0/) và tuân thủ [Semantic Versioning](https://semver.org/).

## [0.1.4] - 2026-12-04

### Sửa lỗi
- Giữ nguyên chữ thường sau khi chủ động bỏ dấu bằng phím lặp (`aaa → aa`): Space không còn khôi phục thành `aaa `. Áp dụng cho dấu mũ, dấu móc và đ; giữ đúng trạng thái khi Backspace qua dấu phân cách.
- Kiểm thử hồi quy xác nhận từ tiếng Anh `cooks` vẫn tự khôi phục đúng khi nhấn Space.

## [0.1.3] - 2026-12-04

### Sửa lỗi
- Bổ sung thông tin Windows File Details trong EXE: mô tả, tên sản phẩm, phiên bản tự lấy từ Cargo, tên tệp gốc và ghi công/GPL v2.

## [0.1.2] - 2026-12-04

### Thêm mới
- Nút Giấy phép trong bảng điều khiển mở rộng: toàn văn GNU GPL v2 nhúng trong EXE, ghi công Phạm Kim Long và liên kết mã nguồn.

### Sửa lỗi
- Giữ đúng lịch sử khi Backspace qua nhiều khoảng trắng hoặc dấu phân cách, tránh sửa nhầm từ trước.
- Tải và ghi bản cập nhật trên luồng nền; giao diện tiếp tục xử lý phím và phục hồi trạng thái khi tải thất bại.
- Lưu bảng gõ tắt sau khi xóa hết mục; báo lỗi ghi tệp và giữ trình soạn mở để thử lại.
- Sửa các lỗi Clippy trong kiểm tra keyboard layout và lệnh tự cập nhật; tách cổng Clippy/test trong workflow phát hành.
- Tác vụ khởi động riêng theo SID người dùng, di chuyển tác vụ cũ đúng chủ sở hữu và báo lỗi khi không xóa được tác vụ.
- Đồng bộ tùy chọn macro, Quick Telex và keymap tùy chỉnh trong TSF, bao gồm nạp ban đầu và làm mới khi thay đổi.

## [0.1.1] - 2026-12-04

### Sửa lỗi
- **Tự động cập nhật**: sửa cách truyền dấu ngoặc kép cho `cmd.exe` khi thay và mở lại tệp, tránh lỗi Windows không tìm thấy `\\`; giữ nguyên đường dẫn có khoảng trắng và ký tự đặc biệt.
- **Khởi động cùng Windows**:
  - Đăng ký tác vụ Task Scheduler bằng XML chuẩn: cho phép khởi động khi dùng pin (`DisallowStartIfOnBatteries=false`), không bị tắt khi rút sạc (`StopIfGoingOnBatteries=false`), bỏ giới hạn tắt sau 72 giờ (`ExecutionTimeLimit=PT0S`), thêm trễ đăng nhập 3 giây (`Delay=PT3S`) và gán `WorkingDirectory`.
  - Tự động nâng cấp/sửa tác vụ `UniKeyRustStartup` cũ ngay khi khởi chạy.
  - Mở lọc UIPI (`ChangeWindowMessageFilterEx`) cho thông điệp `TaskbarCreated` và bổ sung timer tự gắn lại biểu tượng khay hệ thống khi khởi động `--startup` trước lúc `explorer.exe` hoàn tất.

## [0.1.0] - 2026-12-03

### Thêm mới
- **Engine gõ tiếng Việt thuần Rust (`unikey-core`)**:
  - Hỗ trợ đầy đủ `Telex`, `Simple Telex`, `VNI`, `VIQR`, `Microsoft` và nạp `Keymap` tùy chỉnh.
  - Bộ kiểm tra chính tả theo cấu trúc âm tiết tiếng Việt `C1 - V - C2` (70 tổ hợp nguyên âm, tự động khôi phục từ không phải tiếng Việt, bỏ dấu tự do, đặt dấu kiểu mới `oà, uý` hoặc kiểu cũ `òa, úy`, `Esc` hoàn nguyên phím thô).
  - Bộ đệm lịch sử 16 từ cho phép `Backspace` qua khoảng trắng và tự căn lại vị trí dấu thanh.
  - Chế độ gõ nhanh `Quick Telex` (`cc->ch`, `gg->gi`, `kk->kh`, `nn->ng`, `pp->ph`, `qq->qu`, `tt->th`).
  - Gõ tắt thông minh (theo ngữ cảnh viết hoa/thường, tùy chọn gõ tắt khi tắt tiếng Việt) kèm biến động `%date%`, `%time%`, `%datetime%`, `%year%`.
- **Ứng dụng Windows đơn tệp (`unikey-rust.exe`)**:
  - Một file `.exe` duy nhất (~680 KB), không phụ thuộc DLL ngoài, tự động nhúng biểu tượng ứng dụng và manifest chạy quyền Administrator mặc định.
  - Giao diện chuẩn UniKey (`Thu gọn` / `Mở rộng`) có **Auto Dark Mode** theo Windows 10/11.
  - Khắc phục lỗi lặp chữ trên thanh địa chỉ trình duyệt (`Chrome`, `Edge`, `Brave`, `Firefox`, `Opera`, `Vivaldi`, ...).
  - Phím tắt giống UniKey gốc: `Ctrl+Shift`, `Alt+Z`, `Ctrl+Shift+F5` (mở bảng điều khiển), `Ctrl+Shift+F6` (mở Công cụ chuyển mã), `Ctrl+Shift+F9` (chuyển mã nhanh clipboard).
  - **Smart Switch** tự ghi nhớ chế độ V/E theo từng ứng dụng và **Danh sách loại trừ ứng dụng**.
  - Trình soạn **Bảng gõ tắt** và **Công cụ chuyển mã Clipboard** (chuyển bảng mã, chữ HOA/thường, bỏ dấu) tích hợp sẵn.
  - **Tự động cập nhật** trực tiếp qua GitHub Releases (`winhttp.dll` hệ thống).
  - Khởi động cùng Windows tương thích chế độ nâng quyền qua Task Scheduler (`/RL HIGHEST`).
- **Tiện ích bổ sung**:
  - Công cụ dòng lệnh `uvconv` chuyển mã tệp văn bản, RTF và Clipboard (`Unicode`, `TCVN3`, `VNI-WIN`, `VIQR`, `VISCII`, `VPS`, `BK HCM 1/2`, `Windows-1258`, ...).
  - Mô-đun Windows TSF IME (`unikey_tsf.dll`) đồng bộ cấu hình dùng chung qua Registry.
