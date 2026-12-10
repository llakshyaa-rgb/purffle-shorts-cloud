# Rust parity audit — Python reference vs `rust-rewrite`

Audit basis: repository tree and public function/type surfaces on the Python reference and the Rust branch. A matching filename or route is not treated as parity. This is a source-level audit, not a runtime certification.

## Implemented during this audit

- Added `rust/src/learning.rs`: persisted creator-learning snapshot, score calibration, Spearman score correlations, style/topic/publish-hour medians, saved script hook/ending evidence, higher/lower performer examples, and manual notes.
- Wired the learning snapshot into the Studio learning endpoint and refresh job.
- Improved YouTube autocomplete keyword selection with locale/region parameters, multi-seed discovery, de-duplication, and subject-word relevance filtering.

## Remaining parity gaps found

### Production and creative pipeline
- Python `pipeline.py` owns the complete topic → script → review → voice → footage → captions → render → checks → publishing → localization flow. Rust spreads this over generation/server modules, but there is no proven parity for all stage ordering, retry rules, script repair, media reuse, mature-video gates, or metadata side effects.
- Python `planner.py`, `script.py`, and `creative_director.py` have broader planning, script normalization/validation, format-specific writing, translation/localization, runtime fitting, cast and style rules. Rust has corresponding generation/story/director code, but no function-level equivalence audit has been completed.
- Python `doctor.py` diagnostics and its complete configuration checks are not yet demonstrated equivalent to Rust's doctor endpoint.
- Python `learning.py` is now partially ported. The snapshot/calibration work is present, but the full refresh lifecycle (public-stat sync, Analytics API retention sync, channel growth/YPP metrics, creative metadata inspection, and the exact Python prompt-note contract) still needs a full comparison.

### Clipper — major gap
- Python `clipper.py` (1,037 lines) includes native visual-frame feature extraction, native visual moment ranking, visual-context enrichment, prompt-based selection, transcript-aware ranking, scene snapping, filler-word handling, silence keep-ranges, synchronized retiming, zoom/crop planning and clip-batch orchestration.
- Rust `clip_analysis.rs` currently provides SRT parsing, whisper.cpp transcript extraction, a basic LLM semantic-start selector, and face-follow crop generation. The full native visual-analysis/ranking path and several clip-planning/editing behaviours remain unported or unproven.

### Media and visual asset system — major gap
- Python `media.py` (1,370 lines) includes Pexels/Pixabay/Commons search, source-specific ranking and relevance checks, adaptive search queries, media reuse/avoidance, local assets, image-generation providers (including Cloudflare routing), image prompt construction, character rendering, and a multi-scene visual orchestration layer.
- Rust `media.rs` is currently a compact stock-search/download adapter. `image_router.rs` only selects a model/complexity route; it is not by itself a full replacement for Python's visual router.
- Rust generation has some stock/Cloudflare/local-art paths, but the complete Python source set, provider fallbacks, prompt construction, relevance gates, adaptive reuse, local visual-library selection and multi-scene orchestration still require parity work.
- Python `asset_library.py` and `visual_library.py` do not have dedicated Rust modules. Character-asset bridging exists, but the broader asset-library indexing, metadata, deduplication, persistence and visual-library behaviours are not demonstrated equivalent.

### Analytics, learning and channel growth
- Python `analytics.py` includes public-stat synchronization, Analytics API average-view metrics, evidence-backed insights, Thompson-sampling format selection, Spearman calibration, timezone-aware publish-hour analysis, creative evidence extraction, and channel/YPP growth metrics.
- The new Rust learning module adds local calibration and script evidence, but Rust still needs parity for Thompson-sampling style choice, richer creative evidence and recommendations, live growth/YPP metrics, and the complete optional Analytics API refresh lifecycle.
- Rust's existing `analytics.rs` report remains materially smaller than Python's full analytics module.

### SEO and topic discovery
- Rust autocomplete relevance and locale handling were improved in this audit.
- Remaining: Python's full `search_phrases` and `question_topics` ranking rules, question-start diversity, stemming/subject overlap, sensitive/off-topic filtering parity, and planner integration.
- Topic-source coverage includes weighted niche/file/Trends/Wikipedia/Reddit/RSS/YouTube suggestions, but Python's article URL extraction and document parsing/context preparation need a direct behaviour-by-behaviour comparison with the Rust server's URL/file ingestion.

### Audio and captions
- Rust has multiple TTS adapters, caching, second-speaker defaults and word alignment, but the full Python `tts.py` lifecycle is not proven equivalent: voice selection/rate normalization, streaming paths, provider-specific retries, speaker fallback, line segmentation, exact pauses, and local model caching/lifecycle need further work.
- Rust captions are currently ASS/libass based. Python `PillowCaptions` provides custom per-word Pillow drawing, font fitting, parallel emphasis, automatic style/font selection, emoji handling and state animation. That exact renderer is still missing.
- Pillow overlay parity is partial: chat and several panel assets call Python builders when available, but the helper is not a self-contained Rust-native replacement and pixel parity is unverified.

### Publishing, notifications and operations
- Rust has YouTube OAuth/upload, caption upload, scheduling, analytics sync and cross-post adapters, but Python's quota handling, auth compatibility/migration, publish-slot selection, upload retry semantics, destination-specific response normalization and per-platform safeguards need complete comparison.
- Rust `crosspost.rs` has Instagram and Upload-Post relay paths; Python `crosspost.py` destination routing and platform-specific details require a full parity pass.
- Rust `notify.rs` is smaller than Python `notify.py`; webhook payload compatibility and failure handling need comparison.
- Rust MCP exposes fewer tool definitions than Python's MCP server. The full tool schemas, descriptions, result/error contracts and tool coverage still need parity.
- Rust CLI exposes core commands, but Python CLI has richer console progress, shared option aliases, output formatting and command-specific flags. Exact parser and behaviour parity remains open.
- Rust configuration defaults and aliases cover the main path, but the full Python settings surface, validation rules, path resolution and override semantics still need a key-by-key comparison.

### Studio UI and API
- The Rust Studio has a substantial API/UI port, but endpoint-by-endpoint payload compatibility, filtering, pagination, editing, library/asset browsing, upload controls, progress/log streaming, and mobile interactions have not been fully compared with Python `studio.py`.
- A route existing in Rust is not proof that its request/response schema or side effects match the Python route.

## Release blockers
- No Rust compiler was available in the editing environment; compilation and runtime success are not claimed.
- No full pixel comparison, provider smoke test, publishing test, or Android/Termux build has been completed here.
- Python `main` remains the reference and has not been modified. No GitHub Actions workflows or PRs are part of this migration.
