# Rust migration status

This branch is an isolated Rust rewrite. The Python implementation on `main` remains the source of truth and must not be deleted, bypassed, or replaced until parity is demonstrated subsystem by subsystem.

## Rust implementation available

- Async Tokio/Axum engine, bounded job concurrency, persistent SQLite history and restart recovery.
- Environment-backed configuration with legacy aliases, secret-safe configuration output and Cloudflare image routing.
- LLM provider registry for OpenAI, Anthropic, Gemini, Cloudflare Workers AI, Groq, APInex, DeepSeek, Mistral, Together, xAI, Ollama, LM Studio and OpenAI-compatible endpoints.
- Script generation, narration, timing, scene planning, visual routing, FFmpeg rendering, effects, transitions, captions, music and procedural SFX.
- Studio editing, jobs, ideas, asset browsing, learning notes, approvals, scheduling and clipper workflow.
- YouTube OAuth, resumable upload, scheduled publishing, captions, analytics and cross-post adapters.
- Clipper scene-based extraction, optional transcript-aware semantic ranking and synchronized silence removal.
- CLI commands: `serve`, `doctor`, `config`, `history`, `ideas`, and `version`.
- Runtime diagnostics for FFmpeg, FFprobe, yt-dlp, Whisper CLI, LLM configuration, history storage and Cloudflare credentials.
- No GitHub Actions workflows are used. The Python app and its existing entry point on `main` remain untouched.

## Known compatibility boundaries

The Rust CLI is intentionally additive and does not replace the Python `purffle-shorts` command. Python-only import APIs and MCP stdio tools are not exposed by the Rust binary. Some optional Python integrations and provider-specific behavior may still differ. Face-follow clip framing remains a center-crop fallback; transcript ranking requires an SRT or local Whisper CLI/model plus a configured LLM. Cross-post networks depend on their own provider credentials and account/plan access.

## Release gate

Do not make the Rust binary the default command, remove Python, or change the existing Python Studio until the full feature matrix is implemented and checked with local Rust tests, end-to-end tests, Android/Termux builds, and real provider/render smoke tests. Performance claims require benchmarks against the current Python version on the same device and workload. This environment does not have a Rust toolchain, so a cargo build/test result is not claimed.
