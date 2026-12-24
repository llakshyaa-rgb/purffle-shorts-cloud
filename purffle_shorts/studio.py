"""PurffleShorts Studio — a local web app (standard library only, no build step).

    purffle-shorts studio        -> http://127.0.0.1:8765

Create videos (or draft and edit the script first), watch every stage live, browse and play the library,
plan ideas, clip long videos, read channel stats and check the setup. It binds to localhost, refuses
requests addressed to any other host name (DNS rebinding), and every write needs a per-session token,
so other websites can't drive it from your browser.
"""

from __future__ import annotations

import base64
import hmac
import json
import logging
import mimetypes
import math
import os
import queue
import re
import secrets
import threading
import time
import webbrowser
from dataclasses import dataclass, field, replace
from http import HTTPStatus
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

from . import __version__
from .config import ASPECTS, Settings, aspect_resolution

log = logging.getLogger("purffle")

WEB = Path(__file__).parent / "web"
FILES = ("short.mp4", "video.mp4", "cover.jpg", "captions.srt", "metadata.json", "script.json", "director.json", "director_notes.md", "clip_ideas.json")
STATIC = {"app.js": "text/javascript; charset=utf-8", "app.css": "text/css; charset=utf-8",
          "icon.svg": "image/svg+xml"}
LOCAL_HOSTS = {"127.0.0.1", "localhost", "[::1]", "::1"}


@dataclass
class Job:
    id: int
    kind: str                       # make | draft | clip | plan | upload | stats
    params: dict
    label: str = ""
    status: str = "queued"          # queued | running | done | failed | cancelled
    stage: str = ""
    pct: int = 0
    message: str = ""
    log: list[str] = field(default_factory=list)
    result: dict = field(default_factory=dict)
    created: float = field(default_factory=time.time)
    started: float | None = None
    finished: float | None = None
    eta_fn: object = field(default=None, repr=False)   # the running Studio's eta(), while it runs

    def public(self, full_log: bool = False) -> dict:
        eta = None
        if self.status == "running" and callable(self.eta_fn):
            try:
                eta = self.eta_fn()
            except Exception:
                eta = None
        return {"id": self.id, "kind": self.kind, "label": self.label, "status": self.status, "stage": self.stage,
                "pct": self.pct, "message": self.message, "result": self.result, "created": self.created,
                "started": self.started, "finished": self.finished, "eta": eta,
                "log": self.log if full_log else self.log[-60:]}


class _JobLog(logging.Handler):
    """Copies log lines produced by the worker thread into the running job."""

    def __init__(self, studio: StudioServer):
        super().__init__(logging.INFO)
        self.studio = studio
        self.setFormatter(logging.Formatter("%(asctime)s %(message)s", "%H:%M:%S"))

    def emit(self, record: logging.LogRecord) -> None:
        job = self.studio.current
        if job is None:
            return
        # One job runs at a time, so the worker's own thread pools (voices, footage, segments) belong to it.
        if record.threadName == "studio-worker" or record.threadName.startswith("ThreadPoolExecutor"):
            job.last_activity = time.time()
            # Mirror resumable-upload byte progress into the visible job progress bar.
            match = re.search(r"Upload (\d+)%", record.getMessage())
            if match:
                job.stage = "upload"
                job.pct = max(job.pct, min(100, int(match.group(1))))
                job.message = "Uploading video"
            self.studio._append_job_log(job, self.format(record))
            self.studio.changed()


def _choice(value, allowed, default=None):
    return value if value in allowed else default


