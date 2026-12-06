use gtk4::glib;
use gtk4::prelude::*;
use libadwaita as adw;
use adw::prelude::*;
use std::cell::RefCell;
use std::process::Command;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use sysinfo::{Networks, ProcessesToUpdate, System};

const CSS: &str = r#"
window {
    background: transparent;
}
.hud-card {
    background-color: rgba(9, 13, 22, 0.92);
    border-radius: 11px;
    border: 1.5px solid #34d399;
    padding: 5px 8px;
}
.hud-card.warn {
    border-color: #fbbf24;
}
.hud-card.crit {
    border-color: #f85149;
}
.chip {
    border-radius: 6px;
    padding: 2px 6px;
    font-family: monospace;
    font-weight: 700;
    font-size: 11.5px;
    color: #f8fafc;
}
.chip-cpu { background-color: rgba(56, 189, 248, 0.14); border: 1px solid rgba(56, 189, 248, 0.35); }
.chip-ram { background-color: rgba(167, 139, 250, 0.14); border: 1px solid rgba(167, 139, 250, 0.35); }
.chip-gpu { background-color: rgba(52, 211, 153, 0.14); border: 1px solid rgba(52, 211, 153, 0.35); }
.chip-bat { background-color: rgba(251, 191, 36, 0.14); border: 1px solid rgba(251, 191, 36, 0.35); }
.chip-net { background-color: rgba(148, 163, 184, 0.12); border: 1px solid rgba(148, 163, 184, 0.30); }
.media-bar {
    background-color: rgba(29, 185, 84, 0.12);
    border: 1px solid rgba(29, 185, 84, 0.30);
    border-radius: 8px;
    padding: 4px 8px;
}
.media-label {
    color: #1db954;
    font-weight: 600;
    font-size: 13px;
}
.hud-btn {
    background: transparent;
    border: none;
    border-radius: 6px;
    padding: 4px;
    color: #94a3b8;
}
.hud-btn:hover {
    background-color: rgba(255, 255, 255, 0.12);
    color: #f8fafc;
}
.proc-label {
    font-family: monospace;
    font-size: 12.5px;
    color: #e2e8f0;
}
.clock-label {
    font-family: monospace;
    font-size: 12px;
    color: #94a3b8;
}
progressbar trough {
    min-height: 6px;
    border-radius: 3px;
    background-color: rgba(255, 255, 255, 0.14);
}
progressbar progress {
    min-height: 6px;
    border-radius: 3px;
    background-color: #1db954;
}
"#;

fn query_cpu_temp() -> Option<f32> {
    for zone in 0..8 {
        let path = format!("/sys/class/thermal/thermal_zone{zone}/temp");
        if let Ok(raw) = std::fs::read_to_string(path) {
            if let Ok(milli) = raw.trim().parse::<f32>() {
                if milli > 1000.0 && milli < 150000.0 {
                    return Some(milli / 1000.0);
                }
            }
        }
    }
    None
}

fn query_battery() -> Option<u8> {
    for bat in ["BAT0", "BAT1"] {
        let path = format!("/sys/class/power_supply/{bat}/capacity");
        if let Ok(raw) = std::fs::read_to_string(path) {
            if let Ok(pct) = raw.trim().parse::<u8>() {
                return Some(pct);
            }
        }
    }
    None
}

fn query_gpu() -> String {
    if let Ok(out) = Command::new("nvidia-smi")
        .args([
            "--query-gpu=utilization.gpu,temperature.gpu",
            "--format=csv,noheader,nounits",
        ])
        .output()
    {
        if out.status.success() {
            let s = String::from_utf8_lossy(&out.stdout);
            let parts: Vec<&str> = s.trim().split(',').collect();
            if parts.len() >= 2 {
                return format!("GPU {}% {}°C", parts[0].trim(), parts[1].trim());
            }
        }
    }
    if let Ok(busy) = std::fs::read_to_string("/sys/class/drm/card0/device/gpu_busy_percent") {
        return format!("GPU {}%", busy.trim());
    }
    String::new()
}

