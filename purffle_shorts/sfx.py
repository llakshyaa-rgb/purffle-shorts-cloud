"""Sound design: short effects synthesised on the fly and mixed under the voice. A whoosh rides each
scene transition, a soft pop lands with each text message, and a low hit marks the hook title.

Everything is generated from noise and sine waves, so there are no sound files to download or license,
and the same effect never sounds exactly the same twice."""

from __future__ import annotations

import math
import random
import wave
from array import array
from pathlib import Path

RATE = 48000
PEAK = 0.5         # each effect peaks at -6 dBFS before SFX_VOLUME; the voice sits well above it

# Where each effect is loudest, in seconds from its start: placed so that moment lands on the event.
ATTACK = {"whoosh": 0.22, "pop": 0.004, "hit": 0.006}


def _normalise(x: list[float], peak: float = PEAK) -> list[float]:
    m = max((abs(v) for v in x), default=0.0)
    return [v * peak / m for v in x] if m > 0 else x


def whoosh(seconds: float = 0.5, rng: random.Random | None = None) -> list[float]:
    """Air rushing past: noise through a band-pass whose centre sweeps up and back down while the level
    swells and fades (a state-variable filter, retuned every sample)."""
    rng = rng or random.Random()
    n = int(seconds * RATE)
    lo, top = rng.uniform(280, 420), rng.uniform(2200, 3200)
    peak_at = ATTACK["whoosh"] / seconds
    low = band = 0.0
    q = 0.55                      # damping: lower = narrower, more "whistly" band
    out = []
    for i in range(n):
        p = i / n
        # frequency rises to the peak, then falls to a little above where it started
        sweep = p / peak_at if p < peak_at else 1 - (p - peak_at) / (1 - peak_at) * 0.85
        fc = lo + (top - lo) * sweep * sweep
        f = 2 * math.sin(math.pi * fc / RATE)
        x = rng.uniform(-1.0, 1.0)
        low += f * band
        high = x - low - q * band
        band += f * high
        env = (math.sin(0.5 * math.pi * p / peak_at) ** 2 if p < peak_at
               else math.exp(-4.5 * (p - peak_at) / (1 - peak_at)))
        out.append(band * env)
    return _normalise(out)


def pop(seconds: float = 0.09, rng: random.Random | None = None) -> list[float]:
    """A bubble pop for a message landing: a sine whose pitch drops fast, with a tiny click on top."""
    rng = rng or random.Random()
    n = int(seconds * RATE)
    f0, f1 = rng.uniform(1250, 1500), rng.uniform(330, 420)
    phase, out = 0.0, []
    for i in range(n):
        t = i / RATE
        fc = f1 + (f0 - f1) * math.exp(-t / 0.012)
        phase += 2 * math.pi * fc / RATE
        env = math.exp(-t / 0.022)
        click = rng.uniform(-0.3, 0.3) * math.exp(-t / 0.0015)
        out.append(math.sin(phase) * env + click)
    return _normalise(out, PEAK * 0.8)


def hit(seconds: float = 0.65, rng: random.Random | None = None) -> list[float]:
    """A low cinematic hit for the hook: a sub-bass drop under a short burst of dark noise."""
    rng = rng or random.Random()
    n = int(seconds * RATE)
    f0, f1 = rng.uniform(140, 170), rng.uniform(55, 65)   # high enough to be felt on a phone speaker
    phase, low, out = 0.0, 0.0, []
    a = 1 - math.exp(-2 * math.pi * 900 / RATE)   # one-pole low-pass for the noise
    for i in range(n):
        t = i / RATE
        fc = f1 + (f0 - f1) * math.exp(-t / 0.06)
        phase += 2 * math.pi * fc / RATE
        body = math.sin(phase) * math.exp(-t / 0.22)
        low += a * (rng.uniform(-1.0, 1.0) - low)
        burst = low * 1.8 * math.exp(-t / 0.035)
        out.append(body + burst)
    return _normalise(out)


def click(seconds: float = 0.055, rng: random.Random | None = None) -> list[float]:
    rng = rng or random.Random()
    n = max(1, int(seconds * RATE))
    return _normalise([rng.uniform(-1, 1) * math.exp(-i / (RATE * 0.006)) for i in range(n)], PEAK * 0.55)

def sparkle(seconds: float = 0.42, rng: random.Random | None = None) -> list[float]:
    rng = rng or random.Random()
    out = []
    for i in range(int(seconds * RATE)):
        t = i / RATE
        tone = sum(math.sin(2 * math.pi * f * t) * math.exp(-t * d) for f, d in ((1320, 7), (1760, 9), (2217, 11)))
        out.append(tone * (0.65 + 0.35 * math.sin(math.pi * min(1, t / seconds))) )
    return _normalise(out, PEAK * 0.48)

def boing(seconds: float = 0.38, rng: random.Random | None = None) -> list[float]:
    out, phase = [], 0.0
    for i in range(int(seconds * RATE)):
        t = i / RATE
        phase += 2 * math.pi * (180 + 520 * math.exp(-t * 8) * abs(math.sin(t * 18))) / RATE
        out.append(math.sin(phase) * math.exp(-t * 5))
    return _normalise(out, PEAK * 0.62)

