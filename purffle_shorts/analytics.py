"""Channel learning loop using mature-video engagement plus optional official average-view metrics.
Public views/likes/comments are proxies. YouTube Analytics can add average view duration and percentage,
but neither metric provides the full second-by-second audience-retention curve.

    LEARN_FROM_STATS=true
    YOUTUBE_API_KEY=...     optional: a plain API key reads public stats without touching your OAuth token.
                            Without it, run `purffle-shorts auth` once more to grant read access.
"""

from __future__ import annotations

import json
import logging
import math
import random
from datetime import datetime, timedelta, timezone
from pathlib import Path
from statistics import median
from zoneinfo import ZoneInfo, ZoneInfoNotFoundError

from .config import Settings
from .history import History
from .utils import http, raise_for_status, redact

log = logging.getLogger("purffle")

API = "https://www.googleapis.com/youtube/v3/videos"


def _fetch_with_key(ids: list[str], key: str) -> list[dict]:
    r = http().get(API, params={"part": "statistics", "id": ",".join(ids), "key": key}, timeout=30)
    raise_for_status(r, "YouTube stats")
    return r.json().get("items", [])


def _fetch_with_oauth(ids: list[str], settings: Settings) -> list[dict]:
    from . import youtube
    yt = youtube.service(settings, interactive=False, extra_scopes=[youtube.SCOPE_READONLY])
    return yt.videos().list(part="statistics", id=",".join(ids), maxResults=50).execute().get("items", [])


def analytics_service(settings: Settings):
    """Build the official YouTube Analytics API client without opening an interactive auth flow."""
    from googleapiclient.discovery import build

    from . import youtube

    credentials = youtube.get_credentials(
        settings, interactive=False, extra_scopes=[youtube.SCOPE_ANALYTICS_READONLY]
    )
    return build("youtubeAnalytics", "v2", credentials=credentials, cache_discovery=False)


def sync_retention(settings: Settings, history: History) -> int:
    """Read average-view/watch-time metrics for our own videos when Analytics OAuth is available.

    This is optional: missing scope, disabled API, or private/unavailable reports leave the
    existing public-statistics learning loop usable and never trigger an interactive login.
    """
    ids = history.live_video_ids()
    if not ids:
        return 0
    api = None
    try:
        api = analytics_service(settings)
    except Exception as exc:
        log.info("YouTube Analytics metrics unavailable; continuing with public stats: %s", redact(exc))
        return 0

    today = datetime.now(timezone.utc).date()
    start_date = (today - timedelta(days=365)).isoformat()
    end_date = (today - timedelta(days=2)).isoformat()  # Analytics reports can lag by a day or two.
    updated = 0
    for i in range(0, len(ids), 50):
        batch = ids[i:i + 50]
        try:
            report = api.reports().query(
                ids="channel==MINE",
                startDate=start_date,
                endDate=end_date,
                metrics="averageViewDuration,averageViewPercentage,estimatedMinutesWatched",
                dimensions="video",
                filters="video==" + ",".join(batch),
                maxResults=50,
            ).execute()
        except Exception as exc:
            log.info("Could not read YouTube average-view metrics for batch: %s", redact(exc))
            continue
        headers = [str(item.get("name") or "") for item in report.get("columnHeaders", [])]
        for row in report.get("rows", []):
            values = dict(zip(headers, row))
            video_id = str(values.get("video") or "")
            if video_id not in batch:
                continue
            try:
                avg_duration = float(values["averageViewDuration"])
                avg_percentage = float(values["averageViewPercentage"])
                minutes = float(values["estimatedMinutesWatched"])
            except (KeyError, TypeError, ValueError):
                continue
            history.set_retention(video_id, avg_duration, avg_percentage, minutes)
            updated += 1
    if updated:
        log.info("YouTube Analytics average-view metrics refreshed for %d video(s)", updated)
    return updated