fn query_media() -> (String, Option<f64>) {
    if let Ok(out) = Command::new("playerctl")
        .args([
            "metadata",
            "--format",
            "{{playerName}}|{{artist}}|{{title}}|{{position}}|{{mpris:length}}",
        ])
        .output()
    {
        if out.status.success() {
            let raw = String::from_utf8_lossy(&out.stdout);
            let parts: Vec<&str> = raw.trim().splitn(5, '|').collect();
            if parts.len() >= 3 {
                let player = parts[0].trim();
                let artist = parts[1].trim();
                let title = parts[2].trim();
                if title.is_empty() && artist.is_empty() {
                    return (String::new(), None);
                }
                let text = if artist.is_empty() {
                    format!("{player}: {title}")
                } else {
                    format!("{player}: {artist} - {title}")
                };
                let pct = if parts.len() == 5 {
                    let pos = parts[3].trim().parse::<f64>().ok();
                    let len = parts[4].trim().parse::<f64>().ok();
                    match (pos, len) {
                        (Some(p), Some(l)) if l > 0.0 => Some((p / l).clamp(0.0, 1.0)),
                        _ => None,
                    }
                } else {
                    None
                };
                return (text, pct);
            }
        }
    }
    (String::new(), None)
}

fn toggle_mute() {
    if Command::new("pactl")
        .args(["set-sink-mute", "@DEFAULT_SINK@", "toggle"])
        .spawn()
        .is_err()
    {
        let _ = Command::new("amixer").args(["set", "Master", "toggle"]).spawn();
    }
}

fn take_screenshot() {
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let path = format!(
        "{}/Pictures/GameLap_{ts}.png",
        std::env::var("HOME").unwrap_or_else(|_| "/tmp".to_string())
    );
    if Command::new("xfce4-screenshooter")
        .args(["-f", "-s", &path])
        .spawn()
        .is_err()
    {
        let _ = Command::new("scrot").arg(&path).spawn();
    }
}

fn playerctl_cmd(arg: &str) {
    let _ = Command::new("playerctl").arg(arg).spawn();
}

fn format_net_rate(kb_per_sec: f64) -> String {
    if kb_per_sec >= 1024.0 {
        format!("{:.1}M", kb_per_sec / 1024.0)
    } else {
        format!("{:.0}K", kb_per_sec)
    }
}

fn make_chip(class_name: &str, text: &str) -> gtk4::Label {
    let lbl = gtk4::Label::new(Some(text));
    lbl.add_css_class("chip");
    lbl.add_css_class(class_name);
    lbl
}

fn make_icon_btn(icon_name: &str, tooltip: &str) -> gtk4::Button {
    let btn = gtk4::Button::from_icon_name(icon_name);
    btn.add_css_class("hud-btn");
    btn.set_tooltip_text(Some(tooltip));
    btn
}

