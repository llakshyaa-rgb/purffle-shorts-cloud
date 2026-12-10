//! End-to-end content planning and visual asset generation.
//! This module deliberately keeps AI providers replaceable and caches exact visual
//! requests so repeated jobs do not spend inference twice.
use anyhow::{Context, Result};
use reqwest::{header, Client};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{path::{Path, PathBuf}, sync::Arc, time::Duration};
use crate::{cache::ContentCache, config::EngineConfig, image_router, media::{MediaClient,MediaSearch}, providers::{ChatMessage, ProviderClient, resolve_provider}, story::ScriptDocument};

#[derive(Clone)]
pub struct GenerationEngine {
    config: Arc<EngineConfig>,
    http: Client,
    llm: ProviderClient,
    cache: ContentCache,
    media: MediaClient,
}

#[derive(Clone, Debug, Deserialize)]
pub struct GenerateRequest {
    pub prompt: String,
    #[serde(default)] pub style: String,
    #[serde(default)] pub language: String,
    #[serde(default)] pub target_seconds: Option<u32>,
    #[serde(default)] pub generate_visuals: bool,
    #[serde(default)] pub avoid_media_ids: Vec<String>,
    #[serde(default)] pub offline_demo: bool,
    #[serde(default)] pub skip_review: bool,
    #[serde(default)] pub provider_override: Option<String>,
    #[serde(default)] pub model_override: Option<String>,
    #[serde(default)] pub visual_sources: Vec<String>,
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
    #[serde(default)] pub is_image: bool,
    #[serde(default)] pub media_key: String,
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
        let media = MediaClient::new(config.http_timeout())?;
        Ok(Self { config, http, llm, cache, media })
    }

    pub async fn generate(&self, request: GenerateRequest) -> Result<GeneratedProject> {
        anyhow::ensure!(!request.prompt.trim().is_empty(), "prompt cannot be empty");
        let seconds = request.target_seconds.unwrap_or_else(|| self.config.number("TARGET_SECONDS").unwrap_or(40.0) as u32).clamp(15, 900);
        let language = if request.language.trim().is_empty() { self.config.string("LANGUAGE").unwrap_or("en") } else { &request.language };
        let style = if request.style.trim().is_empty() { self.config.string("SCRIPT_STYLE").unwrap_or("auto") } else { &request.style };
        let style_guidance = style_guidance(style);
        if self.config.boolean("OFFLINE") || request.offline_demo {
            let script = offline_demo(&request.prompt, style, language, seconds)?;
            let mut project = self.prepare_project_with_options(script,request.generate_visuals,&[],&request.visual_sources,true).await?;
            project.warnings.push("Offline demo mode: generated a clearly-labelled structural demo script and local procedural visuals without external AI, image, or media requests. It contains no researched factual claims.".into());
            return Ok(project);
        }
        let mut provider_config=(*self.config).clone();
        if let Some(name)=request.provider_override.as_deref().filter(|v|!v.trim().is_empty()){
            provider_config.settings.insert("LLM_PROVIDER".into(),json!(name.trim().to_ascii_lowercase()));
        }
        if let Some(model)=request.model_override.as_deref().filter(|v|!v.trim().is_empty()){
            provider_config.settings.insert("LLM_MODEL".into(),json!(model.trim()));
        }
        let provider = resolve_provider(&provider_config)?;
        let fantasy_rules = if style.eq_ignore_ascii_case("fantasy") { crate::fantasy::production_rules(&request.prompt) } else { String::new() };
        let system = format!(
            "You are Purffle's senior short-form and long-form video writer, story editor, and visual director. \
             Create a complete production-ready video script in {language}, style {style}, target duration {seconds} seconds. \
             FORMAT RULES: {style_guidance} {fantasy_rules} \
             Output ONLY valid JSON with keys title, topic, style, language, description, hashtags (array), tags (array), scenes (array), and optional overlays (array). overlays are sparse timed visual elements: kind callout/chat/reddit/creator_panel/number_badge/emoji; fields text, secondary, body, start, duration, position, accent. Use them only when they add clarity or personality; do not cover the subject or captions, and never add one to every scene. \
             Every scene must have narration, dialogue, speaker, search_query, visual_prompt, duration. \
             For dialogue, fantasy and chat formats, preserve distinct speaker turns in dialogue/speaker fields and do not flatten all characters into one narrator. \
             For factual formats, never invent statistics, studies, quotations or sources; qualify uncertain claims. For news, avoid presenting stale information as current. \
             Create a strong opening hook, escalating story beats, varied visual direction, natural transitions, and a satisfying payoff. \
             Visual prompts must describe a concrete filmable image, avoid text in image, and maintain a consistent recurring character when relevant. \
             Allocate durations that add up close to the target. Never return markdown fences."
        );
        let seo_keywords=if self.config.boolean("SEO_KEYWORDS"){crate::topic::youtube_keywords(&request.prompt,&self.config).await}else{Vec::new()};
        let user_prompt=if seo_keywords.is_empty(){request.prompt.trim().to_owned()}else{
            format!("{}\n\n{}",request.prompt.trim(),crate::seo::keyword_block(&seo_keywords))
        };
        let messages = [
            ChatMessage { role: "system".into(), content: system },
            ChatMessage { role: "user".into(), content: user_prompt },
        ];
        let raw = self.llm.complete_with_fallback(&provider_config, &provider, &messages, self.config.number("LLM_TEMPERATURE").unwrap_or(0.85) as f32, 6000).await?;
        let cleaned = strip_fence(&raw);
        let mut script = ScriptDocument::from_json(&cleaned).context("AI script was not valid Purffle scene JSON")?;
        script.normalize(&request.prompt,style,language,seconds)?;
        let lint_checks=crate::script_doctor::attach_lint(&mut script,seconds);

        // Script Doctor is deliberately non-blocking: a provider/review failure never
        // turns a usable first draft into a failed generation job.
        let review_mode = if request.skip_review{"off".to_owned()}else{self.config.string("SCRIPT_REVIEW").unwrap_or("rewrite").to_ascii_lowercase()};
        if review_mode != "off" {
            let review_system = "You are Script Doctor. Evaluate the supplied video script on hook, curiosity, pacing, specificity, payoff and factual accuracy. Consider the supplied automatic checks, but treat them as advisory rather than hard requirements; ignore false positives and never force an awkward rewrite just to satisfy a check. Return ONLY JSON: {draft_score:0-100, draft_rubric:{hook,curiosity,pacing,specificity,clarity,visuals,payoff,accuracy,voice}, feedback:[short strings], rewrite_score:0-100, rewrite_rubric:{hook,curiosity,pacing,specificity,clarity,visuals,payoff,accuracy,voice}, rewrite:{title,topic,style,language,description,hashtags,tags,scenes}}. The rewrite must preserve the requested format and language, fix only real weaknesses, keep the target duration, and never invent facts. If no meaningful improvement is possible, set rewrite to null. Scores must reflect the actual supplied and rewritten scripts.";
            let review_messages = [
                ChatMessage { role: "system".into(), content: review_system.into() },
                ChatMessage { role: "user".into(), content: format!(
                    "Requested format: {style}. Target duration: {seconds} seconds. Automatic advisory checks (do not treat as mandatory):\n{}\nEvaluate this script:\n{}",
                    lint_checks.iter().map(|v|format!("- {v}")).collect::<Vec<_>>().join("\n"),
                    serde_json::to_string(&script)?
                ) },
            ];
            match self.llm.complete_with_fallback(&provider_config, &provider, &review_messages, 0.25, 6500).await {
                Ok(review_raw) => {
                    let review_clean = strip_fence(&review_raw);
                    if let Ok(review) = serde_json::from_str::<Value>(&review_clean) {
                        let draft_score = review["draft_score"].as_u64().map(|v|v.min(100)).or_else(||crate::script_doctor::rubric_score(&review["draft_rubric"]).map(u64::from)).unwrap_or(0);
                        let rewrite_score = review["rewrite_score"].as_u64().map(|v|v.min(100)).or_else(||crate::script_doctor::rubric_score(&review["rewrite_rubric"]).map(u64::from)).unwrap_or(0);
                        if review_mode == "rewrite" && rewrite_score >= draft_score && !review["rewrite"].is_null() {
                            if let Ok(candidate) = serde_json::from_value::<ScriptDocument>(review["rewrite"].clone()) {
                                if candidate.validate().is_ok() && candidate.scenes.len() <= 1000 {
                                    script = candidate;
                                }
                            }
                        }
                        script.extra.insert("script_doctor".into(), json!({
                            "draft_score":draft_score,"rewrite_score":rewrite_score,
                            "feedback":review["feedback"],"draft_rubric":review["draft_rubric"],"rewrite_rubric":review["rewrite_rubric"],
                            "advisory_checks":lint_checks,"rewrite_kept":review_mode=="rewrite" && rewrite_score>=draft_score && !review["rewrite"].is_null()
                        }));
                    }
                }
                Err(error) => tracing::warn!("Script Doctor unavailable; keeping original draft: {error:#}"),
            }
        }
        if script.style.trim().is_empty(){script.style=style.to_owned();}
        if script.language.trim().is_empty(){script.language=language.to_owned();}
        if script.topic.trim().is_empty(){script.topic=request.prompt.chars().take(500).collect();}
        if !seo_keywords.is_empty(){script.extra.insert("seo_keywords".into(),json!(seo_keywords));}
        let final_lint=crate::script_doctor::attach_lint(&mut script,seconds);
        if !final_lint.is_empty(){script.extra.insert("script_lint".into(),json!(final_lint));}
        let localize=self.config.list("LOCALIZE_METADATA");
        if !localize.is_empty(){
            let prompt=format!("Translate only this YouTube title and description into these language codes: {}. Return ONLY JSON {{\"items\":[{{\"language\":\"code\",\"title\":\"translated title\",\"description\":\"translated description\"}}]}}. Preserve names, numbers and factual meaning. Input: {{\"title\":{},\"description\":{}}}",
                localize.join(", "),serde_json::to_string(&script.title)?,serde_json::to_string(&script.description)?);
            let messages=[ChatMessage{role:"system".into(),content:"You are a native-level YouTube metadata localizer. Return valid JSON only.".into()},
                ChatMessage{role:"user".into(),content:prompt}];
            match self.llm.complete_with_fallback(&provider_config,&provider,&messages,0.25,1800).await{
                Ok(raw)=>{if let Ok(value)=serde_json::from_str::<Value>(&strip_fence(&raw)){
                    if let Some(items)=value["items"].as_array(){
                        let clean=items.iter().filter_map(|item|{
                            let language=item["language"].as_str()?.trim();
                            let title=item["title"].as_str()?.trim();
                            let description=item["description"].as_str()?.trim();
                            if language.is_empty()||title.is_empty(){None}else{Some(json!({"language":language,"title":title.chars().take(100).collect::<String>(),"description":description.chars().take(4900).collect::<String>()}))}
                        }).collect::<Vec<_>>();
                        if !clean.is_empty(){script.extra.insert("localizations".into(),json!(clean));}
                    }
                }},
                Err(error)=>tracing::warn!("Optional metadata localization skipped: {error:#}")
            }
        }
        self.prepare_project_with_options(script, request.generate_visuals, &request.avoid_media_ids, &request.visual_sources, false).await
    }

    /// Prepare an already-authored script without rewriting its content.
    pub async fn prepare_project(&self,script:ScriptDocument,generate_visuals:bool)->Result<GeneratedProject>{
        self.prepare_project_with_options(script,generate_visuals,&[],&[],false).await
    }
    pub async fn prepare_project_offline(&self,script:ScriptDocument,generate_visuals:bool)->Result<GeneratedProject>{
        self.prepare_project_with_options(script,generate_visuals,&[],&[],true).await
    }

    pub async fn prepare_project_with_options(&self,mut script:ScriptDocument,generate_visuals:bool,avoid_media_ids:&[String],visual_sources:&[String],offline:bool)->Result<GeneratedProject>{
        let target=self.config.number("TARGET_SECONDS").unwrap_or(40.0).clamp(1.0,900.0) as u32;
        let subject=if script.topic.trim().is_empty(){script.title.clone()}else{script.topic.clone()};
        let style=if script.style.trim().is_empty(){self.config.string("SCRIPT_STYLE").unwrap_or("hybrid").to_owned()}else{script.style.clone()};
        let language=if script.language.trim().is_empty(){self.config.string("LANGUAGE").unwrap_or("en").to_owned()}else{script.language.clone()};
        script.normalize(&subject,&style,&language,target)?;
        let checks=crate::script_doctor::attach_lint(&mut script,target);
        if !checks.is_empty(){script.extra.insert("script_lint".into(),json!(checks));}
        let script_dir=PathBuf::from(self.config.string("OUTPUT_DIR").unwrap_or("output_videos")).join("projects");
        tokio::fs::create_dir_all(&script_dir).await?;
        let stamp=chrono::Utc::now().format("%Y%m%d-%H%M%S-%3f");
        let script_path=script_dir.join(format!("project-{stamp}.json"));
        script.save_atomic(&script_path)?;
        let mut visuals=Vec::new();
        let mut warnings=Vec::new();
        let shot_plan=crate::director::direct(&script);
        if generate_visuals{
            let mut used_media_in_job=std::collections::HashSet::<String>::new();
            for(index,scene)in script.scenes.iter().enumerate(){
                let directed=shot_plan.get(index).and_then(|v|v.get("visual_prompt")).and_then(Value::as_str).unwrap_or("");
                let prompt=if !directed.trim().is_empty(){directed}else if scene.visual_prompt.trim().is_empty(){&scene.search_query}else{&scene.visual_prompt};
                if prompt.trim().is_empty(){continue;}
                let visual_mode=shot_plan.get(index).and_then(|v|v.get("visual_mode")).and_then(Value::as_str).unwrap_or("");
                let local_assets=self.config.string("LOCAL_ASSET_LIBRARY").map(|v|v.eq_ignore_ascii_case("true")).unwrap_or(true);
                let local_requested=visual_sources.iter().any(|v|v.eq_ignore_ascii_case("local"));
                let character=shot_plan.get(index).and_then(|v|v.get("character")).and_then(Value::as_str).filter(|v|*v!="none").unwrap_or("");
                let style_key=if character.is_empty(){script.style.as_str()}else{character};
                let local_first=visual_sources.first().is_some_and(|v|v.eq_ignore_ascii_case("local"))||matches!(visual_mode,"illustration"|"diagram");
                let local=||self.generate_local_visual(&scene.search_query,prompt,index+1,if matches!(visual_mode,"illustration"|"diagram"){visual_mode}else{"illustration"},style_key);
                let mut remote=||self.generate_remote_visual(&scene.search_query,prompt,index+1,avoid_media_ids,visual_sources,&mut used_media_in_job);
                let visual=if offline{
                    self.generate_offline_visual(prompt,index+1).await
                }else if local_assets&&local_first{
                    match local().await{Ok(asset)=>Ok(asset),Err(local_error)=>remote().await
                        .map_err(|remote_error|anyhow::anyhow!("local artwork failed ({local_error:#}); remote visual fallback failed ({remote_error:#})"))}
                }else if local_assets&&local_requested{
                    match remote().await{Ok(asset)=>Ok(asset),Err(remote_error)=>local().await
                        .map_err(|local_error|anyhow::anyhow!("remote visual failed ({remote_error:#}); local artwork fallback failed ({local_error:#})"))}
                }else{remote().await}
                match visual {
                    Ok(asset)=>visuals.push(asset),
                    Err(error)=>warnings.push(format!("Scene {} visual: {error:#}",index+1)),
                }
            }
        }
        Ok(GeneratedProject{script,script_path:script_path.display().to_string(),visuals,warnings})
    }



    async fn generate_remote_visual(&self,search_query:&str,prompt:&str,scene:usize,avoid:&[String],sources:&[String],used:&mut std::collections::HashSet<String>)->Result<VisualAsset>{
        let allow_stock=sources.is_empty()||sources.iter().any(|v|["pexels","pixabay","commons","wikimedia"].contains(&v.to_ascii_lowercase().as_str()));
        let allow_cloudflare=sources.is_empty()||sources.iter().any(|v|v.eq_ignore_ascii_case("cloudflare"));
        let allow_openai=sources.iter().any(|v|v.eq_ignore_ascii_case("openai"));
        let allow_pollinations=sources.iter().any(|v|v.eq_ignore_ascii_case("pollinations"));
        let allow_vivago=sources.iter().any(|v|v.eq_ignore_ascii_case("vivago"));
        anyhow::ensure!(allow_stock||allow_cloudflare||allow_openai||allow_pollinations||allow_vivago,
            "No supported remote visual source is enabled. Select cloudflare, openai, pollinations, vivago, pexels, pixabay or commons.");
        let ai_allowed=allow_openai||allow_pollinations||allow_vivago;
        if !allow_stock&&!allow_cloudflare{return self.generate_ai_visual(prompt,scene,allow_openai,allow_vivago,allow_pollinations).await;}
        if allow_stock&&!allow_cloudflare&&!ai_allowed{
            return self.generate_stock_visual(search_query,prompt,scene,avoid,sources,used).await;
        }
        if allow_cloudflare&&!allow_stock&&!ai_allowed{return self.generate_image(prompt,scene).await;}
        let decision=image_router::choose_model(prompt,&self.config.cloudflare_image_model);
        let prefer_stock=allow_stock&&self.config.cloudflare_image_model=="auto"&&decision.complexity==image_router::VisualComplexity::Standard;
        if prefer_stock{
            match self.generate_stock_visual(search_query,prompt,scene,avoid,sources,used).await{
                Ok(asset)=>Ok(asset),
                Err(stock_error)=>{
                    let image=self.generate_cloudflare_or_ai(prompt,scene,allow_cloudflare,allow_openai,allow_vivago,allow_pollinations).await;
                    image.map_err(|image_error|anyhow::anyhow!("stock search failed ({stock_error:#}); image fallback failed ({image_error:#})"))
                }
            }
        }else{
            let image=self.generate_cloudflare_or_ai(prompt,scene,allow_cloudflare,allow_openai,allow_vivago,allow_pollinations).await;
            match image{
                Ok(asset)=>Ok(asset),
                Err(image_error) if allow_stock=>self.generate_stock_visual(search_query,prompt,scene,avoid,sources,used).await
                    .map_err(|stock_error|anyhow::anyhow!("image generation failed ({image_error:#}); stock fallback failed ({stock_error:#})")),
                Err(error)=>Err(error),
            }
        }
    }

    async fn generate_cloudflare_or_ai(&self,prompt:&str,scene:usize,cloudflare:bool,openai:bool,vivago:bool,pollinations:bool)->Result<VisualAsset>{
        if cloudflare{
            match self.generate_image(prompt,scene).await{
                Ok(asset)=>Ok(asset),
                Err(cloudflare_error) if openai||vivago||pollinations=>self.generate_ai_visual(prompt,scene,openai,vivago,pollinations).await
                    .map_err(|fallback_error|anyhow::anyhow!("Cloudflare image failed ({cloudflare_error:#}); AI fallback failed ({fallback_error:#})")),
                Err(error)=>Err(error),
            }
        }else{self.generate_ai_visual(prompt,scene,openai,vivago,pollinations).await}
    }

    async fn generate_ai_visual(&self,prompt:&str,scene:usize,openai:bool,vivago:bool,pollinations:bool)->Result<VisualAsset>{
        let mut errors=Vec::new();
        if openai{match self.generate_openai_image(prompt,scene).await{Ok(v)=>return Ok(v),Err(e)=>errors.push(format!("OpenAI: {e:#}"))}}
        if vivago{match self.generate_vivago_image(prompt,scene).await{Ok(v)=>return Ok(v),Err(e)=>errors.push(format!("Vivago: {e:#}"))}}
        if pollinations{match self.generate_pollinations_image(prompt,scene).await{Ok(v)=>return Ok(v),Err(e)=>errors.push(format!("Pollinations: {e:#}"))}}
        anyhow::bail!("all selected AI image providers failed: {}",errors.join("; "))
    }

    async fn generate_local_visual(&self,query:&str,prompt:&str,scene:usize,mode:&str,style_key:&str)->Result<VisualAsset>{
        let root=PathBuf::from(self.config.string("MEDIA_DIR").unwrap_or("media")).join(".purffle_assets");
        tokio::fs::create_dir_all(&root).await?;
        let (width,height)=crate::config::parse_resolution(self.config.string("RESOLUTION").unwrap_or("1080x1920"));
        let py=r#"import json,sys
from pathlib import Path
sys.path.insert(0,str(Path.cwd().parent))
from purffle_shorts.asset_library import get_or_create_asset,ensure_character_collection
root=Path(sys.argv[1])
if sys.argv[8].startswith("purffle_"): ensure_character_collection(root,int(sys.argv[4]),int(sys.argv[5]))
asset=get_or_create_asset(root,sys.argv[2],sys.argv[3],int(sys.argv[4]),int(sys.argv[5]),int(sys.argv[6]),sys.argv[7],sys.argv[8])
print(json.dumps({"path":str(asset["path"]),"id":asset["id"],"visual_type":asset["visual_type"]}))
"#;
        let mut last_error=String::new();
        for python in ["python3","python"]{
            match tokio::process::Command::new(python).arg("-c").arg(py).arg(&root).arg(if query.trim().is_empty(){prompt}else{query})
                .arg(prompt).arg(width.to_string()).arg(height.to_string()).arg(scene.to_string()).arg(mode).arg(style_key).output().await{
                Ok(output) if output.status.success()=>{
                    let value:Value=serde_json::from_slice(&output.stdout).context("local asset library returned invalid JSON")?;
                    let path=PathBuf::from(value["path"].as_str().context("local asset path missing")?);
                    anyhow::ensure!(path.extension().and_then(|v|v.to_str())==Some("png")&&path.is_file(),"local asset library did not create a PNG");
                    return Ok(VisualAsset{scene,model:format!("local:{mode}"),path:path.display().to_string(),cached:false,is_image:true,media_key:String::new(),prompt:prompt.to_owned()});
                }
                Ok(output)=>{last_error=String::from_utf8_lossy(&output.stderr).chars().take(400).collect();break;}
                Err(error)=>last_error=error.to_string(),
            }
        }
        anyhow::bail!("Python/Pillow asset library unavailable: {last_error}")
    }

    async fn generate_offline_visual(&self,prompt:&str,scene:usize)->Result<VisualAsset>{
        let directory=PathBuf::from(self.config.string("OUTPUT_DIR").unwrap_or("output_videos")).join("assets").join("offline-demo");
        tokio::fs::create_dir_all(&directory).await?;
        let key=ContentCache::key(&[prompt.as_bytes()]);
        let path=directory.join(format!("scene-{scene}-{}.ppm",&key[..12]));
        if tokio::fs::metadata(&path).await.is_err(){
            let width=360usize;let height=640usize;
            let seed=key.as_bytes();
            let base=[u8::from_str_radix(&key[0..2],16).unwrap_or(35),u8::from_str_radix(&key[2..4],16).unwrap_or(65),u8::from_str_radix(&key[4..6],16).unwrap_or(100)];
            let accent=[u8::from_str_radix(&key[6..8],16).unwrap_or(80),u8::from_str_radix(&key[8..10],16).unwrap_or(130),u8::from_str_radix(&key[10..12],16).unwrap_or(180)];
            let mut bytes=format!("P6\n{width} {height}\n255\n").into_bytes();
            for y in 0..height{
                for x in 0..width{
                    let nx=x as f64/width as f64;let ny=y as f64/height as f64;
                    let dx=nx-(0.35+(seed[0] as f64/255.0)*0.3);let dy=ny-(0.32+(seed[1] as f64/255.0)*0.35);
                    let glow=(1.0-(dx*dx*2.2+dy*dy*1.3).sqrt()).clamp(0.0,1.0);
                    let stripe=if ((nx*7.0+ny*3.0+seed[2] as f64/255.0).sin()>0.94){0.10}else{0.0};
                    for channel in 0..3{
                        let v=base[channel] as f64*(0.38+0.42*ny)+accent[channel] as f64*(0.30*glow+stripe);
                        bytes.push(v.clamp(0.0,255.0) as u8);
                    }
                }
            }
            tokio::fs::write(&path,bytes).await?;
        }
        Ok(VisualAsset{scene,model:"offline-procedural".into(),path:path.display().to_string(),cached:true,is_image:true,media_key:String::new(),prompt:prompt.to_owned()})
    }

    async fn generate_stock_visual(&self, search_query:&str, prompt:&str, scene:usize, avoid:&[String], sources:&[String], used_in_job:&mut std::collections::HashSet<String>)->Result<VisualAsset>{
        let query=if search_query.trim().is_empty(){prompt}else{search_query};
        anyhow::ensure!(!query.trim().is_empty(),"scene has no stock-media search query");
        let results=self.media.search(MediaSearch{query:query.trim().to_owned(),kind:"video".into(),orientation:"portrait".into(),limit:12,sources:sources.to_vec()}).await?;
        let selected=results.iter().filter(|item|{
            let key=format!("{}:{}",item.source,item.id);
            !avoid.contains(&key)&&!used_in_job.contains(&key)
        }).min_by_key(|item|match item.source.as_str(){"pexels"=>0,"pixabay"=>1,"commons"=>2,_=>3}).cloned()
            .or_else(||results.iter().min_by_key(|item|match item.source.as_str(){"pexels"=>0,"pixabay"=>1,"commons"=>2,_=>3}).cloned())
            .context("no matching stock footage found from Pexels, Pixabay or Wikimedia Commons")?;
        let media_key=format!("{}:{}",selected.source,selected.id);
        used_in_job.insert(media_key.clone());
        let directory=PathBuf::from(self.config.string("OUTPUT_DIR").unwrap_or("output_videos")).join("assets");
        let path=self.media.download(&selected.url,&directory).await?;
        let is_image=!path.extension().and_then(|v|v.to_str()).is_some_and(|v|v.eq_ignore_ascii_case("mp4"));
        let model=format!("stock:{}",selected.source);
        let manifest=json!({"scene":scene,"model":model,"prompt":prompt,"query":query,"source":selected.source,
            "media_key":media_key,"attribution":selected.attribution,"width":selected.width,"height":selected.height,"is_image":is_image});
        let _=tokio::fs::write(path.with_extension("json"),serde_json::to_vec(&manifest)?).await;
        Ok(VisualAsset{scene,model,path:path.display().to_string(),cached:false,is_image,media_key,prompt:prompt.to_owned()})
    }

    async fn generate_openai_image(&self,prompt:&str,scene:usize)->Result<VisualAsset>{
        let key=self.config.string("OPENAI_API_KEY").context("OPENAI_API_KEY is required for the OpenAI image source")?;
        let model=self.config.string("IMAGE_MODEL").unwrap_or("gpt-image-1");
        let (width,height)=crate::config::parse_resolution(self.config.string("RESOLUTION").unwrap_or("1080x1920"));
        let size=if width>height{"1536x1024"}else if height>width{"1024x1536"}else{"1024x1024"};
        let cache_key=ContentCache::key(&[b"openai-image",model.as_bytes(),prompt.as_bytes(),size.as_bytes()]);
        if let Some(path)=self.cache.get(&cache_key,"png").await?{
            return Ok(VisualAsset{scene,model:format!("openai:{model}"),path:path.display().to_string(),cached:true,is_image:true,media_key:String::new(),prompt:prompt.to_owned()});
        }
        let response=self.http.post("https://api.openai.com/v1/images/generations").bearer_auth(key)
            .json(&json!({"model":model,"prompt":prompt.chars().take(4000).collect::<String>(),"n":1,"size":size,"quality":"medium"}))
            .send().await.context("OpenAI image request failed")?;
        let status=response.status();let body:Value=response.json().await.context("OpenAI image response was not JSON")?;
        anyhow::ensure!(status.is_success(),"OpenAI image HTTP {status}: {}",body.to_string().chars().take(500).collect::<String>());
        let item=body["data"].as_array().and_then(|v|v.first()).context("OpenAI image response contained no data item")?;
        let bytes=if let Some(encoded)=item["b64_json"].as_str(){base64::Engine::decode(&base64::engine::general_purpose::STANDARD,encoded)?}
            else if let Some(url)=item["url"].as_str(){self.http.get(url).send().await?.error_for_status()?.bytes().await?.to_vec()}
            else{anyhow::bail!("OpenAI image response contained neither b64_json nor url")};
        anyhow::ensure!(!bytes.is_empty(),"OpenAI returned an empty image");
        let path=self.cache.put_bytes(&cache_key,"png",&bytes).await?;
        let _=tokio::fs::write(path.with_extension("json"),serde_json::to_vec(&json!({"scene":scene,"model":model,"prompt":prompt,"width":width,"height":height}))).await;
        Ok(VisualAsset{scene,model:format!("openai:{model}"),path:path.display().to_string(),cached:false,is_image:true,media_key:String::new(),prompt:prompt.to_owned()})
    }

    async fn generate_vivago_image(&self,prompt:&str,scene:usize)->Result<VisualAsset>{
        let token=self.config.string("VIVAGO_API_KEY").context("VIVAGO_API_KEY is required for the Vivago image source")?;
        let version=self.config.string("VIVAGO_IMAGE_VERSION").unwrap_or("v1.0-fast");
        let resolution=self.config.string("VIVAGO_IMAGE_RESOLUTION").unwrap_or("832*1248");
        let cache_key=ContentCache::key(&[b"vivago-image",version.as_bytes(),resolution.as_bytes(),prompt.as_bytes()]);
        if let Some(path)=self.cache.get(&cache_key,"png").await?{
            return Ok(VisualAsset{scene,model:format!("vivago:{version}"),path:path.display().to_string(),cached:true,is_image:true,media_key:String::new(),prompt:prompt.to_owned()});
        }
        let request_id=format!("purffle-{}-{}-{}",std::process::id(),chrono::Utc::now().timestamp_nanos_opt().unwrap_or_default(),scene);
        let response=self.http.post("https://www.vivago.ai/api-pub/gw/v3/image/txt2img/async").bearer_auth(token)
            .json(&json!({"prompt":prompt,"negative_prompt":"","img_count":1,"version":version,"resolution":resolution,"request_id":request_id}))
            .timeout(Duration::from_secs(30)).send().await.context("Vivago image submission failed")?;
        let status=response.status();let payload:Value=response.json().await.context("Vivago image submission returned invalid JSON")?;
        anyhow::ensure!(status.is_success()&&payload["code"].as_i64()==Some(0),"Vivago image submission failed (HTTP {status}): {}",payload["message"].as_str().unwrap_or("unknown provider error"));
        let task_id=payload.pointer("/result/task_id").and_then(Value::as_str).context("Vivago response omitted task_id")?.to_owned();
        let deadline=tokio::time::Instant::now()+Duration::from_secs(120);
        loop{
            if tokio::time::Instant::now()>=deadline{anyhow::bail!("Vivago image task {task_id} timed out after 120 seconds");}
            tokio::time::sleep(Duration::from_secs(2)).await;
            let request_id=format!("purffle-result-{}-{}",chrono::Utc::now().timestamp_nanos_opt().unwrap_or_default(),scene);
            let response=self.http.get("https://www.vivago.ai/api-pub/gw/v3/image/txt2img/async/results").bearer_auth(token)
                .query(&[("task_id",task_id.as_str()),("request_id",request_id.as_str())]).timeout(Duration::from_secs(20)).send().await?;
            let status=response.status();let result:Value=response.json().await.context("Vivago image result returned invalid JSON")?;
            anyhow::ensure!(status.is_success()&&result["code"].as_i64()==Some(0),"Vivago image result failed (HTTP {status}): {}",result["message"].as_str().unwrap_or("unknown provider error"));
            let tasks=result.pointer("/result/sub_task_results").and_then(Value::as_array).cloned().unwrap_or_default();
            if let Some(url)=tasks.iter().find(|v|v["task_status"].as_i64()==Some(1)).and_then(|v|v["image"].as_str()){
                let bytes=self.http.get(url).timeout(Duration::from_secs(60)).send().await?.error_for_status()?.bytes().await?;
                anyhow::ensure!(!bytes.is_empty(),"Vivago returned an empty image");
                let path=self.cache.put_bytes(&cache_key,"png",&bytes).await?;
                let _=tokio::fs::write(path.with_extension("json"),serde_json::to_vec(&json!({"scene":scene,"model":format!("vivago:{version}"),"prompt":prompt}))).await;
                return Ok(VisualAsset{scene,model:format!("vivago:{version}"),path:path.display().to_string(),cached:false,is_image:true,media_key:String::new(),prompt:prompt.to_owned()});
            }
            if tasks.iter().any(|v|matches!(v["task_status"].as_i64(),Some(3|4))){anyhow::bail!("Vivago image generation failed or was rejected");}
        }
    }

    async fn generate_pollinations_image(&self,prompt:&str,scene:usize)->Result<VisualAsset>{
        let key=self.config.string("POLLINATIONS_API_KEY").filter(|v|!v.trim().is_empty())
            .context("Pollinations anonymous requests are heavily rate-limited; configure POLLINATIONS_API_KEY or choose another image source")?;
        let (width,height)=crate::config::parse_resolution(self.config.string("RESOLUTION").unwrap_or("1080x1920"));
        let scale=(896.0_f64/(width.max(height).max(1) as f64)).min(1.0);
        let w=(((width as f64*scale/64.0).round() as u32)*64).max(512);
        let h=(((height as f64*scale/64.0).round() as u32)*64).max(512);
        let seed=(chrono::Utc::now().timestamp_nanos_opt().unwrap_or_default().unsigned_abs() as u64^scene as u64)%1_000_000_000+1;
        let url=format!("https://image.pollinations.ai/prompt/{}?width={w}&height={h}&nologo=true&model=flux&seed={seed}",percent_encode(&prompt.chars().take(900).collect::<String>()));
        let cache_key=ContentCache::key(&[b"pollinations",prompt.as_bytes(),w.to_string().as_bytes(),h.to_string().as_bytes()]);
        if let Some(path)=self.cache.get(&cache_key,"png").await?{
            return Ok(VisualAsset{scene,model:"pollinations:flux".into(),path:path.display().to_string(),cached:true,is_image:true,media_key:String::new(),prompt:prompt.to_owned()});
        }
        let request=self.http.get(url).bearer_auth(key);
        let response=request.timeout(Duration::from_secs(180)).send().await.context("Pollinations image request failed")?;
        let status=response.status();let bytes=response.bytes().await?;
        anyhow::ensure!(status.is_success(),"Pollinations image HTTP {status}: {}",String::from_utf8_lossy(&bytes).chars().take(300).collect::<String>());
        anyhow::ensure!(!bytes.is_empty(),"Pollinations returned an empty image");
        let path=self.cache.put_bytes(&cache_key,"png",&bytes).await?;
        let _=tokio::fs::write(path.with_extension("json"),serde_json::to_vec(&json!({"scene":scene,"model":"pollinations:flux","prompt":prompt,"width":w,"height":h}))).await;
        Ok(VisualAsset{scene,model:"pollinations:flux".into(),path:path.display().to_string(),cached:false,is_image:true,media_key:String::new(),prompt:prompt.to_owned()})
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
            return Ok(VisualAsset { scene, model, path: path.display().to_string(), cached: true, is_image:true, media_key:String::new(), prompt: prompt.to_owned() });
        }
        let url = format!("https://api.cloudflare.com/client/v4/accounts/{account}/ai/run/{model}");
        // Match the Workers AI endpoint contracts: FLUX.1 Schnell accepts JSON prompt/steps only;
        // FLUX.2 Klein and Dev require multipart/form-data even for text-only prompts.
        let scale=(896.0_f64/(width.max(height).max(1) as f64)).min(1.0);
        let image_width=(((width as f64*scale/64.0).round() as u32)*64).max(512).min(1920);
        let image_height=(((height as f64*scale/64.0).round() as u32)*64).max(512).min(1920);
        let request=if model.ends_with("flux-1-schnell"){
            self.http.post(url).bearer_auth(token)
                .json(&json!({"prompt":prompt.chars().take(2048).collect::<String>(),"steps":4}))
        }else{
            let mut form=reqwest::multipart::Form::new()
                .text("prompt",prompt.chars().take(2048).collect::<String>())
                .text("width",image_width.to_string())
                .text("height",image_height.to_string());
            if model.ends_with("flux-2-dev"){form=form.text("steps","25");}
            self.http.post(url).bearer_auth(token).multipart(form)
        };
        let response=request.send().await.context("Cloudflare image request failed")?;
        let status = response.status();
        let bytes = response.bytes().await?;
        anyhow::ensure!(status.is_success(), "Cloudflare image HTTP {status}: {}", String::from_utf8_lossy(&bytes).chars().take(500).collect::<String>());
        let image_bytes = decode_cloudflare_image(&bytes)?;
        let path = self.cache.put_bytes(&key, "png", &image_bytes).await?;
        let manifest=json!({"scene":scene,"model":model,"prompt":prompt});
        let _=tokio::fs::write(path.with_extension("json"),serde_json::to_vec(&manifest)?).await;
        Ok(VisualAsset { scene, model, path: path.display().to_string(), cached: false, is_image:true, media_key:String::new(), prompt: prompt.to_owned() })
    }
}