def bass_drop(seconds: float = 0.72, rng: random.Random | None = None) -> list[float]:
    out, phase = [], 0.0
    for i in range(int(seconds * RATE)):
        t = i / RATE
        phase += 2 * math.pi * (190 * math.exp(-t * 3.8) + 38) / RATE
        out.append(math.sin(phase) * math.exp(-t * 3.2))
    return _normalise(out)

def glitch(seconds: float = 0.24, rng: random.Random | None = None) -> list[float]:
    rng = rng or random.Random()
    out = []
    for i in range(int(seconds * RATE)):
        t = i / RATE
        gate = 1.0 if int(t * 38) % 3 else 0.12
        carrier = math.sin(2 * math.pi * (180 + 1250 * ((int(t * 23) % 7) / 7)) * t)
        out.append((carrier * 0.65 + rng.uniform(-0.35, 0.35)) * gate * math.exp(-t * 2))
    return _normalise(out, PEAK * 0.55)

def riser(seconds: float = 0.9, rng: random.Random | None = None) -> list[float]:
    rng = rng or random.Random()
    out, low, band = [], 0.0, 0.0
    for i in range(int(seconds * RATE)):
        p = i / max(1, int(seconds * RATE) - 1)
        fc = 250 + 3600 * p * p
        f = 2 * math.sin(math.pi * min(fc, RATE * 0.20) / RATE)
        x = rng.uniform(-1, 1)
        low += f * band
        high = x - low - 0.45 * band
        band += f * high
        out.append(band * p * p)
    return _normalise(out, PEAK * 0.42)

def record_scratch(seconds: float = 0.32, rng: random.Random | None = None) -> list[float]:
    rng = rng or random.Random()
    out, phase = [], 0.0
    for i in range(int(seconds * RATE)):
        t = i / RATE
        p = i / max(1, int(seconds * RATE) - 1)
        phase += 2 * math.pi * (160 + 900 * (0.5 + 0.5 * math.sin(p * math.pi * 5))) / RATE
        out.append((math.sin(phase) * 0.7 + rng.uniform(-0.3, 0.3)) * (1 - p) ** 1.4)
    return _normalise(out, PEAK * 0.55)

SOUNDS = {"whoosh": whoosh, "pop": pop, "hit": hit, "click": click, "sparkle": sparkle,
          "boing": boing, "bass_drop": bass_drop, "glitch": glitch, "riser": riser,
          "record_scratch": record_scratch}
ATTACK.update({"click": 0.0, "sparkle": 0.04, "boing": 0.04, "bass_drop": 0.01,
               "glitch": 0.02, "riser": 0.85, "record_scratch": 0.04})


def track(events: list[tuple[float, str]], total: float, dest: Path, *, volume: float = 1.0,
          seed: int | None = None) -> Path | None:
    """A mono WAV ``total`` seconds long with each (time, sound) event placed so that its loudest moment
    lands on ``time``. None when there is nothing to play."""
    events = [(t, k) for t, k in events if k in SOUNDS and 0 <= t < total]
    if not events or volume <= 0:
        return None
    rng = random.Random(seed)
    n = int(total * RATE)
    pcm = array("h", bytes(2 * n))  # silence; only the samples under an effect are touched
    gain = 32767 * volume
    for t, kind in sorted(events):
        sound = SOUNDS[kind](rng=rng)
        start = int((t - ATTACK[kind]) * RATE)
        for j, v in enumerate(sound[max(0, -start):], start=max(0, start)):
            if j >= n:
                break
            pcm[j] = max(-32767, min(32767, pcm[j] + int(v * gain)))
    dest.parent.mkdir(parents=True, exist_ok=True)
    with wave.open(str(dest), "wb") as w:
        w.setnchannels(1)
        w.setsampwidth(2)
        w.setframerate(RATE)
        w.writeframes(pcm.tobytes())
    return dest


def events_for(*, scene_starts: list[float], message_starts: list[float] | None = None, hook: bool = False,
               min_gap: float = 1.2) -> list[tuple[float, str]]:
    """Which effect goes where: a hit under the hook, a pop per text message, a whoosh per scene change
    (thinned out so quick cuts don't turn into a constant rush of air)."""
    ev: list[tuple[float, str]] = []
    if hook:
        ev.append((0.05, "hit"))
    if message_starts:
        ev += [(t, "pop") for t in message_starts]
        return ev
    rng = random.Random(int(sum(int(t * 1000) for t in scene_starts) + len(scene_starts) * 7919))
    palette = ("whoosh", "click", "sparkle", "bass_drop", "glitch", "boing", "record_scratch", "riser")
    last = -9.0
    for i, t in enumerate(scene_starts):
        if t - last < min_gap:
            continue
        kind = palette[(i + rng.randrange(len(palette))) % len(palette)]
        ev.append((t, kind))
        last = t
    return ev
