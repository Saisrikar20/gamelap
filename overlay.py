import ctypes
import ctypes.wintypes as wintypes
import json
import os
import subprocess
import threading
import time
import tkinter as tk
import urllib.error
import urllib.request
from dataclasses import dataclass
from typing import Dict, List, Optional, Tuple

import psutil

# Windows API constants for click-through overlay and global key polling
GWL_EXSTYLE = -20
WS_EX_LAYERED = 0x00080000
WS_EX_TRANSPARENT = 0x00000020
VK_F8 = 0x77   # Media Play/Pause (Spotify)
VK_F9 = 0x78   # Toggle overlay visibility
VK_F10 = 0x79  # Toggle click-through / drag mode
VK_F11 = 0x7A  # On-demand Ollama evaluation
VK_F12 = 0x7B  # Toggle Expanded Task-Manager view
VK_MEDIA_PLAY_PAUSE = 0xB3
KEYEVENTF_KEYUP = 0x0002

user32 = ctypes.windll.user32


@dataclass
class NvidiaStats:
    load_pct: float
    temp_c: Optional[float]


@dataclass
class MetricsSnapshot:
    text: str = "⚙ --%  ▤ --%  ◈ --%"
    spotify_text: str = ""
    spotify_pct: float = 0.0
    status_color: str = "#34d399"


def query_nvidia_gpu() -> Optional[NvidiaStats]:
    """Query NVIDIA GPU load and temp via nvidia-smi if available."""
    try:
        output = subprocess.check_output(
            [
                "nvidia-smi",
                "--query-gpu=utilization.gpu,temperature.gpu",
                "--format=csv,noheader,nounits",
            ],
            stderr=subprocess.DEVNULL,
            creationflags=subprocess.CREATE_NO_WINDOW,
            timeout=1.5,
            text=True,
        ).strip()
        if not output:
            return None
        parts = [p.strip() for p in output.splitlines()[0].split(",")]
        if len(parts) < 2:
            return None
        temp = float(parts[1]) if parts[1] not in ("N/A", "") else None
        return NvidiaStats(load_pct=float(parts[0]), temp_c=temp)
    except Exception:
        return None


def toggle_media_play_pause() -> None:
    """Send global Media Play/Pause key (controls Spotify/media players)."""
    user32.keybd_event(VK_MEDIA_PLAY_PAUSE, 0, 0, 0)
    user32.keybd_event(VK_MEDIA_PLAY_PAUSE, 0, KEYEVENTF_KEYUP, 0)


def query_spotify_song() -> Optional[str]:
    """Read the currently playing song from Spotify's window title."""
    spotify_pids = {
        p.info["pid"]
        for p in psutil.process_iter(["pid", "name"])
        if (p.info.get("name") or "").lower() == "spotify.exe"
    }
    if not spotify_pids:
        return None

    found: List[str] = []
    WNDENUMPROC = ctypes.WINFUNCTYPE(wintypes.BOOL, wintypes.HWND, wintypes.LPARAM)

    def _cb(hwnd: int, _lparam: int) -> bool:
        if not user32.IsWindowVisible(hwnd):
            return True
        pid = wintypes.DWORD()
        user32.GetWindowThreadProcessId(hwnd, ctypes.byref(pid))
        if pid.value not in spotify_pids:
            return True
        length = user32.GetWindowTextLengthW(hwnd)
        if length <= 0:
            return True
        buf = ctypes.create_unicode_buffer(length + 1)
        user32.GetWindowTextW(hwnd, buf, length + 1)
        title = buf.value.strip()
        if title and title not in ("Spotify", "Spotify Free", "Spotify Premium"):
            found.append(title)
            return False
        return True

    user32.EnumWindows(WNDENUMPROC(_cb), 0)
    return found[0] if found else None


def format_rate_short(bytes_per_sec: float) -> str:
    """Compact network rate."""
    mb = bytes_per_sec / (1024.0 * 1024.0)
    if mb >= 1.0:
        return f"{mb:.1f}M"
    return f"{bytes_per_sec / 1024.0:.0f}K"


