# Rust parity audit — Python reference vs `rust-rewrite`

Audit basis: repository tree and public function/type surfaces on the Python reference and the Rust branch. A matching filename or route is not treated as parity. This is a source-level audit, not a runtime certification.

## Implemented during this audit

- Added `rust/src/learning.rs`: persisted creator-learning snapshot, score calibration, Spearman score correlations, style/topic/publish-hour medians, saved script hook/ending evidence, higher/lower performer examples, and manual notes.
- Wired the learning snapshot into the Studio learning endpoint and refresh job.
- Improved YouTube autocomplete keyword selection with locale/region parameters, multi-seed discovery, de-duplication, and subject-word relevance filtering.
- Added question-led topic discovery across several query starts, with stemming, subject overlap, freshness checks, and sensitive/off-topic filtering.
- Added native FFmpeg RGB storyboard analysis and pixel-activity clip ranking as a fallback when transcript-semantic selection is unavailable.
- Ported the full ten-effect procedural SFX palette and event planner for hooks, scene transitions and chat messages.
- Fixed Cloudflare image request formats for FLUX.1 Schnell versus FLUX.2 Klein/Dev.
- Added OpenAI and Pollinations image providers, with provider-specific cache entries and selected-source fallback ordering.
- Restored the full Studio `/api/options` contract (styles, languages, aspects, caption styles, grades, transitions, provider readiness, TTS choices, visual sources and background-video choices) and wired visual-mode priorities/source aliases into job creation.
- Added non-blocking script lint checks and the exact Python six-dimension weighted rubric. Rewrite mode now grades the draft, requests an edit, independently grades the edited script, checks spoken runtime tolerance and keeps the higher-scoring version; score-only mode grades without rewriting.
- Added core Python-compatible script normalization: accepts string scenes and `image_prompt`, preserves per-scene emphasis and emoji, fills missing visual searches/prompts and durations, scales scene timing to the target runtime, removes empty scenes, deduplicates tags/hashtags, and merges excess same-speaker scenes. Generation prompts now include Python's 3.8-words/second and format-specific scene-count targets; advisory lint covers chat/dialogue/fantasy/Reddit constraints. Emphasis words now receive the caption highlight and explicit scene emojis are rendered as timed Twemoji overlays.

## Remaining parity gaps found

### Production and creative pipeline
- Python `pipeline.py` owns the complete topic → script → review → voice → footage → captions → render → checks → publishing → localization flow. Rust spreads this over generation/server modules. Production preserves every measured shot when an individual provider visual fails. Recovery now tries automatic stock/AI visual sources, then the repository's Pillow asset library, and only then the deliberately plain offline placeholder; the chosen fallback is recorded as a warning. This avoids silently dropping shots or defaulting immediately to low-detail placeholder artwork. Rust now follows Python's key production ordering: script/review first, narration and measured-runtime correction next, then stock/AI visual generation and render. Prepared-script and director-plan metadata survive the runtime rewrite so deferring visuals does not normalize or append director notes twice. The Rust production path now persists recovered visuals into the project and applies Python's publish gate: Script Doctor score ≥70, matched visual coverage ≥70%, non-empty captions, and long-form duration tolerance. Failed requested uploads are held in `review`, a quality report is saved, and no YouTube upload is spawned. Same-scene adaptive visual reuse now follows Python's generated-placeholder rules and semantic thresholds, without repeating offline placeholders; recovered assets are persisted and counted by the publish gate. Mature/offline videos are forced private. Runtime correction preserves Script Doctor score/rubric and director metadata. Remaining: exact timing/ETA learning and less-common metadata side effects.
- Python `planner.py`, `script.py`, and `creative_director.py` have broader planning, script normalization/validation, format-specific writing, translation/localization, runtime fitting, cast and style rules. Rust has corresponding generation/story/director code, but no function-level equivalence audit has been completed.
- Rust Doctor now covers the core Python checks for FFmpeg/filters, provider readiness, TTS engines, visual sources, background video, footage availability, Pillow, music, Script Doctor, retention/SEO settings, cache, pacing, output, clip transcription/URL support, face framing, notifications, learning, idea queue and publishing credentials. Exact edge-case parity remains unverified.
- Rust learning snapshots are refreshed alongside YouTube public-stat and Analytics average-view sync; channel/YPP metrics are persisted through the growth endpoint. Best-effort stats/retention failures and local-date YPP windows now match Python. Remaining analytics work is exact threshold/refresh edge cases and richer evidence ranking.

### Clipper — implementation parity completed; runtime validation outstanding
- Python `clipper.py` (1,037 lines) includes native visual-frame feature extraction, native visual moment ranking, visual-context enrichment, prompt-based selection, transcript-aware ranking, scene snapping, filler-word handling, silence keep-ranges, synchronized retiming, zoom/crop planning and clip-batch orchestration.
- Rust `clip_analysis.rs` now provides native RGB frame sampling, pixel-activity ranking, native skin-region face-centre heuristics, animation-texture signals and optional Tesseract OCR enrichment, and word transcription through the configured aligner. The clip renderer performs sentence snapping, filler/pause EDL cuts, synchronized A/V retiming, sentence zoom, face/centre/blur crops, retimed burned-in captions plus SRT sidecars, and transcript-derived title/tags. Multimodal vision storyboard selection supports visual-only sources; native moment ranking now evaluates short/medium/long windows rather than one fixed duration and folds OCR, face, eye, animation, motion, detail, contrast and scene-change evidence into its score. The clip endpoint also carries LLM-enriched title, hook, description, hashtags, tags, score and reason into saved video records. It now accepts a separate `idea_count`, keeps the top candidate ideas in score order, renders only the requested count, and persists the candidate list as `clip_ideas.json` plus library metadata. Native-ranked candidates retain their selected start/end span through idea ranking and rendering, so clips can have different durations within the requested bounds. Per-candidate metadata enrichment now uses each candidate's actual duration when extracting transcript evidence. Semantic-only candidates use the configured target span. Clip rendering now isolates per-candidate FFmpeg and library persistence failures so later clips continue, matching Python's per-clip result handling; face-tracked crops are applied before each jump-cut trim so tracking stays on the source timeline; face-track smoothing now uses Python's real-detection-only running median, statistical segment medians and rounded reframe boundaries. Video-only inputs receive a generated silent audio stream. It also retains Python's 250 ms source tail and records the measured post-cut output duration rather than the pre-cut source span. Clipper word captions now use the native timed ASS writer and SRT sidecar, sharing the production renderer's word timing, emphasis and font configuration without a Python/Pillow rendering bridge. Per-clip cinematic/hype/manga presets now match Python's color grades and clean/karaoke/boxed caption styles; configured FPS drives frame-snapped cuts, zoom, caption timing and encoding; A/V trims retain frame-accurate timestamps, clips without a transcript are not silence-cut speculatively, and audio is mono 48 kHz with matching final encoder settings. Per-clip render/library failures continue the batch; cancellation now terminates yt-dlp/direct downloads, ffprobe, scene scans, native FFmpeg/OpenCV/Tesseract analysis workers, transcription, face tracking, overlay generation, and per-clip FFmpeg rendering, with temp cleanup. Each saved clip now receives Python-compatible `metadata.json`, `clip_ideas.json`, `cover.jpg`, exact source start/end, native-vision diagnostics, cover timestamp, captions sidecar, edit/framing settings, and source privacy inheritance. Configured upload defaults are honored, while private-only/mature source clips remain private and cannot auto-upload. Clip covers now sample the same 12-frame opening-hook window and use Python's Pillow sharpness/exposure/saturation/contrast score, with FFmpeg-only fallback. Native pixel heuristics stay in clip ideas and are not misreported as an AI/script quality score. Remaining: full end-to-end rendered pixel/audio equivalence and live-device validation.

### Media and visual asset system — major gap
- Python `media.py` (1,370 lines) includes Pexels/Pixabay/Commons search, source-specific ranking and relevance checks, adaptive search queries, media reuse/avoidance, local assets, OpenAI/Pollinations/Cloudflare image generation, image prompt construction, character rendering, and a multi-scene visual orchestration layer.
- Rust `media.rs` remains a compact stock-search/download adapter. It now has persistent 24-hour positive/15-minute negative search caching and Python-like source priority. `image_router.rs` selects a model/complexity route.
- Rust generation now has stock, Cloudflare FLUX, OpenAI, Pollinations and native Rust SVG-to-PNG local asset paths, plus strict scene/shot subject relevance gating and source/rank/orientation/duration/resolution scoring. Now added: OpenAI gpt-image reference edits and cached fantasy character model sheets, plus adaptive query variants and scene-level source fallback. Commons relevance now counts distinct filename/category subject clues as a set union, preventing a single term repeated in both fields from passing the two-clue gate. The same independent-evidence correction is applied in the production visual selector, not only the media search adapter. Production stock selection now follows Python's normalized Commons → Pixabay → Pexels provider priority, searches the two targeted scene phrases per provider, and uses Commons-specific simplified scene/topic fallbacks before moving to the next source. Cloudflare, OpenAI generation/reference edits and URL downloads, and keyed Pollinations image requests now retry transient network/429/5xx failures with bounded backoff. Commons, Pixabay, Pexels and stock-media download requests use the same three-attempt transient retry policy. Remaining: exact parity for less-common provider response formats, full visual diversity/reuse rules, provider-specific retry nuances and multi-scene orchestration edge cases.
- Rust production generation now uses the native `visual_library.rs` SVG scene library, `resvg`/tiny-skia rasterization, and the Rust asset index to create and cache PNG artwork. The Python `asset_library.py` bridge has been removed from production generation. Remaining parity is visual breadth/fidelity versus every Python Pillow archetype, plus complete reference-image/edit/provider parity.

### Analytics, learning and channel growth
- Python `analytics.py` includes public-stat synchronization, Analytics API average-view metrics, evidence-backed insights, Thompson-sampling format selection, Spearman calibration, timezone-aware publish-hour analysis, creative evidence extraction, and channel/YPP growth metrics.
- The new Rust learning module adds mature-video-only calibration, style/topic/hour medians, saved script hook/ending and visual-query/prompt evidence, manual notes and higher/lower performer examples. Its evidence summary is fed into script-generation prompts. Rust mirrors Python Auto Creator's weighted random style pool and recent-format avoidance (Python's current pipeline does not use Thompson sampling for this choice). Remaining: richer creative recommendations and closer matching of Python's top-10 mature-video selection/ranking rules. Rust already has YouTube Analytics average-view sync and channel metric calls; exact error/fallback and YPP threshold parity still need review.
- Rust analytics now includes score calibration, style/topic medians, engagement/retention comparisons, publish-hour analysis and channel metrics; the learning module adds evidence-backed hooks/endings and creator notes. Remaining analytics parity is richer recommendation/evidence logic, full YPP metric persistence and exact refresh/fallback behaviour.

