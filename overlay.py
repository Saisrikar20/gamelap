import ctypes
import ctypes.wintypes as wintypes
import json
import mmap
import os
import signal
import socket
import struct
import subprocess
import sys
import threading
import time
import urllib.error
import urllib.request
import winreg
from dataclasses import dataclass
from typing import List, Optional

import psutil
from PySide6.QtCore import QPoint, QPointF, QRectF, Qt, QTimer
from PySide6.QtGui import QAction, QColor, QFont, QIcon, QPainter, QPen, QPixmap, QPolygonF
from PySide6.QtWidgets import (
    QApplication,
    QFrame,
    QHBoxLayout,
    QLabel,
    QMenu,
    QProgressBar,
    QSystemTrayIcon,
    QVBoxLayout,
    QWidget,
)

# Windows API constants for click-through overlay and global key polling
GWL_EXSTYLE = -20
WS_EX_LAYERED = 0x00080000
WS_EX_TRANSPARENT = 0x00000020
VK_CONTROL = 0x11
VK_F6 = 0x75
VK_F7 = 0x76
VK_F8 = 0x77
VK_F9 = 0x78
VK_F10 = 0x79
VK_F11 = 0x7A
VK_F12 = 0x7B
VK_MEDIA_NEXT_TRACK = 0xB0
VK_MEDIA_PREV_TRACK = 0xB1
VK_MEDIA_PLAY_PAUSE = 0xB3
KEYEVENTF_KEYUP = 0x0002
CONFIG_PATH = os.path.join(os.path.dirname(os.path.abspath(__file__)), "config.json")

user32 = ctypes.windll.user32


@dataclass
class NvidiaStats:
    load_pct: float
    temp_c: Optional[float]


@dataclass
class MetricsSnapshot:
    text: str = "CPU --%  |  RAM --%"
    chips: Optional[dict[str, str]] = None
    ai_line: str = ""
    spotify_text: str = ""
    spotify_pct: int = 0
    status_color: str = "#34d399"


def query_cpu_temp_c() -> Optional[float]:
    """Query CPU/thermal zone temperature via WMI if accessible."""
    try:
        output = subprocess.check_output(
            [
                "powershell",
                "-NoProfile",
                "-Command",
                "(Get-CimInstance -Namespace root/WMI -ClassName MSAcpi_ThermalZoneTemperature -ErrorAction Stop | Select-Object -First 1).CurrentTemperature",
            ],
            stderr=subprocess.DEVNULL,
            creationflags=subprocess.CREATE_NO_WINDOW,
            timeout=1.5,
            text=True,
        ).strip()
        if not output:
            return None
        return (float(output) / 10.0) - 273.15
    except Exception:
        return None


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


def send_media_key(vk: int) -> None:
    """Send global media key (Play/Pause, Next, Prev)."""
    user32.keybd_event(vk, 0, 0, 0)
    user32.keybd_event(vk, 0, KEYEVENTF_KEYUP, 0)


def measure_ping_ms() -> Optional[int]:
    """Measure TCP latency to 1.1.1.1:443 in ms."""
    try:
        t0 = time.monotonic()
        with socket.create_connection(("1.1.1.1", 443), timeout=1.5):
            return int((time.monotonic() - t0) * 1000)
    except Exception:
        return None


def query_rtss_fps() -> Optional[int]:
    """Read live in-game FPS from RTSSSharedMemoryV2 if RivaTuner is running."""
    try:
        mm = mmap.mmap(-1, 4096, tagname="RTSSSharedMemoryV2", access=mmap.ACCESS_READ)
        try:
            sig, ver, app_entry_size, app_arr_offset, app_arr_size = struct.unpack_from("<5I", mm, 0)
            if sig != 0x52545353 or ver < 0x00020000:
                return None
            for i in range(min(app_arr_size, 16)):
                off = app_arr_offset + i * app_entry_size
                if off + 280 > len(mm):
                    break
                pid = struct.unpack_from("<I", mm, off)[0]
                if pid == 0:
                    continue
                # dwTime0, dwTime1, dwFrames at offset 264..276
                t0, t1, frames = struct.unpack_from("<3I", mm, off + 264)
                if t1 > t0 and frames > 0:
                    fps = int(round(frames * 1000.0 / (t1 - t0)))
                    if 1 <= fps <= 1000:
                        return fps
            return None
        finally:
            mm.close()
    except Exception:
        return None


REG_RUN_PATH = r"Software\Microsoft\Windows\CurrentVersion\Run"
REG_APP_NAME = "GameLapOverlay"


def is_autostart_enabled() -> bool:
    try:
        with winreg.OpenKey(winreg.HKEY_CURRENT_USER, REG_RUN_PATH, 0, winreg.KEY_READ) as key:
            winreg.QueryValueEx(key, REG_APP_NAME)
            return True
    except Exception:
        return False


