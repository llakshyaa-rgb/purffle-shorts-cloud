# Rust migration status

This branch is an isolated Rust implementation. The Python application on `main` remains intact and is still the complete reference implementation. The Rust branch has received additional parity work, but it must not replace Python until the remaining compatibility items are closed and the Rust build and end-to-end workflows are runtime-tested.

## Implemented in Rust

- Async Tokio/Axum Studio, persistent SQLite history, bounded jobs, cancellation and restart recovery.
- Provider adapters for OpenAI, Anthropic, Gemini, Cloudflare Workers AI, Groq, APInex, DeepSeek, Mistral, Together, xAI, Ollama, LM Studio and OpenAI-compatible APIs.
- Format-aware generation prompts, optional non-blocking Script Doctor, editable script persistence, visual direction and long-form chapter timestamps; coherent deterministic fantasy recipe library integrated into script and shot direction.
- Weighted topic discovery with niche fallback, topic files, Google Trends RSS, Wikipedia On This Day, Reddit TIL RSS, configured RSS feeds and YouTube search suggestions; deduplication is persisted.
- Topic, article URL and local text/Markdown/HTML document inputs; offline topic mode and a complete no-network demo render with procedural PPM visuals and silent narration (demo records are private-only).
- Auto visual routing: stock footage for standard scenes, Cloudflare image generation for complex/graphic scenes, fallback between routes, and persistent Pillow illustration/diagram assets for suitable scenes when the Python package is available. Canonical reusable character artwork is exposed in the Studio gallery.
- FFmpeg video rendering, 120 effect presets, 24 rotating transitions, music ducking, word-timed karaoke ASS captions with speaker colouring and configurable styles, downloadable SRT sidecars, procedural SFX, title/watermark/progress overlays and timed chat, Reddit-card, creator-panel, number-badge, emoji and callout panels with configurable placement and per-panel fade, slide and pop/bounce entrance animation; full-screen and split-screen looping background-video layouts.
- Edge TTS, OpenAI TTS, ElevenLabs, system TTS and silent timing tracks; optional Kokoro/Coqui local runtimes; persistent content-addressed voice cache capped at 500 audio entries with paired alignment sidecars; real Edge word-boundary timestamps and full installed Edge voice catalog when the Python package is installed; per-job engine and two-speaker voice overrides.
- Pexels, Pixabay and Wikimedia media discovery/download; recently used stock assets are avoided across videos and within a render when alternatives exist; scene-change clip extraction, optional transcript/LLM semantic ranking, synchronized silence removal and local OpenCV face-follow crop tracking (face mode disables silence cuts to keep tracking aligned).
- Studio video editing, ideas, learning notes, approvals, scheduling, assets, jobs and diagnostics.
- YouTube OAuth, resumable upload, captions, scheduled publishing, localized title/description metadata, analytics and independent cross-post adapters. Full translated video variants translate narration/dialogue and overlay text, synthesize localized voices, reuse source visuals, render separate linked records and support chunked long-form translation.
- Dark & Mature Themes are explicitly private-only and blocked from approval, scheduling, YouTube publishing and cross-posting.
- MCP stdio bridge with generation, draft, clip, plan, list, single/pending upload, translated-video, analytics, provider, voice, ideas and auth-status tools. Generation supports explicit upload, multi-language copies, offline demo, voice, caption, transition, sound-effect and emoji options.
- CLI commands for serve/studio, make, demo, draft, clip, plan, run, upload single/pending, translate, auth, stats, providers, voices, doctor, config, history, ideas, MCP and version. Make supports count, script JSON, URL/file input, translated copies, voice and visual controls; ideas supports add/remove/clear; clip supports face crop and min/max duration. Global env-file and verbose options are available.
- No GitHub Actions workflows added. Python `main` remains untouched.

## Remaining Python parity gaps

These are the specific items not represented as full parity:

- Exact pixel-for-pixel Pillow overlay parity: Rust now downloads/caches Twemoji PNG sprites and overlays them in FFmpeg; chat-format scripts render a timed multi-message conversation with alternating bubbles, a typing indicator before incoming messages, and a rolling last-four-message window. Exact Pillow panel geometry and the per-message PNG pop-state animation are not yet pixel-identical.
- Non-Edge providers use provider timestamps where available; otherwise optional `whisper_timestamped` forced alignment runs only when `ALIGNMENT_MODEL_PATH` points to an existing local model file. Without that optional package/model, timings fall back to estimates. Kokoro/Coqui support depends on installed packages; model lifecycle/download management is intentionally not automated.
- Face-follow prefers MediaPipe's neural face detector when installed and falls back to OpenCV Haar; it tracks anonymous normalized centre points only. Face mode disables silence removal to preserve time alignment.
- Some less-used Python CLI/config overrides and deep provider-specific recovery/retry nuances are not yet ported. Full-screen and split-screen background-video rendering are implemented.
- Learned stage timings feed per-job ETA estimates, with cold-start fallback estimates. SEO autocomplete is available through SEO_KEYWORDS; deeper external source citation/verification and all Python recovery/retry nuances still need parity work.

## Recent parity additions

- Chat-format scripts now populate timed conversation messages; FFmpeg renders alternating incoming/outgoing bubbles, a typing indicator before incoming messages, and keeps the latest four messages visible.
- Twemoji sprites are downloaded from the pinned Twemoji 17.0.2 CDN release, validated as PNG, cached under the Rust cache directory, and composited as timed FFmpeg image overlays. If unavailable, the ordinary emoji text overlay remains the fallback.\n\n- Optional non-Edge word alignment using a locally installed `whisper_timestamped` package and an explicitly configured local model path; no model downloads are triggered.\n- Face tracking now prefers MediaPipe neural detection when installed, with Haar-cascade fallback.\n- Chat overlays now use a phone-screen composition with a contact header and message bubble instead of a generic rectangular label.\n- Caption font families are selected by language and cached on demand under `MEDIA_DIR/fonts`; FFmpeg/libass receives that font directory. Download failure degrades to installed system fonts.\n\n## Release gate

Do not make the Rust binary the default command, remove Python, or change the Python Studio until each remaining item is ported or explicitly accepted as out of scope, and local Rust tests, end-to-end tests, Android/Termux builds, and real provider/render/publishing smoke tests pass. Performance claims require same-device benchmarks. The current editing environment has no Rust toolchain, so no `cargo check`, `cargo test`, or runtime success is claimed.
