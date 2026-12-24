//! Full environment-backed Purffle settings snapshot.
//!
//! Mirrors the Python Settings surface while Rust subsystems are being ported.
//! Values are retained as typed JSON so Studio/CLI/provider modules can consume
//! the same configuration without silently dropping unknown future settings.

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::{collections::BTreeMap, env, path::PathBuf, time::Duration};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct EngineConfig {
    pub worker_limit: usize,
    pub http_timeout_secs: u64,
    pub cache_dir: PathBuf,
    pub cloudflare_account_id: Option<String>,
    pub cloudflare_api_token: Option<String>,
    pub cloudflare_image_model: String,
    pub bind_limit: usize,
    /// Canonical setting names mapped to typed values. Secrets are deliberately
    /// excluded from Debug output and from the public diagnostics endpoint.
    pub settings: BTreeMap<String, Value>,
}

impl EngineConfig {
    pub fn from_env() -> Result<Self> {
        let mut settings = defaults();
        // Match Python's eager numeric validation: invalid .env values should fail
        // once at startup instead of silently reverting to a default mid-job.
        let numeric:&[(&str,&[&str])]=&[
            ("TARGET_SECONDS",&[]),("VOICE_CACHE_LIMIT_MB",&[]),("LLM_TEMPERATURE",&[]),("SCRIPT_REVIEW_ROUNDS",&[]),("SCRIPT_TARGET_SCORE",&[]),
            ("FPS",&["SHORTS_FPS"]),("CRF",&[]),("TRANSITION_SECONDS",&[]),("MAX_SHOT_SECONDS",&[]),
            ("CLIP_MAX_PAUSE",&[]),("CAPTION_FONTSIZE",&["SHORTS_CAPTION_FONTSIZE"]),("CAPTION_MAX_WORDS",&[]),
            ("MUSIC_VOLUME",&["SHORTS_MUSIC_VOLUME"]),("LOUDNESS_LUFS",&[]),("SFX_VOLUME",&[]),
            ("YT_DAILY_LIMIT",&[]),("BATCH_SIZE",&["SHORTS_BATCH_SIZE"]),("BATCH_DELAY",&["SHORTS_BATCH_DELAY"]),("WORKERS",&[])
        ];
        for (key,aliases) in numeric{
            if let Some(raw)=first_env(key,aliases){
                let parsed=raw.parse::<f64>().with_context(||format!("{key}={raw:?} is not a valid number"))?;
                anyhow::ensure!(parsed.is_finite(),"{key}={raw:?} must be finite");
            }
        }
        // Canonical environment names and legacy aliases are intentionally
        // explicit: a typo must not silently alter a different setting.
        let aliases: &[(&str, &[&str])] = &[
            ("RESOLUTION", &["SHORTS_RESOLUTION"]),
            ("FPS", &["SHORTS_FPS"]),
            ("MUSIC_VOLUME", &["SHORTS_MUSIC_VOLUME"]),
            ("CAPTION_FONTSIZE", &["SHORTS_CAPTION_FONTSIZE"]),
            ("BATCH_SIZE", &["SHORTS_BATCH_SIZE"]),
            ("BATCH_DELAY", &["SHORTS_BATCH_DELAY"]),
            ("GOOGLE_CLIENT_SECRETS_FILE", &[]),
            ("ELEVENLABS_API_KEY", &["XI_API_KEY"]),
        ];
        for (key, aliases) in aliases {
            if let Some(value) = first_env(key, aliases) {
                settings.insert((*key).to_owned(), parse_value(key, &value));
            }
        }
        let keys: Vec<String> = settings.keys().cloned().collect();
        for key in keys {
            if let Some(value) = env::var(&key).ok().filter(|v| !v.trim().is_empty()) {
                settings.insert(key.clone(), parse_value(&key, &value));
            }
        }
        // Settings whose public Python names differ from their environment names.
        for (env_key, setting_key) in [
            ("SCRIPT_STYLE", "STYLE"),
            ("YT_PRIVACY", "PRIVACY"),
            ("YT_DAILY_LIMIT", "DAILY_UPLOAD_LIMIT"),
            ("YT_TOKEN_FILE", "TOKEN_FILE"),
            ("GOOGLE_CLIENT_SECRETS_FILE", "CLIENT_SECRETS"),
        ] {
            if let Ok(v) = env::var(env_key) {
                if !v.trim().is_empty() {
                    settings.insert(setting_key.into(), Value::String(v.trim().into()));
                }
            }
        }
        let resolution = string_setting(&settings, "RESOLUTION", "1080x1920");
        let aspect = env::var("ASPECT").unwrap_or_default();
        if !aspect.trim().is_empty() && env::var("RESOLUTION").is_err()
            && env::var("SHORTS_RESOLUTION").is_err() {
            let (w,h) = aspect_resolution(&aspect)
                .with_context(|| format!("ASPECT={aspect:?}: unsupported aspect preset"))?;
            settings.insert("RESOLUTION".into(), json!(format!("{w}x{h}")));
        } else {
            let (w,h) = parse_resolution(&resolution);
            settings.insert("RESOLUTION".into(), json!(format!("{w}x{h}")));
        }
        // Python treats END_CTA as a special optional string: an explicitly empty
        // environment value disables the end card, while an absent value keeps the default.
        if let Ok(value) = env::var("END_CTA") {
            settings.insert("END_CTA".into(), json!(value.trim()));
        }
        // Match Python's case normalization before validating providers and modes.
        for key in ["SCRIPT_STYLE","STYLE","LANGUAGE","LLM_PROVIDER","SCRIPT_REVIEW","TTS_ENGINE",
            "ALIGN","BACKGROUND_LAYOUT","TRANSITION","COLOR_GRADE","CAPTION_STYLE","CAPTION_POSITION",
            "YT_PRIVACY","PRIVACY","AUDIENCE_MODE"] {
            if let Some(value) = settings.get(key).and_then(Value::as_str).map(|v|v.to_ascii_lowercase()) {
                settings.insert(key.into(), json!(value));
            }
        }
        for key in ["TOPIC_SOURCES","LLM_FALLBACKS","VISUAL_SOURCES","PUBLISH_TO"] {
            if let Some(values) = settings.get_mut(key).and_then(Value::as_array_mut) {
                for value in values {
                    if let Some(s) = value.as_str() { *value = json!(s.to_ascii_lowercase()); }
                }
            }
        }
        let languages = settings.get("LOCALIZE_METADATA").and_then(Value::as_array)
            .map(|a|a.iter().filter_map(Value::as_str).filter(|v|valid_language_code(v))
                .map(str::to_owned).collect::<Vec<_>>()).unwrap_or_default();
        settings.insert("LOCALIZE_METADATA".into(), json!(languages));
        let rounds = signed_integer_setting(&settings,"SCRIPT_REVIEW_ROUNDS",1).clamp(1,4) as usize;
        settings.insert("SCRIPT_REVIEW_ROUNDS".into(),json!(rounds));
        let score = signed_integer_setting(&settings,"SCRIPT_TARGET_SCORE",80).clamp(0,100) as usize;
        settings.insert("SCRIPT_TARGET_SCORE".into(),json!(score));
        let batch_size = signed_integer_setting(&settings,"BATCH_SIZE",1).max(1) as usize;
        settings.insert("BATCH_SIZE".into(),json!(batch_size));
        let batch_delay = signed_integer_setting(&settings,"BATCH_DELAY",60).max(0) as usize;
        settings.insert("BATCH_DELAY".into(),json!(batch_delay));
        let caption_words = signed_integer_setting(&settings,"CAPTION_MAX_WORDS",4).max(1) as usize;
        settings.insert("CAPTION_MAX_WORDS".into(),json!(caption_words));
        let fps = signed_integer_setting(&settings,"FPS",30).max(1) as usize;
        settings.insert("FPS".into(),json!(fps));
        for key in ["MUSIC_VOLUME","SFX_VOLUME","TRANSITION_SECONDS","MAX_SHOT_SECONDS"] {
            if let Some(value) = settings.get(key).and_then(Value::as_f64) {
                settings.insert(key.into(),json!(value.max(0.0)));
            }
        }
        if let Some(value) = settings.get("CLIP_MAX_PAUSE").and_then(Value::as_f64) {
            settings.insert("CLIP_MAX_PAUSE".into(),json!(value.max(0.2)));
        }
        let visual_sources_explicit = env::var("VISUAL_SOURCES").map(|v| !v.trim().is_empty()).unwrap_or(false);
        let account = nonempty_env("CLOUDFLARE_ACCOUNT_ID");
        let token = nonempty_env("CLOUDFLARE_API_TOKEN");
        let mut sources = list_setting(&settings, "VISUAL_SOURCES");
        if !visual_sources_explicit && account.is_some() && token.is_some()
            && !sources.iter().any(|s| s == "cloudflare") {
            sources.push("cloudflare".into());
        }
        settings.insert("VISUAL_SOURCES".into(), json!(sources));
        let cloudflare_image_model = string_setting(&settings, "CLOUDFLARE_IMAGE_MODEL", "auto").to_ascii_lowercase();
        anyhow::ensure!(
            ["auto", "@cf/black-forest-labs/flux-1-schnell", "@cf/black-forest-labs/flux-2-klein-4b", "@cf/black-forest-labs/flux-2-dev"].contains(&cloudflare_image_model.as_str()),
            "Unsupported CLOUDFLARE_IMAGE_MODEL: {cloudflare_image_model}"
        );
        let publish_to = list_setting(&settings, "PUBLISH_TO");
        const PLATFORMS: &[&str] = &["youtube","tiktok","instagram","facebook","threads","x","linkedin","bluesky","pinterest"];
        let bad: Vec<_> = publish_to.iter().filter(|p| !PLATFORMS.contains(&p.as_str())).cloned().collect();
        anyhow::ensure!(bad.is_empty(), "PUBLISH_TO: unknown {} (choose from {})", bad.join(", "), PLATFORMS.join(", "));
        let tiktok_privacy = string_setting(&settings, "TIKTOK_PRIVACY", "").to_ascii_uppercase();
        const TIKTOK: &[&str] = &["PUBLIC_TO_EVERYONE","MUTUAL_FOLLOW_FRIENDS","FOLLOWER_OF_CREATOR","SELF_ONLY"];
        anyhow::ensure!(tiktok_privacy.is_empty() || TIKTOK.contains(&tiktok_privacy.as_str()),
            "TIKTOK_PRIVACY={tiktok_privacy:?}: choose one of {}", TIKTOK.join(", "));
        settings.insert("TIKTOK_PRIVACY".into(),json!(tiktok_privacy));
        let background_layout = string_setting(&settings, "BACKGROUND_LAYOUT", "full");
        anyhow::ensure!(background_layout == "full" || background_layout == "split",
            "BACKGROUND_LAYOUT={background_layout:?}: choose full or split");
        let review = string_setting(&settings, "SCRIPT_REVIEW", "rewrite").to_ascii_lowercase();
        let review = match review.as_str() { "off"|"score"|"rewrite" => review, "false"|"no"|"0" => "off".into(), "true" => "rewrite".into(), _ => "rewrite".into() };
        settings.insert("SCRIPT_REVIEW".into(), json!(review));
        let worker_limit = number_setting(&settings, "WORKERS", 1usize).clamp(1, 64);
        let http_timeout_secs = env_number("PURFFLE_HTTP_TIMEOUT", 90u64)?.clamp(5, 600);
        let bind_limit = env_number("PURFFLE_MAX_CONNECTIONS", 256usize)?.clamp(16, 4096);
        let cache_dir = env::var_os("PURFFLE_CACHE_DIR").map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(".purffle_assets/rust_cache"));
        Ok(Self {
            worker_limit, http_timeout_secs, cache_dir,
            cloudflare_account_id: account,
            cloudflare_api_token: token,
            cloudflare_image_model, bind_limit, settings,
        })
    }

    pub fn http_timeout(&self) -> Duration { Duration::from_secs(self.http_timeout_secs) }

    pub fn cloudflare_credentials(&self) -> Result<(&str, &str)> {
        let account = self.cloudflare_account_id.as_deref().context("CLOUDFLARE_ACCOUNT_ID is missing")?;
        let token = self.cloudflare_api_token.as_deref().context("CLOUDFLARE_API_TOKEN is missing")?;
        Ok((account, token))
    }

    pub fn value(&self, key: &str) -> Option<&Value> { self.settings.get(key) }
    pub fn string(&self, key: &str) -> Option<&str> { self.value(key).and_then(Value::as_str) }
    pub fn boolean(&self, key: &str) -> bool { self.value(key).and_then(Value::as_bool).unwrap_or(false) }
    pub fn number(&self, key: &str) -> Option<f64> { self.value(key).and_then(Value::as_f64) }
    pub fn list(&self, key: &str) -> Vec<String> {
        self.value(key).and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_str).map(str::to_owned).collect()).unwrap_or_default()
    }
    /// Safe settings for UI/doctor output. API keys and OAuth tokens are omitted.
    pub fn public_settings(&self) -> Map<String, Value> {
        fn is_secret_key(key: &str) -> bool {
            let key = key.to_ascii_uppercase();
            key.contains("API_KEY") || key.contains("ACCESS_TOKEN")
                || key.ends_with("_TOKEN") || key.contains("SECRET")
                || key.contains("PASSWORD") || key.contains("CREDENTIAL")
                || key.contains("AUTHORIZATION") || key == "STUDIO_TOKEN"
        }
        self.settings.iter().filter(|(k,_)| !is_secret_key(k))
            .map(|(k,v)|(k.clone(),v.clone())).collect()
    }
}

