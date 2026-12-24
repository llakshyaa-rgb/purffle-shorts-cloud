//! End-to-end content planning and visual asset generation.
//! This module deliberately keeps AI providers replaceable and caches exact visual
//! requests so repeated jobs do not spend inference twice.
use anyhow::{Context, Result};
use reqwest::{header, Client};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
static POLLINATIONS_LOCK:tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
use std::{path::{Path, PathBuf}, sync::Arc, time::Duration};
use crate::{cache::ContentCache, config::EngineConfig, image_router, media::{MediaClient,MediaSearch}, providers::{self, ChatMessage, ProviderClient, ResolvedProvider, resolve_provider}, story::ScriptDocument};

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
    #[serde(default)] pub part: usize,
    pub model: String,
    pub path: String,
    pub cached: bool,
    #[serde(default)] pub is_image: bool,
    #[serde(default)] pub media_key: String,
    pub prompt: String,
    #[serde(default)] pub credit: String,
}

pub(crate) fn visual_asset_usable(asset:&VisualAsset)->bool{
    let model=asset.model.to_ascii_lowercase();
    std::path::Path::new(&asset.path).is_file()
        && model!="offline"&&!model.starts_with("offline-")&&!model.contains("placeholder")
}
pub(crate) fn visual_asset_relevance(asset:&VisualAsset,query:&str)->f64{
    // Python deliberately excludes authored gradient beats from adaptive media reuse.
    if asset.model=="generated-gradient"{return 0.0;}
    let query_terms=stock_terms(query);
    if query_terms.is_empty(){return 0.0;}
    let prompt_terms=stock_terms(&asset.prompt);
    query_terms.intersection(&prompt_terms).count() as f64/query_terms.len() as f64
}