fn build_ui(app: &adw::Application) {
    let provider = gtk4::CssProvider::new();
    provider.load_from_data(CSS);
    gtk4::style_context_add_provider_for_display(
        &gtk4::gdk::Display::default().expect("Could not connect to a display."),
        &provider,
        gtk4::STYLE_PROVIDER_PRIORITY_APPLICATION,
    );

    let window = adw::ApplicationWindow::builder()
        .application(app)
        .title("GameLap Linux")
        .decorated(false)
        .resizable(false)
        .build();

    let card = gtk4::Box::new(gtk4::Orientation::Vertical, 4);
    card.add_css_class("hud-card");

    let top_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 5);
    let dot_lbl = gtk4::Label::new(Some("●"));
    dot_lbl.add_css_class("clock-label");
    let cpu_lbl = make_chip("chip-cpu", "CPU --%");
    let ram_lbl = make_chip("chip-ram", "RAM --%");
    let gpu_lbl = make_chip("chip-gpu", "GPU --");
    gpu_lbl.set_visible(false);
    let bat_lbl = make_chip("chip-bat", "BAT --%");
    bat_lbl.set_visible(false);
    let net_lbl = make_chip("chip-net", "NET 0K");

    top_row.append(&dot_lbl);
    top_row.append(&cpu_lbl);
    top_row.append(&ram_lbl);
    top_row.append(&gpu_lbl);
    top_row.append(&bat_lbl);
    top_row.append(&net_lbl);

    card.append(&top_row);

    // Media bar
    let media_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    media_row.add_css_class("media-bar");
    media_row.set_visible(false);

    let prev_btn = make_icon_btn("media-skip-backward-symbolic", "Previous");
    prev_btn.connect_clicked(|_| playerctl_cmd("previous"));
    let play_btn = make_icon_btn("media-playback-start-symbolic", "Play / Pause");
    play_btn.connect_clicked(|_| playerctl_cmd("play-pause"));
    let next_btn = make_icon_btn("media-skip-forward-symbolic", "Next");
    next_btn.connect_clicked(|_| playerctl_cmd("next"));

    let media_prog = gtk4::ProgressBar::new();
    media_prog.set_valign(gtk4::Align::Center);
    media_prog.set_size_request(90, 6);

    let media_lbl = gtk4::Label::new(None);
    media_lbl.add_css_class("media-label");
    media_lbl.set_ellipsize(gtk4::pango::EllipsizeMode::End);
    media_lbl.set_max_width_chars(45);

    media_row.append(&prev_btn);
    media_row.append(&play_btn);
    media_row.append(&next_btn);
    media_row.append(&media_prog);
    media_row.append(&media_lbl);
    card.append(&media_row);

    // Expanded panel
    let exp_box = gtk4::Box::new(gtk4::Orientation::Vertical, 4);
    exp_box.set_visible(false);
    let sep = gtk4::Separator::new(gtk4::Orientation::Horizontal);
    let ram_detail = gtk4::Label::new(Some("RAM: -- / -- GB"));
    ram_detail.add_css_class("proc-label");
    ram_detail.set_halign(gtk4::Align::Start);
    let proc_lbl = gtk4::Label::new(None);
    proc_lbl.add_css_class("proc-label");
    proc_lbl.set_halign(gtk4::Align::Start);
    exp_box.append(&sep);
    exp_box.append(&ram_detail);
    exp_box.append(&proc_lbl);
    card.append(&exp_box);

    let toolbar_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
    let clock_lbl = gtk4::Label::new(Some("00:00"));
    clock_lbl.add_css_class("clock-label");
    toolbar_row.append(&clock_lbl);

    let spacer = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
    spacer.set_hexpand(true);
    toolbar_row.append(&spacer);

    let mute_btn = make_icon_btn("audio-volume-muted-symbolic", "Mute Audio");
    mute_btn.connect_clicked(|_| toggle_mute());
    toolbar_row.append(&mute_btn);

    let shot_btn = make_icon_btn("camera-photo-symbolic", "Capture Screenshot");
    shot_btn.connect_clicked(|_| take_screenshot());
    toolbar_row.append(&shot_btn);

    let expand_btn = make_icon_btn("pan-down-symbolic", "Expand / Collapse");
    toolbar_row.append(&expand_btn);

    let close_btn = make_icon_btn("window-close-symbolic", "Close");
    let win_close = window.clone();
    close_btn.connect_clicked(move |_| win_close.close());
    toolbar_row.append(&close_btn);

    card.append(&toolbar_row);

    let expanded = Rc::new(RefCell::new(false));
    let exp_flag = Rc::clone(&expanded);
    let exp_box_clone = exp_box.clone();
    expand_btn.connect_clicked(move |btn| {
        let mut e = exp_flag.borrow_mut();
        *e = !*e;
        exp_box_clone.set_visible(*e);
        btn.set_icon_name(if *e { "pan-up-symbolic" } else { "pan-down-symbolic" });
    });

    window.set_content(Some(&card));
    window.present();

    glib::timeout_add_local_once(Duration::from_millis(300), || {
        let _ = Command::new("wmctrl")
            .args(["-r", "GameLap Linux", "-b", "add,above,sticky"])
            .spawn();
    });

    let ping_ms = Arc::new(Mutex::new(None));
    let ping_clone = Arc::clone(&ping_ms);
    std::thread::spawn(move || loop {
        let ms = Command::new("ping")
            .args(["-c", "1", "-W", "1", "1.1.1.1"])
            .output()
            .ok()
            .and_then(|out| {
                if !out.status.success() {
                    return None;
                }
                let s = String::from_utf8_lossy(&out.stdout);
                s.split("time=")
                    .nth(1)?
                    .split_whitespace()
                    .next()?
                    .parse::<f32>()
                    .ok()
                    .map(|v| v.round() as u32)
            });
        if let Ok(mut guard) = ping_clone.lock() {
            *guard = ms;
        }
        std::thread::sleep(Duration::from_secs(3));
    });

    let sys = Rc::new(RefCell::new(System::new_all()));
    let networks = Rc::new(RefCell::new(Networks::new_with_refreshed_list()));

    glib::timeout_add_local(Duration::from_secs(1), move || {
        let mut s = sys.borrow_mut();
        let mut nets = networks.borrow_mut();
        s.refresh_cpu_usage();
        s.refresh_memory();
        s.refresh_processes(ProcessesToUpdate::All, true);
        nets.refresh(true);

        let cpu = s.global_cpu_usage();
        let cpu_txt = match query_cpu_temp() {
            Some(t) => format!("CPU {cpu:.0}% {t:.0}°C"),
            None => format!("CPU {cpu:.0}%"),
        };
        cpu_lbl.set_text(&cpu_txt);

        let tot_gb = s.total_memory() as f64 / (1024.0 * 1024.0 * 1024.0);
        let used_gb = s.used_memory() as f64 / (1024.0 * 1024.0 * 1024.0);
        let ram_pct = if tot_gb > 0.0 { (used_gb / tot_gb) * 100.0 } else { 0.0 };
        ram_lbl.set_text(&format!("RAM {ram_pct:.0}%"));
        ram_detail.set_text(&format!("MEMORY: {used_gb:.1} / {tot_gb:.1} GB"));

        let gpu = query_gpu();
        if gpu.is_empty() {
            gpu_lbl.set_visible(false);
        } else {
            gpu_lbl.set_text(&gpu);
            gpu_lbl.set_visible(true);
        }

        if let Some(bat) = query_battery() {
            bat_lbl.set_text(&format!("BAT {bat}%"));
            bat_lbl.set_visible(true);
        } else {
            bat_lbl.set_visible(false);
        }

        let mut rx: u64 = 0;
        let mut tx: u64 = 0;
        for (_n, d) in nets.iter() {
            rx += d.received();
            tx += d.transmitted();
        }
        let ping_txt = ping_ms
            .lock()
            .ok()
            .and_then(|g| *g)
            .map(|ms| format!(" {ms}ms"))
            .unwrap_or_default();
        net_lbl.set_text(&format!(
            "NET ↓{} ↑{}{}",
            format_net_rate(rx as f64 / 1024.0),
            format_net_rate(tx as f64 / 1024.0),
            ping_txt
        ));

        let secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        clock_lbl.set_text(&format!("{:02}:{:02}", (secs / 3600) % 24, (secs / 60) % 60));

        let (m_str, m_pct) = query_media();
        if m_str.is_empty() {
            media_row.set_visible(false);
        } else {
            media_lbl.set_text(&m_str);
            if let Some(p) = m_pct {
                media_prog.set_fraction(p);
                media_prog.set_visible(true);
            } else {
                media_prog.set_visible(false);
            }
            media_row.set_visible(true);
        }

        let mut procs: Vec<(String, f64)> = s
            .processes()
            .values()
            .map(|p| (p.name().to_string_lossy().to_string(), p.memory() as f64 / (1024.0 * 1024.0)))
            .collect();
        procs.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
        procs.truncate(5);
        let proc_text = procs
            .iter()
            .map(|(n, mb)| format!("  {:<24} {:>6.0} MB", n, mb))
            .collect::<Vec<_>>()
            .join("\n");
        proc_lbl.set_text(&proc_text);

        card.remove_css_class("warn");
        card.remove_css_class("crit");
        if ram_pct >= 90.0 || cpu >= 95.0 {
            card.add_css_class("crit");
        } else if cpu >= 85.0 {
            card.add_css_class("warn");
        }

        glib::ControlFlow::Continue
    });
}

fn main() -> glib::ExitCode {
    let app = adw::Application::builder()
        .application_id("com.gamelap.linux")
        .build();
    app.connect_activate(build_ui);
    app.run()
}