def sync_stats(settings: Settings, history: History) -> int:
    """Refresh stats for every uploaded video (1 quota unit per 50 videos). Returns how many were updated."""
    ids = history.live_video_ids()
    updated = 0
    for i in range(0, len(ids), 50):
        batch = ids[i:i + 50]
        try:
            items = (_fetch_with_key(batch, settings.youtube_api_key) if settings.youtube_api_key
                     else _fetch_with_oauth(batch, settings))
        except Exception as e:
            log.warning("Could not read channel stats: %s", redact(e))
            break
        for it in items:
            st = it.get("statistics") or {}
            history.set_stats(it.get("id", ""), int(st.get("viewCount") or 0), int(st.get("likeCount") or 0),
                              int(st.get("commentCount") or 0))
            updated += 1
    if updated:
        log.info("Channel stats refreshed for %d video(s)", updated)
    if settings.learn_from_stats:
        sync_retention(settings, history)
    return updated


def _engagement(v: dict) -> float:
    """A modest engagement bonus; it is not a substitute for actual retention/watch-time data."""
    views = max(0, int(v.get("views") or 0))
    if views <= 0:
        return 0.0
    likes = max(0, int(v.get("likes") or 0))
    comments = max(0, int(v.get("comments") or 0))
    return min(0.8, 4.0 * likes / views) + min(0.4, 8.0 * comments / views)


def _performance_signal(v: dict) -> float:
    # Views remain the main signal. Engagement and actual average-view percentage are capped
    # tie-breakers so a small or noisy retention report cannot dominate reach.
    signal = _log_views(v) + _engagement(v)
    try:
        retention = float(v.get("average_view_percentage"))
    except (TypeError, ValueError):
        retention = None
    if retention is not None:
        signal += (max(0.0, min(110.0, retention)) - 50.0) / 100.0
    return signal


def insights(history: History, n: int = 5) -> str:
    """Evidence-backed prompt guidance from mature videos; empty until there is enough data."""
    rows = sorted(
        (r for r in history.results() if r.get("views") is not None),
        key=lambda r: int(r.get("id") or 0), reverse=True,
    )[:10]
    if len(rows) < 3:
        return ""
    best = sorted(rows, key=_performance_signal, reverse=True)[:n]
    best_ids = {r["id"] for r in best}
    worst = sorted((r for r in rows if r["id"] not in best_ids), key=_performance_signal)[:3]

    def row(v: dict) -> str:
        views = max(0, int(v.get("views") or 0))
        likes = max(0, int(v.get("likes") or 0))
        comments = max(0, int(v.get("comments") or 0))
        rate = 100 * (likes + comments) / views if views else 0.0
        topic = (v.get("topic") or v.get("subject") or "topic not recorded").strip()
        retention = v.get("average_view_percentage")
        duration = v.get("average_view_duration")
        retention_text = (f" | avg viewed: {float(retention):.1f}%"
                          f" | avg view duration: {float(duration):.1f}s"
                          if retention is not None and duration is not None
                          else " | avg-view metrics unavailable")
        return (f'- "{v["title"]}" | topic: {topic[:100]} | format: {v["style"] or "?"} | '
                f'{views:,} views | {likes:,} likes | {comments:,} comments | '
                f'{rate:.2f}% likes+comments per view{retention_text}')
    text = ("Channel evidence (videos at least 48 hours old; rank combines log views, capped engagement, "
            "and average-view percentage when available; public view/like/comment proxies alone are not true audience retention):\n"
            "Videos that performed best by the available performance signal:\n" +
            "\n".join(row(v) for v in best))
    if worst:
        text += "\nLower performers:\n" + "\n".join(row(v) for v in worst)
    topic_totals: dict[str, list[float]] = {}
    for v in rows:
        topic = (v.get("topic") or v.get("subject") or "").strip()
        if topic:
            topic_totals.setdefault(topic.casefold(), []).append(_performance_signal(v))
    topic_rows = sorted(((key, len(vals), sum(vals) / len(vals)) for key, vals in topic_totals.items()),
                        key=lambda x: (-x[2], -x[1]))
    repeated = [t for t in topic_rows if t[1] >= 2][:3]
    if repeated:
        text += "\nTopics with repeated evidence (at least 2 mature videos): " + "; ".join(
            f"{t[0]} ({t[1]} videos)" for t in repeated)
    text += ("\nUse these as weak guidance, not guarantees. Prefer patterns repeated across videos, "
             "preserve topic accuracy and novelty, and do not copy winning titles or infer causation from one upload.")
    return text