def set_autostart(enabled: bool) -> None:
    with winreg.OpenKey(winreg.HKEY_CURRENT_USER, REG_RUN_PATH, 0, winreg.KEY_SET_VALUE) as key:
        if enabled:
            py_exe = sys.executable.replace("python.exe", "pythonw.exe")
            script = os.path.abspath(__file__)
            winreg.SetValueEx(key, REG_APP_NAME, 0, winreg.REG_SZ, f'"{py_exe}" "{script}"')
        else:
            try:
                winreg.DeleteValue(key, REG_APP_NAME)
            except FileNotFoundError:
                pass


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
    mb = bytes_per_sec / (1024.0 * 1024.0)
    if mb >= 1.0:
        return f"{mb:.1f}M"
    return f"{bytes_per_sec / 1024.0:.0f}K"


def _find_ollama_exe() -> str:
    local_app = os.environ.get("LOCALAPPDATA", "")
    candidate = os.path.join(local_app, "Programs", "Ollama", "ollama.exe")
    return candidate if os.path.isfile(candidate) else "ollama"


def _ensure_ollama_running() -> Optional[str]:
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
    """Evaluate system health with exact process-aware diagnostics."""
    procs = []
    for p in psutil.process_iter(["name", "memory_percent"]):
        try:
            procs.append(p.info)
        except Exception:
            pass
    top_procs = sorted(procs, key=lambda x: x.get("memory_percent") or 0, reverse=True)
    top_str = (
        f"{top_procs[0]['name']} ({top_procs[0].get('memory_percent', 0):.0f}% RAM)"
        if top_procs
        else "N/A"
    )

    cpu = psutil.cpu_percent(interval=None)
    ram = psutil.virtual_memory().percent
    nv = query_nvidia_gpu()

    issues = []
    if nv and nv.temp_c is not None and nv.temp_c >= 85:
        issues.append(f"GPU hot ({nv.temp_c:.0f}C)")
    if ram >= 80:
        issues.append(f"High RAM ({ram:.0f}%) - top: {top_str}")
    if cpu >= 85:
        issues.append(f"CPU heavy ({cpu:.0f}%)")
    if nv and cpu >= 85 and nv.load_pct < 60:
        issues.append("CPU bottleneck")

    if issues:
        issue_html = " • ".join(f"<span style='color:#f85149'><b>{i}</b></span>" for i in issues)
        return f"{issue_html} <span style='color:#94a3b8'>(CPU {cpu:.0f}%, RAM {ram:.0f}%)</span>"
    return (
        f"<span style='color:#34d399'><b>System Healthy</b></span> "
        f"<span style='color:#cbd5e1'>— CPU {cpu:.0f}%, RAM {ram:.0f}%</span>"
        + (f"<span style='color:#cbd5e1'>, GPU {nv.load_pct:.0f}% ({nv.temp_c:.0f}°C)</span>" if nv and nv.temp_c is not None else "")
        + f"<span style='color:#94a3b8'> • Top RAM: {top_str}</span>"
    )


class VectorIcon(QWidget):
    """Crisp 14x14 anti-aliased vector icon for HUD metrics."""

    def __init__(self, kind: str, color: str = "#94a3b8", parent: Optional[QWidget] = None) -> None:
        super().__init__(parent)
        self.kind = kind
        self.color = QColor(color)
        self.setFixedSize(14, 14)

    def paintEvent(self, _event) -> None:
        p = QPainter(self)
        p.setRenderHint(QPainter.Antialiasing)
        pen = QPen(self.color, 1.3, Qt.SolidLine, Qt.RoundCap, Qt.RoundJoin)
        p.setPen(pen)
        p.setBrush(Qt.NoBrush)

        if self.kind == "cpu":
            p.drawRoundedRect(QRectF(3.5, 3.5, 7, 7), 1.5, 1.5)
            p.drawRect(QRectF(5.5, 5.5, 3, 3))
            for pos in (5, 9):
                p.drawLine(pos, 1, pos, 3)
                p.drawLine(pos, 11, pos, 13)
                p.drawLine(1, pos, 3, pos)
                p.drawLine(11, pos, 13, pos)
        elif self.kind == "ram":
            p.drawRoundedRect(QRectF(1.5, 4, 11, 6), 1.2, 1.2)
            for x in (4, 7, 10):
                p.drawLine(x, 5.5, x, 8.5)
        elif self.kind == "gpu":
            p.drawRoundedRect(QRectF(1.5, 3, 11, 8), 1.5, 1.5)
            p.drawEllipse(QRectF(4.5, 4.5, 5, 5))
        elif self.kind == "bat":
            p.drawRoundedRect(QRectF(1.5, 4, 9.5, 6), 1.2, 1.2)
            p.drawLine(12, 5.5, 12, 8.5)
            p.setBrush(self.color)
            p.drawRect(QRectF(3, 5.5, 5.5, 3))
        elif self.kind == "net":
            p.drawLine(7, 2, 7, 11)
            p.drawLine(4, 8, 7, 11)
            p.drawLine(10, 8, 7, 11)


