"""The production line: topic -> script -> review -> voice -> footage -> captions -> render -> upload.

``Studio.draft`` stops after the script (so it can be read and edited first); ``Studio.make`` runs the
whole line, optionally followed by translated copies that reuse the same footage."""

from __future__ import annotations

import concurrent.futures
import hashlib
import json
import logging
import os
import random
import shutil
import time
from collections.abc import Callable
from dataclasses import dataclass, field, replace
from datetime import datetime, timezone
from pathlib import Path

from . import analytics, crosspost, ffmpeg, notify, seo, sfx, topics, tts, youtube
from .config import Settings
from .creative_director import apply_to_script
from .effects import choose_effects
from .creative_director import direct as direct_scenes
from .creative_director import notes_markdown as director_notes_markdown
from .history import History, now_iso
from .llm import LLM, LLMConfigError
from .media import MediaItem, Visuals, _director_search_query, _strong_stock_match, background_item, relevance
from .overlays import EMOJI_CREDIT, ChatMessage, build_overlays
from .render import pick_cover, render_video, split_sizes
from .script import (
    AUTO_STYLES,
    CARD_STYLES,
    DEFAULT_CAST,
    LANGUAGES,
    MULTI_SPEAKER,
    Script,
    load_script,
    localize_metadata,
    review_script,
    translate_script,
    write_script,
    fit_script_to_runtime,
)
from .timing import SceneTiming, caption_chunks, scene_timeline, split_shots, srt, tokenize
from .topics import Topic, pick_topic
from .utils import Cancelled, check_cancel, redact, slugify, truncate_words

log = logging.getLogger("purffle")

END_PAD = 0.6          # seconds of breathing room after the last word
DURATION_TOLERANCE_SECONDS = 5.0  # requested runtime may vary by at most five seconds
LONGFORM_RUNTIME_TOLERANCE = 0.15  # allow natural voice variation while keeping long-form close to target
MIN_SCRIPT_SCORE_FOR_PUBLISH = 70  # low Script Doctor scores require creator review before publishing

def validate_longform_runtime(actual: float, target: int, *, tolerance: float = LONGFORM_RUNTIME_TOLERANCE) -> None:
    """Reject a long-form render whose measured narration misses the requested runtime."""
    lower = target * (1 - tolerance)
    upper = target * (1 + tolerance)
    if target <= 0 or not lower <= actual <= upper:
        raise RuntimeError(
            f"Long-form script runtime is {actual:.1f}s, outside the allowed "
            f"{lower:.0f}–{upper:.0f}s range for the requested {target}s. "
            "The script was not rendered. Regenerate the draft or edit its narration."
        )


def validate_short_runtime(actual: float, target: int, *, tolerance: float | None = None) -> None:
    """Report a Short's runtime variance without discarding a complete, usable story."""
    if target <= 0:
        return
    allowed = max(7.0, target * 0.15) if tolerance is None else max(0.0, float(tolerance))
    delta = abs(actual - target)
    if delta > allowed:
        relation = "longer" if actual > target else "shorter"
        log.warning(
            "Keeping the complete Short: voice runtime is %.1fs, %.1fs %s than the "
            "%ss target (normal variation ±%.0fs).",
            actual, delta, relation, target, allowed,
        )


def trimmed_voice_duration(duration: float, silences: list[tuple[float, float]], *,
                           min_tail: float = 0.35, keep_tail: float = 0.10) -> float:
    """Remove only a detected trailing silence; preserve a short natural breath after the final word."""
    if duration <= 0 or not silences:
        return duration
    start, end = max(silences, key=lambda span: span[1])
    if end < duration - 0.12 or duration - start < min_tail:
        return duration
    return max(0.0, min(duration, start + keep_tail))


def trim_trailing_voice_silence(speech: tts.Speech, work: Path) -> None:
    """Trim long encoder/TTS tail silence so the visual ending follows the final spoken word."""
    # Silent mode deliberately has no spoken waveform. Every sample is silence, so
    # silencedetect would mistake the entire preview track for trailing dead air.
    if speech.engine == "silent" or not speech.words or speech.duration <= 0:
        return
    duration_before = speech.duration
    try:
        pauses = ffmpeg.silences(speech.audio, noise_db=-42.0, min_seconds=0.35)
        cut = trimmed_voice_duration(speech.duration, pauses)
        if cut >= speech.duration - 0.20:
            return
        out = work / "voice-trimmed.wav"
        ffmpeg.run(["-i", str(speech.audio), "-af", f"atrim=end={cut:.3f},asetpts=PTS-STARTPTS",
                    "-c:a", "pcm_s16le", str(out)], label="trim trailing narration silence")
        speech.audio = out
        speech.duration = ffmpeg.duration(out)
        log.info("Removed %.2fs of trailing narration silence", max(0.0, duration_before - speech.duration))
    except Exception as exc:
        log.debug("Trailing silence trim skipped: %s", exc)



def _can_adaptively_reuse(item: MediaItem) -> bool:
    """Only replace failed generated placeholders; preserve deliberate gradient art direction."""
    return item.source == "generated" and not bool(item.extra.get("intentional_gradient"))


REUSABLE_SOURCES = {"generated", "local", "library", "background", "openai-images", "ai", "dalle", "gpt-image", "pollinations", "cloudflare"}
AI_SOURCES = {"openai-images", "ai", "dalle", "gpt-image", "pollinations", "cloudflare"}

# Rough share of the work done when each stage starts (for progress bars before any timing is learned).
STAGES = {"topic": 2, "script": 8, "review": 20, "voice": 32, "footage": 45, "captions": 62, "render": 72,
          "check": 92, "upload": 95, "translate": 97, "done": 100}
ORDER = list(STAGES)
# Seconds each stage takes for a 40-second video until this machine's own timings are known.
DEFAULT_SECONDS = {"topic": 1.0, "script": 15.0, "review": 25.0, "voice": 6.0, "footage": 12.0, "captions": 3.0,
                   "render": 20.0, "check": 1.0, "upload": 30.0, "translate": 70.0}

ProgressFn = Callable[[str, int, str], None]


class StageClock:
    """Format-aware stage timings. Editorial/AI stages stay duration-independent; media
    stages scale with runtime, and each format learns from its own successful jobs."""

    KEY = "stage_seconds_v2"
    CEILINGS = {"topic": 15.0, "script": 60.0, "review": 60.0, "voice": 120.0,
                "footage": 180.0, "captions": 30.0, "render": 300.0,
                "check": 20.0, "upload": 240.0, "translate": 240.0}
    PROFILES = {
        "hybrid": {"topic": 8.0, "script": 35.0, "review": 35.0, "voice": 35.0,
                   "footage": 75.0, "captions": 8.0, "render": 100.0, "check": 8.0,
                   "upload": 45.0, "translate": 70.0},
        "film": {"topic": 8.0, "script": 45.0, "review": 45.0, "voice": 45.0,
                 "footage": 110.0, "captions": 8.0, "render": 150.0, "check": 10.0,
                 "upload": 45.0, "translate": 70.0},
        "longform": {"topic": 10.0, "script": 60.0, "review": 60.0, "voice": 45.0,
                     "footage": 110.0, "captions": 12.0, "render": 150.0, "check": 12.0,
                     "upload": 60.0, "translate": 90.0},
    }
    MEDIA_STAGES = {"voice", "footage", "captions", "render"}

    def __init__(self, history: History, target_seconds: int):
        self.history = history
        self.target_seconds = max(1, int(target_seconds))
        self.profile = "hybrid"
        self.stage_scale = 1.0
        self.avg: dict[str, float] = {}
        self.set_profile("hybrid", self.target_seconds)

    @staticmethod
    def _profile(style: str) -> str:
        if style == "longform":
            return "longform"
        if style == "fantasy":
            return "film"
        return "hybrid"

    def set_profile(self, style: str, target_seconds: int | None = None) -> None:
        self.profile = self._profile(style)
        if target_seconds is not None:
            self.target_seconds = max(1, int(target_seconds))
        # Only production workload grows with runtime. Scriptwriting, review and setup
        # remain bounded regardless of whether the requested video is 40 seconds or 10 minutes.
        self.stage_scale = max(0.5, self.target_seconds / 40) if self.profile == "longform" else (
            1.0 if self.profile == "hybrid" else 1.35
        )
        key = f"{self.KEY}:{self.profile}"
        try:
            self.avg = json.loads(self.history.get_meta(key) or "{}")
            if not isinstance(self.avg, dict):
                self.avg = {}
        except (ValueError, TypeError):
            self.avg = {}

    @property
    def learned(self) -> bool:
        return {"voice", "render"} <= set(self.avg)

    def _scale(self, stage: str) -> float:
        if stage not in self.MEDIA_STAGES:
            return 1.0
        if self.profile == "longform":
            return self.stage_scale
        if self.profile == "film":
            return self.stage_scale if stage in {"footage", "render"} else 1.0
        return 1.0

    def expected(self, stage: str) -> float:
        if stage == "done":
            return 0.0
        defaults = self.PROFILES[self.profile]
        base = defaults.get(stage, DEFAULT_SECONDS.get(stage, 2.0))
        learned = self.avg.get(stage, base)
        ceiling = self.CEILINGS.get(stage, 30.0)
        floor = min(base * 0.35, ceiling)
        return min(max(float(learned), floor), ceiling) * self._scale(stage)

    def record(self, stage: str, seconds: float) -> None:
        if stage not in DEFAULT_SECONDS or seconds <= 0:
            return
        scale = self._scale(stage)
        raw = seconds / max(0.01, scale)
        if raw > self.CEILINGS.get(stage, 30.0) * 1.5:
            log.info("Ignoring unusually long %s timing sample (%.1fs) for %s ETA learning",
                     stage, seconds, self.profile)
            return
        self.avg[stage] = round(raw if stage not in self.avg else
                                0.7 * float(self.avg[stage]) + 0.3 * raw, 2)
        try:
            self.history.set_meta(f"{self.KEY}:{self.profile}", json.dumps(self.avg, sort_keys=True))
        except Exception:
            log.debug("could not save stage timings", exc_info=True)


