# win-taskbar-helper

[Phiên bản tiếng Việt (README.md)](./README.md)

Lightweight native Windows 10 taskbar utility written in Rust, with zero external runtime dependencies.

## Features
- **Quick Audio Output Switcher (`Ctrl + Left-Click` on clock)**: Automatically detects and cycles through all active playback devices (Speakers, Headsets, etc.) with a brief non-intrusive toast notification.
- **1-Line Date & Time on Small Taskbar**: Automatically keeps `sTimeFormat` updated at midnight without Windhawk or DLL injection. Supports custom formats (e.g., `hh:mm:ss tt | ddd, MMM dd yyyy` or `HH:mm:ss | dd/MM/yyyy`).
- **Native Center Taskbar**: Automatically centers taskbar icons via Windows UI Automation and recovers seamlessly if `explorer.exe` restarts or crashes.
- **Dark Mode Settings UI (`Ctrl + Right-Click` on clock)**:
  - Toggle each feature on/off instantly via modern toggle switches.
  - Toggle **Run at Windows Startup**.
  - Customize **Clock Format** live with **Apply**.
  - **Exit App** cleanly restores the default Windows clock format and taskbar alignment.
- **Single Instance**: Enforces a single background process via a named Windows mutex.

## Configuration (`config.ini`)
`config.ini` is automatically created next to `taskbar_helper.exe`:
```ini
enable_audio_switcher=true
enable_clock_date=true
enable_center_taskbar=true
clock_format=hh:mm:ss tt | ddd, MMM dd yyyy
```

## Build
```bash
cargo build --release
```
The compiled binary is output to `target/release/taskbar_helper.exe`.
