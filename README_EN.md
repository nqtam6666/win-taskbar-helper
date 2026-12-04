# win-taskbar-helper

[Phiên bản tiếng Việt (README.md)](./README.md)

Lightweight native Windows 10 taskbar utility written in Rust.

## Features
- **Ctrl + Click on Taskbar Clock**: Instantly toggle between preferred audio output devices (with a brief non-intrusive toast notification).
- **1-Line Date & Time on Small Taskbar**: Automatically keeps `sTimeFormat` updated with the current date (`hh:mm:ss tt | ddd, MMM dd yyyy`) at midnight without DLL injection.
- **Native Center Taskbar**: Automatically centers taskbar icons via Windows UI Automation and recovers seamlessly if `explorer.exe` restarts or crashes.
- **Single Instance**: Enforces a single background process via a named Windows mutex.

## Build
```bash
cargo build --release
```
The compiled binary is output to `target/release/taskbar_helper.exe`.