### SEO and topic discovery
- Rust autocomplete and question-led topic discovery now use subject stemming, whole-word overlap, relevance weighting, rotated seeds, learning evidence and structured planner integration. Remaining: byte-for-byte Python `search_phrases` query-variant expansion and exact topic-source fallback semantics.
- Topic-source coverage includes weighted niche/file/Trends/Wikipedia/Reddit/RSS/YouTube suggestions, but Python's article URL extraction and document parsing/context preparation need a direct behaviour-by-behaviour comparison with the Rust server's URL/file ingestion.

### Audio and captions
- Rust has multiple TTS adapters, provider retries, second-speaker fallback, word alignment, a bounded voice cache, trimmed/normalized dialogue lines, real inter-line gaps and fantasy speaker timbre. Voice cache key dimensions, rotating/system/silent exclusions, size-based LRU eviction, 400 MB default limit and periodic pruning now match Python's core cache lifecycle. Kokoro/Coqui use direct Rust HTTP adapters when local endpoints are configured, with the persistent Python model worker retained only as a compatibility fallback. Edge TTS websocket and CLI attempts are individually bounded at 55 seconds. Primary ElevenLabs defaults match Python, cloud TTS requests have bounded provider-specific timeouts, and word timings anchor to detected sentence/clause pauses. Clipper transcription now uses native whisper.cpp and an OpenAI remote fallback; the Rust transcription path no longer launches faster-whisper Python. Remaining TTS parity is native Coqui model inference (Coqui still uses a local HTTP endpoint or compatibility Python worker), minor provider edge cases and runtime verification.
- Main-render and clip captions now use native Rust ASS generation with word-level timing, karaoke emphasis, configurable font/position, 1–12 word grouping, and style-specific clean/bold/boxed/neon/minimal/karaoke/manga presets. Automatic font size scales with output resolution. No Python/Pillow caption renderer is launched. Remaining caption parity is exact pixel-level comparison with Python's Pillow renderer and any style-specific typography differences.
- Hook, CTA, watermark, number badge, Reddit/post cards, creator panels, emoji, and chat overlays are composed natively with Rust FFmpeg drawtext/ASS filters. Chat cards include timed message bubbles and typing indicators. The native renderer no longer calls Python/Pillow overlay builders; exact pixel parity with Python's Pillow assets remains unverified. Android rendering can use direct cuts instead of xfade graphs, auto-selected CPU libx264, configured preset/CRF, and four encoder threads.

### Publishing, notifications and operations
- Rust has YouTube OAuth/upload, Python google-auth token-file migration, caption upload, Pacific-midnight quota queue/retry, acknowledged resumable byte-range recovery, scheduling, analytics sync and cross-post adapters. Remaining publishing parity is nonexistent-time DST slots, destination-specific response normalization and per-platform safeguards.
- Rust `crosspost.rs` has Instagram and Upload-Post relay paths, cooperative cancellation, idempotent submissions and per-destination retry using Python-compatible `published` metadata. Remaining publishing parity is destination-specific response normalization and per-platform safeguards.
- Rust `notify.rs` is smaller than Python `notify.py`; webhook payload compatibility and failure handling need comparison.
- Rust MCP exposes all six Python reference tool names plus the expanded Studio API toolset (33 tools), including video lifecycle, approvals/scheduling, job cancellation, assets, ideas, learning, growth, diagnostics, effects, media, TTS and direct visual planning. The six Python-reference schemas and their important defaults are now aligned, and local MCP starts Studio automatically. Remaining: optional-argument defaults and response/error envelopes for the additional Rust-only tools.
- Rust CLI exposes core commands, but Python CLI has richer console progress, shared option aliases, output formatting and command-specific flags. Exact parser and behaviour parity remains open.
- Source comparison found all 111 Python Settings fields represented by Rust configuration keys. Numeric clamping for review rounds, target score, FPS and caption word count has been aligned; remaining settings work is exact path resolution, less-common validation and per-job override semantics.

### Studio UI and API
- Route comparison confirms Rust exposes the Python Studio route surface plus Rust-specific endpoints. The clipper UI now reflects implemented transcript/vision analysis, pause removal, zoom and publishing paths. Remaining: exact payload defaults/error envelopes, filtering/pagination edge cases, edit/library workflow details and mobile interaction parity.

## Release blockers
- No Rust compiler was available in the editing environment; compilation and runtime success are not claimed.
- No full pixel comparison, provider smoke test, publishing test, or Android/Termux build has been completed here.
- Python `main` remains the reference and has not been modified. No GitHub Actions workflows or PRs are part of this migration.


## Additional source surfaces reviewed

- Python script.py is a 1,478-line script authoring/normalization/review/localization module; Rust story.rs now handles string/scalar coercion, scene normalization, Character Film/Long Form aliases, Reddit handles, hashtags/emoji, cast locks and dialogue-only Character Film audio. Rust has advisory lint for title/opening match, query reuse, spoken pacing, morphology echoes, repeated lines, filler, continuity and CJK word counting, plus weighted partial-rubric scoring, configurable multi-round review, story-payoff pass and measured-TTS runtime correction. Remaining: full translation-helper edge cases and less-common style-specific authoring/normalization rules.
- Python `creative_director.py` includes script mutation, editorial passes, animation-style selection, character bible and notes output. Rust now ports advisory prompt mutation, shot rhythm/framing, stable character bibles, animation descriptors, Director's Notes and director-selected SFX. Remaining gaps are the less-common style-specific editorial heuristics and exact Python prompt/shot-plan edge cases.
- Rust production generation now uses the native `visual_library.rs` SVG scene library, `resvg`/tiny-skia rasterization, and the Rust asset index to create and cache PNG artwork. The Python `asset_library.py` bridge has been removed from the production generation path. The remaining gap is visual breadth/fidelity versus every Python Pillow archetype, plus complete reference-image/edit/provider parity.
- Python `narrator.py` mascot and callout assets are now generated by the Rust render bridge for generated and translated videos; the sparse five-beat schedule, poses and side placements are wired into the Pillow overlay path.
- Python `planner.py` has separate plan prompt and idea-planning functions. Rust has a plan endpoint, but prompt schema, idea scoring, deduplication and persisted queue behaviour need direct comparison.
- Python `studio.py` has a distinct job/log persistence and worker lifecycle. Rust now persists 15-second job heartbeats and has a broad Axum API/MCP surface, but endpoint-by-endpoint payload compatibility, UI actions, filtering, pagination, log recovery and mobile interaction parity still need completion.
- Python `ffmpeg.py` includes capability probing, process cancellation, progress parsing, loudness analysis, stream probing and silence detection. Rust render/process/server paths cover common render/probe/cancel operations, but not every helper has a proven equivalent.
- Python `utils.py` supplies shared retry, download, cancellation, redaction, slug and narration-cleaning helpers. Rust equivalents are distributed across providers, media, process and generation; retry/backoff and download contracts still need a full comparison.
- The Rust MCP catalogue has expanded substantially; all six Python MCP tool names and their core schema/default contracts are represented. Remaining work is to compare every Rust-only expanded tool schema, response envelope and cancellation behaviour.


## Latest additions

- Rust `script_doctor.rs` now flags concrete hook, visual-query, visual-prompt, title/opening, CTA-ending, duplicate-line and factual-number issues as advisory findings. The generation review prompt is explicitly told not to force a rewrite to satisfy false-positive checks. Weighted 0–100 rubric scoring is available when sub-scores are returned.
- The advisory lint is also attached when an already-authored script enters visual preparation, not only when the LLM creates a new script.

- Rust `story.rs` now maps Python's `image_prompt` field to the Rust visual prompt, accepts simple string scenes, drops empty scene entries, fills missing search/visual prompts and default durations, merges excess adjacent same-speaker scenes, and normalizes tag/hashtag lists. This is a core normalization subset, not a complete port of Python's format-specific cast and emphasis/emoji rules.

- Generation now consumes the learning module's human-readable evidence notes and sample winning/low-performing hooks instead of injecting raw learning JSON into the topic prompt.

- The Rust Studio options endpoint was previously returning only the LLM provider list even though the UI expected the full Python options object. It now returns the expected UI arrays and background library choices; selected visual-source aliases and mode priorities are normalized before generation.

- Script Doctor now performs a separate weighted grade of the draft and an independent grade of a proposed rewrite, rather than trusting one model response to score its own rewrite. The candidate is normalized and checked against a ±25% spoken-word target window; grading failure does not fail the video.

- Scene-level `emphasis` and `emoji` fields from Python scripts are no longer silently relegated to unused extra JSON: emphasis is consumed by ASS karaoke highlighting and emoji is preferred over inferred emoji in both primary and translated renders.

- Script Doctor's advisory checks now include format-specific scene count, chat message length, dialogue turn alternation, fantasy no-narration and Reddit opening-length checks. These are warnings only and do not reject the job.


## Additional parity work completed after the initial audit

- Auto Creator now mirrors Python's weighted `AUTO_STYLES` pool, source-specific news/story choices and avoidance of the two most recent formats.
- Procedural sound effects now match the ten-effect Python palette; chat-format videos receive message-timed pops instead of scene-transition effects.
- Pillow caption states are generated from Rust word alignment and composited as a transparent FFmpeg concat input; ASS remains the graceful fallback.
- TTS now has per-line fallback to Edge and an alternate Edge voice, with system/silent fallback in offline mode.
- Clip analysis now includes native skin-region face-centre heuristics, animation-texture signals and optional Tesseract OCR; these signals influence native visual-moment ranking.
- Stock search results now use persistent positive/negative TTL caching and strict shot-specific relevance scoring to reject incidental keyword matches.
- YouTube question discovery now uses diversified query starts and subject-stem relevance filters; autocomplete uses locale and region.

- Cross-posting now matches Python's case-insensitive `#shorts` removal and character-count caption limits, passes Instagram cover offsets to both direct and relay APIs, normalizes scheduled dates to UTC, publishes immediately through the direct Instagram API when a future slot is supplied (as Python does), adds Upload-Post HTTP status hints, and converts unresolved per-network submissions to failures when the relay job reports an overall failure.

- Instagram direct and Upload-Post cross-posts now stream video files from disk through Tokio/Reqwest instead of buffering the entire rendered video in memory, matching Python's file-streaming behaviour for large long-form uploads.

- Creator learning and Studio analytics now read the complete video-history table instead of truncating the calibration/report dataset to the latest 1,000 rows.

- Restored Python's automatic end CTA beat: Rust now renders the configured `END_CTA` as a timed Pillow CTA card at the ending, with the higher placement used for chat videos.

- The Rust MCP catalogue now exposes the wider Studio API surface as tools: video detail/delete/approval/scheduling, job cancellation, asset listing, idea add/delete/clear, saved learning notes, growth report, diagnostics, effect presets, media search/download, TTS synthesis and direct visual planning. Generation schemas also expose the caption and image-provider options.