@dataclass
class Result:
    ok: bool
    title: str = ""
    folder: Path | None = None
    video: Path | None = None
    status: str = ""
    youtube_id: str | None = None
    publish_at: str | None = None
    seconds: float = 0.0
    error: str = ""
    record_id: int | None = None
    score: int | None = None
    language: str = ""
    variants: list[Result] = field(default_factory=list)
    reason: str = ""          # clips: why the AI picked this moment
    posts: dict = field(default_factory=dict)  # platform -> {status, url, id, error} beyond YouTube


def quota_day_start() -> str:
    """YouTube's daily quota resets at midnight Pacific time."""
    from zoneinfo import ZoneInfo
    pt = datetime.now(ZoneInfo("America/Los_Angeles"))
    start = pt.replace(hour=0, minute=0, second=0, microsecond=0)
    return start.astimezone(timezone.utc).isoformat(timespec="seconds")


def seconds_until_quota_reset() -> float:
    from zoneinfo import ZoneInfo
    pt = datetime.now(ZoneInfo("America/Los_Angeles"))
    nxt = (pt.replace(hour=0, minute=0, second=0, microsecond=0)).timestamp() + 86400
    return max(60.0, nxt - pt.timestamp() + 120)


def _future(iso: str | None) -> datetime | None:
    """A stored publish time that is still ahead, so a retry posts the other networks at the same slot."""
    if not iso:
        return None
    try:
        t = datetime.strptime(iso, "%Y-%m-%dT%H:%M:%SZ").replace(tzinfo=timezone.utc)
    except ValueError:
        return None
    return t if t > datetime.now(timezone.utc) else None


def final_title(script: Script, settings: Settings | None = None, text: str | None = None) -> str:
    t = script.title if text is None else text
    if settings is not None and not settings.vertical:
        return truncate_words(t, 100)  # a 16:9 video is not a Short
    return f"{t} #shorts" if len(t) + 8 <= 100 else truncate_words(t, 100)


def final_description(script: Script, credits: set[str], settings: Settings, text: str | None = None,
                      extra: list[str] | None = None) -> str:
    body = (script.description if text is None else text).strip()
    parts = [body] if body else []
    tags = script.hashtags if settings.vertical else [h for h in script.hashtags if h.lower() != "#shorts"]
    parts.append(" ".join(tags))
    if settings.credit_footage and credits:
        parts.append("Footage: " + ", ".join(sorted(credits)))
    parts.extend(extra or [])
    return "\n\n".join(p for p in parts if p)


def longform_chapters(script: Script, timeline: list[SceneTiming], total: float) -> list[dict[str, object]]:
    """Build YouTube chapter markers from real scene boundaries across the finished narration."""
    if script.style != "longform" or total < 180 or len(timeline) < 3:
        return []
    count = min(6, max(3, round(total / 120)))
    selected = [0]
    for slot in range(1, count):
        target = total * slot / count
        candidates = [i for i, scene in enumerate(timeline)
                      if scene.start >= 10 and scene.start - (timeline[selected[-1]].start) >= 10
                      and total - scene.start >= 10]
        if not candidates:
            break
        idx = min(candidates, key=lambda i: abs(timeline[i].start - target))
        if idx not in selected:
            selected.append(idx)
    selected.sort()
    stop = {"about", "after", "again", "also", "because", "before", "being", "could", "does",
            "from", "have", "into", "just", "like", "more", "most", "that", "their", "there",
            "these", "they", "this", "through", "very", "what", "when", "where", "which", "while",
            "with", "would", "your", "then", "than", "were", "will"}
    chapters = []
    for pos, idx in enumerate(selected):
        scene = timeline[idx]
        narration = script.scenes[scene.index].narration if scene.index < len(script.scenes) else ""
        words = [w.strip(" ,.:;!?—-()[]{}\"'") for w in narration.split()]
        useful = [w for w in words if len(w) > 2 and w.lower() not in stop]
        label = " ".join(useful[:5]).strip()
        if not label:
            label = f"Chapter {pos + 1}"
        label = label[:65]
        stamp = int(scene.start)
        chapters.append({"start": stamp, "title": label})
    if len(chapters) < 3:
        return []
    chapters[0]["start"] = 0
    return chapters


def chapter_description(chapters: list[dict[str, object]]) -> str:
    if not chapters:
        return ""
    return "\n".join(f"{int(ch['start']) // 60:02d}:{int(ch['start']) % 60:02d} {ch['title']}"
                     for ch in chapters)


def _unique_folder(root: Path, name: str) -> Path:
    folder = root / name
    n = 2
    while folder.exists():
        folder = root / f"{name}-{n}"
        n += 1
    return folder


def _media_for(shots, media_map: dict[tuple[int, int], MediaItem]) -> list[MediaItem]:
    """Reuse the original video's footage for a translated copy. Its scenes may merge or split into shots
    differently, so each shot takes the closest (scene, shot) of the original."""
    keys = sorted(media_map)
    out = []
    for st in shots:
        same = [k for k in keys if k[0] == st.index]
        if same:
            k = max([k for k in same if k[1] <= st.part], default=same[0])
        else:
            k = max([k for k in keys if k[0] <= st.index], default=keys[0])
        out.append(media_map[k])
    return out


