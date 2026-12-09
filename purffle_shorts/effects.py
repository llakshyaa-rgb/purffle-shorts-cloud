"""A large, mobile-safe library of editorial effects for every shot.

120 named presets are built from lightweight FFmpeg filters already used by FFmpeg.
Selection is deterministic per episode, context-aware, and avoids adjacent repeats.
"""
from __future__ import annotations

import hashlib
import random
import re
from typing import Any

# Each family is a distinct visual treatment. Values stay deliberately restrained:
# the effect should enrich the shot, not obscure the subject or captions.
_FAMILIES = [
    ("cinema", "Cinematic", "eq=contrast=1.10:saturation=0.92:gamma=0.98,vignette=PI/5"),
    ("vivid", "Vivid", "eq=contrast=1.08:saturation=1.28"),
    ("warm", "Golden hour", "colorbalance=rs=0.07:gs=0.025:bs=-0.055,eq=saturation=1.08"),
    ("cool", "Cool steel", "colorbalance=rs=-0.045:gs=0.015:bs=0.075,eq=saturation=1.08"),
    ("teal", "Teal contrast", "colorbalance=rs=-0.035:gs=0.025:bs=0.075:rh=0.035:bh=-0.025,eq=contrast=1.08"),
    ("mono", "Monochrome", "hue=s=0,eq=contrast=1.14"),
    ("noir", "Noir", "hue=s=0,eq=contrast=1.28:brightness=-0.015,vignette=PI/4"),
    ("bleach", "Bleach bypass", "hue=s=0.48,eq=contrast=1.20:brightness=0.015"),
    ("soft", "Soft focus", "gblur=sigma=0.45,eq=contrast=1.04"),
    ("crisp", "Crisp detail", "unsharp=5:5:0.75:5:5:0.0,eq=contrast=1.04"),
    ("grain", "Film grain", "noise=alls=7:allf=t+u"),
    ("vhs", "Retro tape", "noise=alls=10:allf=t,eq=saturation=0.82:contrast=1.08"),
    ("dream", "Dream glow", "gblur=sigma=0.35,eq=brightness=0.018:saturation=1.12"),
    ("punch", "Impact punch", "eq=contrast=1.20:saturation=1.16:brightness=0.012"),
    ("faded", "Faded film", "eq=contrast=0.92:saturation=0.82:brightness=0.025"),
    ("sunset", "Sunset", "colorbalance=rs=0.09:gs=0.015:bs=-0.08,eq=saturation=1.16"),
    ("arctic", "Arctic", "colorbalance=rs=-0.075:gs=0.005:bs=0.095,eq=saturation=1.12"),
    ("mystery", "Shadow detail", "eq=contrast=1.16:brightness=-0.025:saturation=0.88,vignette=PI/5"),
    ("comic", "Comic pop", "eq=contrast=1.24:saturation=1.30,unsharp=5:5:0.65"),
    ("pastel", "Pastel", "eq=contrast=0.94:saturation=0.82:brightness=0.035"),
    ("neon", "Neon", "eq=contrast=1.18:saturation=1.42,hue=h=4"),
    ("earth", "Earth tones", "colorbalance=rs=0.035:gs=0.025:bs=-0.035,eq=saturation=0.94"),
    ("silver", "Silver screen", "hue=s=0.22,eq=contrast=1.16"),
    ("bright", "Bright clarity", "eq=brightness=0.035:contrast=1.06:saturation=1.05"),
    ("deep", "Deep color", "eq=contrast=1.14:saturation=1.12:gamma=0.94"),
    ("twilight", "Twilight", "colorbalance=rs=0.015:gs=-0.025:bs=0.065,eq=contrast=1.08"),
    ("amber", "Amber glow", "colorbalance=rs=0.085:gs=0.025:bs=-0.065"),
    ("ice", "Ice blue", "colorbalance=rs=-0.055:gs=0.01:bs=0.085"),
    ("dramatic", "Dramatic", "eq=contrast=1.22:saturation=0.90,vignette=PI/6"),
    ("natural", "Natural lift", "eq=contrast=1.035:saturation=1.06:gamma=1.015"),
]
_STRENGTHS = (
    ("subtle", 0.72),
    ("light", 0.86),
    ("balanced", 1.0),
    ("bold", 1.12),
)

