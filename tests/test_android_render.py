from pathlib import Path

from purffle_shorts.config import Settings
from purffle_shorts.media import MediaItem
from purffle_shorts.render import _direct_still_filter, _encode_args, can_direct_render, segment_lengths
from purffle_shorts.effects import filter_for


def test_android_segment_encoder_is_thread_limited(monkeypatch):
    monkeypatch.setenv("ANDROID_ROOT", "/system")
    args = _encode_args(Settings(), final=False)
    assert "-threads" in args
    assert args[args.index("-threads") + 1] == "2"


def test_android_hard_cut_timing_does_not_add_transition_padding():
    durations = [3.0, 4.0, 5.0]
    assert segment_lengths(durations, 0.0) == durations


def test_direct_still_filter_keeps_full_resolution_and_gentle_motion():
    vf = _direct_still_filter(3.0, Settings(), 0)
    assert "s=1080x1920" in vf
    assert "zoompan" in vf
    assert "trim=duration=3.000" in vf


def test_android_direct_render_accepts_mixed_local_images_and_video(tmp_path):
    image = tmp_path / "shot.png"
    video = tmp_path / "clip.mp4"
    image.touch()
    video.touch()
    media = [
        MediaItem("test", "still", "image", path=image),
        MediaItem("test", "clip", "video", path=video),
    ]
    assert can_direct_render(True, None, media)


def test_direct_render_falls_back_for_complex_or_missing_media(tmp_path):
    image = tmp_path / "shot.png"
    image.touch()
    assert not can_direct_render(False, None, [MediaItem("test", "still", "image", path=image)])
    assert not can_direct_render(True, MediaItem("test", "bg", "video", path=image),
                                [MediaItem("test", "still", "image", path=image)])
    assert not can_direct_render(True, None, [MediaItem("test", "generated", "generated")])


def test_clean_shot_effect_never_generates_an_empty_ffmpeg_filter():
    clean = MediaItem("test", "clean shot", "image", extra={"purffle_effect": {"id": "clean", "filter": ""}})
    assert filter_for(clean) == ""


def test_styled_shot_effect_keeps_a_valid_filter_chain():
    styled = MediaItem("test", "styled shot", "image", extra={
        "purffle_effect": {"id": "warm_subtle", "filter": "eq=contrast=1.05", "strength": 0.5}
    })
    result = filter_for(styled)
    assert result.startswith("eq=contrast=1.05,eq=")
    assert not result.startswith(",")
    assert not result.endswith(",")
