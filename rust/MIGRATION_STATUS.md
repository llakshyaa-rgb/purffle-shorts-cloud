# Rust migration status

This branch is an isolated Rust implementation. The Python application on `main` remains intact and is still the complete reference implementation. The Rust branch has received additional parity work, but it must not replace Python until the remaining compatibility items are closed and the Rust build and end-to-end workflows are runtime-tested.

## Implemented in Rust

- Async Tokio/Axum Studio, persistent SQLite history, bounded jobs, cancellation and restart recovery.
- Provider adapters for OpenAI, Anthropic, Gemini, Cloudflare Workers AI, Groq, APInex, DeepSeek, Mistral, Together, xAI, Ollama, LM Studio and OpenAI-compatible APIs.
- Format-aware generation prompts, optional non-blocking Script Doctor, editable script persistence, visual direction and long-form chapter timestamps; coherent deterministic fantasy recipe library integrated into script and shot direction. Rust now accepts Python image_prompt/string-scene inputs, fills missing visual prompts and durations, removes blank scenes, merges excess same-speaker scenes, and normalizes tags/hashtags. Advisory script lint checks and weighted rubric scoring are included; the full Python style-specific normalization/cast, review/rewrite/payoff/runtime-fitting pipeline remains incomplete.
- Weighted topic discovery with niche fallback, topic files, Google Trends RSS, Wikipedia On This Day, Reddit TIL RSS, configured RSS feeds and YouTube search suggestions; deduplication is persisted.
- Topic, article URL and local text/Markdown/HTML document inputs; article extraction now prefers OpenGraph metadata and editorial content blocks, decodes HTML fragments, and Reddit post URLs use their public Atom feed with explicit rate-limit handling. Offline topic mode and a complete no-network demo render with procedural PPM visuals and silent narration (demo records are private-only).
- Auto visual routing: stock footage for standard scenes, Cloudflare image generation for complex/graphic scenes, fallback between routes, and persistent native Rust SVG-to-PNG illustration/diagram assets through resvg/tiny-skia. Canonical reusable character artwork is exposed in the Studio gallery.
- FFmpeg video rendering, 120 effect presets, 24 rotating transitions, music ducking, word-timed Pillow PNG-state captions with ASS fallback, speaker colouring and configurable styles, downloadable SRT sidecars, full ten-effect procedural SFX palette with hook/scene/chat event timing, title/watermark/progress overlays and timed chat, Reddit-card, creator-panel, number-badge, emoji and callout panels with configurable placement and per-panel fade, slide and pop/bounce entrance animation; full-screen and split-screen looping background-video layouts.
- Edge TTS, OpenAI TTS, ElevenLabs, system TTS and silent timing tracks; optional Kokoro/Coqui local runtimes; persistent content-addressed voice cache capped at 500 audio entries with paired alignment sidecars; real Edge word-boundary timestamps and full installed Edge voice catalog when the Python package is installed; per-job engine and two-speaker voice overrides. Script narration now retries the alternate Edge voice and uses system/silent fallbacks in offline mode.
- Pexels, Pixabay and Wikimedia media discovery/download with persistent positive/negative TTL search caching, source priority, strict subject/shot relevance gates and source/rank/orientation/duration/resolution scoring; recently used stock assets are avoided across videos and within a render when alternatives exist. Scene-change and native pixel-ranking clip extraction, optional transcript/LLM semantic ranking, synchronized silence removal and local OpenCV face-follow crop tracking (face mode disables silence cuts to keep tracking aligned).
- Studio video editing, ideas, learning notes, approvals, scheduling, assets, jobs and diagnostics.
- YouTube OAuth, resumable upload, captions, scheduled publishing, localized title/description metadata, analytics and independent cross-post adapters. Full translated video variants translate narration/dialogue and overlay text, synthesize localized voices, reuse source visuals, render separate linked records and support chunked long-form translation.
- Dark & Mature Themes are explicitly private-only and blocked from approval, scheduling, YouTube publishing and cross-posting.
- MCP stdio bridge with generation, draft, clip, plan, list, single/pending upload, translated-video, analytics, provider, voice, ideas and auth-status tools. Generation supports explicit upload, multi-language copies, offline demo, voice, caption, transition, sound-effect and emoji options.
- CLI commands for serve/studio, make, demo, draft, clip, plan, run, upload single/pending, translate, auth, stats, providers, voices, doctor, config, history, ideas, MCP and version. Make supports count, script JSON, URL/file input, translated copies, voice and visual controls; ideas supports add/remove/clear; clip supports face crop and min/max duration. Global env-file and verbose options are available.
- No GitHub Actions workflows added. Python `main` remains untouched.

