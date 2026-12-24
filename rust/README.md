# Purffle Rust engine

The Rust Studio runs as a separate engine and does not replace the Python app on main.


## Session 6 integration checks

- The Studio HTML shell, static assets, health endpoint and OAuth callback remain reachable before the browser can attach its API token. All API, output-file and asset routes remain token-protected when `STUDIO_TOKEN` is configured.
- Public configuration serialization redacts secret-like setting names generically, including provider-specific secrets added in future configuration versions.
- Unit tests cover both security boundaries.

Run `cargo test` and `cargo clippy --all-targets --all-features -- -D warnings` from `rust/` before a release build. Android/Termux and provider smoke tests remain release gates; they are not represented as passed here.


CLI examples (Studio must be running; set `PURFFLE_ENGINE_URL` and, when configured, `PURFFLE_ENGINE_TOKEN`):

```sh
purffle-engine studio --port 8765
purffle-engine make --topic "Why do cats purr?" --count 2 --also-lang es,hi
purffle-engine make --script /path/to/script.json --tts edge --voice en-US-AriaNeural --voice-b en-US-GuyNeural
purffle-engine demo --topic "How curiosity works"
purffle-engine translate 12 --language es
purffle-engine make --url "https://example.com/article"
purffle-engine make --from-file /path/to/notes.md
purffle-engine draft --topic "How sleep works"
purffle-engine clip /path/to/podcast.mp4 --count 4 --prompt "the most useful tips"
purffle-engine plan --count 10 --niche science
purffle-engine upload --id 12
purffle-engine upload --pending
purffle-engine ideas --add "Why do octopuses change colour" --style facts
purffle-engine ideas --remove 7
purffle-engine ideas --clear
purffle-engine stats
purffle-engine auth
purffle-engine providers
purffle-engine voices --lang hi
purffle-engine run --count 3
```

`run` repeatedly consumes queued ideas, falling back to configured niches when the queue is empty. It uploads each finished video only when `UPLOAD=true` is set. `run --once` performs one cycle.


### Additional parity features

- Auto Creator topic discovery uses `TOPIC_SOURCES` weights and supports niche, `topics.txt`, Google Trends, Wikipedia On This Day, Reddit TIL, RSS feeds and YouTube search suggestions. Failed/empty sources fall back to a fresh niche.
- `make --url URL` and `make --from-file PATH` can create a video from an article or local document; the same inputs are accepted by `draft`.
- `LOCALIZE_METADATA=fr,es,...` optionally generates localized YouTube title/description metadata. Full translated video variants are available from the Studio video drawer, translate ID --language es, or make --also-lang es,hi. They translate narration, dialogue and overlay copy, regenerate voice, reuse the source visual manifest, and create separate linked video records. Long scripts are translated in scene batches.
- `VOICE_CACHE=true` enables a persistent text/voice/model keyed narration cache. Edge TTS uses exact word-boundary events when the `edge-tts` Python package is installed, and `/api/voices` exposes its full installed catalog; otherwise it falls back to CLI synthesis and estimated timings. Kokoro and Coqui can use their Python packages if installed; Rust does not download model weights. Per-job TTS engine, voice A and voice B can be overridden.
- `OFFLINE=true` enables a no-network, clearly labelled structural demo script. It intentionally contains placeholder narration, makes no researched factual claims, and is private-only / not publishing-eligible.
- Dark & Mature Themes videos are private-only. They cannot be approved, scheduled, uploaded or cross-posted.
- Sparse optional script `overlays` can request timed callout, chat, Reddit, creator-panel, number-badge and emoji treatments. Captions use word-timed karaoke ASS with configurable style/position and an SRT sidecar. Panels are FFmpeg primitives, not pixel-identical replicas of every Python Pillow animation.
- Fantasy generation now receives a deterministic per-topic film recipe (look, world, lighting, creature treatment, story engine and shot grammar) with strict cast/wardrobe/asset continuity rules.

## MCP server (Claude Desktop, Claude Code, Cursor)

Launch the stdio bridge directly. It starts a local Studio service automatically if the configured loopback endpoint is not already healthy; remote Studio endpoints must be running separately.

MCP client configuration (adjust the binary path and set the token in the client environment if Studio uses `STUDIO_TOKEN`):

```json
{
  "mcpServers": {
    "purffle-shorts": {
      "command": "/absolute/path/to/purffle-engine",
      "args": ["mcp", "--url", "http://127.0.0.1:8765"],
      "env": {"PURFFLE_ENGINE_TOKEN": "your-local-studio-token"}
    }
  }
}
```

The MCP bridge exposes `make_short`, `draft_script`, `clip_video`, `plan_ideas`, `list_videos` and `upload_video`. The bridge uses the Studio API and polls long-running generation jobs. For a local endpoint, Studio is managed by the MCP process; publishing is a separate tool and is never triggered by `make_short`.

## Rust CLI

Run commands from the repository's `rust/` directory (or the directory containing the compiled binary):

```sh
cargo run --release -- version
cargo run --release -- doctor
cargo run --release -- doctor --json
cargo run --release -- config
cargo run --release -- history --limit 20
cargo run --release -- ideas --status pending
cargo run --release -- serve --host 127.0.0.1 --port 8765
```

The CLI reads the same environment and `.env` settings as Studio. `config` and `doctor` never print API keys or OAuth tokens. `history` and `ideas` use the same SQLite database as Studio (`DATA_DIR/history.db`, default `.purffle_assets/history.db`). The CLI is additive: the existing Python `purffle-shorts` entry point and `main` branch remain unchanged.