fn percent_encode(value:&str)->String{
 let mut out=String::new();for byte in value.bytes(){if byte.is_ascii_alphanumeric()||b"-_.~".contains(&byte){out.push(byte as char);}else{out.push_str(&format!("%{byte:02X}"));}}out
}

fn offline_demo(topic:&str,style:&str,language:&str,seconds:u32)->Result<ScriptDocument>{
    let topic=topic.trim();
    let scene_count=if seconds>=180{6}else if seconds>=60{5}else{3};
    let per=seconds as f64/scene_count as f64;
    let beats=[
        ("OPENING DEMO — a question appears before the answer.", "A clear close-up of the topic represented as a visual question; no unsupported factual imagery."),
        ("CONTEXT DEMO — introduce the subject and what the viewer will explore.", "A neutral establishing shot that represents the topic without asserting unverified details."),
        ("EXPLORATION DEMO — show one illustrative possibility or mechanism.", "A visual metaphor or clearly illustrative demonstration; label hypothetical elements as illustrative."),
        ("TURNING POINT DEMO — connect the idea to a consequence or useful question.", "A distinct second composition showing cause, contrast or consequence without invented statistics."),
        ("PAYOFF DEMO — resolve the structure and return to the opening question.", "A clean visual resolution and satisfying final composition."),
        ("OUTRO DEMO — close with a concise takeaway and invitation to explore further.", "A simple end-frame with space for a short call to action.")
    ];
    let scenes=beats.iter().take(scene_count).map(|(n,v)|json!({
        "narration":format!("{n} Topic: {topic}. This is placeholder demo narration, not a researched claim."),
        "dialogue":"","speaker":"","search_query":topic,
        "visual_prompt":format!("{v} Subject: {topic}. Clearly illustrative demo artwork."),
        "duration":per
    })).collect::<Vec<_>>();
    let value=json!({"title":format!("OFFLINE DEMO — {}",topic.chars().take(70).collect::<String>()),
        "topic":topic,"style":style,"language":language,
        "description":"Offline structural demo. Replace placeholder narration with researched or authored content before publishing.",
        "hashtags":[],"tags":[],"scenes":scenes,
        "offline_demo":true,"publishing_eligible":false});
    ScriptDocument::from_json(&value.to_string())
}

