use eframe::egui;
use std::process::Command;
use std::time::{Duration, Instant};
use sysinfo::{ProcessesToUpdate, System};

struct GameLapLinux {
    sys: System,
    last_refresh: Instant,
    cpu_pct: f32,
    ram_pct: f32,
    ram_used_gb: f64,
    ram_tot_gb: f64,
    gpu_str: String,
    media_str: String,
    expanded: bool,
    top_procs: Vec<(String, f64)>,
}

impl Default for GameLapLinux {
    fn default() -> Self {
        let mut sys = System::new_all();
        sys.refresh_all();
        Self {
            sys,
            last_refresh: Instant::now() - Duration::from_secs(2),
            cpu_pct: 0.0,
            ram_pct: 0.0,
            ram_used_gb: 0.0,
            ram_tot_gb: 0.0,
            gpu_str: String::new(),
            media_str: String::new(),
            expanded: false,
            top_procs: Vec::new(),
        }
    }
}

fn query_gpu() -> String {
    if let Ok(out) = Command::new("nvidia-smi")
        .args(["--query-gpu=utilization.gpu,temperature.gpu", "--format=csv,noheader,nounits"])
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

fn query_media() -> String {
    if let Ok(out) = Command::new("playerctl")
        .args(["metadata", "--format", "{{playerName}}: {{artist}} - {{title}}"])
        .output()
    {
        if out.status.success() {
            return String::from_utf8_lossy(&out.stdout).trim().to_string();
        }
    }
    String::new()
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

            self.cpu_pct = self.sys.global_cpu_usage();
            self.ram_tot_gb = self.sys.total_memory() as f64 / (1024.0 * 1024.0 * 1024.0);
            self.ram_used_gb = self.sys.used_memory() as f64 / (1024.0 * 1024.0 * 1024.0);
            self.ram_pct = if self.ram_tot_gb > 0.0 {
                ((self.ram_used_gb / self.ram_tot_gb) * 100.0) as f32
            } else {
                0.0
            };
            self.gpu_str = query_gpu();
            self.media_str = query_media();

            let mut procs: Vec<(String, f64)> = self
                .sys
                .processes()
                .values()
                .map(|p| (p.name().to_string_lossy().to_string(), p.memory() as f64 / (1024.0 * 1024.0)))
                .collect();
            procs.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
            procs.truncate(5);
            self.top_procs = procs;
            self.last_refresh = Instant::now();
        }

        let border = if self.ram_pct >= 90.0 || self.cpu_pct >= 95.0 {
            egui::Color32::from_rgb(248, 81, 73)
        } else if self.cpu_pct >= 85.0 {
            egui::Color32::from_rgb(251, 191, 36)
        } else {
            egui::Color32::from_rgb(52, 211, 153)
        };

        egui::CentralPanel::default()
            .frame(
                egui::Frame::NONE
                    .fill(egui::Color32::from_rgba_unmultiplied(11, 15, 22, 225))
                    .stroke(egui::Stroke::new(1.5, border))
                    .corner_radius(12.0)
                    .inner_margin(10.0),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.colored_label(border, "●");
                    ui.monospace(format!("CPU {:.0}%", self.cpu_pct));
                    ui.monospace(format!("RAM {:.0}%", self.ram_pct));
                    if !self.gpu_str.is_empty() {
                        ui.monospace(&self.gpu_str);
                    }
                    if ui.small_button(if self.expanded { "▲" } else { "▼" }).clicked() {
                        self.expanded = !self.expanded;
                    }
                });

                if !self.media_str.is_empty() {
                    ui.colored_label(egui::Color32::from_rgb(29, 185, 84), &self.media_str);
                }

                if self.expanded {
                    ui.separator();
                    ui.monospace(format!("RAM: {:.1}/{:.1} GB", self.ram_used_gb, self.ram_tot_gb));
                    for (name, mb) in &self.top_procs {
                        ui.monospace(format!("  {:<18} {:>5.0} MB", name, mb));
                    }
                }
            });

        ctx.request_repaint_after(Duration::from_millis(500));
    }
}

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_transparent(true)
            .with_decorations(false)
            .with_always_on_top()
            .with_inner_size([460.0, 48.0])
            .with_position([14.0, 14.0]),
        ..Default::default()
    };
    eframe::run_native(
        "GameLap Linux",
        options,
        Box::new(|_cc| Ok(Box::new(GameLapLinux::default()))),
    )
}