## Remaining Python parity gaps

These are the remaining differences identified by the source comparison; they are not claims that the Rust engine has been runtime-validated.

- Pillow caption rendering is now bridged to the original Python PillowCaptions per-word PNG-state renderer. It receives Rust word alignment and applies Python auto style/font selection, font fitting, emphasis, active-word sizing, pop-in, glow/box styling and speaker colour. ASS remains the fallback for complex scripts without Pillow RAQM or when the optional Python/Pillow runtime is unavailable. Standalone Rust-native captions and pixel comparison remain open.
- Pillow overlay parity is still partial. Rust calls original Pillow builders for chat timelines, Reddit cards, creator panels, badges, hooks, CTAs and watermarks when Python/Pillow is installed; this optional bridge is not a self-contained Rust implementation and needs pixel comparison.
- Non-Edge word alignment supports OpenAI Whisper word timestamps, faster-whisper on CPU or CUDA, and a configured local whisper_timestamped fallback. Audio is decoded to 16 kHz mono float samples through FFmpeg. Alignment refuses to download Whisper weights implicitly: a model must already exist in the configured cache or be supplied as a local path. Optional Python packages and model runtimes are still required.
- Clip selection now has native FFmpeg RGB storyboard analysis, non-overlapping visual-activity ranking, and optional local OpenCV face/eye, animation-texture and Tesseract OCR context signals. These signals influence clip candidate scores. This remains a heuristic rather than semantic vision; Python's multimodal vision storyboard selector, transcript sentence snapping, filler-aware retiming, piecewise zoom and complete candidate metadata pipeline remain open.
- Face framing uses OpenCV YuNet with a cached on-demand model, then MediaPipe, then Haar; samples are taken at roughly 0.5-second intervals, pixel-coordinate crop tracking is median-smoothed, and shot changes use a frame-relative threshold. The optional clip-context pass also records anonymous face/eye observations and OCR snippets. These paths remain dependent on Python/OpenCV availability and have not been compared frame-for-frame with Python's crop output.
- CLI parity is improved: make and run expose shared generation/publishing overrides; run supports batch size, dynamically applied worker count and delay, counts successful videos toward --count, and stops after three consecutive empty batches like Python. Make, run and plan accept repeatable `--niche` values and apply them as the topic pool, including when Auto Creator falls back to live topic discovery. Clip retains count, crop, prompt, jump-cut, zoom and duration controls, but Python's full transcript/vision/clip-idea orchestration is still not reproduced.
- Provider routing now has two-attempt transient retries, 90-second cooldowns, configured/automatic fallback routing, Cloudflare Gemma/GLM no-thinking parameters, and the dedicated Cloudflare GPT-OSS Responses endpoint. Remaining differences include Python's full schema-mode downgrade/compact recovery behaviour and some provider-specific request nuances.
- Cloudflare image calls now follow the actual model endpoint contracts: Schnell uses JSON prompt/steps only, while FLUX.2 Klein/Dev use multipart fields; dimensions are capped and aligned like the Python path.
- Image sources now include OpenAI Images and Pollinations in addition to Cloudflare FLUX and stock media. Selected source order, AI/mixed/local mode priorities and the OpenAI UI alias are wired into job creation.
- Studio `/api/options` now returns the complete option contract expected by the Rust UI, including language/style maps, aspects, caption styles, grades, transitions, provider readiness, TTS engines, visual sources and discovered backgrounds.
- Rust retains stage-timing ETA estimates and SEO autocomplete. Keyword discovery now uses locale/region parameters, multiple question-led seeds, stemming, subject overlap, deduplication and sensitive/off-topic filters. The full Python question-topic ranking and planner integration still need comparison.
- Rendering samples the full 120-preset subtle effect library while applying effects sparingly. Procedural SFX now includes the full ten-effect palette and event timing for hooks, scene changes and chat messages. Provider error bodies are preserved even when an endpoint returns non-JSON text, allowing HTTP 429/5xx failures to enter retry/cooldown/fallback handling. Python's writer prompt asks models not to invent factual claims, statistics or citations; Python main does not provide a separate external fact-check/citation-verification service, so that is not an omitted Python feature.

