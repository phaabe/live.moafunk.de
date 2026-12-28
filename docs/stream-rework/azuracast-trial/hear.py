"""Records a mount and names the tone a listener hears, window by window."""

from __future__ import annotations

import array
import math
import subprocess
import threading
import time
from dataclasses import dataclass
from itertools import pairwise

RATE = 8000
WINDOW = 0.25  # seconds
SILENCE_RMS = 100


@dataclass
class Span:
    heard: str
    start: float  # wall clock, seconds since the epoch
    seconds: float


class Listener:
    """One continuous listener. A dropped connection shows up as a short recording."""

    def __init__(self, url: str, names: dict[int, str]) -> None:
        self.names = names
        self.started = time.time()
        self.process = subprocess.Popen(
            ["ffmpeg", "-hide_banner", "-loglevel", "error", "-i", url]
            + ["-f", "s16le", "-ac", "1", "-ar", str(RATE), "pipe:1"],
            stdout=subprocess.PIPE,
            stderr=subprocess.DEVNULL,
            stdin=subprocess.DEVNULL,
        )
        self.pcm = bytearray()
        self.arrived: list[tuple[float, int]] = []
        self.thread = threading.Thread(target=self._read, daemon=True)
        self.thread.start()

    def _read(self) -> None:
        assert self.process.stdout
        while chunk := self.process.stdout.read1(65536):
            self.pcm += chunk
            self.arrived.append((time.time(), len(self.pcm)))

    def longest_stall(self) -> float:
        """Longest time without any data. Players run dry after a few seconds."""
        times = [t for t, _ in self.arrived]
        return max((b - a for a, b in pairwise(times)), default=0)

    def connected(self) -> bool:
        return self.process.poll() is None

    def stop(self) -> list[Span]:
        if self.connected():
            self.process.terminate()
        self.thread.join(10)
        return spans(bytes(self.pcm), self.arrived, self.names)


def level(samples: array.array, hz: int) -> float:
    """Goertzel: amplitude of one frequency in the window."""
    coeff = 2 * math.cos(2 * math.pi * hz / RATE)
    a = b = 0.0
    for x in samples:
        a, b = x + coeff * a - b, a
    return math.sqrt(max(a * a + b * b - coeff * a * b, 0)) * 2 / len(samples)


def spans(pcm: bytes, arrived: list[tuple[float, int]], names: dict[int, str]) -> list[Span]:
    size = int(RATE * WINDOW) * 2
    result: list[Span] = []
    index = 0
    for offset in range(0, len(pcm) - size, size):
        samples = array.array("h", pcm[offset : offset + size])
        rms = math.sqrt(sum(x * x for x in samples) / len(samples))
        if rms < SILENCE_RMS:
            heard = "silence"
        else:
            best = max(names, key=lambda hz: level(samples, hz))
            heard = names[best] if level(samples, best) > rms else "mixed"
        while index < len(arrived) - 1 and arrived[index][1] < offset + size:
            index += 1
        if result and result[-1].heard == heard:
            result[-1].seconds += WINDOW
        else:
            result.append(Span(heard, arrived[index][0], WINDOW))
    return result


def timeline(heard: list[Span], zero: float) -> str:
    return "\n".join(f"  {s.start - zero:7.1f} s  {s.heard:<14} {s.seconds:6.2f} s" for s in heard)
