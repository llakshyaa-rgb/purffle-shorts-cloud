"""The Studio web app's server: security checks, the JSON API and a real (offline) job."""

import http.client
import json
import logging
import re
import threading
import time
from http.server import ThreadingHTTPServer

import pytest

from purffle_shorts import studio as ST


@pytest.fixture
def server(settings):
    app = ST.StudioServer(settings.with_overrides(upload=False))
    httpd = ThreadingHTTPServer(("127.0.0.1", 0), ST._handler(app, "127.0.0.1"))
    threading.Thread(target=httpd.serve_forever, daemon=True).start()
    yield app, httpd.server_address[1]
    httpd.shutdown()
    httpd.server_close()
    root = logging.getLogger()
    for h in [h for h in root.handlers if isinstance(h, ST._JobLog)]:
        root.removeHandler(h)


def req(port, method, path, body=None, token=None, host=None):
    c = http.client.HTTPConnection("127.0.0.1", port, timeout=10)
    headers = {"Content-Type": "application/json"}
    if token:
        headers["X-Studio-Token"] = token
    if host:
        headers["Host"] = host
    c.request(method, path, body=json.dumps(body) if body is not None else None, headers=headers)
    r = c.getresponse()
    data = r.read()
    c.close()
    return r.status, dict(r.getheaders()), data


def test_page_has_token_and_strict_csp(server):
    app, port = server
    status, headers, body = req(port, "GET", "/")
    assert status == 200 and app.token.encode() in body and b"__TOKEN__" not in body
    assert "default-src 'self'" in headers["Content-Security-Policy"]
    assert "unsafe-inline" not in headers["Content-Security-Policy"]
    assert req(port, "GET", "/static/app.js")[0] == 200
    assert req(port, "GET", "/static/../studio.py")[0] == 404


def test_other_host_names_are_refused(server):
    app, port = server
    assert req(port, "GET", "/api/info", host="evil.example:8765")[0] == 421
    assert req(port, "GET", "/api/info", host=f"localhost:{port}")[0] == 200


def test_writes_need_the_token(server):
    app, port = server
    assert req(port, "POST", "/api/ideas", {"subject": "x"})[0] == 403
    status, _, body = req(port, "POST", "/api/ideas", {"subject": "Why cats purr", "style": "facts"}, app.token)
    assert status == 200
    iid = json.loads(body)["id"]
    ideas = json.loads(req(port, "GET", "/api/ideas")[2])["pending"]
    assert [(i["id"], i["style"]) for i in ideas] == [(iid, "facts")]
    req(port, "POST", f"/api/ideas/{iid}/delete", {}, app.token)
    assert json.loads(req(port, "GET", "/api/ideas")[2])["pending"] == []


def test_options_and_doctor(server):
    app, port = server
    opts = json.loads(req(port, "GET", "/api/options")[2])
    assert {"chat", "dialogue"} <= set(opts["styles"]) and "16:9" in opts["aspects"]
    checks = json.loads(req(port, "GET", "/api/doctor")[2])
    assert any(c["label"] == "Python" for c in checks)



def test_studio_exposes_only_three_primary_formats(server):
    _, port = server
    body = req(port, "GET", "/static/app.js")[2].decode("utf-8")
    match = re.search(r"const FORMATS = \[(.*?)\n\];\nconst MULTI", body, re.S)
    assert match
    formats = re.findall(r'^\s+\["([^"]+)", "([^"]+)"', match.group(1), re.M)
    assert formats == [
        ("auto", "Main Hybrid"),
        ("fantasy", "Character Film"),
        ("longform", "Long-form Video"),
    ]
    assert 'f.style === "auto" ?' in body

def test_form_values_are_validated(server):
    app, _ = server
    s = app.overrides({"caption_style": "<script>", "aspect": "16:9", "duration": "999", "review": "rewrite",
                       "grade": "cinematic", "visuals": ["pollinations"], "music": False, "tts": "rm -rf"})
    assert s.caption_style == app.settings.caption_style and s.resolution == (1920, 1080)
    assert s.target_seconds == 170 and s.color_grade == "cinematic" and s.visual_sources == ["pollinations"]
    assert s.music_volume == 0.0 and s.tts_engine == app.settings.tts_engine

    longform = app.overrides({"style": "longform", "duration": "360", "aspect": "9:16"})
    assert longform.style == "longform"
    assert longform.target_seconds == 360
    assert longform.resolution == (1920, 1080)
    assert longform.max_shot_seconds == 8.0


