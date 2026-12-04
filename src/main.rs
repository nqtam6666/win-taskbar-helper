#![windows_subsystem = "windows"]

use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::ptr::null;
use std::sync::atomic::{AtomicIsize, Ordering};

use windows::core::{GUID, HRESULT, PCWSTR, PWSTR};
use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    CreateFontW, CreateSolidBrush, DeleteObject, DrawTextW, FillRect, HBRUSH, HFONT,
    SelectObject, SetBkMode, SetTextColor, DT_CENTER, DT_SINGLELINE, DT_VCENTER, TRANSPARENT,
};
use windows::Win32::Media::Audio::{
    DEVICE_STATE_ACTIVE, ERole, IMMDeviceCollection, IMMDeviceEnumerator,
    MMDeviceEnumerator, eCommunications, eConsole, eMultimedia, eRender,
};
use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
    STGM_READ,
};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, KEY_SET_VALUE, REG_SZ, RegCloseKey, RegOpenKeyExW, RegSetValueExW};
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::System::Threading::{
    CreateMutexW, OpenProcess, PROCESS_TERMINATE, TerminateProcess,
};
use windows::Win32::UI::Accessibility::{
    CUIAutomation, IUIAutomation, TreeScope_Children,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_CONTROL};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW,
    FindWindowExW, FindWindowW, GetClassNameW, GetMessageW, GetWindowRect, HWND_BROADCAST,
    KillTimer, MSG, PostQuitMessage, RegisterClassW, RegisterWindowMessageW, SMTO_ABORTIFHUNG,
    SPI_GETWORKAREA, SW_SHOWNOACTIVATE, SWP_ASYNCWINDOWPOS, SWP_NOACTIVATE, SWP_NOSIZE,
    SWP_NOZORDER, SendMessageTimeoutW, SetTimer, SetWindowPos, SetWindowsHookExW, ShowWindow,
    SystemParametersInfoW, TranslateMessage, UnhookWindowsHookEx, WH_MOUSE_LL, WM_DESTROY,
    WM_LBUTTONDOWN, WM_PAINT, WM_SETTINGCHANGE, WM_TIMER, WNDCLASSW, WS_EX_NOACTIVATE,
    WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP, HHOOK, MSLLHOOKSTRUCT, WindowFromPoint,
};

const CENTER_TASKBAR_PATH: &str =
    r"D:\SOURCE\CenterTaskbar-master\CenterTaskbar\bin\Debug\net8.0-windows\CenterTaskbar.exe";

static HOOK_HANDLE: AtomicIsize = AtomicIsize::new(0);
static TOAST_HWND: AtomicIsize = AtomicIsize::new(0);
static TASKBAR_CREATED_MSG: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
static mut TOAST_TEXT: String = String::new();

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

    let realtek = devices.iter().find(|d| d.name.to_lowercase().contains("realtek"));
    let mchose = devices.iter().find(|d| d.name.to_lowercase().contains("mchose"));

    let (first, second) = match (realtek, mchose) {
        (Some(r), Some(m)) => (r, m),
        _ => (&devices[0], &devices[1]),
    };

    let target = if current_id == first.id { second } else { first };
    set_default_playback_device(&target.id);
    Some(target.name.clone())
}