class SpotifyLogo(QWidget):
    """Crisp anti-aliased Spotify logo widget."""

    def __init__(self, parent: Optional[QWidget] = None) -> None:
        super().__init__(parent)
        self.setFixedSize(16, 16)

    def paintEvent(self, _event) -> None:
        p = QPainter(self)
        p.setRenderHint(QPainter.Antialiasing)
        p.setBrush(QColor("#1db954"))
        p.setPen(Qt.NoPen)
        p.drawEllipse(1, 1, 14, 14)

        pen = QPen(QColor("#0b0f14"), 1.5, Qt.SolidLine, Qt.RoundCap)
        p.setPen(pen)
        p.drawArc(QRectF(3.5, 4.5, 9, 7), 35 * 16, 110 * 16)
        pen.setWidthF(1.3)
        p.setPen(pen)
        p.drawArc(QRectF(4.2, 6.8, 7.6, 5.5), 35 * 16, 110 * 16)
        pen.setWidthF(1.1)
        p.setPen(pen)
        p.drawArc(QRectF(5.0, 9.0, 6.0, 4.0), 35 * 16, 110 * 16)


class CockpitHud(QWidget):
    """Full-screen transparent Sci-Fi Cockpit HUD (Elite Dangerous style)."""

    def __init__(self) -> None:
        super().__init__()
        self.setWindowFlags(
            Qt.FramelessWindowHint | Qt.WindowStaysOnTopHint | Qt.Tool
        )
        self.setAttribute(Qt.WA_TranslucentBackground)
        self.setAttribute(Qt.WA_TransparentForMouseEvents)
        self.cpu = 0.0
        self.ram = 0.0
        self.gpu = 0.0
        self.gpu_temp = 0.0
        self.bat = ""
        self.net = ""
        self.song = ""
        self.procs: List[str] = []

    def update_data(
        self,
        cpu: float,
        ram: float,
        gpu: float,
        gpu_temp: float,
        bat: str,
        net: str,
        song: str,
        procs: List[str],
    ) -> None:
        self.cpu = cpu
        self.ram = ram
        self.gpu = gpu
        self.gpu_temp = gpu_temp
        self.bat = bat
        self.net = net
        self.song = song
        self.procs = procs
        self.update()

    def _draw_panel(self, p: QPainter, x: int, y: int, w: int, h: int, title: str) -> None:
        c = 10  # 45-degree chamfered corner
        poly = QPolygonF([
            QPointF(x + c, y),
            QPointF(x + w, y),
            QPointF(x + w, y + h - c),
            QPointF(x + w - c, y + h),
            QPointF(x, y + h),
            QPointF(x, y + c),
        ])
        p.setBrush(QColor(10, 14, 22, 195))
        p.setPen(QPen(QColor(0, 229, 255, 75), 1))
        p.drawPolygon(poly)

        # Bright L-shaped corner brackets
        p.setPen(QPen(QColor(0, 229, 255, 240), 2))
        p.drawLine(x + c, y, x + c + 14, y)
        p.drawLine(x, y + c, x, y + c + 14)
        p.drawLine(x + w - 14, y + h, x + w - c, y + h)
        p.drawLine(x + w, y + h - c - 14, x + w, y + h - c)

        # Header divider + tracked uppercase label
        p.setPen(QPen(QColor(0, 229, 255, 90), 1))
        p.drawLine(x + 8, y + 23, x + w - 8, y + 23)
        p.setFont(QFont("Consolas", 9, QFont.Bold))
        p.setPen(QColor("#8aa4b8"))
        p.drawText(x + 14, y + 16, title)

    def _draw_segments(self, p: QPainter, x: int, y: int, pct: float, label: str) -> None:
        p.setFont(QFont("Consolas", 9, QFont.Bold))
        p.setPen(QColor("#cffafe"))
        p.drawText(x, y, label)
        segs = 14
        filled = int(round(max(0.0, min(100.0, pct)) / 100.0 * segs))
        for i in range(segs):
            if i < filled:
                col = QColor("#a855f7") if i < 4 else QColor("#22d3ee")
            else:
                col = QColor(34, 211, 238, 40)
            p.fillRect(x + 115 + i * 11, y - 9, 8, 10, col)

    def _draw_vert_bars(self, p: QPainter, x: int, y: int, pct: float, label: str) -> None:
        segs = 8
        filled = int(round(max(0.0, min(100.0, pct)) / 100.0 * segs))
        for i in range(segs):
            row_y = y + (segs - 1 - i) * 9
            col = QColor("#22d3ee") if i < filled else QColor(34, 211, 238, 35)
            p.fillRect(x, row_y, 20, 6, col)
        p.setFont(QFont("Consolas", 8, QFont.Bold))
        p.setPen(QColor("#67e8f9"))
        p.drawText(x - 1, y + segs * 9 + 12, label)

    def paintEvent(self, _event) -> None:
        p = QPainter(self)
        p.setRenderHint(QPainter.Antialiasing)
        w, h = self.width(), self.height()
        cx, cy = w // 2, h // 2

        # Horizontal horizon tick line
        p.setPen(QPen(QColor(34, 211, 238, 55), 1))
        p.drawLine(80, cy, w - 80, cy)
        for tx in range(120, w - 100, 90):
            p.drawLine(tx, cy - 8, tx, cy + 8)

        # Center sci-fi cockpit arcs & reticle
        p.setPen(QPen(QColor(34, 211, 238, 185), 2.5))
        p.drawArc(cx - 240, cy - 210, 480, 420, 145 * 16, 70 * 16)
        p.drawArc(cx - 240, cy - 210, 480, 420, -35 * 16, 70 * 16)
        p.setFont(QFont("Consolas", 8, QFont.Bold))
        p.setPen(QColor("#67e8f9"))
        p.drawText(cx + 215, cy - 125, "■ PRIMARY 2")
        p.drawText(cx + 215, cy + 135, "D - SCANNER")

        p.setPen(QPen(QColor(34, 211, 238, 130), 1.4))
        p.drawEllipse(cx - 38, cy - 38, 76, 76)
        p.drawLine(cx - 52, cy, cx - 18, cy)
        p.drawLine(cx + 18, cy, cx + 52, cy)

        # Top-Left: Angled COMMS (Spotify)
        comms_poly = QPolygonF([
            QPointF(28, 20),
            QPointF(340, 42),
            QPointF(340, 94),
            QPointF(28, 72),
        ])
        p.setBrush(QColor(10, 14, 22, 185))
        p.setPen(QPen(QColor(0, 229, 255, 180), 1.5))
        p.drawPolygon(comms_poly)
        p.setFont(QFont("Consolas", 9, QFont.Bold))
        p.setPen(QColor("#22d3ee"))
        p.drawText(40, 42, "COMMS // SPOTIFY")
        p.setFont(QFont("Consolas", 9))
        p.setPen(QColor("#a5f3fc"))
        p.drawText(40, 68, f"> {self.song or 'No active track'}")

        # Top-Right: Angled INFO (Network & Hotkeys)
        info_poly = QPolygonF([
            QPointF(w - 340, 42),
            QPointF(w - 28, 20),
            QPointF(w - 28, 94),
            QPointF(w - 340, 112),
        ])
        p.setBrush(QColor(10, 14, 22, 185))
        p.setPen(QPen(QColor(0, 229, 255, 180), 1.5))
        p.drawPolygon(info_poly)
        p.setFont(QFont("Consolas", 9, QFont.Bold))
        p.setPen(QColor("#22d3ee"))
        p.drawText(w - 326, 62, "INFO")
        p.setFont(QFont("Consolas", 9))
        p.setPen(QColor("#a5f3fc"))
        p.drawText(w - 326, 84, f"> NET: {self.net or 'N/A'}")
        p.drawText(w - 326, 102, "> Ctrl+F12: Close HUD")

        # Bottom-Left: SYSTEM TELEMETRY (Distance/Speed style)
        self._draw_panel(p, 28, h - 185, 310, 155, "GAMELAP // TELEMETRY")
        self._draw_segments(p, 40, h - 135, self.cpu, f"CPU  {self.cpu:4.0f}%")
        self._draw_segments(p, 40, h - 110, self.ram, f"RAM  {self.ram:4.0f}%")
        self._draw_segments(p, 40, h - 85, self.gpu, f"GPU  {self.gpu:4.0f}%")
        p.setFont(QFont("Consolas", 9, QFont.Bold))
        p.setPen(QColor("#67e8f9"))
        p.drawText(40, h - 48, f"PWR: {self.bat or 'AC'}   TEMP: {self.gpu_temp:.0f}°C")

        # Bottom-Center: Circular Radar / Thermal Ring
        rcx, rcy = cx, h - 105
        p.setBrush(QColor(8, 16, 24, 150))
        p.setPen(QPen(QColor(34, 211, 238, 210), 2.5))
        p.drawEllipse(rcx - 95, rcy - 65, 190, 130)
        p.setPen(QPen(QColor(34, 211, 238, 80), 1))
        p.drawEllipse(rcx - 60, rcy - 40, 120, 80)
        p.drawLine(rcx - 95, rcy, rcx + 95, rcy)
        p.drawLine(rcx, rcy - 65, rcx, rcy + 65)
        p.setFont(QFont("Consolas", 10, QFont.Bold))
        p.setPen(QColor("#22d3ee"))
        p.drawText(rcx - 145, rcy - 50, f"{self.cpu:.0f}%")
        p.drawText(rcx + 105, rcy - 50, f"{self.gpu_temp:.0f}°C")

        # Bottom-Right: SYS / ENG / WEP + Top Processes
        self._draw_panel(p, w - 378, h - 185, 350, 155, "SYS // ENG // WEP")
        self._draw_vert_bars(p, w - 364, h - 145, self.cpu, "CPU")
        self._draw_vert_bars(p, w - 332, h - 145, self.gpu, "GPU")
        self._draw_vert_bars(p, w - 300, h - 145, self.ram, "RAM")
        p.setFont(QFont("Consolas", 8))
        p.setPen(QColor("#cffafe"))
        for idx, line in enumerate(self.procs[:5]):
            p.drawText(w - 258, h - 135 + idx * 20, line)