- Native visual moment ranking now supplements transcript-semantic clip candidates when the semantic selector returns too few usable starts, filling sparse selections with non-overlapping visually active windows rather than immediately dropping to uniform placement.


## Full parity work continued — 2026-12-11

The latest implementation pass adds the following committed work:

- `clipper_parity.rs` provides native sentence segmentation from timed words, sentence-boundary snapping, filler-aware edit decision lists with a continuous output clock, and bounded/interpolated piecewise zoom keyframes. Semantic clip picks now snap to nearby transcript sentence boundaries.
- `director.rs` now runs an editorial shot-rhythm pass over every planned scene: role-based shot sizing, framing/angle/lens instructions, camera-move variation, subject-repeat warnings, and mode-specific human/editorial visual treatment. It also exposes format-aware animation-style selection, stable episode character-bible generation, and complete user-facing Director's Notes Markdown.
- The generation pipeline now applies the Python-compatible advisory prompt mutation before visual generation, preserves the original authored prompt, and saves the mutated script. Completed videos also receive `director.json` and `director_notes.md` sidecars, with the plan and notes included in persisted video metadata.
- Generated-video metadata now persists the complete director plan, Director's Notes, and selected animation-style descriptor alongside the script and visual metadata.
- `analytics.rs` now uses Python's log-views + capped-engagement + average-view-percentage performance signal, separates all-upload totals from mature-video rankings, adds style summaries, repeated-topic medians, top/lower performer samples, and Spearman score correlations.
- `media.rs` now expands an empty exact search into up to two subject-preserving query variants, selects Pexels file variants using requested aspect fit plus resolution, and excludes Wikimedia Commons items without a clearly reusable licence or with non-commercial/no-derivatives restrictions.

These additions were committed source changes at that point in the migration. Later sections record the subsequent clipper, creative, TTS, publishing and configuration integrations. The remaining gaps are listed in the latest audit summary below. No compile/runtime certification is implied.
 
## Continued parity implementation — 2026-12-11

The following concrete additions are now committed on `rust-rewrite`:

- `asset_library.rs`: content-addressed asset keys, persistent atomic JSON index, register/get/list/remove operations, and stable character-reference collection entries.
- `visual_library.rs`: deterministic procedural SVG generation for diagram, character, symbol and illustration scene classes; character archetype classification; escaped user text.
- Studio endpoints: `GET /api/asset-library`, `DELETE /api/asset-library?key=...`, `GET /api/asset-library/characters`, and `POST /api/visual/preview`.
- Stock media search now ranks candidates by query relevance, aspect-ratio fit and resolution, and removes duplicate URLs rather than prioritizing provider name.
- Media downloads now stream chunks to a temporary file, enforce a 2 GiB safety ceiling, and atomically rename completed downloads instead of buffering the entire asset in memory.

These are implementation increments, not a claim of complete Python parity. The Rust-native character collection endpoint registers reference-generation records; actual local PNG generation is supplied by the existing Python asset-library bridge, while the procedural SVG library remains a fallback/preview. Remaining gaps include multimodal clip selection, complete reference-image/edit-provider parity, some analytics and Studio schema details, and end-to-end runtime parity.


- `audio.rs` retries transient OpenAI/ElevenLabs HTTP failures with bounded backoff, preserves ElevenLabs' timestamp-endpoint fallback, uses Python's OpenAI TTS defaults, retries Edge streams, trims/normalizes dialogue lines, applies fantasy speaker timbre, synthesizes network dialogue with four bounded workers, anchors estimated word timings to detected silences, and persists timing-quality labels and reports the actual resolved default voice for Edge, OpenAI, ElevenLabs and Kokoro rather than an empty override. Remaining TTS gaps are exact cache-size/LRU semantics and full local-model lifecycle.


- Rust configuration now preserves Python's explicit-empty `END_CTA` semantics (empty disables the ending card), normalizes case-sensitive style/provider/platform lists before validation, filters metadata-localization language codes using Python's language-code shape, and applies Python's review-round, score, batch-size, caption-word, volume, transition and clip-pause bounds.
- Dialogue assembly now trims provider padding around each spoken line, normalizes each line to PCM before concatenation, inserts the actual 180 ms inter-line gap that its word clock reports, shifts word timestamps by the retained audio start, and applies the subtle per-speaker fantasy pitch/volume profiles for speakers B–F. This replaces the previous timing drift where the metadata clock added gaps that the concatenated audio did not contain.


- `story.rs` now preserves the Python script metadata surface (`hook_text`, `cast`, `category`, Script Doctor score/review/rubric), sanitizes title and hook text, validates category and speaker IDs, filters emphasis to actual spoken words, and reconstructs Python-style YouTube tags and hashtags including the Shorts tag rules and long-form exception.


- The translated-video workflow now sends and restores `hook_text`, cast, category and scene emphasis as well as title/description/tags, while preserving Reddit community/user handles and original visual/search metadata. Previously only narration/dialogue and basic upload metadata were localized.


- The clipper now reads the source/Whisper SRT transcript, retimes subtitle cues through the exact kept intervals used by silence-based jump cuts, burns those captions into all crop/render branches, and stores a matching `captions.srt` sidecar in each clip's library folder. Caption timing follows the continuous post-cut audio/video clock rather than the original source timeline.


- The clipper now also reuses the configured word aligner for source-video transcription when an already-available local Whisper model or explicitly configured OpenAI alignment is available. It applies Python's word-level filler/pause edit decision list on frame boundaries, and falls back to FFmpeg silence detection when word alignment is unavailable. The resulting edit list drives both audio/video cuts and subtitle retiming.


- The Python narrator's recurring hooded mascot and topic callouts are now integrated into the Rust render path for generated and translated videos. The same sparse five-beat schedule and two short topic labels are used; assets are drawn locally as transparent Pillow sprites, so this does not invoke an image model or add paid image calls.


- Rust MCP now negotiates the same three supported protocol versions as Python, rejects non-object JSON-RPC requests, and reports unknown tool names as protocol-level invalid-parameter errors instead of wrapping them as tool execution failures.


- Optional YouTube metadata localization now deduplicates and validates requested language codes, skips the video's own language, rejects unrequested model-returned languages, strips hashtags/emoji and quotes from localized titles, strips hashtags/emoji from descriptions, and applies YouTube title/description length limits. Localization remains advisory and never fails the render.


- Director-selected sound cues (`hit`, `pop`, `whoosh`) now feed the procedural SFX renderer with Python's 1.4-second minimum spacing; chat-format timelines retain their message-pop treatment and the existing procedural fallback remains available.


- Sentence-boundary zoom is now connected to the real clip render: source word timings are retimed through the chosen cut list, the framing toggles between a neutral frame and a restrained 1.12× punch-in at sentence starts, and the resulting zoompan timeline follows the post-cut clock. The centre and blur crop modes use this plan when word timing is available; face tracking remains its own framing path.


- When word timings are available, clip records now derive a readable title from the first spoken sentence (dropping leading fillers), a description fallback, searchable tags, a short hook and Shorts hashtags instead of always using a generic “Clip N — source” title.


- YouTube quota failures (quotaExceeded / uploadLimitExceeded) now enter the queued state rather than becoming permanent failures. The quota window is calculated at Pacific midnight, the retry timestamp is persisted, and the background scheduler resumes approved queued uploads after the next Pacific reset; successful retry clears the pending marker. Cross-posting is not duplicated while the YouTube upload is quota-blocked.


- YouTube resumable uploads now resume from the server's acknowledged Range header on HTTP 308 responses. A missing Range resets the byte offset to zero instead of assuming the entire chunk arrived, preventing silent corruption after interrupted/partial chunk transfers.


- YouTube upload metadata now maps each normalized script category to Python's matching YouTube category ID instead of hardcoding People & Blogs for every video. Quota-aware Pacific reset/retry and acknowledged resumable byte-range recovery are also implemented.


- When word-level timings are available, clip captions are now regenerated as short, readable groups (configurable word count, sentence/pause breaks) on the retimed output clock; source SRT cues remain the fallback when no word aligner is available.


- The Rust Studio System/Doctor endpoint mirrors the Python setup checklist across FFmpeg and required filters, FFprobe, yt-dlp, provider resolution, TTS endpoints/workers, visual-source credentials, Cloudflare, background footage, music, script review, retention/SEO settings, native clip analysis and face framing, notifications, learning, idea queue, YouTube OAuth/connection and cross-post destinations.


- Rust Studio jobs now emit persisted 15-second heartbeat log entries with current stage, percentage and seconds without progress, matching Python Studio's long-running-job visibility without falsely advancing progress.


- Rust config startup now validates the same numeric environment settings eagerly instead of silently defaulting on malformed values, accepts Python-style decimal integer inputs by truncating toward zero, and keeps the documented legacy aliases in the validation path.


- Script normalization now treats an explicitly requested style and language as authoritative (while preserving a validated model-selected style only when the requested style is auto, preventing format drift between explicit Hybrid/Character Film/Long Form), restores Python's two-person dialogue/chat/Reddit cast defaults and Reddit handle prefixes, remaps fantasy speakers to only the actual speaking cast with a closed-cast visual lock, cleans narration/dialogue before TTS, strips non-spoken markup/URLs/hashtags, normalizes one emoji per scene, and merges emphasis/emoji across merged scenes.


- Script Doctor's score, rubric and feedback are now stored in the typed script fields rather than duplicated in the flattened extension map, keeping generated JSON schema-stable across save/reload and translation.


## Additional implementation pass — 2026-12-11 (continued)

- Added an optional multimodal storyboard path to the Rust clipper. It samples up to twelve low-resolution frames, sends them with the transcript to an image-capable OpenAI-compatible or Anthropic provider, validates returned clip windows, snaps to complete transcript sentences, and rejects out-of-bounds or overlapping selections. It also supports visual-only sources when no transcript model is installed. Provider/model vision incompatibility is non-fatal: transcript and native-pixel paths remain the fallback. This is an actual image-input path, not a prompt-only claim.
- Expanded the analytics report with Python-style calibration: score-versus-views and score-versus-average-view correlations, score calibration verdict, per-style median views/engagement/average-view percentage, repeated-topic medians, and timezone-aware publish-hour medians. Studio growth/channel endpoints now pass the configured TIMEZONE into the report.
- Added focused regression coverage for the calibration dimensions. No compile or runtime certification is implied.

## Remaining work after this pass

The migration is not yet complete. The remaining source-level parity work is concentrated in: visual breadth/reuse and full scene-level reuse orchestration; exact clip batch semantics and full neural face tracking; richer creative recommendations and script/translation edge cases; native Coqui model inference; provider-specific publishing/notification edge cases; expanded Rust-only MCP tool defaults; Studio UI/API payload and mobile parity; remaining CLI/config edges; and a final source-level compile-risk sweep. Runtime/build certification is intentionally not claimed here.