fn python_round_usize(value:f64)->usize{
 let floor=value.floor();let fraction=value-floor;
 let rounded=if fraction<0.5{floor}else if fraction>0.5{floor+1.0}else if (floor as u64)%2==0{floor}else{floor+1.0};
 rounded.max(0.0) as usize
}
fn spoken_units(text:&str,language:&str)->usize{
 let language=language.split('-').next().unwrap_or("en");
 if language=="zh"||language=="ja"{
  python_round_usize(text.chars().filter(|c|!c.is_whitespace()).count() as f64/2.2)
 }else{text.split_whitespace().count()}
}
fn strip_metadata_emoji(value:&str)->String{
 value.chars().filter(|ch|{
  let n=*ch as u32;
  !(0x1F000..=0x1FAFF).contains(&n)&&!(0x2600..=0x27BF).contains(&n)
   &&n!=0xFE0F&&n!=0x200D&&!(0x2190..=0x21FF).contains(&n)
   &&!(0x2B00..=0x2BFF).contains(&n)
 }).collect()
}
fn canonical_language_tag(value:&str)->Option<String>{
 let mut parts=value.trim().split('-');
 let base=parts.next()?;
 if !(2..=3).contains(&base.len())||!base.bytes().all(|b|b.is_ascii_alphabetic()){return None;}
 let mut result=base.to_ascii_lowercase();
 if let Some(region)=parts.next(){
  if !(2..=4).contains(&region.len())||!region.bytes().all(|b|b.is_ascii_alphanumeric())||parts.next().is_some(){return None;}
  let normalized=if region.len()==2&&region.bytes().all(|b|b.is_ascii_alphabetic()){region.to_ascii_uppercase()}else{region.to_ascii_lowercase()};
  result.push('-');result.push_str(&normalized);
 }
 Some(result)
}
fn clean_localized_title(value:&str)->String{
 let plain=strip_metadata_emoji(value);
 plain.split_whitespace().filter(|word|!word.starts_with('#')).collect::<Vec<_>>().join(" ")
  .trim_matches(|ch:char|matches!(ch,' '|'-'|':'|'"'|'“'|'”')||ch==char::from(39)).chars().take(90).collect()
}
fn clean_localized_description(value:&str)->String{
 let plain=strip_metadata_emoji(value);let mut out=String::new();let mut skip_tag=false;
 for ch in plain.chars(){
  if ch=='#'&&(out.chars().last().map_or(true,|p:char|!p.is_alphanumeric()&&p!='_')){skip_tag=true;continue;}
  if skip_tag{if ch.is_alphanumeric()||ch=='_'{continue;}skip_tag=false;}
  out.push(ch);
 }
 out.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(4900).collect()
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
        let requested_style = if request.style.trim().is_empty() { self.config.string("SCRIPT_STYLE").unwrap_or("auto") } else { &request.style };
        let style_key=requested_style.trim().to_ascii_lowercase().replace('-',"_").replace(' ',"_");
        let style=match style_key.as_str(){"character_film"=>"fantasy","long_form"=>"longform",_=>requested_style};
        let style_guidance = style_guidance(style);
        let target_words=(seconds as f64*3.8) as usize;
        let scene_cap=match style{"longform"=>90,"fantasy"=>60,"chat"=>20,_=>16};
        let target_scenes=match style{"longform"=>python_round_usize(seconds as f64/8.0),"chat"=>python_round_usize(seconds as f64/2.8),_=>python_round_usize(seconds as f64/3.5)}.clamp(3,scene_cap);
        if self.config.boolean("OFFLINE") || request.offline_demo {
            let mut script = offline_demo(&request.prompt, style, language, seconds)?;
            script.normalize(&request.prompt,style,language,seconds)?;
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
             Create a complete production-ready video script in {language}, style {style}, target duration {seconds} seconds. Aim for approximately {target_words} spoken words and around {target_scenes} distinct scenes; these are pacing targets, not rigid constraints. \
             FORMAT RULES: {style_guidance} {fantasy_rules} \
             Output ONLY valid JSON with keys title, topic, style, language, description, hashtags (array), tags (array), scenes (array), and optional overlays (array). overlays are sparse timed visual elements: kind callout/chat/reddit/creator_panel/number_badge/emoji; fields text, secondary, body, start, duration, position, accent. Use them only when they add clarity or personality; do not cover the subject or captions, and never add one to every scene. \
             Every scene must have narration, dialogue, speaker, search_query, visual_prompt, duration. \
             For Character Film/fantasy, put every spoken line in dialogue with its named visible speaker; narration must be empty or an exact duplicate of that dialogue, never narrator voice-over or exposition. Preserve distinct speaker turns and do not flatten characters into one narrator. \
             For dialogue and chat formats, preserve distinct speaker turns in dialogue/speaker fields and do not flatten all characters into one narrator. \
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
        if review_mode=="score"{
            match self.grade_script(&provider_config,&provider,&script,seconds).await{
                Ok((score,rubric,issues))=>{
                    script.score=Some(score as u32);
                    script.rubric=rubric.as_object().cloned().unwrap_or_default();
                    script.review=issues.clone();
                    script.extra.insert("script_doctor".into(),json!({"score":score,"rubric":rubric,"feedback":issues,"advisory_checks":lint_checks}));
                }
                Err(error)=>tracing::warn!("Script Doctor scoring skipped; keeping original draft: {error:#}"),
            }
        }else if review_mode=="rewrite"{
            let draft_grade=self.grade_script(&provider_config,&provider,&script,seconds).await.ok();
            let mut best_score=draft_grade.as_ref().map(|v|v.0);
            let mut best_rubric=draft_grade.as_ref().map(|v|v.1.clone()).unwrap_or(Value::Null);
            let mut feedback=draft_grade.as_ref().map(|v|v.2.clone()).unwrap_or_default();
            let rounds=self.config.number("SCRIPT_REVIEW_ROUNDS").unwrap_or(2.0).round().clamp(1.0,3.0) as usize;
            let target_score=self.config.number("SCRIPT_TARGET_SCORE").unwrap_or(80.0).round().clamp(0.0,100.0) as u8;
            let review_system="You are Script Doctor, an exacting but constructive story editor. Inspect the script for a weak hook, unclear stakes, filler, repeated meaning, vague visual beats, inaccurate claims and an unearned ending. The automatic checks are advisory only: ignore false positives and do not force an awkward rewrite to satisfy them. Return ONLY JSON: {feedback:[up to 5 concise issues],rewrite:{title,topic,style,language,description,hashtags,tags,scenes}}. If no meaningful improvement is needed, return rewrite:null. Preserve the requested format and language, the topic's factual meaning, and a natural spoken voice. Do not invent facts or citations.";
            let mut rewrite_kept=false;
            for round_no in 0..rounds {
                let checks=crate::script_doctor::lint(&script,seconds);
                let review_messages=[
                    ChatMessage{role:"system".into(),content:review_system.into()},
                    ChatMessage{role:"user".into(),content:format!(
                        "Review round {}/{}. Requested format: {style}. Target duration: {seconds} seconds. Current score: {}. Advisory checks (not mandatory):\n{}\nPrevious feedback:\n{}\nCurrent best script:\n{}",
                        round_no+1,rounds,best_score.map(|v|v.to_string()).unwrap_or_else(||"ungraded".into()),
                        checks.iter().map(|v|format!("- {v}")).collect::<Vec<_>>().join("\n"),
                        feedback.iter().map(|v|format!("- {v}")).collect::<Vec<_>>().join("\n"),
                        serde_json::to_string(&script)?)}
                ];
                let raw_review=match self.llm.complete_with_fallback(&provider_config,&provider,&review_messages,0.25,6500).await{
                    Ok(raw)=>raw,
                    Err(error)=>{tracing::warn!("Script Doctor round {} unavailable; keeping best script: {error:#}",round_no+1);break;}
                };
                let cleaned_review=strip_fence(&raw_review);
                let review=match serde_json::from_str::<Value>(&cleaned_review){
                    Ok(value)=>value,
                    Err(error)=>{tracing::warn!("Script Doctor round {} returned invalid JSON; keeping best script: {error}",round_no+1);break;}
                };
                feedback=review["feedback"].as_array().map(|v|v.iter().filter_map(Value::as_str).take(5).map(str::to_owned).collect::<Vec<_>>()).unwrap_or_default();
                if review["rewrite"].is_null(){break;}
                let mut candidate=match ScriptDocument::from_json(&serde_json::to_string(&review["rewrite"])?){
                    Ok(candidate)=>candidate,
                    Err(error)=>{tracing::warn!("Script Doctor rewrite ignored: {error:#}");break;}
                };
                if let Err(error)=candidate.normalize(&request.prompt,style,language,seconds){
                    tracing::warn!("Script Doctor rewrite normalization failed: {error:#}");break;
                }
                let spoken=candidate.narration_text();
                let lang=language.split('-').next().unwrap_or("en");
                let count=if ["ja","zh"].contains(&lang){spoken.chars().filter(|c|c.is_alphanumeric()).count()}else{spoken.split_whitespace().count()};
                let target=(seconds as f64*if ["ja","zh"].contains(&lang){3.0}else{3.8}).round() as usize;
                if target>0&&((count as f64)<(target as f64*0.75)||(count as f64)>(target as f64*1.25)){
                    tracing::warn!("Script Doctor rewrite ignored: {count} spoken units for a {target}-unit target");break;
                }
                match self.grade_script(&provider_config,&provider,&candidate,seconds).await{
                    Ok((score,rubric,issues))=>{
                        let before=crate::script_doctor::lint(&script,seconds).into_iter().filter(|v|v.starts_with("Fiction continuity:")).count();
                        let after=crate::script_doctor::lint(&candidate,seconds).into_iter().filter(|v|v.starts_with("Fiction continuity:")).count();
                        let continuity_improved=after<before;
                        if best_score.is_some_and(|old|score<old)&&!continuity_improved{
                            tracing::info!("Script Doctor rewrite scored {score}, below current best {}; keeping current script",best_score.unwrap_or_default());break;
                        }
                        candidate.score=Some(score as u32);
                        candidate.rubric=rubric.as_object().cloned().unwrap_or_default();
                        script=candidate;best_score=Some(score);best_rubric=rubric;feedback=issues;
                        rewrite_kept=true;
                        let remaining_logic_gaps=crate::script_doctor::lint(&script,seconds).iter().any(|v|v.starts_with("Fiction continuity:"));
                        if score>=target_score&&!remaining_logic_gaps{break;}
                    }
                    Err(error)=>{
                        tracing::warn!("Script Doctor could not independently grade its rewrite; keeping the usable edit with the prior score: {error:#}");
                        script=candidate;rewrite_kept=true;break;
                    }
                }
            }
            if ["story","reddit","chat"].contains(&script.style.as_str()) {
                let dimensions=["payoff","specificity","pacing","curiosity"];
                let weak=dimensions.iter().any(|key|best_rubric.get(*key).and_then(Value::as_u64).unwrap_or(5)<7);
                if weak {
                    let forced=crate::script_doctor::lint(&script,seconds).into_iter().map(|v|format!("- {v}")).collect::<Vec<_>>().join("\n");
                    let system="You are a dedicated story-payoff editor. Return ONLY JSON {rewrite:{title,topic,style,language,description,hashtags,tags,scenes}}. Rewrite only when necessary. Strengthen the final two scenes so the reveal answers a question raised by the opening and shows a concrete consequence. Do not end on a new unexplained mystery. Preserve the existing premise, characters, factual boundaries, natural voice and complete story. Do not pad or change the requested format.";
                    let messages=[
                        ChatMessage{role:"system".into(),content:system.into()},
                        ChatMessage{role:"user".into(),content:format!("Style: {}. Runtime target: {} seconds. Current rubric: {}. Advisory lint:\n{}\nCurrent script:\n{}",script.style,seconds,best_rubric,forced,serde_json::to_string(&script)?)}
                    ];
                    match self.llm.complete_with_fallback(&provider_config,&provider,&messages,0.25,5000).await {
                        Ok(raw)=>{
                            let cleaned=strip_fence(&raw);
                            if let Ok(value)=serde_json::from_str::<Value>(&cleaned){
                                if value.get("rewrite").is_some_and(|v|v.is_object()){
                                    if let Ok(mut candidate)=ScriptDocument::from_json(&value["rewrite"].to_string()){
                                        if candidate.normalize(&request.prompt,style,language,seconds).is_ok(){
                                            let spoken=candidate.narration_text();
                                            let count=if ["ja","zh"].contains(&language.split('-').next().unwrap_or("en")){spoken.chars().filter(|c|c.is_alphanumeric()).count()}else{spoken.split_whitespace().count()};
                                            let target=(seconds as f64*if ["ja","zh"].contains(&language.split('-').next().unwrap_or("en")){3.0}else{3.8}).round() as usize;
                                            if target>0&&(count as f64)>=target as f64*0.75&&(count as f64)<=target as f64*1.25{
                                                match self.grade_script(&provider_config,&provider,&candidate,seconds).await{
                                                    Ok((score,rubric,issues))=>{
                                                        let old_total=dimensions.iter().map(|key|best_rubric.get(*key).and_then(Value::as_u64).unwrap_or(5)).sum::<u64>();
                                                        let new_total=dimensions.iter().map(|key|rubric.get(*key).and_then(Value::as_u64).unwrap_or(5)).sum::<u64>();
                                                        if new_total>old_total||(new_total==old_total&&score>=best_score.unwrap_or(0)){
                                                            candidate.score=Some(score as u32);
                                                            candidate.rubric=rubric.as_object().cloned().unwrap_or_default();
                                                            script=candidate;best_score=Some(score);best_rubric=rubric;feedback=issues;rewrite_kept=true;
                                                        }
                                                    }
                                                    Err(error)=>tracing::warn!("Dedicated story payoff grading skipped: {error:#}")
                                                }
                                            }else{tracing::info!("Story payoff rewrite ignored: {count} spoken units outside the runtime window");}
                                        }
                                    }
                                }
                            }
                        }
                        Err(error)=>tracing::warn!("Dedicated story payoff check skipped: {error:#}")
                    }
                }
            }
            if let Some(score)=best_score{script.score=Some(score as u32);}
            if let Some(rubric)=best_rubric.as_object(){script.rubric=rubric.clone();}
            script.review=feedback.clone();
            script.extra.insert("script_doctor".into(),json!({
                "draft_score":draft_grade.as_ref().map(|v|v.0),"final_score":best_score,
                "feedback":feedback,"rubric":best_rubric,"advisory_checks":lint_checks,
                "rewrite_kept":rewrite_kept,"review_rounds":rounds,"target_score":target_score
            }));
        }
        if script.style.trim().is_empty(){script.style=style.to_owned();}
        if script.language.trim().is_empty(){script.language=language.to_owned();}
        if script.topic.trim().is_empty(){script.topic=request.prompt.chars().take(500).collect();}
        if !seo_keywords.is_empty(){script.extra.insert("seo_keywords".into(),json!(seo_keywords));}
        let final_lint=crate::script_doctor::attach_lint(&mut script,seconds);
        if !final_lint.is_empty(){script.extra.insert("script_lint".into(),json!(final_lint));}
        let mut localize=Vec::<String>::new();
        let source_language=canonical_language_tag(&script.language).unwrap_or_else(||script.language.trim().to_ascii_lowercase());
        for language in self.config.list("LOCALIZE_METADATA"){
            let Some(code)=canonical_language_tag(&language) else{continue;};
            if code.eq_ignore_ascii_case(&source_language)||localize.iter().any(|v|v.eq_ignore_ascii_case(&code)){continue;}
            localize.push(code);
        }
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
                            let title=clean_localized_title(item["title"].as_str()?);
                            let description=clean_localized_description(item["description"].as_str().unwrap_or(""));
                            if !localize.iter().any(|wanted|wanted==language)||title.is_empty(){None}else{Some(json!({"language":language,"title":title,"description":description}))}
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
    async fn grade_script(&self,config:&EngineConfig,provider:&ResolvedProvider,script:&ScriptDocument,target_seconds:u32)->Result<(u8,Value,Vec<String>)>{
        let checks=crate::script_doctor::lint(script,target_seconds);
        let system="You are a rigorous YouTube Script Doctor grader. Score the exact supplied script on six dimensions from 0 to 10: hook (30%), curiosity (15%), pacing (15%), specificity (15%), payoff (15%), and accuracy (10%). Use the full scale, do not inflate scores, and do not penalize a script for not using facts when its format does not require facts. Return ONLY JSON: {rubric:{hook:integer,curiosity:integer,pacing:integer,specificity:integer,payoff:integer,accuracy:integer},issues:[up to 5 short concrete issues]}.";
        let messages=[
            ChatMessage{role:"system".into(),content:system.into()},
            ChatMessage{role:"user".into(),content:format!("Target runtime: {target_seconds} seconds. Style: {}. Language: {}. Automatic lint findings are advisory only:\n{}\nGrade this exact script, not a hypothetical rewrite:\n{}",
                script.style,script.language,checks.iter().map(|v|format!("- {v}")).collect::<Vec<_>>().join("\n"),serde_json::to_string(script)?)}
        ];
        let raw=self.llm.complete_with_fallback(config,provider,&messages,0.2,2000).await?;
        let value:Value=serde_json::from_str(&strip_fence(&raw)).context("Script Doctor grade was not valid JSON")?;
        let rubric=value.get("rubric").cloned().unwrap_or(Value::Null);
        let score=crate::script_doctor::rubric_score(&rubric).or_else(||{
            value.get("score").and_then(|v|v.as_i64().or_else(||v.as_str().and_then(|s|s.parse::<i64>().ok())))
                .map(|v|v.clamp(0,100) as u8)
        }).context("Script Doctor grade omitted both a usable rubric and an overall score")?;
        let issues=value.get("issues").and_then(Value::as_array).map(|v|v.iter().filter_map(Value::as_str).take(5).map(str::to_owned).collect()).unwrap_or_default();
        Ok((score,rubric,issues))
    }

    /// Rewrite a generated script against the actual synthesized voice duration.
    /// Scene count is fixed so the already-selected visual storyboard remains aligned.
    pub async fn fit_measured_runtime(&self,script:&ScriptDocument,target_seconds:u32,measured_seconds:f64,provider_override:Option<&str>,model_override:Option<&str>)->Result<ScriptDocument>{
        anyhow::ensure!(measured_seconds.is_finite()&&measured_seconds>0.0,"measured voice duration is invalid");
        let mut provider_config=(*self.config).clone();
        if let Some(name)=provider_override.filter(|v|!v.trim().is_empty()){provider_config.settings.insert("LLM_PROVIDER".into(),json!(name.trim().to_ascii_lowercase()));}
        if let Some(model)=model_override.filter(|v|!v.trim().is_empty()){provider_config.settings.insert("LLM_MODEL".into(),json!(model.trim()));}
        let provider=providers::resolve_provider(&provider_config)?;
        let current=script.narration_text();
        let count=spoken_units(&current,&script.language);
        anyhow::ensure!(count>0,"script contains no spoken words");
        let target=((count as f64/measured_seconds)*(target_seconds.saturating_sub(1).max(1) as f64)).round().max(12.0) as usize;
        let system=if script.style=="longform"{
            "You are a precise long-form documentary editor. Return ONLY a complete JSON script object. Rewrite the supplied horizontal episode to the requested measured spoken runtime. Preserve its thesis, factual accuracy, examples, chapter progression, character identities and satisfying conclusion. Keep exactly the same number of scenes so the visual storyboard remains aligned. Expand or condense with useful substance; never pad, repeat or summarize away the episode. Maintain approximately the same visual beat boundaries."
        }else if script.style=="fantasy"{
            "You are a feature-quality Character Film editor. Return ONLY a complete JSON script object. Rewrite the film to the requested measured spoken runtime while preserving its premise, plot, character identities, cast, relationships, cause-and-effect actions and emotional resolution. Keep exactly the same number of scenes. Every spoken line must remain direct dialogue from its named visible speaker; no narration, voice-over, generic exposition, new cast members or silent extras. Preserve each scene's speaker and reusable character identity, and keep action/dialogue natural and performable. Expand or condense with useful story beats only; never pad or repeat."
        }else{
            "You are a precise spoken-video script editor. Return ONLY a complete JSON script object. Rewrite the supplied script to the requested measured spoken runtime. Preserve topic, selected format, premise, factual accuracy, plot logic, characters and satisfying ending. Keep exactly the same number of scenes so the visual storyboard remains aligned. Never pad, repeat or add filler; keep dialogue natural. For dialogue and chat, preserve speaker labels, cast identities and natural turn-taking."
        };
        let messages=[
            ChatMessage{role:"system".into(),content:system.into()},
            ChatMessage{role:"user".into(),content:format!(
                "Target spoken units: about {target}. Current measured voice duration: {measured_seconds:.2}s. Requested video duration: {target_seconds}s. Current spoken units: {count}. Language: {}. Style: {}. Keep exactly {} scenes. Script:\n{}",
                script.language,script.style,script.scenes.len(),serde_json::to_string(script)?
            )}
        ];
        let max_tokens=if script.style=="longform"{9000}else{4000};
        let raw=self.llm.complete_with_fallback(&provider_config,&provider,&messages,0.25,max_tokens).await?;
        let cleaned=strip_fence(&raw);
        let value=serde_json::from_str::<Value>(&cleaned).context("runtime correction returned invalid JSON")?;
        let mut candidate=ScriptDocument::from_json(&value.to_string())?;
        candidate.normalize(&script.topic,&script.style,&script.language,target_seconds)?;
        // Runtime fitting edits narration/durations only. Preserve the reviewed script's
        // identity, score, rubric, tags and deferred director plan across the rewrite.
        candidate.title=script.title.clone();candidate.hook_text=script.hook_text.clone();
        candidate.topic=script.topic.clone();candidate.style=script.style.clone();
        candidate.language=script.language.clone();candidate.description=script.description.clone();
        candidate.hashtags=script.hashtags.clone();candidate.category=script.category.clone();
        candidate.cast=script.cast.clone();candidate.score=script.score;
        candidate.review=script.review.clone();candidate.rubric=script.rubric.clone();
        candidate.tags=script.tags.clone();
        for (key,value) in &script.extra{candidate.extra.entry(key.clone()).or_insert_with(||value.clone());}
        anyhow::ensure!(candidate.scenes.len()==script.scenes.len(),"runtime correction changed the scene count; visual storyboard retained");
        let spoken=candidate.narration_text();
        let candidate_count=spoken_units(&spoken,&script.language);
        anyhow::ensure!(candidate_count as f64>=target as f64*0.75&&candidate_count as f64<=target as f64*1.25,
            "runtime correction returned {candidate_count} spoken units for a {target}-unit target");
        Ok(candidate)
    }

    pub async fn prepare_project(&self,script:ScriptDocument,generate_visuals:bool)->Result<GeneratedProject>{
        self.prepare_project_with_options(script,generate_visuals,&[],&[],false).await
    }
    pub async fn prepare_project_offline(&self,script:ScriptDocument,generate_visuals:bool)->Result<GeneratedProject>{
        self.prepare_project_with_options(script,generate_visuals,&[],&[],true).await
    }

    pub async fn prepare_project_with_options(&self,mut script:ScriptDocument,generate_visuals:bool,avoid_media_ids:&[String],visual_sources:&[String],offline:bool)->Result<GeneratedProject>{
        let configured_target=self.config.number("TARGET_SECONDS").unwrap_or(40.0).clamp(1.0,900.0) as u32;
        let supplied_total=script.scenes.iter().filter_map(|scene|scene.duration).sum::<f64>();
        let target=if script.scenes.iter().all(|scene|scene.duration.is_some())&&supplied_total>0.0{supplied_total.round().clamp(1.0,900.0) as u32}else{configured_target};
        let subject=if script.topic.trim().is_empty(){script.title.clone()}else{script.topic.clone()};
        let style=if script.style.trim().is_empty(){self.config.string("SCRIPT_STYLE").unwrap_or("hybrid").to_owned()}else{script.style.clone()};
        let language=if script.language.trim().is_empty(){self.config.string("LANGUAGE").unwrap_or("en").to_owned()}else{script.language.clone()};
        let already_prepared=script.extra.get("_rust_prepared").and_then(Value::as_bool)==Some(true);
        if !already_prepared{
            script.normalize(&subject,&style,&language,target)?;
            let checks=crate::script_doctor::attach_lint(&mut script,target);
            if !checks.is_empty(){script.extra.insert("script_lint".into(),json!(checks));}
            script.extra.insert("_rust_prepared".into(),Value::Bool(true));
        }
        let script_dir=PathBuf::from(self.config.string("OUTPUT_DIR").unwrap_or("output_videos")).join("projects");
        tokio::fs::create_dir_all(&script_dir).await?;
        let stamp=chrono::Utc::now().format("%Y%m%d-%H%M%S-%3f");
        let script_path=script_dir.join(format!("project-{stamp}.json"));
        script.save_atomic(&script_path)?;
        let mut visuals=Vec::new();
        let mut warnings=Vec::new();
        let saved_plan=script.extra.get("_rust_director_plan").and_then(Value::as_array).cloned();
        let shot_plan=saved_plan.unwrap_or_else(||crate::director::direct(&script));
        if script.extra.get("_rust_director_applied").and_then(Value::as_bool)!=Some(true){
            crate::director::apply_to_script(&mut script,&shot_plan);
            script.extra.insert("_rust_director_applied".into(),Value::Bool(true));
            script.extra.insert("_rust_director_plan".into(),json!(shot_plan));
        }
        // Persist the authored prompt plus advisory director notes, matching Python pipeline side effects.
        script.save_atomic(&script_path)?;
        if generate_visuals{
            let mut used_media_in_job=std::collections::HashSet::<String>::new();
            // Search the most specific scene queries first, as Python's MediaClient.for_scenes does.
            // Keep original scene indices so output assets remain attached to their authored beats.
            let mut scene_order=(0..script.scenes.len()).collect::<Vec<_>>();
            scene_order.sort_by(|a,b|{
                crate::media::media_terms(&script.scenes[*b].search_query).len()
                    .cmp(&crate::media::media_terms(&script.scenes[*a].search_query).len()).then_with(||a.cmp(b))
            });
            for index in scene_order.iter().copied(){
                let scene=&script.scenes[index];
                let directed=shot_plan.get(index).and_then(|v|v.get("visual_prompt")).and_then(Value::as_str).unwrap_or("");
                let base_prompt=if !directed.trim().is_empty(){directed}else if scene.visual_prompt.trim().is_empty(){&scene.search_query}else{&scene.visual_prompt};
                let upper_base=format!("{} {}",base_prompt,scene.visual_prompt).to_ascii_uppercase();
                let character_mode=upper_base.contains("REUSABLE CHARACTER:");
                let fantasy_mode=script.style.eq_ignore_ascii_case("fantasy")||upper_base.contains("FANTASY CINEMATIC FOOTAGE:");
                let character_film=fantasy_mode||character_mode;
                let identity_prompt=if scene.visual_prompt.to_ascii_uppercase().contains("REUSABLE CHARACTER:"){scene.visual_prompt.as_str()}else{base_prompt};
                let identity_upper=identity_prompt.to_ascii_uppercase();
                let style_key=if let Some(marker)=identity_upper.find("REUSABLE CHARACTER:"){
                    identity_prompt[marker+"REUSABLE CHARACTER:".len()..].lines().next().unwrap_or("").trim().chars().take(240).collect::<String>()
                }else if fantasy_mode{
                    format!("{} | {} | original fantasy character",script.topic,scene.search_query)
                }else{
                    self.config.string("VISUAL_STYLE").unwrap_or("cinematic, dramatic lighting, highly detailed, vertical composition").to_owned()
                };
                if base_prompt.trim().is_empty(){continue;}
                let character=shot_plan.get(index).and_then(|v|v.get("character")).and_then(Value::as_str).filter(|v|*v!="none").unwrap_or("");
                
                let duration=scene.duration.unwrap_or(4.0).max(0.1);
                let max_shot=self.config.number("MAX_SHOT_SECONDS").unwrap_or(3.5).clamp(2.0,12.0);
                let min_shot=self.config.number("MIN_SHOT_SECONDS").unwrap_or(1.6).clamp(0.8,4.0);
                let parts=if script.style.eq_ignore_ascii_case("chat"){1}else{((duration/max_shot).ceil() as usize).min((duration/min_shot).floor() as usize).clamp(1,6)};
                let first_prompt=if !character_film&&parts>1{
                    let angle="wide establishing composition showing the real setting and scale";
                    format!("{base_prompt}\n\nSHOT VARIATION: {angle}. This is the first distinct cut within the narrated scene, not a duplicate frame. Preserve the exact narrated subject, event, period and factual details, but establish the real setting and scale. Avoid generic symbolic wallpaper unless that exact subject is required by the narration. No text, labels or watermark.")
                }else{base_prompt.to_owned()};
                let prompt=first_prompt.as_str();
                let visual_mode=shot_plan.get(index).and_then(|v|v.get("visual_mode")).and_then(Value::as_str).unwrap_or("");
                let visual_kind=crate::visual_library::visual_type(&scene.search_query,prompt);
                let local_mode=if visual_mode.is_empty(){visual_kind}else{visual_mode};
                let local_assets=self.config.string("LOCAL_ASSET_LIBRARY").map(|v|v.eq_ignore_ascii_case("true")).unwrap_or(true);
                let local_requested=visual_sources.iter().any(|v|v.eq_ignore_ascii_case("local"));
                
                
                let local=||self.generate_local_visual(&scene.search_query,prompt,index+1,local_mode,&style_key);
                let mut reference_image=scene.extra.get("reference_image").or_else(||scene.extra.get("reference_image_path")).or_else(||scene.extra.get("reference_path")).or_else(||script.extra.get("reference_image")).or_else(||script.extra.get("reference_image_path")).and_then(Value::as_str).map(PathBuf::from).filter(|p|p.is_file());
                let upper_prompt=prompt.to_ascii_uppercase();
                let is_character_scene=character_film||upper_prompt.contains("REUSABLE CHARACTER:")||upper_prompt.contains("FANTASY CINEMATIC FOOTAGE:");
                let openai_reference_enabled=self.config.string("OPENAI_API_KEY").is_some_and(|v|!v.trim().is_empty())
                    &&self.config.string("IMAGE_MODEL").unwrap_or("gpt-image-1").starts_with("gpt-image")
                    &&(visual_sources.iter().any(|v|["openai","openai-images","ai","dalle","gpt-image"].contains(&v.to_ascii_lowercase().as_str()))
                        ||(visual_sources.is_empty()&&is_character_scene&&!(self.config.string("CLOUDFLARE_ACCOUNT_ID").is_some_and(|v|!v.trim().is_empty())&&self.config.string("CLOUDFLARE_API_TOKEN").is_some_and(|v|!v.trim().is_empty()))));
                let character_identity=if !scene.speaker.trim().is_empty(){scene.speaker.as_str()}else{character};
                
                let fantasy_visual_prompt=if fantasy_mode{
                    format!("MAIN SUBJECT MUST BE A CLEARLY VISIBLE ORIGINAL FANTASY CHARACTER, filling at least 45% of the vertical frame. NOT a landscape-only shot. Show the creature/person's face, eyes, mouth and body in the same recognizable design; cinematic realistic CGI/live-action fantasy film still, expressive face, readable silhouette, dramatic but clear lighting. If dialogue is being spoken, frame the character's face/muzzle prominently. Preserve this exact character identity: {style_key}. Scene action: {prompt}")
                }else{prompt.to_owned()};
                if reference_image.is_none()&&openai_reference_enabled&&is_character_scene&&character_identity!="none"&&!character_identity.trim().is_empty(){
                    let identity=crate::director::character_bible(&script,character_identity,&script.cast.join("; "));
                    let digest=ContentCache::key(&[b"character-sheet-v2",identity.to_lowercase().as_bytes()]);
                    let root=PathBuf::from(self.config.string("MEDIA_DIR").unwrap_or("media")).join(".purffle_assets").join("character_references");
                    let _=tokio::fs::create_dir_all(&root).await;
                    let sheet_path=root.join(format!("{}.png",&digest[..20]));
                    if !sheet_path.is_file(){
                        let sheet_prompt=format!("ORIGINAL FICTIONAL CHARACTER DESIGN REFERENCE BOARD for one person only. Show the EXACT SAME individual in three aligned views: front full-body neutral standing pose, side-profile full-body view, and a large three-quarter face close-up. Keep the same face, eye spacing, nose, mouth, hairstyle, skin tone, body proportions, costume, accessories and color palette in all three views. Natural human anatomy, believable hands and feet, clean silhouette, neutral studio lighting, plain uncluttered light background. This is one production model sheet, not three people. No labels, text, logos, watermarks, extra characters or borders. Character identity: {identity}");
                        match self.generate_openai_image(&sheet_prompt,index+1,None).await{
                            Ok(asset)=>{if let Err(error)=tokio::fs::copy(&asset.path,&sheet_path).await{tracing::warn!("Could not persist character reference sheet: {error}");}},
                            Err(error)=>tracing::warn!("Character reference generation unavailable; using textual character bible: {error:#}")
                        }
                    }
                    if sheet_path.is_file(){reference_image=Some(sheet_path);}
                }
                let mut scene_sources=visual_sources.to_vec();
                if character_film{
                    scene_sources.retain(|v|["openai","openai-images","ai","dalle","gpt-image","pollinations","cloudflare"].contains(&v.to_ascii_lowercase().as_str()));
                    if scene_sources.is_empty(){
                        if self.config.string("CLOUDFLARE_ACCOUNT_ID").is_some_and(|v|!v.trim().is_empty())
                            &&self.config.string("CLOUDFLARE_API_TOKEN").is_some_and(|v|!v.trim().is_empty()){
                            scene_sources.push("cloudflare".into());
                        }else if self.config.string("OPENAI_API_KEY").is_some_and(|v|!v.trim().is_empty()){
                            scene_sources.push("openai".into());
                        }else if self.config.string("POLLINATIONS_API_KEY").is_some_and(|v|!v.trim().is_empty()){
                            scene_sources.push("pollinations".into());
                        }
                    }
                }
                if offline{scene_sources.clear();}
                let scene_number=index.to_string();
                let preference_key=ContentCache::key(&[script.topic.as_bytes(),scene_number.as_bytes(),scene.search_query.as_bytes()]);
                let preference=u64::from_str_radix(&preference_key[..8],16).unwrap_or_default()%100<78;
                let local_first=local_assets&&scene_sources.is_empty()&&!character_film
                    &&(matches!(visual_mode,"illustration"|"diagram"|"symbolic")
                        ||(visual_mode.is_empty()&&visual_kind=="diagram")
                        ||(visual_mode.is_empty()&&preference));
                let need_seconds=scene.duration.unwrap_or(4.0)+self.config.number("TRANSITION_SECONDS").unwrap_or(0.35);
                let remote=self.generate_remote_visual(&scene.search_query,&script.topic,&fantasy_visual_prompt,index+1,need_seconds,avoid_media_ids,&scene_sources,&mut used_media_in_job,reference_image.as_deref());
                let visual=if upper_prompt.contains("ABSTRACT GRADIENT BACKGROUND:"){
                    self.generate_intentional_gradient(prompt,index+1).await
                }else if character_film&&scene_sources.is_empty(){
                    Err(anyhow::anyhow!("Character Film requires a configured AI image provider; stock footage and generic local artwork are not valid character substitutes"))
                }else if offline{
                    self.generate_offline_visual(prompt,index+1).await
                }else if local_assets&&local_first{
                    match local().await{Ok(asset)=>Ok(asset),Err(local_error)=>remote.await
                        .map_err(|remote_error|anyhow::anyhow!("local artwork failed ({local_error:#}); remote visual fallback failed ({remote_error:#})"))}
                }else if local_requested{
                    let remote_result=remote().await;
                    drop(remote);
                    match remote_result{Ok(asset)=>Ok(asset),Err(remote_error)=>{
                        match self.generate_local_media(&scene.search_query,index+1,avoid_media_ids,&mut used_media_in_job).await{
                            Ok(asset)=>Ok(asset),
                            Err(media_error) if local_assets=>local().await.map_err(|local_error|anyhow::anyhow!("remote visual failed ({remote_error:#}); local media failed ({media_error:#}); local artwork fallback failed ({local_error:#})")),
                            Err(media_error)=>Err(anyhow::anyhow!("remote visual failed ({remote_error:#}); local media failed ({media_error:#})"))
                        }
                    }}
                }else if local_assets&&!character_film{
                    match remote().await{Ok(asset)=>Ok(asset),Err(remote_error)=>local().await
                        .map_err(|local_error|anyhow::anyhow!("remote visual failed ({remote_error:#}); local artwork fallback failed ({local_error:#})"))}
                }else{remote().await};
                match visual {
                    Ok(asset)=>visuals.push(asset),
                    Err(error)=>warnings.push(format!("Scene {} visual: {error:#}",index+1)),
                }
            }
            // Long scenes receive distinct per-shot assets instead of reusing one
            // still for every split shot. This mirrors Python's (scene, part) media map.
            let max_shot=self.config.number("MAX_SHOT_SECONDS").unwrap_or(3.5).clamp(2.0,12.0);
            let min_shot=self.config.number("MIN_SHOT_SECONDS").unwrap_or(1.6).clamp(0.8,4.0);
            for index in scene_order.iter().copied(){
                let scene=&script.scenes[index];
                let duration=scene.duration.unwrap_or(4.0).max(0.1);
                let parts=if script.style.eq_ignore_ascii_case("chat"){1}else{((duration/max_shot).ceil() as usize).min((duration/min_shot).floor() as usize).clamp(1,6)};
                if parts<=1{continue;}
                let directed=shot_plan.get(index).and_then(|v|v.get("visual_prompt")).and_then(Value::as_str).unwrap_or("");
                let base_prompt=if !directed.trim().is_empty(){directed}else if scene.visual_prompt.trim().is_empty(){&scene.search_query}else{&scene.visual_prompt};
                let upper_base=format!("{} {}",base_prompt,scene.visual_prompt).to_ascii_uppercase();
                let character_mode=upper_base.contains("REUSABLE CHARACTER:");
                let fantasy_mode=script.style.eq_ignore_ascii_case("fantasy")||upper_base.contains("FANTASY CINEMATIC FOOTAGE:");
                let character_film=fantasy_mode||character_mode;
                let identity_prompt=if scene.visual_prompt.to_ascii_uppercase().contains("REUSABLE CHARACTER:"){scene.visual_prompt.as_str()}else{base_prompt};
                let identity_upper=identity_prompt.to_ascii_uppercase();
                let style_key=if let Some(marker)=identity_upper.find("REUSABLE CHARACTER:"){
                    identity_prompt[marker+"REUSABLE CHARACTER:".len()..].lines().next().unwrap_or("").trim().chars().take(240).collect::<String>()
                }else if fantasy_mode{
                    format!("{} | {} | original fantasy character",script.topic,scene.search_query)
                }else{
                    self.config.string("VISUAL_STYLE").unwrap_or("cinematic, dramatic lighting, highly detailed, vertical composition").to_owned()
                };
                let sentences=scene.narration.split(|ch|".!?".contains(ch)).map(str::trim).filter(|v|!v.is_empty()).collect::<Vec<_>>();
                let visual_mode=shot_plan.get(index).and_then(|v|v.get("visual_mode")).and_then(Value::as_str).unwrap_or("");
                let visual_kind=crate::visual_library::visual_type(&scene.search_query,base_prompt);
                let local_mode=if visual_mode.is_empty(){visual_kind}else{visual_mode};
                let local_assets=self.config.string("LOCAL_ASSET_LIBRARY").map(|v|v.eq_ignore_ascii_case("true")).unwrap_or(true);
                let local_requested=visual_sources.iter().any(|v|v.eq_ignore_ascii_case("local"));
                let character=shot_plan.get(index).and_then(|v|v.get("character")).and_then(Value::as_str).filter(|v|*v!="none").unwrap_or("");
                
                let openai_reference_enabled=self.config.string("OPENAI_API_KEY").is_some_and(|v|!v.trim().is_empty())
                    &&self.config.string("IMAGE_MODEL").unwrap_or("gpt-image-1").starts_with("gpt-image")
                    &&(visual_sources.iter().any(|v|["openai","openai-images","ai","dalle","gpt-image"].contains(&v.to_ascii_lowercase().as_str()))
                        ||(visual_sources.is_empty()&&character_film&&!(self.config.string("CLOUDFLARE_ACCOUNT_ID").is_some_and(|v|!v.trim().is_empty())&&self.config.string("CLOUDFLARE_API_TOKEN").is_some_and(|v|!v.trim().is_empty()))));
                let character_identity=if !scene.speaker.trim().is_empty(){scene.speaker.as_str()}else{character};
                
                let mut reference_image=scene.extra.get("reference_image").or_else(||scene.extra.get("reference_image_path")).or_else(||scene.extra.get("reference_path")).or_else(||script.extra.get("reference_image")).or_else(||script.extra.get("reference_image_path")).and_then(Value::as_str).map(PathBuf::from).filter(|p|p.is_file());
                if reference_image.is_none()&&openai_reference_enabled&&character_film&&character_identity!="none"&&!character_identity.trim().is_empty(){
                    let identity=crate::director::character_bible(&script,character_identity,&script.cast.join("; "));
                    let digest=ContentCache::key(&[b"character-sheet-v2",identity.to_lowercase().as_bytes()]);
                    let sheet=PathBuf::from(self.config.string("MEDIA_DIR").unwrap_or("media")).join(".purffle_assets").join("character_references").join(format!("{}.png",&digest[..20]));
                    if sheet.is_file(){reference_image=Some(sheet);}
                }
                let mut scene_sources=visual_sources.to_vec();
                if character_film{
                    scene_sources.retain(|v|["openai","openai-images","ai","dalle","gpt-image","pollinations","cloudflare"].contains(&v.to_ascii_lowercase().as_str()));
                    if scene_sources.is_empty(){
                        if self.config.string("CLOUDFLARE_ACCOUNT_ID").is_some_and(|v|!v.trim().is_empty())&&self.config.string("CLOUDFLARE_API_TOKEN").is_some_and(|v|!v.trim().is_empty()){scene_sources.push("cloudflare".into());}
                        else if self.config.string("OPENAI_API_KEY").is_some_and(|v|!v.trim().is_empty()){scene_sources.push("openai".into());}
                        else if self.config.string("POLLINATIONS_API_KEY").is_some_and(|v|!v.trim().is_empty()){scene_sources.push("pollinations".into());}
                    }
                }
                if offline{scene_sources.clear();}
                let scene_number=index.to_string();
                let preference_key=ContentCache::key(&[script.topic.as_bytes(),scene_number.as_bytes(),scene.search_query.as_bytes()]);
                let preference=u64::from_str_radix(&preference_key[..8],16).unwrap_or_default()%100<78;
                let local_first=local_assets&&scene_sources.is_empty()&&!character_film
                    &&(matches!(visual_mode,"illustration"|"diagram"|"symbolic")
                        ||(visual_mode.is_empty()&&visual_kind=="diagram")
                        ||(visual_mode.is_empty()&&preference));
                for part in 1..parts{
                    let sentence=sentences.get(part).copied().unwrap_or("");
                    let query=if sentence.is_empty(){format!("{} distinct close-up detail alternate angle {}",scene.search_query,part+1)}else{format!("{} {}",scene.search_query,sentence)};
                    let character_coverage=[
                        "medium close-up, speaker face clearly visible, natural eye-line",
                        "tight expressive face close-up, mouth unobstructed",
                        "over-the-shoulder angle with the active speaker in sharp foreground focus",
                        "three-quarter side angle, speaker face still clearly readable",
                        "medium shot showing the speaker gesturing and upper body",
                        "slightly low camera angle, same speaker and same continuous action",
                    ];
                    let visual_coverage=[
                        "wide establishing composition showing the real setting and scale",
                        "tight detail insert of the exact object or evidence being discussed",
                        "side-angle action composition showing the process in progress",
                        "top-down evidence or object detail with a clearly different layout",
                        "consequence or reaction composition showing what changed",
                        "alternate three-quarter perspective with foreground and background depth",
                    ];
                    let angle=if character_film{character_coverage[part%character_coverage.len()]}else{visual_coverage[part%visual_coverage.len()]};
                    let shot_prompt=if character_film{
                        format!("{base_prompt}\n\nSHOT COVERAGE: {angle}. This is a new camera setup for the same continuous scene. Preserve the exact established cast, face, hairstyle, costume, props, location, lighting and screen direction. Do not introduce anyone new. Keep the active speaker visibly speaking; do not change the dialogue or invent a different action.")
                    }else{
                        format!("{base_prompt}\n\nSHOT VARIATION: {angle}. This is a distinct cut within the same narrated scene, not a duplicate frame. Preserve the exact narrated subject, event, period and factual details, but change camera position, framing and visible action to fit this shot. Avoid repeating the previous composition or generic symbolic wallpaper unless that exact subject is required by the narration. No text, labels or watermark. Shot detail: {query}.")
                    };
                    let fantasy_visual_prompt=if fantasy_mode{
                        format!("MAIN SUBJECT MUST BE A CLEARLY VISIBLE ORIGINAL FANTASY CHARACTER, filling at least 45% of the vertical frame. NOT a landscape-only shot. Show the character's face, eyes, mouth and body in the same recognizable design; cinematic realistic CGI/live-action fantasy film still, expressive face, readable silhouette, dramatic but clear lighting. If dialogue is being spoken, frame the character's face prominently. Preserve this exact character identity: {style_key}. Scene action: {shot_prompt}")
                    }else{shot_prompt.clone()};
                    let need_seconds=duration/parts as f64+self.config.number("TRANSITION_SECONDS").unwrap_or(0.35);
                    let remote=self.generate_remote_visual(&query,&script.topic,&fantasy_visual_prompt,index+1,need_seconds,avoid_media_ids,&scene_sources,&mut used_media_in_job,reference_image.as_deref());
                    let local=||self.generate_local_visual(&query,&shot_prompt,index+1+part*1000,local_mode,&style_key);
                    let visual=if shot_prompt.to_ascii_uppercase().contains("ABSTRACT GRADIENT BACKGROUND:"){
                        self.generate_intentional_gradient(&shot_prompt,index+1+part*1000).await
                    }else if character_film&&scene_sources.is_empty(){
                        Err(anyhow::anyhow!("Character Film requires a configured AI image provider for every shot"))
                    }else if offline{
                        self.generate_offline_visual(&shot_prompt,index+1+part*1000).await
                    }else if local_assets&&local_first{
                        match local().await{Ok(asset)=>Ok(asset),Err(local_error)=>remote().await.map_err(|remote_error|anyhow::anyhow!("local shot artwork failed ({local_error:#}); remote shot failed ({remote_error:#})"))}
                    }else if local_requested{
                        let remote_result=remote().await;drop(remote);
                        match remote_result{Ok(asset)=>Ok(asset),Err(remote_error)=>{
                            match self.generate_local_media(&query,index+1,avoid_media_ids,&mut used_media_in_job).await{
                                Ok(asset)=>Ok(asset),
                                Err(media_error) if local_assets=>local().await.map_err(|local_error|anyhow::anyhow!("remote shot failed ({remote_error:#}); local media failed ({media_error:#}); local artwork failed ({local_error:#})")),
                                Err(media_error)=>Err(anyhow::anyhow!("remote shot failed ({remote_error:#}); local media failed ({media_error:#})"))
                            }
                        }}
                    }else if local_assets&&!character_film{
                        match remote().await{Ok(asset)=>Ok(asset),Err(remote_error)=>local().await.map_err(|local_error|anyhow::anyhow!("remote shot failed ({remote_error:#}); local artwork failed ({local_error:#})"))}
                    }else{remote().await};
                    match visual{Ok(mut asset)=>{asset.scene=index+1;asset.part=part;visuals.push(asset);},Err(error)=>warnings.push(format!("Scene {} shot {} visual: {error:#}",index+1,part+1))}
                }
            }
            visuals.sort_by_key(|asset|(asset.scene,asset.part));
        }
        if generate_visuals{
            // Internal deferral markers are implementation details, not user script metadata.
            script.extra.remove("_rust_prepared");
            script.extra.remove("_rust_director_applied");
            script.extra.remove("_rust_director_plan");
            script.save_atomic(&script_path)?;
        }
        Ok(GeneratedProject{script,script_path:script_path.display().to_string(),visuals,warnings})
    }



    async fn generate_remote_visual(&self,search_query:&str,topic:&str,prompt:&str,scene:usize,need_seconds:f64,avoid:&[String],sources:&[String],used:&mut std::collections::HashSet<String>,reference:Option<&Path>)->Result<VisualAsset>{
        let allow_stock=sources.is_empty()||sources.iter().any(|v|["pexels","pexels-photos","pixabay","pixabay-photos","commons","wikimedia"].contains(&v.to_ascii_lowercase().as_str()));
        let allow_cloudflare=sources.is_empty()||sources.iter().any(|v|v.eq_ignore_ascii_case("cloudflare"));
        let allow_ai=sources.iter().any(|v|["openai","openai-images","pollinations","ai","dalle","gpt-image"].contains(&v.to_ascii_lowercase().as_str()));
        anyhow::ensure!(allow_stock||allow_cloudflare||allow_ai,
            "No supported remote visual source is enabled. Select cloudflare, openai, pollinations, pexels, pixabay or commons.");
        // An empty source list retains automatic stock-vs-FLUX routing. An explicit list
        // is authoritative: attempt providers in the exact priority order chosen by Studio.
        if sources.is_empty(){
            let decision=image_router::choose_model(prompt,&self.config.cloudflare_image_model);
            let prefer_stock=self.config.cloudflare_image_model=="auto"&&decision.complexity==image_router::VisualComplexity::Standard;
            if prefer_stock{
                match self.generate_stock_visual(search_query,topic,prompt,scene,need_seconds,avoid,sources,used).await{
                    Ok(asset)=>Ok(asset),
                    Err(stock_error)=>self.generate_image(prompt,scene).await
                        .map_err(|image_error|anyhow::anyhow!("stock search failed ({stock_error:#}); FLUX image generation failed ({image_error:#})"))
                }
            }else{
                match self.generate_image(prompt,scene).await{
                    Ok(asset)=>Ok(asset),
                    Err(image_error)=>self.generate_stock_visual(search_query,topic,prompt,scene,need_seconds,avoid,sources,used).await
                        .map_err(|stock_error|anyhow::anyhow!("FLUX image generation failed ({image_error:#}); stock fallback failed ({stock_error:#})"))
                }
            }
        }else{
            let mut order=sources.iter().filter(|v|!v.eq_ignore_ascii_case("local")).map(|v|v.to_ascii_lowercase()).collect::<Vec<_>>();
            let source_priority=|source:&str|match source{"commons"|"wikimedia"=>0,"pixabay"=>1,"pixabay-photos"=>2,"pexels"=>3,"pexels-photos"=>4,_=>5};
            order.sort_by_key(|source|source_priority(source));
            let mut seen_sources=std::collections::HashSet::new();
            order.retain(|source|seen_sources.insert(source.clone()));
            let first=order.first().map(String::as_str).unwrap_or("");
            let stock_first=["pexels","pexels-photos","pixabay","pixabay-photos","commons","wikimedia"].contains(&first);
            if stock_first{
                match self.generate_stock_visual(search_query,topic,prompt,scene,need_seconds,avoid,sources,used).await{
                    Ok(asset)=>Ok(asset),
                    Err(stock_error)=>{
                        self.generate_selected_ai(prompt,scene,&order,reference).await
                            .map_err(|image_error|anyhow::anyhow!("selected stock sources failed ({stock_error:#}); selected AI sources failed ({image_error:#})"))
                    }
                }
            }else{
                match self.generate_selected_ai(prompt,scene,&order,reference).await{
                    Ok(asset)=>Ok(asset),
                    Err(image_error) if allow_stock=>self.generate_stock_visual(search_query,topic,prompt,scene,need_seconds,avoid,sources,used).await
                        .map_err(|stock_error|anyhow::anyhow!("selected AI sources failed ({image_error:#}); stock fallback failed ({stock_error:#})")),
                    Err(error)=>Err(error),
                }
            }
        }
    }

    async fn generate_selected_ai(&self,prompt:&str,scene:usize,order:&[String],reference:Option<&Path>)->Result<VisualAsset>{
        let mut errors=Vec::new();
        for source in order{
            let result=match source.as_str(){
                "openai"|"openai-images"|"ai"|"dalle"|"gpt-image"=>self.generate_openai_image(prompt,scene,reference).await,
                "pollinations"=>self.generate_pollinations_image(prompt,scene).await,
                
                "cloudflare"=>self.generate_image(prompt,scene).await,
                _=>continue,
            };
            match result{Ok(asset)=>return Ok(asset),Err(error)=>errors.push(format!("{source}: {error:#}"))}
        }
        anyhow::bail!("all selected AI image sources failed or were unavailable: {}",errors.join("; "))
    }

    async fn generate_local_visual(&self,query:&str,prompt:&str,scene:usize,mode:&str,style_key:&str)->Result<VisualAsset>{
        let root=PathBuf::from(self.config.string("MEDIA_DIR").unwrap_or("media")).join(".purffle_assets");
        tokio::fs::create_dir_all(&root).await?;
        let root=tokio::fs::canonicalize(&root).await.context("could not resolve local asset library directory")?;
        let (width,height)=crate::config::parse_resolution(self.config.string("RESOLUTION").unwrap_or("1080x1920"));
        let (width,height)=(width.max(360).min(4096),height.max(640).min(4096));
        let query=if query.trim().is_empty(){prompt}else{query};
        let is_character=mode.eq_ignore_ascii_case("character");
        let render_mode=if is_character{"character"}else if mode=="diagram"{"diagram"}else{"illustration"};
        let character=crate::visual_library::character_kind(&format!("{} {}",query,prompt)).to_owned();
        // Content-identical scenes share one cached asset regardless of scene index.
        // Distinct prompts already produce distinct content keys; per-shot angle prompts
        // remain intentionally different, so this does not collapse genuine visual variety.
        let variation=0u32;
        let key=crate::asset_library::asset_key_full(query,prompt,width,height,variation,mode,style_key);
        if let Some(existing)=crate::asset_library::get(&root,&key)?{
            if Path::new(&existing.path).extension().and_then(|v|v.to_str())==Some("png"){
                return Ok(VisualAsset{scene,part:0,model:format!("local:{render_mode}"),path:existing.path,cached:true,
                    is_image:true,media_key:key,prompt:prompt.to_owned(),credit:String::new()});
            }
            // The Studio character gallery may have registered the same identity as SVG.
            // Re-rasterize it below so the production renderer always receives a PNG.
        }
        let spec=crate::visual_library::VisualSpec{query:query.to_owned(),prompt:prompt.to_owned(),
            style:mode.to_owned(),mode:render_mode.to_owned(),style_key:style_key.to_owned(),
            variation,width,height,seed:variation as u64};
        let svg=crate::visual_library::make_visual(&spec);
        let svg_path=root.join(format!("{key}.svg"));
        let png_path=root.join(format!("{key}.png"));
        tokio::fs::write(&svg_path,&svg).await?;
        let render_svg=svg.clone();
        let render_path=png_path.clone();
        tokio::task::spawn_blocking(move||crate::visual_library::rasterize_png(&render_svg,&render_path,width,height))
            .await.context("native artwork rasterizer task failed")??;
        let now=chrono::Utc::now().to_rfc3339();
        let record=crate::asset_library::AssetRecord{
            key:key.clone(),query:query.chars().take(240).collect(),prompt:prompt.chars().take(800).collect(),width,height,variation,
            path:png_path.file_name().and_then(|v|v.to_str()).unwrap_or("").to_owned(),
            created_at:now.clone(),character:character.clone(),style_key:style_key.chars().take(160).collect(),
            visual_type:mode.to_owned(),uses:1,last_used_at:now,metadata:std::collections::BTreeMap::new()
        };
        let saved=crate::asset_library::register(&root,record)?;
        let _=tokio::fs::remove_file(svg_path).await;
        Ok(VisualAsset{scene,part:0,model:format!("local:{render_mode}"),path:saved.path,cached:false,
            is_image:true,media_key:key,prompt:prompt.to_owned(),credit:String::new()})
    }

    /// Recover a missing production shot using real media/artwork providers before
    /// falling back to the deliberately plain offline placeholder. This keeps the
    /// emergency path from degrading every provider hiccup into a flat PPM card.
    pub(crate) async fn generate_recovery_visual(&self,prompt:&str,scene:usize)->Result<VisualAsset>{
        let mut used=std::collections::HashSet::new();
        let mut failures=Vec::new();
        match self.generate_remote_visual(prompt,prompt,prompt,scene,10.0,&[],&[],&mut used,None).await{
            Ok(asset)=>return Ok(asset),
            Err(error)=>failures.push(format!("automatic stock/AI recovery: {error:#}")),
        }
        match self.generate_local_visual(prompt,prompt,scene,"illustration","purffle_recovery").await{
            Ok(asset)=>return Ok(asset),
            Err(error)=>failures.push(format!("native Rust local artwork recovery: {error:#}")),
        }
        match self.generate_offline_visual(prompt,scene).await{
            Ok(asset)=>Ok(asset),
            Err(error)=>Err(anyhow::anyhow!("all recovery visual paths failed: {}; offline fallback: {error:#}",failures.join("; "))),
        }
    }

    async fn generate_intentional_gradient(&self,prompt:&str,scene:usize)->Result<VisualAsset>{
        let mut asset=self.generate_offline_visual(prompt,scene).await?;
        asset.model="generated-gradient".into();
        asset.credit="Intentional abstract gradient visual".into();
        Ok(asset)
    }

    pub(crate) async fn generate_offline_visual(&self,prompt:&str,scene:usize)->Result<VisualAsset>{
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
        Ok(VisualAsset{scene,part:0,model:"offline-procedural".into(),path:path.display().to_string(),cached:true,is_image:true,media_key:String::new(),prompt:prompt.to_owned(),credit:String::new()})
    }

}

fn stock_stem(word:&str)->String{
 let mut w=word.to_ascii_lowercase();
 if w.len()<=3{return w;}
 if w.ends_with("ies")&&w.len()>4{w.truncate(w.len()-3);w.push('y');}
 else if ["sses","shes","ches","xes","zes","uses"].iter().any(|s|w.ends_with(s)){w.truncate(w.len()-2);}
 else if w.ends_with('s')&&!["ss","us","is"].iter().any(|s|w.ends_with(s)){w.pop();}
 if w.ends_with("ing")&&w.len()>5{w.truncate(w.len()-3);}
 else if w.ends_with("ed")&&w.len()>4{w.truncate(w.len()-2);}
 let b=w.as_bytes();
 if w.len()>3&&b[w.len()-1]==b[w.len()-2]&&b[w.len()-1]!=b'l'&&b[w.len()-1]!=b's'{w.pop();}
 if w.len()>3&&w.ends_with('e'){w.pop();}
 w
}
fn stock_terms(value:&str)->std::collections::HashSet<String>{
 let stop=["beautiful","amazing","surprising","photo","picture","photograph","image","images","illustration","video","clip","footage","cinematic","documentary","realistic","real","world","portrait","vertical","framing","visible","scene","shot","showing","show","closeup","close","up","the","and","for","with","from","that","this","into","over","under","near","high","quality","detailed","dramatic","lighting","composition","no","text","watermark","4k","hd","communicate","communicates","communicating","communicated"];
 value.to_lowercase().split(|c:char|!c.is_alphabetic()).filter(|w|w.chars().count()>1&&!stop.contains(w)).map(stock_stem).collect()
}
fn stock_relevance(item:&crate::media::MediaAsset,query:&str)->f64{
 let subject=stock_terms(query);if subject.is_empty(){return 0.0;}
 let evidence=stock_terms(&item.text);
 if item.source=="commons"{
  let filename=stock_terms(&item.title);let categories=stock_terms(&item.categories);let description=stock_terms(&item.description);let hits=subject.intersection(&filename).count();let category_hits=subject.intersection(&categories).count();let description_hits=subject.intersection(&description).count();
  let strong_hits=filename.union(&categories).filter(|word|subject.contains(*word)).count();
  if hits==0||(subject.len()>=3&&strong_hits<2){return 0.0;}
  let place_terms=["antarctica","arctic","moon","mars","earth"];
  if subject.iter().any(|w|place_terms.contains(&w.as_str())&&!filename.contains(w)&&!categories.contains(w)){return 0.0;}
  return (0.70_f64*hits as f64/subject.len() as f64+0.20_f64*category_hits as f64/subject.len() as f64+0.10_f64*description_hits as f64/subject.len() as f64).min(1.0);
 }
 if evidence.is_empty(){return 0.5;}
 subject.intersection(&evidence).count() as f64/subject.len() as f64
}
fn directed_stock_query(prompt:&str)->String{crate::media::director_search_query(prompt)}

fn simplify_stock_query(query:&str)->String{
 let stop=["the","a","an","of","and","in","on","with","for","to","at","by","from","closeup","how","what","why","when","where","who","show","explain","describe","tell","make","create","communicate","communicates","communicating","communicated"];
 query.to_lowercase().split(|c:char|!c.is_ascii_alphabetic())
  .filter(|word|!word.is_empty()&&!stop.contains(word)).take(2).collect::<Vec<_>>().join(" ")
}
fn strong_stock_match(item:&crate::media::MediaAsset,query:&str,directed:&str,prompt:&str)->bool{
 let tags=stock_terms(&format!("{} {} {}",item.text,item.categories,item.description));
 if tags.is_empty(){return false;}
 let query_terms=stock_terms(query);
 let target_terms={let t=stock_terms(directed);if t.is_empty(){query_terms.clone()}else{t}};
 let target_hits=target_terms.intersection(&tags).count();
 let query_hits=query_terms.intersection(&tags).count();
 let required=if target_terms.len()<=2{1}else{2};
 if target_hits<required||(target_hits as f64/target_terms.len().max(1) as f64)<0.30{return false;}
 if !query_terms.is_empty()&&query_hits==0&&target_hits<2{return false;}
 let upper=prompt.to_ascii_uppercase();
 if upper.contains("REAL-WORLD DOCUMENTARY FOOTAGE:")||upper.contains("REALISTIC EDITORIAL PHOTOGRAPH:"){
  let unwanted=stock_terms("cartoon animation animated anime illustration 3d render cgi christmas santa toy mascot logo ai generated abstract");
  if !tags.is_disjoint(&unwanted){return false;}
 }
 stock_relevance(item,query)>=0.34
}
impl GenerationEngine {
    async fn generate_local_media(&self,query:&str,scene:usize,avoid:&[String],used:&mut std::collections::HashSet<String>)->Result<VisualAsset>{
        let root=PathBuf::from(self.config.string("MEDIA_DIR").unwrap_or("media"));
        anyhow::ensure!(root.is_dir(),"local media directory does not exist: {}",root.display());
        let mut stack=vec![root.clone()];let mut candidates=Vec::<(usize,PathBuf,String)>::new();
        let wanted=crate::media::media_terms(query);
        let background=self.config.string("BACKGROUND_VIDEO").map(PathBuf::from);
        while let Some(directory)=stack.pop(){
            let mut entries=tokio::fs::read_dir(&directory).await?;
            while let Some(entry)=entries.next_entry().await?{
                let path=entry.path();let name=path.file_name().and_then(|v|v.to_str()).unwrap_or("");
                if name.starts_with('.')||name.eq_ignore_ascii_case("backgrounds")||name.eq_ignore_ascii_case(".purffle_assets"){continue;}
                let kind=entry.file_type().await?;
                if kind.is_dir(){stack.push(path);continue;}
                if !kind.is_file(){continue;}
                let ext=path.extension().and_then(|v|v.to_str()).unwrap_or("").to_ascii_lowercase();
                let is_video=["mp4","mov","m4v","webm","mkv"].contains(&ext.as_str());
                let is_image=["jpg","jpeg","png","webp"].contains(&ext.as_str());
                if !is_video&&!is_image{continue;}
                let canonical=tokio::fs::canonicalize(&path).await.unwrap_or(path.clone());
                if let Some(bg)=background.as_ref(){
                    let bg=tokio::fs::canonicalize(bg).await.unwrap_or(bg.clone());
                    if canonical==bg||(bg.is_dir()&&canonical.starts_with(&bg)){continue;}
                }
                let key=format!("local:{}",canonical.display());
                if avoid.contains(&key)||used.contains(&key){continue;}
                let stem=path.file_stem().and_then(|v|v.to_str()).unwrap_or("");
                let terms=crate::media::media_terms(stem);
                let overlap=wanted.intersection(&terms).count();
                candidates.push((overlap,canonical,key));
            }
        }
        anyhow::ensure!(!candidates.is_empty(),"no unused local media files were found in {}",root.display());
        candidates.sort_by(|a,b|b.0.cmp(&a.0).then_with(||a.1.cmp(&b.1)));
        let best_score=candidates[0].0;
        let chosen=if best_score>0{candidates.remove(0)}else{
            let seed=chrono::Utc::now().timestamp_nanos_opt().unwrap_or_default().unsigned_abs() as usize;
            candidates.swap_remove(seed%candidates.len())
        };
        used.insert(chosen.2.clone());
        let ext=chosen.1.extension().and_then(|v|v.to_str()).unwrap_or("").to_ascii_lowercase();
        let is_image=["jpg","jpeg","png","webp"].contains(&ext.as_str());
        Ok(VisualAsset{scene,part:0,model:if is_image{"local-media:image"}else{"local-media:video"}.into(),
            path:chosen.1.display().to_string(),cached:true,is_image,media_key:chosen.2,prompt:query.to_owned(),credit:String::new()})
    }

    async fn generate_stock_visual(&self,search_query:&str,topic:&str,prompt:&str,scene:usize,need_seconds:f64,avoid:&[String],sources:&[String],used:&mut std::collections::HashSet<String>)->Result<VisualAsset>{
        let (width,height)=crate::config::parse_resolution(self.config.string("RESOLUTION").unwrap_or("1080x1920"));
        let orientation=if width>height{"landscape"}else{"portrait"};
        let mut stock_sources=sources.iter().filter_map(|v|match v.to_ascii_lowercase().as_str(){
            "pexels"=>Some("pexels".to_owned()),"pexels-photos"=>Some("pexels-photos".to_owned()),
            "pixabay"=>Some("pixabay".to_owned()),"pixabay-photos"=>Some("pixabay-photos".to_owned()),
            "commons"|"wikimedia"=>Some("commons".to_owned()),_=>None
        }).collect::<Vec<_>>();
        let priority=|source:&str|match source{"commons"=>0,"pixabay"=>1,"pixabay-photos"=>2,"pexels"=>3,"pexels-photos"=>4,_=>5};
        stock_sources.sort_by_key(|source|priority(source));
        let mut seen_sources=std::collections::HashSet::new();
        stock_sources.retain(|source|seen_sources.insert(source.clone()));
        if stock_sources.is_empty(){stock_sources=vec!["commons".into(),"pixabay".into(),"pexels".into()];}
        let directed=directed_stock_query(prompt);
        let mut all_errors=Vec::new();
        for source in stock_sources{
            let queries=if source=="commons"{
                vec![directed.clone(),simplify_stock_query(search_query),simplify_stock_query(topic)]
            }else{vec![directed.clone(),search_query.trim().to_owned()]};
            let mut query_list=Vec::new();
            for query in queries{if !query.trim().is_empty()&&!query_list.iter().any(|v:&String|v.eq_ignore_ascii_case(&query)){query_list.push(query);}}
            query_list.truncate(2);
            for kind in ["video","photo"]{
                let mut combined=std::collections::HashMap::<String,crate::media::MediaAsset>::new();
                for query in &query_list{
                    let result=self.media.search(MediaSearch{
                        query:query.clone(),kind:kind.into(),orientation:orientation.into(),limit:18,
                        need_seconds:need_seconds.max(0.0),prefer_4k:self.config.boolean("PREFER_4K"),
                        sources:vec![source.clone()]
                    }).await;
                    match result{
                        Ok(items)=>for item in items{
                            let key=format!("{}:{}",item.source,item.id);
                            combined.entry(key).or_insert(item);
                        },
                        Err(error)=>all_errors.push(format!("{source}/{kind} '{query}': {error:#}")),
                    }
                }
                let mut candidates=Vec::new();
                for (key,item) in combined{
                    if item.url.trim().is_empty()||!item.url.starts_with("https://")||avoid.contains(&key)||used.contains(&key){continue;}
                    if !strong_stock_match(&item,search_query,&directed,prompt){continue;}
                    let relevance=stock_relevance(&item,search_query);
                    let shape=if item.height>item.width{"portrait"}else if item.width>item.height{"landscape"}else{"square"};
                    let orientation_score=if shape==orientation{2.5}else{0.0};
                    let resolution=if item.width.min(item.height)>=1080{1.0}else{0.0};
                    let duration=item.duration.unwrap_or(0.0);let need=need_seconds.max(4.0);
                    let duration_score=if item.kind=="video"{if duration>=need{2.0}else if duration>=need*0.6{1.0}else{0.0}}else{0.0};
                    let rank_score=2.0/(1.0+0.25*item.rank as f64);
                    let score=4.0*relevance+rank_score+orientation_score+resolution+duration_score;
                    candidates.push((score,item,key));
                }
                candidates.sort_by(|a,b|b.0.total_cmp(&a.0));
                if let Some((_,item,key))=candidates.into_iter().next(){
                    let directory=PathBuf::from(self.config.string("OUTPUT_DIR").unwrap_or("output_videos")).join("assets").join("stock");
                    let path=self.media.download(&item.url,&directory).await
                        .with_context(||format!("could not download {kind} media from {source}"))?;
                    used.insert(key.clone());
                    return Ok(VisualAsset{scene,part:0,model:format!("{}:{kind}",item.source),path:path.display().to_string(),cached:false,
                        is_image:kind=="photo",media_key:key,prompt:prompt.to_owned(),credit:item.attribution.clone()});
                }
            }
        }
        anyhow::bail!("no suitable stock visual found for '{}'; {}",search_query,all_errors.join("; "))
    }

    async fn send_image_with_retry<F>(&self,mut build:F,label:&str)->Result<reqwest::Response>
    where F:FnMut()->reqwest::RequestBuilder{
        let mut last_error=String::new();
        for attempt in 0..3{
            match build().send().await{
                Ok(response) if response.status().is_success()=>return Ok(response),
                Ok(response)=>{
                    let status=response.status();
                    let body=response.text().await.unwrap_or_default();
                    last_error=format!("HTTP {status}: {}",body.chars().take(500).collect::<String>());
                    if !status.is_server_error()&&status!=reqwest::StatusCode::TOO_MANY_REQUESTS{
                        anyhow::bail!("{label} request failed: {last_error}");
                    }
                }
                Err(error)=>last_error=error.to_string(),
            }
            if attempt<2{tokio::time::sleep(Duration::from_secs((attempt+1) as u64)).await;}
        }
        anyhow::bail!("{label} request failed after three attempts: {last_error}")
    }

    async fn generate_openai_image(&self,prompt:&str,scene:usize,reference:Option<&Path>)->Result<VisualAsset>{
        let key=self.config.string("OPENAI_API_KEY").context("OPENAI_API_KEY is required for the OpenAI image source")?;
        let model=self.config.string("IMAGE_MODEL").unwrap_or("gpt-image-1");
        let (width,height)=crate::config::parse_resolution(self.config.string("RESOLUTION").unwrap_or("1080x1920"));
        let dall_e=model.starts_with("dall-e");
        let size=if dall_e{if width>height{"1792x1024"}else if height>width{"1024x1792"}else{"1024x1024"}}
            else if width>height{"1536x1024"}else if height>width{"1024x1536"}else{"1024x1024"};
        let quality=if model=="dall-e-3"{"hd"}else if dall_e{"standard"}else{"medium"};
        let reference_bytes=if model.starts_with("gpt-image"){
            if let Some(path)=reference.filter(|p|p.is_file()){Some(tokio::fs::read(path).await?) }else{None}
        }else{None};
        let reference_hash=reference_bytes.as_ref().map(|b|ContentCache::key(&[b"reference",b]));
        let ref_key=reference_hash.as_deref().unwrap_or("");
        let cache_key=ContentCache::key(&[b"openai-image",model.as_bytes(),prompt.as_bytes(),size.as_bytes(),ref_key.as_bytes()]);
        if let Some(path)=self.cache.get(&cache_key,"png").await?{
            return Ok(VisualAsset{scene,part:0,model:format!("openai:{model}"),path:path.display().to_string(),cached:true,is_image:true,media_key:String::new(),prompt:prompt.to_owned(),credit:String::new()});
        }
        let response=if let Some(bytes)=reference_bytes.as_ref(){
            let filename=reference.and_then(|p|p.file_name()).and_then(|n|n.to_str()).unwrap_or("reference.png");
            let mime=if filename.to_ascii_lowercase().ends_with(".jpg")||filename.to_ascii_lowercase().ends_with(".jpeg"){"image/jpeg"}else{"image/png"};
            self.send_image_with_retry(||{
                let part=reqwest::multipart::Part::bytes(bytes.clone()).file_name(filename.to_owned()).mime_str(mime).expect("static image MIME is valid");
                let form=reqwest::multipart::Form::new()
                    .text("model",model.to_owned()).text("prompt",prompt.to_owned())
                    .text("n","1").text("size",size.to_owned()).text("quality","medium")
                    .part("image",part);
                self.http.post("https://api.openai.com/v1/images/edits").bearer_auth(key).multipart(form)
            },"OpenAI reference image edit").await?
        }else{
            self.send_image_with_retry(||self.http.post("https://api.openai.com/v1/images/generations").bearer_auth(key)
                .json(&{
                    let mut body=json!({"model":model,"prompt":prompt.to_owned(),"n":1,"size":size,"quality":quality});
                    if dall_e{body["response_format"]=json!("b64_json");}body
                }),
                "OpenAI image").await?
        };
        let body:Value=response.json().await.context("OpenAI image response was not JSON")?;
        let item=body["data"].as_array().and_then(|v|v.first()).context("OpenAI image response contained no data item")?;
        let bytes=if let Some(encoded)=item["b64_json"].as_str(){base64::Engine::decode(&base64::engine::general_purpose::STANDARD,encoded)?}
            else if let Some(url)=item["url"].as_str(){self.send_image_with_retry(||self.http.get(url),"OpenAI image download").await?.bytes().await?.to_vec()}
            else{anyhow::bail!("OpenAI image response contained neither b64_json nor url")};
        anyhow::ensure!(!bytes.is_empty(),"OpenAI returned an empty image");
        let path=self.cache.put_bytes(&cache_key,"png",&bytes).await?;
        let _=tokio::fs::write(path.with_extension("json"),serde_json::to_vec(&json!({"scene":scene,"model":model,"prompt":prompt,"width":width,"height":height,"reference_image":reference.map(|p|p.display().to_string())}))).await;
        Ok(VisualAsset{scene,part:0,model:format!("openai:{model}"),path:path.display().to_string(),cached:false,is_image:true,media_key:String::new(),prompt:prompt.to_owned(),credit:String::new()})
    }

    async fn generate_pollinations_image(&self,prompt:&str,scene:usize)->Result<VisualAsset>{
        let key=self.config.string("POLLINATIONS_API_KEY").filter(|v|!v.trim().is_empty());
        let (width,height)=crate::config::parse_resolution(self.config.string("RESOLUTION").unwrap_or("1080x1920"));
        let scale=(896.0_f64/(width.max(height).max(1) as f64)).min(1.0);
        let w=(((width as f64*scale/64.0).round() as u32)*64).max(512);
        let h=(((height as f64*scale/64.0).round() as u32)*64).max(512);
        let seed=(chrono::Utc::now().timestamp_nanos_opt().unwrap_or_default().unsigned_abs() as u64^scene as u64)%1_000_000_000+1;
        let url=format!("https://image.pollinations.ai/prompt/{}?width={w}&height={h}&nologo=true&model=flux&seed={seed}",percent_encode(&prompt.chars().take(900).collect::<String>()));
        let cache_key=ContentCache::key(&[b"pollinations",prompt.as_bytes(),w.to_string().as_bytes(),h.to_string().as_bytes()]);
        if let Some(path)=self.cache.get(&cache_key,"png").await?{
            return Ok(VisualAsset{scene,part:0,model:"pollinations:flux".into(),path:path.display().to_string(),cached:true,is_image:true,media_key:String::new(),prompt:prompt.to_owned(),credit:String::new()});
        }
        let _guard=POLLINATIONS_LOCK.lock().await;
        let response=self.send_image_with_retry(||{
            let request=self.http.get(url.clone()).timeout(Duration::from_secs(180));
            if let Some(key)=key.as_deref(){request.bearer_auth(key)}else{request}
        },"Pollinations image").await?;
        let bytes=response.bytes().await?;
        anyhow::ensure!(bytes.len()<=30*1024*1024,"Pollinations image exceeded the 30 MB download limit");
        anyhow::ensure!(!bytes.is_empty(),"Pollinations returned an empty image");
        let path=self.cache.put_bytes(&cache_key,"png",&bytes).await?;
        let _=tokio::fs::write(path.with_extension("json"),serde_json::to_vec(&json!({"scene":scene,"model":"pollinations:flux","prompt":prompt,"width":w,"height":h}))).await;
        Ok(VisualAsset{scene,part:0,model:"pollinations:flux".into(),path:path.display().to_string(),cached:false,is_image:true,media_key:String::new(),prompt:prompt.to_owned(),credit:String::new()})
    }

    async fn generate_image(&self,prompt:&str,scene:usize)->Result<VisualAsset>{
        let decision=image_router::choose_model(prompt,&self.config.cloudflare_image_model);
        let model=decision.model;
        anyhow::ensure!([image_router::SCHNELL,image_router::KLEIN_4B,image_router::DEV].contains(&model.as_str()),
            "Unsupported CLOUDFLARE_IMAGE_MODEL: {model}");
        match self.generate_cloudflare_model(prompt,scene,&model).await{
            Ok(asset)=>Ok(asset),
            Err(first_error)=>{
                let message=first_error.to_string().to_ascii_lowercase();
                if ["nsfw","safety","unsafe","moderation"].iter().any(|v|message.contains(v)){
                    let upper_prompt=prompt.to_ascii_uppercase();
                    let compact=upper_prompt.find("REUSABLE CHARACTER:").map(|index|&prompt[..index]).unwrap_or(prompt);
                    let unsafe_words=regex::Regex::new(r"(?i)\b(?:boy|girl|child|children|kid|kids|teenager|teen|minor|young person|bedroom|bed|sleeping|underwear|naked|nudity|sexual|blood|gore)\b")?;
                    let compact=unsafe_words.replace_all(compact,"character");
                    let compact=compact.split_whitespace().collect::<Vec<_>>().join(" ");
                    let safe=format!("Family-friendly fictional scene, fully clothed. {}. Clear composition, expressive faces, no text or watermark.",compact.chars().take(500).collect::<String>());
                    return self.generate_cloudflare_model(&safe,scene,&model).await
                        .map_err(|retry|anyhow::anyhow!("Cloudflare safety retry failed ({retry:#}); original request was rejected ({first_error:#})"));
                }
                if ["quota","insufficient neurons","not enough neurons","free allocation","daily limit","monthly limit","billing","402"].iter().any(|v|message.contains(v)){
                    return Err(first_error);
                }
                let fallback=if model==image_router::KLEIN_4B{image_router::SCHNELL}else{image_router::KLEIN_4B};
                tracing::warn!("Cloudflare image model {} failed for scene {}; trying one fallback {}: {first_error:#}",model.rsplit('/').next().unwrap_or(&model),scene,fallback.rsplit('/').next().unwrap_or(fallback));
                self.generate_cloudflare_model(prompt,scene,fallback).await
                    .map_err(|fallback_error|anyhow::anyhow!("Cloudflare image model {model} failed ({first_error:#}); fallback {fallback} failed ({fallback_error:#})"))
            }
        }
    }

    async fn generate_cloudflare_model(&self,prompt:&str,scene:usize,model:&str)->Result<VisualAsset>{
        let (account,token)=self.config.cloudflare_credentials()?;
        let (width,height)=crate::config::parse_resolution(self.config.string("RESOLUTION").unwrap_or("1080x1920"));
        let key=ContentCache::key(&[model.as_bytes(),prompt.as_bytes(),width.to_string().as_bytes(),height.to_string().as_bytes()]);
        if let Some(path)=self.cache.get(&key,"png").await?{
            let manifest=json!({"scene":scene,"model":model,"prompt":prompt,"width":width,"height":height});
            let _=tokio::fs::write(path.with_extension("json"),serde_json::to_vec(&manifest)?).await;
            return Ok(VisualAsset{scene,part:0,model:model.to_owned(),path:path.display().to_string(),cached:true,is_image:true,media_key:String::new(),prompt:prompt.to_owned(),credit:String::new()});
        }
        let url=format!("https://api.cloudflare.com/client/v4/accounts/{account}/ai/run/{model}");
        let scale=(896.0_f64/(width.max(height).max(1) as f64)).min(1.0);
        let image_width=(((width as f64*scale/64.0).round() as u32)*64).max(512).min(1920);
        let image_height=(((height as f64*scale/64.0).round() as u32)*64).max(512).min(1920);
        let response=self.send_image_with_retry(||{
            if model.ends_with("flux-1-schnell"){
                self.http.post(url.clone()).bearer_auth(token).json(&json!({"prompt":prompt.chars().take(2048).collect::<String>(),"steps":4}))
            }else{
                let mut form=reqwest::multipart::Form::new()
                    .text("prompt",prompt.chars().take(2048).collect::<String>())
                    .text("width",image_width.to_string()).text("height",image_height.to_string());
                if model.ends_with("flux-2-dev"){form=form.text("steps","25");}
                self.http.post(url.clone()).bearer_auth(token).multipart(form)
            }
        },"Cloudflare image").await?;
        let bytes=response.bytes().await?;
        let image_bytes=decode_cloudflare_image(&bytes)?;
        let path=self.cache.put_bytes(&key,"png",&image_bytes).await?;
        let manifest=json!({"scene":scene,"model":model,"prompt":prompt,"width":width,"height":height});
        let _=tokio::fs::write(path.with_extension("json"),serde_json::to_vec(&manifest)?).await;
        Ok(VisualAsset{scene,part:0,model:model.to_owned(),path:path.display().to_string(),cached:false,is_image:true,media_key:String::new(),prompt:prompt.to_owned(),credit:String::new()})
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
    #[test] fn language_tags_are_canonicalized_and_invalid_tags_rejected(){
        assert_eq!(canonical_language_tag(" hi-in "),Some("hi-IN".into()));
        assert_eq!(canonical_language_tag("pt-br"),Some("pt-BR".into()));
        assert_eq!(canonical_language_tag("en-US-extra"),None);
        assert_eq!(canonical_language_tag("e1-US"),None);
    }
    #[test] fn python_rounding_uses_ties_to_even(){assert_eq!(python_round_usize(12.5),12);assert_eq!(python_round_usize(13.5),14);}
    #[test] fn spoken_unit_count_matches_python_cjk_heuristic(){
        assert_eq!(spoken_units("你好世界","zh"),2);
        assert_eq!(spoken_units("こんにちは世界","ja"),3);
        assert_eq!(spoken_units("one two three","en"),3);
    }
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
    #[test] fn directed_stock_queries_share_python_scene_phrase_extraction(){
        assert_eq!(directed_stock_query("REAL-WORLD DOCUMENTARY FOOTAGE: Octopus swimming through kelp. Cinematic portrait framing, no text."),"Octopus swimming through kelp");
        assert_eq!(directed_stock_query("Unrealistic octopus footage. More details."),"Unrealistic octopus");
    }
    #[test] fn intentional_gradients_are_not_adaptive_reuse_candidates(){
        let asset=VisualAsset{scene:1,part:0,model:"generated-gradient".into(),path:"/tmp/gradient.ppm".into(),cached:true,is_image:true,media_key:String::new(),prompt:"ABSTRACT GRADIENT BACKGROUND: ocean at dusk".into(),credit:String::new()};
        assert_eq!(visual_asset_relevance(&asset,"ocean at dusk"),0.0);
    }
    #[test] fn detects_raw_png() {
        assert!(decode_cloudflare_image(b"\x89PNG\r\n\x1a\n").is_ok());
    }
    #[test] fn commons_stock_relevance_requires_distinct_filename_and_category_clues() {
        let item=crate::media::MediaAsset{
            source:"commons".into(),id:"1".into(),title:"File:Octopus.jpg".into(),
            url:"https://example.com/octopus.jpg".into(),preview:String::new(),kind:"photo".into(),
            width:1600,height:900,duration:None,attribution:String::new(),rank:0,text:String::new(),
            description:"marine animal".into(),categories:"Octopus".into()
        };
        // Repeating "octopus" in filename and category is one independent clue, not two.
        assert_eq!(stock_relevance(&item,"octopus marine animal"),0.0);
    }
}