class GameOverlay(QWidget):
    def __init__(self) -> None:
        super().__init__()
        self.setWindowFlags(
            Qt.FramelessWindowHint | Qt.WindowStaysOnTopHint | Qt.Tool
        )
        self.setAttribute(Qt.WA_TranslucentBackground)
        self._load_position()

        self.visible_state = True
        self.click_through = True
        self.expanded = False
        self._f6_down = False
        self._f7_down = False
        self._f8_down = False
        self._f9_down = False
        self._f10_down = False
        self._f11_down = False
        self._f12_down = False
        self._drag_pos: Optional[QPoint] = None

        self._lock = threading.Lock()
        self._snapshot = MetricsSnapshot()
        self._eval_context = ""
        self._ai_note = ""
        self._ai_note_expires = 0.0
        self._stop_event = threading.Event()

        self._build_ui()
        self._build_tray()
        self.cockpit = CockpitHud()
        self.show()
        self._apply_click_through(True)

        self._worker = threading.Thread(target=self._metrics_loop, daemon=True)
        self._worker.start()

        self._hotkey_timer = QTimer(self)
        self._hotkey_timer.timeout.connect(self._poll_hotkeys)
        self._hotkey_timer.start(50)

        self._ui_timer = QTimer(self)
        self._ui_timer.timeout.connect(self._refresh_ui)
        self._ui_timer.start(250)

    def _build_ui(self) -> None:
        outer = QVBoxLayout(self)
        outer.setContentsMargins(0, 0, 0, 0)

        self.card = QFrame(self)
        self.card.setObjectName("card")
        outer.addWidget(self.card)

        card_layout = QVBoxLayout(self.card)
        card_layout.setContentsMargins(12, 8, 12, 8)
        card_layout.setSpacing(5)

        top_row = QHBoxLayout()
        top_row.setSpacing(6)
        self.dot_lbl = QLabel("●", self.card)
        self.dot_lbl.setStyleSheet("color: #34d399; font-size: 10px; background: transparent;")
        top_row.addWidget(self.dot_lbl, 0, Qt.AlignVCenter)

        self.compact_row = QWidget(self.card)
        self.compact_row.setStyleSheet("background: transparent;")
        c_layout = QHBoxLayout(self.compact_row)
        c_layout.setContentsMargins(0, 0, 0, 0)
        c_layout.setSpacing(10)

        self.chip_labels: dict[str, QLabel] = {}
        for kind, color in (
            ("cpu", "#38bdf8"),
            ("ram", "#a78bfa"),
            ("gpu", "#34d399"),
            ("bat", "#fbbf24"),
            ("net", "#94a3b8"),
        ):
            chip = QWidget(self.compact_row)
            chip.setStyleSheet("background: transparent;")
            ch_l = QHBoxLayout(chip)
            ch_l.setContentsMargins(0, 0, 0, 0)
            ch_l.setSpacing(4)
            ch_l.addWidget(VectorIcon(kind, color, chip))
            lbl = QLabel("--", chip)
            lbl.setStyleSheet(
                "color: #f8fafc; font-family: 'Cascadia Mono', 'Consolas'; font-size: 12px; font-weight: 600; background: transparent;"
            )
            ch_l.addWidget(lbl)
            self.chip_labels[kind] = lbl
            c_layout.addWidget(chip)

        top_row.addWidget(self.compact_row)

        self.stats_lbl = QLabel(self._snapshot.text, self.card)
        self.stats_lbl.setWordWrap(True)
        self.stats_lbl.setMaximumWidth(540)
        self.stats_lbl.setStyleSheet(
            "color: #f8fafc; font-family: 'Cascadia Mono', 'Consolas'; font-size: 12px; font-weight: 600; background: transparent;"
        )
        self.stats_lbl.hide()
        top_row.addWidget(self.stats_lbl)
        card_layout.addLayout(top_row)

        self.spotify_row = QWidget(self.card)
        self.spotify_row.setStyleSheet("background: transparent;")
        sp_layout = QHBoxLayout(self.spotify_row)
        sp_layout.setContentsMargins(0, 2, 0, 0)
        sp_layout.setSpacing(8)

        sp_layout.addWidget(SpotifyLogo(self.spotify_row))

        self.spotify_lbl = QLabel("", self.spotify_row)
        self.spotify_lbl.setStyleSheet(
            "color: #1db954; font-family: 'Segoe UI', 'Consolas'; font-size: 11px; font-weight: 600; background: transparent;"
        )
        sp_layout.addWidget(self.spotify_lbl)

        self.sp_bar = QProgressBar(self.spotify_row)
        self.sp_bar.setFixedSize(72, 4)
        self.sp_bar.setRange(0, 0)
        self.sp_bar.setTextVisible(False)
        self.sp_bar.setStyleSheet(
            "QProgressBar { background: rgba(255,255,255,0.12); border-radius: 2px; border: none; }"
            "QProgressBar::chunk { background: #1db954; border-radius: 2px; }"
        )
        sp_layout.addWidget(self.sp_bar)
        sp_layout.addStretch()

        self.spotify_row.hide()
        card_layout.addWidget(self.spotify_row)

        self.ai_lbl = QLabel("", self.card)
        self.ai_lbl.setTextFormat(Qt.RichText)
        self.ai_lbl.setWordWrap(True)
        self.ai_lbl.setMaximumWidth(540)
        self.ai_lbl.setStyleSheet(
            "color: #e2e8f0; font-family: 'Segoe UI'; font-size: 11px; background: transparent;"
        )
        self.ai_lbl.hide()
        card_layout.addWidget(self.ai_lbl)

        self._set_card_style("#34d399")

    def _load_position(self) -> None:
        try:
            with open(CONFIG_PATH, "r", encoding="utf-8") as f:
                data = json.load(f)
            self.move(int(data.get("x", 14)), int(data.get("y", 14)))
        except Exception:
            self.move(14, 14)

    def _save_position(self) -> None:
        try:
            pos = self.pos()
            with open(CONFIG_PATH, "w", encoding="utf-8") as f:
                json.dump({"x": pos.x(), "y": pos.y()}, f)
        except Exception:
            pass

    def _build_tray(self) -> None:
        pix = QPixmap(16, 16)
        pix.fill(Qt.transparent)
        p = QPainter(pix)
        p.setRenderHint(QPainter.Antialiasing)
        p.setBrush(QColor("#34d399"))
        p.setPen(Qt.NoPen)
        p.drawEllipse(2, 2, 12, 12)
        p.end()

        self.tray = QSystemTrayIcon(QIcon(pix), self)
        menu = QMenu()
        act_toggle = QAction("Show / Hide (F9)", self)
        act_toggle.triggered.connect(self._toggle_visible)
        act_expand = QAction("Compact / Expanded (F12)", self)
        act_expand.triggered.connect(self._toggle_expanded)
        act_drag = QAction("Lock / Drag (F10)", self)
        act_drag.triggered.connect(self._toggle_drag)
        act_autostart = QAction("Auto-Start with Windows", self)
        act_autostart.setCheckable(True)
        act_autostart.setChecked(is_autostart_enabled())
        act_autostart.triggered.connect(set_autostart)
        act_quit = QAction("Quit", self)
        act_quit.triggered.connect(QApplication.quit)
        menu.addAction(act_toggle)
        menu.addAction(act_expand)
        menu.addAction(act_drag)
        menu.addAction(act_autostart)
        menu.addSeparator()
        menu.addAction(act_quit)
        self.tray.setContextMenu(menu)
        self.tray.setToolTip("GameLap Overlay")
        self.tray.show()

    def _toggle_visible(self) -> None:
        self.visible_state = not self.visible_state
        if self.visible_state:
            self.show()
            self._apply_click_through(self.click_through)
        else:
            self.hide()

    def _toggle_expanded(self) -> None:
        self.expanded = not self.expanded
        if self.expanded:
            screen = QApplication.primaryScreen().geometry()
            self.cockpit.setGeometry(screen)
            self.cockpit.show()
            self.hide()
        else:
            self.cockpit.hide()
            self.show()

    def _toggle_drag(self) -> None:
        self.click_through = not self.click_through
        self._apply_click_through(self.click_through)

    def _set_card_style(self, border_color: str) -> None:
        self.card.setStyleSheet(
            f"#card {{ background-color: rgba(11, 15, 20, 225); "
            f"border: 1.5px solid {border_color}; border-radius: 12px; }}"
        )

    def _apply_click_through(self, enabled: bool) -> None:
        hwnd = int(self.winId())
        style = user32.GetWindowLongW(hwnd, GWL_EXSTYLE)
        if enabled:
            style |= WS_EX_LAYERED | WS_EX_TRANSPARENT
        else:
            style &= ~WS_EX_TRANSPARENT
            style |= WS_EX_LAYERED
        user32.SetWindowLongW(hwnd, GWL_EXSTYLE, style)

    def mousePressEvent(self, event) -> None:
        if not self.click_through and event.button() == Qt.LeftButton:
            self._drag_pos = event.globalPosition().toPoint() - self.frameGeometry().topLeft()

    def mouseMoveEvent(self, event) -> None:
        if not self.click_through and self._drag_pos is not None:
            self.move(event.globalPosition().toPoint() - self._drag_pos)

    def mouseReleaseEvent(self, event) -> None:
        if not self.click_through and event.button() == Qt.LeftButton:
            self._save_position()

    def _poll_hotkeys(self) -> None:
        ctrl = bool(user32.GetAsyncKeyState(VK_CONTROL) & 0x8000)

        f6 = ctrl and bool(user32.GetAsyncKeyState(VK_F6) & 0x8000)
        if f6 and not self._f6_down:
            send_media_key(VK_MEDIA_PREV_TRACK)
        self._f6_down = f6

        f7 = ctrl and bool(user32.GetAsyncKeyState(VK_F7) & 0x8000)
        if f7 and not self._f7_down:
            send_media_key(VK_MEDIA_NEXT_TRACK)
        self._f7_down = f7

        f8 = ctrl and bool(user32.GetAsyncKeyState(VK_F8) & 0x8000)
        if f8 and not self._f8_down:
            send_media_key(VK_MEDIA_PLAY_PAUSE)
        self._f8_down = f8

        f9 = ctrl and bool(user32.GetAsyncKeyState(VK_F9) & 0x8000)
        if f9 and not self._f9_down:
            self._toggle_visible()
        self._f9_down = f9

        f10 = ctrl and bool(user32.GetAsyncKeyState(VK_F10) & 0x8000)
        if f10 and not self._f10_down and self.visible_state:
            self._toggle_drag()
        self._f10_down = f10

        f11 = ctrl and bool(user32.GetAsyncKeyState(VK_F11) & 0x8000)
        if f11 and not self._f11_down and self.visible_state:
            threading.Thread(target=self._run_ai_eval, daemon=True).start()
        self._f11_down = f11

        f12 = ctrl and bool(user32.GetAsyncKeyState(VK_F12) & 0x8000)
        if f12 and not self._f12_down and self.visible_state:
            self._toggle_expanded()
        self._f12_down = f12

    def _run_ai_eval(self) -> None:
        with self._lock:
            self._ai_note = "[AI] ..."
            self._ai_note_expires = time.monotonic() + 60.0
            summary = self._eval_context or self._snapshot.text
        result = query_ollama_eval(summary)
        with self._lock:
            self._ai_note = f"[AI] {result}"
            self._ai_note_expires = time.monotonic() + 60.0

    def _metrics_loop(self) -> None:
        psutil.cpu_percent(interval=None)
        last_net = psutil.net_io_counters()
        last_net_time = time.monotonic()
        last_song: Optional[str] = None
        song_start = time.monotonic()
        paused_elapsed = 0.0
        last_ping_time = 0.0
        ping_ms: Optional[int] = None
        last_cpu_temp_time = 0.0
        cpu_temp: Optional[float] = None

        while not self._stop_event.is_set():
            cpu_pct = psutil.cpu_percent(interval=None)
            cpu_freq = psutil.cpu_freq()
            ghz = f"{cpu_freq.current / 1000:.1f}G" if cpu_freq else ""
            mem = psutil.virtual_memory()
            nv = query_nvidia_gpu()

            now = time.monotonic()
            if now - last_ping_time >= 5.0:
                ping_ms = measure_ping_ms()
                last_ping_time = now
            if now - last_cpu_temp_time >= 3.0:
                cpu_temp = query_cpu_temp_c()
                last_cpu_temp_time = now
            dt = max(now - last_net_time, 0.1)
            net = psutil.net_io_counters()
            dl = format_rate_short((net.bytes_recv - last_net.bytes_recv) / dt)
            ul = format_rate_short((net.bytes_sent - last_net.bytes_sent) / dt)
            last_net = net
            last_net_time = now

            bat = psutil.sensors_battery()
            bat_str = ""
            if bat is not None:
                plug = "AC" if bat.power_plugged else "BAT"
                bat_str = f"{plug} {bat.percent:.0f}%"

            song = query_spotify_song()
            spotify_line = ""
            spotify_pct = 0
            if song:
                if song != last_song:
                    last_song = song
                    song_start = time.monotonic()
                    paused_elapsed = 0.0
                elif paused_elapsed > 0.0:
                    song_start = time.monotonic() - paused_elapsed
                    paused_elapsed = 0.0
                elapsed = int(time.monotonic() - song_start)
                mins, secs = divmod(elapsed, 60)
                spotify_pct = min(100, int((elapsed % 210) / 210.0 * 100))
                short_song = song if len(song) <= 32 else song[:29] + "..."
                spotify_line = f"{short_song}  [{mins}:{secs:02d}]"
            else:
                if last_song is not None and paused_elapsed == 0.0:
                    paused_elapsed = time.monotonic() - song_start

            if self.expanded:
                ram_used = mem.used / (1024 ** 3)
                ram_tot = mem.total / (1024 ** 3)
                lines = [
                    f"CPU : {cpu_pct:5.1f}%  ({ghz or 'N/A'})",
                    f"RAM : {mem.percent:5.1f}%  ({ram_used:.1f}/{ram_tot:.1f} GB)",
                ]
                if nv:
                    t = f"  {nv.temp_c:.0f}°C" if nv.temp_c is not None else ""
                    lines.append(f"GPU : {nv.load_pct:5.1f}%{t}")
                if bat_str:
                    lines.append(bat_str)
                lines.append(f"NET : ↓{dl}  ↑{ul}")
                lines.append("── Top Processes ──")
                procs = []
                for p in psutil.process_iter(["name", "memory_percent"]):
                    try:
                        procs.append(p.info)
                    except Exception:
                        pass
                for p in sorted(procs, key=lambda x: x.get("memory_percent") or 0, reverse=True)[:5]:
                    lines.append(f"  {p['name'][:18]:18s} {p.get('memory_percent', 0):4.1f}% RAM")
                lines.append("F8:Spotify | F10:Drag | F11:AI | F12:Compact")
                text = "\n".join(lines)
            else:
                parts = [
                    f"CPU {cpu_pct:.0f}% {ghz}".strip(),
                    f"RAM {mem.percent:.0f}%",
                ]
                if nv:
                    t = f" {nv.temp_c:.0f}°" if nv.temp_c is not None else ""
                    parts.append(f"GPU {nv.load_pct:.0f}%{t}")
                fps = query_rtss_fps()
                if fps is not None:
                    parts.append(f"{fps} FPS")
                if bat_str:
                    parts.append(bat_str)
                parts.append(f"↓{dl}")
                if ping_ms is not None:
                    parts.append(f"{ping_ms}ms")
                text = "  •  ".join(parts)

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
                ai_line = self._ai_note
                if ai_line and self.expanded:
                    text = f"{text}\n{ai_line}"
                cpu_temp_str = f" {cpu_temp:.0f}°" if cpu_temp is not None else ""
                chips = {
                    "cpu": f"{cpu_pct:.0f}% {ghz}{cpu_temp_str}".strip(),
                    "ram": f"{mem.percent:.0f}%",
                    "gpu": f"{nv.load_pct:.0f}% {nv.temp_c:.0f}°" if (nv and nv.temp_c is not None) else (f"{nv.load_pct:.0f}%" if nv else "N/A"),
                    "bat": bat_str or "AC",
                    "net": f"{dl}" + (f" {ping_ms}ms" if ping_ms is not None else ""),
                }
                self._snapshot = MetricsSnapshot(
                    text=text,
                    chips=chips,
                    ai_line=ai_line,
                    spotify_text=spotify_line,
                    spotify_pct=spotify_pct,
                    status_color=color,
                )

            self._stop_event.wait(1.0)

    def _refresh_ui(self) -> None:
        with self._lock:
            snap = self._snapshot
        if self.expanded:
            gpu_pct = 0.0
            gpu_temp = 0.0
            if snap.chips and "gpu" in snap.chips:
                g_parts = snap.chips["gpu"].replace("%", "").replace("°", "").split()
                if g_parts:
                    try:
                        gpu_pct = float(g_parts[0])
                        if len(g_parts) > 1:
                            gpu_temp = float(g_parts[1])
                    except ValueError:
                        pass
            proc_lines = [
                l.strip()
                for l in snap.text.splitlines()
                if l.startswith("  ") and "RAM" in l
            ][:5]
            self.cockpit.update_data(
                cpu=psutil.cpu_percent(interval=None),
                ram=psutil.virtual_memory().percent,
                gpu=gpu_pct,
                gpu_temp=gpu_temp,
                bat=snap.chips.get("bat", "") if snap.chips else "",
                net=snap.chips.get("net", "") if snap.chips else "",
                song=snap.spotify_text,
                procs=proc_lines,
            )
        self.compact_row.show()
        self.stats_lbl.hide()

        if snap.ai_line:
            self.ai_lbl.setText(snap.ai_line)
            self.ai_lbl.show()
        else:
            self.ai_lbl.hide()
        if snap.chips:
            for k, val in snap.chips.items():
                if k in self.chip_labels:
                    self.chip_labels[k].setText(val)
        self.dot_lbl.setStyleSheet(
            f"color: {snap.status_color}; font-size: 10px; background: transparent;"
        )
        border = "#38bdf8" if not self.click_through else snap.status_color
        self._set_card_style(border)

        if snap.spotify_text:
            self.spotify_lbl.setText(snap.spotify_text)
            self.sp_bar.setValue(snap.spotify_pct)
            self.spotify_row.show()
        else:
            self.spotify_row.hide()
        self.adjustSize()


if __name__ == "__main__":
    signal.signal(signal.SIGINT, lambda *_: QApplication.quit())
    app = QApplication(sys.argv)
    hud = GameOverlay()
    sys.exit(app.exec())