# ------------------------------------------------------------------------------------------ learning loop
MIN_RESULTS = 8  # videos with stats before the channel's own numbers steer anything


def _log_views(v: dict) -> float:
    return math.log1p(max(0, v.get("views") or 0))


def choose_style(history: History, candidates: list[str], rng: random.Random | None = None) -> str | None:
    """Pick the format for the next video by Thompson sampling over the channel's own results.

    Each format's typical (log) view count gets a posterior that starts at the channel average and narrows
    as videos of that format come in; one draw per format, best draw wins. Formats that work get chosen more
    often, untried or unlucky ones still get a fair chance, and nothing is decided on two lucky videos.
    Returns None until there are enough results to learn from."""
    rng = rng or random.Random()
    rows = [r for r in history.results() if r.get("style")]
    if len(rows) < MIN_RESULTS:
        return None
    values = [_performance_signal(r) for r in rows]
    mean0 = sum(values) / len(values)
    sd0 = max(0.35, math.sqrt(sum((x - mean0) ** 2 for x in values) / max(1, len(values) - 1)))
    prior = 2.0  # the channel average counts like two videos of evidence
    best, best_draw = None, -math.inf
    for style in candidates:
        xs = [_performance_signal(r) for r in rows if r["style"] == style]
        n = len(xs)
        mean = (prior * mean0 + sum(xs)) / (prior + n)
        draw = rng.gauss(mean, sd0 / math.sqrt(prior + n))
        if draw > best_draw:
            best, best_draw = style, draw
    return best


def _ranks(xs: list[float]) -> list[float]:
    order = sorted(range(len(xs)), key=lambda i: xs[i])
    ranks = [0.0] * len(xs)
    i = 0
    while i < len(order):
        j = i
        while j + 1 < len(order) and xs[order[j + 1]] == xs[order[i]]:
            j += 1
        for k in range(i, j + 1):
            ranks[order[k]] = (i + j) / 2 + 1  # ties share the average rank
        i = j + 1
    return ranks


def spearman(xs: list[float], ys: list[float]) -> float | None:
    """Rank correlation (-1..1): does a higher x go with a higher y? None when it can't be computed."""
    if len(xs) != len(ys) or len(xs) < 3:
        return None
    rx, ry = _ranks(xs), _ranks(ys)
    mx, my = sum(rx) / len(rx), sum(ry) / len(ry)
    cov = sum((a - mx) * (b - my) for a, b in zip(rx, ry))
    sx = math.sqrt(sum((a - mx) ** 2 for a in rx))
    sy = math.sqrt(sum((b - my) ** 2 for b in ry))
    return round(cov / (sx * sy), 3) if sx and sy else None


def _local_hour(iso: str | None, timezone_name: str | None = None) -> int | None:
    if not iso:
        return None
    try:
        value = datetime.fromisoformat(iso.replace("Z", "+00:00"))
        if timezone_name:
            try:
                return value.astimezone(ZoneInfo(timezone_name)).hour
            except ZoneInfoNotFoundError:
                log.warning("Unknown analytics timezone %r; using server local time", timezone_name)
        return value.astimezone().hour
    except ValueError:
        return None


