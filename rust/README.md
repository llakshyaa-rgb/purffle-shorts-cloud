# Purffle Rust Engine

This crate is the start of the Rust backend migration. It is deliberately isolated under `rust/` so the existing Python production app and Studio remain intact while Rust modules are ported and tested.

## Current foundation

- Tokio async runtime and bounded job fan-out.
- Shared pooled HTTP client for model providers.
- Atomic SHA-256 content cache.
- Async external-process adapter for FFmpeg and other installed tools.
- Cloudflare FLUX visual-complexity router (Schnell / Klein 4B / Dev).
- Small Axum health service and runtime configuration diagnostics.

## Build

```sh
cd rust
cargo test
cargo build --release
./target/release/purffle-engine doctor
./target/release/purffle-engine serve
```

## Migration contract

The existing Python implementation remains the compatibility reference until each subsystem has a Rust implementation with matching behavior and tests. Do not remove a Python subsystem just because a Rust module exists. Port and verify configuration, script/schema handling, scene planning/timing, media discovery, provider adapters, render orchestration, publishing, Studio API routes, and MCP tools before switching the default entrypoint.

The browser Studio assets stay as HTML/CSS/JavaScript. FFmpeg and external model/TTS providers stay external processes/services; Rust owns efficient orchestration, buffering, scheduling, caching, and I/O around them.

Release builds use thin LTO, one codegen unit, and stripping. Runtime worker and connection limits are configurable to avoid unbounded memory growth on phones.