class StudioServer:
    def __init__(self, settings: Settings):
        from .pipeline import Studio
        self.settings = settings
        self.studio = Studio(settings)
        self._log_lock = threading.Lock()
        self.log_dir = settings.data_path / "logs"
        self.log_dir.mkdir(parents=True, exist_ok=True)
        # STUDIO_TOKEN fixes the write token, so scripts and tools like n8n can call the API (see docs/api.md)
        self.token = os.getenv("STUDIO_TOKEN", "").strip() or secrets.token_urlsafe(24)
        self.jobs: dict[int, Job] = {}
        self.queue: queue.Queue[Job] = queue.Queue()
        self.current: Job | None = None
        self._next = 1
        self._lock = threading.Lock()
        # Serialize snapshot + SQLite write, not just the in-memory copy. Otherwise an
        # older queued snapshot can finish writing after the worker's running snapshot.
        self._persist_lock = threading.Lock()
        self._voices: dict[str, list] = {}
        self.version = 0                       # bumped on every job change; the event stream waits on it
        self._changed = threading.Condition()
        self._restore_jobs()
        logging.getLogger().addHandler(_JobLog(self))
        threading.Thread(target=self._worker, name="studio-worker", daemon=True).start()

    JOBS_META_KEY = "studio_jobs_v1"

    def _persist_jobs(self) -> None:
        """Persist a bounded, ordered queue snapshot so queued work survives Studio restarts."""
        try:
            with self._persist_lock:
                with self._lock:
                    rows = []
                    for job in sorted(self.jobs.values(), key=lambda item: item.id)[-100:]:
                        rows.append({
                            "id": job.id, "kind": job.kind, "params": job.params, "label": job.label,
                            "status": job.status, "stage": job.stage, "pct": job.pct, "message": job.message,
                            "log": job.log[-80:], "result": job.result, "created": job.created,
                            "started": job.started, "finished": job.finished,
                        })
                self.studio.history.set_meta(self.JOBS_META_KEY, json.dumps(rows, ensure_ascii=False, default=str))
        except Exception:
            log.warning("Could not persist Studio queue snapshot", exc_info=True)

    def _restore_jobs(self) -> None:
        """Resume jobs that never started; mark in-flight jobs interrupted rather than risking duplicate uploads."""
        try:
            raw = self.studio.history.get_meta(self.JOBS_META_KEY)
            rows = json.loads(raw or "[]")
            if not isinstance(rows, list):
                return
            for data in rows[-100:]:
                if not isinstance(data, dict) or data.get("kind") not in {"make", "draft", "clip", "plan", "upload", "stats", "learn", "refresh"}:
                    continue
                try:
                    job = Job(
                        id=int(data["id"]), kind=data["kind"], params=data.get("params") or {},
                        label=str(data.get("label") or data["kind"]),
                        status=str(data.get("status") or "queued"), stage=str(data.get("stage") or ""),
                        pct=int(data.get("pct") or 0), message=str(data.get("message") or ""),
                        log=list(data.get("log") or [])[-80:], result=data.get("result") or {},
                        created=float(data.get("created") or time.time()),
                        started=data.get("started"), finished=data.get("finished"),
                    )
                except (KeyError, TypeError, ValueError):
                    continue
                if job.status == "running":
                    job.status = "failed"
                    job.finished = time.time()
                    job.message = "Studio restarted while this job was running. Check the Library before retrying to avoid duplicate uploads."
                    job.result = {"error": job.message, "interrupted": True}
                elif job.status not in {"queued", "done", "failed", "cancelled"}:
                    continue
                self.jobs[job.id] = job
                self._next = max(self._next, job.id + 1)
                if job.status == "queued":
                    self.queue.put(job)
            self._persist_jobs()
        except Exception:
            log.warning("Could not restore Studio queue snapshot", exc_info=True)

    def _append_job_log(self, job: Job, message: str) -> None:
        """Persist a redacted job event independently of the browser's in-memory log view."""
        from .utils import redact
        stamp = time.strftime("%Y-%m-%d %H:%M:%S")
        line = f"{stamp} {redact(message)}"
        with self._log_lock:
            job.log.append(line)
            del job.log[:-400]
            path = self.log_dir / f"job-{job.id:06d}.log"
            try:
                with path.open("a", encoding="utf-8") as stream:
                    stream.write(line + "\n")
            except OSError:
                pass  # Logging must never recurse or interrupt the video job.

    def changed(self) -> None:
        with self._changed:
            self.version += 1
            self._changed.notify_all()

    def wait_change(self, seen: int, timeout: float) -> int:
        with self._changed:
            self._changed.wait_for(lambda: self.version != seen, timeout=timeout)
            return self.version

    def jobs_public(self, limit: int = 7, full_log: bool = False) -> list[dict]:
        ordered = sorted(self.jobs.values(), key=lambda j: j.id, reverse=True)
        active = [j for j in ordered if j.status in {"queued", "running"}]
        finished = [j for j in ordered if j.status not in {"queued", "running"}]
        visible = active + finished[:max(0, limit - len(active))]
        visible.sort(key=lambda j: j.id, reverse=True)
        return [j.public(full_log=full_log) for j in visible]

    # ------------------------------------------------------------------ jobs
    def submit(self, kind: str, params: dict, label: str = "") -> Job:
        with self._lock:
            job = Job(self._next, kind, params, label=label or kind)
            self._next += 1
            self.jobs[job.id] = job
            for old in sorted(self.jobs)[:-100]:  # keep the list bounded
                if self.jobs[old].status not in ("queued", "running"):
                    del self.jobs[old]
        self.queue.put(job)
        self._persist_jobs()
        self.changed()
        return job

    def cancel(self, jid: int) -> bool:
        """Cancel a queued job, or stop the running one (its ffmpeg is stopped at once, the rest at the next
        stage)."""
        from . import ffmpeg
        from .utils import CANCEL
        action = ""
        with self._lock:
            job = self.jobs.get(jid)
            if job and job.status == "queued":
                job.status, job.finished = "cancelled", time.time()
                action = "queued"
            elif job and job.status == "running" and job is self.current:
                if "cancel" in (job.message or "").casefold():
                    return True
                job.message = "Cancellation requested — stopping active work…"
                action = "running"
            else:
                return False
        if action == "queued":
            self._persist_jobs()
            self.changed()
            return True
        CANCEL.set()
        ffmpeg.kill_all()
        self._persist_jobs()
        self.changed()
        return True

    def delete_job(self, jid: int) -> bool:
        """Remove one completed job from the saved run history."""
        with self._lock:
            job = self.jobs.get(jid)
            if job is None or job.status in {"queued", "running"}:
                return False
            del self.jobs[jid]
        self._persist_jobs()
        self.changed()
        return True

    def _progress(self, job: Job):
        from .utils import check_cancel
        def cb(stage: str, pct: int, message: str) -> None:
            check_cancel()
            previous = job.stage
            job.stage, job.pct = stage, max(job.pct, pct) if stage != "done" else 100
            job.message = message or job.message
            job.last_activity = time.time()
            if stage != previous:
                self._append_job_log(job, f"STAGE {stage} ({job.pct}%) {message}".strip())
            self.changed()
        return cb

    def overrides(self, p: dict) -> Settings:
        """Turn Create-form fields into Settings. Unknown values are ignored, never trusted."""
        from .overlays import CAPTION_STYLES
        from .render import GRADES, TRANSITIONS
        from .script import STYLES
        s = self.settings
        ov: dict = {
            "style": _choice(p.get("style"), STYLES),
            "language": (str(p.get("language") or "").strip().lower()[:8] or None),
            "tts_engine": _choice(p.get("tts"), ("edge", "openai", "elevenlabs", "kokoro", "coqui", "system")),
            "tts_voice": str(p.get("voice") or "").strip()[:200] or None,
            "tts_voice_b": str(p.get("voice_b") or "").strip()[:200] or None,
            "caption_style": _choice(p.get("caption_style"), ["auto", *CAPTION_STYLES]),
            "caption_position": _choice(p.get("caption_position"), ("upper", "center", "lower", "bottom")),
            "color_grade": _choice(p.get("grade"), ["random", *GRADES], "random"),
            "transition": _choice(p.get("transition"), ["random", "none", *TRANSITIONS], "random"),
            "llm_provider": str(p.get("provider") or "").strip().lower() or None,
            "llm_model": str(p.get("model") or "").strip()[:120] or None,
            "script_review": _choice(p.get("review"), ("off", "score", "rewrite")),
            # Per-video visibility is explicit and defaults to private.
            "privacy": _choice(p.get("privacy"), ("private", "public"), "private"),
            "mature_tone": p.get("mature_tone") is True,
        }
        if ov.get("mature_tone"):
            # Mature-theme projects are private-only and cannot auto-publish.
            ov["upload"] = False
            ov["privacy"] = "private"
        if p.get("duration"):
            try:
                duration_cap = 600 if ov.get("style") == "longform" else (300 if ov.get("style") == "fantasy" else 170)
                ov["target_seconds"] = max(10, min(duration_cap, int(p["duration"])))
            except (TypeError, ValueError):
                pass
        if p.get("aspect") in ASPECTS:
            ov["resolution"] = aspect_resolution(p["aspect"])
        if ov.get("style") == "longform":
            # Long-form is always landscape; do not feed portrait-only art direction to the image model.
            ov["resolution"] = ASPECTS["16:9"]
            ov["max_shot_seconds"] = 8.0
            visual_style = re.sub(r"\\bvertical\\b", "horizontal", s.visual_style, flags=re.IGNORECASE)
            if not re.search(r"\\b(horizontal|widescreen|landscape)\\b", visual_style, flags=re.IGNORECASE):
                visual_style = (visual_style.rstrip(" ,") + ", widescreen horizontal 16:9 composition").strip(", ")
            ov["visual_style"] = visual_style
            ov["tts_instructions"] = re.sub(
                r"(?i)\\bYouTube Short\\b", "long-form YouTube video", s.tts_instructions
            )
        # 4K is a separate per-video export option; default remains 1080p.
        # Scale after aspect/long-form selection so every format keeps its chosen ratio.
        if str(p.get("resolution_quality") or "1080p").strip().lower() == "4k":
            width, height = ov.get("resolution", s.resolution)
            ov["resolution"] = (width * 2, height * 2)
        if isinstance(p.get("visuals"), list) and p["visuals"]:
            ov["visual_sources"] = [str(v).lower() for v in p["visuals"]][:6]

        # Prioritize enabled sources; never enable unchecked sources.
        visual_mode = str(p.get("visual_mode") or "match").strip().lower()
        if visual_mode not in ("match", "ai", "local", "mixed"):
            visual_mode = "match"

        selected_sources = list(ov.get("visual_sources", s.visual_sources))
        priorities = {
            "match": [
                "pexels", "pixabay", "commons", "pexels-photos",
                "pixabay-photos", "local", "pollinations", "openai-images", "cloudflare",
            ],
            "ai": [
                "pollinations", "openai-images", "cloudflare", "ai", "dalle",
                "gpt-image", "pexels", "pixabay", "commons", "local",
            ],
            "local": [
                "local", "pexels", "pixabay", "commons",
                "pollinations", "openai-images",
            ],
            "mixed": [
                "pexels", "pixabay", "commons", "pollinations",
                "openai-images", "cloudflare", "local",
            ],
        }
        rank = {name: index for index, name in enumerate(priorities[visual_mode])}
        ov["visual_sources"] = sorted(
            selected_sources,
            key=lambda name: rank.get(name, len(rank)),
        )

        if p.get("music") is False:
            ov["music_volume"] = 0.0
        if "background" in p:
            bg = str(p.get("background") or "").strip()[:1000]
            ov["background_video"] = bg if not bg or Path(bg).expanduser().exists() else None
        ov["background_layout"] = _choice(p.get("layout"), ("full", "split"))
        for key, field_name in (("sfx", "sound_effects"), ("emphasis", "caption_emphasis"), ("emoji", "caption_emoji"),
                                ("jump_cuts", "clip_jump_cuts"), ("zoom", "clip_zoom")):
            if isinstance(p.get(key), bool):
                ov[field_name] = p[key]
        s = s.with_overrides(**ov)
        if s.mature_tone:
            # Disable the publishing pipeline itself, not only the UI control.
            s = replace(s, upload=False, privacy="private")
        if p.get("offline"):
            s = replace(s, offline=True)
        return s

    def _worker(self) -> None:
        from .pipeline import Studio
        from .utils import CANCEL, Cancelled
        while True:
            job = self.queue.get()
            with self._lock:
                if job.status == "cancelled":
                    continue
                CANCEL.clear()
                self.current, job.status, job.started = job, "running", time.time()
            job.last_activity = time.time()
            self._append_job_log(job, f"JOB START kind={job.kind} label={job.label}")
            self._persist_jobs()
            self.changed()
            heartbeat_stop = threading.Event()

            def heartbeat(job: Job = job, heartbeat_stop: threading.Event = heartbeat_stop) -> None:
                while not heartbeat_stop.wait(15):
                    if job.status != "running":
                        return
                    stage = job.stage or "initializing"
                    silent_for = max(0, int(time.time() - (job.last_activity or job.started or time.time())))
                    self._append_job_log(job, f"HEARTBEAT stage={stage} pct={job.pct} no_progress_for={silent_for}s")
                    self.changed()

            heartbeat_thread = threading.Thread(target=heartbeat, name=f"job-heartbeat-{job.id}", daemon=True)
            heartbeat_thread.start()
            p = job.params
            try:
                if job.kind == "upload":
                    if not self.settings.upload:
                        job.message = "Publishing is disabled (UPLOAD=false). Enable it explicitly in .env before uploading."
                        job.result = {"error": job.message, "id": int(p["id"])}
                        ok = False
                    else:
                        record = self.studio.history.get(int(p["id"]))
                        if record and record.get("mature_tone"):
                            job.message = "Dark & Mature projects are private-only and cannot be published."
                            job.result = {"error": job.message, "id": int(p["id"]), "private_only": True}
                            ok = False
                        elif not record or record.get("approval_status") != "approved":
                            job.message = "Creator approval required. Review the video in Library and approve it before publishing."
                            job.result = {"error": job.message, "id": int(p["id"]), "approval_required": True}
                            ok = False
                        else:
                            status = self.studio.upload_record(int(p["id"]))
                            job.result = {"status": status, "id": int(p["id"])}
                            ok = status in ("uploaded", "scheduled", "queued")
                elif job.kind == "stats":
                    from .analytics import sync_stats
                    job.result = {"updated": sync_stats(self.settings, self.studio.history)}
                    ok = True
                elif job.kind == "learn":
                    from .learning import refresh_learning
                    job.result = refresh_learning(self.settings, self.studio.history, sync=True)
                    ok = True
                elif job.kind == "refresh":
                    from .analytics import sync_growth_metrics, sync_stats
                    from .learning import refresh_learning
                    # One pass updates video stats + retention, subscriber/YPP metrics, and the
                    # creator report built from those refreshed records.
                    updated = sync_stats(self.settings, self.studio.history)
                    growth = sync_growth_metrics(self.settings, self.studio.history)
                    learning = refresh_learning(self.settings, self.studio.history, sync=False)
                    job.result = {"updated": updated, "growth": growth, "learning": learning}
                    job.stage, job.pct = "done", 100
                    ok = True
                else:
                    s = self.overrides(p)
                    if job.kind == "make" and p.get("auto_creator"):
                        from .learning import read_learning
                        # Use saved notes only. Refreshing even local analytics is unnecessary
                        # work inside the critical path of every generated video.
                        learning = read_learning(self.studio.history)
                        p["topic"] = None
                        # Auto Creator always delegates topic choice to the AI director,
                        # even if a legacy local TOPIC_SOURCES setting says "niche".
                        p["source"] = "ai"
                        # Auto Creator chooses the topic, not the format. Keep the user's
                        # selected format and duration (especially longform + 6 minutes).
                        # Auto Creator uses the visibility selected beside its button.
                        # The user's global upload setting remains the master safety switch.
                        p["upload"] = bool(p.get("upload")) and bool(self.settings.upload)
                        p["privacy"] = _choice(p.get("privacy"), ("private", "public"), "private")
                        s = replace(s, privacy=p["privacy"])
                        # Auto Creator must try to improve weak drafts, not merely score them.
                        # Keep the user's other settings while making the review mode actionable.
                        # Hybrid and Character Film should move quickly through review;
                        # long-form gets one extra editorial pass because it carries a full episode.
                        review_rounds = 2 if s.style == "longform" else 1
                        s = replace(
                            s,
                            script_review="rewrite",
                            script_review_rounds=review_rounds,
                            script_target_score=max(80, min(90, s.script_target_score)),
                        )
                        log.info(
                            "Auto Creator settings: format=%s, target=%ss, frame=%s, script review=up to %d rounds (target score %d)",
                            s.style, s.target_seconds, s.orientation,
                            s.script_review_rounds, s.script_target_score,
                        )
                        # Studio.draft loads saved channel notes and current local creative
                        # evidence once. Do not copy the same report into creative_brief too.
                        job.label = "Auto Creator · " + str(learning.get("tracked_videos", 0)) + " videos analysed"
                        self._persist_jobs()
                        self.changed()
                    studio = Studio(s, progress=self._progress(job))
                    job.eta_fn = studio.eta
                    ok = self._run(job, studio, s, p)
                job.status = "done" if ok else "failed"
            except Cancelled:
                job.status, job.message = "cancelled", "cancelled while running"
            except Exception as e:
                job.status, job.result = "failed", {"error": str(e)}
                log.exception("Studio job %d failed", job.id)
            finally:
                heartbeat_stop.set()
                job.finished, job.eta_fn = time.time(), None
                if job.status == "done":
                    job.pct = 100
                self._append_job_log(job, f"JOB END status={job.status} stage={job.stage or 'unknown'} elapsed={int(job.finished - (job.started or job.created))}s")
                self.current = None
                CANCEL.clear()
                self._persist_jobs()
                self.changed()
                # Run channel analytics only after a video job has fully finished.
                # Queueing it here keeps stats/creative analysis out of the render path;
                # the single worker will pick it up after this job has been finalized.
                if job.kind == "make" and job.status == "done" and isinstance(job.result, dict) and job.result.get("ok") and job.result.get("id"):
                    self.submit("refresh", {}, label="Post-video analytics refresh")

    def _run(self, job: Job, studio, s: Settings, p: dict) -> bool:
        from .script import script_from_data
        if job.kind == "draft":
            script, pick, writer = studio.draft(p.get("topic") or None, source=p.get("source") or None,
                                                style=s.style if s.style != "auto" else None,
                                                url=p.get("url") or None,
                                                creative_brief=str(p.get("creative_brief") or "")[:5000 if p.get("auto_creator") else 1000])
            job.result = {"script": script.to_dict(), "source": pick.source, "llm": writer}
            job.stage, job.pct = "done", 100
            return True
        if job.kind == "plan":
            from .planner import plan_ideas
            niches = [p["niche"].strip()] if str(p.get("niche") or "").strip() else None
            ideas = plan_ideas(studio.llm, s, studio.history, int(p.get("count") or 10), niches)
            job.result = {"ideas": len(ideas)}
            return bool(ideas)
        if job.kind == "clip":
            from .clipper import make_clips
            results = make_clips(studio, str(p.get("source") or ""), count=int(p.get("count") or 3),
                                 crop=p.get("crop") or "center", upload=bool(p.get("upload")) and s.upload,
                                 min_seconds=int(p.get("min_seconds") or 20), max_seconds=int(p.get("max_seconds") or 58),
                                 brief=str(p.get("brief") or "")[:500], idea_count=10,
                                 jump_cuts=bool(p.get("jump_cuts", s.clip_jump_cuts)),
                                 zoom=bool(p.get("zoom", s.clip_zoom)),
                                 edit_style=str(p.get("edit_style") or "auto"))
            job.result = {"clips": [_result(r) for r in results]}
            return any(r.ok for r in results)
        # make
        script = script_from_data(p["script"], s) if isinstance(p.get("script"), dict) else None
        langs = p.get("also_langs")
        if isinstance(langs, str):
            langs = [x.strip().lower() for x in langs.split(",") if x.strip()]
        # UPLOAD=false in .env is a hard stop, whatever a request asks for
        r = studio.make(p.get("topic") or None, source=p.get("source") or None,
                        upload=bool(p.get("upload")) and s.upload,
                        style=s.style if s.style != "auto" else None, script=script, url=p.get("url") or None,
                        languages=[str(x)[:8] for x in (langs or [])][:6],
                        creative_brief=str(p.get("creative_brief") or "")[:5000 if p.get("auto_creator") else 1000])
        job.result = _result(r)
        return r.ok

    # ------------------------------------------------------------------ data
    def videos(self, status: str = "", q: str = "") -> list[dict]:
        out = []
        for r in self.studio.history.recent(200):
            if status and r["status"] != status:
                continue
            if q and q.lower() not in f"{r['title']} {r['topic']} {r['subject']}".lower():
                continue
            folder = Path(r["folder"]) if r["folder"] else None
            video = Path(r["video_path"]) if r["video_path"] else None
            out.append({
                "id": r["id"], "title": r["title"], "status": r["status"], "created": r["created_at"],
                "youtube_id": r["youtube_id"], "publish_at": r["publish_at"], "duration": r["duration"],
                "approval_status": r.get("approval_status") or "pending",
                "style": r["style"], "language": r["language"], "score": r.get("score"),
                "views": r.get("views"), "likes": r.get("likes"), "parent_id": r.get("parent_id"),
                "video": video.name if video and video.exists() else None,
                "has_cover": bool(folder and (folder / "cover.jpg").exists()),
                "error": r["error"],
            })
        return out

    def video(self, vid: int) -> dict | None:
        rec = self.studio.history.get(vid)
        if not rec:
            return None
        folder = Path(rec["folder"]) if rec["folder"] else None
        data = dict(rec)
        data["tags"] = json.loads(rec["tags"] or "[]")
        for name in ("metadata", "script"):
            f = folder / f"{name}.json" if folder else None
            try:
                data[name] = json.loads(f.read_text(encoding="utf-8")) if f and f.exists() else None
            except (OSError, ValueError):
                data[name] = None
        video = Path(rec["video_path"]) if rec["video_path"] else None
        data["video"] = video.name if video and video.exists() else None
        data["has_cover"] = bool(folder and (folder / "cover.jpg").exists())
        data["has_srt"] = bool(folder and (folder / "captions.srt").exists())
        data["has_clip_ideas"] = bool(folder and (folder / "clip_ideas.json").exists())
        data["has_director_notes"] = bool(folder and (folder / "director_notes.md").exists())
        return data

    def file_for(self, vid: int, name: str) -> Path | None:
        if name not in FILES:
            return None
        rec = self.studio.history.get(vid)
        if not rec or not rec["folder"]:
            return None
        p = Path(rec["folder"]) / name
        return p if p.exists() else None

    def voices(self, lang: str) -> list[dict]:
        lang = (lang or self.settings.language).lower()[:8]
        if lang not in self._voices:
            try:
                from .tts import list_edge_voices
                self._voices[lang] = [{"name": v["ShortName"], "gender": v["Gender"], "locale": v["Locale"]}
                                      for v in list_edge_voices(lang)]
            except Exception as e:
                log.warning("Could not list voices: %s", e)
                return []
        return self._voices[lang]

    def info(self) -> dict:
        s = self.settings
        from .llm import LLMError, resolve_provider_name
        try:
            llm = f"{resolve_provider_name(s)}{(':' + s.llm_model) if s.llm_model else ''}"
            llm_ok = True
        except LLMError:
            llm, llm_ok = "not configured", False
        h = self.studio.history
        stats = h.stats()
        views = sum(r.get("views") or 0 for r in h.recent(1000))
        return {"version": __version__, "llm": llm, "llm_ok": llm_ok, "tts": s.tts_engine,
                "voice": s.tts_voice or "auto", "visuals": s.visual_sources, "upload": s.upload,
                "privacy": s.privacy, "quota_left": self.studio.quota_left(), "daily_limit": s.daily_upload_limit,
                "language": s.language, "caption_style": s.caption_style, "caption_position": s.caption_position,
                "duration": s.target_seconds, "style": s.style, "grade": s.color_grade, "transition": s.transition,
                "review": s.script_review, "aspect": next((k for k, v in ASPECTS.items() if v == s.resolution),
                                                          f"{s.width}x{s.height}"),
                "also_languages": s.also_languages, "learn_from_stats": s.learn_from_stats,
                "publish_to": s.publish_to,
                "counts": stats, "total": sum(stats.values()), "views": views,
                "ideas": len(h.ideas("pending")), "channel": s.channel_name}

    def options(self) -> dict:
        from .llm import PRESETS, available_providers
        from .overlays import CAPTION_STYLES
        from .render import GRADES, TRANSITIONS
        from .script import LANGUAGES, STYLES
        ready = set(available_providers(self.settings))
        return {"styles": STYLES, "languages": LANGUAGES, "aspects": list(ASPECTS),
                "caption_styles": ["auto", *CAPTION_STYLES], "grades": list(GRADES),
                "transitions": ["random", "none", *TRANSITIONS],
                "providers": [{"name": n, "label": p.label, "ready": n in ready or p.local}
                              for n, p in PRESETS.items()],
                "tts": ["edge", "openai", "elevenlabs", "kokoro", "coqui", "system"],
                "visuals": ["pexels", "pixabay", "commons", "local", "pollinations", "openai-images", "cloudflare"],
                "backgrounds": self.backgrounds()}

    def backgrounds(self) -> list[dict]:
        """Background videos to offer: BACKGROUND_VIDEO (a file, or every video in that folder) and
        media/backgrounds/."""
        from .media import VIDEO_EXT
        s = self.settings
        out: list[dict] = []
        if s.background_video:
            out.append({"path": s.background_video, "name": Path(s.background_video).name + (
                " (random)" if Path(s.background_video).expanduser().is_dir() else "")})
        roots = []
        if s.background_video:
            roots.append(Path(s.background_video).expanduser())
        roots.append(Path(s.media_dir) / "backgrounds")

        for root in roots:
            if not root.is_dir():
                continue
            for f in sorted(root.rglob("*")):
                if f.suffix.lower() in VIDEO_EXT and not f.name.startswith(".") and len(out) < 60:
                    item = {"path": str(f), "name": f.name}
                    if item not in out:
                        out.append(item)
        return out

    def approve_video(self, vid: int, approved: bool) -> bool:
        rec = self.studio.history.get(vid)
        if not rec or not rec.get("video_path") or not Path(rec["video_path"]).is_file():
            return False
        if rec.get("mature_tone"):
            return False
        self.studio.history.set_approval(vid, approved)
        return True

    def schedule_video(self, vid: int, value: str) -> str | None:
        """Validate and store a future publish timestamp. No upload is triggered here."""
        from datetime import datetime, timedelta, timezone
        rec = self.studio.history.get(vid)
        if not rec or not rec.get("video_path") or not Path(rec["video_path"]).is_file():
            raise ValueError("Video file is missing; render it again before scheduling.")
        if rec.get("mature_tone"):
            raise ValueError("Dark & Mature projects are private-only and cannot be scheduled or published.")
        if rec.get("youtube_id"):
            raise ValueError("This video is already on YouTube; edit its schedule on YouTube Studio.")
        raw = (value or "").strip()
        if not raw:
            self.studio.history.set_publish_at(vid, None)
            # Removing a scheduled time changes the intended publishing behavior; require a fresh review.
            self.studio.history.set_approval(vid, False)
            return None
        try:
            dt = datetime.fromisoformat(raw.replace("Z", "+00:00"))
        except ValueError as exc:
            raise ValueError("Enter a valid date and time.") from exc
        if dt.tzinfo is None:
            raise ValueError("Choose a date and time with a timezone.")
        dt = dt.astimezone(timezone.utc)
        if dt < datetime.now(timezone.utc) + timedelta(minutes=15):
            raise ValueError("Choose a publish time at least 15 minutes in the future (required by YouTube scheduling).")
        for reserved in self.studio.history.scheduled_times():
            try:
                reserved_dt = datetime.fromisoformat(reserved.replace("Z", "+00:00")).astimezone(timezone.utc)
            except (TypeError, ValueError):
                continue
            if reserved_dt.replace(microsecond=0) == dt.replace(microsecond=0):
                old_dt = rec.get("publish_at")
                if old_dt:
                    try:
                        if datetime.fromisoformat(old_dt.replace("Z", "+00:00")).astimezone(timezone.utc) == reserved_dt:
                            continue
                    except (TypeError, ValueError):
                        pass
                raise ValueError("Another video already reserves that publish time. Choose a different slot.")
        self.studio.history.set_publish_at(vid, dt.strftime("%Y-%m-%dT%H:%M:%SZ"))
        self.studio.history.set_approval(vid, False)
        return dt.strftime("%Y-%m-%dT%H:%M:%SZ")

    def assets(self, query: str = "", kind: str = "") -> list[dict]:
        from .asset_library import CANONICAL_CHARACTERS, ensure_character_collection, list_assets
        root = Path(self.settings.media_dir) / ".purffle_assets"
        ensure_character_collection(root, self.settings.width, self.settings.height)
        rows = list_assets(root, limit=300)
        query = (query or "").strip().casefold()
        kind = (kind or "").strip().casefold()
        out = []
        for row in rows:
            searchable = " ".join(str(row.get(k) or "") for k in ("query", "prompt", "character", "style_key")).casefold()
            if query and query not in searchable:
                continue
            if kind == "character":
                # Only the five canonical reusable cast members belong in this filter.
                # Ordinary illustrated scene assets may also have a character archetype.
                if str(row.get("style_key") or "").casefold() not in CANONICAL_CHARACTERS:
                    continue
            elif kind and kind != str(row.get("visual_type") or "").casefold():
                continue
            out.append({k: v for k, v in row.items() if k != "path"})
        return out

    def growth(self, refresh: bool = False) -> dict:
        from .analytics import sync_growth_metrics
        raw = self.studio.history.get_meta("growth_metrics")
        try:
            metrics = json.loads(raw) if raw else {}
        except (TypeError, ValueError):
            metrics = {}
        if refresh:
            metrics = sync_growth_metrics(self.settings, self.studio.history)
        return {
            "metrics": metrics,
            "updated_at": metrics.get("updated_at"),
            "note": "Planning estimates from YouTube Analytics. Check YouTube Studio Earn for official YPP eligibility.",
        }

    def channel(self) -> dict:
        from .analytics import calibration
        rows = [r for r in self.studio.history.recent(1000) if r.get("views") is not None]
        by_style: dict[str, list[int]] = {}
        for r in rows:
            by_style.setdefault(r["style"] or "other", []).append(r["views"])
        return {"videos": [{"id": r["id"], "title": r["title"], "views": r["views"], "likes": r["likes"],
                            "comments": r["comments"], "score": r.get("score"), "style": r["style"],
                            "youtube_id": r["youtube_id"]} for r in sorted(rows, key=lambda r: -r["views"])[:100]],
                "by_style": sorted(({"style": k, "videos": len(v), "avg_views": round(sum(v) / len(v))}
                                    for k, v in by_style.items()), key=lambda x: -x["avg_views"]),
                "synced": max((r.get("stats_at") or "" for r in rows), default=""),
                "calibration": calibration(self.studio.history, self.settings.timezone)}


