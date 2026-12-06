# GameLap (Linux Rust Port)

A native Rust port of GameLap for Linux desktops, built with `eframe`/`egui`, `sysinfo`, `nvml-wrapper`, and `x11rb`.

## Architecture Notes
- **X11 / XWayland Layering**: `winit` does not support `AlwaysOnTop` on native Wayland surfaces. When `DISPLAY` is available, GameLap clears `WAYLAND_DISPLAY` on startup to run via X11/XWayland and sends EWMH `_NET_WM_STATE_ABOVE` and `_NET_WM_STATE_STICKY` hints so the overlay remains on top of borderless windows.
- **Background Telemetry**: System metrics, network rates, `1.1.1.1` latency checks, NVML GPU queries, and `playerctl` metadata all run on a dedicated worker thread so the UI never blocks.
- **Global Hotkeys**: An `x11rb` keymap listener polls `Ctrl+F4` through `Ctrl+F12` in the background, allowing you to unlock click-through mode (`Ctrl+F10`) even while mouse passthrough is enabled.

## Dependencies
System tools used for optional features:
- `playerctl` for Spotify and browser media detection/controls
- `pactl` or `amixer` for audio mute
- `grim`, `gnome-screenshot`, `xfce4-screenshooter`, `scrot`, or `import` for screenshots

## Hotkeys
| Shortcut | Action |
| :--- | :--- |
| `Ctrl+F4` | Save a screenshot to `~/Pictures/GameLap/` |
| `Ctrl+F5` | Mute or unmute system volume |
| `Ctrl+F6` / `Ctrl+F7` / `Ctrl+F8` | Previous / Next / Play-Pause media |
| `Ctrl+F9` | Show or hide the overlay |
| `Ctrl+F10` | Toggle click-through lock and icon toolbar |
| `Ctrl+F11` | Show quick system diagnostics (auto-hides in 60s) |
| `Ctrl+F12` | Toggle compact and expanded views |

## Build and Run
```bash
cd gamelap_linux_rs
cargo build --release
./target/release/gamelap_linux_rs
```

Window coordinates are saved to `~/.config/gamelap/config.json`.