## Continued parity pass — 2026-12-11

- Added OpenAI image edit requests for scenes that provide a local reference image (reference_image, reference_image_path, or reference_path). The edit path is restricted to gpt-image* models, includes the reference image content in the cache key, and is propagated through all selected-AI fallback orders. Other image models retain normal generation behaviour.
- Reworked the TTS cache to use Python's meaningful cache dimensions, including alignment mode; rotating voice lists and free system/silent synthesis are not cached. Cache eviction now accounts for audio plus timing metadata, prunes by configured maximum megabytes using least-recently-used file timestamps, and runs periodically rather than on every line. The default cache limit matches Python's 400 MB.
- Restored full-history Studio video filtering instead of silently truncating the library to 500 rows. Idea queue listing is no longer arbitrarily capped at 500 entries; adding ideas accepts Python's subject or topic, validates against the Python style catalogue, and applies the same text limits.
- Restored publishing safeguards at the upload-job boundary: uploads now require UPLOAD=true, creator approval, a real local video file, and a non-private-only record. This protects both direct upload and queued upload entry points rather than relying only on UI button state.
- Expanded the Rust stats endpoint to return the full analytics report and channel metrics, and aligned 3D scene planning with Python's 1,200-character brief and 18-component upper bounds.

These are source-level changes. Build/runtime certification remains unclaimed. Remaining parity work is still present in the areas listed above, especially end-to-end stage orchestration, visual reuse/diversity and provider details, CLI/config edges, Studio payload details, and publish/cross-post destination-specific behaviour.

- Further Studio parity: list-videos now searches the complete history rather than the latest 500 records; automatic caption style is included in /api/options; idea creation accepts the Python subject/topic fields and exact length/style constraints.
- Schedule and approval controls now require an existing local render, reject private-only and already-published videos, enforce the 15-minute YouTube lead time, prevent duplicate reserved timestamps, and clear approval whenever the schedule changes. The approval endpoint itself checks that the video file exists.

- Fantasy visual continuity now creates a cached three-view character model sheet when (and only when) an OpenAI gpt-image model is explicitly selected and available. Reusable speaker identity is seeded from the episode's character bible/cast; later scene generations pass that image into the OpenAI edit endpoint. If reference creation fails or the provider/model cannot accept edits, generation falls back to the textual character bible rather than failing the video.


## Final focused parity pass — 2026-12-11

- Cross-post result normalization now preserves Upload-Post job IDs and platform post IDs, maps skipped/success/inbox-fallback/submitted/failed outcomes to Python's statuses, and supplies the TikTok inbox instruction when a successful post requires manual publishing. Caption truncation now also removes trailing punctuation before the ellipsis, matching Python's caption helper.
- Rust CLI history output now includes creation time, status, YouTube Shorts links, and per-status totals, matching the useful information in Python's history command. A source comparison also confirms that every Python CLI command name (run, make, clip, plan, ideas, stats, mcp, demo, upload, auth, doctor, providers, history, voices, studio) has a Rust counterpart; this does not imply identical flags or console progress.
- Cross-post destination-specific retry/cancellation, local TTS readiness reporting, and Studio clipper UI parity are implemented. Studio route comparison found the Rust API includes the Python route surface plus Rust-specific endpoints. Final compile/runtime verification remains open because no Rust toolchain is available in this editing environment. Python `main` remains untouched; no GitHub Actions or pull requests were used.


- Final cleanup pass: automatic local Whisper alignment now follows Python Studio's Android/CPU policy and returns to fast audio-based timing instead of unexpectedly loading a model on CPU; explicitly forcing `ALIGN=faster-whisper` still enables local alignment. Studio's info totals now aggregate the complete video history rather than only the latest 5,000 records. Webhook delivery now has Python's 15-second request timeout so a stalled endpoint cannot hold a job open indefinitely.


## Dedicated idea-planner port — 2026-12-11

- Replaced the previous Rust planner shortcut (which generated a long script and treated its scenes as ideas) with a dedicated structured idea-planning call matching Python's planner contract: subject, style and angle.
- The planner now uses configured niches, recent video titles and the pending idea queue as exclusions; accepts the Python 1–50 count range; requests a complete candidate slate; validates the style catalogue; filters exact and high-overlap near-duplicates; persists each accepted idea and its angle; and returns the saved items in the job result.
- Cancellation is checked before provider work and while persisting candidates. Provider resolution and the configured/automatic fallback path are used; provider or malformed-JSON failures fail the planning job instead of silently creating script-scene substitutes.
- Follow-up planner parity pass: Rust now enriches planning with up to 30 live YouTube autocomplete phrases across configured/requested niches when SEO keywords are enabled; includes saved learning report and manual prompt notes when learning is enabled; explicitly prioritizes real search questions without forcing unrelated keywords; rotates question-discovery seed order between runs; and recovers a complete JSON object when a provider wraps it in commentary. Existing candidate deduplication, style catalogue, count range, persistence and cancellation remain in place.
- Planner SEO matching now ports Python's subject stemming, whole-word overlap and main-subject relevance ranking, while sharing the autocomplete helper with generation and topic discovery. Runtime/build verification remains outstanding.


## Script Doctor and SEO parity pass — 2026-12-11

- Rust rewrite-mode Script Doctor now supports configurable review rounds (1–3, default 2) and a configurable target score, re-reviewing the current best script until the target is met or no safe improvement is returned. Each rewrite is normalized, checked against the language-aware runtime window, independently graded, and only retained when it does not regress the score unless it fixes a detected fiction-continuity issue. The final score/rubric always follows the script actually retained; review-provider/JSON failures remain non-fatal.
- Rust SEO helpers now stem subject words, compare whole subject terms (so partial-word collisions do not qualify), and score suggestions by shared subject terms plus a main-subject bonus.
- Generation keyword discovery now uses the same six-word subject core and three English question seeds as Python `search_phrases`, requires the same minimum subject overlap, and preserves autocomplete order/deduplication.
- Topic question discovery now applies Python's relevance weighting and main-subject bonus, and accepts no more than three suggestions per seed before sorting the combined result.
- These changes are source-level ports; Rust compilation/runtime certification remains outstanding. Remaining Coqui native model inference, provider-specific retry/cancellation edge cases, Studio UI/API payload-by-payload parity, and final end-to-end verification remain open.


## Cross-post cancellation pass — 2026-12-11

- The upload job's existing cancellation token now reaches the cross-post layer. Upload-Post submission and its asynchronous status polling stop promptly when the job is cancelled.
- Direct Instagram Reel publishing now also checks cancellation during container creation, resumable upload, processing-status polling, and final publish submission.
- The server marks a cancelled cross-post operation as a cancelled job rather than misreporting it as an ordinary publishing failure. Upload-Post idempotency remains in place so a retry does not blindly duplicate an accepted submission.
- This adds cooperative cancellation; it does not claim that a remote platform can retract a request already accepted by that platform. End-to-end compile/runtime verification remains outstanding.


## Destination-specific cross-post retry parity — 2026-12-11

- Upload retries now read previously stored platform outcomes from either Rust's `crosspost` metadata or Python's `published` metadata and skip destinations already in a terminal success-like state (`posted`, `scheduled`, `submitted`, or `draft`). Only unfinished destinations are sent to Upload-Post/Instagram again.
- Results are merged rather than replacing successful earlier destinations, and Rust writes both metadata keys so Python and Rust runs can resume the same publishing record without losing platform outcomes.
- Combined with the prior cancellation pass, cross-post jobs now support cooperative cancellation and destination-specific retry. A remote platform may still finish a request already accepted before cancellation; idempotency keys remain enabled.

## Local TTS lifecycle, Script Doctor and Studio clipper parity — 2026-12-11

- Added `/api/tts/status`, reporting the active engine, credential readiness, installed local Python modules, model-cache location/presence, and explicit install commands for Edge, Kokoro and Coqui. It does not silently install packages or download model weights merely by opening Studio.
- System Doctor now reports Kokoro and Coqui availability; the Create form explains missing packages and first-use model downloads.
- Rust Script Doctor now has a dedicated story-payoff pass for story, Reddit and chat scripts. It checks payoff, specificity, pacing and curiosity, requests a targeted final-two-scene rewrite when weak, and keeps it only when the combined quality dimensions improve (or tie with a non-regressing overall score).
- Generated scripts receive measured-voice runtime correction before rendering: one correction for Shorts and up to four for Long Form. Replacement scripts must preserve the scene count so the existing visual storyboard remains aligned; failed or worse replacements never discard the usable original narration.
- Rust Studio's clipper page now describes transcript/vision ranking and native visual fallbacks accurately, enables the implemented pause-removal control, and no longer claims clip publishing is unavailable.



## Runtime, media ranking and final parity cleanup — 2026-12-11

- Dedicated story-payoff enforcement now mirrors Python's four-dimension check (payoff, specificity, pacing and curiosity) for story/Reddit/chat. It rewrites only the ending when those dimensions are weak and retains the candidate only when the combined dimensions improve, or tie without reducing the overall score.
- Measured-voice runtime fitting is integrated before rendering for generated scripts: one Short correction or up to four Long Form corrections. It uses the selected per-job provider/model, rejects rewrites that change the scene count, preserves the existing visual storyboard, and keeps the prior usable narration if correction fails or worsens duration.
- The renderer's scene timeline is scaled to the final measured narration duration plus the reserved closing/CTA beat, and the updated scene timings are persisted to the script.
- Native clip-window duration and pixel-activity scoring now match Python's 32-second scoring window and exact feature weights.
- Rust stock-media term matching now uses Python's stop-word set and inflection stemmer for forms such as octopuses/octopus, swimming/swim and cities/city.
- MCP idea-planning schema now accepts the same 1–50 count range as the Python planner/Studio.
- Doctor's remaining clip URL diagnostic is now included. Source-level comparisons also confirmed all Python Settings fields are represented in Rust configuration keys, all Python MCP tool names are present in the Rust catalogue, and the Rust Studio route set is a superset of the Python Studio routes.
- Remaining substantive gaps are exact clip batch semantics, exact per-provider media and publishing edge cases, some analytics/creative recommendation rules, less-common script/translation/localization cases, exact CLI output/flag behaviour, Studio payload-level/mobile parity, native Coqui model inference, and final compile/build/runtime certification. The local visual library now has native Rust SVG-to-PNG archetypes; exact Python artwork pixel parity and broader visual diversity remain open.


## Follow-up parity pass — 2026-12-11