The Rust CLI includes the main operational commands (make, demo, draft, clip, plan, run, upload, translate, auth, stats, providers and voices) in addition to the local diagnostics/history commands. Commands that perform generation or publishing connect to the configured Studio service and automatically start a local one when the loopback endpoint is not already healthy; they reuse the same engine database and OAuth token store.

## YouTube connection

1. In Google Cloud, enable YouTube Data API v3 and YouTube Analytics API.
2. Create an OAuth client of type Desktop app and save its JSON beside the directory from which you start the Rust engine as credentials.json (or set GOOGLE_CLIENT_SECRETS_FILE).
3. Start the engine and open Studio. In Channel, choose Connect YouTube and finish Google's sign-in in the new tab. Keep the engine running while Google redirects to http://127.0.0.1:8765/oauth/youtube/callback.
4. The refresh token is stored in token.json with owner-only permissions on Unix. .gitignore already excludes both OAuth files; never commit or share them.

The OAuth flow requests upload, channel-read, Analytics-read, and caption-management scopes. Reconnect from Studio after enabling a new Google API or changing requested permissions. YT_TOKEN_FILE and GOOGLE_CLIENT_SECRETS_FILE can point to alternate paths.

Publishing uses the configured PUBLISH_TO, YT_PRIVACY, MADE_FOR_KIDS, SYNTHETIC_MEDIA, PLAYLIST_ID, UPLOAD_CAPTIONS, and YT_DAILY_LIMIT settings. Scheduled YouTube videos are uploaded as private with publishAt; YouTube schedules must be at least 15 minutes ahead. A scheduled video is automatically submitted after it is approved in Studio.

## Other networks

- Instagram direct: set PUBLISH_TO=youtube,instagram, INSTAGRAM_USER_ID, and INSTAGRAM_ACCESS_TOKEN from a Meta app with the required Instagram publishing permission. Direct Instagram publishing is immediate; the direct API cannot honor a future scheduled time.
- Upload-Post relay: set UPLOAD_POST_API_KEY and UPLOAD_POST_USER, then include the networks you connected in PUBLISH_TO, for example youtube,tiktok,instagram,facebook,threads,x,linkedin,bluesky,pinterest. The relay reports each network independently. Its plan and connected-profile limits still apply.

A failure on one destination does not undo a successful post on another. Results are stored in each video's metadata.crosspost record. Retry a failed upload job or submit the video again to retry unfinished cross-post destinations; YouTube is not uploaded twice when its video ID is already saved.

## Clipper intelligence

The clipper always has scene-change-assisted sampling and synchronized long-silence removal (video and audio are trimmed together). It can also use transcript-aware semantic ranking when either:
- An SRT file with the same basename as the source video exists, or
- whisper-cli is installed and a model file is available through WHISPER_MODEL_PATH, WHISPER_MODEL, or the supported models/ paths.

Semantic ranking also needs the configured LLM provider. If any optional piece is unavailable, the clipper falls back to scene-change-assisted sampling rather than failing the job. Face-follow framing uses native Rust skin-region connected-component heuristics over FFmpeg RGB samples. It tracks anonymous centre points only and falls back to a centre crop when no plausible region is detected. Silence removal is disabled in face mode so the face timeline stays aligned.

## Renderer additions

The renderer can mix a procedural sound-design track (hook hit, sparse transition whooshes, pops and accent sounds) beneath narration and music. The generated WAV is local to the video job; no sound-effect downloads or extra API calls are required. Optional timed callout overlays are available through the render request fields overlay_text, overlay_start, overlay_duration, and overlay_position.

## Runtime requirements

Install a Rust toolchain compatible with the rust-version in Cargo.toml, FFmpeg with libx264 and AAC support, and (for source-video URL clipping) yt-dlp. The Rust engine has not been compiled or run in this development environment because the Rust toolchain is unavailable here; the code changes are committed on rust-rewrite, not main.


## Native Rust Kokoro ONNX inference

The Rust build enables the optional `native-kokoro` feature by default. It uses the Android-cross-compilable `kokoro-en` ONNX runtime, keeps the loaded model in a shared lazy cache, and writes native 24 kHz speech without launching Python.

Place an ONNX model and voice pack directory here by default:

- `[cache_dir]/models/kokoro/model_quantized.onnx`
- `[cache_dir]/models/kokoro/voices/` (containing the selected `<voice>.bin` files)

Or set `KOKORO_MODEL_PATH` and `KOKORO_VOICES_DIR` to custom paths. Native ONNX model weights are never downloaded by the Rust engine. If the model and voices are not present, the engine tries `KOKORO_TTS_URL`, then retains the Python worker as a compatibility fallback. The selected voice and configured `TTS_RATE` are passed to native inference.

Build without the native ONNX dependency only when needed with `cargo build --no-default-features`; this disables in-process Kokoro and leaves the HTTP/Python compatibility paths.

## Local Kokoro / Coqui inference endpoints

The Rust engine can call an already-running local model server directly, without starting a Python subprocess. Configure one of these optional URLs:

- `KOKORO_TTS_URL`: a Kokoro-FastAPI-compatible `POST /v1/audio/speech` endpoint accepting OpenAI-style JSON (`model`, `input`, `voice`, `response_format=wav`, `speed`) and returning WAV audio bytes.
- `COQUI_TTS_URL`: a Coqui-compatible `POST` endpoint accepting `text`, `language`, and the configured `TTS_MODEL`, and returning WAV audio bytes. As in the Python reference adapter, the model's default speaker is used.

When the endpoint variable is set, synthesis uses the Rust HTTP client and FFmpeg encoder. When it is absent, the existing resident Python worker remains the compatibility fallback; this is not a claim that Kokoro or Coqui model inference itself has been ported to Rust.