fn defaults() -> BTreeMap<String, Value> {
    let mut m = BTreeMap::new();
    let values = [
        ("NICHES",json!(["strange places and unusual travel stories","forgotten inventions and accidental discoveries","internet mysteries and digital culture","funny everyday misunderstandings and social situations","animal behavior and surprising encounters","unsolved puzzles and curious mysteries","mythology, folklore and legendary creatures","video game worlds, stories, lore and memorable characters","gaming mysteries, hidden secrets and hard-to-find easter eggs","funny gaming moments, player habits and relatable multiplayer chaos","game mechanics, unusual strategies and clever ways games work","gaming rivalries, boss fights and unforgettable quests","video game updates, launches and genuine community stories","game worlds, maps, abandoned places and environmental storytelling","gaming challenges, speedruns and extraordinary player achievements","alternate-history and imaginative what-if scenarios","unusual jobs and extraordinary people","lost cities, hidden places and abandoned locations","survival stories and unlikely escapes","weird food origins and unusual dishes","space exploration and strange planets","incredible engineering projects and design ideas","human achievements and personal comeback stories","strange historical coincidences and forgotten moments","psychological experiments and everyday behavior","nature, extreme animals and unusual ecosystems","fictional mini mysteries and adventure premises","sports moments, rivalries and unusual records","technology inventions that changed daily life","urban legends and the real stories behind them","small acts of kindness and unexpected friendships","mysterious objects and unexplained discoveries","creative experiments, challenges and clever tricks","ancient civilizations, myths and lost traditions","money oddities, business stories and strange products","cinema, animation and storytelling techniques","everyday objects with surprising origins"])),
        ("TOPIC_SOURCES",json!(["niche"])),("TOPICS_FILE",json!("topics.txt")),("TRENDS_GEO",json!("US")),
        ("SCRIPT_STYLE",json!("auto")),("LANGUAGE",json!("en")),("TARGET_SECONDS",json!(40)),
        ("CHANNEL_NAME",json!("PurffleStudios")),("AUDIENCE",json!("curious general audience")),
        ("MATURE_TONE",json!(false)),("RSS_FEEDS",json!([])),("ALSO_LANGUAGES",json!([])),
        ("LLM_PROVIDER",json!("auto")),("LLM_MODEL",json!("")),("LLM_BASE_URL",json!("")),("LLM_API_KEY",json!("")),
        ("LLM_FALLBACKS",json!([])),("LLM_TEMPERATURE",json!(0.9)),("ANTHROPIC_EFFORT",json!("")),
        ("SCRIPT_REVIEW",json!("rewrite")),("SCRIPT_REVIEW_ROUNDS",json!(1)),("SCRIPT_TARGET_SCORE",json!(80)),
        ("LEARN_FROM_STATS",json!(true)),("SEO_KEYWORDS",json!(true)),
        ("TTS_ENGINE",json!("edge")),("TTS_VOICE",json!("")),("TTS_VOICE_B",json!("")),("TTS_RATE",json!("+8%")),
        ("TTS_MODEL",json!("")),("KOKORO_TTS_URL",json!("")),("KOKORO_MODEL_PATH",json!("")),("KOKORO_VOICES_DIR",json!("")),("COQUI_TTS_URL",json!("")),("TTS_INSTRUCTIONS",json!("Energetic, curious storyteller voice for a YouTube Short. Natural pacing.")),
        ("ALIGN",json!("auto")),("ALIGNMENT_MODEL_PATH",json!("")),("VOICE_CACHE",json!(true)),("VOICE_CACHE_LIMIT_MB",json!(400)),("WHISPER_MODEL",json!("auto")),
        ("VISUAL_SOURCES",json!(["commons","pixabay","pexels"])),("MEDIA_DIR",json!("media")),
        ("IMAGE_MODEL",json!("gpt-image-1")),("VISUAL_STYLE",json!("cinematic, dramatic lighting, highly detailed, vertical composition")),
        ("PREFER_4K",json!(false)),("BACKGROUND_VIDEO",json!("")),("BACKGROUND_LAYOUT",json!("full")),
        ("RESOLUTION",json!("1080x1920")),("FPS",json!(30)),("VIDEO_ENCODER",json!("libx264")),("CRF",json!(21)),
        ("PRESET",json!("veryfast")),("TRANSITION",json!("random")),("TRANSITION_SECONDS",json!(0.35)),
        ("MAX_SHOT_SECONDS",json!(3.5)),("CLIP_JUMP_CUTS",json!(true)),("CLIP_MAX_PAUSE",json!(0.6)),
        ("CLIP_ZOOM",json!(true)),("COLOR_GRADE",json!("vivid")),("KEN_BURNS",json!(true)),
        ("PROGRESS_BAR",json!(true)),("HOOK_OVERLAY",json!(true)),("WATERMARK",json!("")),
        ("END_CTA",json!("Follow for more!")),("CAPTION_STYLE",json!("auto")),("CAPTION_POSITION",json!("center")),
        ("CAPTION_FONT",json!("")),("CAPTION_FONTSIZE",json!(0)),("CAPTION_MAX_WORDS",json!(4)),
        ("CAPTION_UPPERCASE",json!(true)),("CAPTION_EMPHASIS",json!(true)),("CAPTION_EMOJI",json!(true)),
        ("MUSIC_DIR",json!("music")),("MUSIC_FILE",json!("back.mp3")),("MUSIC_VOLUME",json!(0.14)),
        ("MUSIC_DUCKING",json!(true)),("LOUDNESS_LUFS",json!(-14.0)),("VOICE_ENHANCE",json!(true)),
        ("SOUND_EFFECTS",json!(true)),("SFX_VOLUME",json!(1.0)),
        ("UPLOAD",json!(true)),("YT_PRIVACY",json!("public")),("PUBLISH_TIMES",json!([])),("TIMEZONE",json!("")),
        ("YT_DAILY_LIMIT",json!(6)),("MADE_FOR_KIDS",json!(false)),("AUDIENCE_MODE",json!("auto")),
        ("SYNTHETIC_MEDIA",json!(true)),("PLAYLIST_ID",json!("")),("LOCALIZE_METADATA",json!([])),
        ("UPLOAD_CAPTIONS",json!(false)),("PUBLISH_TO",json!(["youtube"])),("UPLOAD_POST_API_KEY",json!("")),
        ("UPLOAD_POST_USER",json!("")),("TIKTOK_PRIVACY",json!("")),("INSTAGRAM_USER_ID",json!("")),
        ("INSTAGRAM_ACCESS_TOKEN",json!("")),("INSTAGRAM_API_VERSION",json!("v25.0")),
        ("GOOGLE_CLIENT_SECRETS_FILE",json!("credentials.json")),("YT_TOKEN_FILE",json!("token.json")),
        ("KEEP_VIDEOS",json!(false)),("CREDIT_FOOTAGE",json!(true)),("BATCH_SIZE",json!(1)),
        ("BATCH_DELAY",json!(60)),("WORKERS",json!(1)),("OUTPUT_DIR",json!("output_videos")),("DATA_DIR",json!("data")),
        ("OPENAI_API_KEY",json!("")),("PEXELS_API_KEY",json!("")),("PIXABAY_API_KEY",json!("")),
        ("ELEVENLABS_API_KEY",json!("")),("POLLINATIONS_API_KEY",json!("")),("CLOUDFLARE_ACCOUNT_ID",json!("")),
        ("CLOUDFLARE_API_TOKEN",json!("")),("CLOUDFLARE_IMAGE_MODEL",json!("auto")),
        ("YOUTUBE_API_KEY",json!("")),("NOTIFY_WEBHOOK",json!("")),("OFFLINE",json!(false)),
    ];
    for (k,v) in values { m.insert(k.into(),v); }
    m
}