- Expanded the native Rust SVG visual library beyond generic placeholders: Python-style diagram phrase recognition, subject-specific diagram labels (orbit, brain/neuron, engine, cycle, food chain, timeline, map, network and anatomy), narrative subject classification (wardrobe, door, bedroom, ghost, person, planet, clock, eye, gear, heart, etc.), and more detailed character silhouettes. Added regression tests for scene classification and escaped text. This improves the native preview/fallback, but does not replace the full Python Pillow artwork bridge or reproduce every Python illustration archetype.
- Clip library records now persist the opening hook, hashtags, clip start, evidence score and selection reason alongside the existing tags, description and clipper metadata.
- Learning and analytics now select higher-performing examples using Python's top-half rule, exclude those from lower-performing examples, and use up to five lower examples rather than overlapping best/worst sets.
- Analytics calibration now waits for at least five scored videos (and five retention-scored videos) before publishing either correlation, matching Python's evidence threshold.
- Remaining gaps are unchanged in principle: native PNG/Pillow-artwork parity, richer candidate-level clip planning and batch behaviour, full visual diversity/cache/reference editing, local TTS model reuse and provider edge cases, analytics refresh/YPP persistence and recommendation parity, complete translation/style normalization, CLI flag/output details, Studio payload/mobile parity, exact MCP optional defaults, and final compilation/runtime certification.


## Follow-up parity pass — stock discovery and clip publishing metadata

- Stock discovery now retains the provider's original result rank and descriptive evidence rather than scoring only the displayed title. Python-style relevance, presentation-term removal, rank weighting, aspect fit, minimum resolution and scene-duration bonuses are applied in Rust.
- Pexels now follows the Python video-file resolution policy (1080p minimum when available, smallest suitable file by default, highest suitable file with `PREFER_4K`), uses medium search size, and preserves URL-slug/alt/tag evidence. Photo requests use the original Pexels image.
- Pixabay requests now use safe search, the Python 20-result page size, image-only photo search with orientation mapping, and the matching large/medium/small video choice for `PREFER_4K`.
- Wikimedia Commons now requests the same page/category metadata as Python, filters to supported image/video MIME types, rejects extreme panoramic media for portrait use, retains filename/category/description/artist metadata, and applies the same weighted relevance evidence.
- The media endpoint accepts the Python photo-only provider aliases. Provider defaults now query Commons, Pixabay, then Pexels, while final selection remains relevance-first.
- Rust clip creation now requests LLM-written, standalone title/hook/description/hashtags/tags/score/reason metadata for its already-selected clips. It falls back to transcript-derived metadata if enrichment is unavailable and preserves candidate indices when individual metadata entries are missing.
- These additions close further parity gaps but do not complete every Python visual-library archetype, local model reuse, every less-common provider response, all clipper orchestration details, or final compilation/runtime certification.

## Follow-up parity pass — visual-library mode and identity semantics

- The Rust visual preview now accepts explicit `mode`, `style_key`, and `variation` fields, with serde defaults so existing preview requests remain compatible.
- Character-mode artwork derives its palette seed from the stable character key rather than the scene query/variation, matching Python's reusable-character identity rule; ordinary illustrations continue to vary by query, prompt, style key and variation.
- Visual-type classification now follows Python's diagram-versus-illustration decision, including the horror/story exception that prevents phrases such as "how the ghost appeared" from being forced into a diagram.
- Character archetype classification now distinguishes detective, scientist, explorer, mysterious figure, hooded narrator, human silhouette and symbolic mascot. Subject recognition now covers the broader Python object vocabulary, including lab/science, transport, weather, animals, plants, books and space objects.
- Regression tests were added for narrative-vs-diagram classification, additional subject archetypes and character classifications. These are source additions; no Rust build or test execution is claimed.
- This is classifier and stable-identity parity, not full Pillow rendering parity: the native SVG renderer still has fewer detailed subject compositions than Python's 606-line Pillow library.

## Follow-up parity pass — autopilot CLI compatibility

- Rust `run` and `make` now accept the Python CLI's familiar `--lang` alias in addition to `--language`.
- Rust `make` and `run` accept `--background` as an alias for `--background-video`, and `--layout` as an alias for `--background-layout`.
- Rust autopilot `run` now exposes the Python common `--no-jump-cuts` and `--no-zoom` switches and forwards both overrides into each queued generation request.
- The Rust CLI still intentionally has additional engine-native commands and does not yet reproduce every Python command's exact text output or every argument validation rule.


## Shared visual-asset cache interoperability — 2026-12-11

- Rust asset-library records now deserialize the Python index schema (id, file, style_key, visual_type, usage timestamps and optional fields) instead of silently treating the entire Python cache as empty.
- Character asset keys now use the same compact JSON/SHA-256 identity contract as Python, so the Rust character gallery can find existing Python-generated reusable character PNGs instead of creating duplicate pending entries.
- Rust asset listing resolves files relative to the configured library root, sorts by last use, applies Python's 300-item bound, and returns a served /library-assets/... URL. Deletion is constrained to files inside the library directory.
- Added source-level regression coverage for Python character-key identity and Python index-record deserialization. The Rust visual preview also opportunistically returns the original Pillow-rendered PNG when Python/Pillow is available, retaining native SVG as its fallback.
- These changes improve cross-language cache and preview interoperability. They do not complete the remaining local TTS model-lifecycle, full clipper orchestration, provider/publishing edge cases, exact CLI semantics, Studio payload/mobile parity, or build/runtime certification.


## Clip and creator-learning follow-through — 2026-12-11

- Clip requests now accept the Python CLI's `prompt` field as an alias for the Studio `brief` field, so the requested moment/topic focus reaches clip metadata enrichment instead of being silently ignored.
- Restored the Python clipper's long-form candidate window support (up to 170 seconds rather than hard-capping all requests at 60 seconds), while retaining the 20–58 second defaults.
- Local and remote clip sources accept both HTTP and HTTPS URLs. Invalid crop/edit-style values safely fall back to the supported defaults.
- Ported the Python `analytics.creative_insights` evidence report into Rust creator learning. It compares mature higher/lower performers, saved opening/ending lines, visual coverage, source/search/prompt evidence and average-view metrics; it explicitly avoids inventing swipe-away or second-by-second retention conclusions.
- The existing Rust clipper already performs transcript/semantic and native-visual selection, scene-change fallback, optional face framing, synchronized pause removal, captions, per-clip metadata and optional YouTube upload. Remaining differences include Python's full multimodal `pick_visual_clips` schema/variable-duration candidate ranking and finer face-tracking/jump-cut timeline parity. Provider and Studio request/response edge cases plus build/runtime certification also remain open.

- Corrected Rust analytics calibration to use mature (48+ hour) uploads only, matching Python's `History.results()` evidence window; new uploads no longer distort format/topic/hour medians or score correlations.


## Follow-through batch — clipper, TTS cache, providers, YouTube and cross-posting

- Fixed multimodal clip selection's overlap check: it now compares candidate start/end intervals rather than accidentally treating the model score as the interval end. Candidate ranking still uses the model score.
- Fixed generated SRT output to contain actual line breaks rather than literal backslash-n text, and updated the clip-caption fixture to assert real SRT lines.
- Hardened the local TTS cache against zero-byte MP3 artifacts so an empty interrupted cache file is not treated as a successful cache hit. This does not yet keep Kokoro/Coqui models resident across separate Python subprocesses.
- Added bounded retries with exponential backoff for transient HTTP failures from multimodal vision providers (429, server errors and transport failures).
- YouTube uploads now log playlist-attachment failures with the provider response instead of silently discarding them; the successfully uploaded video remains successful.
- Instagram direct publishing now reports a still-processing Reel as `submitted` rather than incorrectly marking it failed at the polling deadline. Upload-Post idempotency keys now follow the Python reference's created-at/folder/platform identity.

These are source-level changes only. No Rust build, runtime publishing, or device verification was performed in this environment.


## Follow-through batch — remaining six parity areas

- **Visual library:** expanded the native Rust subject classifier with additional brain/neuron, breathing, organ, blood, muscle/skeleton, pathogen, ecosystem and circuitry subjects. The production local-asset route continues to call the Python Pillow asset library, preserving its richer artwork rather than silently replacing it with the simpler SVG preview.
- **Translations:** translated scene emphasis is now accepted only when each emphasis term actually appears in the translated narration/dialogue. Missing or source-language emphasis no longer leaks into the localized captions; original scene visuals, prompts, search queries and speaker metadata remain sourced from the original script.
- **Analytics/learning:** topic grouping now falls back from topic to subject and reports median engagement and average-view percentage, matching the Python learning snapshot. Score correlations now require five mature examples, and tracked view/retention counts include all uploads while comparisons remain maturity-gated.
- **Studio:** bounded the live jobs response to the same seven most-recent jobs used by Python Studio, and bounded job history to 100 entries. Removed a duplicated topic-key assignment in the generation request path.
- **CLI/configuration:** corrected the history command default to 25 entries and added a `stats --limit` argument to the Rust CLI. The stats request carries the limit for compatible service implementations.
- **Research/generation:** added the Python topic-source sensitive-event filter to Rust YouTube autocomplete phrase hygiene, preventing tragedy, crime and political-election phrases from entering ordinary search-topic suggestions.

These are implementation-level parity improvements. They do not establish that every Python feature is ported or that the Rust crate compiles; no build or device runtime certification was performed here.

## TTS/audio parity completion pass — 2026-12-11

- Replaced per-request Kokoro/Coqui Python subprocesses with one persistent, supervised JSON-lines worker shared by cloned SpeechEngine handles. The worker retains Kokoro pipelines by language and Coqui model instances by model ID, serializes inference, redirects model stdout away from its protocol, bounds requests, detects dead workers, and restarts after transport/process failures. Models therefore remain resident between synthesis calls until the engine is dropped or the worker exits.
- Restored Python's comma-separated voice-list selection semantics and disabled cache reuse for rotating voice lists. Cache identity now uses Python's exact ordered, unit-separator SHA-256 input and 32-character key prefix.
- Added explicit cache-access markers so least-recently-used eviction tracks cache hits, includes audio plus word/timing/access sidecars in size accounting, removes all sidecars together, and applies the configured size limit during periodic pruning.
- Coqui reports its selected model identifier as the voice label, matching Python; Kokoro keeps its language-specific voice selection. Local model output is still converted to the engine's standard MP3 artifact for the existing Rust render pipeline.
- Added source-level regression tests for cache-key width and voice-list selection. These changes were committed directly to rust-rewrite.
- No Rust build, test execution, local-model inference, or Android/Termux runtime verification is claimed. Local model packages and weights remain optional prerequisites and are not downloaded automatically.
## Second migration chunk — TTS and audio source-parity closeout

