# GameLap Overlay (Linux — Native Rust)

A **1:1 native Rust (`eframe` / `egui` + `nvml-wrapper` + `x11rb`)** port of GameLap Overlay for Linux, delivering the exact same glassmorphic pill HUD, vector icons, media detection, global hotkeys, and gaming diagnostics with native compiled performance.

## Performance Advantage (Rust vs. Python)
| Metric | **GameLap (Linux Rust)** | **GameLap (Windows Python)** |
| :--- | :--- | :--- |
| **Binary** | Single native compiled binary | Python 3.14 + PySide6 runtime |
| **RAM Footprint** | **~10 – 18 MB** | 72.7 MB (measured) |
| **CPU Overhead** | **< 0.2% steady-state** | ~1% steady-state |
| **GPU Telemetry** | **In-process NVML (`< 0.5 ms`)** | `nvidia-smi` subprocess (`~50–150 ms`) |

## Features
- **Always-On-Top & Click-Through**: Runs on X11/XWayland with EWMH `_NET_WM_STATE_ABOVE` + `_NET_WM_STATE_STICKY` and `MousePassthrough` locking.
- **Tinted Metric Badges & Vector Icons**: Anti-aliased `egui::Painter` icons for CPU (`% GHz Temp°`), RAM (`%`), GPU (`% Temp°`), Battery (`AC/BAT %`), and Network (`↓rate + ping ms`).
- **Media Detection (`playerctl`)**: Shows Spotify (`[MM:SS]` + real or fallback progress bar) and browser videos (YouTube, Twitch, Netflix, etc. with colored media badges), auto-hidden when idle.
- **Actionable Diagnostics (`Ctrl+F11`)**: Multi-color rich-text health advice (`On Battery`, `GPU Hot`, `High RAM`, `CPU-Bound`, `GPU-Maxed`, or `Optimal`) that auto-hides after 60s.
- **Expanded Task-Manager View (`Ctrl+F12`)**: Top 5 processes by RAM + upload/download speeds.
- **Saved Position**: Persists window coordinates in `~/.config/gamelap/config.json`.

## Hotkeys & Toolbar
| Hotkey | Action |
| :--- | :--- |
| `Ctrl+F4` | Take Screenshot (`~/Pictures/GameLap/`) |
| `Ctrl+F5` | Mute / Unmute System Volume (`pactl`/`amixer`) |
| `Ctrl+F6` / `F7` / `F8` | Previous / Next / Play-Pause Media (`playerctl`) |
| `Ctrl+F9` | Show / Hide Overlay |
| `Ctrl+F10` | Toggle **Locked** (click-through) / **Drag** + Icon Toolbar |
| `Ctrl+F11` | Actionable Gaming Diagnostics (auto-hides in 60s) |
| `Ctrl+F12` | Toggle Compact / Expanded Task-Manager view |

## Build & Run
```bash
cd gamelap_linux_rs
cargo build --release
./target/release/gamelap_linux_rs
```
