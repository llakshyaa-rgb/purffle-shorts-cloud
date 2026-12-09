//! End-to-end content planning and visual asset generation.
//! This module deliberately keeps AI providers replaceable and caches exact visual
//! requests so repeated jobs do not spend inference twice.
use anyhow::{Context, Result};
use reqwest::{header, Client};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{path::{Path, PathBuf}, sync::Arc, time::Duration};
use crate::{cache::ContentCache, config::EngineConfig, image_router, providers::{ChatMessage, ProviderClient, resolve_provider}, story::ScriptDocument};

#[derive(Clone)]
pub struct GenerationEngine {
    config: Arc<EngineConfig>,
    http: Client,
    llm: ProviderClient,
    cache: ContentCache,
}

#[derive(Clone, Debug, Deserialize)]
pub struct GenerateRequest {
    pub prompt: String,
    #[serde(default)] pub style: String,
    #[serde(default)] pub language: String,
    #[serde(default)] pub target_seconds: Option<u32>,
    #[serde(default)] pub generate_visuals: bool,
}

#[derive(Clone, Debug, Serialize)]
pub struct GeneratedProject {
    pub script: ScriptDocument,
    pub script_path: String,
    pub visuals: Vec<VisualAsset>,
    pub warnings: Vec<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct VisualAsset {
    pub scene: usize,
    pub model: String,
    pub path: String,
    pub cached: bool,
    pub prompt: String,
}

impl GenerationEngine {
    pub fn new(config: Arc<EngineConfig>) -> Result<Self> {
        let http = Client::builder()
            .connect_timeout(Duration::from_secs(12))
            .timeout(config.http_timeout())
            .pool_max_idle_per_host(8)
            .tcp_keepalive(Duration::from_secs(30))
            .build()?;
        let llm = ProviderClient::new(config.http_timeout(), 8)?;
        let cache = ContentCache::new(config.cache_dir.join("visuals"));
        Ok(Self { config, http, llm, cache })
    }

    pub async fn generate(&self, request: GenerateRequest) -> Result<GeneratedProject> {
        anyhow::ensure!(!request.prompt.trim().is_empty(), "prompt cannot be empty");
        let provider = resolve_provider(&self.config)?;
        let seconds = request.target_seconds.unwrap_or_else(|| self.config.number("TARGET_SECONDS").unwrap_or(40.0) as u32).clamp(15, 900);
        let language = if request.language.trim().is_empty() { self.config.string("LANGUAGE").unwrap_or("en") } else { &request.language };
        let style = if request.style.trim().is_empty() { self.config.string("SCRIPT_STYLE").unwrap_or("auto") } else { &request.style };
        let system = format!(
            "You are Purffle's senior short-form and long-form video writer, story editor, and visual director.              Create a complete production-ready video script in {language}, style {style}, target duration {seconds} seconds.              Output ONLY valid JSON with keys title, topic, style, language, description, hashtags (array), tags (array), scenes (array).              Every scene must have narration, dialogue, speaker, search_query, visual_prompt, duration.              Create a strong opening hook, escalating story beats, varied visual direction, natural transitions, and a satisfying payoff.              Visual prompts must describe a concrete filmable image, avoid text in image, and maintain a consistent recurring character when relevant.              Allocate durations that add up close to the target. Never return markdown fences."
        );
        let messages = [
            ChatMessage { role: "system".into(), content: system },
            ChatMessage { role: "user".into(), content: request.prompt.trim().to_owned() },
        ];
        let raw = self.llm.complete(&provider, &messages, self.config.number("LLM_TEMPERATURE").unwrap_or(0.85) as f32, 6000).await?;
        let cleaned = strip_fence(&raw);
        let script = ScriptDocument::from_json(&cleaned).context("AI script was not valid Purffle scene JSON")?;
        self.prepare_project(script, request.generate_visuals).await
    }

