from __future__ import annotations

from purffle_shorts.config import Settings
from purffle_shorts.media import (
    CLOUDFLARE_IMAGE_MODELS,
    select_cloudflare_image_model,
)


def test_cloudflare_image_model_defaults_to_editor_routing(monkeypatch):
    monkeypatch.delenv("CLOUDFLARE_IMAGE_MODEL", raising=False)
    assert Settings.from_env().cloudflare_image_model == "auto"


def test_cloudflare_editor_routes_simple_visuals_to_schnell():
    prompt = "A simple background with a subtle texture and distant landscape."
    assert select_cloudflare_image_model(prompt) == CLOUDFLARE_IMAGE_MODELS["schnell"]


def test_cloudflare_editor_routes_regular_visuals_to_klein_4b():
    prompt = "A documentary photograph of a scientist examining a research sample."
    assert select_cloudflare_image_model(prompt) == CLOUDFLARE_IMAGE_MODELS["klein-4b"]


def test_cloudflare_editor_routes_hero_and_complex_visuals_to_dev():
    prompt = "OPENING HOOK FRAME: an intricate, photorealistic close-up with visible hands."
    assert select_cloudflare_image_model(prompt) == CLOUDFLARE_IMAGE_MODELS["dev"]


def test_cloudflare_explicit_model_setting_overrides_auto_routing():
    assert select_cloudflare_image_model(
        "A complex hero shot",
        "@cf/black-forest-labs/flux-1-schnell",
    ) == CLOUDFLARE_IMAGE_MODELS["schnell"]


def test_cloudflare_rejects_unknown_explicit_model():
    try:
        select_cloudflare_image_model("A normal scene", "not-a-model")
    except ValueError as exc:
        assert "Unsupported CLOUDFLARE_IMAGE_MODEL" in str(exc)
    else:
        raise AssertionError("Unknown model override should be rejected")
