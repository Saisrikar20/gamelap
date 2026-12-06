# GameLap

GameLap is a lightweight, always-on-top system and media overlay for gaming laptops. It sits in the corner of your screen in a compact pill layout and stays click-through during gameplay until you choose to unlock or expand it.

The repository includes two implementations:
- **Windows (`overlay.py`)**: Built with Python and PySide6.
- **Cross-Platform Rust (`gamelap_rs/`)**: A native Rust port for both **Linux and Windows** using `eframe`/`egui`, `nvml-wrapper`, and `sysinfo` (with `x11rb` on Linux and `windows-sys` on Windows).

## What It Shows
- **System Telemetry**: CPU load, clock speed, and temperature; RAM usage; NVIDIA GPU utilization and temperature; battery percentage and AC status; network download speed and latency (`1.1.1.1` ping); and live FPS when RivaTuner Statistics Server (RTSS) is running on Windows.
- **Now Playing**: Displays the active Spotify track with an elapsed timer and progress bar, or detects browser media playback (YouTube, Twitch, Netflix, and others) with site icons. Hides automatically when nothing is playing.
- **Quick Diagnostics (`Ctrl+F11`)**: Checks for battery mode, high GPU temperatures, RAM pressure (naming the highest-memory process), and CPU/GPU bottlenecks. The summary hides itself after 60 seconds.
- **Expanded View (`Ctrl+F12`)**: Switches from the compact strip to a process list showing the top five memory consumers.

## Performance Comparison
| Metric | **GameLap (Rust)** | **GameLap (Python)** | **Windows Game Bar (`Win+G`)** |
| :--- | :--- | :--- | :--- |
| **RAM Usage** | **~10 – 18 MB** | **72.7 MB** (measured) | ~150 – 300+ MB (Xbox + WebView2) |
| **CPU Overhead** | **< 0.2% steady-state** | **~1% steady-state** | ~1% – 3% with widgets open |
| **GPU Query** | **In-process NVML (`< 0.5 ms`)** | `nvidia-smi` (~50–150 ms) | Internal Windows services |
| **Startup Time** | **Instant (`< 50 ms`)** | ~2.5s | Slow multi-service spin-up |
| **Layout** | **1 compact glassmorphic pill** | **1 compact glassmorphic pill** | Multiple separate floating boxes |
| **Ping & Battery** | **Live Ping (`ms`) + AC/BAT %** | **Live Ping (`ms`) + AC/BAT %** | Not included |
| **Media** | **Spotify + Browser Media** | **Spotify + Browser Videos** (live favicons) | Spotify widget only |
| **Diagnostics** | **Actionable bottleneck tips (`Ctrl+F11`)** | **Actionable bottleneck tips (`Ctrl+F11`)** | Raw numbers only |
| **Bloat / Telemetry** | **Zero** (single native binary) | **Zero** (local script) | Xbox background services |

Note that because GameLap renders as a desktop overlay window rather than hooking into DirectX/Vulkan, games should be run in **Borderless Windowed** mode.

## Controls (Windows)
| Shortcut | Action |
| :--- | :--- |
| `Ctrl+F4` | Save a screenshot to `Pictures\GameLap\` |
| `Ctrl+F5` | Mute or unmute system volume |
| `Ctrl+F6` / `Ctrl+F7` / `Ctrl+F8` | Previous / Next / Play-Pause media |
| `Ctrl+F9` | Show or hide the overlay |
| `Ctrl+F10` | Toggle click-through lock and drag toolbar |
| `Ctrl+F11` | Show quick system diagnostics (auto-hides in 60s) |
| `Ctrl+F12` | Toggle compact and expanded views |

When unlocked (`Ctrl+F10`), a row of clickable icon buttons appears at the bottom of the card, and you can drag the overlay anywhere on screen. Its position is saved to `config.json`. A system tray icon is also available for toggling visibility, layout, Windows startup, or exiting.

## Running on Windows
```powershell
pip install -r requirements.txt
pythonw overlay.py
```

## Running on Linux
See [gamelap_rs/README.md](gamelap_rs/README.md) for Rust build instructions.
