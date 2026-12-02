#![windows_subsystem = "windows"]

use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::sync::{Mutex, OnceLock};
use sysinfo::{ProcessesToUpdate, System};
use windows_sys::Win32::Foundation::{BOOL, COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    BeginPaint, CreateFontW, CreatePen, CreateSolidBrush, DeleteObject, DrawTextW, EndPaint,
    FillRect, FrameRect, InvalidateRect, SelectObject, SetBkMode, SetTextColor, DT_LEFT,
    DT_WORDBREAK, PAINTSTRUCT, PS_SOLID, TRANSPARENT,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    keybd_event, RegisterHotKey, KEYEVENTF_KEYUP, VK_F10, VK_F12, VK_F8, VK_F9,
    VK_MEDIA_PLAY_PAUSE,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, EnumWindows, GetMessageW,
    GetWindowLongW, GetWindowTextLengthW, GetWindowTextW, GetWindowThreadProcessId,
    IsWindowVisible, PostQuitMessage, RegisterClassW, SetLayeredWindowAttributes, SetTimer,
    SetWindowLongW, SetWindowPos, ShowWindow, TranslateMessage, GWL_EXSTYLE, HWND_TOPMOST,
    LWA_ALPHA, MSG, SWP_NOMOVE, SWP_NOZORDER, SW_HIDE, SW_SHOW, WM_DESTROY, WM_HOTKEY,
    WM_NCHITTEST, WM_PAINT, WM_TIMER, WNDCLASSW, WS_EX_LAYERED, WS_EX_TOOLWINDOW,
    WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP, HTCAPTION, HTCLIENT,
};

const ID_F8: i32 = 1;
const ID_F9: i32 = 2;
const ID_F10: i32 = 3;
const ID_F12: i32 = 4;
const TIMER_ID: usize = 100;

#[derive(Clone)]
struct HudState {
    text: String,
    border_color: COLORREF,
    text_color: COLORREF,
    visible: bool,
    click_through: bool,
    expanded: bool,
}

impl Default for HudState {
    fn default() -> Self {
        Self {
            text: "● ⚙ CPU --%  ▤ RAM --%".to_string(),
            border_color: rgb(0x34, 0xd3, 0x99),
            text_color: rgb(0xf8, 0xfa, 0xfc),
            visible: true,
            click_through: true,
            expanded: false,
        }
    }
}

static STATE: OnceLock<Mutex<HudState>> = OnceLock::new();
static SYS: OnceLock<Mutex<System>> = OnceLock::new();

const fn rgb(r: u8, g: u8, b: u8) -> COLORREF {
    (r as u32) | ((g as u32) << 8) | ((b as u32) << 16)
}

fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn query_spotify_song(sys: &System) -> Option<String> {
    let spotify_pids: Vec<u32> = sys
        .processes()
        .iter()
        .filter(|(_, p)| p.name().to_string_lossy().eq_ignore_ascii_case("spotify.exe"))
        .map(|(pid, _)| pid.as_u32())
        .collect();

    if spotify_pids.is_empty() {
        return None;
    }

    struct Search {
        pids: Vec<u32>,
        title: Option<String>,
    }

    unsafe extern "system" fn enum_cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
        if IsWindowVisible(hwnd) == 0 {
            return 1;
        }
        let search = &mut *(lparam as *mut Search);
        let mut pid: u32 = 0;
        GetWindowThreadProcessId(hwnd, &mut pid);
        if !search.pids.contains(&pid) {
            return 1;
        }
        let len = GetWindowTextLengthW(hwnd);
        if len <= 0 {
            return 1;
        }
        let mut buf = vec![0u16; (len + 1) as usize];
        GetWindowTextW(hwnd, buf.as_mut_ptr(), len + 1);
        let title = OsString::from_wide(&buf[..len as usize])
            .to_string_lossy()
            .trim()
            .to_string();
        if !title.is_empty()
            && title != "Spotify"
            && title != "Spotify Free"
            && title != "Spotify Premium"
        {
            search.title = Some(title);
            return 0;
        }
        1
    }

    let mut search = Search {
        pids: spotify_pids,
        title: None,
    };
    unsafe {
        EnumWindows(Some(enum_cb), &mut search as *mut Search as LPARAM);
    }
    search.title
}

