#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

use eframe::egui;
use nvml_wrapper::enum_wrappers::device::TemperatureSensor;
use nvml_wrapper::Nvml;
use std::net::{SocketAddr, TcpStream};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use sysinfo::{Networks, ProcessesToUpdate, System};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Hotkey {
    F4,
    F5,
    F6,
    F7,
    F8,
    F9,
    F10,
    F11,
    F12,
}

#[derive(Clone)]
pub struct MediaInfo {
    pub title: String,
    pub source: String,
    pub pos_secs: Option<u64>,
    pub len_secs: Option<u64>,
}

#[derive(Clone)]
struct MetricsSnapshot {
    cpu_pct: f32,
    cpu_ghz: f32,
    cpu_temp: Option<f32>,
    ram_pct: f32,
    ram_used_gb: f64,
    ram_tot_gb: f64,
    gpu_pct: Option<f32>,
    gpu_temp: Option<f32>,
    bat_str: String,
    on_battery: bool,
    dl_str: String,
    ul_str: String,
    ping_ms: Option<u128>,
    media_title: String,
    media_source: String,
    media_pct: f32,
    top_procs: Vec<(String, f64)>,
}

impl Default for MetricsSnapshot {
    fn default() -> Self {
        Self {
            cpu_pct: 0.0,
            cpu_ghz: 0.0,
            cpu_temp: None,
            ram_pct: 0.0,
            ram_used_gb: 0.0,
            ram_tot_gb: 0.0,
            gpu_pct: None,
            gpu_temp: None,
            bat_str: String::new(),
            on_battery: false,
            dl_str: "0K".into(),
            ul_str: "0K".into(),
            ping_ms: None,
            media_title: String::new(),
            media_source: "other".into(),
            media_pct: -1.0,
            top_procs: Vec::new(),
        }
    }
}

#[derive(Clone)]
struct DiagMessage {
    lead: String,
    lead_color: egui::Color32,
    rest: String,
    rest_color: egui::Color32,
    expires: Instant,
}

pub struct SharedState {
    snap: MetricsSnapshot,
    hotkeys: Vec<Hotkey>,
    has_global_hotkeys: bool,
    diag: Option<DiagMessage>,
}