- Completed the source-level TTS/audio pass against `purffle_shorts/tts.py`: Edge websocket and CLI synthesis, OpenAI, ElevenLabs timestamped synthesis, Kokoro, Coqui, system and silent engines; bounded transient retries and timeouts; configured/default and alternate voices; per-line speaker synthesis and fallback; dialogue PCM normalization, silence trimming, 180 ms inter-line gaps, speaker timestamp offsets and fantasy timbre; native/aligned/anchored/estimated word timing; optional Whisper/OpenAI alignment; persistent local-model worker lifecycle; and Python-compatible voice-cache identity, rotating-voice exclusion, access tracking, size accounting and periodic LRU pruning.
- Added Rust regression tests for the Python-reference default voice IDs across representative languages, distinct second-speaker defaults, engine defaults and language-region normalization.
- Source-level implementation of this chunk is now closed. Remaining release checks are compilation, execution of the Rust unit tests, provider integration tests with real credentials, local Kokoro/Coqui package/model checks, and Android/Termux end-to-end audio/render validation. These have not been run in this environment; no runtime parity certification is claimed.


## Third migration chunk — media discovery and stock-search parity

- Expanded Rust adaptive search cleanup to remove Python's media stop words and presentation-only terms while stemming subject words before constructing narrower fallback queries.
- Added Python-equivalent Commons query expansions for astrocytes/neurons and microscopy, myelin/nerve fibres, brain illustration/anatomy/MRI, and black-hole imagery. These specialised Commons searches are attempted only after the exact provider searches return no candidates, preserving the normal fast path.
- Added a director-brief query extractor that strips visual-mode labels, reusable-character metadata and opening-hook boilerplate, then keeps the concrete first-shot subject/action phrase. Regression tests cover both the adaptive query variants and director prompt cleanup.
- Existing Rust stock selection already carries provider rank, alt/tag/slug/category/description evidence, uses relevance + framing + resolution + duration scoring, caches successful and empty searches, de-duplicates URLs, and supports Pexels/Pixabay/Commons. This pass closes the missing adaptive scientific/astronomy fallback behaviour; it does not certify all provider payload edge cases or end-to-end multi-scene visual equivalence.
- No Rust compiler or test runner was available in this editing session. The new regression tests are source additions only; compilation and runtime certification remain outstanding.


## Fourth migration chunk — Creative Director and rendering closeout

- Expanded deterministic format-native direction to explicitly cover auto-selected episodes, factual/evidence-led work, myth-vs-evidence, listicles and adventure progression. Long-form direction now explicitly requires chapter progression rather than stretching a Short template.
- Preserved the existing director's scene-level shot grammar, distinct framing/camera rhythm, human-made editorial prompts, stable character bible, animation-style selection, and user-facing director notes. The Rust preparation path applies and persists the plan before visual generation.
- Added `RenderScene.join_previous` (backward-compatible serde default) and populate it from both primary and translated shot timelines. Consecutive shots cut together within the same narration scene; scene boundaries retain the selected transition.
- Reworked the FFmpeg render graph to group same-scene shots before crossfading scene groups. Transition handles are added around group boundaries so crossfade overlap does not shorten the picture relative to the narration soundtrack. Android retains its existing safe hard-cut path.
- Added regression tests for format-specific director coverage, factual-vs-story treatment, same-scene shot grouping, and transition-duration preservation.
- The Rust renderer already includes FFmpeg normalization/cropping, camera motion, color grades, the 120-preset effect library, crossfades, subtitle/caption asset generation, timed overlays, chat/Reddit cards, progress bar, split/full background video, voice/music/SFX mixing, ducking and two-pass loudness normalization. The Rust renderer generates full-timeline ASS captions and uses the native FFmpeg filter graph for text/card overlays; the Python/Pillow overlay builder is not invoked.
- Not runtime-certified: no Rust compiler/test runner or FFmpeg render was run in this editing session. Provider/font/Pillow helper availability, actual output duration, visual parity, Android/Termux performance and every overlay type still require execution tests before switching the application entrypoint.

## Fifth migration chunk — Studio/API source-parity closeout

- Added the missing typed video-list query contract: case-insensitive title/subject/topic search, status/style/language filters, bounded limit and offset handling. The legacy `/api/videos` response remains a plain JSON array for existing clients.
- Added `GET /api/videos/page`, returning `items`, `total`, `offset`, `limit` and `has_more` without changing the legacy endpoint.
- Updated the Rust Studio Library to request 40 videos at a time, preserve status/search filters across page navigation, reset to the first page when filters change, and show previous/next controls plus total result count. Added responsive pager styling.
- Added a regression test for combined, case-insensitive video filters.
- Reviewed the Studio frontend's API path references against the Rust router; the referenced static endpoints are present, with parameterized job/video/idea/upload paths handled by route parameters.
- Still not certified: Rust compilation/tests, browser interaction on Android, very large-library performance, exact parity of every Python Studio payload/error envelope, and full edit/library workflow equivalence. The current work does not justify switching the production entrypoint. Python `main` remains untouched; no Actions workflows or PRs were added.

## Sixth migration chunk — publishing and analytics source-parity closeout

- Added detailed retention-sync results so YouTube Analytics HTTP errors, transport failures, invalid JSON and missing required report columns are retained per batch instead of being silently treated as a successful zero-update refresh.
- Wired retention warnings through the Stats refresh response, Growth Manager refresh report and background Creator Learning refresh. Growth Manager now displays the actual warning details, including channel-metric errors; Stats reports the number of updated videos and whether retention batches had warnings.
- Added a regression test that rejects retention reports missing any required video/retention metric column. Preserved the existing simple `sync_retention` API for other callers while Studio refresh flows use the detailed result.
- Fixed pending-publish retries so videos already uploaded/scheduled on YouTube can still be retried for failed or incomplete cross-post destinations. Existing successful per-platform results are retained and skipped on retry, avoiding duplicate posts to destinations already marked posted/scheduled/submitted/draft.
- Existing publishing path retains approval/private-only guards, YouTube OAuth refresh, resumable chunk upload with acknowledgement-based resume, quota-aware deferral, scheduled privacy handling, playlist/caption upload, direct Instagram Reels, Upload-Post cross-posting, idempotency keys, cancellation and per-network result persistence.
- Still not runtime-certified: Rust compilation/tests, real YouTube OAuth and Analytics scopes, live resumable uploads, actual scheduled publication, Meta/Upload-Post provider credentials, platform processing/publishing, and Android/Termux end-to-end verification. No external account actions were performed. Production entrypoint remains unchanged; Python `main` is untouched.
## Seventh migration chunk — CLI and MCP closeout

- Preserved the Rust CLI command surface for serving Studio, diagnostics/config, local history and ideas, generation/demo/drafting, clipping, planning, publishing, translation, Auto Creator, stats, YouTube auth, providers, voices and MCP stdio.
- Fixed `.env` / `--env-file` loading order so Clap's environment-backed host, port, MCP URL and token options see values from the selected environment file before argument parsing.
- Completed CLI-to-MCP argument normalization: `duration` and `duration_seconds`, singular and plural niche inputs, CSV or array publish times, and full Auto Creator overrides now reach the matching Studio API fields. `make_next` no longer discards the CLI Run overrides.
- Restored missing Make controls for clip jump cuts and zoom in the MCP schema and request mapping; CLI Make now forwards configured publish-time slots.
- Fixed idea-planning niche arrays for both CLI and MCP. Added bounded reusable-asset listing so MCP `limit` is honored by the Studio API.
- Added regression tests for duration aliases, niche formats, publish-time formats, Auto Creator override forwarding, MCP tool catalog and supported protocol versions.
- MCP remains a stdio JSON-RPC server with initialize/ping/tools-list/tools-call, protocol-version negotiation, typed tool definitions, authenticated Studio HTTP forwarding, long-running job polling and explicit publishing safeguards. MCP generation and clipping default to no upload even when the server's global UPLOAD setting is enabled; only an explicit upload=true or an explicit upload tool triggers publishing. The CLI Make command separately preserves its configured UPLOAD default unless --no-upload is supplied.
- Still not runtime-certified: Cargo build/tests, CLI help/argument parsing on Android/Termux, stdio interoperability with actual MCP clients, API token enforcement in a running service, and end-to-end command/provider integrations. Production entrypoint remains unchanged; Python `main` is untouched.

## Eighth migration chunk — final parity review and release decision

### Review scope

- Re-read the Rust crate manifest, module exports, CLI entrypoint, MCP tool catalogue/dispatch, Studio router, generation/audio/media/director/rendering, history, YouTube publishing, cross-posting, analytics, configuration and the accumulated Python-vs-Rust audit.
- Compared the Python package inventory (33 Python modules plus the web package) with the Rust source inventory (34 Rust source files). The Rust module names are not treated as one-to-one proof: pipeline, script, LLM, overlays, planner, TTS, topics, timing and utilities are distributed across Rust modules and adapters.
- Confirmed that the seven migration closeouts are recorded in this audit and that the work remains isolated to `rust-rewrite`. Python `main` remains the reference branch and has not been switched or overwritten.

### Final parity classification

| Area | Source status | Release status |
|---|---|---|
| Generation pipeline and quality gate | Core flow implemented; less-common metadata/timing and script/editorial edge cases remain | Runtime validation required |
| TTS/audio and word timing | Broad provider/cache/alignment source coverage | Provider and Android validation required |
| Media discovery and image routing | Multiple providers, ranking, fallback and local-artwork bridge | Native replacement and provider edge cases remain |
| Creative Director and rendering | Scene direction, grouped transitions, effects, captions and overlays implemented | Pixel/audio equivalence and real FFmpeg renders unverified |
| Clipper | Broad analysis, ranking, retiming, captions, framing and batch recovery implemented | Full end-to-end output equivalence unverified |
| Studio/API | Broad route/UI coverage, filtering and pagination | Payload/error and edit/library interaction parity remain |
| Publishing and analytics | YouTube, cross-post retry, retention diagnostics and growth/learning source paths | Live credentials, OAuth scopes, uploads and platform processing unverified |
| CLI/MCP | Broad command/tool coverage and argument/safety fixes | Parser, protocol interoperability and every optional-argument/error contract unverified |
| Settings and operations | All 111 Python settings have Rust configuration keys; doctor/notifications/process helpers exist | Validation, webhook, cancellation and path-resolution edge cases remain |

### Release blockers — do not promote the Rust entrypoint yet

1. **Build and tests:** run `cargo fmt --check`, `cargo check`, and `cargo test` against the actual Rust crate. These commands have not been executed in this editing environment, so compile correctness is not certified.
2. **Android/Termux build:** verify the supported Rust toolchain, bundled SQLite, FFmpeg/ffprobe discovery, Python/Pillow bridge, fonts, local TTS packages, file permissions and process cancellation on the target phone.
3. **Generation/render smoke test:** render representative Hybrid, Character Film and Long Form jobs, including translated output, dialogue, overlays, effects, background footage and a failed visual-provider fallback. Compare measured duration, A/V sync, captions and output quality with the Python reference.
4. **Clipper smoke test:** run transcript-backed and visual-only sources, multiple clip durations, face/centre crops, jump cuts, pause removal, captions and multi-clip partial failure; inspect the actual files.
5. **Provider and publishing tests:** verify real TTS/image/media providers, YouTube OAuth refresh/scopes, resumable upload recovery, scheduled/private uploads, quota deferral, Instagram and Upload-Post retries, and no-duplicate behaviour. Use private/test content and explicit approval.
6. **Studio/CLI/MCP contract tests:** compare every route and command against Python for request defaults, response fields, status codes, error envelopes, cancellation, pagination, approvals and publishing safeguards. Exercise MCP initialize, tools/list and tools/call with at least one real MCP client.
7. **Persistence and recovery:** test restart recovery for jobs, history, schedules, learning snapshots, caches, pending cross-posts and partial uploads; test malformed/old database records and missing optional dependencies.