fn valid_language_code(value:&str)->bool {
    let mut parts=value.split('-');
    let first=parts.next().unwrap_or("");
    if !(2..=3).contains(&first.len()) || !first.bytes().all(|b|b.is_ascii_lowercase()) { return false; }
    match parts.next() {
        None => true,
        Some(region) => (2..=4).contains(&region.len()) && region.bytes().all(|b|b.is_ascii_alphanumeric()) && parts.next().is_none(),
    }
}
fn first_env(key: &str, aliases: &[&str]) -> Option<String> {
    std::iter::once(key).chain(aliases.iter().copied())
        .find_map(|k| env::var(k).ok().filter(|v| !v.trim().is_empty()))
}
fn nonempty_env(key: &str) -> Option<String> { env::var(key).ok().filter(|v| !v.trim().is_empty()) }
fn parse_value(key: &str, raw: &str) -> Value {
    let s=raw.trim();
    if matches!(key,"NICHES"|"TOPIC_SOURCES"|"RSS_FEEDS"|"ALSO_LANGUAGES"|"LLM_FALLBACKS"|"VISUAL_SOURCES"|"PUBLISH_TIMES"|"LOCALIZE_METADATA"|"PUBLISH_TO") {
        return json!(s.replace(';',",").split(',').map(str::trim).filter(|x|!x.is_empty()).collect::<Vec<_>>());
    }
    if matches!(key,"MATURE_TONE"|"LEARN_FROM_STATS"|"SEO_KEYWORDS"|"VOICE_CACHE"|"PREFER_4K"|"CLIP_JUMP_CUTS"|"CLIP_ZOOM"|"KEN_BURNS"|"PROGRESS_BAR"|"HOOK_OVERLAY"|"CAPTION_UPPERCASE"|"CAPTION_EMPHASIS"|"CAPTION_EMOJI"|"MUSIC_DUCKING"|"VOICE_ENHANCE"|"SOUND_EFFECTS"|"UPLOAD"|"MADE_FOR_KIDS"|"SYNTHETIC_MEDIA"|"UPLOAD_CAPTIONS"|"KEEP_VIDEOS"|"CREDIT_FOOTAGE"|"OFFLINE") {
        return json!(matches!(s.to_ascii_lowercase().as_str(),"1"|"true"|"yes"|"y"|"on"));
    }
    if let Ok(v)=s.parse::<i64>() { return json!(v); }
    if let Ok(v)=s.parse::<f64>() { return json!(v); }
    Value::String(s.into())
}
fn string_setting(m:&BTreeMap<String,Value>,key:&str,default:&str)->String {
    m.get(key).and_then(Value::as_str).unwrap_or(default).to_owned()
}
fn list_setting(m:&BTreeMap<String,Value>,key:&str)->Vec<String> {
    m.get(key).and_then(Value::as_array).map(|a|a.iter().filter_map(Value::as_str).map(str::to_owned).collect()).unwrap_or_default()
}
fn number_setting<T:std::str::FromStr+Copy>(m:&BTreeMap<String,Value>,key:&str,default:T)->T {
    m.get(key).and_then(Value::as_i64).and_then(|n|n.to_string().parse().ok())
        .or_else(||m.get(key).and_then(Value::as_f64).and_then(|n|n.to_string().parse().ok())
            .or_else(||m.get(key).and_then(Value::as_f64).and_then(|n|n.trunc().to_string().parse().ok())))
        .unwrap_or(default)
}
fn signed_integer_setting(m:&BTreeMap<String,Value>,key:&str,default:i64)->i64{
 m.get(key).and_then(|v|v.as_i64().or_else(||v.as_f64().filter(|n|n.is_finite()).map(|n|n.trunc() as i64))).unwrap_or(default)
}
fn env_number<T:std::str::FromStr+Copy>(key:&str,default:T)->Result<T> where T::Err:std::fmt::Display {
    match env::var(key) { Ok(v)=>v.parse().map_err(|e|anyhow::anyhow!("{key} must be a valid number: {e}")),Err(_)=>Ok(default) }
}
pub fn aspect_resolution(aspect:&str)->Option<(u32,u32)> {
    match aspect.trim().replace('x',":").replace('/',":").as_str() {
        "9:16"=>Some((1080,1920)),"16:9"=>Some((1920,1080)),"1:1"=>Some((1080,1080)),
        "4:5"=>Some((1080,1350)),"2:3"=>Some((1080,1620)),"3:2"=>Some((1620,1080)),
        "3:4"=>Some((1080,1440)),"21:9"=>Some((1920,822)),_=>None
    }
}
/// Resolve the per-video aspect ratio first, then apply the independent 1080p/4K export multiplier.
pub fn export_resolution(aspect:Option<&str>,base:&str,quality:&str)->(u32,u32){
 let (w,h)=match aspect.unwrap_or(""){
  "16:9"=>(1920,1080),"1:1"=>(1080,1080),"4:5"=>(1080,1350),"2:3"=>(1080,1620),
  "3:2"=>(1620,1080),"3:4"=>(1080,1440),"21:9"=>(1920,823),_=>(parse_resolution(base))
 };
 // libx264/yuv420p requires even dimensions; 21:9's 823px reference height is floored by one.
 let w=w-w%2;let h=h-h%2;
 if quality.eq_ignore_ascii_case("4k"){(w.saturating_mul(2),h.saturating_mul(2))}else{(w,h)}
}