#[cfg(target_os = "linux")]
mod platform {
    use super::{Hotkey, MediaInfo, SharedState};
    use std::collections::HashMap;
    use std::path::PathBuf;
    use std::process::Command;
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, SystemTime, UNIX_EPOCH};
    use sysinfo::System;
    use x11rb::connection::Connection;
    use x11rb::protocol::xproto::{
        self, ClientMessageData, ClientMessageEvent, ConnectionExt, EventMask,
    };

    pub fn init_env() {
        if std::env::var_os("DISPLAY").is_some() {
            std::env::remove_var("WAYLAND_DISPLAY");
        }
    }

    pub fn config_path() -> PathBuf {
        let base = std::env::var("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|_| {
                PathBuf::from(std::env::var("HOME").unwrap_or_else(|_| "/tmp".into())).join(".config")
            });
        base.join("gamelap").join("config.json")
    }

    pub fn query_cpu_temp_c() -> Option<f32> {
        if let Ok(entries) = std::fs::read_dir("/sys/class/hwmon") {
            for entry in entries.flatten() {
                let dir = entry.path();
                let name = std::fs::read_to_string(dir.join("name"))
                    .unwrap_or_default()
                    .trim()
                    .to_lowercase();
                if matches!(
                    name.as_str(),
                    "k10temp" | "coretemp" | "zenpower" | "x86_pkg_temp" | "acpitz"
                ) {
                    if let Ok(raw) = std::fs::read_to_string(dir.join("temp1_input")) {
                        if let Ok(milli) = raw.trim().parse::<f32>() {
                            return Some(milli / 1000.0);
                        }
                    }
                }
            }
        }
        std::fs::read_to_string("/sys/class/thermal/thermal_zone0/temp")
            .ok()
            .and_then(|s| s.trim().parse::<f32>().ok())
            .map(|m| m / 1000.0)
    }

    pub fn query_battery() -> (String, bool) {
        let cap = std::fs::read_to_string("/sys/class/power_supply/BAT0/capacity")
            .or_else(|_| std::fs::read_to_string("/sys/class/power_supply/BAT1/capacity"))
            .ok()
            .and_then(|s| s.trim().parse::<u32>().ok());
        let ac = std::fs::read_to_string("/sys/class/power_supply/AC/online")
            .or_else(|_| std::fs::read_to_string("/sys/class/power_supply/ADP1/online"))
            .ok()
            .map(|s| s.trim() == "1")
            .unwrap_or(true);
        match cap {
            Some(pct) => (format!("{} {}%", if ac { "AC" } else { "BAT" }, pct), !ac),
            None => (String::new(), false),
        }
    }

    pub fn query_media(_sys: &System) -> Option<MediaInfo> {
        let out = Command::new("playerctl")
            .args([
                "metadata",
                "--format",
                "{{playerName}}|{{artist}} - {{title}}|{{position}}|{{mpris:length}}",
            ])
            .output()
            .ok()?;
        if !out.status.success() {
            return None;
        }
        let raw = String::from_utf8_lossy(&out.stdout).trim().to_string();
        let mut parts = raw.splitn(4, '|');
        let player = parts.next()?.trim();
        let title = parts.next()?.trim().trim_start_matches(" - ").to_string();
        if title.is_empty() {
            return None;
        }
        let pos_us = parts.next().and_then(|s| s.trim().parse::<u64>().ok());
        let len_us = parts.next().and_then(|s| s.trim().parse::<u64>().ok());

        let low = format!("{} {}", player, title).to_lowercase();
        let src = if low.contains("spotify") {
            "spotify"
        } else if low.contains("youtube") {
            "youtube"
        } else if low.contains("twitch") {
            "twitch"
        } else if low.contains("netflix") {
            "netflix"
        } else {
            "other"
        };

        Some(MediaInfo {
            title,
            source: src.to_string(),
            pos_secs: pos_us.map(|u| u / 1_000_000),
            len_secs: len_us.map(|u| u / 1_000_000).filter(|&l| l > 0),
        })
    }

    pub fn media_prev() {
        let _ = Command::new("playerctl").arg("previous").spawn();
    }
    pub fn media_play_pause() {
        let _ = Command::new("playerctl").arg("play-pause").spawn();
    }
    pub fn media_next() {
        let _ = Command::new("playerctl").arg("next").spawn();
    }

    pub fn toggle_mute() {
        if Command::new("pactl")
            .args(["set-sink-mute", "@DEFAULT_SINK@", "toggle"])
            .spawn()
            .is_err()
        {
            let _ = Command::new("amixer").args(["set", "Master", "toggle"]).spawn();
        }
    }

    pub fn take_screenshot() -> Option<String> {
        let home = std::env::var("HOME").unwrap_or_else(|_| "/tmp".into());
        let dir = PathBuf::from(home).join("Pictures").join("GameLap");
        let _ = std::fs::create_dir_all(&dir);
        let ts = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let fname = format!("screenshot_{}.png", ts);
        let path = dir.join(&fname);
        let p_str = path.to_string_lossy().to_string();

        let cmds: &[(&str, &[&str])] = &[
            ("grim", &[&p_str]),
            ("gnome-screenshot", &["-f", &p_str]),
            ("xfce4-screenshooter", &["-f", "-s", &p_str]),
            ("scrot", &[&p_str]),
            ("import", &["-window", "root", &p_str]),
        ];
        for (bin, args) in cmds {
            if Command::new(bin).args(*args).spawn().is_ok() {
                return Some(fname);
            }
        }
        None
    }

    pub fn spawn_hotkey_worker(shared: Arc<Mutex<SharedState>>) {
        let Ok((conn, _)) = x11rb::connect(None) else {
            return;
        };
        if let Ok(mut st) = shared.lock() {
            st.has_global_hotkeys = true;
        }
        std::thread::spawn(move || {
            let setup = conn.setup();
            let min_kc = setup.min_keycode;
            let max_kc = setup.max_keycode;
            let Ok(cookie) = xproto::get_keyboard_mapping(&conn, min_kc, max_kc - min_kc + 1) else {
                return;
            };
            let Ok(mapping) = cookie.reply() else {
                return;
            };
            let per = mapping.keysyms_per_keycode as usize;
            if per == 0 {
                return;
            }
            let mut sym_to_kcs: HashMap<u32, Vec<u8>> = HashMap::new();
            for kc in min_kc..=max_kc {
                let idx = (kc - min_kc) as usize * per;
                if let Some(&sym) = mapping.keysyms.get(idx) {
                    if sym != 0 {
                        sym_to_kcs.entry(sym).or_default().push(kc);
                    }
                }
            }
            let is_down = |keys: &[u8; 32], sym: u32| -> bool {
                sym_to_kcs.get(&sym).map_or(false, |kcs| {
                    kcs.iter().any(|&kc| {
                        let b = (kc / 8) as usize;
                        let bit = kc % 8;
                        b < 32 && (keys[b] & (1 << bit)) != 0
                    })
                })
            };
            let targets = [
                (0xffc1_u32, Hotkey::F4),
                (0xffc2_u32, Hotkey::F5),
                (0xffc3_u32, Hotkey::F6),
                (0xffc4_u32, Hotkey::F7),
                (0xffc5_u32, Hotkey::F8),
                (0xffc6_u32, Hotkey::F9),
                (0xffc7_u32, Hotkey::F10),
                (0xffc8_u32, Hotkey::F11),
                (0xffc9_u32, Hotkey::F12),
            ];
            let mut prev = [false; 9];
            loop {
                if let Ok(c) = xproto::query_keymap(&conn) {
                    if let Ok(reply) = c.reply() {
                        let ctrl = is_down(&reply.keys, 0xffe3) || is_down(&reply.keys, 0xffe4);
                        let mut fired = Vec::new();
                        for (i, &(sym, hk)) in targets.iter().enumerate() {
                            let down = ctrl && is_down(&reply.keys, sym);
                            if down && !prev[i] {
                                fired.push(hk);
                            }
                            prev[i] = down;
                        }
                        if !fired.is_empty() {
                            if let Ok(mut st) = shared.lock() {
                                st.hotkeys.extend(fired);
                            }
                        }
                    }
                }
                std::thread::sleep(Duration::from_millis(50));
            }
        });
    }

    pub fn apply_always_on_top() {
        let Ok((conn, screen_num)) = x11rb::connect(None) else {
            return;
        };
        let root = conn.setup().roots[screen_num].root;
        let Ok(wm_name_atom) = conn.intern_atom(false, b"WM_NAME").and_then(|c| c.reply()) else {
            return;
        };
        let Ok(net_wm_name_atom) = conn.intern_atom(false, b"_NET_WM_NAME").and_then(|c| c.reply()) else {
            return;
        };
        let Ok(net_wm_state) = conn.intern_atom(false, b"_NET_WM_STATE").and_then(|c| c.reply()) else {
            return;
        };
        let Ok(state_above) = conn.intern_atom(false, b"_NET_WM_STATE_ABOVE").and_then(|c| c.reply()) else {
            return;
        };
        let Ok(state_sticky) = conn.intern_atom(false, b"_NET_WM_STATE_STICKY").and_then(|c| c.reply()) else {
            return;
        };
        let Ok(tree) = xproto::query_tree(&conn, root).and_then(|c| c.reply()) else {
            return;
        };
        for win in tree.children {
            let mut matched = false;
            for atom in [net_wm_name_atom.atom, wm_name_atom.atom] {
                if let Ok(prop) = xproto::get_property(&conn, false, win, atom, 0u32, 0, 64).and_then(|c| c.reply()) {
                    if String::from_utf8_lossy(&prop.value).contains("GameLap") {
                        matched = true;
                        break;
                    }
                }
            }
            if matched {
                let ev = ClientMessageEvent {
                    response_type: xproto::CLIENT_MESSAGE_EVENT,
                    format: 32,
                    sequence: 0,
                    window: win,
                    type_: net_wm_state.atom,
                    data: ClientMessageData::from([
                        1u32,
                        state_above.atom,
                        state_sticky.atom,
                        1u32,
                        0u32,
                    ]),
                };
                let _ = xproto::send_event(
                    &conn,
                    false,
                    root,
                    EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY,
                    ev,
                );
                let _ = conn.flush();
                break;
            }
        }
    }
}

