import os
from pathlib import Path
import sys

sys.path.insert(0, str(Path(__file__).resolve().parent.parent / "python"))
from wirefetch import WirefetchSidecar

api_key = os.getenv("YUKI_API_KEY", "").strip() or os.getenv("WIREFETCH_API_KEY", "").strip()
if not api_key:
    raise SystemExit("Set YUKI_API_KEY in environment or .env before running.")

with WirefetchSidecar(api_key=api_key, concurrency=4, cache_mb=64) as wf:
    audio_path = wf.download_file("kJQP7kiw5Fk", "./downloads/song.m4a", media_type="audio")
    print(f"Downloaded audio to {audio_path} ({audio_path.stat().st_size} bytes)")
