#![windows_subsystem = "windows"]

use std::ffi::OsString;
use std::fs;
use std::os::windows::ffi::OsStringExt;
use std::path::PathBuf;
use std::ptr::null;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::{Mutex, OnceLock};

use windows::core::{GUID, HRESULT, PCWSTR, PWSTR};
use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute};
use windows::Win32::Graphics::Gdi::{
    CreateFontW, CreatePen, CreateSolidBrush, DeleteObject, DrawTextW, FillRect, HBRUSH, HFONT,
    LineTo, MoveToEx, PS_SOLID, RoundRect, SelectObject, SetBkColor, SetBkMode, SetTextColor,
    DT_CENTER, DT_LEFT, DT_SINGLELINE, DT_VCENTER, TRANSPARENT,
};
use windows::Win32::Media::Audio::{
    DEVICE_STATE_ACTIVE, ERole, IMMDeviceCollection, IMMDeviceEnumerator,
    MMDeviceEnumerator, eCommunications, eConsole, eMultimedia, eRender,
};
use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
    STGM_READ,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Registry::{
    HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_SZ, RegCloseKey, RegDeleteValueW,
    RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
};
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::Accessibility::{
    CUIAutomation, IUIAutomation, TreeScope_Children,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_CONTROL};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW,
    FindWindowExW, FindWindowW, GetClassNameW, GetMessageW, GetWindowRect, GetWindowTextW,
    HWND_BROADCAST, KillTimer, MSG, PostQuitMessage, RegisterClassW, SMTO_ABORTIFHUNG,
    SPI_GETWORKAREA, SW_SHOW, SW_SHOWNOACTIVATE, SWP_ASYNCWINDOWPOS, SWP_NOACTIVATE, SWP_NOSIZE,
    SWP_NOZORDER, SendMessageTimeoutW, SendMessageW, SetForegroundWindow, SetProcessDPIAware,
    SetTimer, SetWindowPos, SetWindowsHookExW, ShowWindow, SystemParametersInfoW,
    TranslateMessage, UnhookWindowsHookEx, WH_MOUSE_LL, WM_COMMAND, WM_CTLCOLOREDIT,
    WM_CTLCOLORSTATIC, WM_DESTROY, WM_DRAWITEM, WM_LBUTTONDOWN, WM_PAINT, WM_RBUTTONDOWN,
    WM_RBUTTONUP, WM_SETFONT, WM_SETTINGCHANGE, WM_TIMER, WNDCLASSW, WS_BORDER, WS_CAPTION,
    WS_CHILD, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP, WS_SYSMENU,
    WS_VISIBLE, HHOOK, MSLLHOOKSTRUCT, WindowFromPoint,
};

static HOOK_HANDLE: AtomicIsize = AtomicIsize::new(0);
static TOAST_HWND: AtomicIsize = AtomicIsize::new(0);
static SETTINGS_HWND: AtomicIsize = AtomicIsize::new(0);
static SUPPRESS_NEXT_RBUTTONUP: AtomicBool = AtomicBool::new(false);
static ENABLE_AUDIO: AtomicBool = AtomicBool::new(true);
static ENABLE_CLOCK: AtomicBool = AtomicBool::new(true);
static ENABLE_CENTER: AtomicBool = AtomicBool::new(true);
static DARK_MODE: AtomicBool = AtomicBool::new(true);
static CLOCK_FORMAT: OnceLock<Mutex<String>> = OnceLock::new();
static FORCE_CLOCK_REFRESH: AtomicBool = AtomicBool::new(false);
static mut TOAST_TEXT: String = String::new();

fn clock_format_lock() -> &'static Mutex<String> {
    CLOCK_FORMAT.get_or_init(|| Mutex::new("hh:mm:ss tt | ddd, MMM dd yyyy".to_string()))
}

fn config_path() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.join("config.ini")))
        .unwrap_or_else(|| PathBuf::from("config.ini"))
}

fn load_config_into_atomics() {
    let path = config_path();
    let mut audio = true;
    let mut clock = true;
    let mut center = true;

    if let Ok(content) = fs::read_to_string(&path) {
        for line in content.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
                continue;
            }
            if let Some((k, v)) = line.split_once('=') {
                let key = k.trim();
                let val = v.trim();
                let b = val.eq_ignore_ascii_case("true") || val == "1";
                match key {
                    "enable_audio_switcher" => audio = b,
                    "enable_clock_date" => clock = b,
                    "enable_center_taskbar" => center = b,
                    "dark_mode" => DARK_MODE.store(b, Ordering::Relaxed),
                    "clock_format" if !val.is_empty() => {
                        if let Ok(mut f) = clock_format_lock().lock() {
                            *f = val.to_string();
                        }
                    }
                    _ => {}
                }
            }
        }
    } else {
        save_config_from_atomics();
        return;
    }

    ENABLE_AUDIO.store(audio, Ordering::Relaxed);
    ENABLE_CLOCK.store(clock, Ordering::Relaxed);
    ENABLE_CENTER.store(center, Ordering::Relaxed);
}

fn save_config_from_atomics() {
    let fmt = clock_format_lock().lock().map(|g| g.clone()).unwrap_or_else(|_| "hh:mm:ss tt | ddd, MMM dd yyyy".to_string());
    let ini = format!(
        "# Bat/tat tung chuc nang (true / false)\r\nenable_audio_switcher={}\r\nenable_clock_date={}\r\nenable_center_taskbar={}\r\ndark_mode={}\r\nclock_format={}\r\n",
        ENABLE_AUDIO.load(Ordering::Relaxed),
        ENABLE_CLOCK.load(Ordering::Relaxed),
        ENABLE_CENTER.load(Ordering::Relaxed),
        DARK_MODE.load(Ordering::Relaxed),
        fmt,
    );
    let _ = fs::write(config_path(), ini);
}

const CLSID_POLICY_CONFIG_CLIENT: GUID = GUID::from_u128(0x870af99c_171d_4f9e_af0d_e63df40c2bc9);

#[windows::core::interface("f8679f50-850a-41cf-9c72-430f290290c8")]
unsafe trait IPolicyConfig: windows::core::IUnknown {
    fn get_mix_format(&self, psz_device_name: PCWSTR, pp_format: *mut *mut core::ffi::c_void) -> HRESULT;
    fn get_device_format(&self, psz_device_name: PCWSTR, b_default: i32, pp_format: *mut *mut core::ffi::c_void) -> HRESULT;
    fn reset_device_format(&self, psz_device_name: PCWSTR) -> HRESULT;
    fn set_device_format(&self, psz_device_name: PCWSTR, p_endpoint_format: *mut core::ffi::c_void, mix_format: *mut core::ffi::c_void) -> HRESULT;
    fn get_processing_period(&self, psz_device_name: PCWSTR, b_default: i32, pmft_default: *mut i64, pmft_min: *mut i64) -> HRESULT;
    fn set_processing_period(&self, psz_device_name: PCWSTR, pmft_period: *mut i64) -> HRESULT;
    fn get_share_mode(&self, psz_device_name: PCWSTR, p_mode: *mut core::ffi::c_void) -> HRESULT;
    fn set_share_mode(&self, psz_device_name: PCWSTR, mode: *mut core::ffi::c_void) -> HRESULT;
    fn get_property_value(&self, psz_device_name: PCWSTR, b_fx_store: i32, key: *const core::ffi::c_void, pv: *mut core::ffi::c_void) -> HRESULT;
    fn set_property_value(&self, psz_device_name: PCWSTR, b_fx_store: i32, key: *const core::ffi::c_void, pv: *mut core::ffi::c_void) -> HRESULT;
    fn set_default_endpoint(&self, psz_device_name: PCWSTR, role: ERole) -> HRESULT;
    fn set_endpoint_visibility(&self, psz_device_name: PCWSTR, b_visible: i32) -> HRESULT;
}

