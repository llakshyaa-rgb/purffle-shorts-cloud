# Rust migration status

This branch is an isolated Rust implementation. The Python application on `main` remains intact and is still the complete reference implementation. The Rust branch has received additional parity work, but it must not replace Python until the remaining compatibility items are closed and the Rust build and end-to-end workflows are runtime-tested.

## Implemented in Rust

- Async Tokio/Axum Studio, persistent SQLite history, bounded jobs, cancellation and restart recovery.
- Provider adapters for OpenAI, Anthropic, Gemini, Cloudflare Workers AI, Groq, APInex, DeepSeek, Mistral, Together, xAI, Ollama, LM Studio and OpenAI-compatible APIs.
- Format-aware generation prompts, optional non-blocking Script Doctor, editable script persistence, visual direction and long-form chapter timestamps; coherent deterministic fantasy recipe library integrated into script and shot direction.
- Weighted topic discovery with niche fallback, topic files, Google Trends RSS, Wikipedia On This Day, Reddit TIL RSS, configured RSS feeds and YouTube search suggestions; deduplication is persisted.
- Topic, article URL and local text/Markdown/HTML document inputs; offline topic mode and explicit no-network offline demo-script generation.
- Auto visual routing: stock footage for standard scenes, Cloudflare image generation for complex/graphic scenes, and fallback between routes.
- FFmpeg video rendering, 120 effect presets (now selectively applied at subtle strength), 24 rotating transition types, music ducking, captions, procedural SFX, title/watermark/progress overlays and timed chat, Reddit-card, creator-panel, number-badge, emoji and callout primitives.
- Edge TTS, OpenAI TTS, ElevenLabs, system TTS and silent timing tracks; optional Kokoro/Coqui local runtimes through the installed Python environment; persistent content-addressed voice cache; real Edge word-boundary timestamps when the Python package is installed; full installed Edge voice catalog with a fallback list; dialogue and narration are preserved as separate speaker turns.
- Pexels, Pixabay and Wikimedia media discovery/download; scene-change clip extraction, optional transcript/LLM semantic ranking and synchronized silence removal.
- Studio video editing, ideas, learning notes, approvals, scheduling, assets, jobs and diagnostics.
- YouTube OAuth, resumable upload, captions, scheduled publishing, localized title/description metadata, analytics and independent cross-post adapters.
- Dark & Mature Themes are explicitly private-only and blocked from approval, scheduling, YouTube publishing and cross-posting.
- MCP stdio bridge with generation, draft, clip, plan, list, upload, analytics, provider, voice, ideas and auth-status tools.
- CLI commands for serve, make, draft, clip, plan, run, upload, auth, stats, providers, voices, doctor, config, history, ideas, MCP and version. Make/draft accept topic, URL or local document.
- No GitHub Actions workflows added. Python `main` remains untouched.

## Remaining Python parity gaps

These are still not claimed as complete:

- Full multi-language translated video variants (translated narration/dialogue, regenerated voices and separate video records); Rust currently localizes upload title/description only.
- Pixel-level parity for Python's Pillow/libass caption engine, chat-screen animations, Reddit cards, emoji sprite animation and creator panels; Rust currently provides FFmpeg text/box overlay primitives.
- Word-level forced alignment for Edge TTS when its Python package is installed (other TTS providers still use estimated timings); full Kokoro/Coqui lifecycle management and complete TTS cache pruning.
- Full face tracking and visual-semantic clip ranking from sampled frames; Rust face mode still falls back to center crop.
- Full fantasy/character asset library and canonical character collection/reuse controls.
- Offline demo generation and every Python CLI flag/import/MCP API surface.
- Complete learned stage timing, adaptive media reuse, all review/SEO/source enrichment, and every Python pipeline recovery path.

## Release gate

Do not make the Rust binary the default command, remove Python, or change the Python Studio until each remaining item is ported or explicitly accepted as out of scope, and local Rust tests, end-to-end tests, Android/Termux builds, and real provider/render/publishing smoke tests pass. Performance claims require same-device benchmarks. The current editing environment has no Rust toolchain, so no `cargo check`, `cargo test`, or runtime success is claimed.
