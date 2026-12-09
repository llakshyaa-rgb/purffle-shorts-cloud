# Purffle Rust Engine

The Rust rewrite lives in this directory on the isolated `rust-rewrite` branch. The production Python application on `main` is untouched and remains the compatibility reference while the rewrite is completed.

## Current Rust subsystems

- Async runtime, bounded jobs, shared HTTP client and external process adapter.
- Runtime settings snapshot with production defaults and legacy environment aliases.
- LLM provider registry/resolution, including native Anthropic Messages requests.
- SQLite history, queue, approvals, analytics fields and de-duplication.
- Story validation, narration timing, scene/shot timing and SRT captions.
- Cloudflare FLUX model routing, content cache, effects presets and notifications.

This is not yet feature-complete. See [MIGRATION_STATUS.md](MIGRATION_STATUS.md) for the explicit parity checklist. Do not switch your installed Purffle app to this engine yet.

## Build and test locally (Termux or desktop)

Install Rust and the native build prerequisites for your platform, then run:

```sh
cd rust
cargo fmt --check
cargo check
cargo test
cargo build --release
./target/release/purffle-engine doctor
./target/release/purffle-engine serve
```

No GitHub Actions workflows are used by this branch. Build and test results must come from a real local toolchain; no remote CI result is implied.

## Compatibility contract

The Rust engine must preserve the existing CLI, Studio, MCP tools, settings, provider behaviour, content generation, editing, rendering, publishing and history features. FFmpeg and external model/TTS providers remain external executables/services; Rust owns orchestration, buffering, scheduling, caching and I/O around them. Browser Studio assets can remain HTML/CSS/JavaScript while the backend is ported.

Release builds use thin LTO, one codegen unit and stripping. Runtime worker and connection limits are configurable to avoid unbounded memory growth on phones.
