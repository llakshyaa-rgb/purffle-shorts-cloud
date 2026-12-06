import pytest

from purffle_shorts.pipeline import validate_short_runtime


def test_short_runtime_accepts_requested_duration_within_tolerance():
    validate_short_runtime(43.5, 40)


def test_short_runtime_rejects_major_overrun_before_rendering():
    with pytest.raises(RuntimeError, match="Stopped before footage/rendering"):
        validate_short_runtime(132.9, 40)


def test_short_runtime_rejects_major_underrun():
    with pytest.raises(RuntimeError, match="requested 40s"):
        validate_short_runtime(18.0, 40)


def test_short_runtime_allows_longer_explicit_targets():
    validate_short_runtime(180.0, 180)