def test_auto_creator_request_preserves_selected_format_and_duration(server, monkeypatch):
    app, port = server
    captured = {}

    def capture(kind, params, label=""):
        captured.update(kind=kind, params=params, label=label)
        return ST.Job(id=999, kind=kind, params=params, label=label)

    monkeypatch.setattr(app, "submit", capture)
    payload = {
        "style": "longform", "duration": 360, "aspect": "16:9",
        "language": "en", "visual_mode": "match", "visuals": ["commons", "pixabay"],
        "review": "score", "privacy": "private",
    }
    status, _, body = req(port, "POST", "/api/make-next", payload, app.token)
    assert status == 200 and json.loads(body)["job"] == 999
    assert captured["kind"] == "make"
    assert captured["params"]["auto_creator"] is True
    assert captured["params"]["style"] == "longform"
    assert captured["params"]["duration"] == 360
    assert captured["params"]["aspect"] == "16:9"
    assert captured["params"]["visuals"] == ["commons", "pixabay"]
    assert captured["params"]["upload"] is False


def test_offline_draft_job_runs_to_completion(server):
    app, port = server
    status, _, body = req(port, "POST", "/api/draft", {"offline": True, "style": "chat"}, app.token)
    jid = json.loads(body)["job"]
    for _ in range(100):
        job = json.loads(req(port, "GET", f"/api/jobs/{jid}")[2])
        if job["status"] in ("done", "failed"):
            break
        time.sleep(0.05)
    assert job["status"] == "done", job
    assert job["result"]["script"]["style"] == "chat" and job["pct"] == 100
    assert job["label"] == "Demo video"
    log_file = app.log_dir / f"job-{jid:06d}.log"
    log_text = log_file.read_text(encoding="utf-8")
    assert "JOB START kind=draft" in log_text and "JOB END status=done" in log_text


def _job(port, jid, until=("done", "failed", "cancelled"), tries=600):
    for _ in range(tries):
        job = json.loads(req(port, "GET", f"/api/jobs/{jid}")[2])
        if job["status"] in until:
            return job
        time.sleep(0.05)
    return job


def test_event_stream_pushes_job_changes(server):
    app, port = server
    c = http.client.HTTPConnection("127.0.0.1", port, timeout=10)
    c.request("GET", "/api/events")
    r = c.getresponse()
    assert r.status == 200 and r.getheader("Content-Type").startswith("text/event-stream")
    jid = json.loads(req(port, "POST", "/api/draft", {"offline": True}, app.token)[2])["job"]
    seen = set()
    deadline = time.time() + 15
    while time.time() < deadline and "done" not in seen:
        line = r.fp.readline().decode()
        if line.startswith("data: "):
            jobs = json.loads(line[6:])
            seen |= {j["status"] for j in jobs if j["id"] == jid}
    c.close()
    assert "done" in seen  # the finished job arrived on the stream, without polling


def test_a_running_job_can_be_cancelled(server, monkeypatch):
    from purffle_shorts import pipeline as P
    from purffle_shorts.utils import CANCEL
    app, port = server
    started = threading.Event()
    real_step = P.Studio._step

    def slow_step(self, stage, message=""):
        if stage == "voice":
            started.set()
            for _ in range(200):  # stand-in for a long stage that checks for cancellation
                if CANCEL.is_set():
                    break
                time.sleep(0.02)
        return real_step(self, stage, message)
    monkeypatch.setattr(P.Studio, "_step", slow_step)
    jid = json.loads(req(port, "POST", "/api/make", {"offline": True}, app.token)[2])["job"]
    assert started.wait(10)
    assert json.loads(req(port, "POST", f"/api/jobs/{jid}/cancel", {}, app.token)[2])["ok"]
    job = _job(port, jid)
    assert job["status"] == "cancelled", job
    assert app.studio.history.recent(5) == []  # nothing half-made was left in the library
    assert not CANCEL.is_set()                 # the next job starts clean


def test_password_protects_everything(settings):
    app = ST.StudioServer(settings.with_overrides(upload=False))
    httpd = ThreadingHTTPServer(("127.0.0.1", 0), ST._handler(app, "127.0.0.1", password="s3cret"))
    threading.Thread(target=httpd.serve_forever, daemon=True).start()
    port = httpd.server_address[1]
    try:
        status, headers, _ = req(port, "GET", "/api/info")
        assert status == 401 and "Basic" in headers["WWW-Authenticate"]
        import base64
        good = "Basic " + base64.b64encode(b"me:s3cret").decode()
        bad = "Basic " + base64.b64encode(b"me:nope").decode()
        c = http.client.HTTPConnection("127.0.0.1", port, timeout=10)
        c.request("GET", "/api/info", headers={"Authorization": bad})
        assert c.getresponse().status == 401
        c = http.client.HTTPConnection("127.0.0.1", port, timeout=10)
        c.request("GET", "/api/info", headers={"Authorization": good})
        assert c.getresponse().status == 200
    finally:
        httpd.shutdown()
        httpd.server_close()
        root = logging.getLogger()
        for h in [h for h in root.handlers if isinstance(h, ST._JobLog)]:
            root.removeHandler(h)