unsafe extern "system" fn mouse_hook_proc(n_code: i32, w_param: WPARAM, l_param: LPARAM) -> LRESULT {
    if n_code >= 0 && w_param.0 as u32 == WM_LBUTTONDOWN {
        let ctrl_down = (GetAsyncKeyState(VK_CONTROL.0 as i32) as u16 & 0x8000) != 0;
        if ctrl_down {
            let info = *(l_param.0 as *const MSLLHOOKSTRUCT);
            let hwnd = WindowFromPoint(info.pt);
            if !hwnd.0.is_null() {
                let mut buf = [0u16; 64];
                let len = GetClassNameW(hwnd, &mut buf);
                let class_name = String::from_utf16_lossy(&buf[..len as usize]);
                if class_name == "TrayClockWClass" {
                    if let Some(name) = toggle_preferred_devices() {
                        show_toast(&name);
                    }
                    return LRESULT(1);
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
        _ => {
            let tb_msg = TASKBAR_CREATED_MSG.load(Ordering::Relaxed);
            if tb_msg != 0 && msg == tb_msg {
                std::thread::spawn(|| {
                    std::thread::sleep(std::time::Duration::from_millis(800));
                    restart_center_taskbar();
                });
            }
            DefWindowProcW(hwnd, msg, w_param, l_param)
        }
    }
}

fn format_current_date() -> String {
    const DAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun",
        "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    unsafe {
        let st = GetLocalTime();
        let dow = DAYS.get(st.wDayOfWeek as usize).copied().unwrap_or("Day");
        let mon = MONTHS.get((st.wMonth as usize).saturating_sub(1)).copied().unwrap_or("Mon");
        format!("{}, {} {:02} {}", dow, mon, st.wDay, st.wYear)
    }
}

fn update_clock_date_format(date_str: &str) {
    let val = format!("hh:mm:ss tt ' | {}'", date_str);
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

fn is_center_taskbar_running() -> bool {
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return false;
        };
        let mut entry = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut found = false;
        if Process32FirstW(snap, &mut entry).is_ok() {
            loop {
                let len = entry.szExeFile.iter().position(|&c| c == 0).unwrap_or(entry.szExeFile.len());
                let name = String::from_utf16_lossy(&entry.szExeFile[..len]);
                if name.eq_ignore_ascii_case("CenterTaskbar.exe") {
                    found = true;
                    break;
                }
                if Process32NextW(snap, &mut entry).is_err() {
                    break;
                }
            }
        }
        let _ = windows::Win32::Foundation::CloseHandle(snap);
        found
    }
}

fn restart_center_taskbar() {
    unsafe {
        if let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) {
            let mut entry = PROCESSENTRY32W {
                dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
                ..Default::default()
            };
            if Process32FirstW(snap, &mut entry).is_ok() {
                loop {
                    let len = entry.szExeFile.iter().position(|&c| c == 0).unwrap_or(entry.szExeFile.len());
                    let name = String::from_utf16_lossy(&entry.szExeFile[..len]);
                    if name.eq_ignore_ascii_case("CenterTaskbar.exe") {
                        if let Ok(h) = OpenProcess(PROCESS_TERMINATE, false, entry.th32ProcessID) {
                            let _ = TerminateProcess(h, 0);
                            let _ = windows::Win32::Foundation::CloseHandle(h);
                        }
                    }
                    if Process32NextW(snap, &mut entry).is_err() {
                        break;
                    }
                }
            }
            let _ = windows::Win32::Foundation::CloseHandle(snap);
        }
    }
    let _ = std::process::Command::new(CENTER_TASKBAR_PATH).spawn();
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
            if let Ok(shell_tray) = FindWindowW(PCWSTR("Shell_TrayWnd\0".encode_utf16().collect::<Vec<u16>>().as_ptr()), PCWSTR(null())) {
                if let (Ok(rebar), true) = (FindWindowExW(shell_tray, None, PCWSTR("ReBarWindow32\0".encode_utf16().collect::<Vec<u16>>().as_ptr()), PCWSTR(null())), !shell_tray.0.is_null()) {
                    if let Ok(task_sw) = FindWindowExW(rebar, None, PCWSTR("MSTaskSwWClass\0".encode_utf16().collect::<Vec<u16>>().as_ptr()), PCWSTR(null())) {
                        if let Ok(task_list) = FindWindowExW(task_sw, None, PCWSTR("MSTaskListWClass\0".encode_utf16().collect::<Vec<u16>>().as_ptr()), PCWSTR(null())) {
                            if !task_list.0.is_null() {
                                if task_list.0 as isize != last_list_hwnd {
                                    last_list_hwnd = task_list.0 as isize;
                                    last_offset = i32::MIN;
                                }

                                let mut tray_rect = RECT::default();
                                let mut sw_rect = RECT::default();
                                if GetWindowRect(shell_tray, &mut tray_rect).is_ok()
                                    && GetWindowRect(task_sw, &mut sw_rect).is_ok()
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

                                                    if (offset - last_offset).abs() > 1 {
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
        let mut last_date = String::new();
        loop {
            let today = format_current_date();
            if today != last_date {
                update_clock_date_format(&today);
                last_date = today;
            }
            std::thread::sleep(std::time::Duration::from_secs(30));
        }
    });
}

fn main() {
    unsafe {
        let mutex_name: Vec<u16> = "Local\\TaskbarHelperSingleInstance\0".encode_utf16().collect();
        let _mutex = CreateMutexW(None, true, PCWSTR(mutex_name.as_ptr()));
        if GetLastError() == ERROR_ALREADY_EXISTS {
            return;
        }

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

        let tb_msg_name: Vec<u16> = "TaskbarCreated\0".encode_utf16().collect();
        TASKBAR_CREATED_MSG.store(RegisterWindowMessageW(PCWSTR(tb_msg_name.as_ptr())), Ordering::Relaxed);

        let _msg_hwnd = CreateWindowExW(
            WS_EX_TOOLWINDOW,
            PCWSTR(class_name.as_ptr()),
            PCWSTR(null()),
            WS_POPUP,
            0, 0, 0, 0,
            None, None, h_instance, None,
        );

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