### Final decision

- The seven source-implementation chunks and this eighth source-level parity review are recorded on `rust-rewrite`.
- This is **not** a declaration of complete Python feature parity or production readiness. The audit still records source-level gaps in the advanced script/planner/editorial behaviour, exact MCP/CLI optional-argument contracts, Studio edit/library workflows, optional Kokoro/Coqui neural-model runtimes, faster-whisper fallback and face-tracking fallback, and less-common provider/FFmpeg/utility edge cases.
- No compilation, unit-test execution, device run, rendered-output comparison, provider smoke test or real publishing test was performed here. Source-added tests are not counted as passing tests.
- **Release decision: HOLD.** Keep Python `main` as production. Do not switch the app entrypoint until the blockers above have been executed and resolved. No GitHub Actions workflows or PRs are required for this review.

## Eighth-chunk follow-through — concrete parity fixes

- Replaced the smaller Rust webhook implementation with Python-compatible Discord, Slack and generic JSON payload construction. Generic payloads preserve the original data and Python's override ordering. Added source regression tests for provider payloads, character-based truncation and generic field preservation.
- Changed webhook dispatch to a detached Tokio task with a 15-second request timeout. HTTP/transport failures are warning-only, and request errors do not print the webhook URL (which is a credential). A notification can no longer turn a completed render into a failed job or hold up its worker.
- Corrected channel/YPP analytics to use the same YouTube Analytics `creatorContentType` dimension and `VIDEO`/`SHORTS` filters as Python, and exact inclusive 365-day/90-day windows ending two days behind today. The subscriber lookup and Analytics reports now fail independently, preserving whichever metrics remain available.
- Persisted the channel growth/YPP metric snapshot under the `growth_metrics` history key from the Growth endpoint, matching Python's durable snapshot contract; per-video Stats and Learning Refresh remain separate.
- Growth Refresh now matches Python Studio.growth(refresh=true): it refreshes and persists only channel/YPP metrics and returns the planning note. Per-video public-stat and optional retention refreshes remain on the dedicated Stats/Learning endpoints.
- Fixed RSS/Atom topic ingestion to extract article URLs from both RSS text-content links and Atom self-closing `<link href="…"/>` elements, preferring alternate article links over feed/self links. Added tests for Atom, RSS, entity decoding and alternate-link preference.
- Source-level checks only: the new Rust tests were added but not executed because no Cargo/Rust compiler or connected Shellway device is available in this session. This does not remove the previously listed build, Android, rendering, provider, publishing or full API contract release blockers.


## Article and source-ingestion follow-through

- Replaced the Rust article-page flattening pass with Python-style editorial extraction: OpenGraph/Twitter title preference, page-title fallback with publisher suffix removal, readable heading/paragraph/list/blockquote blocks, removal of navigation and non-editorial chrome, duplicate-block suppression, and bounded output.
- Added Reddit post URL handling through the public per-post Atom feed, matching the Python path rather than attempting to parse Reddit's JavaScript-rendered HTML. Handles rate limiting with an actionable error, bounds feed size, extracts title/body, and strips the submitted-by footer.
- Added regression tests for OpenGraph metadata, editorial block extraction, duplicate suppression, and Reddit Atom parsing/error handling. These are source tests only; they have not been executed because this environment has no Rust toolchain.


## CLI and source-ingestion parity follow-through

- Auto Creator `run --count` now counts successful videos, not attempted jobs, matching Python `Studio.autopilot`. Failed batches no longer consume the requested success count; three consecutive empty batches stop the loop with a diagnostic, and `--once` still stops after one batch. Added pure regression tests for all three stop conditions.
- Completed the missing `run` CLI render overrides: Ken Burns disable, progress-bar disable, hook disable, watermark, music/voice/SFX volumes and CRF now reach the `make_next` request, matching the shared Python CLI generation options.
- Source tests added only; neither Rust formatting, compilation nor tests have been run in this environment.

- Article and Reddit source text now passes through a shared entity-decoding/HTML-fragment cleaner before prompt construction, so Atom `content type=html` bodies no longer retain escaped markup. Added a regression test for entity decoding and tag removal.


## Native clip-overlay implementation

- Replaced the Rust clipper's runtime call to `rust/scripts/build_overlays.py` with native Rust ASS generation. Word-level karaoke timing, caption grouping, configurable caption position/size/case, hook and end-CTA events are written directly by the Rust renderer and consumed by FFmpeg/libass.
- Removed the obsolete Python overlay helper from the Rust tree. The clipper now retains hook/CTA overlays even when no transcript captions are available.
- Added source regression tests for ASS word timing, escaping and centisecond timestamps. Execution is still pending an actual Rust toolchain and device run.

- Corrected the native narrator mascot overlay path: pose metadata now renders a distinct face/expression rather than falling through to a literal `mascot` text label.


## Native Edge TTS adapter

- Replaced the Edge TTS Python `edge_tts` subprocess with a Rust websocket client using the Edge speech synthesis protocol, request signature, SSML escaping, streamed MP3 frames and native WordBoundary metadata parsing. The adapter retains a bounded retry and synthesis timeout and writes output atomically.
- Added source tests for word-boundary timestamp conversion, signature shape and SSML escaping. Live service compatibility, network handshake, audio decoding and word-boundary completeness still require runtime testing.
- Other optional Python-only model adapters (Kokoro/Coqui and local Whisper alignment) remain separate parity gaps; this change does not claim those have been ported.


## Native Whisper.cpp alignment path

- Added an optional native `whisper-cli`/whisper.cpp alignment adapter ahead of the Python faster-whisper fallback. It uses only an already-present GGML model, requests full JSON, groups token timestamps into word timings, and never downloads weights. Explicit model paths and common local GGML paths are recognized.
- Updated the System Doctor to recognize the native whisper.cpp + model combination and to stop requiring the Python `edge_tts` package or Pillow for native Rust overlay rendering.
- Added source tests for token-to-word grouping and timestamp parsing. Device/runtime compatibility is still unverified; Rust transcription uses native whisper.cpp and OpenAI remote fallback, and no faster-whisper Python fallback is launched. Native Kokoro ONNX is now available when its local model/voice pack is present.


## Final native-runtime follow-through

- Removed the Python/Pillow clip-cover scoring script. Clip covers are now selected by FFmpeg's native `thumbnail` filter over a bounded sample of the finished clip.
- Replaced the Python/Pillow visual-preview path with the native Rust SVG renderer. Expanded the Rust subject-art library with native vector scenes for fire, ocean, mountain, forest, house/door/room, phone, letter/book, key, stairs and city, plus additional subject-specific shape families. Added source regression tests.
- Replaced the Python character-library generation/list bridge with the Rust asset library. Canonical reusable narrator characters are generated as local SVG files and indexed directly by Rust; added an asset-generation regression test.
- Replaced the `edge_tts.list_voices()` Python dependency with a curated Rust voice catalogue across English, Hindi, Spanish, French, German, Italian, Portuguese, Japanese, Korean, Chinese, Arabic, Russian, Bengali and Tamil.
- Removed the Python/Pillow overlay-builder invocation from the Rust renderer. Full-timeline captions are now emitted as timed ASS by Rust and rendered with FFmpeg/libass; overlay text/cards use the native FFmpeg filter graph. The legacy empty asset slots remain only as compatibility scaffolding and do not invoke Python.
- These are source changes and added tests, not passing test claims. The full `cargo fmt --check`, `cargo check`, and `cargo test` suite has still not been run in a Rust toolchain.

### Remaining Python/model-runtime dependencies that are not falsely marked as ported

- Kokoro uses native Rust ONNX inference when local model and voice packs are configured, with direct HTTP and Python compatibility fallbacks. Coqui still uses its Python model worker or a configured local HTTP endpoint; the Coqui model inference/tokenizer/runtime itself is not reimplemented in Rust.
- The Rust transcription path no longer launches faster-whisper Python, and face tracking now uses native Rust skin-region heuristics rather than an OpenCV Python bridge.
- The Rust Studio still includes Python compatibility probes for these optional runtimes. The Rust generation, rendering, visual asset, voice catalog, Edge speech and clip-cover paths no longer need the removed Pillow/edge_tts helper scripts.
- Live provider handshakes, local model inference, Android/Termux builds, FFmpeg renders, YouTube/Instagram publishing and Studio/MCP contract tests remain unverified until run on the target environment.

- The native Edge TTS voice-status endpoint no longer requires or probes the Python `edge_tts` package; it returns a curated multilingual Rust catalogue. Kokoro and Coqui remain explicitly reported as optional Python model runtimes.


## Port of the 13 newer `main` commits

- Ported the distinct shot-level composition briefs from Python's visual pipeline into Rust generation for both the first shot and additional cuts. Hybrid/default and other non-character scenes now use establishing, detail, action, top-down, consequence and alternate-perspective briefs; Character Film retains speaker/cast continuity-specific coverage.
- Added the separate per-video `resolution_quality` selector to the Rust Studio UI. `1080p` remains the default; `4k` doubles the selected aspect's width and height after aspect selection, and the resulting pixel dimensions are persisted in the video metadata.
- Ported persistent publishing visibility to the Auto Creator control and request payload. Visibility is stored separately from the per-video upload toggle and remains private by default.
- Added the asynchronous `/api/refresh` job to refresh video stats/retention, subscriber/YPP metrics and the creator-learning report in one pass. Channel, Growth and Learning UI refresh actions now use that unified job and refresh the active view on completion.
- Ported the clip editor multi-selector fix so all crop/style buttons update together. Upload byte progress was already surfaced by the Rust resumable-upload callback and job progress events, so no Python log-parsing bridge was needed.
- The Rust clip analysis already includes the multimodal storyboard selection path; it was verified in the existing source and retained.
- The Python `main` branch remains unchanged. These changes are source-level ports; they have not been compiled or exercised in a running Studio.

## Planner autocomplete limit parity

- Added an explicit YouTube autocomplete result limit to the shared Rust topic helper and set the planner path to ten phrases per niche, matching Python's `seo.search_phrases(..., limit=10)`. Other topic-generation callers retain the configured SEO keyword limit.