# 30 families x 4 strengths = 120 selectable presets.
EFFECT_LIBRARY = tuple(
    {
        "id": f"{family}_{strength}",
        "name": f"{label} · {strength.title()}",
        "category": family,
        "filter": expression,
        "strength": multiplier,
    }
    for family, label, expression in _FAMILIES
    for strength, multiplier in _STRENGTHS
)

def _scaled_filter(effect: dict[str, Any]) -> str:
    """Scale only safe numeric strengths; preserve filter topology."""
    value = float(effect.get("strength", 1.0))
    expression = str(effect.get("filter", "")).strip().strip(",")
    # Clean shots intentionally carry an empty preset. Never turn that into a leading
    # comma: FFmpeg parses it as an empty filter name and aborts the entire final render.
    if not expression:
        return ""
    # The family expressions are deliberately pre-authored. Strength variants remain
    # separately selectable presets; keeping the expression stable avoids invalid FFmpeg math.
    contrast = 0.90 + 0.10 * value
    saturation = 0.85 + 0.15 * value
    return f"{expression},eq=contrast={contrast:.3f}:saturation={saturation:.3f}"

def choose_effects(script: Any, shots: list[Any], media: list[Any]) -> list[dict[str, str]]:
    """Choose one restrained look per selected shot, with context and repetition control."""
    style = str(getattr(script, "style", "auto") or "auto").lower()
    topic = str(getattr(script, "topic", "") or "")
    seed = int(hashlib.sha256((topic + "|" + str(getattr(script, "title", ""))).encode()).hexdigest()[:8], 16)
    rng = random.Random(seed)
    selected: list[dict[str, str]] = []
    previous: str | None = None
    recent: list[str] = []
    for shot, item in zip(shots, media):
        scene_index = int(getattr(shot, "index", 0))
        scene = getattr(script, "scenes", [])[scene_index] if scene_index < len(getattr(script, "scenes", [])) else None
        words = (str(getattr(scene, "narration", "")) + " " + str(getattr(scene, "search_query", ""))).lower()
        # Effects are accents, not a per-shot quota. Keep most footage clean.
        # A little more room is allowed for visually heightened genres, but even
        # those should have long stretches of natural footage.
        chance = 0.24 if style in {"comedy", "gaming", "fantasy", "story", "mystery"} else 0.14
        if scene_index == 0:
            chance = 0.30 if style in {"comedy", "gaming", "fantasy", "story", "mystery"} else 0.20
        if rng.random() > chance:
            selected.append({"id": "clean", "name": "Clean shot", "filter": ""})
            continue
        preferred = []
        if any(w in words for w in ("night", "dark", "ghost", "mystery", "secret", "shadow", "fear")):
            preferred += ["mystery", "noir", "cinema", "twilight"]
        if any(w in words for w in ("sun", "desert", "gold", "summer", "warm", "fire")):
            preferred += ["warm", "sunset", "amber", "earth"]
        if any(w in words for w in ("space", "ice", "ocean", "underwater", "winter", "arctic")):
            preferred += ["arctic", "ice", "cool", "teal"]
        if style in {"comedy", "gaming"}:
            preferred += ["comic", "vivid", "punch", "neon"]
        if style in {"fantasy", "story", "adventure"}:
            preferred += ["cinema", "dream", "dramatic", "deep"]
        categories = list(dict.fromkeys(preferred + [x[0] for x in _FAMILIES]))
        categories = [x for x in categories if x not in recent[-2:] and x != previous] or [x[0] for x in _FAMILIES]
        category = rng.choice(categories)
        family = next(x for x in _FAMILIES if x[0] == category)
        # Prefer subtle looks. Bold treatment is an occasional highlight, never
        # the default; clean shots remain the dominant visual rhythm.
        strength, multiplier = rng.choices(
            _STRENGTHS,
            weights=(58, 30, 10, 2),
            k=1,
        )[0]
        selected.append({
            "id": f"{category}_{strength}",
            "name": f"{family[1]} · {strength.title()}",
            "filter": family[2],
            "strength": multiplier,
        })
        previous = category
        recent.append(category)
    return selected

def filter_for(item: Any) -> str:
    """Return the selected per-shot filter, or an empty string for a clean shot."""
    effect = getattr(item, "extra", {}).get("purffle_effect", {})
    return _scaled_filter(effect) if isinstance(effect, dict) else ""