#[cfg(target_os = "windows")]
mod platform {
    use super::{Hotkey, MediaInfo, SharedState};
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt;
    use std::path::PathBuf;
    use std::process::Command;
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, SystemTime, UNIX_EPOCH};
    use sysinfo::System;
    use windows_sys::Win32::Foundation::{BOOL, HWND, LPARAM};
    use windows_sys::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        keybd_event, GetAsyncKeyState, KEYEVENTF_KEYUP, VK_CONTROL, VK_F10, VK_F11, VK_F12,
        VK_F4, VK_F5, VK_F6, VK_F7, VK_F8, VK_F9, VK_MEDIA_NEXT_TRACK, VK_MEDIA_PLAY_PAUSE,
        VK_MEDIA_PREV_TRACK, VK_VOLUME_MUTE,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetWindowTextLengthW, GetWindowTextW, GetWindowThreadProcessId,
        IsWindowVisible,
    };

    pub fn init_env() {}

    pub fn config_path() -> PathBuf {
        let base = std::env::var("APPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|_| PathBuf::from("."));
        base.join("GameLap").join("config.json")
    }

    pub fn query_cpu_temp_c() -> Option<f32> {
        None
    }

    pub fn query_battery() -> (String, bool) {
        let mut power = SYSTEM_POWER_STATUS {
            ACLineStatus: 0,
            BatteryFlag: 0,
            BatteryLifePercent: 255,
            SystemStatusFlag: 0,
            BatteryLifeTime: 0,
            BatteryFullLifeTime: 0,
        };
        unsafe {
            if GetSystemPowerStatus(&mut power) != 0 && power.BatteryLifePercent <= 100 {
                let ac = power.ACLineStatus == 1;
                return (
                    format!("{} {}%", if ac { "AC" } else { "BAT" }, power.BatteryLifePercent),
                    !ac,
                );
            }
        }
        (String::new(), false)
    }

    fn find_window_for_pids(pids: &[u32], ignore_exact: &[&str], media_filter: bool) -> Option<String> {
        if pids.is_empty() {
            return None;
        }
        struct Search<'a> {
            pids: &'a [u32],
            ignore_exact: &'a [&'a str],
            media_filter: bool,
            found: Option<String>,
        }
        unsafe extern "system" fn cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
            if IsWindowVisible(hwnd) == 0 {
                return 1;
            }
            let s = &mut *(lparam as *mut Search);
            let mut pid: u32 = 0;
            GetWindowThreadProcessId(hwnd, &mut pid);
            if !s.pids.contains(&pid) {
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
            if title.is_empty() || s.ignore_exact.contains(&title.as_str()) {
                return 1;
            }
            if s.media_filter {
                let low = title.to_lowercase();
                let keys = [
                    "youtube", "twitch", "netflix", "prime video", "hotstar",
                    "crunchyroll", "vimeo", "soundcloud", "spotify", "▶",
                    "watch ", "episode", "live",
                ];
                if !keys.iter().any(|k| low.contains(k)) {
                    return 1;
                }
            }
            s.found = Some(title);
            0
        }
        let mut search = Search {
            pids,
            ignore_exact,
            media_filter,
            found: None,
        };
        unsafe {
            EnumWindows(Some(cb), &mut search as *mut Search as LPARAM);
        }
        search.found
    }

    pub fn query_media(sys: &System) -> Option<MediaInfo> {
        let spotify_pids: Vec<u32> = sys
            .processes()
            .iter()
            .filter(|(_, p)| p.name().to_string_lossy().eq_ignore_ascii_case("spotify.exe"))
            .map(|(pid, _)| pid.as_u32())
            .collect();
        if let Some(title) = find_window_for_pids(
            &spotify_pids,
            &["Spotify", "Spotify Free", "Spotify Premium"],
            false,
        ) {
            return Some(MediaInfo {
                title,
                source: "spotify".into(),
                pos_secs: None,
                len_secs: None,
            });
        }

        let browsers = ["chrome.exe", "msedge.exe", "firefox.exe", "brave.exe", "opera.exe"];
        let browser_pids: Vec<u32> = sys
            .processes()
            .iter()
            .filter(|(_, p)| {
                let n = p.name().to_string_lossy().to_lowercase();
                browsers.iter().any(|b| *b == n)
            })
            .map(|(pid, _)| pid.as_u32())
            .collect();
        if let Some(mut title) = find_window_for_pids(&browser_pids, &[], true) {
            let low = title.to_lowercase();
            let src = if low.contains("youtube") {
                "youtube"
            } else if low.contains("twitch") {
                "twitch"
            } else if low.contains("netflix") {
                "netflix"
            } else {
                "other"
            };
            for suffix in [" - Google Chrome", " - Microsoft Edge", " - Mozilla Firefox", " - Brave", " - Opera"] {
                if let Some(stripped) = title.strip_suffix(suffix) {
                    title = stripped.to_string();
                }
            }
            return Some(MediaInfo {
                title,
                source: src.into(),
                pos_secs: None,
                len_secs: None,
            });
        }
        None
    }

    fn send_vk(vk: u16) {
        unsafe {
            keybd_event(vk as u8, 0, 0, 0);
            keybd_event(vk as u8, 0, KEYEVENTF_KEYUP, 0);
        }
    }

    pub fn media_prev() {
        send_vk(VK_MEDIA_PREV_TRACK);
    }
    pub fn media_play_pause() {
        send_vk(VK_MEDIA_PLAY_PAUSE);
    }
    pub fn media_next() {
        send_vk(VK_MEDIA_NEXT_TRACK);
    }
    pub fn toggle_mute() {
        send_vk(VK_VOLUME_MUTE);
    }

    pub fn take_screenshot() -> Option<String> {
        let user_profile = std::env::var("USERPROFILE").ok()?;
        let dir = PathBuf::from(user_profile).join("Pictures").join("GameLap");
        let _ = std::fs::create_dir_all(&dir);
        let ts = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let fname = format!("screenshot_{}.png", ts);
        let path = dir.join(&fname);
        let ps = format!(
            "Add-Type -AssemblyName System.Windows.Forms,System.Drawing; $b=[System.Windows.Forms.Screen]::PrimaryScreen.Bounds; $bmp=New-Object System.Drawing.Bitmap($b.Width,$b.Height); $g=[System.Drawing.Graphics]::FromImage($bmp); $g.CopyFromScreen($b.Location,[System.Drawing.Point]::Empty,$b.Size); $bmp.Save('{}')",
            path.to_string_lossy().replace('\'', "''")
        );
        if Command::new("powershell")
            .args(["-NoProfile", "-WindowStyle", "Hidden", "-Command", &ps])
            .spawn()
            .is_ok()
        {
            return Some(fname);
        }
        None
    }

    pub fn spawn_hotkey_worker(shared: Arc<Mutex<SharedState>>) {
        if let Ok(mut st) = shared.lock() {
            st.has_global_hotkeys = true;
        }
        std::thread::spawn(move || {
            let targets = [
                (VK_F4, Hotkey::F4),
                (VK_F5, Hotkey::F5),
                (VK_F6, Hotkey::F6),
                (VK_F7, Hotkey::F7),
                (VK_F8, Hotkey::F8),
                (VK_F9, Hotkey::F9),
                (VK_F10, Hotkey::F10),
                (VK_F11, Hotkey::F11),
                (VK_F12, Hotkey::F12),
            ];
            let mut prev = [false; 9];
            loop {
                unsafe {
                    let ctrl = (GetAsyncKeyState(VK_CONTROL as i32) as u16 & 0x8000) != 0;
                    let mut fired = Vec::new();
                    for (i, &(vk, hk)) in targets.iter().enumerate() {
                        let down = ctrl && ((GetAsyncKeyState(vk as i32) as u16 & 0x8000) != 0);
                        if down && !prev[i] {
                            fired.push(hk);
                        }
                        prev[i] = down;
                    }
                    if !fired.is_empty() {
                        if let Ok(mut st) = shared.lock() {
                            st.hotkeys.extend(fired);
                        }
                    }
                }
                std::thread::sleep(Duration::from_millis(50));
            }
        });
    }

    pub fn apply_always_on_top() {}
}

struct GameLapApp {
    shared: Arc<Mutex<SharedState>>,
    expanded: bool,
    locked: bool,
    show_controls: bool,
    visible: bool,
    passthrough_applied_once: bool,
    ewmh_applied: bool,
    frame_count: u32,
    last_win_size: egui::Vec2,
    last_pos: Option<egui::Pos2>,
    was_dragging: bool,
}

