"""Zero-dependency Python bridge for the Pure Rust `yuki-turbo` loopback daemon.

Allows Python bots (YukkiMusic, AloneMusic, Pyrogram/PyTgCalls) on VPS or Heroku
to route downloads through Rust's HTTP/2 Keep-Alive pool, cached DNS, and parallel Range engine.
"""

from __future__ import annotations

import os
import shutil
import socket
import subprocess
import time
import urllib.request
from pathlib import Path


def find_yuki_turbo_binary() -> str:
    env_bin = os.getenv("YUKI_TURBO_BIN", "").strip()
    if env_bin and Path(env_bin).exists():
        return env_bin
    pkg_root = Path(__file__).resolve().parent.parent
    candidates = [
        pkg_root / "native" / "yuki-turbo",
        pkg_root / "target" / "release" / "yuki-turbo",
    ]
    for cand in candidates:
        if cand.exists():
            return str(cand)
    which_bin = shutil.which("yuki-turbo")
    if which_bin:
        return which_bin
    raise FileNotFoundError("yuki-turbo Rust binary not found; build with `npm run build`.")


class YukiTurboSidecar:
    """Manages a local `yuki-turbo daemon` process on loopback (`127.0.0.1`)."""

    def __init__(
        self,
        api_key: str,
        base_url: str = "https://v3.yukiapi.site",
        host: str = "127.0.0.1",
        port: int = 8787,
        concurrency: int = 4,
        cache_mb: int = 64,
    ) -> None:
        self.api_key = api_key
        self.base_url = base_url
        self.host = host
        self.port = port
        self.concurrency = concurrency
        self.cache_mb = cache_mb
        self._proc: subprocess.Popen[str] | None = None

    @property
    def local_base_url(self) -> str:
        return f"http://{self.host}:{self.port}"

    def start(self, wait_timeout_sec: float = 5.0) -> str:
        if self._proc and self._proc.poll() is None:
            return self.local_base_url
        bin_path = find_yuki_turbo_binary()
        args = [
            bin_path,
            "daemon",
            "--addr",
            f"{self.host}:{self.port}",
            "--base-url",
            self.base_url,
            "--concurrency",
            str(self.concurrency),
            "--cache-mb",
            str(self.cache_mb),
        ]
        if self.api_key:
            args.extend(["--key", self.api_key])
        self._proc = subprocess.Popen(
            args,
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
            text=True,
        )
        deadline = time.monotonic() + wait_timeout_sec
        while time.monotonic() < deadline:
            try:
                with socket.create_connection((self.host, self.port), timeout=0.2):
                    return self.local_base_url
            except OSError:
                time.sleep(0.05)
        raise TimeoutError(f"yuki-turbo daemon did not open {self.host}:{self.port} in {wait_timeout_sec}s")

    def download_file(self, video_id: str, dest_path: str, media_type: str = "audio", quality: str = "") -> Path:
        out = Path(dest_path)
        out.parent.mkdir(parents=True, exist_ok=True)
        q_part = f"&quality={quality}" if quality else ""
        url = f"{self.local_base_url}/stream/{video_id}?type={media_type}{q_part}"
        with urllib.request.urlopen(url, timeout=60) as resp:
            out.write_bytes(resp.read())
        return out

    def stop(self) -> None:
        if self._proc and self._proc.poll() is None:
            self._proc.terminate()
            try:
                self._proc.wait(timeout=3)
            except subprocess.TimeoutExpired:
                self._proc.kill()
        self._proc = None

    def __enter__(self) -> "YukiTurboSidecar":
        self.start()
        return self

    def __exit__(self, *args: object) -> None:
        self.stop()
