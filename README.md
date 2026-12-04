# win-taskbar-helper

[English version (README_EN.md)](./README_EN.md)

Tiện ích Windows 10 siêu nhẹ viết bằng Rust, chạy ngầm không cần cài runtime hay phần mềm thứ 3.

## Tính năng
- **Chuyển nhanh thiết bị âm thanh (`Ctrl + Click` vào đồng hồ)**: Tự động nhận diện và xoay vòng qua tất cả các thiết bị phát âm thanh đang bật (Loa, Tai nghe, v.v.), kèm thông báo nhỏ tự tắt.
- **Hiển thị Ngày + Giờ trên 1 dòng (Small Taskbar)**: Tự động cập nhật `sTimeFormat` khi qua ngày mới mà không cần Windhawk hay inject DLL. Hỗ trợ tùy chỉnh định dạng tự do (ví dụ: `hh:mm:ss tt | ddd, MMM dd yyyy` hoặc `HH:mm:ss | dd/MM/yyyy`).
- **Căn giữa Taskbar (Native CenterTaskbar)**: Tự động căn giữa các icon trên Taskbar qua Windows UI Automation và tự khôi phục ngay khi `explorer.exe` khởi động lại hoặc crash.
- **Giao diện Settings Dark Mode (`Ctrl + Chuột phải` vào đồng hồ)**:
  - Bật/tắt từng chức năng tức thì bằng Toggle Switch.
  - Bật/tắt **Run at Windows Startup** (tự khởi động cùng Windows).
  - Chỉnh **Clock Format** trực tiếp và bấm **Apply**.
  - Bấm **Exit App** để thoát hẳn và tự động trả đồng hồ + Taskbar về mặc định của Windows.
- **Single Instance**: Chỉ cho phép duy nhất 1 tiến trình chạy ngầm.

## Cấu hình (`config.ini`)
File `config.ini` được tự động tạo ngay cạnh `taskbar_helper.exe`:
```ini
enable_audio_switcher=true
enable_clock_date=true
enable_center_taskbar=true
clock_format=hh:mm:ss tt | ddd, MMM dd yyyy
```

## Tự biên dịch (Build)
```bash
cargo build --release
```
File thực thi sau khi build nằm tại `target/release/taskbar_helper.exe`.
