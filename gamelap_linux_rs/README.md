# GameLap (Cross-Platform Rust Port)

A native Rust port of GameLap for **Linux and Windows**, built with `eframe`/`egui`, `sysinfo`, `nvml-wrapper`, and platform-native backends (`x11rb` on Linux, `windows-sys` on Windows).

## Architecture Notes
- **Cross-Platform Backend (`mod platform`)**:
  - **Linux**: Runs via X11/XWayland when `DISPLAY` is set (`WAYLAND_DISPLAY` cleared for `winit` `AlwaysOnTop`), sends EWMH `_NET_WM_STATE_ABOVE` + `_NET_WM_STATE_STICKY`, polls `Ctrl+F4`–`Ctrl+F12` via `x11rb`, and reads `playerctl` / `pactl` / `/sys/class/*`.
  - **Windows**: Uses `GetAsyncKeyState` for global hotkeys, `GetSystemPowerStatus` for battery, `EnumWindows` for Spotify and browser media titles, and `keybd_event` for media/mute keys.
- **Background Telemetry**: System metrics, network rates, `1.1.1.1` latency checks, NVML GPU queries, and media polling all run on a dedicated worker thread so the UI never blocks.

## Linux Optional Dependencies
- `playerctl` for Spotify and browser media detection/controls
- `pactl` or `amixer` for audio mute
- `grim`, `gnome-screenshot`, `xfce4-screenshooter`, `scrot`, or `import` for screenshots

## Hotkeys
| Shortcut | Action |
| :--- | :--- |
| `Ctrl+F4` | Save a screenshot (`~/Pictures/GameLap/` or `Pictures\GameLap\`) |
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
```
- **Linux**: `./target/release/gamelap_linux_rs` (position saved to `~/.config/gamelap/config.json`)
- **Windows**: `.\target\release\gamelap_linux_rs.exe` (position saved to `%APPDATA%\GameLap\config.json`; requires Visual Studio C++ Build Tools and Smart App Control disabled or a trusted code-signing certificate)