fn style_guidance(style: &str) -> &'static str {
    match style.to_ascii_lowercase().as_str() {
        "fantasy" => "Original cinematic fantasy mini-movie told through character dialogue only: no narrator or voice-over; small recurring cast, distinct voices, visible actions, emotional arc, magical stakes and satisfying payoff. Entirely original world and characters; do not imitate franchises.",
        "gaming" => "Game-native content about the exact named game and mode: gameplay, challenge, mechanics, strategy or lore. Separate canon from theory; do not substitute generic real-world facts.",
        "facts" => "A focused collection of genuinely surprising, defensible facts about one subject. Do not force unrelated trivia.",
        "story" => "A tight true story with a curiosity hook, rising tension, concrete details and satisfying payoff. Do not fabricate real-world events.",
        "listicle" => "A themed top-three countdown with distinct entries, escalating interest and a strong final entry.",
        "myth" => "Investigate one common belief and explain what reliable evidence actually supports; avoid false balance.",
        "quiz" => "Open with a clear intriguing question, leave a beat for the viewer to think, then reveal and explain the answer.",
        "motivational" => "A grounded micro-story about effort, a difficult choice or comeback; end with a memorable but non-generic takeaway.",
        "news" => "A neutral, time-aware explanation of a current story: what happened, why it matters and what is known next. Never invent recency.",
        "explainer" => "Explain one interesting idea with a vivid analogy, concrete example and clear progression.",
        "dialogue" => "A natural back-and-forth between two distinct people. Preserve speaker turns; do not collapse it into narration.",
        "chat" => "A believable real-time text-message story between A and B, with natural short messages, escalating stakes and a satisfying ending.",
        "reddit" => "A first-person community-style story with a specific dilemma, escalating events and a satisfying update; clearly label fiction when invented.",
        "mystery" => "A compelling mystery with concrete clues, plausible explanations and a fair reveal; distinguish documented cases from fiction.",
        "comedy" => "An original relatable setup with escalating complications, specific character behavior and a natural punchline.",
        "whatif" => "A clearly labelled hypothetical explored step by step with internally consistent consequences and a surprising payoff.",
        "adventure" => "An original adventure with a protagonist, goal, obstacles, consequential choices, vivid action and complete payoff.",
        "longform" => "A fully developed horizontal long-form video at the requested runtime, with substantial chapters, examples, progression and conclusion; never pad or repeat.",
        _ => "Hybrid/default: choose the single strongest editorial approach for this topic. Use one consistent narrator. Facts are optional and must not be forced. Do not turn the default format into character dialogue, a chat story or a fantasy film unless explicitly selected."
    }
}

