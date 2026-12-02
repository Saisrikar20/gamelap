# GameLap Overlay

A lightweight, always-on-top, click-through Python game HUD overlay for Windows.

## Features
- **CPU** usage (%) and current clock speed (GHz)
- **RAM** usage (%) and used/total GB
- **GPU** usage (%), VRAM, and temperature (via `nvidia-smi` when an NVIDIA GPU is present)
- **Battery / Power** status (for laptops)
- **Network** live download/upload speed
- **Click-through by default** so it won't block mouse clicks in games

## Controls
- `F9`: Show / Hide overlay
- `F10`: Toggle between **Locked** (click-through) and **Drag** (reposition / close) mode

## Run
```powershell
pip install -r requirements.txt
python overlay.py
```

> **Note:** For fullscreen games, use **Borderless Windowed** mode so Windows can composite the overlay on top of the game.
