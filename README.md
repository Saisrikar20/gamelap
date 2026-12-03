# GameLap Overlay

A modern, lightweight, always-on-top **PySide6** gaming HUD overlay for Windows—built as a fast, customizable alternative to the built-in Windows Game Bar (`Win+G`).

## Features
- **Glassmorphic Compact Pill**: Per-pixel alpha transparency, anti-aliased vector icons (CPU, RAM, GPU, Battery, Network), and a health-colored border (Green / Amber / Red).
- **Live System Telemetry**: CPU % & clock speed (GHz) & temp (°C), RAM %, NVIDIA dGPU % & temp, RTSS FPS (when RivaTuner is running), Battery % & AC/BAT status, Network speed, and Ping (`ms`).
- **Media & Website Detection**:
  - **Spotify**: Drawn Spotify logo, song title, `[MM:SS]` elapsed timer (preserved across pause/resume), and `0–100%` progress bar.
  - **Browser Videos**: Automatically detects playing videos in Chrome, Edge, Firefox, Brave, and Opera with website-specific icons (**YouTube**, **Twitch**, **Netflix**, etc.).
- **Expanded Task-Manager View (`Ctrl+F12`)**: Toggle between the compact pill and a full view with RAM GB, upload/download speeds, and Top 5 processes.
- **Win+G Style Quick Actions**: Instant **Screenshot** (`Ctrl+F4` → `Pictures\GameLap\`) and **Volume Mute** (`Ctrl+F5`).
- **System Diagnostics (`Ctrl+F11`)**: Instant colored health summary naming exact bottlenecks and top RAM apps (auto-hides after 60s).
- **System Tray & Auto-Start**: Right-click the green tray icon to toggle visibility, layout, drag mode, Windows Auto-Start, or Quit. Position is saved automatically in `config.json`.

## Hotkeys
| Hotkey | Action |
| :--- | :--- |
| `Ctrl+F4` | Take Screenshot (saved to `Pictures\GameLap\`) |
| `Ctrl+F5` | Mute / Unmute System Volume |
| `Ctrl+F6` | Previous Track (Spotify / Media) |
| `Ctrl+F7` | Next Track (Spotify / Media) |
| `Ctrl+F8` | Play / Pause (Spotify / Media) |
| `Ctrl+F9` | Show / Hide Overlay |
| `Ctrl+F10` | Toggle **Locked** (click-through) / **Drag** mode |
| `Ctrl+F11` | Run System Health Diagnostics (auto-hides in 60s) |
| `Ctrl+F12` | Toggle Compact / Expanded Task-Manager view |

## Quick Start
```powershell
pip install -r requirements.txt
pythonw overlay.py
```

> **Tip:** Run games in **Borderless Windowed** (or **Borderless Fullscreen**) mode so Windows can composite the overlay on top of the game.

## Why GameLap > Windows Game Bar (`Win+G`)
| Metric / Feature | **GameLap Overlay** | **Windows Game Bar (`Win+G`)** |
| :--- | :--- | :--- |
| **RAM Footprint** | **~65 – 85 MB** | ~150 – 300+ MB (Xbox + WebView2) |
| **CPU Overhead** | **~0.3% – 1.0%** | ~1% – 3% with widgets open |
| **HUD Layout** | **1 compact glassmorphic pill** | Multiple cluttered floating boxes |
| **Ping & Battery** | **Live Ping (`ms`) + AC/BAT %** | Not included |
| **Media** | **Spotify + Any Browser Video** (live website favicons) | Spotify widget only |
| **Diagnostics** | **Actionable bottleneck & top-RAM tips (`Ctrl+F11`)** | Raw numbers only |
| **Bloat / Telemetry** | **Zero** (100% local & open-source) | Xbox background services |
