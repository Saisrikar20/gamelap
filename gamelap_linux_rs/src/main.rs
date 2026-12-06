use eframe::egui;
use nvml_wrapper::enum_wrappers::device::TemperatureSensor;
use nvml_wrapper::Nvml;
use std::net::{SocketAddr, TcpStream};
use std::process::Command;
use std::time::{Duration, Instant};
use sysinfo::{Networks, ProcessesToUpdate, System};

struct GameLapLinux {
    sys: System,
    networks: Networks,
    nvml: Option<Nvml>,
    last_refresh: Instant,
    last_ping: Instant,
    ping_ms: Option<u128>,

    cpu_pct: f32,
    cpu_ghz: f32,
    ram_pct: f32,
    ram_used_gb: f64,
    ram_tot_gb: f64,
    gpu_pct: Option<f32>,
    gpu_temp: Option<f32>,
    bat_str: String,
    on_battery: bool,
    dl_str: String,
    ul_str: String,

    // Media
    media_title: String,
    media_source: String, // "spotify" | "youtube" | "twitch" | "netflix" | "other"
    last_song: Option<String>,
    song_start: Instant,
    paused_elapsed: f64,
    media_pct: f32,

    // UI state
    expanded: bool,
    locked: bool,
    show_controls: bool,
    diag_text: Option<(String, egui::Color32)>,
    diag_expires: Instant,
    top_procs: Vec<(String, f64)>,
    last_win_size: egui::Vec2,
}

impl Default for GameLapLinux {
    fn default() -> Self {
        let mut sys = System::new_all();
        sys.refresh_all();
        Self {
            sys,
            networks: Networks::new_with_refreshed_list(),
            nvml: Nvml::init().ok(),
            last_refresh: Instant::now() - Duration::from_secs(2),
            last_ping: Instant::now() - Duration::from_secs(10),
            ping_ms: None,
            cpu_pct: 0.0,
            cpu_ghz: 0.0,
            ram_pct: 0.0,
            ram_used_gb: 0.0,
            ram_tot_gb: 0.0,
            gpu_pct: None,
            gpu_temp: None,
            bat_str: String::new(),
            on_battery: false,
            dl_str: "0K".into(),
            ul_str: "0K".into(),
            media_title: String::new(),
            media_source: "other".into(),
            last_song: None,
            song_start: Instant::now(),
            paused_elapsed: 0.0,
            media_pct: -1.0,
            expanded: false,
            locked: false,
            show_controls: false,
            diag_text: None,
            diag_expires: Instant::now(),
            top_procs: Vec::new(),
            last_win_size: egui::vec2(460.0, 42.0),
        }
    }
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
    let busy = std::fs::read_to_string("/sys/class/drm/card0/device/gpu_busy_percent")
        .ok()
        .and_then(|s| s.trim().parse::<f32>().ok());
    (busy, None)
}

