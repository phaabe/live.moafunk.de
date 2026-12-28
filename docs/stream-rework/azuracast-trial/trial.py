#!/usr/bin/env python3
"""Runs the trial checks against the stack that setup.py started.

python3 trial.py            # all checks, about 10 minutes
python3 trial.py live drop  # only these
"""

from __future__ import annotations

import signal
import subprocess
import sys
import time
from datetime import datetime, timedelta
from zoneinfo import ZoneInfo

import setup
from hear import Listener, Span, timeline

PUBLIC = "http://127.0.0.1:18010/live.mp3"
PREVIEW = "http://127.0.0.1:18010/test.mp3"
LIVE, SOUNDCHECK, BACKUP, SILENCE = "LIVE", "SOUNDCHECK", "backup", "silence"
SETTLE = 25  # Liquidsoap plays the end of the last check's show for up to 20 s
NAMES = {440: LIVE, 520: SOUNDCHECK, setup.BACKUP_HZ: BACKUP}
for playlist, (_, tones) in setup.PLAYLISTS.items():
    NAMES.update({hz: f"{playlist} {hz}" for hz in tones})
NAMES.update({hz: f"{setup.SCHEDULED[0]} {hz}" for hz in setup.SCHEDULED[1]})
NAMES.update({hz: f"{setup.LONG[0]} {hz}" for hz in setup.LONG[1]})
PLAYLIST = {n for n in NAMES.values() if n not in (LIVE, SOUNDCHECK, BACKUP)}

failures: list[str] = []


class Show:
    """A host on air: Opus in Ogg to the harbor, as the API's ffmpeg sends it."""

    def __init__(self, mount: str, hz: int) -> None:
        url = f"icecast://source:trial-harbor-{mount}@127.0.0.1:18005/{mount}"
        self.started = time.time()
        self.process = subprocess.Popen(
            ["ffmpeg", "-hide_banner", "-loglevel", "error", "-re", "-f", "lavfi"]
            + ["-i", f"sine=frequency={hz}:sample_rate=48000", "-ac", "2"]
            + ["-c:a", "libopus", "-b:a", "192k", "-content_type", "audio/ogg", "-f", "ogg", url],
            stdin=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
        )

    def end(self) -> float:
        self.process.terminate()
        self.process.wait(10)
        return time.time()


def check(ok: bool, what: str) -> None:
    print(f"  {'PASS' if ok else 'FAIL'}  {what}")
    if not ok:
        failures.append(what)


def first(heard: list[Span], names: set[str], after: float = 0) -> float:
    """When a listener first hears one of the names, or infinity."""
    return min((s.start for s in heard if s.heard in names and s.start >= after), default=float("inf"))


def seconds(heard: list[Span], name: str) -> float:
    return sum(s.seconds for s in heard if s.heard == name)


def check_steady(listener: Listener, heard: list[Span]) -> None:
    silent, stall = seconds(heard, SILENCE), listener.longest_stall()
    check(silent < 1, f"no silence ({silent:.2f} s)")
    check(stall < 2, f"the stream never stalls (longest gap {stall:.1f} s)")


def live() -> None:
    """A show starts over the playlist and ends; the playlist returns."""
    listener = Listener(PUBLIC, NAMES)
    time.sleep(25)
    show = Show("live", 440)
    time.sleep(40)
    ended = show.end()
    time.sleep(40)
    connected = listener.connected()
    heard = listener.stop()
    print(timeline(heard, show.started))
    on, back = first(heard, {LIVE}) - show.started, first(heard, PLAYLIST, ended) - ended
    print(f"  playlist -> live after {on:.1f} s, live -> playlist after {back:.1f} s")
    check(on < 20, "the show is heard")
    check(back < 30, "the playlist returns after the show")
    check(connected, "the listener stayed connected")
    check_steady(listener, heard)


