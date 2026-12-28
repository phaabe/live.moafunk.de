#!/usr/bin/env python3
"""Starts the trial stack and fills AzuraCast with two weighted test playlists.

Every track is a sine tone of its own frequency, so trial.py can tell from the
audio alone which track (or the live show) a listener hears.
"""

from __future__ import annotations

import base64
import json
import subprocess
import time
import urllib.error
import urllib.request
from pathlib import Path
from typing import Any

HERE = Path(__file__).resolve().parent
RUN = HERE / ".run"
API = "http://127.0.0.1:18080/api"
API_KEY = "0123456789abcdef:0123456789abcdef0123456789abcdef"  # INIT_ADMIN_API_KEY
STATION = "moafunk_playlist"

BACKUP_HZ = 300
TRACK_SECONDS = 20
# Playlist name -> (weight, tone of each track in Hz)
PLAYLISTS = {
    "House": (6, [700, 760, 820]),
    "Ambient": (2, [1000, 1060, 1120]),
}
SCHEDULED = ("Morning", [1500, 1560])
LONG = ("Long", [1800])


def compose(*args: str) -> str:
    return subprocess.run(
        ["docker", "compose", *args], cwd=HERE, check=True, text=True, stdout=subprocess.PIPE
    ).stdout


def api(method: str, path: str, body: Any = None) -> Any:
    request = urllib.request.Request(
        API + path,
        method=method,
        data=None if body is None else json.dumps(body).encode(),
        headers={"X-API-Key": API_KEY, "Content-Type": "application/json"},
    )
    try:
        with urllib.request.urlopen(request, timeout=60) as response:
            return json.load(response)
    except urllib.error.HTTPError as error:
        raise RuntimeError(f"{method} {path}: {error.code} {error.read()[:600]!r}") from error


def tone(path: Path, hz: int, seconds: int, title: str) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    if path.exists():
        return
    subprocess.run(
        ["ffmpeg", "-hide_banner", "-loglevel", "error", "-f", "lavfi"]
        + ["-i", f"sine=frequency={hz}:sample_rate=44100:duration={seconds}", "-ac", "2"]
        + ["-metadata", f"title={title}", "-metadata", "artist=Trial", str(path)],
        check=True,
    )


def wait_for(what: str, ready: Any, seconds: int) -> None:
    deadline = time.monotonic() + seconds
    while time.monotonic() < deadline:
        try:
            if ready():
                return
        except (OSError, RuntimeError, subprocess.CalledProcessError):
            pass
        time.sleep(2)
    raise SystemExit(f"{what} was not ready after {seconds} s")


def main() -> None:
    RUN.mkdir(exist_ok=True)
    config = (HERE / "../prod/icecast.xml").read_text()
    for name in ("SOURCE", "RELAY", "ADMIN"):
        config = config.replace(f"CHANGE_ME_{name}", f"trial-icecast-{name.lower()}")
    (RUN / "icecast.xml").write_text(config)
    tone(RUN / "backup/backup.flac", BACKUP_HZ, 60, "Backup")

    compose("up", "-d")
    print("Waiting for AzuraCast (first start takes a few minutes)...")
    wait_for("AzuraCast", lambda: api("GET", "/status")["online"], 600)

    try:
        stations = api("GET", "/admin/stations")
    except RuntimeError:  # no admin yet: load the INIT_* admin and API key
        compose("exec", "-T", "azuracast", "azuracast_cli", "azuracast:setup:fixtures", "-n")
        stations = api("GET", "/admin/stations")
    if any(s["short_name"] == STATION for s in stations):
        print("Station exists already; nothing to set up.")
        return
    for station in stations:  # the demo station that comes with the fixtures
        api("DELETE", f"/admin/station/{station['id']}")

    api(
        "POST",
        "/admin/stations",
        {
            "name": "Moafunk Playlist",
            "short_name": STATION,
            "timezone": "Europe/Berlin",
            "frontend_type": "icecast",
            "backend_type": "liquidsoap",
            "frontend_config": {"port": 8000},
            "backend_config": {"dj_port": 8005, "crossfade_type": "none"},
            "enable_requests": False,
            "enable_streamers": False,
        },
    )
    station = f"/station/{STATION}"
    api("DELETE", f"{station}/playlist/{api('GET', f'{station}/playlists')[0]['id']}")  # empty default
    for mount in api("GET", f"{station}/mounts"):
        api("DELETE", f"{station}/mount/{mount['id']}")
    # FLAC between the two Liquidsoaps, so the playlist is not encoded twice.
    api(
        "POST",
        f"{station}/mounts",
        {
            "name": "/radio",
            "is_default": True,
            "enable_autodj": True,
            "autodj_format": "flac",
        },
    )

    for name, (weight, tones) in PLAYLISTS.items():
        add_playlist(station, name, tones, {"weight": weight, "order": "shuffle"})
    # With an empty queue AzuraCast plays a spoken error message. Use our file.
    subprocess.run(
        ["curl", "-fsS", "-o", "/dev/null", "-H", f"X-API-Key: {API_KEY}"]
        + ["-F", f"file=@{RUN / 'backup/backup.flac'}", f"{API}{station}/fallback"],
        check=True,
    )
    api("POST", f"{station}/restart")
    # This worker counts the stations when it starts. It found none, so it would
    # not fill the queue of the new station until its next restart.
    compose("exec", "-T", "azuracast", "supervisorctl", "restart", "php-nowplaying")
    print("Ready.  Listeners: http://localhost:18010/live.mp3")
    print("        AzuraCast: http://localhost:18080  (admin@example.com, see docker-compose.yml)")


def add_playlist(
    station: str, name: str, tones: list[int], options: dict[str, Any], track_seconds: int = TRACK_SECONDS
) -> int:
    playlist = api(
        "POST",
        f"{station}/playlists",
        {
            "name": name,
            "type": "default",
            "source": "songs",
            "is_enabled": True,
            **options,
        },
    )
    for hz in tones:
        path = RUN / f"tracks/{name.lower()}-{hz}.flac"
        tone(path, hz, track_seconds, f"{name} {hz}")
        media = api(
            "POST",
            f"{station}/files",
            {
                "path": f"{name.lower()}/{path.name}",
                "file": base64.b64encode(path.read_bytes()).decode(),
            },
        )
        api("PUT", f"{station}/file/{media['id']}", {"playlists": [playlist["id"]]})
    return int(playlist["id"])


if __name__ == "__main__":
    main()