def _result(r) -> dict:
    return {"ok": r.ok, "title": r.title, "status": r.status, "youtube_id": r.youtube_id, "error": r.error,
            "id": r.record_id, "score": r.score, "language": r.language, "seconds": round(r.seconds, 1),
            "reason": getattr(r, "reason", ""), "posts": getattr(r, "posts", {}),
            "variants": [_result(v) for v in getattr(r, "variants", [])]}


def _handler(app: StudioServer, bound_host: str, password: str | None = None):
    loopback = bound_host in LOCAL_HOSTS
    password = os.getenv("STUDIO_PASSWORD", "") if password is None else password

    class H(BaseHTTPRequestHandler):
        server_version = f"PurffleStudio/{__version__}"

        def log_message(self, fmt, *args):  # keep the console for pipeline logs
            pass

        def _auth_ok(self) -> bool:
            """With STUDIO_PASSWORD set (for a Studio on a server), every request needs it (HTTP Basic)."""
            if not password:
                return True
            scheme, _, value = (self.headers.get("Authorization") or "").partition(" ")
            if scheme.lower() != "basic":
                return False
            try:
                _, _, given = base64.b64decode(value).decode("utf-8").partition(":")
            except (ValueError, UnicodeDecodeError):
                return False
            return hmac.compare_digest(given.encode(), password.encode())

        def _gate(self) -> bool:
            """True when the request may go on; otherwise the refusal has been sent."""
            if not self._host_ok():
                self._send(421, b"wrong host", "text/plain")
                return False
            if not self._auth_ok():
                self._send(401, b"password required", "text/plain",
                           {"WWW-Authenticate": 'Basic realm="PurffleShorts Studio", charset="UTF-8"'})
                return False
            return True

        def _events(self):
            """Server-sent events: the job list whenever anything changes (at most 4 times a second), and a
            comment every 15 s so proxies keep the connection open."""
            self.send_response(200)
            self.send_header("Content-Type", "text/event-stream; charset=utf-8")
            self.send_header("Cache-Control", "no-store")
            self.send_header("X-Accel-Buffering", "no")
            self.send_header("X-Content-Type-Options", "nosniff")
            self.end_headers()
            seen = -1
            try:
                self.wfile.write(b"retry: 2000\n\n")
                while True:
                    version = app.wait_change(seen, 15.0)
                    if version != seen:
                        seen = version
                        data = json.dumps(app.jobs_public(), default=str)
                        self.wfile.write(f"event: jobs\ndata: {data}\n\n".encode())
                    else:
                        self.wfile.write(b": ping\n\n")
                    self.wfile.flush()
                    time.sleep(0.25)
            except (BrokenPipeError, ConnectionResetError, OSError):
                return

        def _host_ok(self) -> bool:
            if not loopback:
                return True
            host = (self.headers.get("Host") or "").strip().lower()
            name = host.rsplit(":", 1)[0] if not host.startswith("[") else host.split("]")[0] + "]"
            return name in LOCAL_HOSTS

        def _send(self, code: int, body: bytes, ctype: str, extra: dict | None = None, cache: str = "no-store"):
            try:
                self.send_response(code)
                self.send_header("Content-Type", ctype)
                self.send_header("Content-Length", str(len(body)))
                self.send_header("Cache-Control", cache)
                self.send_header("X-Content-Type-Options", "nosniff")
                self.send_header("Referrer-Policy", "no-referrer")
                for k, v in (extra or {}).items():
                    self.send_header(k, v)
                self.end_headers()
                self.wfile.write(body)
            except (BrokenPipeError, ConnectionResetError, ConnectionAbortedError):
                log.debug("Client disconnected before response completed")
                return

        def _json(self, data, code: int = 200):
            self._send(code, json.dumps(data, default=str).encode(), "application/json")

        def do_GET(self):
            if not self._gate():
                return
            path, _, qs = self.path.partition("?")
            params = dict(x.partition("=")[::2] for x in qs.split("&") if x)
            from urllib.parse import unquote_plus
            params = {k: unquote_plus(v) for k, v in params.items()}
            if path == "/":
                html = (WEB / "index.html").read_text(encoding="utf-8")
                html = html.replace("__TOKEN__", app.token).replace("__VERSION__", __version__)
                return self._send(200, html.encode(), "text/html; charset=utf-8", {
                    "Content-Security-Policy": "default-src 'self'; script-src 'self' https://cdn.jsdelivr.net https://unpkg.com; img-src 'self' data: https://i.ytimg.com; "
                                               "media-src 'self'; connect-src 'self'; frame-ancestors 'none'",
                    "X-Frame-Options": "DENY"})
            m = re.fullmatch(r"/static/([\w.-]+)", path)
            if m and m.group(1) in STATIC:
                return self._send(200, (WEB / m.group(1)).read_bytes(), STATIC[m.group(1)])
            m = re.fullmatch(r"/static/fonts/([\w-]+\.woff2)", path)
            if m and (WEB / "fonts" / m.group(1)).is_file():  # fonts never change within a version: cache them
                return self._send(200, (WEB / "fonts" / m.group(1)).read_bytes(), "font/woff2",
                                  cache="public, max-age=86400")
            if path == "/api/info":
                return self._json(app.info())
            if path == "/api/options":
                return self._json(app.options())
            if path == "/api/videos":
                return self._json(app.videos(params.get("status", ""), params.get("q", "")))
            m = re.fullmatch(r"/api/videos/(\d+)", path)
            if m:
                v = app.video(int(m.group(1)))
                return self._json(v) if v else self._json({"error": "not found"}, 404)
            if path == "/api/jobs":
                return self._json(app.jobs_public(limit=7))
            if path == "/api/jobs/history":
                return self._json([j.public(full_log=True) for j in sorted(app.jobs.values(), key=lambda j: j.id, reverse=True)[:100]])
            if path == "/api/events":
                return self._events()
            m = re.fullmatch(r"/api/jobs/(\d+)", path)
            if m and int(m.group(1)) in app.jobs:
                return self._json(app.jobs[int(m.group(1))].public(full_log=True))
            if path == "/api/ideas":
                return self._json({"pending": app.studio.history.ideas("pending"),
                                   "used": app.studio.history.ideas("used", 30)})
            if path == "/api/doctor":
                from .doctor import checks
                return self._json(checks(app.settings))
            if path == "/api/channel":
                return self._json(app.channel())
            if path == "/api/growth":
                return self._json(app.growth())
            if path == "/api/learning":
                from .learning import read_learning
                return self._json(read_learning(app.studio.history))
            if path == "/api/assets":
                return self._json(app.assets(params.get("q", ""), params.get("kind", "")))
            m = re.fullmatch(r"/assets/([0-9a-f]{24})\.png", path)
            if m:
                from .asset_library import asset_path
                asset = asset_path(Path(app.settings.media_dir) / ".purffle_assets", m.group(1))
                return self._file(asset) if asset else self._send(404, b"not found", "text/plain")
            if path == "/api/voices":
                return self._json(app.voices(params.get("lang", "")))
            m = re.fullmatch(r"/files/(\d+)/([\w.]+)", path)
            if m:
                f = app.file_for(int(m.group(1)), m.group(2))
                if not f:
                    return self._send(404, b"not found", "text/plain")
                return self._file(f, download="download" in params)
            self._send(404, b"not found", "text/plain")

        def _file(self, f: Path, download: bool = False):
            size = f.stat().st_size
            ctype = mimetypes.guess_type(f.name)[0] or "application/octet-stream"
            if f.suffix == ".srt":
                ctype = "text/plain; charset=utf-8"
            rng = self.headers.get("Range")
            start, end = 0, size - 1
            m = re.match(r"bytes=(\d*)-(\d*)", rng or "")
            if m and (m.group(1) or m.group(2)):
                if m.group(1):
                    start = int(m.group(1))
                    end = int(m.group(2)) if m.group(2) else size - 1
                else:
                    start = max(0, size - int(m.group(2)))
                end = min(end, size - 1)
                if start > end:
                    self.send_response(HTTPStatus.REQUESTED_RANGE_NOT_SATISFIABLE)
                    self.send_header("Content-Range", f"bytes */{size}")
                    self.end_headers()
                    return
                self.send_response(206)
                self.send_header("Content-Range", f"bytes {start}-{end}/{size}")
            else:
                self.send_response(200)
            self.send_header("Content-Type", ctype)
            self.send_header("Accept-Ranges", "bytes")
            self.send_header("Content-Length", str(end - start + 1))
            self.send_header("X-Content-Type-Options", "nosniff")
            if download:
                folder = re.sub(r"[^\w.-]+", "-", f.parent.name)[:80]
                self.send_header("Content-Disposition", f'attachment; filename="{folder}{f.suffix}"')
            self.end_headers()
            with open(f, "rb") as fh:
                fh.seek(start)
                left = end - start + 1
                while left > 0:
                    chunk = fh.read(min(1 << 16, left))
                    if not chunk:
                        break
                    try:
                        self.wfile.write(chunk)
                    except (BrokenPipeError, ConnectionResetError):
                        return
                    left -= len(chunk)

        def do_POST(self):
            if not self._gate():
                return
            if not hmac.compare_digest(self.headers.get("X-Studio-Token") or "", app.token):
                return self._json({"error": "bad token"}, 403)
            length = min(int(self.headers.get("Content-Length") or 0), 512 * 1024)
            try:
                body = json.loads(self.rfile.read(length) or b"{}")
            except json.JSONDecodeError:
                return self._json({"error": "bad json"}, 400)
            if not isinstance(body, dict):
                return self._json({"error": "expected an object"}, 400)
            path = self.path
            m = re.fullmatch(r"/api/jobs/(\d+)/delete", path)
            if m:
                jid = int(m.group(1))
                if not app.delete_job(jid):
                    job = app.jobs.get(jid)
                    if job and job.status in {"queued", "running"}:
                        return self._json({"error": "Active jobs cannot be deleted. Cancel them first."}, 409)
                    return self._json({"error": "Job not found."}, 404)
                return self._json({"ok": True, "deleted": jid})
            h = app.studio.history
            if path in ("/api/make", "/api/draft"):
                kind = "make" if path == "/api/make" else "draft"
                label = (body.get("script") or {}).get("title") if isinstance(body.get("script"), dict) else None
                label = (label or body.get("topic") or body.get("url")
                         or ("Demo video" if body.get("offline") else
                             "Next idea from the queue" if body.get("source") == "queue" else "AI-picked topic"))
                return self._json({"job": app.submit(kind, body, str(label)[:120]).id})
            if path == "/api/clip":
                if not str(body.get("source") or "").strip():
                    return self._json({"error": "give a video file path or URL"}, 400)
                src = str(body["source"]).strip()
                name = src if re.match(r"^https?://", src) else (Path(src).name or src)
                return self._json({"job": app.submit("clip", body, f"Clip: {name[:100]}").id})
            if path == "/api/plan":
                label = f"Plan {body.get('count') or 10} ideas" + (f" · {body['niche']}" if body.get("niche") else "")
                return self._json({"job": app.submit("plan", body, label).id})
            if path == "/api/stats":
                return self._json({"job": app.submit("stats", {}, "Refresh channel stats").id})
            if path == "/api/refresh":
                return self._json({"job": app.submit("refresh", {}, "Refresh all channel analytics + creator report").id})
            if path == "/api/growth/refresh":
                return self._json(app.growth(refresh=True))
            if path == "/api/learning/refresh":
                return self._json({"job": app.submit("learn", {}, "Refresh performance + creator notes").id})
            if path == "/api/learning/notes":
                from .learning import save_manual_notes
                saved = save_manual_notes(h, str(body.get("notes") or ""))
                return self._json({"ok": True, "learning": saved})

            if path == "/api/3d/plan":
                prompt = str(body.get("prompt") or "").strip()
                if not prompt:
                    return self._json({"error": "describe the 3D scene first"}, 400)
                if len(prompt) > 1200:
                    return self._json({"error": "scene brief is too long (maximum 1,200 characters)"}, 400)
                try:
                    llm = app.studio.llm
                    if llm is None:
                        return self._json({"error": "3D Studio needs the AI provider already configured in Purffle. Turn off Demo mode and configure your existing provider."}, 503)
                    schema = {
                        "type": "object", "additionalProperties": False,
                        "properties": {
                            "title": {"type": "string"},
                            "camera_motion": {"type": "string", "enum": ["orbit", "push_in", "pull_out", "pan_left", "pan_right", "static"]},
                            "objects": {"type": "array", "minItems": 2, "maxItems": 18, "items": {
                                "type": "object", "additionalProperties": False,
                                "properties": {
                                    "id": {"type": "string"}, "label": {"type": "string"},
                                    "shape": {"type": "string", "enum": ["box", "sphere", "cylinder", "cone", "torus"]},
                                    "size": {"type": "array", "items": {"type": "number"}, "minItems": 3, "maxItems": 3},
                                    "color": {"type": "string"},
                                    "position": {"type": "array", "items": {"type": "number"}, "minItems": 3, "maxItems": 3},
                                    "explode": {"type": "array", "items": {"type": "number"}, "minItems": 3, "maxItems": 3}
                                },
                                "required": ["id", "label", "shape", "size", "color", "position", "explode"]
                            }}
                        },
                        "required": ["title", "camera_motion", "objects"]
                    }
                    system = (
                        "You are the 3D scene director for Purffle. Convert the user's brief into an executable, coherent procedural "
                        "3D scene plan. Purffle builds each object from primitive geometry, animates each part from "
                        "its assembled position along its explode vector, and moves the camera according to camera_motion. "
                        "Return JSON only. Use 2-18 meaningful parts, realistic proportions, distinct labels, valid "
                        "six-digit hex colors, and positions near the origin. Each explode vector should create a "
                        "clear but controlled separation (usually 0.25-1.5 units); use different directions for parts. "
                        "Choose camera_motion to suit the scene. For exploded products, separate screen, body, battery, "
                        "board, cameras, speakers and ports where relevant. Do not claim exact CAD accuracy. For other "
                        "requests, create a coherent composition from boxes, spheres, cylinders, cones and toruses."
                    )
                    plan = llm.complete_json(system, prompt, schema=schema, max_tokens=2600, temperature=0.35)
                    objects = plan.get("objects")
                    if not isinstance(objects, list) or not 2 <= len(objects) <= 18:
                        raise ValueError("AI returned an invalid component list")
                    clean = []
                    for index, item in enumerate(objects):
                        if not isinstance(item, dict):
                            continue
                        size = item.get("size", [1, 1, 1])
                        pos = item.get("position", [0, 0, 0])
                        if not (isinstance(size, list) and len(size) == 3 and isinstance(pos, list) and len(pos) == 3):
                            continue
                        color = str(item.get("color") or "#8aa5bd")
                        if not re.fullmatch(r"#[0-9a-fA-F]{6}", color):
                            color = "#8aa5bd"
                        clean.append({
                            "id": str(item.get("id") or f"part-{index+1}")[:48],
                            "label": str(item.get("label") or f"Part {index+1}")[:48],
                            "shape": _choice(item.get("shape"), ("box", "sphere", "cylinder", "cone", "torus"), "box"),
                            "size": [max(0.08, min(5.0, float(v))) if math.isfinite(float(v)) else 1.0 for v in size],
                            "color": color,
                            "position": [max(-5.0, min(5.0, float(v))) if math.isfinite(float(v)) else 0.0 for v in pos],
                            "explode": [max(-3.0, min(3.0, float(v))) if math.isfinite(float(v)) else 0.0
                                        for v in (item.get("explode") if isinstance(item.get("explode"), list) and len(item.get("explode")) == 3 else [0.0, 0.5, 0.0])],
                        })
                    if len(clean) < 2:
                        raise ValueError("AI scene plan did not contain enough valid components")
                    return self._json({"plan": {"title": str(plan.get("title") or "3D scene")[:100],
                                                "camera_motion": _choice(plan.get("camera_motion"), ("orbit", "push_in", "pull_out", "pan_left", "pan_right", "static"), "orbit"),
                                                "objects": clean}, "model": llm.label})
                except Exception as exc:
                    log.warning("3D scene planning failed: %s", exc)
                    return self._json({"error": f"Could not create the scene plan: {exc}"}, 502)

            if path == "/api/make-next":
                # Carry the Create form's generation settings into Auto Creator. It chooses
                # the topic, but must not silently replace Long-form, duration, aspect, voice,
                # visual sources, review preferences, or other selected production settings.
                allowed = (
                    "style", "language", "duration", "aspect", "caption_style", "caption_position",
                    "grade", "transition", "tts", "voice", "voice_b", "provider", "model", "review",
                    "privacy", "visual_mode", "visuals", "music", "background", "layout", "sfx",
                    "emphasis", "emoji", "offline",
                )
                payload = {key: body[key] for key in allowed if key in body}
                payload.update({
                    "auto_creator": True,
                    "upload": bool(body.get("upload")) and bool(app.settings.upload),
                    "privacy": _choice(body.get("privacy"), ("private", "public"), "private"),
                    "source": None,
                    "topic": None,
                })
                return self._json({"job": app.submit("make", payload, "Auto Creator · choose topic from learning").id})
            if path == "/api/ideas":
                subject = str(body.get("subject") or "").strip()
                if not subject:
                    return self._json({"error": "empty idea"}, 400)
                from .script import STYLES
                return self._json({"id": h.add_idea(subject[:300], _choice(body.get("style"), STYLES, ""),
                                                    str(body.get("notes") or "")[:500])})
            m = re.fullmatch(r"/api/ideas/(\d+)/delete", path)
            if m:
                h.delete_idea(int(m.group(1)))
                return self._json({"ok": True})
            m = re.fullmatch(r"/api/videos/(\d+)/approval", path)
            if m:
                target = h.get(int(m.group(1)))
                if not target:
                    return self._json({"error": "video not found"}, 404)
                if target.get("mature_tone"):
                    return self._json({"error": "Dark & Mature projects are private-only and cannot be approved for publishing."}, 403)
                approved = body.get("approved") is True
                if not app.approve_video(int(m.group(1)), approved):
                    return self._json({"error": "video or local file not found"}, 404)
                return self._json({"ok": True, "approval_status": "approved" if approved else "pending"})
            m = re.fullmatch(r"/api/videos/(\d+)/schedule", path)
            if m:
                try:
                    publish_at = app.schedule_video(int(m.group(1)), str(body.get("publish_at") or ""))
                except ValueError as exc:
                    return self._json({"error": str(exc)}, 400)
                return self._json({"ok": True, "publish_at": publish_at})
            m = re.fullmatch(r"/api/upload/(\d+)", path)
            if m:
                if not app.settings.upload:
                    return self._json({"error": "Publishing is disabled (UPLOAD=false). Enable it explicitly in .env first."}, 403)
                rec = h.get(int(m.group(1)))
                if not rec:
                    return self._json({"error": "video not found"}, 404)
                if rec.get("mature_tone"):
                    return self._json({"error": "Dark & Mature projects are private-only and cannot be published."}, 403)
                if rec.get("approval_status") != "approved":
                    return self._json({"error": "Creator approval required. Approve this video in Library before publishing."}, 409)
                if not rec.get("video_path") or not Path(rec["video_path"]).is_file():
                    return self._json({"error": "video file missing"}, 409)
                label = f"Upload: {rec['title']}"
                return self._json({"job": app.submit("upload", {"id": int(m.group(1))}, label).id})
            m = re.fullmatch(r"/api/videos/(\d+)/delete", path)
            if m:
                return self._json({"ok": app.studio.delete(int(m.group(1)))})
            m = re.fullmatch(r"/api/jobs/(\d+)/cancel", path)
            if m:
                return self._json({"ok": app.cancel(int(m.group(1)))})
            m = re.fullmatch(r"/api/jobs/(\d+)/retry", path)
            if m:
                original = app.jobs.get(int(m.group(1)))
                if not original:
                    return self._json({"error": "job not found"}, 404)
                if original.status not in {"failed", "cancelled"}:
                    return self._json({"error": "only failed or cancelled jobs can be recovered"}, 409)
                if original.kind == "upload":
                    return self._json({"error": "Uploads are not auto-retried to prevent duplicate publishing. Check the Library and YouTube first."}, 409)
                if original.kind not in {"make", "draft", "clip", "plan", "stats"}:
                    return self._json({"error": "this job type cannot be recovered"}, 400)
                params = dict(original.params)
                # Re-running generation must never publish as a side effect. Creator can review the result
                # and explicitly approve/upload it after checking whether an earlier attempt reached YouTube.
                if original.kind in {"make", "clip"}:
                    params["upload"] = False
                recovered = app.submit(original.kind, params, f"Recovery of #{original.id}: {original.label}"[:120])
                recovered.log.append(f"Recovery created from job #{original.id}; restarts this job from the beginning, with publishing disabled.")
                app._persist_jobs()
                return self._json({"job": recovered.id, "recovered_from": original.id})
            self._json({"error": "not found"}, 404)

    return H


def serve(settings: Settings, host: str = "127.0.0.1", port: int = 8765, open_browser: bool = True) -> None:
    app = StudioServer(settings)
    httpd = ThreadingHTTPServer((host, port), _handler(app, host))
    url = f"http://{'127.0.0.1' if host in ('0.0.0.0', '::') else host}:{port}/"
    log.info("PurffleShorts Studio running at %s  (Ctrl+C to stop)", url)
    if host not in LOCAL_HOSTS and not os.getenv("STUDIO_PASSWORD"):
        log.warning("Studio is reachable from your network on %s — anyone who can load the page can use it. "
                    "Set STUDIO_PASSWORD to require a password.", host)
    elif os.getenv("STUDIO_PASSWORD"):
        log.info("Studio password is on (any user name, the password from STUDIO_PASSWORD)")
    if open_browser:
        threading.Timer(0.8, lambda: webbrowser.open(url)).start()
    try:
        httpd.serve_forever()
    except KeyboardInterrupt:
        pass
    finally:
        httpd.server_close()