## Recent parity additions

- Chat overlays retain per-message speaker identity and scene-aligned timing. The Rust renderer now calls the reference Pillow ChatScreen to produce its exact phone panel, rounded bubbles, font metrics, overflow scrolling, typing indicator and per-message PNG pop-in timeline when Pillow is available; the FFmpeg-native renderer remains a graceful fallback.
- Twemoji sprites are fetched from the pinned 17.0.2 release, PNG-validated, cached and composited as timed FFmpeg overlays.
- Non-Edge word alignment supports OpenAI Whisper word timestamps, faster-whisper on CPU/CUDA with FFmpeg-decoded PCM, and a configured local whisper_timestamped fallback; models use the Rust cache directory.
- Kokoro and Coqui runtimes place their Hugging Face, Torch and Coqui model caches under the Rust engine model directory.
- Face tracking prefers cached OpenCV YuNet, then MediaPipe, then Haar, with half-second sampling, median smoothing, frame-relative shot thresholds, corrected pixel-space crop coordinates and a real Python executable fallback.
- Provider routing includes transient retries, 90-second cooldowns, automatic/configured fallback, Cloudflare GPT-OSS Responses support, and disabled thinking parameters for Gemma/GLM.
- CLI supports make no-upload and clip-edit overrides, run batch/worker/delay controls, and repeatable niche pools for make, run and plan.
- Script response parsing extracts JSON from surrounding prose and repairs trailing commas.
- Caption font families are selected by language and cached on demand; FFmpeg/libass receives the font directory with a system-font fallback.

## Release gate

Do not make the Rust binary the default command, remove Python, or change the Python Studio until each remaining item is ported or explicitly accepted as out of scope, and local Rust tests, end-to-end tests, Android/Termux builds, and real provider/render/publishing smoke tests pass. Performance claims require same-device benchmarks. The current editing environment has no Rust toolchain, so no `cargo check`, `cargo test`, or runtime success is claimed.

- Reddit post cards, creator information panels, list-number badges, hook cards, CTA cards and watermark assets now use the original Pillow asset builders through `rust/scripts/build_overlays.py`; Rust composites those assets with timed fades and reference entrance motion. Chat uses the original Pillow PNG-state timeline builder. This helper is optional and falls back to built-in FFmpeg overlays when Pillow or the Python package is unavailable.
- Local TTS defaults now match Python's language-specific Edge voices, automatic second-speaker voices, Kokoro language/voice defaults and Coqui default model behaviour. Non-English Coqui no longer silently switches to a different XTTS model than Python.


## Latest source-audit implementation batch

- Added `rust/src/learning.rs` and wired it into Studio: score/view and score/retention Spearman calibration, median views by style/topic/publish hour, higher/lower performer examples with saved script hook/ending evidence, manual notes and a persisted prompt-note snapshot.
- Improved SEO autocomplete and topic discovery with subject-aware phrase filtering and diversified question-led searches.
- Added native RGB pixel storyboard analysis and non-overlapping visual-activity ranking to the clipper fallback path.
- Ported all ten procedural SFX sounds and the hook/scene/chat event planner.
- Corrected Cloudflare image API request formats for FLUX.1 Schnell and FLUX.2 Klein/Dev.
- See `rust/PARITY_AUDIT.md` for the wider module-by-module gaps found by comparing Python and Rust source surfaces.

- Script Doctor receives automatic lint findings, uses the six-dimension rubric, independently grades drafts and rewrites, checks candidate spoken length, supports configurable multi-round review and performs a dedicated payoff check for story/Reddit/chat formats. Generated scripts also receive measured-TTS runtime correction before rendering, preserving scene count so the selected visual storyboard remains aligned. Score-only mode does not rewrite.

- Script data normalization now has a focused Rust compatibility layer for common Python-produced JSON shapes and missing visual fields; see `rust/PARITY_AUDIT.md` for the remaining format-specific cases.

- Media provider fallback and Studio options work is recorded in `rust/PARITY_AUDIT.md`; exact Python visual relevance/reuse and provider-specific edit/reference-image behaviour remain open.


## Additional source-comparison implementation

