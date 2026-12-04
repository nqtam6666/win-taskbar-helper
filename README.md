# win-taskbar-helper

[English version (README_EN.md)](./README_EN.md)

Tiện ích Windows 10 siêu nhẹ viết bằng Rust, chạy ngầm không tốn tài nguyên.

## Tính năng
- **`Ctrl + Click` vào đồng hồ Taskbar**: Chuyển nhanh qua lại giữa các thiết bị phát âm thanh (Loa / Tai nghe) kèm thông báo nhỏ tự tắt.
- **Hiển thị Ngày + Giờ trên 1 dòng (Small Taskbar)**: Tự động cập nhật `sTimeFormat` (`hh:mm:ss tt | ddd, MMM dd yyyy`) khi qua ngày mới mà không cần Windhawk hay inject DLL.
- **Căn giữa Taskbar (Native CenterTaskbar)**: Tự động căn giữa các icon trên Taskbar qua Windows UI Automation và tự khôi phục ngay khi `explorer.exe` khởi động lại hoặc crash.
- **Single Instance**: Chỉ cho phép duy nhất 1 tiến trình chạy ngầm.

## Tự biên dịch (Build)
```bash
cargo build --release
```
File thực thi sau khi build nằm tại `target/release/taskbar_helper.exe`.