class Studio:
    def __init__(self, settings: Settings, progress: ProgressFn | None = None):
        self.s = settings
        self.history = History(settings.data_path / "history.db")
        self._llm: LLM | None = None
        self.progress = progress
        self._stats_synced = 0.0
        self.clock = StageClock(self.history, settings.target_seconds)
        self._learn = False            # only whole videos teach the clock (clips use the stages differently)
        self._quiet = False            # translated copies run as one "translate" stage
        self._plan: list[str] = []     # the stages this job will go through
        self._stage, self._stage_t0, self._frac, self._msg = "", 0.0, 0.0, ""
        self._t_start, self._pct = 0.0, 0

    # ------------------------------------------------------------------ progress, ETA, cancel
    def _begin(self, plan: list[str]) -> None:
        self._plan, self._learn = plan, True
        self._stage, self._t_start, self._pct = "", time.time(), 0

    def _step(self, stage: str, message: str = "") -> None:
        check_cancel()
        if self._quiet:
            return
        now = time.time()
        # Demo runs write instantly, so they must not teach the clock how long the AI stages take.
        writing = self._stage in ("topic", "script", "review", "translate")
        if self._learn and self._stage and self._stage != stage and not (self.s.offline and writing):
            self.clock.record(self._stage, now - self._stage_t0)
        self._stage, self._stage_t0, self._frac, self._msg = stage, now, 0.0, message
        self._report()
        if stage == "done":  # the job is over: the next draft or make starts its own plan
            self._learn, self._plan = False, []

    def _sub(self, frac: float, message: str = "") -> None:
        """Progress inside the current stage (0..1), e.g. render frames written."""
        if self._quiet:
            return
        self._frac = max(self._frac, min(1.0, frac))
        if message:
            self._msg = message
        self._report()

    def eta(self) -> float | None:
        """Seconds until the job is done, from this machine's stage timings, or None when unknown."""
        if not self._stage or self._stage == "done" or not self._plan:
            return None
        cur = self._stage
        spent = time.time() - self._stage_t0
        exp = self.clock.expected(cur)
        left = exp * (1 - self._frac) if self._frac > 0.02 else max(0.15 * exp, exp - spent)
        after = self._plan[self._plan.index(cur) + 1:] if cur in self._plan else []
        return round(left + sum(self.clock.expected(st) for st in after), 1)

    def _report(self) -> None:
        stage = self._stage
        if stage == "done":
            pct = 100
        elif self.clock.learned and self._plan and (eta := self.eta()) is not None:
            spent = time.time() - self._t_start
            pct = int(99 * spent / max(0.1, spent + eta))
        else:
            nxt = next((STAGES[x] for x in ORDER[ORDER.index(stage) + 1:]), 100) if stage in STAGES else 0
            pct = int(STAGES.get(stage, 0) + self._frac * (nxt - STAGES.get(stage, 0)))
        self._pct = max(self._pct, pct)
        if self.progress:
            try:
                self.progress(stage, self._pct, self._msg)
            except Exception:  # a progress display must never break a video
                log.debug("progress callback failed", exc_info=True)

    @property
    def llm(self) -> LLM | None:
        if self.s.offline:
            return None
        if self._llm is None:
            self._llm = LLM(self.s)
            log.info("LLM: %s%s", self._llm.label,
                     f" (fallbacks: {', '.join(str(p) for p in self._llm.providers[1:])})"
                     if len(self._llm.providers) > 1 else "")
        return self._llm

    # ------------------------------------------------------------------ voice with fallbacks
    def _speak(self, script: Script, work: Path, s: Settings) -> tts.Speech:
        engines = [s.tts_engine]
        if s.tts_engine != "edge":
            engines.append("edge")
        if s.offline:
            engines += ["system", "silent"]
        lines = [(sc.speaker, sc.narration) for sc in script.scenes] if (
            script.multi_speaker or script.style in MULTI_SPEAKER) else None
        last: Exception | None = None
        for eng in dict.fromkeys(engines):
            try:
                cfg = s if eng == s.tts_engine else replace(s, tts_engine=eng, tts_voice="", tts_voice_b="")
                if lines:
                    return tts.synthesize_lines(lines, work / "voice", cfg)
                return tts.synthesize(script.narration, work, cfg)
            except tts.Cancelled:
                raise
            except Exception as e:
                last = e
                log.warning("Voice engine '%s' failed: %s", eng, str(e) or type(e).__name__)
                # If the selected Edge voice is temporarily unavailable, try the
                # configured alternate voice before declaring the whole video failed.
                if eng == "edge" and not lines:
                    alternate = tts.second_voice(s)
                    if alternate and alternate != s.tts_voice:
                        try:
                            log.info("Voice: retrying with alternate Edge voice %s", alternate)
                            alternate_cfg = replace(s, tts_voice=alternate)
                            return tts.synthesize(script.narration, work / "voice-alternate", alternate_cfg)
                        except tts.Cancelled:
                            raise
                        except Exception as alternate_error:
                            last = alternate_error
                            log.warning("Alternate Edge voice failed: %s",
                                        str(alternate_error) or type(alternate_error).__name__)
        raise RuntimeError(f"All voice engines failed: {last}")

    # ------------------------------------------------------------------ script only
    def draft(self, topic: str | None = None, *, source: str | None = None, style: str | None = None,
              url: str | None = None, document: str | Path | None = None,
              creative_brief: str = "") -> tuple[Script, Topic, str]:
        """Pick a topic, write the script and let the Script Doctor improve it. Nothing is rendered."""
        s = self.s
        standalone = not self._plan  # a draft on its own (Studio "Draft"), not the first half of make()
        if standalone:
            self._begin(["topic", "script"] + (["review"] if not s.offline and s.script_review != "off" else [])
                        + ["done"])
        self._step("topic")
        if url:
            pick = topics.from_url(url)
        elif document:
            pick = topics.from_document(document)
        else:
            pick = pick_topic(s, self.history, explicit=topic, source=source, llm=self.llm)
        if topic and (url or document):
            pick.subject = f"{topic} (source: {pick.subject})"
        log.info("Topic [%s]: %s", pick.source, pick.subject)
        try:
            self._step("script", pick.subject)
            # Read the precomputed creator snapshot only. Stats refresh performs the
            # expensive channel/creative analysis separately, outside this video job.
            from .learning import read_learning
            learning = read_learning(self.history)
            manual_notes = str(learning.get("manual_notes") or "").strip()
            saved_report = str(learning.get("notes") or "").strip()
            creative_notes = str(learning.get("creative_notes") or "").strip()
            insights = "\n\n".join(part for part in (
                ("CREATOR NOTES:\n" + manual_notes[:1200]) if manual_notes else "",
                ("SAVED CHANNEL REPORT:\n" + saved_report[:2200]) if saved_report else "",
                ("PRECOMPUTED CREATIVE PATTERNS:\n" + creative_notes[:2200]) if creative_notes else "",
            ) if part)
            style = style or pick.style or None
            # Resolve the timing profile as soon as Auto Creator has chosen its editorial
            # style. This keeps script/review samples out of the Hybrid bucket for Film
            # and Long-form jobs; topic discovery remains a short shared stage.
            if style:
                self.clock.set_profile(style, s.target_seconds)
            if not style and s.style in ("", "auto"):
                # Preserve source-specific editorial intent, but make ordinary Auto Creator
                # choose a genuinely varied format rather than defaulting to factual explainers.
                if pick.source == "trending":
                    style = "news"
                elif pick.source in ("wikipedia", "reddit", "rss"):
                    style = "story"
                elif pick.source not in ("url", "document"):
                    recent_styles = [str(row.get("style") or "") for row in self.history.recent(4)]
                    # Avoid repeating either of the last two formats when alternatives exist.
                    recent_two = set(x for x in recent_styles[:2] if x)
                    candidates = [x for x in AUTO_STYLES if x not in recent_two] or list(AUTO_STYLES)
                    # This is intentionally random rather than performance-locked: channel
                    # analytics must not trap Auto Creator in one high-performing factual format.
                    style = random.choice(candidates)
            # Auto-selected styles are resolved above. Set the clock again here so
            # script/review timings are learned under the actual format, not Hybrid.
            if style:
                self.clock.set_profile(style, s.target_seconds)
            keywords = list(pick.keywords or [])
            if s.seo_keywords and self.llm is not None and not s.offline and not keywords:
                try:
                    keywords = seo.search_phrases(pick.subject, s.language, s.trends_geo)
                    if keywords:
                        log.info("YouTube search phrases: %s", "; ".join(keywords[:4]))
                except Exception as e:
                    log.warning("SEO suggestions unavailable; continuing without them: %s", redact(e))
            # Keep the selected search phrases on the Topic as well as in the prompt so
            # metadata and upload analytics record the exact phrases actually supplied.
            pick.keywords = list(keywords)
            # One shared topic history across Hybrid, Character Film and Long-form:
            # avoid both previously used titles and underlying subjects, regardless of format.
            recent_rows = self.history.recent(60)
            avoid_topics = [
                str(row.get("topic") or row.get("subject") or "").strip()
                for row in recent_rows
                if str(row.get("topic") or row.get("subject") or "").strip()
            ]
            avoid = list(dict.fromkeys(self.history.recent_titles(60) + avoid_topics))
            script = write_script(self.llm, pick.subject, s, source=pick.source, avoid=avoid,
                                  context=pick.context, style=style, insights=insights,
                                  keywords=seo.keywords_block(keywords), creative_brief=creative_brief)
            if self.llm is not None and s.script_review != "off":
                self._step("review", "Script Doctor")
                script = review_script(self.llm, script, s, insights=insights)
        except BaseException:
            if pick.idea_id:
                self.history.release_idea(pick.idea_id)
            raise
        if standalone:
            self._step("done", script.title)
        return script, pick, self.llm.label if self.llm else "offline"

    # ------------------------------------------------------------------ one video
    def make(self, topic: str | None = None, *, source: str | None = None, upload: bool | None = None,
             style: str | None = None, script_file: str | Path | None = None, script: Script | None = None,
             url: str | None = None, document: str | Path | None = None,
             languages: list[str] | None = None, creative_brief: str = "") -> Result:
        t0 = time.time()
        s = self.s
        upload = s.upload if upload is None else upload
        languages = s.also_languages if languages is None else languages
        state: dict = {}
        pick: Topic | None = None
        writes = script is None and not script_file
        reviews = writes and self.llm is not None and not s.offline and s.script_review != "off"
        self._begin((["topic", "script"] if writes else []) + (["review"] if reviews else [])
                    + ["voice", "footage", "captions", "render", "check"] + (["upload"] if upload else [])
                    + ["translate"] * len([x for x in dict.fromkeys(languages or []) if x != s.language]) + ["done"])
        try:
            if script is not None or script_file:
                if script is None:
                    script = load_script(script_file, s)
                pick, writer = Topic(script.topic, "script"), ("script file" if script_file else "editor")
                log.info("Script from %s (%d scenes): %s", script_file or "editor", len(script.scenes), script.title)
            else:
                script, pick, writer = self.draft(topic, source=source, style=style, url=url, document=document,
                                                creative_brief=creative_brief)
            # Switch the live estimate to the script's resolved format before media
            # production. Auto Creator can resolve to a different format on every job.
            self.clock.set_profile(script.style, s.target_seconds)
            return self.produce(script, pick, writer, upload=upload, t0=t0, generated_script=writes,
                                languages=languages, state=state)
        except (youtube.NotAuthorized, LLMConfigError, KeyboardInterrupt):
            raise  # setup problems stop the run instead of failing every video the same way
        except Cancelled:
            if pick is not None and pick.idea_id and not state.get("record_id"):
                self.history.release_idea(pick.idea_id)
            if state.get("folder") and not state.get("record_id"):
                shutil.rmtree(state["folder"], ignore_errors=True)  # nothing usable was made
            log.info("Stopped: the job was cancelled")
            raise
        except Exception as e:
            if pick is not None and pick.idea_id and not state.get("record_id"):
                self.history.release_idea(pick.idea_id)
            log.error("Video failed: %s", redact(e), exc_info=log.isEnabledFor(logging.DEBUG))
            notify.send(s, "failed", title=getattr(script, "title", "") or (pick.subject if pick else ""),
                        detail=redact(e))
            return Result(False, folder=state.get("folder"), status="failed", error=redact(e),
                          seconds=time.time() - t0)

    def produce(self, script: Script, pick: Topic, writer: str, *, upload: bool, t0: float | None = None,
                generated_script: bool = False,
                languages: list[str] | None = None, media_map: dict[tuple[int, int], MediaItem] | None = None,
                credits: set[str] | None = None, parent_id: int | None = None, settings: Settings | None = None,
                state: dict | None = None) -> Result:
        t0 = t0 or time.time()
        state = state if state is not None else {}
        s = settings or self.s
        if script.language and script.language != s.language:
            s = replace(s, language=script.language, tts_voice="", tts_voice_b="")

        stamp = datetime.now().strftime("%Y%m%d-%H%M%S")
        name = f"{stamp}_{slugify(script.title)}" + (f"-{s.language}" if parent_id else "")
        folder = _unique_folder(s.out_path, name).resolve()  # absolute: history outlives cwd
        state["folder"] = folder
        work = folder / "work"
        work.mkdir(parents=True, exist_ok=True)
        (folder / "script.json").write_text(json.dumps(script.to_dict(), indent=2, ensure_ascii=False))
        try:
            self._step("voice", f"{s.tts_engine} voice")
            speech = self._speak(script, work, s)
            trim_trailing_voice_silence(speech, work)
            # Reserve a real, silent closing beat for the CTA instead of laying it over narration.
            end_pad = max(END_PAD, 1.8 if s.end_cta.strip() else END_PAD)
            total = round(speech.duration + end_pad, 3)

            target = max(1, int(s.target_seconds))
            # Correct generated narration against measured TTS duration before downloading footage.
            # Never rewrite user-edited scripts, imported scripts, or translated copies.
            # Translated copies reuse the source video's footage and shot map.
            # Their narration can have a different spoken duration across languages;
            # do not rewrite a faithful translation with the original script generator.
            is_translated_copy = media_map is not None
            if generated_script and self.llm is not None and not is_translated_copy:
                correction_work = work / "runtime-correction"
                # Shorts need at most one measured-runtime adjustment; long-form keeps
                # extra room because its narration target is much larger.
                max_corrections = 4 if script.style == "longform" else 1
                tolerance = max(15.0, target * 0.15) if script.style == "longform" else max(7.0, target * 0.15)
                for correction in range(max_corrections):
                    if abs(total - target) <= tolerance:
                        break
                    log.warning(
                        "Measured voice is %.1fs for a %ss target; runtime correction %d/%d",
                        total, target, correction + 1, max_corrections,
                    )
                    self._step("script", f"Correcting script to measured runtime ({correction + 1}/{max_corrections})")
                    correction_dir = correction_work / f"attempt-{correction + 1}"
                    correction_dir.mkdir(parents=True, exist_ok=True)
                    # Runtime correction is an optimization, never a prerequisite for a usable video.
                    # Keep the current script/audio unless both the rewrite and its replacement voice
                    # are ready; temporary provider outages must not discard a complete narration.
                    try:
                        corrected_script = fit_script_to_runtime(self.llm, script, s, speech.duration)
                        corrected_speech = self._speak(corrected_script, correction_dir, s)
                        trim_trailing_voice_silence(corrected_speech, correction_dir)
                    except Cancelled:
                        raise
                    except Exception as exc:
                        log.warning(
                            "Runtime correction %d skipped; keeping the current usable script and voice: %s",
                            correction + 1, redact(exc),
                        )
                        break
                    script, speech = corrected_script, corrected_speech
                    (folder / "script.json").write_text(
                        json.dumps(script.to_dict(), indent=2, ensure_ascii=False), encoding="utf-8"
                    )
                    total = round(speech.duration + end_pad, 3)
                    log.info("Runtime correction %d measured %.1fs (target %ss)", correction + 1, total, target)

            # A long-form request must never silently become a Short or a materially wrong-length upload.
            target = max(1, int(s.target_seconds))
            # Only enforce a hard runtime gate when Purffle generated the script and
            # has an LLM available to correct it. Offline demos and imported/editor
            # scripts must remain renderable; they cannot be auto-corrected safely.
            if generated_script and self.llm is not None and not is_translated_copy:
                if script.style == "longform":
                    validate_longform_runtime(total, target)
                else:
                    validate_short_runtime(total, target)

            # Captions, visuals and rendering now use the measured final voice track.
            # The requested runtime has already been enforced above.

            chat = script.style == "chat"
            timeline = scene_timeline([sc.narration for sc in script.scenes], speech.words, total, s.language,
                                      starts=speech.line_starts, min_len=4.5 if chat else 1.2)

            # Run the Scene-Level Creative Director silently during production. Its visual prompts
            # are consumed by media selection, while camera/sound choices are applied downstream.
            # Reuse local scene-direction rules; do not make a second LLM request
            # after the script has already been generated and reviewed.
            director_plan = []
            try:
                director_plan = direct_scenes(script, None)
                # Advisory only: failure to add optional direction must never stop a video.
                try:
                    apply_to_script(script, director_plan)
                except Exception as exc:
                    log.warning("Creative Director suggestions skipped; keeping original prompts: %s",
                                redact(exc))
                director_payload = {
                    "version": 1,
                    "title": script.title,
                    "topic": script.topic,
                    "mode": "local_advisory",
                    "visual_treatment": (director_plan[0].get("visual_treatment") if director_plan else "none"),
                    "scenes": director_plan,
                }
                (folder / "director.json").write_text(
                    json.dumps(director_payload, indent=2, ensure_ascii=False), encoding="utf-8"
                )
                (folder / "director_notes.md").write_text(
                    director_notes_markdown(script, director_plan), encoding="utf-8"
                )
                log.info("Creative Director: added optional ideas for %d scenes", len(director_plan))
            except Exception as exc:
                # Direction, notes and metadata are non-essential production extras.
                director_plan = []
                log.warning("Creative Director skipped; continuing with the original script and visuals: %s",
                            redact(exc))
            try:
                (folder / "script.json").write_text(
                    json.dumps(script.to_dict(), indent=2, ensure_ascii=False), encoding="utf-8"
                )
            except Exception as exc:
                log.warning("Updated script metadata could not be saved; continuing: %s", redact(exc))
            # Per-scene rationale stays in director_notes.md and is shown only when requested in Studio.

            # A chat story's picture is mostly the phone screen: more cuts behind it would only cost time.
            shots = split_shots(timeline, speech.words, 0 if chat else s.max_shot_seconds)
            joins = [a.index == b.index for a, b in zip(shots, shots[1:])]
            T = s.transition_seconds if s.transition != "none" else 0.0
            background = background_item(s, total)
            split = background is not None and s.background_layout == "split"
            if background is not None:
                log.info("Background (%s): %s from %.0fs", s.background_layout, background.id,
                         background.extra.get("start", 0))

            self._step("footage", f"{len(timeline)} scenes, {len(shots)} shots")
            if background is not None and not split:
                # The whole Short plays over one continuous stretch of the background video.
                shots, joins, media, credits = [SceneTiming(0, 0.0, total)], [], [background], set()
            elif media_map:
                media = _media_for(shots, media_map)
                credits = set(credits or ())
            else:
                # Character Film keeps one continuity-anchored keyframe per scene and uses
                # camera coverage for extra cuts. Other formats get a distinct visual brief
                # for each timed shot, avoiding one still image carrying an entire scene.
                character_film = script.style == "fantasy"
                wanted = [st for st in shots if st.part == 0] if character_film else shots
                character_coverage = (
                    "medium close-up, speaker face clearly visible, natural eye-line",
                    "tight expressive face close-up, mouth unobstructed",
                    "over-the-shoulder angle with the active speaker in sharp foreground focus",
                    "three-quarter side angle, speaker face still clearly readable",
                    "medium shot showing the speaker gesturing and upper body",
                    "slightly low camera angle, same speaker and same continuous action",
                )
                visual_coverage = (
                    "wide establishing composition showing the real setting and scale",
                    "tight detail insert of the exact object or evidence being discussed",
                    "side-angle action composition showing the process in progress",
                    "top-down evidence or object detail with a clearly different layout",
                    "consequence or reaction composition showing what changed",
                    "alternate three-quarter perspective with foreground and background depth",
                )
                jobs = []
                for st in wanted:
                    scene = script.scenes[st.index]
                    prompt = scene.image_prompt
                    if character_film:
                        angle = character_coverage[st.part % len(character_coverage)]
                        prompt = (prompt.rstrip() + "\n\nSHOT COVERAGE: " + angle
                                  + ". This is a new camera setup for the same continuous scene. Preserve the exact established cast, face, hairstyle, costume, props, location, lighting and screen direction. Do not introduce anyone new. Keep the active speaker visibly speaking; do not change the dialogue or invent a different action.")
                    else:
                        angle = visual_coverage[st.part % len(visual_coverage)]
                        prompt = (prompt.rstrip() + "\n\nSHOT VARIATION: " + angle
                                  + ". This is a distinct cut within the same narrated scene, not a duplicate frame. Preserve the exact narrated subject, event, period and factual details, but change camera position, framing and visible action to fit this shot. Avoid repeating the previous composition or generic symbolic wallpaper unless that exact subject is required by the narration. No text, labels or watermark.")
                    jobs.append((scene.search_query, prompt, st.duration + T))
                # split layout: the footage fills the top half, so search for the shape of that half
                visuals = Visuals(replace(s, resolution=split_sizes(s)[0]) if split else s,
                                  self.history.used_media())
                got = dict(zip(((st.index, st.part) for st in wanted),
                               visuals.for_scenes(jobs, script.topic, work / "media", progress=self._sub)))
                media = []
                for st in shots:
                    exact = got.get((st.index, st.part))
                    if exact is not None:
                        media.append(exact)
                        continue
                    base = got.get((st.index, 0))
                    # Reuse the scene's first shot only if it is real, usable media.
                    # Never turn a failed later shot into a forced repeat of a generated background.
                    if base is not None and base.source != "generated":
                        media.append(base)
                    else:
                        media.append(MediaItem(
                            "generated", f"gradient-{st.index}-{st.part}", "generated",
                            query=script.scenes[st.index].search_query,
                        ))

                # Adaptive fallback: reuse a previous successful visual only when its metadata
                # strongly matches the failed shot. Prefer fresh media; don't force reuse when
                # the match is weak, and avoid repeating the immediately previous shot unless the
                # semantic match is especially strong.
                for pos, (st, item) in enumerate(zip(shots, media)):
                    # A director-requested gradient is the chosen visual, not a missing asset.
                    # Never replace it with a vaguely related photo from the same scene.
                    if not _can_adaptively_reuse(item):
                        continue
                    scene_query = script.scenes[st.index].search_query
                    ranked_reuse = []
                    for candidate_pos, candidate in enumerate(media):
                        if candidate.source == "generated" or candidate_pos == pos:
                            continue
                        # Never borrow another scene's image just because its metadata shares a
                        # keyword. That creates visibly repeated or misleading shots. Reuse is
                        # allowed only between split shots belonging to the same narrated scene.
                        if shots[candidate_pos].index != st.index:
                            continue
                        score = relevance(candidate, scene_query)
                        if score >= 0.58:
                            ranked_reuse.append((score, candidate_pos, candidate))
                    ranked_reuse.sort(key=lambda row: row[0], reverse=True)
                    for score, candidate_pos, candidate in ranked_reuse:
                        is_adjacent_repeat = abs(candidate_pos - pos) == 1
                        if is_adjacent_repeat and score < 0.76:
                            continue
                        media[pos] = candidate
                        log.info(
                            "Scene %d: adaptive visual reuse (match %.2f from shot %d)",
                            pos + 1, score, candidate_pos + 1,
                        )
                        break

                credits = visuals.credits
            # Sparse, episode-seeded treatments: clean footage is the default.
            effect_plan = choose_effects(script, shots, media)
            for item, effect in zip(media, effect_plan):
                item.extra["purffle_effect"] = effect
            active_effects = sum(1 for effect in effect_plan if effect.get("filter"))
            log.info("Visual accents: %d/%d shots treated; remaining shots stay clean", active_effects, len(effect_plan))
            # Carry director choices with each shot so the renderer can use them.
            for st, item in zip(shots, media):
                if 0 <= st.index < len(director_plan):
                    beat = director_plan[st.index]
                    item.extra["director_camera"] = beat.get("camera", "push_in")
                    if script.style == "fantasy" and item.kind == "image":
                        # Distinct generated keyframes get complementary camera moves.
                        camera_cycle = ("push_in", "pan_left", "pull_out", "pan_right", "tilt_up", "tilt_down")
                        item.extra["director_camera"] = camera_cycle[st.part % len(camera_cycle)]
                    item.extra["director_visual_mode"] = beat.get("visual_mode", "illustration")
                    item.extra["director_transition"] = beat.get("transition", "cut")
                    # Keep the complete native shot brief attached to the media item so
                    # render/review/export tools can inspect it without reparsing prompts.
                    for key in ("framing", "angle", "lens", "lighting", "emotion", "continuity_anchor", "character", "edit_role", "edit_note"):
                        if beat.get(key):
                            item.extra[f"director_{key}"] = beat[key]
            by_scene = {(st.index, st.part): m for st, m in zip(shots, media)}

            self._step("captions")
            chunks = caption_chunks(speech.words, s.caption_max_words, total=total)
            labels = ({chr(ord("A") + i): name for i, name in enumerate(script.cast[:6])}
                      if script.style in ("dialogue", "fantasy") and script.multi_speaker else None)
            messages = ([ChatMessage(sc.speaker, sc.narration, st) for sc, st in zip(script.scenes, speech.line_starts)]
                        if chat and speech.line_starts else None)
            card, card_until, on_screen = None, 0.0, chunks
            if script.style in CARD_STYLES:
                # The post card shows the title while it is read; captions start with the story.
                n0 = len(tokenize(script.scenes[0].narration, s.language))
                if 0 < n0 < len(speech.words):
                    card_until = min(speech.words[n0 - 1].end + 0.35, total * 0.6)
                    community, user = (script.cast + DEFAULT_CAST["reddit"][len(script.cast):])[:2]
                    card = (community, user, script.scenes[0].narration)
                    on_screen = caption_chunks(speech.words[n0:], s.caption_max_words, total=total)
            emoji = []  # each scene's emoji pops up as the scene starts (not over a chat or a post card)
            for k, (sc, tm) in enumerate(zip(script.scenes, timeline)):
                if sc.emoji and not chat and not (card and k == 0):
                    emoji.append((tm.start + 0.05, min(tm.end, tm.start + 1.65), sc.emoji))
            creator_panels = []
            # Comedy cards are optional punctuation, not a required feature of every
            # comedy/gaming upload. Most videos get none; a few get one well-spaced beat.
            if (script.style in {"comedy", "gaming"} and not chat and not card
                    and random.Random(int(hashlib.sha256((script.topic + "|joke-gate").encode()).hexdigest()[:8], 16)).random() < 0.38):
                joke_pool = [
                    ("THE PLAN", "Everything was under control.", "Narrator: it was not."),
                    ("SMOOTH MOVE", "A flawless strategy.", "Apart from the part that failed."),
                    ("PLOT TWIST", "Nobody saw that coming.", "Especially the person doing it."),
                    ("CONFIDENCE", "100% confidence.", "Approximately 4% preparation."),
                    ("EXPERT MODE", "That looked intentional.", "Let's go with that."),
                    ("QUICK UPDATE", "The situation has changed.", "The situation is now worse."),
                    ("BIG BRAIN", "A truly advanced technique.", "Peer review is pending."),
                    ("MISSION STATUS", "Technically still a success.", "Terms and conditions apply."),
                ]
                joke_rng = random.Random(int(hashlib.sha256((script.topic + "|visual-jokes").encode()).hexdigest()[:8], 16))
                eligible = [i for i, (scene, tm) in enumerate(zip(script.scenes, timeline))
                            if tm.end - tm.start >= 2.4 and len((scene.narration or "").split()) >= 5]
                joke_count = min(1, len(eligible))
                if joke_count:
                    for joke_i in sorted(joke_rng.sample(eligible, joke_count)):
                        tm = timeline[joke_i]
                        kicker, title, body = joke_rng.choice(joke_pool)
                        start = min(tm.end - 1.35, tm.start + max(0.35, (tm.end - tm.start) * 0.48))
                        end = min(tm.end - 0.08, start + 1.15)
                        if end > start + 0.55:
                            creator_panels.append((start, end, kicker, title, body))
            number_badges = []
            if script.style == "listicle" and not chat and not card:
                for scene_time in timeline:
                    start = scene_time.start + 0.05
                    end = min(scene_time.end, start + 1.8)
                    if end > start + 0.2:
                        number_badges.append((start, end, scene_time.index + 1))
            chosen_treatment = director_plan[0].get("visual_treatment", "kinetic_typography") if director_plan else "kinetic_typography"
            if chosen_treatment == "floating_panels" and not chat and not card:
                for panel_i, (scene, scene_time) in enumerate(zip(script.scenes, timeline)):
                    narration = " ".join((scene.narration or "").split())
                    words = narration.split()
                    if not words or scene_time.end - scene_time.start < 1.6:
                        continue
                    # Keep each panel short enough to read on a phone; narration remains the source of truth.
                    title = " ".join(words[:min(7, len(words))]).strip(" ,.:;!?")
                    body = " ".join(words[7:15]).strip(" ,.:;!?")
                    if len(title) < 8:
                        title = narration[:52].strip(" ,.:;!?")
                    if not body:
                        body = " ".join(words[-min(5, len(words)):]).strip(" ,.:;!?")
                    span = scene_time.end - scene_time.start
                    start = max(scene_time.start + 0.12, scene_time.end - min(3.2, max(1.8, span * 0.68)))
                    end = min(scene_time.end - 0.08, start + min(3.0, max(1.6, span - 0.25)))
                    if end > start + 0.7:
                        creator_panels.append((start, end, f"KEY IDEA {panel_i+1}", title, body))
            plan = build_overlays(s, on_screen, total, script.hook_text, work, labels=labels, chat=messages,
                                  contact=script.speaker_name("A"), card=card, card_until=card_until,
                                  emphasis={k for sc in script.scenes for k in sc.emphasis}, emoji=emoji,
                                  creator_panels=creator_panels, number_badges=number_badges)

            self._step("render", f"{s.width}x{s.height}")
            video = folder / ("short.mp4" if s.vertical else "video.mp4")
            effects = sfx.events_for(scene_starts=[st.start for st, j in zip(shots[1:], joins) if not j],
                                     message_starts=speech.line_starts if messages else None,
                                     hook=bool(plan.hook_until or plan.card_until))
            # Add sparse director-picked accents only when they will not collide with an existing cue.
            if s.sound_effects and s.sfx_volume > 0 and not messages:
                last_directed_sound = -10.0
                for beat, tm in zip(director_plan, timeline):
                    cue = beat.get("sound", "none")
                    if cue in ("hit", "pop", "whoosh") and tm.start - last_directed_sound >= 1.4:
                        if cue == "hit" or not any(abs(t - tm.start) < 0.35 for t, _ in effects):
                            effects.append((max(0.05, tm.start), cue))
                            last_directed_sound = tm.start
            render_video(s, media, [st.duration for st in shots], speech.audio, total, plan, video, work, joins,
                         progress=self._sub, effects=effects, background=background if split else None,
                         narrator_topic=script.topic)

            self._step("check")
            info = ffmpeg.probe(video)
            if (info["width"], info["height"]) != s.resolution or abs(info["duration"] - total) > 0.5:
                raise RuntimeError(f"Render check failed: got {info['width']}x{info['height']} "
                                   f"{info['duration']:.2f}s, expected {s.width}x{s.height} {total:.2f}s")
            # The muxer can finish a fraction of a second before the requested audio timeline.
            # Fit captions to the measured file, preserving every readable caption and ordering.
            fitted = []
            cursor = 0.0
            for chunk in chunks:
                start = max(cursor, 0.0, float(chunk.start))
                if start >= info["duration"]:
                    break
                end = min(float(chunk.end), info["duration"])
                if end <= start:
                    end = min(info["duration"], start + 0.04)
                if end <= start or not chunk.text.strip():
                    continue
                chunk.start, chunk.end = round(start, 3), round(end, 3)
                fitted.append(chunk)
                cursor = chunk.end
            chunks = fitted
            cover_at = pick_cover(video, folder / "cover.jpg", work, total=info["duration"], avoid=[st.start for st in shots[1:]],
                                  until=card_until or plan.hook_until or min(2.8, info["duration"] * 0.4))
            (folder / "captions.srt").write_text(srt(chunks), encoding="utf-8")

            title = final_title(script, s)
            # Twemoji has its own attribution requirement, independent of stock-footage
            # credits. Add it whenever emoji artwork was actually rendered.
            extra = [EMOJI_CREDIT] if plan.emoji else []
            description = final_description(script, credits, s, extra=extra)
            chapters = longform_chapters(script, timeline, info["duration"])
            if chapters:
                description = (description.rstrip() + "\n\n" + chapter_description(chapters)).strip()
                log.info("YouTube chapters: %d", len(chapters))
            localizations = {}
            wanted = [x for x in s.localize_metadata if x != s.language]
            if wanted and self.llm is not None and not s.offline:
                try:
                    for lang, v in localize_metadata(self.llm, script, wanted).items():
                        localized_description = final_description(script, credits, s, v["description"], extra)
                        if chapters:
                            localized_description = (localized_description.rstrip() + "\n\n"
                                                      + chapter_description(chapters)).strip()
                        localizations[lang] = {"title": final_title(script, s, v["title"]),
                                               "description": localized_description}
                    log.info("Title and description localised: %s", ", ".join(localizations) or "none")
                except Cancelled:
                    raise
                except Exception as e:  # a nicety: never fail the video over it
                    log.warning("Localising the title and description failed: %s", redact(e))
            # Record actual visual coverage, not just the number of requested scenes. This makes
            # fallback-heavy renders visible in the library and gives the next quality pass real data.
            visual_total = len(media)
            # A file existing is not enough: downloaded stock must have a meaningful metadata
            # match to its own scene. Prompt-generated AI images are scene-directed by construction;
            # generic library art and gradients never count as evidence.
            scene_matches = 0
            visual_audit = []
            for shot, item in zip(shots, media):
                scene = script.scenes[shot.index] if shot.index < len(script.scenes) else None
                scene_query = scene.search_query if scene else script.topic
                metadata = item.text or item.extra.get("description") or item.extra.get("categories")
                match_score = relevance(item, scene_query) if metadata else 0.0
                file_ok = item.path is not None and item.path.is_file()
                is_ai_visual = item.source in AI_SOURCES and file_ok
                # Use the same scene-specific acceptance rule as media retrieval.
                # A second, stricter token-ratio check here previously marked already
                # accepted Commons/Pexels/Pixabay assets as 0% coverage.
                is_matched_stock = (
                    item.source not in ("generated", "library") and item.source not in AI_SOURCES
                    and file_ok and bool(metadata)
                    and _strong_stock_match(
                        item, scene_query,
                        _director_search_query(scene.image_prompt) if scene else "",
                        scene.image_prompt if scene else "",
                    )
                )
                matched = bool(is_ai_visual or is_matched_stock)
                if matched:
                    scene_matches += 1
                visual_audit.append({
                    "shot": len(visual_audit) + 1,
                    "scene": shot.index + 1,
                    "start": round(shot.start, 2),
                    "end": round(shot.end, 2),
                    "query": scene_query,
                    "source": item.source,
                    "asset_id": item.id,
                    "metadata_available": bool(metadata),
                    "relevance_score": round(match_score, 3),
                    "file_available": file_ok,
                    "scene_match_approved": matched,
                    "review_note": (
                        "AI-generated scene visual" if is_ai_visual else
                        "Metadata match accepted" if is_matched_stock else
                        "Fallback or weakly evidenced match; manual review recommended"
                    ),
                })
            visual_real = scene_matches
            visual_coverage = round(100 * visual_real / visual_total) if visual_total else 0
            if visual_coverage < 80:
                log.warning("Visual coverage is only %d%% (%d/%d shots have real media)",
                            visual_coverage, visual_real, visual_total)
            else:
                log.info("Visual coverage: %d%% (%d/%d shots have real media)",
                         visual_coverage, visual_real, visual_total)
            target_delta = abs(info["duration"] - s.target_seconds) / max(1, s.target_seconds)
            duration_delta_seconds = abs(info["duration"] - s.target_seconds)
            duration_tolerance = (s.target_seconds * LONGFORM_RUNTIME_TOLERANCE
                                  if script.style == "longform" else DURATION_TOLERANCE_SECONDS)
            duration_ok = duration_delta_seconds <= duration_tolerance
            visuals_ok = visual_coverage >= 70
            # Unknown scores are not a publishing pass: if Script Doctor could not
            # grade the script, leave the finished render for creator review.
            # If Script Doctor is explicitly disabled, do not treat the
            # intentionally absent score as a failed review. A real low score
            # still blocks publishing whenever review was enabled.
            script_score_ok = (
                s.script_review == "off"
                or (script.score is not None and script.score >= MIN_SCRIPT_SCORE_FOR_PUBLISH)
            )
            captions_ok = bool(chunks) and all(
                chunk.end > chunk.start
                and chunk.start >= 0
                and chunk.end <= info["duration"] + 0.25
                and bool(chunk.text.strip())
                for chunk in chunks
            ) and all(
                a.start <= b.start and a.end <= b.start + 0.08
                for a, b in zip(chunks, chunks[1:])
            )
            # Duration is reported for context, not used to reject a coherent finished video.
            publish_ready = visuals_ok and captions_ok and script_score_ok and (duration_ok if script.style == "longform" else True)
            quality_report = {
                "target_seconds": s.target_seconds,
                "actual_seconds": round(info["duration"], 2),
                "duration_deviation_percent": round(target_delta * 100, 1),
                "duration_deviation_seconds": round(duration_delta_seconds, 2),
                "duration_tolerance_seconds": duration_tolerance,
                "duration_ok": duration_ok,
                "visual_coverage_percent": visual_coverage,
                "visual_coverage_ok": visuals_ok,
                "visual_audit": visual_audit,
                "script_score": script.score,
                "script_score_floor": MIN_SCRIPT_SCORE_FOR_PUBLISH,
                "script_score_ok": script_score_ok,
                "captions_ok": captions_ok,
                "publish_ready": publish_ready,
                "reasons": [],
            }
            if not duration_ok:
                log.info(
                    "Runtime differs from requested %ss by %.1fs; keeping the complete rendered story.",
                    s.target_seconds, duration_delta_seconds,
                )
            if not visuals_ok:
                quality_report["reasons"].append(
                    "Fewer than 70% of shots use scene assets; generic artwork/gradients do not count as visual evidence."
                )
                log.warning("Quality gate: visual coverage is only %d%%", visual_coverage)
            if not script_score_ok:
                quality_report["reasons"].append(
                    f"Script Doctor score {script.score}/100 is below the publishing floor "
                    f"of {MIN_SCRIPT_SCORE_FOR_PUBLISH}; creator review required."
                )
                log.warning("Quality gate: script score %s is below %d",
                            script.score, MIN_SCRIPT_SCORE_FOR_PUBLISH)
            if not captions_ok:
                quality_report["reasons"].append(
                    "Caption timing is empty, reversed, or out of sequence; inspect narration alignment."
                )
                log.warning("Quality gate: caption timing validation failed")
            (folder / "quality_report.json").write_text(
                json.dumps(quality_report, indent=2, ensure_ascii=False), encoding="utf-8"
            )
            meta = {
                "title": title, "description": description, "tags": script.tags,
                "category_id": script.category_id, "language": s.language,
                "topic": script.topic, "source": pick.source, "style": script.style,
                "visual_treatment": (director_plan[0].get("visual_treatment") if director_plan else "kinetic_typography"),
                "duration": round(info["duration"], 2), "resolution": f"{s.width}x{s.height}",
                "llm": writer, "score": script.score, "rubric": script.rubric, "review": script.review,
                "search_keywords": pick.keywords, "localizations": localizations, "cover_at": round(cover_at, 2),
                "cast": script.cast,
                "chapters": chapters,
                "voice": f"{speech.engine}:{speech.voice}", "timing": speech.timing,
                "visual_coverage_percent": visual_coverage,
                "visual_matched_shots": visual_real, "visual_real_shots": visual_real,
                "visual_total_shots": visual_total,
                "quality": quality_report,
                "mature_tone": bool(s.mature_tone),
                "visuals": [{"source": m.source, "id": m.id, "kind": m.kind, "query": m.query}
                            for m in media + ([background] if split else [])],
                "parent_id": parent_id, "created_at": now_iso(),
            }
            (folder / "metadata.json").write_text(json.dumps(meta, indent=2, ensure_ascii=False))

            rid = self.history.add_video(
                subject=pick.subject, source=pick.source, topic=script.topic, style=script.style,
                language=s.language, title=title, description=description, tags=script.tags,
                folder=str(folder), video_path=str(video), duration=info["duration"],
                llm=meta["llm"], voice=meta["voice"],
                # A failed publishing gate is a review state only when publication was requested.
                # A local/offline render is still a completed render; its quality report retains
                # the gate failure and automatic publishing remains blocked.
                status="needs-review" if upload and not publish_ready else "rendered",
                score=script.score, parent_id=parent_id, mature_tone=int(bool(s.mature_tone)))
            state["record_id"] = rid
            if not media_map:
                self.history.mark_media([m.key for m in media if m.source not in REUSABLE_SOURCES])
            if pick.key and not parent_id:
                self.history.mark_topic(pick.key)
            if pick.idea_id and not parent_id:
                self.history.link_idea(pick.idea_id, rid)

            took = time.time() - t0
            log.info("Rendered %s (%.1fs video) in %.0fs -> %s", title, info["duration"], took, video)
            result = Result(True, title, folder, video, "rendered", seconds=took, record_id=rid,
                            score=script.score, language=s.language)
            if upload and publish_ready:
                self._step("upload")
                self.upload_record(rid, result)
            elif upload:
                result.status = "needs-review"
                result.reason = "; ".join(quality_report["reasons"])
                log.error("Publishing blocked by quality gate: %s", result.reason)
                notify.send(s, "failed", title=title, detail="Publishing blocked for review: " + result.reason)
            else:
                notify.send(s, "rendered", title=title, detail=str(video))

            for lang in [x for x in dict.fromkeys(languages or []) if x != s.language]:
                self._step("translate", lang)
                # A translated copy must not bypass a failed quality gate on the source video.
                result.variants.append(self._translation(
                    script, pick, writer, lang, s, by_scene, credits, rid,
                    upload and publish_ready,
                ))
            self._step("done", title)
            return result
        finally:
            if not os.getenv("KEEP_WORK"):
                shutil.rmtree(work, ignore_errors=True)

    def _translation(self, script: Script, pick: Topic, writer: str, lang: str, s: Settings,
                     by_scene: dict[tuple[int, int], MediaItem], credits: set[str], parent_id: int,
                     upload: bool) -> Result:
        t0 = time.time()
        try:
            if self.llm is None:
                raise RuntimeError("translations need an LLM (not available in demo mode)")
            translated = translate_script(self.llm, script, lang)
            translated.score, translated.review, translated.rubric = script.score, script.review, script.rubric
            log.info("Translated to %s: %s", lang, translated.title)
            self._quiet = True  # the copy's own stages are one "translate" step for the progress bar
            try:
                return self.produce(translated, pick, writer, upload=upload, t0=t0, media_map=by_scene,
                                    credits=credits, parent_id=parent_id,
                                    settings=replace(s, language=lang, tts_voice="", tts_voice_b=""))
            finally:
                self._quiet = False
        except (youtube.NotAuthorized, Cancelled):
            raise
        except Exception as e:  # including LLMConfigError: the original video is already made
            log.error("Translation to %s failed: %s", lang, redact(e))
            return Result(False, status="failed", error=redact(e), language=lang, seconds=time.time() - t0)

    # ------------------------------------------------------------------ uploading
    @property
    def _refused_on(self) -> str:
        """The quota day on which YouTube itself refused an upload. Kept in the history database, so every
        Studio job, a restarted autopilot and the MCP server all know it."""
        return self.history.get_meta("youtube_refused_on") or ""

    @_refused_on.setter
    def _refused_on(self, day: str) -> None:
        self.history.set_meta("youtube_refused_on", day or None)

    def quota_left(self) -> int:
        day = quota_day_start()
        if self._refused_on == day:  # YouTube said no today: nothing more goes up until the reset
            return 0
        return self.s.daily_upload_limit - self.history.uploads_since(day)

    def upload_record(self, rid: int, result: Result | None = None) -> str:
        """Publish a rendered video to every PUBLISH_TO destination it hasn't reached yet: YouTube (uploaded,
        or scheduled into the next free slot) and the other networks (see crosspost). Calling it again only
        retries what didn't go out. Returns the video's new status."""
        rec = self.history.get(rid)
        if not rec or not rec.get("video_path") or not Path(rec["video_path"]).exists():
            log.error("Video #%s has no file to upload", rid)
            return "missing"
        if rec.get("mature_tone"):
            message = "This video was created with Dark & Mature Themes and is private-only; approval, scheduling and publishing are disabled."
            log.warning("Video #%d is private-only because Dark & Mature Themes was enabled", rid)
            if result:
                result.status, result.error = "private-only", message
            return "private-only"
        if not self.s.upload:
            message = "Publishing is disabled (UPLOAD=false). Enable it explicitly in .env before uploading."
            log.warning("%s", message)
            if result:
                result.status, result.error = "disabled", message
            return "disabled"
        to = list(dict.fromkeys(self.s.publish_to or ["youtube"]))
        folder = Path(rec["folder"])
        meta_file = folder / "metadata.json"
        meta = json.loads(meta_file.read_text()) if meta_file.exists() else {}
        posted = dict(meta.get("published") or {})
        on_youtube = "youtube" in to and not rec.get("youtube_id")
        others = [p for p in to if p != "youtube" and (posted.get(p) or {}).get("status") not in crosspost.DONE]
        if not on_youtube and not others:
            log.info("Video #%d is already on %s", rid, ", ".join(to))
            return rec["status"]
        if self.quota_left() <= 0:
            log.warning("Daily upload limit (%d) reached — video #%d queued for tomorrow", self.s.daily_upload_limit, rid)
            self.history.update_video(rid, status="queued")
            if result:
                result.status = "queued"
            notify.send(self.s, "queued", title=rec["title"], detail="daily upload limit reached")
            return "queued"
        status = rec["status"]
        when = _future(rec.get("publish_at"))
        if on_youtube:
            # A creator-selected time takes precedence over configured default slots.
            when = _future(rec.get("publish_at")) or youtube.next_publish_slot(self.s, self.history.scheduled_times())
            status = self._to_youtube(rid, rec, meta, folder, when, result)
            if status not in ("uploaded", "scheduled"):
                when = None
        elif "youtube" not in to and when is None and not posted:
            when = youtube.next_publish_slot(self.s, self.history.scheduled_times())  # the slot is for the networks
        if others:
            results = crosspost.publish(self.s, Path(rec["video_path"]), meta, others, when)
            posted.update({p: r.to_dict() for p, r in results.items()})
            meta["published"] = posted
            meta_file.write_text(json.dumps(meta, indent=2, ensure_ascii=False))
            out = [r for r in results.values() if r.status in crosspost.DONE]
            failed = [r for r in results.values() if r.status not in crosspost.DONE]
            for r in out:
                notify.send(self.s, "uploaded", title=f"{rec['title']} on {r.platform}", url=r.url, detail=r.status)
            for r in failed:
                notify.send(self.s, "failed", title=f"{rec['title']} on {r.platform}", detail=r.error)
            if "youtube" not in to:  # without YouTube, the video's status is where the networks stand
                ok = bool(out) or any((posted.get(p) or {}).get("status") in crosspost.DONE for p in to)
                status = ("scheduled" if when and out and all(r.status == "scheduled" for r in out) else
                          "uploaded") if ok else "failed"
                self.history.update_video(
                    rid, status=status, uploaded_at=now_iso() if ok else rec.get("uploaded_at"),
                    publish_at=youtube.to_rfc3339(when) if when and ok else rec.get("publish_at"),
                    error=None if not failed else "; ".join(f"{r.platform}: {r.error}" for r in failed)[:500])
            if result:
                result.posts = {p: posted[p] for p in others}
                if "youtube" not in to:
                    result.status = status
        # The MP4 can go once every destination has it (KEEP_VIDEOS=false); otherwise a retry needs it.
        youtube_done = "youtube" not in to or status in ("uploaded", "scheduled")
        everywhere = youtube_done and all((posted.get(p) or {}).get("status") in crosspost.DONE
                                          for p in to if p != "youtube")
        if everywhere and not self.s.keep_videos:
            Path(rec["video_path"]).unlink(missing_ok=True)
            self.history.update_video(rid, video_path=None)
        return status

    def _to_youtube(self, rid: int, rec: dict, meta: dict, folder: Path, publish, result: Result | None) -> str:
        made_for_kids = self.s.made_for_kids
        if self.s.audience_mode != "manual":
            try:
                from .audience import classify_made_for_kids
                script_file = folder / "script.json"
                script_data = json.loads(script_file.read_text(encoding="utf-8")) if script_file.exists() else {}
                decision = classify_made_for_kids(rec["title"], rec["description"] or "", script_data)
                if decision is True:
                    made_for_kids = True
                    log.info("Audience check: strong child-directed signals; marking Made for Kids")
                else:
                    log.info("Audience check: no strong child-directed signals; using configured MADE_FOR_KIDS=%s",
                             made_for_kids)
            except Exception as e:
                log.warning("Audience classification unavailable; using configured MADE_FOR_KIDS: %s", e)
        body = youtube.build_body(self.s, rec["title"], rec["description"] or "",
                                  json.loads(rec["tags"] or "[]"), meta.get("category_id", "27"),
                                  meta.get("language", self.s.language), publish,
                                  localizations=meta.get("localizations"), made_for_kids=made_for_kids)
        try:
            resp = youtube.upload(self.s, Path(rec["video_path"]), body)
        except youtube.QuotaExceeded:
            log.warning("YouTube refused the upload (quota or upload limit) — video #%d queued until midnight Pacific",
                        rid)
            self._refused_on = quota_day_start()
            self.history.update_video(rid, status="queued")
            if result:
                result.status = "queued"
            notify.send(self.s, "queued", title=rec["title"], detail="YouTube's upload limit reached")
            return "queued"
        except youtube.NotAuthorized:
            raise
        except Exception as e:
            log.error("Upload of #%d failed: %s", rid, e)
            self.history.update_video(rid, status="failed", error=str(e)[:500])
            if result:
                result.status, result.error = "upload-failed", str(e)
            notify.send(self.s, "failed", title=rec["title"], detail=f"upload failed: {redact(e)}")
            return "failed"
        vid = resp.get("id")
        if vid and self.s.upload_captions:
            lang = meta.get("language", self.s.language)
            youtube.upload_captions(self.s, vid, folder / "captions.srt", lang,
                                    LANGUAGES.get(lang.split("-")[0], lang))
        status = "scheduled" if publish else "uploaded"
        publish_iso = youtube.to_rfc3339(publish) if publish else None
        self.history.update_video(rid, status=status, youtube_id=vid, uploaded_at=now_iso(), publish_at=publish_iso,
                                  error=None)
        when = f", goes public {publish.strftime('%a %d %b %H:%M %Z')}" if publish else ""
        log.info("%s: https://youtube.com/shorts/%s%s", status.capitalize(), vid, when)
        notify.send(self.s, status, title=rec["title"], url=f"https://youtube.com/shorts/{vid}",
                    detail=f"public {publish.strftime('%a %d %b %H:%M %Z')}" if publish else "")
        if result:
            result.status, result.youtube_id, result.publish_at = status, vid, publish_iso
        return status

    def flush_queue(self, include_rendered: bool = False) -> int:
        statuses = ("queued", "rendered") if include_rendered else ("queued",)
        done = 0
        for rec in self.history.pending_uploads(statuses):
            if self.quota_left() <= 0:
                break
            if self.upload_record(rec["id"]) in ("uploaded", "scheduled"):
                done += 1
        return done

    def delete(self, rid: int) -> bool:
        """Remove a video from the library and delete its folder (never touches YouTube)."""
        rec = self.history.get(rid)
        if not rec:
            return False
        folder = Path(rec["folder"]) if rec.get("folder") else None
        if folder and folder.is_dir() and folder.resolve().is_relative_to(self.s.out_path.resolve()):
            shutil.rmtree(folder, ignore_errors=True)
        self.history.delete_video(rid)
        return True

    # ------------------------------------------------------------------ autopilot
    def autopilot(self, *, count: int | None = None, once: bool = False, upload: bool | None = None,
                  topic: str | None = None, source: str | None = None) -> int:
        s = self.s
        upload = s.upload if upload is None else upload
        produced, batch, empty_batches = 0, 0, 0
        mode = "upload" if upload else "no-upload"
        _ = self.llm  # fail fast on LLM configuration problems
        log.info("Autopilot started (%s, batch %d, workers %d%s)", mode, s.batch_size, s.workers,
                 f", target {count}" if count else "")
        try:
            while True:
                batch += 1
                if s.learn_from_stats and time.time() - self._stats_synced > 12 * 3600:
                    analytics.sync_stats(s, self.history)
                    self._stats_synced = time.time()
                if upload:
                    self.flush_queue()
                    if self.quota_left() <= 0 and self.history.pending_uploads():
                        wait = seconds_until_quota_reset()
                        log.info("Upload limit reached and videos are queued; sleeping %.1fh until quota resets",
                                 wait / 3600)
                        time.sleep(wait)
                        continue
                n = s.batch_size if count is None else min(s.batch_size, count - produced)
                workers = min(s.workers, n)
                with concurrent.futures.ThreadPoolExecutor(max_workers=workers) as ex:
                    # Parallel videos each get their own Studio: progress, timing and cancel state are per video.
                    makers = [self] if workers == 1 else [Studio(s) for _ in range(n)]
                    futs = [ex.submit(makers[i % len(makers)].make, topic, source=source, upload=upload)
                            for i in range(n)]
                    results = [f.result() for f in futs]
                ok = sum(r.ok for r in results)
                produced += ok
                log.info("Batch %d: %d/%d succeeded (total %d)", batch, ok, n, produced)
                empty_batches = empty_batches + 1 if ok == 0 else 0
                if once or (count is not None and produced >= count):
                    break
                if empty_batches >= 3:
                    log.error("Three batches in a row produced nothing — stopping. Check the log above.")
                    break
                if s.batch_delay:
                    log.info("Next batch in %ds", s.batch_delay)
                    time.sleep(s.batch_delay)
        except KeyboardInterrupt:
            log.info("Stopped by user.")
        return produced