    /// Prepare an already-authored script without rewriting its content.
    pub async fn prepare_project(&self, script:ScriptDocument, generate_visuals:bool)->Result<GeneratedProject>{
        script.validate()?;
        let script_dir=PathBuf::from(self.config.string("OUTPUT_DIR").unwrap_or("output_videos")).join("projects");
        tokio::fs::create_dir_all(&script_dir).await?;
        let stamp=chrono::Utc::now().format("%Y%m%d-%H%M%S-%3f");
        let script_path=script_dir.join(format!("project-{stamp}.json"));
        script.save_atomic(&script_path)?;
        let mut visuals=Vec::new();
        let mut warnings=Vec::new();
        let shot_plan=crate::director::direct(&script);
        if generate_visuals{
            for(index,scene)in script.scenes.iter().enumerate(){
                let directed=shot_plan.get(index).and_then(|v|v.get("visual_prompt")).and_then(Value::as_str).unwrap_or("");
                let prompt=if !directed.trim().is_empty(){directed}else if scene.visual_prompt.trim().is_empty(){&scene.search_query}else{&scene.visual_prompt};
                if prompt.trim().is_empty(){continue;}
                match self.generate_image(prompt,index+1).await{
                    Ok(asset)=>visuals.push(asset),
                    Err(error)=>warnings.push(format!("Scene {} visual: {error:#}",index+1)),
                }
            }
        }
        Ok(GeneratedProject{script,script_path:script_path.display().to_string(),visuals,warnings})
    }

    async fn generate_image(&self, prompt: &str, scene: usize) -> Result<VisualAsset> {
        let decision = image_router::choose_model(prompt, &self.config.cloudflare_image_model);
        let (account, token) = self.config.cloudflare_credentials()?;
        let (width, height) = crate::config::parse_resolution(self.config.string("RESOLUTION").unwrap_or("1080x1920"));
        let model = decision.model;
        let key = ContentCache::key(&[
            model.as_bytes(), prompt.trim().as_bytes(), width.to_string().as_bytes(), height.to_string().as_bytes()
        ]);
        if let Some(path) = self.cache.get(&key, "png").await? {
            let manifest=json!({"scene":scene,"model":model,"prompt":prompt,"width":width,"height":height});
            let _=tokio::fs::write(path.with_extension("json"),serde_json::to_vec(&manifest)?).await;
            return Ok(VisualAsset { scene, model, path: path.display().to_string(), cached: true, prompt: prompt.to_owned() });
        }
        let url = format!("https://api.cloudflare.com/client/v4/accounts/{account}/ai/run/{model}");
        let response = self.http.post(url)
            .bearer_auth(token)
            .json(&json!({"prompt":prompt,"width":width,"height":height}))
            .send().await.context("Cloudflare image request failed")?;
        let status = response.status();
        let bytes = response.bytes().await?;
        anyhow::ensure!(status.is_success(), "Cloudflare image HTTP {status}: {}", String::from_utf8_lossy(&bytes).chars().take(500).collect::<String>());
        let image_bytes = decode_cloudflare_image(&bytes)?;
        let path = self.cache.put_bytes(&key, "png", &image_bytes).await?;
        let manifest=json!({"scene":scene,"model":model,"prompt":prompt});
        let _=tokio::fs::write(path.with_extension("json"),serde_json::to_vec(&manifest)?).await;
        Ok(VisualAsset { scene, model, path: path.display().to_string(), cached: false, prompt: prompt.to_owned() })
    }
}

fn strip_fence(input: &str) -> String {
    let trimmed = input.trim();
    let body = trimmed.strip_prefix("```json").or_else(|| trimmed.strip_prefix("```")).unwrap_or(trimmed);
    body.strip_suffix("```").unwrap_or(body).trim().to_owned()
}

fn decode_cloudflare_image(bytes: &[u8]) -> Result<Vec<u8>> {
    if bytes.starts_with(b"\x89PNG") || bytes.starts_with(b"\xff\xd8\xff") || bytes.starts_with(b"RIFF") {
        return Ok(bytes.to_vec());
    }
    let value: Value = serde_json::from_slice(bytes).context("Cloudflare image response was neither image bytes nor JSON")?;
    let encoded = value.pointer("/result/image").or_else(|| value.pointer("/result/data/0"))
        .and_then(Value::as_str).context("Cloudflare response did not contain result.image")?;
    use base64::Engine;
    let decoded = base64::engine::general_purpose::STANDARD.decode(encoded)
        .context("Cloudflare returned invalid base64 image data")?;
    anyhow::ensure!(!decoded.is_empty(), "Cloudflare returned an empty image");
    Ok(decoded)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn removes_json_fences() {
        assert_eq!(strip_fence("```json\n{\"x\":1}\n```"), "{\"x\":1}");
    }
    #[test] fn detects_raw_png() {
        assert!(decode_cloudflare_image(b"\x89PNG\r\n\x1a\n").is_ok());
    }
}