def drop() -> None:
    """The host's connection stalls for 25 s; the show comes back."""
    listener = Listener(PUBLIC, NAMES)
    show = Show("live", 440)
    time.sleep(40)
    stalled = time.time()
    show.process.send_signal(signal.SIGSTOP)
    time.sleep(25)
    show.process.send_signal(signal.SIGCONT)
    resumed = time.time()
    time.sleep(40)
    heard = listener.stop()
    show.end()
    print(timeline(heard, stalled))
    print(f"  stall at 0 s, data again at {resumed - stalled:.1f} s")
    check(first(heard, PLAYLIST, stalled) < resumed + 5, "the playlist covers the stall")
    check(first(heard, {LIVE}, resumed) < resumed + 30, "the show returns after the stall")
    check_steady(listener, heard)


def crash() -> None:
    """AzuraCast dies during a show and stays dead after it; then it returns."""
    listener = Listener(PUBLIC, NAMES)
    show = Show("live", 440)
    time.sleep(30)
    setup.compose("kill", "azuracast")
    killed = time.time()
    time.sleep(25)
    ended = show.end()
    time.sleep(35)
    setup.compose("start", "azuracast")
    restarted = time.time()
    time.sleep(90)
    heard = listener.stop()
    print(timeline(heard, killed))
    during = [s for s in heard if killed <= s.start < ended]
    check(not during, "the show plays on while AzuraCast is dead")
    check(first(heard, {BACKUP}, ended) < ended + 30, "the backup file plays after the show")
    back = first(heard, PLAYLIST, restarted) - restarted
    print(f"  playlist back {back:.0f} s after AzuraCast starts again")
    check(back < 90, "the playlist returns on its own")
    check_steady(listener, heard)


def freeze() -> None:
    """AzuraCast hangs with its connections open, and a show starts meanwhile."""
    listener = Listener(PUBLIC, NAMES)
    time.sleep(20)
    setup.compose("pause", "azuracast")
    frozen = time.time()
    try:
        time.sleep(45)
        show = Show("live", 440)
        time.sleep(30)
        ended = show.end()
        time.sleep(25)
    finally:
        setup.compose("unpause", "azuracast")
    thawed = time.time()
    time.sleep(45)
    heard = listener.stop()
    print(timeline(heard, frozen))
    check(first(heard, {BACKUP}, frozen) < frozen + 40, "the backup file takes over")
    check(first(heard, {LIVE}, show.started) < show.started + 20, "a show can start")
    check(first(heard, {BACKUP}, ended) < ended + 30, "the backup file plays after the show")
    check(first(heard, PLAYLIST, thawed) < thawed + 45, "the playlist returns on its own")
    check_steady(listener, heard)


def freeze_live() -> None:
    """AzuraCast hangs in the middle of a show."""
    listener = Listener(PUBLIC, NAMES)
    show = Show("live", 440)
    time.sleep(35)
    setup.compose("pause", "azuracast")
    frozen = time.time()
    time.sleep(30)
    setup.compose("unpause", "azuracast")
    thawed = time.time()
    time.sleep(15)
    heard = listener.stop()
    show.end()
    print(timeline(heard, frozen))
    check(not [s for s in heard if frozen < s.start < thawed], "listeners hear only the show")
    check_steady(listener, heard)


def soundcheck() -> None:
    """A soundcheck is heard on the preview mount only."""
    public, preview = Listener(PUBLIC, NAMES), Listener(PREVIEW, NAMES)
    show = Show("test", 520)
    time.sleep(30)
    show.end()
    heard, checked = public.stop(), preview.stop()
    print(timeline(heard, show.started))
    check(seconds(checked, SOUNDCHECK) > 5, "the host hears the soundcheck")
    check(seconds(heard, SOUNDCHECK) == 0, "listeners do not")
    check({s.heard for s in checked} <= {SOUNDCHECK, SILENCE, "mixed"}, "no playlist on the preview")


def rotation() -> None:
    """Two playlists with weights 6 and 2 share the air time."""
    listener = Listener(PUBLIC, NAMES)
    time.sleep(240)
    heard = listener.stop()
    print(timeline(heard, listener.started))
    played = {s.heard.split()[0] for s in heard if s.heard in PLAYLIST}
    check(played >= set(setup.PLAYLISTS), f"both playlists played ({', '.join(sorted(played))})")
    check_steady(listener, heard)