def calibration(history: History, timezone_name: str | None = None) -> dict:
    """Calibrate script scores and summarise mature-video performance by format, topic and publish hour."""
    rows = history.results()
    scored = [r for r in rows if r.get("score") is not None]
    rho = spearman([r["score"] for r in scored], [r["views"] for r in scored]) if len(scored) >= 5 else None
    retention_scored = [r for r in scored if r.get("average_view_percentage") is not None]
    retention_rho = (spearman([r["score"] for r in retention_scored],
                              [float(r["average_view_percentage"]) for r in retention_scored])
                     if len(retention_scored) >= 5 else None)
    styles: dict[str, list[dict]] = {}
    topics: dict[str, list[dict]] = {}
    hours: dict[int, list[int]] = {}
    for r in rows:
        styles.setdefault(r.get("style") or "other", []).append(r)
        topic = (r.get("topic") or r.get("subject") or "").strip()
        if topic:
            topics.setdefault(topic.casefold(), []).append(r)
        h = _local_hour(r.get("publish_at") or r.get("uploaded_at"), timezone_name)
        if h is not None:
            hours.setdefault(h, []).append(r["views"])
    style_rows = []
    for name, items in styles.items():
        rates = [100 * ((r.get("likes") or 0) + (r.get("comments") or 0)) / r["views"]
                 for r in items if (r.get("views") or 0) > 0]
        style_rows.append({
            "style": name, "videos": len(items),
            "median_views": int(median([r["views"] for r in items])),
            "median_engagement_percent": round(median(rates), 2) if rates else None,
            "median_average_view_percentage": round(median([
                float(r["average_view_percentage"]) for r in items
                if r.get("average_view_percentage") is not None
            ]), 2) if any(r.get("average_view_percentage") is not None for r in items) else None,
        })
    topic_rows = []
    for name, items in topics.items():
        if len(items) < 2:
            continue
        topic_rows.append({
            "topic": name, "videos": len(items),
            "median_views": int(median([r["views"] for r in items])),
            "median_engagement_percent": round(median([
                100 * ((r.get("likes") or 0) + (r.get("comments") or 0)) / r["views"]
                for r in items if (r.get("views") or 0) > 0
            ]), 2) if any((r.get("views") or 0) > 0 for r in items) else None,
            "median_average_view_percentage": round(median([
                float(r["average_view_percentage"]) for r in items
                if r.get("average_view_percentage") is not None
            ]), 2) if any(r.get("average_view_percentage") is not None for r in items) else None,
        })
    return {
        "videos": len(rows),
        "scored": len(scored),
        "retention_scored": len(retention_scored),
        "timezone": timezone_name or "server local time",
        "score_vs_views": rho,
        "score_vs_retention": retention_rho,
        "verdict": _verdict(rho, len(scored)),
        "styles": sorted(style_rows, key=lambda x: -x["median_views"]),
        "topics": sorted(topic_rows, key=lambda x: (-x["median_views"], -x["videos"]))[:8],
        "hours": sorted(({"hour": h, "videos": len(v), "median_views": int(median(v))}
                         for h, v in hours.items() if len(v) >= 2), key=lambda x: -x["median_views"])[:5],
    }


def _verdict(rho: float | None, n: int) -> str:
    if rho is None:
        return f"needs at least 5 scored videos with stats (has {n})"
    if rho >= 0.5:
        return "the score predicts views well"
    if rho >= 0.25:
        return "the score predicts views somewhat"
    if rho > -0.1:
        return "the score does not predict views on this channel yet"
    return "higher scores went with fewer views here: trust your own judgement over the score"


