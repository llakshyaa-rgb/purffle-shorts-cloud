# Rust migration status

This branch is an isolated Rust implementation. The Python application on `main` remains intact and is still the complete reference implementation; this branch must not be treated as full feature parity or replace Python until the remaining compatibility items are closed and runtime-tested.

## Implemented in Rust

- Async Tokio/Axum Studio, persistent SQLite history, bounded jobs, cancellation and restart recovery.
- Provider adapters for OpenAI, Anthropic, Gemini, Cloudflare Workers AI, Groq, APInex, DeepSeek, Mistral, Together, xAI, Ollama, LM Studio and OpenAI-compatible APIs.
- Format-aware generation prompts, optional non-blocking Script Doctor, editable script persistence and visual direction.
- Auto visual routing: stock footage for standard scenes, Cloudflare image generation for complex/graphic scenes, and fallback between routes.
- FFmpeg video rendering, effects, transitions, music, captions, procedural SFX and timed callouts.
- Edge TTS, OpenAI TTS, ElevenLabs, system TTS and silent timing tracks; dialogue speaker turns use separate voice synthesis.
- Pexels, Pixabay and Wikimedia media discovery/download; scene-change clip extraction, optional transcript/LLM semantic ranking and synchronized silence removal.
- Studio video editing, ideas, learning notes, approvals, scheduling, assets, jobs and diagnostics.
- YouTube OAuth, resumable upload, captions, scheduled publishing, analytics and independent cross-post adapters.
- MCP stdio bridge with make, draft, clip, plan, list and upload tools.
- CLI commands for serve, make, draft, clip, plan, run, upload, auth, stats, providers, voices, doctor, config, history, ideas, MCP and version.
- No GitHub Actions workflows added. Python `main` remains untouched.

## Remaining Python parity gaps

These are not claimed as implemented:

- Full Python topic-source system: Google Trends, YouTube search suggestions, Reddit, Wikipedia On This Day, RSS feeds, topic files and source weighting.
- Full multi-language translation/variant pipeline and localized metadata.
- Complete chat-message, Reddit post-card, emoji-pop, creator-panel and other specialized overlay renderers.
- Accurate word-level forced alignment, voice cache, full Edge voice catalog and Kokoro/Coqui local TTS adapters.
- Full face tracking and visual-semantic clip ranking from sampled frames; Rust face mode still falls back to center crop.
- Full fantasy/character asset library and canonical character collection/reuse controls.
- Offline demo generation, complete Python CLI flags and all Python import/MCP API surfaces.
- Complete Python pipeline features such as learned stage timing, adaptive media reuse, all review/SEO/source enrichment and every rendering recovery path.

## Release gate

Do not make the Rust binary the default command, remove Python, or change the Python Studio until each remaining item is ported or explicitly accepted as out of scope, and local Rust tests, end-to-end tests, Android/Termux builds, and real provider/render/publishing smoke tests pass. Performance claims require same-device benchmarks. This development environment has no Rust toolchain, so no `cargo check`, `cargo test`, or runtime success is claimed.