impl GameLapApp {
    fn new(shared: Arc<Mutex<SharedState>>) -> Self {
        let locked_default = shared.lock().map(|s| s.has_global_hotkeys).unwrap_or(false);
        Self {
            shared,
            expanded: false,
            locked: locked_default,
            show_controls: !locked_default,
            visible: true,
            passthrough_applied_once: false,
            ewmh_applied: false,
            frame_count: 0,
            last_win_size: egui::vec2(480.0, 44.0),
            last_pos: None,
            was_dragging: false,
        }
    }
}

fn load_position() -> (f32, f32) {
    if let Ok(txt) = std::fs::read_to_string(platform::config_path()) {
        let nums: Vec<f32> = txt
            .split(|c: char| !c.is_ascii_digit() && c != '-' && c != '.')
            .filter(|s| !s.is_empty())
            .filter_map(|s| s.parse::<f32>().ok())
            .collect();
        if nums.len() >= 2 {
            return (nums[0], nums[1]);
        }
    }
    (14.0, 14.0)
}

fn save_position(x: f32, y: f32) {
    let p = platform::config_path();
    if let Some(dir) = p.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = std::fs::write(p, format!("{{\"x\": {}, \"y\": {}}}", x as i32, y as i32));
}

fn format_rate(bytes_per_sec: f64) -> String {
    let mb = bytes_per_sec / (1024.0 * 1024.0);
    if mb >= 1.0 {
        format!("{:.1}M", mb)
    } else {
        format!("{:.0}K", bytes_per_sec / 1024.0)
    }
}

fn measure_ping_ms() -> Option<u128> {
    let addr: SocketAddr = "1.1.1.1:443".parse().ok()?;
    let t0 = Instant::now();
    TcpStream::connect_timeout(&addr, Duration::from_millis(1200)).ok()?;
    Some(t0.elapsed().as_millis())
}

fn query_gpu(nvml: Option<&Nvml>) -> (Option<f32>, Option<f32>) {
    if let Some(n) = nvml {
        if let Ok(dev) = n.device_by_index(0) {
            let load = dev.utilization_rates().ok().map(|u| u.gpu as f32);
            let temp = dev.temperature(TemperatureSensor::Gpu).ok().map(|t| t as f32);
            if load.is_some() || temp.is_some() {
                return (load, temp);
            }
        }
    }
    #[cfg(target_os = "linux")]
    {
        let busy = std::fs::read_to_string("/sys/class/drm/card0/device/gpu_busy_percent")
            .ok()
            .and_then(|s| s.trim().parse::<f32>().ok());
        return (busy, None);
    }
    #[cfg(not(target_os = "linux"))]
    (None, None)
}

fn build_diagnostics(snap: &MetricsSnapshot) -> DiagMessage {
    let top_str = snap
        .top_procs
        .first()
        .map(|(n, mb)| {
            if *mb >= 1024.0 {
                format!("{} ({:.1} GB)", n, mb / 1024.0)
            } else {
                format!("{} ({:.0} MB)", n, mb)
            }
        })
        .unwrap_or_else(|| "N/A".into());

    let mut parts: Vec<(&str, egui::Color32, String)> = Vec::new();
    if snap.on_battery {
        parts.push((
            "On Battery",
            egui::Color32::from_rgb(251, 191, 36),
            " — plug in AC for full FPS".into(),
        ));
    }
    if let Some(t) = snap.gpu_temp {
        if t >= 85.0 {
            parts.push((
                "GPU Hot",
                egui::Color32::from_rgb(248, 81, 73),
                format!(" ({:.0}°C) — boost fans or cap FPS", t),
            ));
        }
    }
    if snap.ram_pct >= 80.0 {
        parts.push((
            "High RAM",
            egui::Color32::from_rgb(248, 81, 73),
            format!(" ({:.0}%) — close {} to avoid stutter", snap.ram_pct, top_str),
        ));
    }
    if let Some(g) = snap.gpu_pct {
        if snap.cpu_pct >= 85.0 && g < 60.0 {
            parts.push((
                "CPU-Bound",
                egui::Color32::from_rgb(251, 191, 36),
                " — lower physics/crowd settings".into(),
            ));
        } else if g >= 95.0 && snap.cpu_pct < 70.0 {
            parts.push((
                "GPU-Maxed",
                egui::Color32::from_rgb(56, 189, 248),
                " — lower shadows/RT for more FPS".into(),
            ));
        }
    }

    let expires = Instant::now() + Duration::from_secs(60);
    if let Some((lead, col, rest)) = parts.into_iter().next() {
        DiagMessage {
            lead: lead.into(),
            lead_color: col,
            rest,
            rest_color: egui::Color32::from_rgb(203, 213, 225),
            expires,
        }
    } else {
        DiagMessage {
            lead: "Optimal for Gaming".into(),
            lead_color: egui::Color32::from_rgb(52, 211, 153),
            rest: format!(" — good headroom (top RAM: {})", top_str),
            rest_color: egui::Color32::from_rgb(203, 213, 225),
            expires,
        }
    }
}

