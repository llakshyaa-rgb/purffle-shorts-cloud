from purffle_shorts import media as M
from purffle_shorts.config import Settings


class R:
    def __init__(self, data):
        self.status_code, self._d, self.text = 200, data, ""

    def json(self):
        return self._d


class S:
    def __init__(self, data):
        self.data, self.params = data, []

    def get(self, url, params=None, headers=None, timeout=None):
        self.params.append(params)
        return R(self.data)


def test_vivago_image_uses_documented_async_api(monkeypatch, tmp_path):
    calls = []

    class Response:
        status_code = 200
        text = ""
        def __init__(self, data): self.data = data
        def json(self): return self.data

    class Session:
        def post(self, url, headers=None, json=None, timeout=None):
            calls.append(("post", url, json, headers))
            return Response({"code": 0, "result": {"task_id": "task-2"}})
        def get(self, url, headers=None, params=None, timeout=None):
            calls.append(("get", url, params, headers))
            return Response({"code": 0, "result": {"sub_task_results": [
                {"task_status": 1, "task_completion": 1.0, "image": "https://cdn.example/vivago.jpg"}
            ]}})

    monkeypatch.setattr(M, "http", lambda: Session())
    monkeypatch.setattr(M.time, "sleep", lambda _: None)
    monkeypatch.setattr(M, "download", lambda url, dest, **kw: dest.write_bytes(b"image"))
    dest = tmp_path / "vivago.png"
    assert M.vivago_image("a cinematic city", dest, "viva-token", "v1.0-fast") == dest
    assert dest.read_bytes() == b"image"
    assert calls[0][2]["resolution"] == "832*1248"
    assert calls[0][3]["Authorization"] == "Bearer viva-token"
    assert calls[1][2]["task_id"] == "task-2"


def test_pexels_file_choice_prefers_1080_not_4k():
    files = [
        {"link": "u4k", "width": 2160, "height": 3840, "file_type": "video/mp4"},
        {"link": "u1080", "width": 1080, "height": 1920, "file_type": "video/mp4"},
        {"link": "u720", "width": 720, "height": 1280, "file_type": "video/mp4"},
        {"link": "", "width": 1080, "height": 1920},
        {"link": "hls", "width": None, "height": None},
    ]
    assert M._pexels_pick_file(files, prefer_4k=False)["link"] == "u1080"
    assert M._pexels_pick_file(files, prefer_4k=True)["link"] == "u4k"
    assert M._pexels_pick_file(files[2:3], False)["link"] == "u720"


def test_pexels_videos_parse(monkeypatch):
    data = {"videos": [{"id": 7, "duration": 12, "user": {"name": "Ann"},
                        "video_files": [{"link": "a", "width": 1080, "height": 1920, "file_type": "video/mp4"}]}]}
    sess = S(data)
    monkeypatch.setattr(M, "http", lambda: sess)
    items = M.pexels_videos("octopus", "key")
    assert items[0].key == "pexels:7" and items[0].portrait and items[0].duration == 12
    assert sess.params[0]["orientation"] == "portrait"


def test_pixabay_prefers_medium(monkeypatch):
    data = {"hits": [{"id": 3, "duration": 9, "user": "bob", "videos": {
        "large": {"url": "L", "width": 3840, "height": 2160},
        "medium": {"url": "Md", "width": 1920, "height": 1080},
        "small": {"url": "", "width": 0, "height": 0}}}]}
    monkeypatch.setattr(M, "http", lambda: S(data))
    assert M.pixabay_videos("x", "k")[0].url == "Md"
    assert M.pixabay_videos("x", "k", prefer_4k=True)[0].url == "L"


def test_claim_skips_used_media():
    v = M.Visuals(Settings(), used_keys={"pexels:1"})
    a = M.MediaItem("pexels", "1", "video", width=1080, height=1920, duration=10)
    b = M.MediaItem("pexels", "2", "video", width=1920, height=1080, duration=10)
    assert v._claim([a, b], 5).key == "pexels:2"
    assert v._claim([a, b], 5) is None


def test_simplify_query():
    assert M.simplify_query("The octopus in the deep ocean") == "octopus deep"


def test_director_search_query_extracts_subject_and_action_not_style_boilerplate():
    query = M._director_search_query(
        "REAL-WORLD DOCUMENTARY FOOTAGE: A Saturn-like planet floating in a giant ocean. "
        "Documentary-style footage, portrait 9:16 framing; no text, no collage."
    )
    assert query.lower().startswith("a saturn-like planet floating in a giant ocean")
    assert "documentary-style" not in query.lower()
    assert "portrait" not in query.lower()