# ------------------------------------------------------------------------------------------ creative diagnosis
def _creative_evidence(history: History, row: dict) -> dict:
    """Load the original script and render metadata for one mature video without requiring either file."""
    record = history.get(int(row["id"])) or {}
    folder_value = record.get("folder")
    folder = Path(folder_value) if folder_value else None
    script_data: dict = {}
    metadata: dict = {}
    try:
        candidate = folder / "script.json" if folder else None
        if candidate and candidate.is_file():
            loaded = json.loads(candidate.read_text(encoding="utf-8"))
            if isinstance(loaded, dict):
                script_data = loaded
    except (OSError, ValueError, TypeError):
        log.debug("Could not read saved script for video #%s", row.get("id"), exc_info=True)
    try:
        candidate = folder / "metadata.json" if folder else None
        if candidate and candidate.is_file():
            loaded = json.loads(candidate.read_text(encoding="utf-8"))
            if isinstance(loaded, dict):
                metadata = loaded
    except (OSError, ValueError, TypeError):
        log.debug("Could not read render metadata for video #%s", row.get("id"), exc_info=True)

    scenes = script_data.get("scenes") if isinstance(script_data.get("scenes"), list) else []
    narration = [str(scene.get("narration") or "").strip() for scene in scenes if isinstance(scene, dict)]
    queries = [str(scene.get("search_query") or "").strip() for scene in scenes if isinstance(scene, dict)]
    prompts = [str(scene.get("image_prompt") or "").strip() for scene in scenes if isinstance(scene, dict)]
    visuals = metadata.get("visuals") if isinstance(metadata.get("visuals"), list) else []
    sources = sorted({str(v.get("source") or "") for v in visuals if isinstance(v, dict) and v.get("source")})
    return {
        "hook": (narration[0] if narration else "")[:220],
        "ending": (narration[-1] if narration else "")[:220],
        "scene_count": len(narration),
        "visual_queries": [q[:100] for q in queries[:4] if q],
        "visual_prompts": [p[:130] for p in prompts[:2] if p],
        "visual_coverage": metadata.get("visual_coverage_percent"),
        "visual_sources": sources[:8],
    }