def slot(start: datetime, end: datetime) -> list[dict[str, object]]:
    return [{"start_time": int(start.strftime("%H%M")), "end_time": int(end.strftime("%H%M")), "days": []}]


def next_minute(offset: int) -> datetime:
    now = datetime.now(ZoneInfo("Europe/Berlin")).replace(second=0, microsecond=0)
    return now + timedelta(minutes=offset)


def schedule() -> None:
    """A playlist scheduled through the API starts on time and ends again."""
    start, end = next_minute(2), next_minute(4)
    name, tones = setup.SCHEDULED
    station = f"/station/{setup.STATION}"
    playlist = setup.add_playlist(station, name, tones, {"schedule_items": slot(start, end)})
    try:
        saved = setup.api("GET", f"{station}/playlist/{playlist}")["schedule_items"]
        check(len(saved) == 1, "the API saved the schedule")
        listener = Listener(PUBLIC, NAMES)
        time.sleep(max(0.0, end.timestamp() + 60 - time.time()))
        heard = listener.stop()
    finally:
        setup.api("DELETE", f"{station}/playlist/{playlist}")
    print(timeline(heard, start.timestamp()))
    scheduled = {f"{name} {hz}" for hz in tones}
    late = first(heard, scheduled) - start.timestamp()
    print(f"  heard {late:.0f} s after the scheduled time")
    check(-5 <= late <= setup.TRACK_SECONDS + 15, "it starts within one track of its time")
    last = max((s.start + s.seconds for s in heard if s.heard in scheduled), default=0)
    check(last < end.timestamp() + setup.TRACK_SECONDS + 15, "it stops within one track of its end")


def interrupt() -> None:
    """A scheduled playlist cuts into a 10 minute track instead of waiting for its end."""
    long_start, start, end = next_minute(2), next_minute(4), next_minute(6)
    station = f"/station/{setup.STATION}"
    playlists = [
        setup.add_playlist(station, *setup.LONG, {"schedule_items": slot(long_start, end)}, 600),
        setup.add_playlist(
            station,
            *setup.SCHEDULED,
            {
                "schedule_items": slot(start, end),
                "backend_options": ["interrupt", "merge"],
            },
        ),
    ]
    try:
        listener = Listener(PUBLIC, NAMES)
        time.sleep(max(0.0, end.timestamp() - time.time()))
        heard = listener.stop()
    finally:
        for playlist in playlists:
            setup.api("DELETE", f"{station}/playlist/{playlist}")
    print(timeline(heard, start.timestamp()))
    name, tones = setup.SCHEDULED
    long_heard = first(heard, {f"{setup.LONG[0]} {hz}" for hz in setup.LONG[1]})
    late = first(heard, {f"{name} {hz}" for hz in tones}) - start.timestamp()
    print(f"  heard {late:.0f} s after the scheduled time")
    check(long_heard < start.timestamp(), "the long track plays first")
    check(late < 60, "the scheduled playlist cuts in within a minute")
    both = [s for s in heard if s.heard in {f"{name} {hz}" for hz in tones}][:2]
    check(
        len(both) == 2 and both[1].start - both[0].start < setup.TRACK_SECONDS + 2,
        "all its tracks play in a row",
    )


CHECKS = [live, drop, crash, freeze, freeze_live, soundcheck, rotation, schedule, interrupt]


def main() -> None:
    wanted = sys.argv[1:] or [c.__name__ for c in CHECKS]
    if unknown := set(wanted) - {c.__name__ for c in CHECKS}:
        raise SystemExit(f"unknown checks: {', '.join(sorted(unknown))}")
    for run in CHECKS:
        if run.__name__ in wanted:
            print(f"\n{run.__name__}: {run.__doc__}")
            time.sleep(SETTLE)
            run()
    print(f"\n{len(failures)} failed" if failures else "\nAll checks passed")
    raise SystemExit(bool(failures))


if __name__ == "__main__":
    main()
