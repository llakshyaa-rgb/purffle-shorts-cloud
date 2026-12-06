import os

from purffle_shorts.config import Settings
from purffle_shorts.render import _encode_args, segment_lengths


def test_android_segment_encoder_is_thread_limited(monkeypatch):
    monkeypatch.setenv("ANDROID_ROOT", "/system")
    args = _encode_args(Settings(), final=False)
    assert "-threads" in args
    assert args[args.index("-threads") + 1] == "2"


def test_android_hard_cut_timing_does_not_add_transition_padding():
    durations = [3.0, 4.0, 5.0]
    assert segment_lengths(durations, 0.0) == durations