fn spawn_metrics_worker(shared: Arc<Mutex<SharedState>>) {
    std::thread::spawn(move || {
        let mut sys = System::new_all();
        let mut networks = Networks::new_with_refreshed_list();
        let nvml = Nvml::init().ok();
        let mut last_ping = Instant::now() - Duration::from_secs(10);
        let mut ping_ms = None;
        let mut last_cpu_temp = Instant::now() - Duration::from_secs(10);
        let mut cpu_temp = None;
        let mut last_song: Option<String> = None;
        let mut song_start = Instant::now();
        let mut paused_elapsed = 0.0_f64;

        loop {
            sys.refresh_cpu_usage();
            sys.refresh_memory();
            sys.refresh_processes(ProcessesToUpdate::All, true);
            networks.refresh(true);

            let cpu_pct = sys.global_cpu_usage();
            let cpu_ghz = sys
                .cpus()
                .first()
                .map(|c| c.frequency() as f32 / 1000.0)
                .unwrap_or(0.0);

            if last_cpu_temp.elapsed() >= Duration::from_secs(3) {
                cpu_temp = platform::query_cpu_temp_c();
                last_cpu_temp = Instant::now();
            }

            let ram_tot_gb = sys.total_memory() as f64 / (1024.0 * 1024.0 * 1024.0);
            let ram_used_gb = sys.used_memory() as f64 / (1024.0 * 1024.0 * 1024.0);
            let ram_pct = if ram_tot_gb > 0.0 {
                ((ram_used_gb / ram_tot_gb) * 100.0) as f32
            } else {
                0.0
            };

            let (gpu_pct, gpu_temp) = query_gpu(nvml.as_ref());
            let (bat_str, on_battery) = platform::query_battery();

            let (rx, tx): (u64, u64) = networks
                .values()
                .fold((0, 0), |(r, t), d| (r + d.received(), t + d.transmitted()));
            let dl_str = format_rate(rx as f64);
            let ul_str = format_rate(tx as f64);

            if last_ping.elapsed() >= Duration::from_secs(5) {
                ping_ms = measure_ping_ms();
                last_ping = Instant::now();
            }

            let mut media_title = String::new();
            let mut media_source = "other".to_string();
            let mut media_pct = -1.0_f32;

            if let Some(m) = platform::query_media(&sys) {
                media_source = m.source.clone();
                if let (Some(pos), Some(len)) = (m.pos_secs, m.len_secs) {
                    media_pct = (pos as f32 / len as f32).clamp(0.0, 1.0);
                    let short: String = m.title.chars().take(32).collect();
                    media_title = format!("{}  [{}:{:02}]", short, pos / 60, pos % 60);
                } else if m.source == "spotify" {
                    if last_song.as_deref() != Some(&m.title) {
                        last_song = Some(m.title.clone());
                        song_start = Instant::now();
                        paused_elapsed = 0.0;
                    } else if paused_elapsed > 0.0 {
                        song_start = Instant::now() - Duration::from_secs_f64(paused_elapsed);
                        paused_elapsed = 0.0;
                    }
                    let el = song_start.elapsed().as_secs();
                    media_pct = ((el % 210) as f32 / 210.0).min(1.0);
                    let short: String = m.title.chars().take(32).collect();
                    media_title = format!("{}  [{}:{:02}]", short, el / 60, el % 60);
                } else {
                    media_title = m.title.chars().take(42).collect();
                }
            } else if last_song.is_some() && paused_elapsed == 0.0 {
                paused_elapsed = song_start.elapsed().as_secs_f64();
            }

            let mut top_procs: Vec<(String, f64)> = sys
                .processes()
                .values()
                .map(|p| {
                    (
                        p.name().to_string_lossy().to_string(),
                        p.memory() as f64 / (1024.0 * 1024.0),
                    )
                })
                .collect();
            top_procs.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
            top_procs.truncate(5);

            if let Ok(mut st) = shared.lock() {
                st.snap = MetricsSnapshot {
                    cpu_pct,
                    cpu_ghz,
                    cpu_temp,
                    ram_pct,
                    ram_used_gb,
                    ram_tot_gb,
                    gpu_pct,
                    gpu_temp,
                    bat_str,
                    on_battery,
                    dl_str,
                    ul_str,
                    ping_ms,
                    media_title,
                    media_source,
                    media_pct,
                    top_procs,
                };
                if let Some(d) = &st.diag {
                    if Instant::now() > d.expires {
                        st.diag = None;
                    }
                }
            }

            std::thread::sleep(Duration::from_secs(1));
        }
    });
}

fn draw_media_logo(ui: &mut egui::Ui, source: &str) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(16.0, 16.0), egui::Sense::hover());
    let p = ui.painter();
    let c = rect.center();
    if source == "spotify" {
        p.circle_filled(c, 7.0, egui::Color32::from_rgb(29, 185, 84));
        let dark = egui::Stroke::new(1.3, egui::Color32::from_rgb(11, 15, 20));
        for dy in [-2.0_f32, 0.2, 2.4] {
            p.line_segment(
                [egui::pos2(c.x - 3.5, c.y + dy), egui::pos2(c.x + 3.5, c.y + dy - 0.5)],
                dark,
            );
        }
    } else {
        let col = match source {
            "youtube" => egui::Color32::from_rgb(255, 0, 0),
            "twitch" => egui::Color32::from_rgb(145, 70, 255),
            "netflix" => egui::Color32::from_rgb(229, 9, 20),
            _ => egui::Color32::from_rgb(56, 189, 248),
        };
        p.rect_filled(egui::Rect::from_center_size(c, egui::vec2(14.0, 11.0)), 3.0, col);
        p.add(egui::Shape::convex_polygon(
            vec![
                egui::pos2(c.x - 2.0, c.y - 3.0),
                egui::pos2(c.x - 2.0, c.y + 3.0),
                egui::pos2(c.x + 3.0, c.y),
            ],
            egui::Color32::WHITE,
            egui::Stroke::NONE,
        ));
    }
}

fn draw_metric_icon(ui: &mut egui::Ui, kind: &str, color: egui::Color32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(14.0, 14.0), egui::Sense::hover());
    let p = ui.painter();
    let stroke = egui::Stroke::new(1.3, color);
    let ox = rect.min.x;
    let oy = rect.min.y;
    match kind {
        "cpu" => {
            p.rect_stroke(egui::Rect::from_min_size(egui::pos2(ox + 3.5, oy + 3.5), egui::vec2(7.0, 7.0)), 1.5, stroke, egui::StrokeKind::Middle);
            p.rect_stroke(egui::Rect::from_min_size(egui::pos2(ox + 5.5, oy + 5.5), egui::vec2(3.0, 3.0)), 0.0, stroke, egui::StrokeKind::Middle);
            for pos in [5.0, 9.0] {
                p.line_segment([egui::pos2(ox + pos, oy + 1.0), egui::pos2(ox + pos, oy + 3.0)], stroke);
                p.line_segment([egui::pos2(ox + pos, oy + 11.0), egui::pos2(ox + pos, oy + 13.0)], stroke);
                p.line_segment([egui::pos2(ox + 1.0, oy + pos), egui::pos2(ox + 3.0, oy + pos)], stroke);
                p.line_segment([egui::pos2(ox + 11.0, oy + pos), egui::pos2(ox + 13.0, oy + pos)], stroke);
            }
        }
        "ram" => {
            p.rect_stroke(egui::Rect::from_min_size(egui::pos2(ox + 1.5, oy + 4.0), egui::vec2(11.0, 6.0)), 1.2, stroke, egui::StrokeKind::Middle);
            for x in [4.0, 7.0, 10.0] {
                p.line_segment([egui::pos2(ox + x, oy + 5.5), egui::pos2(ox + x, oy + 8.5)], stroke);
            }
        }
        "gpu" => {
            p.rect_stroke(egui::Rect::from_min_size(egui::pos2(ox + 1.5, oy + 3.0), egui::vec2(11.0, 8.0)), 1.5, stroke, egui::StrokeKind::Middle);
            p.circle_stroke(egui::pos2(ox + 7.0, oy + 7.0), 2.5, stroke);
        }
        "bat" => {
            p.rect_stroke(egui::Rect::from_min_size(egui::pos2(ox + 1.5, oy + 4.0), egui::vec2(9.5, 6.0)), 1.2, stroke, egui::StrokeKind::Middle);
            p.line_segment([egui::pos2(ox + 12.0, oy + 5.5), egui::pos2(ox + 12.0, oy + 8.5)], stroke);
            p.rect_filled(egui::Rect::from_min_size(egui::pos2(ox + 3.0, oy + 5.5), egui::vec2(5.5, 3.0)), 0.0, color);
        }
        _ => {
            p.line_segment([egui::pos2(ox + 7.0, oy + 2.0), egui::pos2(ox + 7.0, oy + 11.0)], stroke);
            p.line_segment([egui::pos2(ox + 4.0, oy + 8.0), egui::pos2(ox + 7.0, oy + 11.0)], stroke);
            p.line_segment([egui::pos2(ox + 10.0, oy + 8.0), egui::pos2(ox + 7.0, oy + 11.0)], stroke);
        }
    }
}

