# GameLap Overlay (Windows — Python / PySide6)

A lightweight, always-on-top, click-through **PySide6** gaming HUD overlay for Windows—built to replace bloated built-in overlays like Windows Game Bar (`Win+G`).

*(Looking for the native Linux Rust version? See [gamelap_linux_rs/README.md](gamelap_linux_rs/README.md).)*

## Actual Measured Performance vs. Windows Game Bar (`Win+G`)
| Metric | **GameLap (Python)** | **Windows Game Bar (`Win+G`)** |
| :--- | :--- | :--- |
| **RAM Footprint** | **72.7 MB** (measured) | ~150 – 300+ MB (Xbox + WebView2) |
| **CPU Overhead** | **~1% steady-state** (13.7% during 2.5s startup) | ~1% – 3% with widgets open |
| **Layout** | **1 compact glassmorphic pill** | Multiple cluttered floating boxes |
| **Ping & Battery** | **Live Ping (`ms`) + AC/BAT %** | Not included |
| **Media** | **Spotify + Any Browser Video** (live website favicons) | Spotify widget only |
| **Diagnostics** | **Actionable bottleneck & top-RAM tips (`Ctrl+F11`)** | Raw numbers only |

## Features
- **Tinted Metric Badges & Vector Icons**: Anti-aliased `QPainter` icons for CPU, RAM, GPU, Battery, and Network with a Green/Amber/Red health border.
- **Media & Website Detection**: Spotify (`[MM:SS]` timer preserved across pause/resume + progress bar) and browser videos (YouTube, Twitch, Netflix, etc. with fetched favicons). Auto-hides when nothing is playing.
- **Clickable HiDPI Icon Toolbar**: Unlock with `Ctrl+F10` to click Prev, Play/Pause, Next, Mute, Screenshot, Diagnostics, Expand, or Lock.
- **System Tray & Windows Auto-Start**: Right-click the green tray icon to toggle visibility, layout, drag mode, or Windows Startup (`pythonw.exe`).

## Hotkeys
| Hotkey | Action |
| :--- | :--- |
| `Ctrl+F4` | Take Screenshot (`Pictures\GameLap\`) |
| `Ctrl+F5` | Mute / Unmute System Volume |
| `Ctrl+F6` / `F7` / `F8` | Previous / Next / Play-Pause Media |
| `Ctrl+F9` | Show / Hide Overlay |
| `Ctrl+F10` | Toggle **Locked** (click-through) / **Drag** mode |
| `Ctrl+F11` | Actionable Gaming Diagnostics (auto-hides in 60s) |
| `Ctrl+F12` | Toggle Compact / Expanded Task-Manager view |

## Quick Start
```powershell
pip install -r requirements.txt
pythonw overlay.py
```

> **Tip:** Run games in **Borderless Windowed** mode so Windows can composite the overlay on top of the game.