def test_running_jobs_report_an_eta(server):
    app, port = server
    app.studio.clock.avg.update({"voice": 2.0, "render": 4.0})  # as if the machine had made videos before
    st = app.studio
    st._begin(["voice", "footage", "captions", "render", "check", "done"])
    st._step("voice")
    eta = st.eta()
    assert eta is not None and eta > 4.0
    st._t_start -= 10  # ten seconds into the job
    st._step("render")
    st._sub(0.5)
    assert st.eta() == 3.0  # the second half of render (2 s) + the default 1 s for the check
    assert 0 < st._pct < 100


def test_bundled_fonts_and_brand_assets_are_served(server):
    app, port = server
    status, headers, body = req(port, "GET", "/static/fonts/SchibstedGrotesk.woff2")
    assert status == 200 and headers["Content-Type"] == "font/woff2" and body[:4] == b"wOF2"
    assert "max-age" in headers["Cache-Control"]
    assert req(port, "GET", "/static/fonts/JetBrainsMono.woff2")[0] == 200
    assert req(port, "GET", "/static/fonts/missing.woff2")[0] == 404
    assert req(port, "GET", "/static/fonts/../app.js")[0] == 404
    status, headers, body = req(port, "GET", "/static/icon.svg")
    assert status == 200 and b"<svg" in body


def test_page_has_no_inline_styles_or_scripts(server):
    """The Content-Security-Policy forbids inline styles and scripts, so the markup must not use them."""
    import re
    app, port = server
    html = req(port, "GET", "/")[2].decode()
    js = req(port, "GET", "/static/app.js")[2].decode()
    assert not re.search(r"\sstyle=", html) and not re.search(r"<script>(?!\s*</script>)", html)
    assert not re.search(r"""\sstyle=["']""", js)



def test_visual_asset_api_seeds_and_serves_reusable_characters(server):
    app, port = server
    status, _, body = req(port, "GET", "/api/assets")
    assert status == 200
    assets = json.loads(body)
    assert len(assets) >= 5
    status, _, body = req(port, "GET", "/api/assets?kind=character")
    characters = json.loads(body)
    assert status == 200 and len(characters) == 5
    assert all(a["character"] != "symbolic_mascot" for a in characters)
    narrator = next(a for a in assets if a["character"] == "hooded_narrator")
    assert "path" not in narrator
    status, headers, image = req(port, "GET", f"/assets/{narrator['id']}.png")
    assert status == 200 and headers["Content-Type"] == "image/png"
    assert image.startswith(b"\x89PNG\r\n\x1a\n")
    assert req(port, "GET", "/assets/../../etc/passwd.png")[0] == 404



def test_queued_studio_jobs_survive_restart_without_replaying_running_uploads(settings, monkeypatch):
    app = ST.StudioServer(settings.with_overrides(upload=False))
    queued = ST.Job(id=17, kind="draft", params={"offline": True}, label="Persisted draft")
    interrupted = ST.Job(id=18, kind="upload", params={"id": 3}, label="Interrupted upload",
                         status="running", started=time.time())
    app.jobs[queued.id] = queued
    app.jobs[interrupted.id] = interrupted
    app._next = 19
    app._persist_jobs()

    # Keep the restored worker idle so this test can inspect the queue before execution.
    monkeypatch.setattr(ST.StudioServer, "_worker", lambda self: time.sleep(1))
    restored = ST.StudioServer(settings.with_overrides(upload=False))
    try:
        assert restored.jobs[17].status == "queued"
        assert restored.queue.qsize() == 1
        assert restored.jobs[18].status == "failed"
        assert restored.jobs[18].result["interrupted"] is True
        assert "Check the Library" in restored.jobs[18].message
    finally:
        # The test-only idle worker is a daemon and exits on its own.
        pass