def _find_ollama_exe() -> str:
    local_app = os.environ.get("LOCALAPPDATA", "")
    candidate = os.path.join(local_app, "Programs", "Ollama", "ollama.exe")
    if os.path.isfile(candidate):
        return candidate
    return "ollama"


def _ensure_ollama_running() -> Optional[str]:
    """Ensure local Ollama server is running; start it if needed."""
    try:
        urllib.request.urlopen("http://localhost:11434/api/tags", timeout=1)
        return None
    except Exception:
        pass

    try:
        subprocess.Popen(
            [_find_ollama_exe(), "serve"],
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
            creationflags=subprocess.CREATE_NO_WINDOW,
        )
    except FileNotFoundError:
        return "Ollama not found"
    except Exception as exc:
        return f"Ollama err: {exc}"

    for _ in range(12):
        time.sleep(0.5)
        try:
            urllib.request.urlopen("http://localhost:11434/api/tags", timeout=1)
            return None
        except Exception:
            continue
    return "Ollama timeout"


def _pick_ollama_model() -> Optional[str]:
    """Return llama3.2:1b if installed, otherwise the first chat/generate model."""
    try:
        with urllib.request.urlopen("http://localhost:11434/api/tags", timeout=2) as resp:
            data = json.loads(resp.read().decode("utf-8"))
        models = [
            m.get("name", "")
            for m in data.get("models", [])
            if m.get("name") and "embed" not in m.get("name", "").lower()
        ]
        if not models:
            return None
        for preferred in ("qwen2.5:0.5b", "llama3.2:1b"):
            for m in models:
                if m.startswith(preferred):
                    return m
        return models[0]
    except Exception:
        return None


def query_ollama_eval(summary_text: str) -> str:
    """Start Ollama if needed, then evaluate current stats + top processes."""
    err = _ensure_ollama_running()
    if err:
        return err

    model = _pick_ollama_model()
    if not model:
        return "No Ollama model found (run: ollama pull llama3.2:1b)"

    procs = []
    for p in psutil.process_iter(["name", "memory_percent"]):
        try:
            procs.append(p.info)
        except Exception:
            pass
    top_procs = sorted(procs, key=lambda x: x.get("memory_percent") or 0, reverse=True)[:4]
    proc_str = ", ".join(f"{p['name']}({p.get('memory_percent', 0):.0f}%)" for p in top_procs)

    prompt = (
        f"Stats: {summary_text}. Top RAM: {proc_str}. "
        "Give 1 short tip (max 10 words) to free RAM or optimize."
    )
    payload = json.dumps(
        {
            "model": model,
            "prompt": prompt,
            "stream": False,
            "keep_alive": "10m",
            "options": {"temperature": 0.1, "num_predict": 22},
        }
    ).encode("utf-8")
    req = urllib.request.Request(
        "http://localhost:11434/api/generate",
        data=payload,
        headers={"Content-Type": "application/json"},
        method="POST",
    )
    try:
        with urllib.request.urlopen(req, timeout=60) as resp:
            data = json.loads(resp.read().decode("utf-8"))
            tip = data.get("response", "").replace("\n", " ").replace("**", "").strip()
            if len(tip) > 90:
                tip = tip[:87] + "..."
            return f"{summary_text} | {tip}" if tip else summary_text
    except urllib.error.HTTPError as exc:
        body = exc.read().decode("utf-8", errors="ignore")[:80]
        return f"HTTP {exc.code}: {body}"
    except Exception as exc:
        return f"Ollama error: {exc}"