fn draw_polyline(p: &egui::Painter, pts: &[egui::Pos2], stroke: egui::Stroke) {
    for w in pts.windows(2) {
        p.line_segment([w[0], w[1]], stroke);
    }
}

fn icon_button(ui: &mut egui::Ui, kind: &str, tip: &str, color: egui::Color32, hovered_any: &mut bool) -> bool {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(26.0, 22.0), egui::Sense::click());
    if resp.hovered() || resp.is_pointer_button_down_on() {
        *hovered_any = true;
    }
    let bg = if resp.hovered() {
        egui::Color32::from_rgba_unmultiplied(56, 189, 248, 55)
    } else {
        egui::Color32::from_rgba_unmultiplied(255, 255, 255, 18)
    };
    let border = if resp.hovered() {
        egui::Stroke::new(1.0, egui::Color32::from_rgb(56, 189, 248))
    } else {
        egui::Stroke::new(1.0, egui::Color32::from_rgba_unmultiplied(255, 255, 255, 30))
    };
    let p = ui.painter();
    p.rect_filled(rect, 5.0, bg);
    p.rect_stroke(rect, 5.0, border, egui::StrokeKind::Middle);

    let c = rect.center();
    let st = egui::Stroke::new(1.35, color);
    match kind {
        "prev" => {
            p.rect_filled(egui::Rect::from_min_size(egui::pos2(c.x - 5.0, c.y - 3.5), egui::vec2(1.6, 7.0)), 0.6, color);
            p.add(egui::Shape::convex_polygon(vec![egui::pos2(c.x + 4.5, c.y - 4.0), egui::pos2(c.x + 4.5, c.y + 4.0), egui::pos2(c.x - 1.5, c.y)], color, egui::Stroke::NONE));
        }
        "play" => {
            p.add(egui::Shape::convex_polygon(vec![egui::pos2(c.x - 3.0, c.y - 4.0), egui::pos2(c.x - 3.0, c.y + 4.0), egui::pos2(c.x + 4.0, c.y)], color, egui::Stroke::NONE));
        }
        "next" => {
            p.add(egui::Shape::convex_polygon(vec![egui::pos2(c.x - 4.5, c.y - 4.0), egui::pos2(c.x - 4.5, c.y + 4.0), egui::pos2(c.x + 1.5, c.y)], color, egui::Stroke::NONE));
            p.rect_filled(egui::Rect::from_min_size(egui::pos2(c.x + 3.0, c.y - 3.5), egui::vec2(1.6, 7.0)), 0.6, color);
        }
        "mute" => {
            p.add(egui::Shape::convex_polygon(
                vec![
                    egui::pos2(c.x - 5.0, c.y - 2.0),
                    egui::pos2(c.x - 2.5, c.y - 2.0),
                    egui::pos2(c.x, c.y - 4.2),
                    egui::pos2(c.x, c.y + 4.2),
                    egui::pos2(c.x - 2.5, c.y + 2.0),
                    egui::pos2(c.x - 5.0, c.y + 2.0),
                ],
                color,
                egui::Stroke::NONE,
            ));
            p.line_segment([egui::pos2(c.x + 2.0, c.y - 2.2), egui::pos2(c.x + 5.0, c.y + 2.2)], st);
            p.line_segment([egui::pos2(c.x + 5.0, c.y - 2.2), egui::pos2(c.x + 2.0, c.y + 2.2)], st);
        }
        "cap" => {
            p.rect_stroke(egui::Rect::from_center_size(egui::pos2(c.x, c.y + 0.5), egui::vec2(10.5, 7.2)), 1.8, st, egui::StrokeKind::Middle);
            p.line_segment([egui::pos2(c.x - 2.0, c.y - 3.2), egui::pos2(c.x - 1.2, c.y - 4.8)], st);
            p.line_segment([egui::pos2(c.x - 1.2, c.y - 4.8), egui::pos2(c.x + 1.2, c.y - 4.8)], st);
            p.line_segment([egui::pos2(c.x + 1.2, c.y - 4.8), egui::pos2(c.x + 2.0, c.y - 3.2)], st);
            p.circle_stroke(egui::pos2(c.x, c.y + 0.5), 1.8, st);
        }
        "eval" => {
            let pts = [
                egui::pos2(c.x - 5.5, c.y),
                egui::pos2(c.x - 3.0, c.y),
                egui::pos2(c.x - 1.2, c.y - 4.0),
                egui::pos2(c.x + 1.2, c.y + 4.0),
                egui::pos2(c.x + 3.0, c.y),
                egui::pos2(c.x + 5.5, c.y),
            ];
            draw_polyline(p, &pts, st);
        }
        "exp" => {
            draw_polyline(p, &[egui::pos2(c.x - 4.5, c.y - 1.5), egui::pos2(c.x - 4.5, c.y - 4.5), egui::pos2(c.x - 1.5, c.y - 4.5)], st);
            draw_polyline(p, &[egui::pos2(c.x + 1.5, c.y - 4.5), egui::pos2(c.x + 4.5, c.y - 4.5), egui::pos2(c.x + 4.5, c.y - 1.5)], st);
            draw_polyline(p, &[egui::pos2(c.x - 4.5, c.y + 1.5), egui::pos2(c.x - 4.5, c.y + 4.5), egui::pos2(c.x - 1.5, c.y + 4.5)], st);
            draw_polyline(p, &[egui::pos2(c.x + 1.5, c.y + 4.5), egui::pos2(c.x + 4.5, c.y + 4.5), egui::pos2(c.x + 4.5, c.y + 1.5)], st);
        }
        _ => {
            p.rect_stroke(egui::Rect::from_center_size(egui::pos2(c.x, c.y + 2.0), egui::vec2(7.6, 5.5)), 1.5, st, egui::StrokeKind::Middle);
            let arc = [
                egui::pos2(c.x - 2.3, c.y - 0.8),
                egui::pos2(c.x - 2.3, c.y - 3.2),
                egui::pos2(c.x, c.y - 4.5),
                egui::pos2(c.x + 2.3, c.y - 3.2),
                egui::pos2(c.x + 2.3, c.y - 0.8),
            ];
            draw_polyline(p, &arc, st);
        }
    }
    resp.on_hover_text(tip).clicked()
}

