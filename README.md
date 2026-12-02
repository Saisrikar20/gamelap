# GameLap Overlay

A lightweight, always-on-top, click-through Windows game HUD overlay with **Spotify integration**, **on-demand local AI evaluation (Ollama)**, and an **expanded Task-Manager view**.

## Features
- **Minimalist Gaming Pill**: High-contrast, Windows 11 rounded-corner HUD with health-colored border & status dot (Green / Amber / Red).
- **Live System Metrics**: CPU % & clock speed (GHz), RAM %, NVIDIA dGPU % & temp (°C), Battery % & AC/BAT status, and Network download speed.
- **Spotify Now-Playing**: Dedicated Spotify-green line with a drawn Spotify logo, song title, elapsed `[MM:SS]` timer, and visual progress bar.
- **On-Demand Local AI (`F11`)**: Auto-starts Ollama (`qwen2.5:0.5b`) in the background, evaluates your exact stats + top RAM processes, and auto-hides after 60 seconds.
- **Expanded Task-Manager View (`F12`)**: Toggle between the compact pill and a full view with VRAM/RAM GB, upload/download speeds, and Top 5 processes.

## Controls
| Hotkey | Action |
| :--- | :--- |
| `F8` | Play / Pause Spotify |
| `F9` | Show / Hide overlay |
| `F10` | Toggle **Locked** (click-through) / **Drag** mode |
| `F11` | Run on-demand Ollama AI evaluation (auto-hides in 60s) |
| `F12` | Toggle Compact / Expanded Task-Manager view |

## Quick Start (Python)
```powershell
pip install -r requirements.txt
python overlay.py
```

*(Optional for `F11` AI Eval: install [Ollama](https://ollama.com) and run `ollama pull qwen2.5:0.5b`.)*

## Native Rust Version (`gamelap_rs/`)
A native Win32 Rust implementation is included in `gamelap_rs/` (requires Visual Studio C++ Build Tools):
```powershell
cd gamelap_rs
cargo build --release
.\target\release\gamelap_rs.exe
```

> **Tip:** Run games in **Borderless Windowed** mode so Windows can composite the overlay on top of the game.