pub fn parse_resolution(value:&str)->(u32,u32) {
    let parts:Vec<_>=value.to_ascii_lowercase().replace(' ',"").split('x').map(str::to_owned).collect();
    if parts.len()!=2 {return (1080,1920);}
    match (parts[0].parse::<u32>(),parts[1].parse::<u32>()) {
        (Ok(w),Ok(h)) if w>0&&h>0 => (w-w%2,h-h%2),_ => (1080,1920)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn integer_settings_truncate_decimal_env_values(){
        let mut map=defaults();map.insert("FPS".into(),json!(29.9));
        assert_eq!(number_setting(&map,"FPS",30u32),29);
    }
    #[test] fn signed_settings_preserve_negative_values_for_python_clamping(){
        let mut map=defaults();map.insert("SCRIPT_TARGET_SCORE".into(),json!(-1));
        map.insert("FPS".into(),json!(-3));map.insert("CAPTION_MAX_WORDS".into(),json!(-2));
        assert_eq!(signed_integer_setting(&map,"SCRIPT_TARGET_SCORE",80),-1);
        assert_eq!(signed_integer_setting(&map,"FPS",30),-3);
        assert_eq!(signed_integer_setting(&map,"CAPTION_MAX_WORDS",4),-2);
    }
    #[test] fn language_codes_match_python_localization_filter(){
        assert!(valid_language_code("en"));
        assert!(valid_language_code("zh-Hant"));
        assert!(!valid_language_code("english"));
        assert!(!valid_language_code("en-US-extra"));
    }
    #[test] fn aspect_presets_match_python_defaults(){assert_eq!(aspect_resolution("9:16"),Some((1080,1920)));assert_eq!(aspect_resolution("16/9"),Some((1920,1080)));}
    #[test] fn resolution_is_even(){assert_eq!(parse_resolution("1081x1921"),(1080,1920));}
 #[test] fn per_video_export_quality_scales_after_aspect_selection(){
  assert_eq!(export_resolution(Some("9:16"),"1080x1920","1080p"),(1080,1920));
  assert_eq!(export_resolution(Some("9:16"),"1080x1920","4k"),(2160,3840));
  assert_eq!(export_resolution(Some("16:9"),"1080x1920","4k"),(3840,2160));
  assert_eq!(export_resolution(Some("1:1"),"1080x1920","4K"),(2160,2160));
  assert_eq!(export_resolution(None,"1920x1080","1080p"),(1920,1080));
  assert_eq!(export_resolution(None,"1920x1080","4k"),(3840,2160));
  assert_eq!(export_resolution(Some("21:9"),"1080x1920","1080p"),(1920,822));
  assert_eq!(export_resolution(Some("21:9"),"1080x1920","4k"),(3840,1644));
 }
    #[test] fn list_parser_accepts_semicolons(){assert_eq!(parse_value("NICHES","one; two,three"),json!(["one","two","three"]));}
    #[test] fn boolean_parser_is_case_insensitive(){assert_eq!(parse_value("UPLOAD","YES"),json!(true));}
    #[test] fn secrets_are_not_exposed(){
        let mut c=EngineConfig{worker_limit:1,http_timeout_secs:90,cache_dir:PathBuf::new(),cloudflare_account_id:None,cloudflare_api_token:None,cloudflare_image_model:"auto".into(),bind_limit:256,settings:defaults()};
        for key in ["OPENAI_API_KEY","POLLINATIONS_API_KEY","GOOGLE_CLIENT_SECRET","INSTAGRAM_ACCESS_TOKEN","CUSTOM_PASSWORD","STUDIO_TOKEN","UPLOAD_POST_API_KEY"] {
            c.settings.insert(key.into(),json!("never expose"));
        }
        let public=c.public_settings();
        for key in ["OPENAI_API_KEY","GOOGLE_CLIENT_SECRET","INSTAGRAM_ACCESS_TOKEN","CUSTOM_PASSWORD","STUDIO_TOKEN","UPLOAD_POST_API_KEY"] {
            assert!(!public.contains_key(key), "{key} leaked into public settings");
        }
        assert!(public.contains_key("LANGUAGE"));
    }
}