fn strip_fence(input:&str)->String{
 let trimmed=input.trim();
 let fence=char::from(96).to_string().repeat(3);
 let body=trimmed.strip_prefix(&(fence.clone()+"json")).or_else(||trimmed.strip_prefix(&fence)).unwrap_or(trimmed);
 let body=body.strip_suffix(&fence).unwrap_or(body).trim();
 let start=body.find('{').unwrap_or(0);
 let mut depth=0i32;let mut quoted=false;let mut escaped=false;let mut end=None;
 for (offset,ch) in body[start..].char_indices(){
  if quoted{
   if escaped{escaped=false;}else if ch=='\\'{escaped=true;}else if ch=='"'{quoted=false;}
   continue;
  }
  match ch{
   '"'=>quoted=true,
   '{'=>depth+=1,
   '}'=>{depth-=1;if depth==0{end=Some(start+offset+ch.len_utf8());break;}},
   _=>{}
  }
 }
 let extracted=if let Some(end)=end{&body[start..end]}else{body};
 regex::Regex::new(r",\s*([}\]])").map(|re|re.replace_all(extracted,"$1").into_owned()).unwrap_or_else(|_|extracted.to_owned())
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
    #[test] fn style_modes_are_distinct() {
        assert!(style_guidance("fantasy").contains("no narrator"));
        assert!(style_guidance("gaming").contains("exact named game"));
        assert!(style_guidance("auto").contains("one consistent narrator"));
    }
    #[test] fn offline_demo_is_explicit_and_never_claims_researched_facts() {
        let s=offline_demo("ocean mysteries","auto","en",40).unwrap();
        assert_eq!(s.scenes.len(),3);
        assert!(s.title.starts_with("OFFLINE DEMO"));
        assert!(s.description.contains("placeholder"));
    }
    #[test] fn detects_raw_png() {
        assert!(decode_cloudflare_image(b"\x89PNG\r\n\x1a\n").is_ok());
    }
}