def test_director_search_query_handles_empty_and_character_suffix():
    assert M._director_search_query("") == ""
    query = M._director_search_query(
        "A detective opens a locked wooden door. Cinematic lighting.\\nREUSABLE CHARACTER: purffle_detective"
    )
    assert "detective" in query.lower() and "door" in query.lower()
    assert "purffle" not in query.lower()


def test_no_footage_falls_back_to_generated(tmp_path):
    v = M.Visuals(Settings(visual_sources=["local"], media_dir=str(tmp_path / "none")))
    item = v.for_scene(0, "octopus", "octopus", "sea", 3.0, tmp_path)
    assert item.source == "library" and item.kind == "image"


def test_pollinations_payment_required_stops_asking(monkeypatch, tmp_path, caplog):
    calls = []

    def refuse(prompt, dest, width, height, key=""):
        calls.append(key)
        raise M.PermanentError("download https://image.pollinations.ai/...: HTTP 402 — {}")
    monkeypatch.setattr(M, "pollinations_image", refuse)
    v = M.Visuals(Settings(visual_sources=["pollinations"], pollinations_api_key="pk_x"))
    items = [v.for_scene(i, "cat", "a cat", "cats", 3.0, tmp_path) for i in range(4)]
    assert calls == ["pk_x"] and all(i.source == "library" for i in items)
    assert "POLLINATIONS_API_KEY" in caplog.text and caplog.text.count("refused") == 1


def test_pexels_items_carry_description_and_rank(monkeypatch):
    data = {"videos": [
        {"id": 1, "duration": 9, "url": "https://www.pexels.com/video/city-traffic-at-night-111/",
         "video_files": [{"link": "a", "width": 1080, "height": 1920, "file_type": "video/mp4"}]},
        {"id": 2, "duration": 9, "url": "https://www.pexels.com/video/an-octopus-swimming-in-the-sea-222/",
         "video_files": [{"link": "b", "width": 1080, "height": 1920, "file_type": "video/mp4"}]}]}
    monkeypatch.setattr(M, "http", lambda: S(data))
    a, b = M.pexels_videos("octopus", "key")
    assert (a.rank, b.rank) == (0, 1)
    assert b.text == "an octopus swimming in the sea"


def test_relevance_matches_word_forms():
    item = M.MediaItem("pexels", "1", "video", text="octopuses swimming near a coral reef")
    assert M.relevance(item, "octopus swims") == 1.0
    assert M.relevance(item, "octopus city") == 0.5
    assert M.relevance(M.MediaItem("local", "x", "video"), "anything") == 0.5  # no description: neutral


def test_claim_prefers_the_clip_that_shows_the_scene(monkeypatch):
    monkeypatch.setattr(M.random, "uniform", lambda a, b: 0.0)
    v = M.Visuals(Settings())
    # The search engine ranked an unrelated clip first; the matching one should still win.
    off = M.MediaItem("pexels", "1", "video", width=1080, height=1920, duration=10, rank=0,
                      text="woman walking in a park")
    on = M.MediaItem("pexels", "2", "video", width=1080, height=1920, duration=10, rank=3,
                     text="octopus camouflage on coral reef")
    assert v._claim([off, on], 5, "octopus camouflage").key == "pexels:2"
    # With equal descriptions the search ranking decides.
    first = M.MediaItem("pexels", "3", "video", width=1080, height=1920, duration=10, rank=0, text="ocean waves")
    later = M.MediaItem("pexels", "4", "video", width=1080, height=1920, duration=10, rank=9, text="ocean waves")
    assert v._claim([later, first], 5, "ocean waves").key == "pexels:3"


def test_intentional_gradient_skips_irrelevant_media_search(tmp_path, monkeypatch):
    v = M.Visuals(Settings(visual_sources=["pexels"], pexels_api_key="test"))
    monkeypatch.setattr(v, "_search", lambda *a, **k: (_ for _ in ()).throw(AssertionError("must not search")))
    item = v.for_scene(
        3, "abstract transition", "ABSTRACT GRADIENT BACKGROUND: dark indigo gradient",
        "space", 3.0, tmp_path,
    )
    assert item.source == "generated"
    assert item.extra["intentional_gradient"] is True



def test_strong_stock_match_rejects_santa_cartoon_for_documentary():
    off = M.MediaItem("pixabay", "1", "video", text="octopus santa cartoon 3d christmas ocean underwater")
    on = M.MediaItem("pixabay", "2", "video", text="octopus underwater sea coconut octopus ocean nature animal")
    brief = "REAL-WORLD DOCUMENTARY FOOTAGE: An octopus moving along the ocean floor."
    assert not M._strong_stock_match(off, "octopus underwater", "octopus moving ocean floor", brief)
    assert M._strong_stock_match(on, "octopus underwater", "octopus moving ocean floor", brief)


