#!/usr/bin/env python3
"""Compare Cloudflare FLUX.2 Klein 4B and FLUX.1 Schnell with one matched prompt.

Reads CLOUDFLARE_ACCOUNT_ID and CLOUDFLARE_API_TOKEN directly from .env.
Writes comparison PNGs to output_videos/cloudflare_image_benchmark/.
"""
from __future__ import annotations

import base64
import os
import time
from pathlib import Path
from urllib.parse import quote

import requests

ROOT = Path(__file__).resolve().parents[1]


def read_env(path: Path) -> dict[str, str]:
    values: dict[str, str] = {}
    if not path.is_file():
        return values
    for raw in path.read_text(encoding="utf-8").splitlines():
        line = raw.strip()
        if not line or line.startswith("#") or "=" not in line:
            continue
        key, value = line.split("=", 1)
        values[key.strip()] = value.strip().strip('"').strip("'")
    return values


def main() -> int:
    env = read_env(ROOT / ".env")
    account = env.get("CLOUDFLARE_ACCOUNT_ID", "").strip()
    token = env.get("CLOUDFLARE_API_TOKEN", "").strip()
    if not account or not token:
        print("Missing CLOUDFLARE_ACCOUNT_ID or CLOUDFLARE_API_TOKEN in .env")
        return 2

    output = ROOT / "output_videos" / "cloudflare_image_benchmark"
    output.mkdir(parents=True, exist_ok=True)
    prompt = (
        "A highly art-directed editorial photograph for a premium science documentary: "
        "a real human neuroscientist in a modern research laboratory carefully studying "
        "a glowing 3D neural network model, candid natural posture, believable hands and face, "
        "subtle film grain, practical cinematic lighting, rich but restrained colors, "
        "beautiful depth and composition, no text, no logos, no watermark. Square frame."
    )
    models = [
        ("flux-2-klein-4b", "@cf/black-forest-labs/flux-2-klein-4b"),
        ("flux-1-schnell", "@cf/black-forest-labs/flux-1-schnell"),
    ]
    headers = {"Authorization": f"Bearer {token}"}
    for label, model in models:
        endpoint = (
            "https://api.cloudflare.com/client/v4/accounts/"
            + quote(account, safe="")
            + "/ai/run/"
            + quote(model, safe="/@")
        )
        started = time.monotonic()
        try:
            if label == "flux-2-klein-4b":
                response = requests.post(
                    endpoint, headers=headers,
                    files={"prompt": (None, prompt), "width": (None, "512"), "height": (None, "512")},
                    timeout=120,
                )
            else:
                response = requests.post(
                    endpoint, headers={**headers, "Content-Type": "application/json"},
                    json={"prompt": prompt, "steps": 4}, timeout=120,
                )
            response.raise_for_status()
            payload = response.json()
            if not payload.get("success"):
                raise RuntimeError(str(payload.get("errors") or payload)[:500])
            encoded = (payload.get("result") or {}).get("image")
            if not encoded:
                raise RuntimeError("Response did not contain result.image")
            target = output / f"{label}.png"
            target.write_bytes(base64.b64decode(encoded))
            elapsed = time.monotonic() - started
            print(f"OK {label}: {elapsed:.1f}s | {target.relative_to(ROOT)} | {target.stat().st_size:,} bytes")
        except Exception as exc:
            print(f"FAILED {label}: {type(exc).__name__}: {exc}")
    print("\nCompare both images side by side. Estimated 512x512 cost:")
    print("  Klein 4B: ~26.05 Neurons")
    print("  Schnell (4 steps): ~43.20 Neurons")
    print("Actual billing/usage shown in your Cloudflare dashboard is authoritative.")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