def creative_insights(history: History, limit: int = 5) -> str:
    """Give the writer and Script Doctor evidence from the channel's actual scripts and mature-video results.

    This deliberately analyses saved creative plans, not image pixels. YouTube's Analytics API does not
    provide the Studio retention graph or a reliable swipe-away diagnosis here, so those are never invented.
    """
    rows = [r for r in history.results() if r.get("views") is not None]
    if len(rows) < 3:
        return ""

    ranked = sorted(rows, key=_performance_signal, reverse=True)
    best = ranked[:min(limit, max(1, len(ranked) // 2))]
    best_ids = {r["id"] for r in best}
    lower = [r for r in reversed(ranked) if r["id"] not in best_ids][:limit]

    def describe(row: dict, label: str) -> str:
        evidence = _creative_evidence(history, row)
        views = max(0, int(row.get("views") or 0))
        likes = max(0, int(row.get("likes") or 0))
        comments = max(0, int(row.get("comments") or 0))
        engagement = 100 * (likes + comments) / views if views else 0.0
        duration = row.get("average_view_duration")
        percentage = row.get("average_view_percentage")
        if percentage is None:
            retention = "average-view metrics unavailable"
        else:
            retention = f"avg viewed {float(percentage):.1f}%"
            if duration is not None:
                retention += f" ({float(duration):.1f}s average view)"
            if float(percentage) >= 75:
                retention += "; strong average consumption among viewers, but this does not prove a low swipe-away rate"
            elif float(percentage) < 45:
                retention += "; weak average consumption suggests investigating pacing and clarity, but does not locate the drop-off"
        line = (
            f'- {label}: "{row.get("title") or "Untitled"}" | format={row.get("style") or "unknown"} '
            f'| topic={str(row.get("topic") or row.get("subject") or "unknown")[:90]} '
            f'| {views:,} views | {engagement:.2f}% likes+comments per view | {retention}'
        )
        if evidence["hook"]:
            line += f'\n  Opening: "{evidence["hook"]}"'
        if evidence["ending"]:
            line += f'\n  Ending: "{evidence["ending"]}"'
        if evidence["scene_count"]:
            line += f'\n  Saved creative plan: {evidence["scene_count"]} scenes'
        if evidence["visual_coverage"] is not None:
            line += f'; visual coverage {evidence["visual_coverage"]}%'
        if evidence["visual_sources"]:
            line += f'; asset sources={", ".join(evidence["visual_sources"])}'
        if evidence["visual_queries"]:
            line += f'\n  Visual search examples: {"; ".join(evidence["visual_queries"])}'
        if evidence["visual_prompts"]:
            line += f'\n  Visual prompt examples: {"; ".join(evidence["visual_prompts"])}'
        return line

    out = [
        "CHANNEL CREATIVE EVIDENCE (mature videos with saved performance data):",
        "Higher-performing examples by the existing channel performance signal:",
    ]
    out.extend(describe(row, "Higher performer") for row in best)
    if lower:
        out.append("Lower-performing examples for contrast:")
        out.extend(describe(row, "Lower performer") for row in lower)
    out.append(
        "How to use this evidence: compare like with like (same format, topic family and similar runtime); "
        "look for patterns repeated across multiple videos; use strong openings as craft examples, never copy "
        "their wording or subject. A high average-view percentage with modest views makes title/packaging/first-frame "
        "testing a hypothesis, not a proven swipe-away diagnosis. Low average-view percentage warrants checking "
        "pacing, clarity and payoff, but only a Studio retention graph can identify the exact second viewers leave. "
        "Visual evidence here is the saved scene search/prompt and asset-coverage metadata, not direct inspection "
        "of image pixels. Treat one-video conclusions as hypotheses and preserve factual accuracy and novelty."
    )
    return "\n".join(out)


def sync_growth_metrics(settings: Settings, history: History) -> dict:
    """Cache channel-level YPP progress metrics from official YouTube APIs.

    These are planning indicators, not a guarantee of YPP-eligible public watch hours/views:
    YouTube Studio remains authoritative for eligibility.
    """
    from datetime import date

    result = {
        "subscribers": None,
        "longform_watch_hours_365d": None,
        "shorts_views_90d": None,
        "updated_at": datetime.now(timezone.utc).isoformat(timespec="seconds"),
        "errors": [],
    }
    try:
        from . import youtube
        yt = youtube.service(settings, interactive=False, extra_scopes=[youtube.SCOPE_READONLY])
        channel_rows = yt.channels().list(part="statistics", mine=True).execute().get("items", [])
        if channel_rows:
            result["subscribers"] = int((channel_rows[0].get("statistics") or {}).get("subscriberCount") or 0)
    except Exception as exc:
        log.info("Could not read channel subscriber count: %s", redact(exc))
        result["errors"].append("subscriber_count_unavailable")

    try:
        api = analytics_service(settings)
        end = (date.today() - timedelta(days=2))
        start_365 = (end - timedelta(days=364)).isoformat()
        start_90 = (end - timedelta(days=89)).isoformat()
        long_report = api.reports().query(
            ids="channel==MINE", startDate=start_365, endDate=end.isoformat(),
            metrics="estimatedMinutesWatched", dimensions="creatorContentType",
            filters="creatorContentType==VIDEO", maxResults=10,
        ).execute()
        long_rows = long_report.get("rows") or []
        if long_rows:
            result["longform_watch_hours_365d"] = round(float(long_rows[0][-1]) / 60.0, 1)

        short_report = api.reports().query(
            ids="channel==MINE", startDate=start_90, endDate=end.isoformat(),
            metrics="views", dimensions="creatorContentType",
            filters="creatorContentType==SHORTS", maxResults=10,
        ).execute()
        short_rows = short_report.get("rows") or []
        if short_rows:
            result["shorts_views_90d"] = int(short_rows[0][-1])
    except Exception as exc:
        log.info("Could not read YPP progress metrics: %s", redact(exc))
        result["errors"].append("analytics_metrics_unavailable")

    history.set_meta("growth_metrics", json.dumps(result, ensure_ascii=False))
    return result
