from purffle_shorts.pipeline import chapter_description, longform_chapters
from purffle_shorts.script import Scene, Script
from purffle_shorts.timing import SceneTiming


def _script(style="longform"):
    return Script(
        topic="A history of space exploration",
        title="How We Reached the Moon",
        hook_text="",
        scenes=[
            Scene(narration=f"Chapter idea {i} explains the next stage of the space race.",
                  search_query="space exploration", image_prompt="historical spaceflight")
            for i in range(50)
        ],
        description="A documentary about space exploration.",
        style=style,
    )


def test_longform_chapters_are_grounded_in_scene_timestamps():
    timeline = [SceneTiming(i, i * 8.4, (i + 1) * 8.4) for i in range(50)]
    chapters = longform_chapters(_script(), timeline, 420)
    assert len(chapters) >= 3
    assert chapters[0]["start"] == 0
    assert all(b["start"] - a["start"] >= 10 for a, b in zip(chapters, chapters[1:]))
    assert all(ch["title"] for ch in chapters)
    lines = chapter_description(chapters).splitlines()
    assert len(lines) == len(chapters)
    assert lines[0].startswith("00:00 ")


def test_chapters_are_not_added_to_shorts_or_tiny_videos():
    timeline = [SceneTiming(i, i * 2, (i + 1) * 2) for i in range(10)]
    assert longform_chapters(_script("story"), timeline, 420) == []
    assert longform_chapters(_script(), timeline, 30) == []