fn refresh_metrics(hwnd: HWND) {
    let sys_lock = SYS.get_or_init(|| Mutex::new(System::new_all()));
    let mut sys = sys_lock.lock().unwrap();
    sys.refresh_cpu_usage();
    sys.refresh_memory();
    sys.refresh_processes(ProcessesToUpdate::All, true);

    let cpu_pct = sys.global_cpu_usage();
    let total_ram_gb = sys.total_memory() as f64 / (1024.0 * 1024.0 * 1024.0);
    let used_ram_gb = sys.used_memory() as f64 / (1024.0 * 1024.0 * 1024.0);
    let ram_pct = if total_ram_gb > 0.0 {
        (used_ram_gb / total_ram_gb) * 100.0
    } else {
        0.0
    };

    let mut power = SYSTEM_POWER_STATUS {
        ACLineStatus: 0,
        BatteryFlag: 0,
        BatteryLifePercent: 255,
        SystemStatusFlag: 0,
        BatteryLifeTime: 0,
        BatteryFullLifeTime: 0,
    };
    let bat_str = unsafe {
        if GetSystemPowerStatus(&mut power) != 0 && power.BatteryLifePercent <= 100 {
            let plug = if power.ACLineStatus == 1 { "AC" } else { "BAT" };
            format!("⚡ {} {}%", plug, power.BatteryLifePercent)
        } else {
            String::new()
        }
    };

    let song = query_spotify_song(&sys);

    let mut state = STATE.get().unwrap().lock().unwrap();
    if state.expanded {
        let mut lines = vec![
            format!("⚙ CPU : {:5.1}%", cpu_pct),
            format!("▤ RAM : {:5.1}%  ({:.1}/{:.1} GB)", ram_pct, used_ram_gb, total_ram_gb),
        ];
        if !bat_str.is_empty() {
            lines.push(bat_str);
        }
        if let Some(s) = song {
            lines.push(format!("♫ {}", s));
        }
        lines.push("── Top Processes ──".to_string());
        let mut procs: Vec<_> = sys.processes().values().collect();
        procs.sort_by(|a, b| b.memory().cmp(&a.memory()));
        for p in procs.into_iter().take(5) {
            let mb = p.memory() as f64 / (1024.0 * 1024.0);
            let name = p.name().to_string_lossy();
            let short: String = name.chars().take(18).collect();
            lines.push(format!("  {:18} {:6.0} MB", short, mb));
        }
        lines.push("F8:⏯ Spotify | F10:Drag | F12:Compact".to_string());
        state.text = lines.join("\n");
    } else {
        let mut parts = vec![
            format!("● ⚙ CPU {:.0}%", cpu_pct),
            format!("▤ RAM {:.0}%", ram_pct),
        ];
        if !bat_str.is_empty() {
            parts.push(bat_str);
        }
        if let Some(s) = song {
            let short: String = if s.chars().count() > 28 {
                format!("{}...", s.chars().take(25).collect::<String>())
            } else {
                s
            };
            parts.push(format!("♫ {}", short));
        }
        state.text = parts.join("  ");
    }

    if ram_pct >= 90.0 || cpu_pct >= 95.0 {
        state.border_color = rgb(0xf8, 0x51, 0x49);
        state.text_color = rgb(0xfe, 0xca, 0xca);
    } else if cpu_pct >= 85.0 {
        state.border_color = rgb(0xfb, 0xbf, 0x24);
        state.text_color = rgb(0xfd, 0xe6, 0x8a);
    } else {
        state.border_color = rgb(0x34, 0xd3, 0x99);
        state.text_color = rgb(0xf8, 0xfa, 0xfc);
    }

    let (w, h) = if state.expanded { (360, 230) } else { (620, 34) };
    drop(state);

    unsafe {
        SetWindowPos(hwnd, HWND_TOPMOST, 0, 0, w, h, SWP_NOMOVE | SWP_NOZORDER);
        InvalidateRect(hwnd, std::ptr::null(), 1);
    }
}

unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_TIMER => {
            refresh_metrics(hwnd);
            0
        }
        WM_HOTKEY => {
            let id = wparam as i32;
            match id {
                ID_F8 => {
                    keybd_event(VK_MEDIA_PLAY_PAUSE as u8, 0, 0, 0);
                    keybd_event(VK_MEDIA_PLAY_PAUSE as u8, 0, KEYEVENTF_KEYUP, 0);
                }
                ID_F9 => {
                    let mut st = STATE.get().unwrap().lock().unwrap();
                    st.visible = !st.visible;
                    let cmd = if st.visible { SW_SHOW } else { SW_HIDE };
                    drop(st);
                    ShowWindow(hwnd, cmd);
                }
                ID_F10 => {
                    let mut st = STATE.get().unwrap().lock().unwrap();
                    st.click_through = !st.click_through;
                    let ct = st.click_through;
                    drop(st);
                    let mut style = GetWindowLongW(hwnd, GWL_EXSTYLE);
                    if ct {
                        style |= WS_EX_TRANSPARENT as i32;
                    } else {
                        style &= !(WS_EX_TRANSPARENT as i32);
                    }
                    SetWindowLongW(hwnd, GWL_EXSTYLE, style);
                }
                ID_F12 => {
                    let mut st = STATE.get().unwrap().lock().unwrap();
                    st.expanded = !st.expanded;
                    drop(st);
                    refresh_metrics(hwnd);
                }
                _ => {}
            }
            0
        }
        WM_NCHITTEST => {
            let st = STATE.get().unwrap().lock().unwrap();
            if !st.click_through {
                return HTCAPTION as LRESULT;
            }
            HTCLIENT as LRESULT
        }
        WM_PAINT => {
            let mut ps: PAINTSTRUCT = std::mem::zeroed();
            let hdc = BeginPaint(hwnd, &mut ps);

            let st = STATE.get().unwrap().lock().unwrap().clone();
            let mut rc: RECT = std::mem::zeroed();
            windows_sys::Win32::UI::WindowsAndMessaging::GetClientRect(hwnd, &mut rc);

            let bg_brush = CreateSolidBrush(rgb(0x09, 0x0c, 0x10));
            FillRect(hdc, &rc, bg_brush);
            DeleteObject(bg_brush as _);

            let border_brush = CreateSolidBrush(st.border_color);
            FrameRect(hdc, &rc, border_brush);
            DeleteObject(border_brush as _);

            let font_name = to_wide("Consolas");
            let font = CreateFontW(
                16,
                0,
                0,
                0,
                700,
                0,
                0,
                0,
                0,
                0,
                0,
                0,
                0,
                font_name.as_ptr(),
            );
            let old_font = SelectObject(hdc, font as _);
            SetBkMode(hdc, TRANSPARENT as i32);
            SetTextColor(hdc, st.text_color);

            let mut text_rc = RECT {
                left: rc.left + 10,
                top: rc.top + 7,
                right: rc.right - 10,
                bottom: rc.bottom - 7,
            };
            let mut wide = to_wide(&st.text);
            DrawTextW(
                hdc,
                wide.as_mut_ptr(),
                -1,
                &mut text_rc,
                DT_LEFT | DT_WORDBREAK,
            );

            SelectObject(hdc, old_font);
            DeleteObject(font as _);
            let _ = CreatePen(PS_SOLID, 1, st.border_color);
            EndPaint(hwnd, &ps);
            0
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn main() {
    STATE.get_or_init(|| Mutex::new(HudState::default()));

    unsafe {
        let hinstance = GetModuleHandleW(std::ptr::null());
        let class_name = to_wide("GameLapRustHUD");

        let wc = WNDCLASSW {
            style: 0,
            lpfnWndProc: Some(wnd_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinstance,
            hIcon: std::ptr::null_mut(),
            hCursor: std::ptr::null_mut(),
            hbrBackground: std::ptr::null_mut(),
            lpszMenuName: std::ptr::null(),
            lpszClassName: class_name.as_ptr(),
        };
        RegisterClassW(&wc);

        let ex_style = WS_EX_TOPMOST | WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOOLWINDOW;
        let title = to_wide("GameLap");
        let hwnd = CreateWindowExW(
            ex_style,
            class_name.as_ptr(),
            title.as_ptr(),
            WS_POPUP,
            12,
            12,
            620,
            34,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            hinstance,
            std::ptr::null(),
        );

        SetLayeredWindowAttributes(hwnd, 0, 235, LWA_ALPHA);
        ShowWindow(hwnd, SW_SHOW);

        RegisterHotKey(hwnd, ID_F8, 0, VK_F8 as u32);
        RegisterHotKey(hwnd, ID_F9, 0, VK_F9 as u32);
        RegisterHotKey(hwnd, ID_F10, 0, VK_F10 as u32);
        RegisterHotKey(hwnd, ID_F12, 0, VK_F12 as u32);

        SetTimer(hwnd, TIMER_ID, 1000, None);
        refresh_metrics(hwnd);

        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}