struct AudioDevice {
    id: String,
    name: String,
}

fn pwstr_to_string(p: PWSTR) -> String {
    if p.is_null() {
        return String::new();
    }
    unsafe {
        let mut len = 0;
        while *p.0.add(len) != 0 {
            len += 1;
        }
        let slice = std::slice::from_raw_parts(p.0, len);
        OsString::from_wide(slice).to_string_lossy().into_owned()
    }
}

fn get_playback_devices() -> Vec<AudioDevice> {
    let mut result = Vec::new();
    unsafe {
        let Ok(enumerator): Result<IMMDeviceEnumerator, _> =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
        else {
            return result;
        };
        let Ok(collection): Result<IMMDeviceCollection, _> =
            enumerator.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)
        else {
            return result;
        };
        let Ok(count) = collection.GetCount() else {
            return result;
        };
        for i in 0..count {
            if let Ok(device) = collection.Item(i) {
                if let Ok(id_pwstr) = device.GetId() {
                    let id = pwstr_to_string(id_pwstr);
                    CoTaskMemFree(Some(id_pwstr.0 as *const _));

                    let mut name = String::from("Unknown Device");
                    if let Ok(store) = device.OpenPropertyStore(STGM_READ) {
                        if let Ok(prop) = store.GetValue(&PKEY_Device_FriendlyName) {
                            let s = prop.to_string();
                            if !s.is_empty() {
                                name = s;
                            }
                        }
                    }
                    result.push(AudioDevice { id, name });
                }
            }
        }
    }
    result
}

fn get_default_playback_id() -> Option<String> {
    unsafe {
        let enumerator: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
        let device = enumerator.GetDefaultAudioEndpoint(eRender, eMultimedia).ok()?;
        let id_pwstr = device.GetId().ok()?;
        let id = pwstr_to_string(id_pwstr);
        CoTaskMemFree(Some(id_pwstr.0 as *const _));
        Some(id)
    }
}

fn set_default_playback_device(device_id: &str) {
    let wide: Vec<u16> = device_id.encode_utf16().chain(std::iter::once(0)).collect();
    let pcwstr = PCWSTR(wide.as_ptr());
    unsafe {
        if let Ok(policy) = CoCreateInstance::<_, IPolicyConfig>(&CLSID_POLICY_CONFIG_CLIENT, None, CLSCTX_ALL) {
            let _ = policy.set_default_endpoint(pcwstr, eConsole);
            let _ = policy.set_default_endpoint(pcwstr, eMultimedia);
            let _ = policy.set_default_endpoint(pcwstr, eCommunications);
        }
    }
}

fn toggle_preferred_devices() -> Option<String> {
    let devices = get_playback_devices();
    if devices.len() < 2 {
        return None;
    }
    let current_id = get_default_playback_id().unwrap_or_default();
    let idx = devices.iter().position(|d| d.id == current_id).unwrap_or(0);
    let next = &devices[(idx + 1) % devices.len()];
    set_default_playback_device(&next.id);
    Some(next.name.clone())
}

unsafe extern "system" fn mouse_hook_proc(n_code: i32, w_param: WPARAM, l_param: LPARAM) -> LRESULT {
    let msg = w_param.0 as u32;
    if n_code >= 0 {
        if msg == WM_RBUTTONUP && SUPPRESS_NEXT_RBUTTONUP.swap(false, Ordering::Relaxed) {
            return LRESULT(1);
        }
        if msg == WM_LBUTTONDOWN || msg == WM_RBUTTONDOWN {
            let ctrl_down = (GetAsyncKeyState(VK_CONTROL.0 as i32) as u16 & 0x8000) != 0;
            if ctrl_down {
                let info = *(l_param.0 as *const MSLLHOOKSTRUCT);
                let hwnd = WindowFromPoint(info.pt);
                if !hwnd.0.is_null() {
                    let mut buf = [0u16; 64];
                    let len = GetClassNameW(hwnd, &mut buf);
                    let class_name = String::from_utf16_lossy(&buf[..len as usize]);
                    if class_name == "TrayClockWClass" {
                        if msg == WM_LBUTTONDOWN {
                            if ENABLE_AUDIO.load(Ordering::Relaxed) {
                                if let Some(name) = toggle_preferred_devices() {
                                    show_toast(&name);
                                }
                            }
                        } else {
                            SUPPRESS_NEXT_RBUTTONUP.store(true, Ordering::Relaxed);
                            if let Ok(exe) = std::env::current_exe() {
                                let _ = std::process::Command::new(exe).arg("--settings").spawn();
                            }
                        }
                        return LRESULT(1);
                    }
                }
            }
        }
    }
    let hook = HHOOK(HOOK_HANDLE.load(Ordering::Relaxed) as *mut _);
    CallNextHookEx(hook, n_code, w_param, l_param)
}

unsafe fn show_toast(text: &str) {
    let prev = TOAST_HWND.swap(0, Ordering::Relaxed);
    if prev != 0 {
        let _ = DestroyWindow(HWND(prev as *mut _));
    }

    TOAST_TEXT = text.to_string();

    let mut work_area = RECT::default();
    let _ = SystemParametersInfoW(SPI_GETWORKAREA, 0, Some(&mut work_area as *mut _ as *mut _), Default::default());

    let width = 280;
    let height = 38;
    let x = work_area.right - width - 12;
    let y = work_area.bottom - height - 12;

    let class_name: Vec<u16> = "AudioSwitcherToast\0".encode_utf16().collect();
    let h_instance = GetModuleHandleW(None).unwrap_or_default();

    let hwnd = CreateWindowExW(
        WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
        PCWSTR(class_name.as_ptr()),
        PCWSTR(null()),
        WS_POPUP,
        x,
        y,
        width,
        height,
        None,
        None,
        h_instance,
        None,
    )
    .unwrap_or_default();

    if !hwnd.0.is_null() {
        TOAST_HWND.store(hwnd.0 as isize, Ordering::Relaxed);
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        SetTimer(hwnd, 1, 1200, None);
    }
}