fn query_battery() -> (String, bool) {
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

fn query_media() -> Option<(String, String)> {
    let out = Command::new("playerctl")
        .args(["metadata", "--format", "{{playerName}}|{{artist}} - {{title}}"])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let raw = String::from_utf8_lossy(&out.stdout).trim().to_string();
    let (player, title) = raw.split_once('|')?;
    let title = title.trim().trim_start_matches(" - ").to_string();
    if title.is_empty() {
        return None;
    }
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
    Some((title, src.to_string()))
}

fn run_diagnostics(
    cpu: f32,
    ram: f32,
    gpu: Option<f32>,
    gpu_temp: Option<f32>,
    on_bat: bool,
    top_procs: &[(String, f64)],
) -> (String, egui::Color32) {
    let top_str = top_procs
        .first()
        .map(|(n, mb)| {
            if *mb >= 1024.0 {
                format!("{} ({:.1} GB)", n, mb / 1024.0)
            } else {
                format!("{} ({:.0} MB)", n, mb)
            }
        })
        .unwrap_or_else(|| "N/A".into());

    if on_bat {
        return (
            "On Battery — plug in AC for full FPS".into(),
            egui::Color32::from_rgb(251, 191, 36),
        );
    }
    if let Some(t) = gpu_temp {
        if t >= 85.0 {
            return (
                format!("GPU Hot ({:.0}°C) — boost fans or cap FPS", t),
                egui::Color32::from_rgb(248, 81, 73),
            );
        }
    }
    if ram >= 80.0 {
        return (
            format!("High RAM ({:.0}%) — close {} to avoid stutter", ram, top_str),
            egui::Color32::from_rgb(248, 81, 73),
        );
    }
    if let Some(g) = gpu {
        if cpu >= 85.0 && g < 60.0 {
            return (
                "CPU-Bound — lower physics/crowd settings".into(),
                egui::Color32::from_rgb(251, 191, 36),
            );
        }
        if g >= 95.0 && cpu < 70.0 {
            return (
                "GPU-Maxed — lower shadows/RT for more FPS".into(),
                egui::Color32::from_rgb(56, 189, 248),
            );
        }
    }
    (
        format!("Optimal for Gaming — good headroom (top RAM: {})", top_str),
        egui::Color32::from_rgb(52, 211, 153),
    )
}

fn draw_media_logo(ui: &mut egui::Ui, source: &str) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(16.0, 16.0), egui::Sense::hover());
    let p = ui.painter();
    let c = rect.center();
    if source == "spotify" {
        p.circle_filled(c, 7.0, egui::Color32::from_rgb(29, 185, 84));
        let dark = egui::Stroke::new(1.3, egui::Color32::from_rgb(11, 15, 20));
        for dy in [-2.0_f32, 0.2, 2.4] {
            p.line_segment([egui::pos2(c.x - 3.5, c.y + dy), egui::pos2(c.x + 3.5, c.y + dy - 0.5)], dark);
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

fn icon_button(ui: &mut egui::Ui, kind: &str, tip: &str, color: egui::Color32) -> bool {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(24.0, 20.0), egui::Sense::click());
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
    let st = egui::Stroke::new(1.3, color);
    match kind {
        "prev" => {
            p.rect_filled(egui::Rect::from_min_size(egui::pos2(c.x - 5.0, c.y - 3.5), egui::vec2(1.5, 7.0)), 0.5, color);
            p.add(egui::Shape::convex_polygon(vec![egui::pos2(c.x + 4.5, c.y - 4.0), egui::pos2(c.x + 4.5, c.y + 4.0), egui::pos2(c.x - 1.5, c.y)], color, egui::Stroke::NONE));
        }
        "play" => {
            p.add(egui::Shape::convex_polygon(vec![egui::pos2(c.x - 3.0, c.y - 4.0), egui::pos2(c.x - 3.0, c.y + 4.0), egui::pos2(c.x + 4.0, c.y)], color, egui::Stroke::NONE));
        }
        "next" => {
            p.add(egui::Shape::convex_polygon(vec![egui::pos2(c.x - 4.5, c.y - 4.0), egui::pos2(c.x - 4.5, c.y + 4.0), egui::pos2(c.x + 1.5, c.y)], color, egui::Stroke::NONE));
            p.rect_filled(egui::Rect::from_min_size(egui::pos2(c.x + 3.0, c.y - 3.5), egui::vec2(1.5, 7.0)), 0.5, color);
        }
        "mute" => {
            p.line_segment([egui::pos2(c.x - 4.0, c.y - 3.0), egui::pos2(c.x + 4.0, c.y + 3.0)], st);
            p.line_segment([egui::pos2(c.x + 4.0, c.y - 3.0), egui::pos2(c.x - 4.0, c.y + 3.0)], st);
        }
        "cap" => {
            p.rect_stroke(egui::Rect::from_center_size(c, egui::vec2(10.0, 7.0)), 1.5, st, egui::StrokeKind::Middle);
            p.circle_stroke(c, 1.8, st);
        }
        "eval" => {
            let pts = vec![
                egui::pos2(c.x - 5.0, c.y),
                egui::pos2(c.x - 2.5, c.y),
                egui::pos2(c.x - 1.0, c.y - 4.0),
                egui::pos2(c.x + 1.0, c.y + 4.0),
                egui::pos2(c.x + 2.5, c.y),
                egui::pos2(c.x + 5.0, c.y),
            ];
            p.add(egui::Shape::line(pts, st));
        }
        "exp" => {
            p.rect_stroke(egui::Rect::from_center_size(c, egui::vec2(9.0, 9.0)), 1.0, st, egui::StrokeKind::Middle);
            p.line_segment([egui::pos2(c.x - 4.5, c.y - 1.5), egui::pos2(c.x + 4.5, c.y - 1.5)], st);
        }
        _ => {
            p.rect_stroke(egui::Rect::from_center_size(egui::pos2(c.x, c.y + 1.5), egui::vec2(7.0, 5.5)), 1.2, st, egui::StrokeKind::Middle);
            p.circle_stroke(egui::pos2(c.x, c.y - 2.0), 2.2, st);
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

impl eframe::App for GameLapLinux {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.0, 0.0, 0.0, 0.0]
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if self.last_refresh.elapsed() >= Duration::from_secs(1) {
            self.sys.refresh_cpu_usage();
            self.sys.refresh_memory();
            self.sys.refresh_processes(ProcessesToUpdate::All, true);
            self.networks.refresh(true);

            self.cpu_pct = self.sys.global_cpu_usage();
            self.cpu_ghz = self
                .sys
                .cpus()
                .first()
                .map(|c| c.frequency() as f32 / 1000.0)
                .unwrap_or(0.0);

            self.ram_tot_gb = self.sys.total_memory() as f64 / (1024.0 * 1024.0 * 1024.0);
            self.ram_used_gb = self.sys.used_memory() as f64 / (1024.0 * 1024.0 * 1024.0);
            self.ram_pct = if self.ram_tot_gb > 0.0 {
                ((self.ram_used_gb / self.ram_tot_gb) * 100.0) as f32
            } else {
                0.0
            };

            let (gp, gt) = query_gpu(self.nvml.as_ref());
            self.gpu_pct = gp;
            self.gpu_temp = gt;
            let (bs, on_bat) = query_battery();
            self.bat_str = bs;
            self.on_battery = on_bat;

            let (rx, tx): (u64, u64) = self
                .networks
                .values()
                .fold((0, 0), |(r, t), d| (r + d.received(), t + d.transmitted()));
            self.dl_str = format_rate(rx as f64);
            self.ul_str = format_rate(tx as f64);

            if self.last_ping.elapsed() >= Duration::from_secs(5) {
                self.ping_ms = measure_ping_ms();
                self.last_ping = Instant::now();
            }

            if let Some((title, src)) = query_media() {
                self.media_source = src.clone();
                if src == "spotify" {
                    if self.last_song.as_deref() != Some(&title) {
                        self.last_song = Some(title.clone());
                        self.song_start = Instant::now();
                        self.paused_elapsed = 0.0;
                    } else if self.paused_elapsed > 0.0 {
                        self.song_start =
                            Instant::now() - Duration::from_secs_f64(self.paused_elapsed);
                        self.paused_elapsed = 0.0;
                    }
                    let el = self.song_start.elapsed().as_secs();
                    self.media_pct = ((el % 210) as f32 / 210.0).min(1.0);
                    let short: String = title.chars().take(32).collect();
                    self.media_title = format!("{}  [{}:{:02}]", short, el / 60, el % 60);
                } else {
                    self.media_pct = -1.0;
                    self.media_title = title.chars().take(42).collect();
                }
            } else {
                if self.last_song.is_some() && self.paused_elapsed == 0.0 {
                    self.paused_elapsed = self.song_start.elapsed().as_secs_f64();
                }
                self.media_title.clear();
            }

            let mut procs: Vec<(String, f64)> = self
                .sys
                .processes()
                .values()
                .map(|p| (p.name().to_string_lossy().to_string(), p.memory() as f64 / (1024.0 * 1024.0)))
                .collect();
            procs.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
            procs.truncate(5);
            self.top_procs = procs;

            if self.diag_text.is_some() && Instant::now() > self.diag_expires {
                self.diag_text = None;
            }
            self.last_refresh = Instant::now();
        }

        let health_col = if self.gpu_temp.unwrap_or(0.0) >= 85.0
            || self.ram_pct >= 90.0
            || self.cpu_pct >= 95.0
        {
            egui::Color32::from_rgb(248, 81, 73)
        } else if self.gpu_temp.unwrap_or(0.0) >= 75.0 || self.cpu_pct >= 85.0 {
            egui::Color32::from_rgb(251, 191, 36)
        } else {
            egui::Color32::from_rgb(52, 211, 153)
        };
        let border = if !self.locked {
            egui::Color32::from_rgb(56, 189, 248)
        } else {
            health_col
        };

        let resp = egui::Area::new(egui::Id::new("gamelap_pill"))
            .fixed_pos(egui::pos2(0.0, 0.0))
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
                                        format!("CPU : {:5.1}%  ({:.1}G)", self.cpu_pct, self.cpu_ghz),
                                        format!("RAM : {:5.1}%  ({:.1}/{:.1} GB)", self.ram_pct, self.ram_used_gb, self.ram_tot_gb),
                                    ];
                                    if let Some(gp) = self.gpu_pct {
                                        let t = self.gpu_temp.map(|v| format!("  {:.0}°C", v)).unwrap_or_default();
                                        lines.push(format!("GPU : {:5.1}%{}", gp, t));
                                    }
                                    if !self.bat_str.is_empty() {
                                        lines.push(self.bat_str.clone());
                                    }
                                    lines.push(format!("NET : ↓{}  ↑{}", self.dl_str, self.ul_str));
                                    lines.push("── Top Processes ──".into());
                                    for (name, mb) in &self.top_procs {
                                        let short: String = name.chars().take(18).collect();
                                        lines.push(format!("  {:<18} {:>5.0} MB", short, mb));
                                    }
                                    for l in lines {
                                        ui.label(egui::RichText::new(l).monospace().strong().size(12.0).color(egui::Color32::from_rgb(248, 250, 252)));
                                    }
                                });
                            });
                        } else {
                            ui.horizontal(|ui| {
                                if ui.add(egui::Label::new(egui::RichText::new("●").size(10.0).color(health_col)).sense(egui::Sense::click())).clicked() {
                                    self.show_controls = !self.show_controls;
                                }
                                let cpu_val = if self.cpu_ghz > 0.0 {
                                    format!("{:.0}% {:.1}G", self.cpu_pct, self.cpu_ghz)
                                } else {
                                    format!("{:.0}%", self.cpu_pct)
                                };
                                badge(ui, egui::Color32::from_rgba_unmultiplied(56, 189, 248, 30), egui::Color32::from_rgb(56, 189, 248), "cpu", &cpu_val);
                                badge(ui, egui::Color32::from_rgba_unmultiplied(167, 139, 250, 30), egui::Color32::from_rgb(167, 139, 250), "ram", &format!("{:.0}%", self.ram_pct));
                                if let Some(gp) = self.gpu_pct {
                                    let gv = match self.gpu_temp {
                                        Some(t) => format!("{:.0}% {:.0}°", gp, t),
                                        None => format!("{:.0}%", gp),
                                    };
                                    badge(ui, egui::Color32::from_rgba_unmultiplied(52, 211, 153, 30), egui::Color32::from_rgb(52, 211, 153), "gpu", &gv);
                                }
                                if !self.bat_str.is_empty() {
                                    badge(ui, egui::Color32::from_rgba_unmultiplied(251, 191, 36, 30), egui::Color32::from_rgb(251, 191, 36), "bat", &self.bat_str);
                                }
                                let net_val = match self.ping_ms {
                                    Some(ms) => format!("{} {}ms", self.dl_str, ms),
                                    None => self.dl_str.clone(),
                                };
                                badge(ui, egui::Color32::from_rgba_unmultiplied(148, 163, 184, 26), egui::Color32::from_rgb(148, 163, 184), "net", &net_val);
                            });
                        }

                        if !self.media_title.is_empty() {
                            ui.add_space(4.0);
                            ui.horizontal(|ui| {
                                draw_media_logo(ui, &self.media_source);
                                let col = match self.media_source.as_str() {
                                    "spotify" => egui::Color32::from_rgb(29, 185, 84),
                                    "youtube" => egui::Color32::from_rgb(248, 113, 113),
                                    "twitch" => egui::Color32::from_rgb(192, 132, 252),
                                    "netflix" => egui::Color32::from_rgb(248, 113, 113),
                                    _ => egui::Color32::from_rgb(56, 189, 248),
                                };
                                ui.colored_label(col, egui::RichText::new(&self.media_title).strong().size(11.0));
                                if self.media_pct >= 0.0 {
                                    ui.add(egui::ProgressBar::new(self.media_pct).desired_width(72.0));
                                }
                            });
                        }

                        if let Some((msg, col)) = &self.diag_text {
                            ui.add_space(3.0);
                            ui.colored_label(*col, egui::RichText::new(msg).size(11.0));
                        }

                        if self.show_controls {
                            ui.add_space(4.0);
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 4.0;
                                if icon_button(ui, "prev", "Previous Track", egui::Color32::from_rgb(226, 232, 240)) {
                                    let _ = Command::new("playerctl").arg("previous").spawn();
                                }
                                if icon_button(ui, "play", "Play / Pause", egui::Color32::from_rgb(29, 185, 84)) {
                                    let _ = Command::new("playerctl").arg("play-pause").spawn();
                                }
                                if icon_button(ui, "next", "Next Track", egui::Color32::from_rgb(226, 232, 240)) {
                                    let _ = Command::new("playerctl").arg("next").spawn();
                                }
                                if icon_button(ui, "mute", "Mute Volume", egui::Color32::from_rgb(248, 113, 113)) {
                                    let _ = Command::new("pactl").args(["set-sink-mute", "@DEFAULT_SINK@", "toggle"]).spawn();
                                }
                                if icon_button(ui, "cap", "Screenshot", egui::Color32::from_rgb(56, 189, 248)) {
                                    let _ = Command::new("sh").args(["-c", "grim ~/Pictures/gamelap_$(date +%s).png || gnome-screenshot -f ~/Pictures/gamelap_$(date +%s).png || scrot ~/Pictures/gamelap_%s.png"]).spawn();
                                }
                                if icon_button(ui, "eval", "Diagnostics", egui::Color32::from_rgb(52, 211, 153)) {
                                    self.diag_text = Some(run_diagnostics(self.cpu_pct, self.ram_pct, self.gpu_pct, self.gpu_temp, self.on_battery, &self.top_procs));
                                    self.diag_expires = Instant::now() + Duration::from_secs(60);
                                }
                                if icon_button(ui, "exp", "Expand / Compact", egui::Color32::from_rgb(167, 139, 250)) {
                                    self.expanded = !self.expanded;
                                }
                                if icon_button(ui, "lock", "Lock Click-Through", egui::Color32::from_rgb(251, 191, 36)) {
                                    self.locked = !self.locked;
                                    self.show_controls = false;
                                    ctx.send_viewport_cmd(egui::ViewportCommand::MousePassthrough(self.locked));
                                }
                            });
                        }
                    });
            });

        // Allow dragging the pill by holding left mouse button anywhere on it
        if !self.locked && ctx.input(|i| i.pointer.primary_down()) {
            ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
        }

        // Auto-fit window tightly around the pill so there is no dead space
        let desired = resp.response.rect.size() + egui::vec2(2.0, 2.0);
        if (desired - self.last_win_size).length() > 2.0 {
            self.last_win_size = desired;
            ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(desired));
        }

        ctx.request_repaint_after(Duration::from_millis(250));
    }
}

fn main() -> eframe::Result<()> {
    // Force X11/XWayland by clearing WAYLAND_DISPLAY when DISPLAY is available,
    // because winit 0.30+ does not support AlwaysOnTop on native Wayland.
    if std::env::var_os("DISPLAY").is_some() {
        std::env::remove_var("WAYLAND_DISPLAY");
    }

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_transparent(true)
            .with_decorations(false)
            .with_always_on_top()
            .with_inner_size([460.0, 42.0])
            .with_position([14.0, 14.0]),
        ..Default::default()
    };
    eframe::run_native(
        "GameLap Linux",
        options,
        Box::new(|cc| {
            cc.egui_ctx.send_viewport_cmd(egui::ViewportCommand::WindowLevel(
                egui::WindowLevel::AlwaysOnTop,
            ));
            Ok(Box::new(GameLapLinux::default()))
        }),
    )
}