- Auto Creator now follows Python's weighted style pool and source-specific news/story selection, avoiding the two most recent formats when alternatives exist.
- Native clip ranking now includes optional local face/eye, animation-texture and OCR evidence; Python-equivalent context metrics are attached to clip metadata.
- Stock media uses a persistent positive/negative search cache and stricter shot-specific relevance scoring to reject incidental keyword matches.
- Creator learning now includes saved visual search queries and image prompts alongside hooks, endings, style/topic/hour medians and score calibration.
- Chat video sound design places a pop at each message beat rather than using scene-transition effects.
- The expanded module-by-module source comparison and remaining parity gaps are maintained in `rust/PARITY_AUDIT.md`.

- Cross-posting now removes #shorts case-insensitively, enforces per-network caption limits by Unicode character count, forwards Instagram cover offsets, converts scheduled relay timestamps to UTC, mirrors Python's immediate-post behaviour for direct Instagram Reels when a schedule is supplied, and preserves per-network relay failure outcomes with clearer HTTP hints.

- MCP now exposes the wider Studio API, including video detail/delete/approval/scheduling, job cancellation, reusable asset listing, idea management, saved learning notes, growth/diagnostics/effects, media search/download, TTS synthesis and direct visual planning. Its generation tool schema now exposes the expanded caption and visual-provider controls.

- The configured `END_CTA` now renders as a timed Pillow CTA card in the final beat, with chat-specific vertical placement matching Python's hook/CTA layout.

- Cross-post uploads now stream Instagram and Upload-Post video bytes from disk rather than buffering the full render, and the cross-post metadata path handles Unicode caption limits, Instagram cover offsets, UTC schedule normalization and relay terminal failures.
- Learning and analytics now query the full history table for calibration and growth reports instead of limiting the dataset to 1,000 recent videos.


## Additional runtime and media parity work

- Measured TTS duration correction now runs before the Rust render stage for generated scripts, preserving scene count and reusing the selected per-video LLM provider/model. Failed or worse replacements retain the original usable script/audio.
- Rendered scene durations now follow the final measured narration plus a reserved closing/CTA beat, preventing the old target-duration scene clock from leaving an unnecessarily long silent tail.
- Script Doctor has the dedicated story-payoff pass and configurable multi-round rewrite flow.
- Native clip scoring and media query stemming were aligned more closely with Python's reference implementation.
- Remaining known gaps and the release gate are tracked in PARITY_AUDIT.md; no build/runtime certification is claimed.


- `run` now forwards the remaining shared rendering overrides (Ken Burns, progress bar, hook, watermark, audio volumes and CRF), and its finite count follows Python's successful-video semantics with a three-empty-batch safety stop.
- Article URLs now use structured editorial extraction and Reddit post links use the public Atom feed; source-only tests cover metadata, article blocks and Reddit parsing.

- Clip overlay generation no longer shells out to Python/Pillow: Rust writes timed ASS captions plus hook/CTA overlays for FFmpeg/libass. The helper script has been removed.

- Narrator mascot pose overlays now render their distinct pose expressions in the Rust FFmpeg graph instead of the placeholder kind label.

- Edge neural speech synthesis now uses a native Rust websocket adapter rather than invoking Python `edge_tts`; streamed audio and word-boundary metadata are parsed in Rust.

- Native whisper.cpp word-timestamp alignment is now attempted when a local GGML model and `whisper-cli` are available; faster-whisper remains a fallback for existing cached model installations.

- Native Rust follow-through: clip covers use FFmpeg thumbnail selection; visual preview and reusable character assets use Rust SVG generation; timeline captions use Rust ASS; the Python/Pillow overlay builder and character-artwork bridge are no longer invoked; Edge voice listing is now a curated Rust catalogue.
- Kokoro/Coqui can use direct Rust HTTP adapters to configured local inference endpoints; their Python model worker remains the compatibility fallback. faster-whisper is no longer spawned by the Rust transcription path; native whisper.cpp is attempted first. These have not been represented as complete native model ports.

- System Doctor and TTS status now treat Edge synthesis/voice listing as native Rust and no longer require Python `edge_tts`.

- Ported newer `main` changes: distinct shot-level visual composition prompts, separate 4K export quality selector, persistent Auto Creator publishing visibility, unified asynchronous analytics/creator-report refresh, and clip selector fix. Rust already had multimodal storyboard clip selection and native upload-progress callbacks.
