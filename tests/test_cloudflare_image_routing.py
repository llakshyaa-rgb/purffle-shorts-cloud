from __future__ import annotations

import base64

from purffle_shorts.config import Settings
from purffle_shorts.media import (
    CLOUDFLARE_IMAGE_MODELS,
    select_cloudflare_image_model,
    cloudflare_image,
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


def test_cloudflare_editor_uses_schnell_for_simple_director_modes():
    prompt = "DIAGRAM / EXPLANATORY GRAPHIC: a simple process with three clear stages."
    assert select_cloudflare_image_model(prompt) == CLOUDFLARE_IMAGE_MODELS["schnell"]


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



class _ImageResponse:
    status_code = 200

    def json(self):
        return {
            "success": True,
            "result": {"image": base64.b64encode(b"x" * 2048).decode("ascii")},
        }


class _ImageSession:
    def __init__(self):
        self.calls = []

    def post(self, url, **kwargs):
        self.calls.append((url, kwargs))
        return _ImageResponse()


def test_cloudflare_models_use_their_required_request_formats(monkeypatch, tmp_path):
    from purffle_shorts import media

    session = _ImageSession()
    monkeypatch.setattr(media, "http", lambda: session)

    for model in (
        CLOUDFLARE_IMAGE_MODELS["klein-4b"],
        CLOUDFLARE_IMAGE_MODELS["dev"],
        CLOUDFLARE_IMAGE_MODELS["schnell"],
    ):
        destination = tmp_path / (model.rsplit("/", 1)[-1] + ".png")
        cloudflare_image("same test prompt", destination, "account", "token", model,
                         width=512, height=768)
        assert destination.is_file()

    klein_kwargs = session.calls[0][1]
    dev_kwargs = session.calls[1][1]
    schnell_kwargs = session.calls[2][1]

    assert set(klein_kwargs["files"]) == {"prompt", "width", "height"}
    assert "json" not in klein_kwargs
    assert set(dev_kwargs["files"]) == {"prompt", "width", "height", "steps"}
    assert dev_kwargs["files"]["steps"][1] == "25"
    assert "json" not in dev_kwargs
    assert schnell_kwargs["json"] == {"prompt": "same test prompt", "steps": 4}
    assert "files" not in schnell_kwargs


def test_cloudflare_exact_image_cache_avoids_second_api_call(monkeypatch, tmp_path):
    from purffle_shorts import media

    session = _ImageSession()
    monkeypatch.setattr(media, "http", lambda: session)
    cache = tmp_path / "cache"
    first = tmp_path / "first.png"
    second = tmp_path / "second.png"
    model = CLOUDFLARE_IMAGE_MODELS["klein-4b"]

    cloudflare_image("reusable scene", first, "account", "token", model,
                     width=512, height=768, cache_dir=cache)
    monkeypatch.setattr(media, "http", lambda: (_ for _ in ()).throw(AssertionError("cache miss")))
    cloudflare_image("reusable scene", second, "account", "token", model,
                     width=512, height=768, cache_dir=cache)

    assert first.read_bytes() == second.read_bytes()
    assert second.is_file()
