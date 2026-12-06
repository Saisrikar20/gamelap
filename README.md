# GameLap

GameLap is a lightweight, always-on-top system and media overlay for gaming laptops. It sits in the corner of your screen in a compact pill layout and stays click-through during gameplay until you choose to unlock or expand it.

The repository includes two implementations:
- **Windows (`overlay.py`)**: Built with Python and PySide6.
- **Linux (`gamelap_linux_rs/`)**: A native Rust port using `eframe`/`egui`, `nvml-wrapper`, and `x11rb`. (A matching [MangoHud preset](mangohud/MangoHud.conf) is also included for Vulkan/OpenGL games.)

## What It Shows
- **System Telemetry**: CPU load, clock speed, and temperature; RAM usage; NVIDIA GPU utilization and temperature; battery percentage and AC status; network download speed and latency (`1.1.1.1` ping); and live FPS when RivaTuner Statistics Server (RTSS) is running on Windows.
- **Now Playing**: Displays the active Spotify track with an elapsed timer and progress bar, or detects browser media playback (YouTube, Twitch, Netflix, and others) with site icons. Hides automatically when nothing is playing.
- **Quick Diagnostics (`Ctrl+F11`)**: Checks for battery mode, high GPU temperatures, RAM pressure (naming the highest-memory process), and CPU/GPU bottlenecks. The summary hides itself after 60 seconds.
- **Expanded View (`Ctrl+F12`)**: Switches from the compact strip to a process list showing the top five memory consumers.

## Resource Usage
Measured on Windows 11 with `overlay.py` running in the background:
- **Memory**: ~72.7 MB RSS
- **CPU**: ~1% steady-state (with background polling once per second)

For comparison, the built-in Windows Game Bar typically consumes 150–300+ MB across its background services. GameLap keeps a single small process and does not require an account or background telemetry services. Note that because GameLap renders as a desktop overlay window rather than hooking into DirectX/Vulkan, games should be run in **Borderless Windowed** mode.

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
See [gamelap_linux_rs/README.md](gamelap_linux_rs/README.md) for Rust build instructions, or run `bash mangohud/install.sh` to install the MangoHud theme preset.
