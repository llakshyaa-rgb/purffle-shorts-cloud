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


from purffle_shorts.pipeline import validate_longform_runtime


@pytest.mark.parametrize("actual,target", [(360, 360), (378, 360), (396, 360), (540, 600)])
def test_longform_runtime_accepts_within_ten_percent(actual, target):
    validate_longform_runtime(actual, target)


@pytest.mark.parametrize("actual,target", [(300, 360), (401, 360), (480, 600)])
def test_longform_runtime_rejects_outside_ten_percent(actual, target):
    with pytest.raises(RuntimeError, match="Long-form script runtime"):
        validate_longform_runtime(actual, target)
