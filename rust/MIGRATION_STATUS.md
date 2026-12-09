# Rust migration status

This branch is an isolated rewrite. The Python implementation remains the compatibility reference and must not be deleted or bypassed until parity tests pass.

## Implemented Rust foundations
- Runtime, CLI bootstrap, environment configuration and HTTP health service.
- Shared async HTTP client with connection pooling.
- Bounded async job concurrency and external process lifecycle adapter.
- Atomic content-addressed cache.
- FLUX image model selection for Schnell, Klein 4B and Dev.
- Narration tokenization, estimated timing, scene boundaries, shot splitting, caption chunks and SRT.
- Forward-compatible JSON story model and validation.
- SQLite history schema, idea queue, topic/media de-duplication.
- Conservative Made-for-Kids classification.
- SEO phrase hygiene helpers.
- 116 selectable effects (29 looks × 4 strengths).
- Best-effort webhook notifications.

## Parity still required before switching the application
- Full settings surface and all historical aliases, with identical defaults and validation.
- Every script style/format, schema, Script Doctor rubric, rewrites, translation and metadata localization.
- Complete LLM provider registry, task routing, provider cooldowns, retries, fallback chains and vision.
- All TTS engines, voices, multi-speaker synthesis, word alignment, voice cache and transcription.
- Every visual provider, relevance scoring, duplicate prevention, AI image generation, local media and asset library.
- Creative Director prompts, all shot/character/continuity rules, fantasy recipe library and learning feedback.
- Complete FFmpeg graph/rendering pipeline, all 100+ editing effects, overlays, music, SFX, covers, output formats and Android-safe encoding.
- Topic sources (niche, trends, Wikipedia, Reddit, file, RSS, YouTube search), planner and learning.
- Clip URL download, transcription, clip selection, face/blur crop, jump cuts and clip rendering.
- YouTube OAuth, resumable upload, scheduling, playlists, captions, analytics and quota management.
- Cross-posting adapters and per-platform retry/result metadata.
- Full Studio HTTP API, session/CSRF protections, live job logs, library browsing, editing, queue, recovery and every UI action.
- MCP stdio protocol and all registered tools.
- CLI command/flag compatibility and all existing tests.

## Release gate
Do not make the Rust binary the default command, remove Python, or change the existing Studio UI until feature-parity tests, end-to-end tests, Android/Termux builds, and real provider/render smoke tests all pass. Performance claims require benchmarks against the current Python version on the same device and workload.