def test_visual_search_cache_persists_empty_and_nonempty_results(monkeypatch, tmp_path):
    v = M.Visuals(Settings(visual_sources=["pixabay"], pixabay_api_key="test-key", media_dir=str(tmp_path)))
    calls = []
    item = M.MediaItem("pixabay", "12", "video", url="https://example.test/clip.mp4",
                       text="octopus underwater", width=1080, height=1920, duration=8)

    def fake_search(query, *args, **kwargs):
        calls.append(query)
        return [item] if query == "octopus underwater" else []

    monkeypatch.setattr(M, "pixabay_videos", fake_search)
    first = v._search("pixabay", "octopus underwater")
    empty_first = v._search("pixabay", "rare animal that does not exist")
    assert len(first) == 1 and empty_first == [] and len(calls) == 2

    v2 = M.Visuals(Settings(visual_sources=["pixabay"], pixabay_api_key="test-key", media_dir=str(tmp_path)))
    second = v2._search("pixabay", "octopus underwater")
    empty_second = v2._search("pixabay", "rare animal that does not exist")
    assert len(second) == 1 and second[0].id == "12"
    assert empty_second == []
    assert len(calls) == 2  # positive and empty results both persist across Visuals instances


def test_strong_stock_match_requires_specific_shot_not_broad_topic():
    brief = "REAL-WORLD DOCUMENTARY FOOTAGE: A helicopter landing on a remote island."
    unrelated = M.MediaItem(
        "pixabay", "unrelated", "video",
        text="helicopter flying over city traffic at night",
    )
    matching = M.MediaItem(
        "pixabay", "matching", "video",
        text="helicopter landing on a remote island coast",
    )
    assert not M._strong_stock_match(
        unrelated, "remote island mystery", "helicopter landing on a remote island", brief
    )
    assert M._strong_stock_match(
        matching, "remote island mystery", "helicopter landing on a remote island", brief
    )


def test_strong_stock_match_rejects_single_incidental_keyword():
    brief = "REAL-WORLD DOCUMENTARY FOOTAGE: A diver discovering a shipwreck underwater."
    incidental = M.MediaItem(
        "pexels", "incidental", "video",
        text="diver swimming in a pool, people relaxing on a beach",
    )
    assert not M._strong_stock_match(
        incidental, "shipwreck discovery", "diver discovering a shipwreck underwater", brief
    )

def test_for_scenes_collects_completed_futures_in_original_scene_order(monkeypatch, tmp_path):
    visuals = M.Visuals(Settings(visual_sources=["local"]))

    def fake_for_scene(index, query, prompt, topic, seconds, dest_dir):
        return M.MediaItem("test", str(index), "image", query=query)

    monkeypatch.setattr(visuals, "for_scene", fake_for_scene)
    jobs = [
        ("short", "prompt 0", 2.0),
        ("a much more specific footage search", "prompt 1", 2.0),
        ("medium search", "prompt 2", 2.0),
    ]

    items = visuals.for_scenes(jobs, "test topic", tmp_path)

    assert [item.id for item in items] == ["0", "1", "2"]

def test_for_scenes_keeps_other_scenes_when_one_task_fails(monkeypatch, tmp_path, caplog):
    visuals = M.Visuals(Settings(visual_sources=["local"]))

    def flaky_for_scene(index, query, prompt, topic, seconds, dest_dir):
        if index == 1:
            raise RuntimeError("temporary footage provider failure")
        return M.MediaItem("test", str(index), "image", query=query)

    monkeypatch.setattr(visuals, "for_scene", flaky_for_scene)
    jobs = [
        ("first scene", "prompt 0", 2.0),
        ("second scene", "prompt 1", 2.0),
        ("third scene", "prompt 2", 2.0),
    ]

    items = visuals.for_scenes(jobs, "test topic", tmp_path)

    assert [item.id for item in items] == ["0", "gradient-1", "2"]
    assert items[1].source == "generated"
    assert "Scene 2 footage task failed" in caplog.text





def test_scene_worker_count_adds_two_bounded_workers():
    assert M.scene_worker_count(["cloudflare"], 12) == 4
    assert M.scene_worker_count(["pexels", "pixabay"], 12) == 8
    assert M.scene_worker_count(["cloudflare"], 2) == 2
    assert M.scene_worker_count(["pexels"], 0) == 0



def test_director_search_query_removes_opening_hook_boilerplate():
    query = M._director_search_query(
        "REAL-WORLD DOCUMENTARY FOOTAGE: OPENING HOOK FRAME: begin immediately on the clearest detail; "
        "no fade-in or empty establishing shot. A therapist speaking with a patient in a quiet office. "
        "Natural lighting, portrait framing."
    )
    assert query.lower().startswith("a therapist speaking with a patient")