unsafe extern "system" fn toast_wnd_proc(hwnd: HWND, msg: u32, w_param: WPARAM, l_param: LPARAM) -> LRESULT {
    match msg {
        WM_PAINT => {
            let mut ps = std::mem::zeroed();
            let hdc = windows::Win32::Graphics::Gdi::BeginPaint(hwnd, &mut ps);
            let mut rect = RECT::default();
            let _ = windows::Win32::UI::WindowsAndMessaging::GetClientRect(hwnd, &mut rect);

            let brush: HBRUSH = CreateSolidBrush(windows::Win32::Foundation::COLORREF(0x00202020));
            FillRect(hdc, &rect, brush);
            let _ = DeleteObject(brush);

            SetBkMode(hdc, TRANSPARENT);
            SetTextColor(hdc, windows::Win32::Foundation::COLORREF(0x00FFFFFF));

            let font_name: Vec<u16> = "Segoe UI\0".encode_utf16().collect();
            let font: HFONT = CreateFontW(
                18, 0, 0, 0, 400, 0, 0, 0, 1, 0, 0, 5, 0,
                PCWSTR(font_name.as_ptr()),
            );
            let old_font = SelectObject(hdc, font);

            let mut wide: Vec<u16> = TOAST_TEXT.encode_utf16().collect();
            DrawTextW(hdc, &mut wide, &mut rect, DT_CENTER | DT_VCENTER | DT_SINGLELINE);

            SelectObject(hdc, old_font);
            let _ = DeleteObject(font);
            let _ = windows::Win32::Graphics::Gdi::EndPaint(hwnd, &ps);
            LRESULT(0)
        }
        WM_TIMER => {
            let _ = KillTimer(hwnd, 1);
            let _ = DestroyWindow(hwnd);
            TOAST_HWND.compare_exchange(hwnd.0 as isize, 0, Ordering::Relaxed, Ordering::Relaxed).ok();
            LRESULT(0)
        }
        WM_DESTROY => LRESULT(0),
        _ => DefWindowProcW(hwnd, msg, w_param, l_param),
    }
}

fn build_windows_time_format(user_fmt: &str) -> String {
    const DAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun",
        "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    unsafe {
        let st = GetLocalTime();
        let dow = DAYS.get(st.wDayOfWeek as usize).copied().unwrap_or("Day");
        let mon = MONTHS.get((st.wMonth as usize).saturating_sub(1)).copied().unwrap_or("Mon");
        let dd = format!("{:02}", st.wDay);
        let mm = format!("{:02}", st.wMonth);
        let yyyy = format!("{:04}", st.wYear);

        if let Some((time_part, date_part)) = user_fmt.split_once('|') {
            let rendered_date = date_part
                .replace("ddd", dow)
                .replace("MMM", mon)
                .replace("dd", &dd)
                .replace("MM", &mm)
                .replace("yyyy", &yyyy);
            format!("{} '|{}'", time_part.trim(), rendered_date)
        } else {
            user_fmt
                .replace("ddd", &format!("'{}'", dow))
                .replace("MMM", &format!("'{}'", mon))
                .replace("dd", &format!("'{}'", dd))
                .replace("MM", &format!("'{}'", mm))
                .replace("yyyy", &format!("'{}'", yyyy))
        }
    }
}

fn update_clock_date_format(date_str: &str) {
    let val = format!("hh:mm:ss tt ' | {}'", date_str);
    set_time_format_raw(&val);
}

fn set_time_format_raw(val: &str) {
    let subkey: Vec<u16> = "Control Panel\\International\0".encode_utf16().collect();
    let name: Vec<u16> = "sTimeFormat\0".encode_utf16().collect();
    let data: Vec<u16> = val.encode_utf16().chain(std::iter::once(0)).collect();

    unsafe {
        let mut hkey = Default::default();
        if RegOpenKeyExW(HKEY_CURRENT_USER, PCWSTR(subkey.as_ptr()), 0, KEY_SET_VALUE, &mut hkey).is_ok() {
            let bytes = std::slice::from_raw_parts(data.as_ptr() as *const u8, data.len() * 2);
            let _ = RegSetValueExW(hkey, PCWSTR(name.as_ptr()), 0, REG_SZ, Some(bytes));
            let _ = RegCloseKey(hkey);

            let intl: Vec<u16> = "intl\0".encode_utf16().collect();
            let mut result = 0usize;
            let _ = SendMessageTimeoutW(
                HWND_BROADCAST,
                WM_SETTINGCHANGE,
                WPARAM(0),
                LPARAM(intl.as_ptr() as isize),
                SMTO_ABORTIFHUNG,
                1000,
                Some(&mut result),
            );
        }
    }
}