class GameOverlay:
    def __init__(self) -> None:
        self.root = tk.Tk()
        self.root.title("GameLap")
        self.root.overrideredirect(True)
        self.root.attributes("-topmost", True)
        self.root.attributes("-alpha", 0.92)
        self.root.configure(bg="#090c10")
        self.root.geometry("+12+12")

        self.visible = True
        self.click_through = True
        self.expanded = False
        self._f8_was_down = False
        self._f9_was_down = False
        self._f10_was_down = False
        self._f11_was_down = False
        self._f12_was_down = False
        self._drag_x = 0
        self._drag_y = 0

        self._lock = threading.Lock()
        self._snapshot = MetricsSnapshot()
        self._eval_context: str = ""
        self._ai_note: str = ""
        self._ai_note_expires: float = 0.0
        self._stop_event = threading.Event()

        self._build_ui()
        self.root.update_idletasks()
        self._apply_rounded_corners()
        self._apply_click_through(True)

        self._worker = threading.Thread(target=self._metrics_loop, daemon=True)
        self._worker.start()

        self._poll_hotkeys()
        self._refresh_ui()

    def _build_ui(self) -> None:
        self.frame = tk.Frame(
            self.root,
            bg="#090c10",
            highlightbackground="#1f2430",
            highlightthickness=2,
            padx=10,
            pady=6,
        )
        self.frame.pack(fill="both", expand=True)

        self.dot_lbl = tk.Label(
            self.frame,
            text="●",
            fg="#34d399",
            bg="#090c10",
            font=("Segoe UI", 9, "bold"),
        )
        self.dot_lbl.pack(side="left", padx=(0, 6))

        self.stats_lbl = tk.Label(
            self.frame,
            text=self._snapshot.text,
            fg="#f8fafc",
            bg="#090c10",
            justify="left",
            wraplength=520,
            font=("Consolas", 10, "bold"),
        )
        self.stats_lbl.pack(side="top", anchor="w")

        self.spotify_row = tk.Frame(self.frame, bg="#090c10")

        # Drawn Spotify logo (green circle + 3 soundwave arcs)
        self.sp_logo = tk.Canvas(
            self.spotify_row, width=16, height=16, bg="#090c10", highlightthickness=0
        )
        self.sp_logo.create_oval(1, 1, 15, 15, fill="#1db954", outline="")
        self.sp_logo.create_arc(3, 4, 13, 12, start=35, extent=110, style="arc", outline="#090c10", width=1.5)
        self.sp_logo.create_arc(4, 6, 12, 13, start=35, extent=110, style="arc", outline="#090c10", width=1.4)
        self.sp_logo.create_arc(5, 8, 11, 14, start=35, extent=110, style="arc", outline="#090c10", width=1.2)
        self.sp_logo.pack(side="left", padx=(0, 6))

        self.spotify_lbl = tk.Label(
            self.spotify_row,
            text="",
            fg="#1db954",
            bg="#090c10",
            justify="left",
            font=("Consolas", 9, "bold"),
        )
        self.spotify_lbl.pack(side="left", padx=(0, 8))

        self.sp_bar = tk.Canvas(
            self.spotify_row, width=90, height=5, bg="#21262d", highlightthickness=0
        )
        self.sp_bar_fill = self.sp_bar.create_rectangle(0, 0, 0, 5, fill="#1db954", width=0)
        self.sp_bar.pack(side="left", pady=2)

        for widget in (self.frame, self.dot_lbl, self.stats_lbl, self.spotify_row, self.spotify_lbl):
            widget.bind("<Button-1>", self._start_drag)
            widget.bind("<B1-Motion>", self._on_drag)

    def _close(self) -> None:
        self._stop_event.set()
        self.root.destroy()

    def _start_drag(self, event: tk.Event) -> None:
        if not self.click_through:
            self._drag_x = event.x_root - self.root.winfo_x()
            self._drag_y = event.y_root - self.root.winfo_y()

    def _on_drag(self, event: tk.Event) -> None:
        if not self.click_through:
            x = event.x_root - self._drag_x
            y = event.y_root - self._drag_y
            self.root.geometry(f"+{x}+{y}")

    def _apply_rounded_corners(self) -> None:
        """Enable Windows 11 native rounded corners via DwmSetWindowAttribute."""
        try:
            hwnd = user32.GetParent(self.root.winfo_id())
            dwmapi = ctypes.windll.dwmapi
            DWMWA_WINDOW_CORNER_PREFERENCE = 33
            DWMWCP_ROUND = 2
            pref = ctypes.c_int(DWMWCP_ROUND)
            dwmapi.DwmSetWindowAttribute(
                hwnd,
                DWMWA_WINDOW_CORNER_PREFERENCE,
                ctypes.byref(pref),
                ctypes.sizeof(pref),
            )
        except Exception:
            pass

    def _apply_click_through(self, enabled: bool) -> None:
        hwnd = ctypes.windll.user32.GetParent(self.root.winfo_id())
        style = user32.GetWindowLongW(hwnd, GWL_EXSTYLE)
        if enabled:
            style |= WS_EX_LAYERED | WS_EX_TRANSPARENT
            self.frame.config(highlightbackground="#1f2430")
        else:
            style &= ~WS_EX_TRANSPARENT
            style |= WS_EX_LAYERED
            self.frame.config(highlightbackground="#38bdf8")
        user32.SetWindowLongW(hwnd, GWL_EXSTYLE, style)

    def _poll_hotkeys(self) -> None:
        f8_down = bool(user32.GetAsyncKeyState(VK_F8) & 0x8000)
        if f8_down and not self._f8_was_down:
            toggle_media_play_pause()
        self._f8_was_down = f8_down

        f9_down = bool(user32.GetAsyncKeyState(VK_F9) & 0x8000)
        if f9_down and not self._f9_was_down:
            self.visible = not self.visible
            if self.visible:
                self.root.deiconify()
                self.root.attributes("-topmost", True)
                self._apply_click_through(self.click_through)
            else:
                self.root.withdraw()
        self._f9_was_down = f9_down

        f10_down = bool(user32.GetAsyncKeyState(VK_F10) & 0x8000)
        if f10_down and not self._f10_was_down and self.visible:
            self.click_through = not self.click_through
            self._apply_click_through(self.click_through)
        self._f10_was_down = f10_down

        f11_down = bool(user32.GetAsyncKeyState(VK_F11) & 0x8000)
        if f11_down and not self._f11_was_down and self.visible:
            threading.Thread(target=self._run_ai_eval, daemon=True).start()
        self._f11_was_down = f11_down

        f12_down = bool(user32.GetAsyncKeyState(VK_F12) & 0x8000)
        if f12_down and not self._f12_was_down and self.visible:
            self.expanded = not self.expanded
        self._f12_was_down = f12_down

        self.root.after(50, self._poll_hotkeys)

    def _run_ai_eval(self) -> None:
        with self._lock:
            self._ai_note = "✦ ..."
            self._ai_note_expires = time.monotonic() + 60.0
            summary = self._eval_context or self._snapshot.text
        result = query_ollama_eval(summary)
        with self._lock:
            self._ai_note = f"✦ {result}"
            self._ai_note_expires = time.monotonic() + 60.0

    def _metrics_loop(self) -> None:
        psutil.cpu_percent(interval=None)
        last_net = psutil.net_io_counters()
        last_net_time = time.monotonic()
        last_song: Optional[str] = None
        song_start = time.monotonic()

        while not self._stop_event.is_set():
            cpu_pct = psutil.cpu_percent(interval=None)
            cpu_freq = psutil.cpu_freq()
            ghz = f"{cpu_freq.current / 1000:.1f}G" if cpu_freq else ""

            mem = psutil.virtual_memory()
            nv = query_nvidia_gpu()

            now = time.monotonic()
            dt = max(now - last_net_time, 0.1)
            net = psutil.net_io_counters()
            dl = format_rate_short((net.bytes_recv - last_net.bytes_recv) / dt)
            last_net = net
            last_net_time = now

            bat = psutil.sensors_battery()
            bat_str = ""
            if bat is not None:
                plug = "AC" if bat.power_plugged else "BAT"
                bat_str = f"⚡ {plug} {bat.percent:.0f}%"

            song = query_spotify_song()
            spotify_line = ""
            spotify_pct = 0.0
            if song:
                if song != last_song:
                    last_song = song
                    song_start = time.monotonic()
                elapsed = int(time.monotonic() - song_start)
                mins, secs = divmod(elapsed, 60)
                spotify_pct = min(1.0, (elapsed % 210) / 210.0)
                short_song = song if len(song) <= 32 else song[:29] + "..."
                spotify_line = f"{short_song} [{mins}:{secs:02d}]"
            else:
                last_song = None

            if self.expanded:
                ram_used = mem.used / (1024 ** 3)
                ram_tot = mem.total / (1024 ** 3)
                ul = format_rate_short((net.bytes_sent - last_net.bytes_sent) / dt)
                lines = [
                    f"⚙ CPU : {cpu_pct:5.1f}%  ({ghz or 'N/A'})",
                    f"▤ RAM : {mem.percent:5.1f}%  ({ram_used:.1f}/{ram_tot:.1f} GB)",
                ]
                if nv:
                    t = f"  {nv.temp_c:.0f}°C" if nv.temp_c is not None else ""
                    lines.append(f"◈ GPU : {nv.load_pct:5.1f}%{t}")
                if bat_str:
                    lines.append(bat_str)
                lines.append(f"⇅ NET : ↓{dl}  ↑{ul}")
                lines.append("── Top Processes ──")
                procs = []
                for p in psutil.process_iter(["name", "memory_percent"]):
                    try:
                        procs.append(p.info)
                    except Exception:
                        pass
                for p in sorted(procs, key=lambda x: x.get("memory_percent") or 0, reverse=True)[:5]:
                    lines.append(f"  {p['name'][:18]:18s} {p.get('memory_percent', 0):4.1f}% RAM")
                lines.append("F8:⏯ Spotify | F10:Drag | F11:AI | F12:Compact")
                text = "\n".join(lines)
            else:
                parts = [
                    f"⚙ CPU {cpu_pct:.0f}% {ghz}".strip(),
                    f"▤ RAM {mem.percent:.0f}%",
                ]
                if nv:
                    t = f" {nv.temp_c:.0f}°" if nv.temp_c is not None else ""
                    parts.append(f"◈ GPU {nv.load_pct:.0f}%{t}")
                if bat_str:
                    parts.append(bat_str)
                parts.append(f"↓{dl}")
                text = "  ".join(parts)

            color = "#34d399"
            if (nv and nv.temp_c and nv.temp_c >= 85) or mem.percent >= 90 or cpu_pct >= 95:
                color = "#f85149"
            elif (nv and nv.temp_c and nv.temp_c >= 75) or cpu_pct >= 85:
                color = "#fbbf24"

            eval_ctx = f"CPU={cpu_pct:.0f}%, RAM={mem.percent:.0f}%"
            if nv:
                eval_ctx += f", GPU={nv.load_pct:.0f}% Temp={nv.temp_c:.0f}C"

            with self._lock:
                self._eval_context = eval_ctx
                if self._ai_note and time.monotonic() > self._ai_note_expires:
                    self._ai_note = ""
                if self._ai_note:
                    text = f"{text}\n{self._ai_note}"
                self._snapshot = MetricsSnapshot(
                    text=text,
                    spotify_text=spotify_line,
                    spotify_pct=spotify_pct,
                    status_color=color,
                )

            self._stop_event.wait(1.0)

    def _refresh_ui(self) -> None:
        with self._lock:
            snap = self._snapshot
        self.stats_lbl.config(text=snap.text)
        self.dot_lbl.config(fg=snap.status_color)
        if self.click_through:
            self.frame.config(highlightbackground=snap.status_color)
        text_colors = {
            "#34d399": "#f8fafc",
            "#fbbf24": "#fde68a",
            "#f85149": "#fecaca",
        }
        self.stats_lbl.config(fg=text_colors.get(snap.status_color, "#f8fafc"))
        if snap.spotify_text:
            self.spotify_lbl.config(text=snap.spotify_text)
            self.sp_bar.coords(self.sp_bar_fill, 0, 0, int(90 * snap.spotify_pct), 5)
            if not self.spotify_row.winfo_ismapped():
                self.spotify_row.pack(side="top", anchor="w", pady=(3, 0))
        else:
            if self.spotify_row.winfo_ismapped():
                self.spotify_row.pack_forget()
        self.root.after(250, self._refresh_ui)

    def run(self) -> None:
        self.root.mainloop()


if __name__ == "__main__":
    GameOverlay().run()
