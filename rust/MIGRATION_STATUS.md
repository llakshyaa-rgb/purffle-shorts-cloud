# Rust migration status

This branch is an isolated Rust rewrite. The Python implementation on `main` remains the source of truth and must not be deleted, bypassed, or replaced until parity is demonstrated subsystem by subsystem.

## Ported so far

- Tokio runtime, bounded async job concurrency, pooled HTTP client, health endpoint and external-process lifecycle adapter.
- Atomic SHA-256 content cache.
- Cloudflare FLUX image-model complexity routing (Schnell, Klein 4B and Dev).
- Narration tokenization, estimated timing, scene boundaries, shot splitting, caption chunks and SRT generation.
- JSON story model and validation.
- Environment-backed settings snapshot covering the production settings surface, defaults, legacy aliases, aspect presets, provider and platform validation, and secret-safe public settings.
- LLM provider registry for OpenAI, Anthropic, Gemini, Cloudflare Workers AI (Gemma/GLM/GPT-OSS/Llama), Groq, APInex, DeepSeek, Mistral, Together, xAI, Ollama, LM Studio and custom OpenAI-compatible endpoints; automatic provider ordering and native Anthropic Messages API request support.
- SQLite video history and schema upgrades, approval state, publish scheduling fields, upload queue queries, channel statistics/retention fields, idea queue operations, media/topic de-duplication and persistent metadata.
- Conservative Made-for-Kids classification, SEO phrase hygiene, 120 effect presets and best-effort webhook notifications.

## Still required for actual feature parity

- Full LLM execution parity: task-specific provider routing, provider cooldowns, retries, fallback chains, structured/schema output, vision, token/usage accounting and all provider-specific request quirks.
- Every script style and output schema, Script Doctor rubric/rewrite/verification loops, translation, localization and metadata generation.
- All TTS engines, voice discovery/rotation, dialogue and multi-speaker synthesis, alignment, voice cache and transcription.
- Every visual provider, relevance and duplicate scoring, Cloudflare image generation integration, local media, visual library and asset library.
- Creative Director prompts, all shot/character/continuity rules, fantasy recipe library and feedback/learning loops.
- Complete FFmpeg graph and render pipeline, every production effect, overlays, music, SFX, covers, output formats, long-form chapters and Android-safe encoding.
- Topic sources (niche, search, trends, Wikipedia, Reddit, file, RSS and YouTube), planner and analytics-driven learning.
- Clip URL download, transcription, candidate scoring, clip selection, face/blur crop, jump cuts, zoom and clip rendering.
- YouTube OAuth/token migration, resumable uploads, retry/quota handling, scheduling, playlists, caption uploads, analytics and localization.
- Cross-posting adapters and per-platform retry/result metadata.
- Full Studio HTTP API, sessions/CSRF protections, live job logs, library browsing, editing, queue, recovery and every UI action.
- MCP stdio protocol and all registered tools.
- Full CLI command and flag compatibility, import/export compatibility and the existing Python test suite ported as Rust parity tests.

## Release gate

Do not make the Rust binary the default command, remove Python, or change the existing Studio UI until the full feature matrix is implemented and checked with local Rust tests, end-to-end tests, Android/Termux builds, and real provider/render smoke tests. No GitHub Actions workflows are used on this branch. Performance claims require benchmarks against the current Python version on the same device and workload.