def test_manual_schedule_and_approval_are_persistent_but_upload_stays_disabled(server, tmp_path):
    from datetime import datetime, timedelta, timezone

    app, port = server
    video = tmp_path / "approved-test.mp4"
    video.write_bytes(b"test video bytes")
    vid = app.studio.history.add_video(
        title="Approval test", status="rendered", folder=str(tmp_path),
        video_path=str(video), duration=10, style="facts",
    )

    future = (datetime.now(timezone.utc) + timedelta(hours=2)).replace(microsecond=0)
    status, _, body = req(port, "POST", f"/api/videos/{vid}/schedule",
                          {"publish_at": future.isoformat()}, app.token)
    assert status == 200
    saved = json.loads(body)["publish_at"]
    assert saved.endswith("Z")
    assert app.studio.history.get(vid)["publish_at"] == saved

    second_file = tmp_path / "second-approved-test.mp4"
    second_file.write_bytes(b"second test video")
    second_vid = app.studio.history.add_video(
        title="Second approval test", status="rendered", folder=str(tmp_path),
        video_path=str(second_file), duration=10, style="facts",
    )
    status, _, body = req(port, "POST", f"/api/videos/{second_vid}/schedule",
                          {"publish_at": saved}, app.token)
    assert status == 400 and "already reserves" in json.loads(body)["error"]

    status, _, body = req(port, "POST", f"/api/videos/{vid}/approval",
                          {"approved": True}, app.token)
    assert status == 200 and json.loads(body)["approval_status"] == "approved"
    assert app.studio.history.get(vid)["approval_status"] == "approved"

    # Changing the intended publish behavior must revoke the previous approval.
    status, _, body = req(port, "POST", f"/api/videos/{vid}/schedule", {"publish_at": ""}, app.token)
    assert status == 200
    assert app.studio.history.get(vid)["publish_at"] is None
    assert app.studio.history.get(vid)["approval_status"] == "pending"

    # Approval is not permission to bypass UPLOAD=false; the server enforces the hard stop.
    status, _, body = req(port, "POST", f"/api/upload/{vid}", {}, app.token)
    assert status == 403 and "UPLOAD=false" in json.loads(body)["error"]


def test_mature_projects_are_private_only_and_cannot_be_approved_or_scheduled(server, tmp_path):
    from datetime import datetime, timedelta, timezone

    app, port = server
    video = tmp_path / "mature-private.mp4"
    video.write_bytes(b"private test video")
    vid = app.studio.history.add_video(
        title="Private mature-theme test", status="rendered", folder=str(tmp_path),
        video_path=str(video), mature_tone=1,
    )

    status, _, body = req(port, "POST", f"/api/videos/{vid}/approval",
                          {"approved": True}, app.token)
    assert status == 403 and "private-only" in json.loads(body)["error"]
    assert app.studio.history.get(vid)["approval_status"] == "pending"

    future = (datetime.now(timezone.utc) + timedelta(hours=2)).isoformat()
    status, _, body = req(port, "POST", f"/api/videos/{vid}/schedule",
                          {"publish_at": future}, app.token)
    assert status == 400 and "private-only" in json.loads(body)["error"]
    assert app.studio.history.get(vid)["publish_at"] is None

    # The per-job flag is a strict boolean, never Python truthiness of arbitrary strings.
    assert app.overrides({"mature_tone": "false"}).mature_tone is False
    safe = app.overrides({"mature_tone": True, "upload": True, "privacy": "public"})
    assert safe.mature_tone is True
    assert safe.upload is False and safe.privacy == "private"


def test_mature_video_upload_is_blocked_inside_pipeline_even_when_upload_enabled(settings, tmp_path):
    from purffle_shorts.pipeline import Studio

    video = tmp_path / "mature-private.mp4"
    video.write_bytes(b"private test video")
    history = ST.StudioServer(settings).studio.history
    vid = history.add_video(
        title="Private mature-theme test", status="rendered", folder=str(tmp_path),
        video_path=str(video), mature_tone=1,
    )
    pipeline = Studio(settings.with_overrides(upload=True))
    assert pipeline.upload_record(vid) == "private-only"


def test_manual_schedule_rejects_past_times_and_missing_files(server, tmp_path):
    from datetime import datetime, timedelta

    app, port = server
    video = tmp_path / "schedule-test.mp4"
    video.write_bytes(b"test-video")
    vid = app.studio.history.add_video(
        title="Schedule test", status="rendered", folder=str(tmp_path), video_path=str(video),
    )
    past = (datetime.now().astimezone() - timedelta(hours=1)).isoformat()
    status, _, body = req(port, "POST", f"/api/videos/{vid}/schedule", {"publish_at": past}, app.token)
    assert status == 400 and "future" in json.loads(body)["error"]

    missing = app.studio.history.add_video(
        title="Missing file", status="rendered", folder=str(tmp_path), video_path=str(tmp_path / "gone.mp4"),
    )
    status, _, body = req(port, "POST", f"/api/videos/{missing}/approval", {"approved": True}, app.token)
    assert status == 404


def test_character_filter_returns_the_reusable_cast(server):
    app, port = server
    status, _, body = req(port, "GET", "/api/assets?kind=character")
    assert status == 200
    assets = json.loads(body)
    assert len(assets) >= 5
    assert {"hooded_narrator", "detective", "scientist", "explorer", "mysterious_figure"} <= {
        asset["character"] for asset in assets
    }