fn start_center_taskbar() {
    std::thread::spawn(|| unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let Ok(uia): Result<IUIAutomation, _> =
            CoCreateInstance(&CUIAutomation, None, CLSCTX_ALL)
        else {
            return;
        };
        let Ok(true_cond) = uia.CreateTrueCondition() else {
            return;
        };

        let mut last_offset: i32 = i32::MIN;
        let mut last_list_hwnd: isize = 0;

        loop {
            if let Ok(shell_tray) = FindWindowW(PCWSTR(w_str("Shell_TrayWnd").as_ptr()), PCWSTR(null())) {
                if let (Ok(rebar), true) = (FindWindowExW(shell_tray, None, PCWSTR(w_str("ReBarWindow32").as_ptr()), PCWSTR(null())), !shell_tray.0.is_null()) {
                    if let Ok(task_sw) = FindWindowExW(rebar, None, PCWSTR(w_str("MSTaskSwWClass").as_ptr()), PCWSTR(null())) {
                        if let Ok(task_list) = FindWindowExW(task_sw, None, PCWSTR(w_str("MSTaskListWClass").as_ptr()), PCWSTR(null())) {
                            if !task_list.0.is_null() {
                                if !ENABLE_CENTER.load(Ordering::Relaxed) {
                                    if last_offset != 0 {
                                        let _ = SetWindowPos(
                                            task_list,
                                            None,
                                            0,
                                            0,
                                            0,
                                            0,
                                            SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS,
                                        );
                                        last_offset = 0;
                                    }
                                    std::thread::sleep(std::time::Duration::from_millis(250));
                                    continue;
                                }

                                if task_list.0 as isize != last_list_hwnd {
                                    last_list_hwnd = task_list.0 as isize;
                                    last_offset = i32::MIN;
                                }

                                let mut tray_rect = RECT::default();
                                let mut sw_rect = RECT::default();
                                let mut list_rect = RECT::default();
                                if GetWindowRect(shell_tray, &mut tray_rect).is_ok()
                                    && GetWindowRect(task_sw, &mut sw_rect).is_ok()
                                    && GetWindowRect(task_list, &mut list_rect).is_ok()
                                {
                                    if let Ok(elem) = uia.ElementFromHandle(task_list) {
                                        if let Ok(children) = elem.FindAll(TreeScope_Children, &true_cond) {
                                            let count = children.Length().unwrap_or(0);
                                            if count > 0 {
                                                let mut min_left = i32::MAX;
                                                let mut max_right = i32::MIN;
                                                for i in 0..count {
                                                    if let Ok(child) = children.GetElement(i) {
                                                        if let Ok(r) = child.CurrentBoundingRectangle() {
                                                            if r.right > r.left {
                                                                if r.left < min_left { min_left = r.left; }
                                                                if r.right > max_right { max_right = r.right; }
                                                            }
                                                        }
                                                    }
                                                }
                                                if max_right > min_left {
                                                    let buttons_w = max_right - min_left;
                                                    let tray_w = tray_rect.right - tray_rect.left;
                                                    let desired_screen_left = tray_rect.left + (tray_w - buttons_w) / 2;
                                                    let mut offset = desired_screen_left - sw_rect.left;
                                                    if offset < 0 { offset = 0; }
                                                    let max_offset = (sw_rect.right - sw_rect.left) - buttons_w;
                                                    if offset > max_offset && max_offset >= 0 { offset = max_offset; }

                                                    let current_offset = list_rect.left - sw_rect.left;
                                                    if (offset - current_offset).abs() > 1 {
                                                        let _ = SetWindowPos(
                                                            task_list,
                                                            None,
                                                            offset,
                                                            0,
                                                            0,
                                                            0,
                                                            SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS,
                                                        );
                                                        last_offset = offset;
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(250));
        }
    });
}

fn start_clock_date_sync() {
    std::thread::spawn(|| {
        let mut last_rendered = String::new();
        let mut was_enabled = false;
        loop {
            let enabled = ENABLE_CLOCK.load(Ordering::Relaxed);
            if enabled {
                let user_fmt = clock_format_lock().lock().map(|g| g.clone()).unwrap_or_else(|_| "hh:mm:ss tt | ddd, MMM dd yyyy".to_string());
                let rendered = build_windows_time_format(&user_fmt);
                let force = FORCE_CLOCK_REFRESH.swap(false, Ordering::Relaxed);
                if rendered != last_rendered || !was_enabled || force {
                    set_time_format_raw(&rendered);
                    last_rendered = rendered;
                }
                was_enabled = true;
            } else if was_enabled {
                set_time_format_raw("hh:mm:ss tt");
                last_rendered.clear();
                was_enabled = false;
            }
            std::thread::sleep(std::time::Duration::from_secs(1));
        }
    });
}

const ID_CHK_AUDIO: usize = 101;
const ID_CHK_CLOCK: usize = 102;
const ID_CHK_CENTER: usize = 103;
const ID_EDIT_FMT: usize = 104;
const ID_BTN_APPLY_FMT: usize = 105;
const ID_BTN_CLOSE: usize = 106;
const ID_BTN_EXIT: usize = 107;
const ID_CHK_STARTUP: usize = 108;
const ID_CHK_DARK: usize = 109;

fn is_startup_enabled() -> bool {
    let subkey = unsafe { w_str("Software\\Microsoft\\Windows\\CurrentVersion\\Run") };
    let name = unsafe { w_str("TaskbarHelper") };
    unsafe {
        let mut hkey = Default::default();
        if RegOpenKeyExW(HKEY_CURRENT_USER, PCWSTR(subkey.as_ptr()), 0, KEY_QUERY_VALUE, &mut hkey).is_ok() {
            let exists = RegQueryValueExW(hkey, PCWSTR(name.as_ptr()), None, None, None, None).is_ok();
            let _ = RegCloseKey(hkey);
            return exists;
        }
    }
    false
}

fn set_startup_enabled(enable: bool) {
    let subkey = unsafe { w_str("Software\\Microsoft\\Windows\\CurrentVersion\\Run") };
    let name = unsafe { w_str("TaskbarHelper") };
    unsafe {
        let mut hkey = Default::default();
        if RegOpenKeyExW(HKEY_CURRENT_USER, PCWSTR(subkey.as_ptr()), 0, KEY_SET_VALUE, &mut hkey).is_ok() {
            if enable {
                if let Ok(exe) = std::env::current_exe() {
                    let val = format!("\"{}\"", exe.display());
                    let data = w_str(&val);
                    let bytes = std::slice::from_raw_parts(data.as_ptr() as *const u8, data.len() * 2);
                    let _ = RegSetValueExW(hkey, PCWSTR(name.as_ptr()), 0, REG_SZ, Some(bytes));
                }
            } else {
                let _ = RegDeleteValueW(hkey, PCWSTR(name.as_ptr()));
            }
            let _ = RegCloseKey(hkey);
        }
    }
}

unsafe fn w_str(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

unsafe fn show_settings_window() {
    let existing = SETTINGS_HWND.load(Ordering::Relaxed);
    if existing != 0 {
        let hwnd = HWND(existing as *mut _);
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
        return;
    }

    let h_inst = GetModuleHandleW(None).unwrap_or_default();
    let cls = w_str("TaskbarHelperSettings");
    let title = w_str("Taskbar Helper");

    let mut work_area = RECT::default();
    let _ = SystemParametersInfoW(SPI_GETWORKAREA, 0, Some(&mut work_area as *mut _ as *mut _), Default::default());
    let w = 460;
    let h = 334;
    let x = work_area.left + ((work_area.right - work_area.left) - w) / 2;
    let y = work_area.top + ((work_area.bottom - work_area.top) - h) / 2;

    let hwnd = CreateWindowExW(
        WS_EX_TOPMOST,
        PCWSTR(cls.as_ptr()),
        PCWSTR(title.as_ptr()),
        WS_CAPTION | WS_SYSMENU | WS_VISIBLE,
        x, y, w, h,
        None, None, h_inst, None,
    ).unwrap_or_default();

    if hwnd.0.is_null() {
        return;
    }
    SETTINGS_HWND.store(hwnd.0 as isize, Ordering::Relaxed);

    let dark: i32 = if DARK_MODE.load(Ordering::Relaxed) { 1 } else { 0 };
    let _ = DwmSetWindowAttribute(
        hwnd,
        DWMWA_USE_IMMERSIVE_DARK_MODE,
        &dark as *const _ as *const _,
        std::mem::size_of::<i32>() as u32,
    );

    let font_name = w_str("Segoe UI");
    let font = CreateFontW(17, 0, 0, 0, 400, 0, 0, 0, 1, 0, 0, 5, 0, PCWSTR(font_name.as_ptr()));
    let btn_cls = w_str("BUTTON");
    let edit_cls = w_str("EDIT");
    let static_cls = w_str("STATIC");

    let mk_ctrl = |c: &[u16], text: &str, style: u32, cx: i32, cy: i32, cw: i32, ch: i32, id: usize| {
        let t = w_str(text);
        let child = CreateWindowExW(
            Default::default(),
            PCWSTR(c.as_ptr()),
            PCWSTR(t.as_ptr()),
            windows::Win32::UI::WindowsAndMessaging::WINDOW_STYLE(style),
            cx, cy, cw, ch,
            hwnd,
            windows::Win32::UI::WindowsAndMessaging::HMENU(id as *mut _),
            h_inst,
            None,
        ).unwrap_or_default();
        SendMessageW(child, WM_SETFONT, WPARAM(font.0 as usize), LPARAM(1));
        child
    };

    // BS_OWNERDRAW = 0x000B
    mk_ctrl(&btn_cls, "Ctrl + Click clock to cycle Audio Output", WS_CHILD.0 | WS_VISIBLE.0 | 0x000B, 24, 18, 400, 28, ID_CHK_AUDIO);
    mk_ctrl(&btn_cls, "Show Date + Time on 1 line (Small Taskbar)", WS_CHILD.0 | WS_VISIBLE.0 | 0x000B, 24, 52, 400, 28, ID_CHK_CLOCK);
    mk_ctrl(&btn_cls, "Auto-center Taskbar icons", WS_CHILD.0 | WS_VISIBLE.0 | 0x000B, 24, 86, 400, 28, ID_CHK_CENTER);
    mk_ctrl(&btn_cls, "Run at Windows Startup", WS_CHILD.0 | WS_VISIBLE.0 | 0x000B, 24, 120, 400, 28, ID_CHK_STARTUP);
    mk_ctrl(&btn_cls, "Dark Mode UI", WS_CHILD.0 | WS_VISIBLE.0 | 0x000B, 24, 154, 400, 28, ID_CHK_DARK);

    let cur_fmt = clock_format_lock().lock().map(|g| g.clone()).unwrap_or_else(|_| "hh:mm:ss tt | ddd, MMM dd yyyy".to_string());
    mk_ctrl(&static_cls, "Clock Format:", WS_CHILD.0 | WS_VISIBLE.0, 24, 194, 95, 22, 0);
    mk_ctrl(&edit_cls, &cur_fmt, WS_CHILD.0 | WS_VISIBLE.0 | WS_BORDER.0 | 0x0080, 122, 190, 232, 26, ID_EDIT_FMT);
    mk_ctrl(&btn_cls, "Apply", WS_CHILD.0 | WS_VISIBLE.0 | 0x000B, 362, 190, 66, 26, ID_BTN_APPLY_FMT);

    mk_ctrl(&btn_cls, "Hide", WS_CHILD.0 | WS_VISIBLE.0 | 0x000B, 24, 240, 194, 34, ID_BTN_CLOSE);
    mk_ctrl(&btn_cls, "Exit App", WS_CHILD.0 | WS_VISIBLE.0 | 0x000B, 234, 240, 194, 34, ID_BTN_EXIT);

    let _ = ShowWindow(hwnd, SW_SHOW);
    let _ = SetForegroundWindow(hwnd);
}

fn restore_defaults_on_exit() {
    if ENABLE_CLOCK.load(Ordering::Relaxed) {
        set_time_format_raw("hh:mm:ss tt");
    }
    if ENABLE_CENTER.load(Ordering::Relaxed) {
        unsafe {
            if let Ok(shell_tray) = FindWindowW(PCWSTR(w_str("Shell_TrayWnd").as_ptr()), PCWSTR(null())) {
                if let Ok(rebar) = FindWindowExW(shell_tray, None, PCWSTR(w_str("ReBarWindow32").as_ptr()), PCWSTR(null())) {
                    if let Ok(task_sw) = FindWindowExW(rebar, None, PCWSTR(w_str("MSTaskSwWClass").as_ptr()), PCWSTR(null())) {
                        if let Ok(task_list) = FindWindowExW(task_sw, None, PCWSTR(w_str("MSTaskListWClass").as_ptr()), PCWSTR(null())) {
                            if !task_list.0.is_null() {
                                let _ = SetWindowPos(
                                    task_list,
                                    None,
                                    0,
                                    0,
                                    0,
                                    0,
                                    SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS,
                                );
                            }
                        }
                    }
                }
            }
        }
    }
}

unsafe extern "system" fn settings_wnd_proc(hwnd: HWND, msg: u32, w_param: WPARAM, l_param: LPARAM) -> LRESULT {
    match msg {
        windows::Win32::UI::WindowsAndMessaging::WM_ERASEBKGND => {
            let is_dark = DARK_MODE.load(Ordering::Relaxed);
            let bg = if is_dark { 0x001E1E1E } else { 0x00F3F3F3 };
            let hdc = windows::Win32::Graphics::Gdi::HDC(w_param.0 as *mut _);
            let mut rect = RECT::default();
            let _ = windows::Win32::UI::WindowsAndMessaging::GetClientRect(hwnd, &mut rect);
            let brush = CreateSolidBrush(windows::Win32::Foundation::COLORREF(bg));
            FillRect(hdc, &rect, brush);
            let _ = DeleteObject(brush);
            LRESULT(1)
        }
        WM_DRAWITEM => {
            let is_dark = DARK_MODE.load(Ordering::Relaxed);
            let dis = &*(l_param.0 as *const windows::Win32::UI::Controls::DRAWITEMSTRUCT);
            let id = dis.CtlID as usize;
            let pressed = (dis.itemState.0 & 0x0001) != 0;

            let bg_win = CreateSolidBrush(windows::Win32::Foundation::COLORREF(if is_dark { 0x001E1E1E } else { 0x00F3F3F3 }));
            FillRect(dis.hDC, &dis.rcItem, bg_win);
            let _ = DeleteObject(bg_win);

            let mut buf = [0u16; 96];
            let len = GetWindowTextW(dis.hwndItem, &mut buf);
            SetBkMode(dis.hDC, TRANSPARENT);

            if id == ID_CHK_AUDIO || id == ID_CHK_CLOCK || id == ID_CHK_CENTER || id == ID_CHK_STARTUP || id == ID_CHK_DARK {
                let checked = match id {
                    ID_CHK_AUDIO => ENABLE_AUDIO.load(Ordering::Relaxed),
                    ID_CHK_CLOCK => ENABLE_CLOCK.load(Ordering::Relaxed),
                    ID_CHK_CENTER => ENABLE_CENTER.load(Ordering::Relaxed),
                    ID_CHK_STARTUP => is_startup_enabled(),
                    _ => is_dark,
                };

                let box_y = dis.rcItem.top + 4;
                let box_rect = RECT { left: 2, top: box_y, right: 22, bottom: box_y + 20 };
                let box_color = if checked { 0x00D47800 } else if is_dark { 0x002D2D30 } else { 0x00FFFFFF };
                let border_color = if checked { 0x00D47800 } else { 0x00787878 };

                let p_brush = CreateSolidBrush(windows::Win32::Foundation::COLORREF(box_color));
                let p_pen = CreatePen(PS_SOLID, 1, windows::Win32::Foundation::COLORREF(border_color));
                let old_b = SelectObject(dis.hDC, p_brush);
                let old_p = SelectObject(dis.hDC, p_pen);
                let _ = RoundRect(dis.hDC, box_rect.left, box_rect.top, box_rect.right, box_rect.bottom, 5, 5);
                SelectObject(dis.hDC, old_b);
                SelectObject(dis.hDC, old_p);
                let _ = DeleteObject(p_brush);
                let _ = DeleteObject(p_pen);

                if checked {
                    SetTextColor(dis.hDC, windows::Win32::Foundation::COLORREF(0x00FFFFFF));
                    let mut chk_txt: Vec<u16> = "✓".encode_utf16().collect();
                    let mut chk_rect = box_rect;
                    DrawTextW(dis.hDC, &mut chk_txt, &mut chk_rect, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
                }

                SetTextColor(dis.hDC, windows::Win32::Foundation::COLORREF(if is_dark { 0x00F3F3F3 } else { 0x001A1A1A }));
                let mut text_rect = RECT { left: 32, top: dis.rcItem.top, right: dis.rcItem.right, bottom: dis.rcItem.bottom };
                DrawTextW(dis.hDC, &mut buf[..len as usize], &mut text_rect, DT_LEFT | DT_VCENTER | DT_SINGLELINE);
            } else {
                let (bg_color, txt_color) = match id {
                    ID_BTN_APPLY_FMT => (if pressed { 0x00B26200 } else { 0x00D47800 }, 0x00FFFFFF),
                    ID_BTN_EXIT => (if pressed { 0x0016209E } else { 0x001C2BC4 }, 0x00FFFFFF),
                    _ => if is_dark {
                        (if pressed { 0x00454545 } else { 0x00373333 }, 0x00FFFFFF)
                    } else {
                        (if pressed { 0x00D0D0D0 } else { 0x00E1E1E1 }, 0x001A1A1A)
                    },
                };
                let brush = CreateSolidBrush(windows::Win32::Foundation::COLORREF(bg_color));
                let pen = CreatePen(PS_SOLID, 1, windows::Win32::Foundation::COLORREF(bg_color));
                let old_b = SelectObject(dis.hDC, brush);
                let old_p = SelectObject(dis.hDC, pen);
                let _ = RoundRect(dis.hDC, dis.rcItem.left, dis.rcItem.top, dis.rcItem.right, dis.rcItem.bottom, 8, 8);
                SelectObject(dis.hDC, old_b);
                SelectObject(dis.hDC, old_p);
                let _ = DeleteObject(brush);
                let _ = DeleteObject(pen);

                SetTextColor(dis.hDC, windows::Win32::Foundation::COLORREF(txt_color));
                let mut r = dis.rcItem;
                DrawTextW(dis.hDC, &mut buf[..len as usize], &mut r, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
            }
            LRESULT(1)
        }
        WM_CTLCOLORSTATIC => {
            let is_dark = DARK_MODE.load(Ordering::Relaxed);
            let hdc = windows::Win32::Graphics::Gdi::HDC(w_param.0 as *mut _);
            SetTextColor(hdc, windows::Win32::Foundation::COLORREF(if is_dark { 0x00F3F3F3 } else { 0x001A1A1A }));
            SetBkColor(hdc, windows::Win32::Foundation::COLORREF(if is_dark { 0x001E1E1E } else { 0x00F3F3F3 }));
            static mut DARK_BRUSH: isize = 0;
            static mut LIGHT_BRUSH: isize = 0;
            if is_dark {
                if DARK_BRUSH == 0 { DARK_BRUSH = CreateSolidBrush(windows::Win32::Foundation::COLORREF(0x001E1E1E)).0 as isize; }
                LRESULT(DARK_BRUSH)
            } else {
                if LIGHT_BRUSH == 0 { LIGHT_BRUSH = CreateSolidBrush(windows::Win32::Foundation::COLORREF(0x00F3F3F3)).0 as isize; }
                LRESULT(LIGHT_BRUSH)
            }
        }
        WM_CTLCOLOREDIT => {
            let is_dark = DARK_MODE.load(Ordering::Relaxed);
            let hdc = windows::Win32::Graphics::Gdi::HDC(w_param.0 as *mut _);
            SetTextColor(hdc, windows::Win32::Foundation::COLORREF(if is_dark { 0x00FFFFFF } else { 0x001A1A1A }));
            SetBkColor(hdc, windows::Win32::Foundation::COLORREF(if is_dark { 0x002D2D30 } else { 0x00FFFFFF }));
            static mut EDIT_DARK_BRUSH: isize = 0;
            static mut EDIT_LIGHT_BRUSH: isize = 0;
            if is_dark {
                if EDIT_DARK_BRUSH == 0 { EDIT_DARK_BRUSH = CreateSolidBrush(windows::Win32::Foundation::COLORREF(0x002D2D30)).0 as isize; }
                LRESULT(EDIT_DARK_BRUSH)
            } else {
                if EDIT_LIGHT_BRUSH == 0 { EDIT_LIGHT_BRUSH = CreateSolidBrush(windows::Win32::Foundation::COLORREF(0x00FFFFFF)).0 as isize; }
                LRESULT(EDIT_LIGHT_BRUSH)
            }
        }
        WM_COMMAND => {
            let id = w_param.0 & 0xFFFF;
            let toggle_chk = |cid: usize, flag: &AtomicBool| {
                let next = !flag.load(Ordering::Relaxed);
                flag.store(next, Ordering::Relaxed);
                save_config_from_atomics();
                let h = windows::Win32::UI::WindowsAndMessaging::GetDlgItem(hwnd, cid as i32).unwrap_or_default();
                let _ = windows::Win32::Graphics::Gdi::InvalidateRect(h, None, false);
            };
            match id {
                ID_CHK_AUDIO => toggle_chk(ID_CHK_AUDIO, &ENABLE_AUDIO),
                ID_CHK_CLOCK => toggle_chk(ID_CHK_CLOCK, &ENABLE_CLOCK),
                ID_CHK_CENTER => toggle_chk(ID_CHK_CENTER, &ENABLE_CENTER),
                ID_CHK_STARTUP => {
                    set_startup_enabled(!is_startup_enabled());
                    let h = windows::Win32::UI::WindowsAndMessaging::GetDlgItem(hwnd, ID_CHK_STARTUP as i32).unwrap_or_default();
                    let _ = windows::Win32::Graphics::Gdi::InvalidateRect(h, None, false);
                }
                ID_CHK_DARK => {
                    let next = !DARK_MODE.load(Ordering::Relaxed);
                    DARK_MODE.store(next, Ordering::Relaxed);
                    save_config_from_atomics();
                    let dark: i32 = if next { 1 } else { 0 };
                    let _ = DwmSetWindowAttribute(
                        hwnd,
                        DWMWA_USE_IMMERSIVE_DARK_MODE,
                        &dark as *const _ as *const _,
                        std::mem::size_of::<i32>() as u32,
                    );
                    let _ = windows::Win32::Graphics::Gdi::InvalidateRect(hwnd, None, true);
                }
                ID_BTN_APPLY_FMT => {
                    let h = windows::Win32::UI::WindowsAndMessaging::GetDlgItem(hwnd, ID_EDIT_FMT as i32).unwrap_or_default();
                    let mut buf = [0u16; 128];
                    let len = GetWindowTextW(h, &mut buf);
                    let fmt = String::from_utf16_lossy(&buf[..len as usize]).trim().to_string();
                    if !fmt.is_empty() {
                        if let Ok(mut g) = clock_format_lock().lock() {
                            *g = fmt;
                        }
                        FORCE_CLOCK_REFRESH.store(true, Ordering::Relaxed);
                        save_config_from_atomics();
                    }
                }
                ID_BTN_CLOSE => {
                    let _ = DestroyWindow(hwnd);
                }
                ID_BTN_EXIT => {
                    restore_defaults_on_exit();
                    let _ = DestroyWindow(hwnd);
                    PostQuitMessage(0);
                }
                _ => {}
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            SETTINGS_HWND.store(0, Ordering::Relaxed);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, w_param, l_param),
    }
}

fn start_config_watcher() {
    std::thread::spawn(|| {
        let mut last_mtime = None;
        loop {
            if let Ok(meta) = fs::metadata(config_path()) {
                if let Ok(mtime) = meta.modified() {
                    if last_mtime != Some(mtime) {
                        last_mtime = Some(mtime);
                        load_config_into_atomics();
                        FORCE_CLOCK_REFRESH.store(true, Ordering::Relaxed);
                    }
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(500));
        }
    });
}

fn load_meo_icon() -> Option<eframe::egui::IconData> {
    eframe::icon_data::from_png_bytes(include_bytes!("../meo.png")).ok()
}

struct SettingsApp {
    audio: bool,
    clock: bool,
    center: bool,
    startup: bool,
    dark: bool,
    format: String,
}

impl SettingsApp {
    fn new() -> Self {
        load_config_into_atomics();
        Self {
            audio: ENABLE_AUDIO.load(Ordering::Relaxed),
            clock: ENABLE_CLOCK.load(Ordering::Relaxed),
            center: ENABLE_CENTER.load(Ordering::Relaxed),
            startup: is_startup_enabled(),
            dark: DARK_MODE.load(Ordering::Relaxed),
            format: clock_format_lock().lock().map(|g| g.clone()).unwrap_or_else(|_| "hh:mm:ss tt | ddd, MMM dd yyyy".to_string()),
        }
    }

    fn save_cfg(&self) {
        ENABLE_AUDIO.store(self.audio, Ordering::Relaxed);
        ENABLE_CLOCK.store(self.clock, Ordering::Relaxed);
        ENABLE_CENTER.store(self.center, Ordering::Relaxed);
        DARK_MODE.store(self.dark, Ordering::Relaxed);
        if let Ok(mut g) = clock_format_lock().lock() {
            *g = self.format.clone();
        }
        save_config_from_atomics();
    }
}

fn toggle_switch(ui: &mut eframe::egui::Ui, on: &mut bool, is_dark: bool) -> eframe::egui::Response {
    let desired_size = eframe::egui::vec2(40.0, 22.0);
    let (rect, mut response) = ui.allocate_exact_size(desired_size, eframe::egui::Sense::click());
    if response.clicked() {
        *on = !*on;
        response.mark_changed();
    }
    if ui.is_rect_visible(rect) {
        let how_on = ui.ctx().animate_bool_responsive(response.id, *on);
        let radius = 0.5 * rect.height();
        let off_bg = if is_dark {
            eframe::egui::Color32::from_rgb(63, 63, 70)
        } else {
            eframe::egui::Color32::from_rgb(209, 213, 219)
        };
        let on_bg = eframe::egui::Color32::from_rgb(0, 120, 212);
        let bg = eframe::egui::Color32::from_rgb(
            (off_bg.r() as f32 + (on_bg.r() as f32 - off_bg.r() as f32) * how_on) as u8,
            (off_bg.g() as f32 + (on_bg.g() as f32 - off_bg.g() as f32) * how_on) as u8,
            (off_bg.b() as f32 + (on_bg.b() as f32 - off_bg.b() as f32) * how_on) as u8,
        );
        ui.painter().rect_filled(rect, radius, bg);

        let circle_x = eframe::egui::lerp((rect.left() + radius)..=(rect.right() - radius), how_on);
        let center = eframe::egui::pos2(circle_x, rect.center().y);
        ui.painter().circle_filled(center, 0.72 * radius, eframe::egui::Color32::WHITE);
    }
    response
}

fn setting_row(
    ui: &mut eframe::egui::Ui,
    title: &str,
    desc: &str,
    val: &mut bool,
    is_dark: bool,
    text_primary: eframe::egui::Color32,
    text_muted: eframe::egui::Color32,
) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.label(eframe::egui::RichText::new(title).size(13.5).strong().color(text_primary));
            ui.label(eframe::egui::RichText::new(desc).size(11.5).color(text_muted));
        });
        ui.with_layout(eframe::egui::Layout::right_to_left(eframe::egui::Align::Center), |ui| {
            if toggle_switch(ui, val, is_dark).changed() {
                changed = true;
            }
        });
    });
    changed
}

impl eframe::App for SettingsApp {
    fn update(&mut self, ctx: &eframe::egui::Context, _frame: &mut eframe::Frame) {
        let is_dark = self.dark;
        let mut visuals = if is_dark {
            eframe::egui::Visuals::dark()
        } else {
            eframe::egui::Visuals::light()
        };

        let bg_window = if is_dark {
            eframe::egui::Color32::from_rgb(24, 24, 27)
        } else {
            eframe::egui::Color32::from_rgb(243, 244, 246)
        };
        let bg_card = if is_dark {
            eframe::egui::Color32::from_rgb(34, 34, 38)
        } else {
            eframe::egui::Color32::WHITE
        };
        let border_card = if is_dark {
            eframe::egui::Color32::from_rgb(48, 48, 54)
        } else {
            eframe::egui::Color32::from_rgb(229, 231, 235)
        };
        let text_primary = if is_dark {
            eframe::egui::Color32::from_rgb(244, 244, 245)
        } else {
            eframe::egui::Color32::from_rgb(24, 24, 27)
        };
        let text_muted = if is_dark {
            eframe::egui::Color32::from_rgb(161, 161, 170)
        } else {
            eframe::egui::Color32::from_rgb(107, 114, 128)
        };
        let accent = eframe::egui::Color32::from_rgb(0, 120, 212);

        visuals.panel_fill = bg_window;
        visuals.extreme_bg_color = if is_dark {
            eframe::egui::Color32::from_rgb(24, 24, 27)
        } else {
            eframe::egui::Color32::from_rgb(249, 250, 251)
        };
        visuals.widgets.inactive.bg_stroke = eframe::egui::Stroke::new(1.0_f32, border_card);
        visuals.widgets.inactive.rounding = eframe::egui::Rounding::same(6.0);
        visuals.widgets.hovered.rounding = eframe::egui::Rounding::same(6.0);
        visuals.widgets.active.rounding = eframe::egui::Rounding::same(6.0);
        ctx.set_visuals(visuals);

        let card_frame = eframe::egui::Frame::none()
            .fill(bg_card)
            .stroke(eframe::egui::Stroke::new(1.0_f32, border_card))
            .rounding(eframe::egui::Rounding::same(10.0))
            .inner_margin(eframe::egui::Margin::symmetric(14.0, 12.0));

        let panel_frame = eframe::egui::Frame::none()
            .fill(bg_window)
            .inner_margin(eframe::egui::Margin::symmetric(16.0, 14.0));

        eframe::egui::CentralPanel::default().frame(panel_frame).show(ctx, |ui| {
            // Header
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.label(eframe::egui::RichText::new("Taskbar Helper").size(18.0).strong().color(text_primary));
                    ui.label(eframe::egui::RichText::new("Windows Taskbar Utility").size(11.5).color(text_muted));
                });
                ui.with_layout(eframe::egui::Layout::right_to_left(eframe::egui::Align::Center), |ui| {
                    let label = if is_dark { "☀ Light" } else { "🌙 Dark" };
                    let theme_btn = eframe::egui::Button::new(
                        eframe::egui::RichText::new(label).size(12.0).color(text_primary),
                    )
                    .fill(bg_card)
                    .stroke(eframe::egui::Stroke::new(1.0, border_card))
                    .rounding(eframe::egui::Rounding::same(14.0));
                    if ui.add_sized([76.0, 28.0], theme_btn).clicked() {
                        self.dark = !self.dark;
                        self.save_cfg();
                    }
                });
            });

            ui.add_space(12.0);

            // Card 1: Features
            let mut changed = false;
            card_frame.show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                changed |= setting_row(
                    ui,
                    "Audio Output Switcher",
                    "Ctrl + Click clock to cycle playback devices",
                    &mut self.audio,
                    is_dark,
                    text_primary,
                    text_muted,
                );
                ui.add_space(6.0);
                ui.separator();
                ui.add_space(6.0);

                changed |= setting_row(
                    ui,
                    "1-Line Taskbar Clock",
                    "Show date & time on small taskbar",
                    &mut self.clock,
                    is_dark,
                    text_primary,
                    text_muted,
                );
                ui.add_space(6.0);
                ui.separator();
                ui.add_space(6.0);

                changed |= setting_row(
                    ui,
                    "Center Taskbar Icons",
                    "Automatically keep taskbar icons centered",
                    &mut self.center,
                    is_dark,
                    text_primary,
                    text_muted,
                );
                ui.add_space(6.0);
                ui.separator();
                ui.add_space(6.0);

                if setting_row(
                    ui,
                    "Run at Windows Startup",
                    "Launch automatically when Windows starts",
                    &mut self.startup,
                    is_dark,
                    text_primary,
                    text_muted,
                ) {
                    set_startup_enabled(self.startup);
                }
            });

            if changed {
                self.save_cfg();
            }

            ui.add_space(10.0);

            // Card 2: Clock Format
            card_frame.show(ui, |ui| {
                ui.label(eframe::egui::RichText::new("Clock Format").size(13.5).strong().color(text_primary));
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    let edit_w = (ui.available_width() - 80.0).max(120.0);
                    let edit = eframe::egui::TextEdit::singleline(&mut self.format)
                        .desired_width(edit_w)
                        .margin(eframe::egui::Margin::symmetric(8.0, 6.0));
                    let resp = ui.add(edit);

                    let apply_btn = eframe::egui::Button::new(
                        eframe::egui::RichText::new("Apply").size(12.5).strong().color(eframe::egui::Color32::WHITE),
                    )
                    .fill(accent)
                    .rounding(eframe::egui::Rounding::same(6.0));

                    if ui.add_sized([70.0, 28.0], apply_btn).clicked()
                        || (resp.lost_focus() && ui.input(|i| i.key_pressed(eframe::egui::Key::Enter)))
                    {
                        self.save_cfg();
                    }
                });
                ui.add_space(4.0);
                ui.label(
                    eframe::egui::RichText::new("Tokens: hh, HH, mm, ss, tt, ddd, MMM, dd, MM, yyyy")
                        .size(11.0)
                        .color(text_muted),
                );
            });

            ui.add_space(12.0);

            // Footer
            ui.columns(2, |cols| {
                let w1 = cols[0].available_width();
                let hide_btn = eframe::egui::Button::new(
                    eframe::egui::RichText::new("Hide").size(13.0).strong().color(text_primary),
                )
                .fill(bg_card)
                .stroke(eframe::egui::Stroke::new(1.0, border_card))
                .rounding(eframe::egui::Rounding::same(8.0));
                if cols[0].add_sized([w1, 34.0], hide_btn).clicked() {
                    ctx.send_viewport_cmd(eframe::egui::ViewportCommand::Close);
                }

                let w2 = cols[1].available_width();
                let exit_btn = eframe::egui::Button::new(
                    eframe::egui::RichText::new("Exit App").size(13.0).strong().color(eframe::egui::Color32::WHITE),
                )
                .fill(eframe::egui::Color32::from_rgb(196, 43, 28))
                .rounding(eframe::egui::Rounding::same(8.0));
                if cols[1].add_sized([w2, 34.0], exit_btn).clicked() {
                    restore_defaults_on_exit();
                    let _ = std::process::Command::new("taskkill")
                        .args(["/F", "/IM", "taskbar_helper.exe"])
                        .spawn();
                    ctx.send_viewport_cmd(eframe::egui::ViewportCommand::Close);
                }
            });
        });
    }
}

fn run_settings_ui() {
    let mut viewport = eframe::egui::ViewportBuilder::default()
        .with_inner_size([430.0, 485.0])
        .with_resizable(false)
        .with_maximize_button(false)
        .with_always_on_top();
    if let Some(icon) = load_meo_icon() {
        viewport = viewport.with_icon(std::sync::Arc::new(icon));
    }
    let options = eframe::NativeOptions {
        viewport,
        centered: true,
        ..Default::default()
    };
    let _ = eframe::run_native(
        "Taskbar Helper",
        options,
        Box::new(|_cc| Ok(Box::new(SettingsApp::new()))),
    );
}

fn main() {
    unsafe {
        let _ = SetProcessDPIAware();
        if std::env::args().any(|a| a == "--settings") {
            run_settings_ui();
            return;
        }
        if std::env::args().any(|a| a == "--restart") {
            std::thread::sleep(std::time::Duration::from_millis(400));
        }
        let mutex_name: Vec<u16> = "Local\\TaskbarHelperSingleInstance\0".encode_utf16().collect();
        let _mutex = CreateMutexW(None, true, PCWSTR(mutex_name.as_ptr()));
        if GetLastError() == ERROR_ALREADY_EXISTS {
            return;
        }

        load_config_into_atomics();
        start_config_watcher();
        start_clock_date_sync();
        start_center_taskbar();
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);

        let h_instance = GetModuleHandleW(None).unwrap_or_default();
        let class_name: Vec<u16> = "AudioSwitcherToast\0".encode_utf16().collect();
        let wc = WNDCLASSW {
            lpfnWndProc: Some(toast_wnd_proc),
            hInstance: h_instance.into(),
            lpszClassName: PCWSTR(class_name.as_ptr()),
            ..Default::default()
        };
        RegisterClassW(&wc);

        let settings_cls = w_str("TaskbarHelperSettings");
        let swc = WNDCLASSW {
            lpfnWndProc: Some(settings_wnd_proc),
            hInstance: h_instance.into(),
            hbrBackground: CreateSolidBrush(windows::Win32::Foundation::COLORREF(0x001E1E1E)),
            lpszClassName: PCWSTR(settings_cls.as_ptr()),
            ..Default::default()
        };
        RegisterClassW(&swc);

        if let Ok(hook) = SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_hook_proc), h_instance, 0) {
            HOOK_HANDLE.store(hook.0 as isize, Ordering::Relaxed);
        }

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).into() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        let hook = HOOK_HANDLE.load(Ordering::Relaxed);
        if hook != 0 {
            let _ = UnhookWindowsHookEx(HHOOK(hook as *mut _));
        }
        PostQuitMessage(0);
    }
}