fn badge(ui: &mut egui::Ui, tint: egui::Color32, label_color: egui::Color32, kind: &str, val: &str) {
    egui::Frame::NONE
        .fill(tint)
        .corner_radius(7.0)
        .inner_margin(egui::Margin::symmetric(6, 2))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                draw_metric_icon(ui, kind, label_color);
                ui.label(
                    egui::RichText::new(val)
                        .monospace()
                        .strong()
                        .size(11.0)
                        .color(egui::Color32::from_rgb(248, 250, 252)),
                );
            });
        });
}

fn draw_media_progress(ui: &mut egui::Ui, pct: f32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(72.0, 4.0), egui::Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect, 2.0, egui::Color32::from_rgba_unmultiplied(255, 255, 255, 30));
    let fill_w = (72.0 * pct.clamp(0.0, 1.0)).max(2.0);
    let fill_rect = egui::Rect::from_min_size(rect.min, egui::vec2(fill_w, 4.0));
    p.rect_filled(fill_rect, 2.0, egui::Color32::from_rgb(29, 185, 84));
}

impl eframe::App for GameLapApp {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.0, 0.0, 0.0, 0.0]
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.frame_count = self.frame_count.saturating_add(1);
        if self.frame_count == 3 {
            if !self.ewmh_applied {
                self.ewmh_applied = true;
                platform::apply_always_on_top();
            }
            if self.locked && !self.passthrough_applied_once {
                self.passthrough_applied_once = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::MousePassthrough(true));
            }
        }

        let (snap, hotkeys, diag_opt) = {
            let mut st = self.shared.lock().unwrap();
            let hks = std::mem::take(&mut st.hotkeys);
            (st.snap.clone(), hks, st.diag.clone())
        };

        for hk in hotkeys {
            match hk {
                Hotkey::F4 => {
                    if let Some(fname) = platform::take_screenshot() {
                        if let Ok(mut st) = self.shared.lock() {
                            st.diag = Some(DiagMessage {
                                lead: "Screenshot saved".into(),
                                lead_color: egui::Color32::from_rgb(56, 189, 248),
                                rest: format!(" — {}", fname),
                                rest_color: egui::Color32::from_rgb(203, 213, 225),
                                expires: Instant::now() + Duration::from_secs(4),
                            });
                        }
                    }
                }
                Hotkey::F5 => platform::toggle_mute(),
                Hotkey::F6 => platform::media_prev(),
                Hotkey::F7 => platform::media_next(),
                Hotkey::F8 => platform::media_play_pause(),
                Hotkey::F9 => {
                    self.visible = !self.visible;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Visible(self.visible));
                    if self.visible && self.locked {
                        ctx.send_viewport_cmd(egui::ViewportCommand::MousePassthrough(true));
                    }
                }
                Hotkey::F10 if self.visible => {
                    self.locked = !self.locked;
                    self.show_controls = !self.locked;
                    ctx.send_viewport_cmd(egui::ViewportCommand::MousePassthrough(self.locked));
                }
                Hotkey::F11 if self.visible => {
                    if let Ok(mut st) = self.shared.lock() {
                        st.diag = Some(build_diagnostics(&st.snap));
                    }
                }
                Hotkey::F12 if self.visible => {
                    self.expanded = !self.expanded;
                }
                _ => {}
            }
        }

        let health_col = if snap.gpu_temp.unwrap_or(0.0) >= 85.0
            || snap.ram_pct >= 90.0
            || snap.cpu_pct >= 95.0
        {
            egui::Color32::from_rgb(248, 81, 73)
        } else if snap.gpu_temp.unwrap_or(0.0) >= 75.0 || snap.cpu_pct >= 85.0 {
            egui::Color32::from_rgb(251, 191, 36)
        } else {
            egui::Color32::from_rgb(52, 211, 153)
        };
        let border = if !self.locked {
            egui::Color32::from_rgb(56, 189, 248)
        } else {
            health_col
        };

        let mut hovered_interactive = false;
        let resp = egui::Area::new(egui::Id::new("gamelap_pill"))
            .fixed_pos(egui::pos2(1.0, 1.0))
            .show(ctx, |ui| {
                egui::Frame::NONE
                    .fill(egui::Color32::from_rgba_unmultiplied(12, 18, 30, 238))
                    .stroke(egui::Stroke::new(1.5, border))
                    .corner_radius(14.0)
                    .inner_margin(egui::Margin::symmetric(12, 8))
                    .show(ui, |ui| {
                        if self.expanded {
                            ui.horizontal(|ui| {
                                ui.colored_label(health_col, egui::RichText::new("●").size(10.0));
                                ui.vertical(|ui| {
                                    let mut lines = vec![
                                        format!("CPU : {:5.1}%  ({:.1}G)", snap.cpu_pct, snap.cpu_ghz),
                                        format!("RAM : {:5.1}%  ({:.1}/{:.1} GB)", snap.ram_pct, snap.ram_used_gb, snap.ram_tot_gb),
                                    ];
                                    if let Some(gp) = snap.gpu_pct {
                                        let t = snap.gpu_temp.map(|v| format!("  {:.0}°C", v)).unwrap_or_default();
                                        lines.push(format!("GPU : {:5.1}%{}", gp, t));
                                    }
                                    if !snap.bat_str.is_empty() {
                                        lines.push(snap.bat_str.clone());
                                    }
                                    lines.push(format!("NET : ↓{}  ↑{}", snap.dl_str, snap.ul_str));
                                    lines.push("── Top Processes ──".into());
                                    for (name, mb) in &snap.top_procs {
                                        let short: String = name.chars().take(18).collect();
                                        lines.push(format!("  {:<18} {:>5.0} MB", short, mb));
                                    }
                                    for l in lines {
                                        ui.label(
                                            egui::RichText::new(l)
                                                .monospace()
                                                .strong()
                                                .size(12.0)
                                                .color(egui::Color32::from_rgb(248, 250, 252)),
                                        );
                                    }
                                });
                            });
                        } else {
                            ui.horizontal(|ui| {
                                let dot_resp = ui.add(
                                    egui::Label::new(egui::RichText::new("●").size(10.0).color(health_col))
                                        .sense(egui::Sense::click()),
                                );
                                if dot_resp.hovered() || dot_resp.is_pointer_button_down_on() {
                                    hovered_interactive = true;
                                }
                                if dot_resp.clicked() {
                                    self.show_controls = !self.show_controls;
                                }
                                let mut cpu_val = if snap.cpu_ghz > 0.0 {
                                    format!("{:.0}% {:.1}G", snap.cpu_pct, snap.cpu_ghz)
                                } else {
                                    format!("{:.0}%", snap.cpu_pct)
                                };
                                if let Some(ct) = snap.cpu_temp {
                                    cpu_val.push_str(&format!(" {:.0}°", ct));
                                }
                                badge(ui, egui::Color32::from_rgba_unmultiplied(56, 189, 248, 30), egui::Color32::from_rgb(56, 189, 248), "cpu", &cpu_val);
                                badge(ui, egui::Color32::from_rgba_unmultiplied(167, 139, 250, 30), egui::Color32::from_rgb(167, 139, 250), "ram", &format!("{:.0}%", snap.ram_pct));
                                if let Some(gp) = snap.gpu_pct {
                                    let gv = match snap.gpu_temp {
                                        Some(t) => format!("{:.0}% {:.0}°", gp, t),
                                        None => format!("{:.0}%", gp),
                                    };
                                    badge(ui, egui::Color32::from_rgba_unmultiplied(52, 211, 153, 30), egui::Color32::from_rgb(52, 211, 153), "gpu", &gv);
                                }
                                if !snap.bat_str.is_empty() {
                                    badge(ui, egui::Color32::from_rgba_unmultiplied(251, 191, 36, 30), egui::Color32::from_rgb(251, 191, 36), "bat", &snap.bat_str);
                                }
                                let net_val = match snap.ping_ms {
                                    Some(ms) => format!("{} {}ms", snap.dl_str, ms),
                                    None => snap.dl_str.clone(),
                                };
                                badge(ui, egui::Color32::from_rgba_unmultiplied(148, 163, 184, 26), egui::Color32::from_rgb(148, 163, 184), "net", &net_val);
                            });
                        }

                        if !snap.media_title.is_empty() {
                            ui.add_space(4.0);
                            ui.horizontal(|ui| {
                                draw_media_logo(ui, &snap.media_source);
                                let col = match snap.media_source.as_str() {
                                    "spotify" => egui::Color32::from_rgb(29, 185, 84),
                                    "youtube" => egui::Color32::from_rgb(248, 113, 113),
                                    "twitch" => egui::Color32::from_rgb(192, 132, 252),
                                    "netflix" => egui::Color32::from_rgb(248, 113, 113),
                                    _ => egui::Color32::from_rgb(56, 189, 248),
                                };
                                ui.colored_label(col, egui::RichText::new(&snap.media_title).strong().size(11.0));
                                if snap.media_pct >= 0.0 {
                                    draw_media_progress(ui, snap.media_pct);
                                }
                            });
                        }

                        if let Some(d) = &diag_opt {
                            ui.add_space(3.0);
                            let mut job = egui::text::LayoutJob::default();
                            job.wrap.max_width = 540.0;
                            job.append(
                                &d.lead,
                                0.0,
                                egui::TextFormat {
                                    font_id: egui::FontId::proportional(11.0),
                                    color: d.lead_color,
                                    ..Default::default()
                                },
                            );
                            job.append(
                                &d.rest,
                                0.0,
                                egui::TextFormat {
                                    font_id: egui::FontId::proportional(11.0),
                                    color: d.rest_color,
                                    ..Default::default()
                                },
                            );
                            ui.label(job);
                        }

                        if self.show_controls {
                            ui.add_space(4.0);
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 4.0;
                                if icon_button(ui, "prev", "Previous Track (Ctrl+F6)", egui::Color32::from_rgb(226, 232, 240), &mut hovered_interactive) {
                                    platform::media_prev();
                                }
                                if icon_button(ui, "play", "Play / Pause (Ctrl+F8)", egui::Color32::from_rgb(29, 185, 84), &mut hovered_interactive) {
                                    platform::media_play_pause();
                                }
                                if icon_button(ui, "next", "Next Track (Ctrl+F7)", egui::Color32::from_rgb(226, 232, 240), &mut hovered_interactive) {
                                    platform::media_next();
                                }
                                if icon_button(ui, "mute", "Mute Volume (Ctrl+F5)", egui::Color32::from_rgb(248, 113, 113), &mut hovered_interactive) {
                                    platform::toggle_mute();
                                }
                                if icon_button(ui, "cap", "Screenshot (Ctrl+F4)", egui::Color32::from_rgb(56, 189, 248), &mut hovered_interactive) {
                                    if let Some(fname) = platform::take_screenshot() {
                                        if let Ok(mut st) = self.shared.lock() {
                                            st.diag = Some(DiagMessage {
                                                lead: "Screenshot saved".into(),
                                                lead_color: egui::Color32::from_rgb(56, 189, 248),
                                                rest: format!(" — {}", fname),
                                                rest_color: egui::Color32::from_rgb(203, 213, 225),
                                                expires: Instant::now() + Duration::from_secs(4),
                                            });
                                        }
                                    }
                                }
                                if icon_button(ui, "eval", "Diagnostics (Ctrl+F11)", egui::Color32::from_rgb(52, 211, 153), &mut hovered_interactive) {
                                    if let Ok(mut st) = self.shared.lock() {
                                        st.diag = Some(build_diagnostics(&st.snap));
                                    }
                                }
                                if icon_button(ui, "exp", "Expand / Compact (Ctrl+F12)", egui::Color32::from_rgb(167, 139, 250), &mut hovered_interactive) {
                                    self.expanded = !self.expanded;
                                }
                                if icon_button(ui, "lock", "Lock Click-Through (Ctrl+F10)", egui::Color32::from_rgb(251, 191, 36), &mut hovered_interactive) {
                                    self.locked = !self.locked;
                                    self.show_controls = !self.locked;
                                    ctx.send_viewport_cmd(egui::ViewportCommand::MousePassthrough(self.locked));
                                }
                            });
                        }
                    });
            });

        let pointer_down = ctx.input(|i| i.pointer.primary_down());
        let pointer_moved = ctx.input(|i| i.pointer.delta().length() > 0.5);
        if !self.locked && !hovered_interactive && pointer_down && pointer_moved {
            self.was_dragging = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
        }
        if let Some(rect) = ctx.input(|i| i.viewport().outer_rect) {
            self.last_pos = Some(rect.min);
        }
        if self.was_dragging && ctx.input(|i| i.pointer.primary_released()) {
            self.was_dragging = false;
            if let Some(p) = self.last_pos {
                save_position(p.x, p.y);
            }
        }

        let desired = resp.response.rect.size() + egui::vec2(3.0, 3.0);
        if (desired - self.last_win_size).length() > 1.5 {
            self.last_win_size = desired;
            ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(desired));
        }

        ctx.request_repaint_after(Duration::from_millis(100));
    }
}

fn main() -> eframe::Result<()> {
    platform::init_env();

    let (init_x, init_y) = load_position();
    let shared = Arc::new(Mutex::new(SharedState {
        snap: MetricsSnapshot::default(),
        hotkeys: Vec::new(),
        has_global_hotkeys: false,
        diag: None,
    }));

    spawn_metrics_worker(Arc::clone(&shared));
    platform::spawn_hotkey_worker(Arc::clone(&shared));

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_transparent(true)
            .with_decorations(false)
            .with_window_level(egui::WindowLevel::AlwaysOnTop)
            .with_inner_size([480.0, 44.0])
            .with_position([init_x, init_y]),
        ..Default::default()
    };
    eframe::run_native(
        "GameLap",
        options,
        Box::new(move |cc| {
            cc.egui_ctx.send_viewport_cmd(egui::ViewportCommand::WindowLevel(
                egui::WindowLevel::AlwaysOnTop,
            ));
            Ok(Box::new(GameLapApp::new(shared)))
        }),
    )
}