## Planner niche-selection parity

- Default planner runs now randomly sample up to three configured niches rather than always using the first three. The same sampled niche set feeds both the planning prompt and autocomplete research, while explicit niche inputs remain intact.
- Added regression coverage for bounded, unique sampling and empty/small niche lists. These tests are committed but have not been run in this environment.

## Native visual archetype expansion

- Expanded the native Rust SVG artwork library with distinct procedural scenes for laboratory glassware, desktop computers, open books, cave entrances, storms/lightning, animals and map routes. These no longer collapse into the shared generic symbol artwork used by the earlier Rust fallback.
- Added those subjects to the native non-trivial-art regression fixture so the Termux Cargo test suite exercises the new branches when run locally. Source-level only; formatting, compilation and raster output still need to be checked on the target toolchain.

## Metadata localization parity follow-through

- Added native Rust YouTube metadata localization for the configured `LOCALIZE_METADATA` language list. The helper deduplicates language codes, excludes the source language, requests a single structured translation response, validates returned codes, strips hashtags, removes surrounding quote punctuation, and enforces YouTube's 90-character localized-title limit.
- Localized title/description records are persisted with each source video and translated variant in the script metadata consumed by the YouTube upload-body builder. A metadata-translation/provider failure is warning-only and leaves the original-language upload intact, matching Python's non-fatal localization behaviour.
- This closes the previously listed metadata-localization source gap. It remains source-level only; provider output, upload payload acceptance and live YouTube localized metadata display still require runtime verification.


## Additional source-level parity fixes — 2026-12-24

- MCP now matches the Python reference make_short/draft_script duration and style schemas and the four supported aspect presets. The Python layout field is accepted alongside the Rust background_layout alias; omitted clip jump-cut/zoom settings now preserve configured defaults, explicit emoji overrides are honored, and listing videos no longer silently filters history to English. Added MCP catalogue/schema regression tests and verified the embedded tool catalogue parses as JSON.
- YouTube video-stat refresh now uses YOUTUBE_API_KEY when configured, avoiding an unnecessary OAuth requirement for public statistics, and uses the same latest-500-video window as Python. Retention sync respects LEARN_FROM_STATS.
- Rust creator learning now reads and writes Python's creator_learning_v1 and creator_manual_notes_v1 metadata keys as well as its Rust-native keys, preserving existing channel evidence and manual notes when moving between branches. Added a migration-compatibility regression test.
- Thompson-sampled style selection now uses Python's sample-standard-deviation denominator and 0.35 floor, with regression coverage. Cross-post caption hashtag boundaries now use Unicode word semantics, and the no-space truncation case matches Python.
- The Rust make --count command no longer imposes a Rust-only 20-video cap. These are source-level changes; no Cargo build, test suite, or live Android/Termux integration run is claimed.

- Configuration numeric handling now preserves signed parsed values long enough to apply Python-equivalent clamps for Script Doctor target score, review rounds, FPS and caption word count; batch controls are normalized consistently. Regression coverage was added for negative inputs. This remains source-level until the Rust tests are run.
- Creator-learning evidence now reads legacy Python video folder script.json and metadata.json files before falling back to Rust history metadata, preserving opening, ending, visual-coverage, asset-source and prompt evidence for existing Python-generated videos. A folder-artifact compatibility regression test was added.
- Creative evidence extraction now mirrors Python scene filtering, first/last narration selection, trimmed query/prompt snippets and 90-character topic excerpts, in addition to reading the original Python folder artifacts and preserving sorted asset-source evidence.
- The Rust MCP command now checks the configured Studio health endpoint and automatically starts the local Rust Studio service when a loopback endpoint is not already running, while remote endpoints still require an independently running service. Added loopback-only target parsing tests; runtime startup/interoperability remains unverified.
- The shared CLI-to-Studio runner now uses the same local health/startup path as MCP, so make/run/clip/plan/upload/auth/stats/provider/voice commands can launch a local engine on demand instead of requiring a separately started Studio process. Remote URLs remain remote-only. The CLI auth command continues to use POST to begin OAuth; auth-status remains GET.
- The standalone video-stats refresh now treats YouTube Analytics retention as optional: it only attempts retention when LEARN_FROM_STATS is enabled, records retention errors as warnings, and still returns successfully refreshed public view/like/comment statistics. This matches Python’s best-effort retention behavior.
- YouTube public-stat refresh now preserves successful earlier batches and returns their update count when a later batch fails, matching Python’s best-effort stop-on-error behavior. The Rust CLI stats command now prints the Python-style views/likes/score table plus retention-score correlation, format medians and local publish-hour signals instead of dumping the raw JSON report.
- Analytics calibration now applies Python-compatible ties-to-even rounding to Spearman correlations and the style/topic median engagement and retention percentages; regression coverage was added for positive and negative half-way values.
- Rust YouTube OAuth now accepts existing Python google-auth token.json files (token/expiry/scopes fields) as well as Rust-native token files, normalizes them on load, and preserves the refresh token for silent refresh. Added a compatibility round-trip regression test. Existing credentials.json remains required for refresh if the saved token does not carry client credentials.
- OAuth migration also preserves client_id, client_secret and token_uri embedded in Python google-auth token files, allowing an imported refresh token to refresh even if the separate client-secrets file is no longer at its configured path. New Rust OAuth tokens retain the same refresh metadata under owner-only token-file permissions.
- Default niche selection now deduplicates configured entries and uses the same topic-or-subject fallback and whitespace normalization as Python when avoiding recently used categories.
- Publishing-slot selection now chooses the earliest occurrence of an ambiguous local wall-clock time, matching Python ZoneInfo fold-zero behavior during autumn DST transitions. Public stats HTTP requests also have the same 20-second bounded timeout as the Python fetch path.
- YouTube upload payloads now read saved Python script.json artifacts for translated localizations and category/audience metadata, filter out the default language and empty localized titles, and omit the localizations API part when there are no valid translations. Regression coverage covers the localization filters.
- YPP 365-day and 90-day analytics windows now use the device’s local calendar date, matching Python date.today() rather than UTC near midnight.
- YouTube upload payloads now honor the saved script category_id and the explicit MADE_FOR_KIDS setting, rather than overriding those Python-configured values with Rust-only inferred defaults.
- Legacy creative-learning evidence now prefers the exact Python metadata.json visual_sources list and preserves its original order, falling back to Rust visuals[].source only for Rust-native metadata.
- Mature analytics now excludes records without view counts, matching Python History.results() and preventing unpublished/unsynced records from distorting format, topic and publish-hour calibration. Added a regression fixture for a mature-looking record with no views.
- The Rust channel dashboard now mirrors Python Studio.channel(): recent 1,000 view-synced records feed the top-100 video list and average-view-by-style table, while complete mature History.results() feed calibration. Average views use ties-to-even rounding.
- The GET Growth endpoint now returns the cached growth_metrics snapshot and planning note without network access, matching Python Studio.growth(refresh=false); POST Growth Refresh is the only growth route that fetches fresh YPP estimates.
- POST /api/stats now queues a cancellable Studio job and returns its job ID, matching Python Studio job lifecycle; MCP and CLI wait for the terminal result rather than holding the request open during up to 500-video synchronization.
- Learning Refresh and Refresh All now attempt Analytics retention independently of public-stat success whenever LEARN_FROM_STATS is enabled, matching Python sync_stats best-effort behavior even when one API surface is unavailable.
- Standalone CLI/MCP now falls back to the configured STUDIO_TOKEN when PURFFLE_ENGINE_TOKEN is not separately supplied, so the auto-started local engine and its API client use the same token.
- MCP make_short and draft_script now clamp explicit duration overrides to Python’s 10–170 second range while leaving absent overrides at the configured default; direct CLI/Studio long-form durations remain independent. Added boundary regression tests.
- The generation endpoint now preserves the MCP-specific 10-second minimum for make_short/draft_script without narrowing direct Studio/CLI long-form generation ranges.
- Learning migration now falls back to nonempty Python metadata when the Rust-native learning keys exist but contain only empty defaults, so an empty Rust snapshot cannot mask earlier creator evidence or manual notes.
- MCP list_videos now emits the same readable per-video text lines and empty-library message as Python, while draft_script returns pretty-printed script JSON rather than a compact wrapper. Regression coverage was added for the list output.
- MCP plan_ideas and upload_video now format successful results as the same readable per-item/per-destination text expected by Python clients; plan, list, draft and upload response formatting has regression coverage.
- MCP clip_video now preserves clip title/score/reason in job results and formats successful and failed clips with Python-style descriptions; regression coverage includes both paths.
- MCP make_short now returns a concise Python-style video summary with ID, status, file, duration, script score, warnings and queued upload/translation work rather than exposing the full job JSON. Regression coverage was added.
- Cloudflare image AUTO routing now includes the Python symbolic visual metaphor trigger alongside the existing hero, complex-action, simple-object and low-complexity scene phrase rules.
- OpenAI DALL·E image requests now match Python size selection, DALL·E 3 HD / DALL·E 2 standard quality, and b64_json response format; GPT-image reference edits remain on the image-edits endpoint with medium quality.
- OpenAI image generation and reference-edit prompts are no longer truncated at an arbitrary 4,000 characters; they are sent in full as in Python. Cloudflare’s provider-specific 2,048-character limit remains unchanged.
- Cloudflare image cache keys now use the exact prompt bytes (not a trimmed prompt), so only exact prompt/model/size matches are reused as in Python.
- Pollinations image generation again supports anonymous requests when no API key is configured, matching Python’s optional bearer-token behavior; a process-wide async mutex serializes requests to avoid parallel rate-limit collisions.
- YouTube question-topic discovery now uses Python’s six QUESTION_STARTS and four shuffled/rotated seeds per niche word, with the same generic-term exclusions; this removes extra Rust-only autocomplete queries that could skew topic ranking.

## Final focused parity fixes — 2026-12-24

- **Creative direction:** deterministic scene planning now calls the same concrete-subject-aware abstract-beat classifier as the Python director. Short narration about a real subject (for example, an octopus changing colour) no longer becomes a decorative gradient solely because the search query is empty; connective narration and genuinely abstract beats still can. Added a regression fixture.
- **MCP defaults:** duration alias resolution now ignores explicit JSON null values before falling back from `duration_seconds` to `duration`; `make_next` also copies the seconds alias when the primary duration key is present but null. Added regression coverage.
- **CLI/config defaults:** `make` and `clip` no longer send positive booleans merely because their negative switches were not supplied. Music, SFX, jump cuts, zoom, Ken Burns, progress bar, hook overlay and clip effects now inherit the configured Studio defaults unless the user explicitly disables them.
- These are source changes committed directly to `rust-rewrite`. The Rust toolchain is unavailable in this editing environment, so Cargo formatting, compilation and tests have not been run; they are not marked as verified.
