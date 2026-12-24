#![recursion_limit = "512"]

use anyhow::{Context, Result};
use clap::{Parser, Subcommand};
use purffle_engine::{config::EngineConfig, history::History, server, VERSION};
use serde_json::json;
use std::{path::PathBuf, process::Command};
use tracing_subscriber::EnvFilter;

#[derive(Debug, Parser)]
#[command(name = "purffle-engine", version = VERSION, about = "Purffle high-performance Rust engine")]
struct Cli {
    #[arg(long,global=true,help="Load configuration from this environment file")]
    env_file:Option<PathBuf>,
    #[arg(short='v',long,global=true,help="Enable debug logging")]
    verbose:bool,
    #[command(subcommand)]
    command: CommandKind,
}

#[derive(Debug, Subcommand)]
enum CommandKind {
    /// Start the Rust engine HTTP service.
    Serve {
        #[arg(long, env = "PURFFLE_ENGINE_HOST", default_value = "127.0.0.1")]
        host: String,
        #[arg(long, env = "PURFFLE_ENGINE_PORT", default_value_t = 8766)]
        port: u16,
    },
    /// Start the Studio dashboard on the familiar default port.
    Studio { #[arg(long, env = "PURFFLE_ENGINE_HOST", default_value = "127.0.0.1")] host:String, #[arg(long,default_value_t=8766)] port:u16 },
    /// Diagnose runtime dependencies and configuration without exposing secrets.
    Doctor {
        /// Emit machine-readable JSON.
        #[arg(long)]
        json: bool,
    },
    /// Print the effective non-secret settings.
    Config {
        /// Emit compact JSON instead of the default readable JSON.
        #[arg(long)]
        compact: bool,
    },
    /// Show recent video history from the Rust database.
    History {
        #[arg(long, default_value_t = 25)]
        limit: usize,
        #[arg(long)]
        json: bool,
    },
    /// Show saved idea queue entries.
    Ideas {
        #[arg(long, default_value = "pending")]
        status: String,
        #[arg(long, default_value_t = 50)]
        limit: usize,
        #[arg(long)]
        add:Option<String>,
        #[arg(long)]
        style:Option<String>,
        #[arg(long)]
        remove:Option<i64>,
        #[arg(long)]
        clear:bool,
        #[arg(long)]
        json: bool,
    },
    /// Generate one video through the running Studio service.
    Make { #[arg(long)] topic:Option<String>, #[arg(long)] url:Option<String>, #[arg(long)] from_file:Option<String>, #[arg(long)] script:Option<PathBuf>, #[arg(long)] style:Option<String>, #[arg(long,visible_alias="lang")] language:Option<String>, #[arg(long)] duration:Option<u32>, #[arg(long)] aspect:Option<String>, #[arg(long,default_value_t=1)] count:usize, #[arg(long)] also_lang:Option<String>, #[arg(long)] no_music:bool, #[arg(long)] no_review:bool, #[arg(long)] tts:Option<String>, #[arg(long)] voice:Option<String>, #[arg(long)] voice_b:Option<String>, #[arg(long)] grade:Option<String>, #[arg(long)] caption_style:Option<String>, #[arg(long)] caption_position:Option<String>, #[arg(long)] transition:Option<String>, #[arg(long)] resolution:Option<String>, #[arg(long)] fps:Option<u32>, #[arg(long)] no_sfx:bool, #[arg(long)] no_emoji:bool, #[arg(long)] upload:bool, #[arg(long)] no_upload:bool, #[arg(long)] no_jump_cuts:bool, #[arg(long)] no_zoom:bool, #[arg(long)] no_ken_burns:bool, #[arg(long)] no_progress:bool, #[arg(long)] no_hook:bool, #[arg(long)] watermark:Option<String>, #[arg(long,visible_alias="background")] background_video:Option<String>, #[arg(long,visible_alias="layout")] background_layout:Option<String>, #[arg(long)] music_volume:Option<f64>, #[arg(long)] voice_volume:Option<f64>, #[arg(long)] sfx_volume:Option<f64>, #[arg(long)] crf:Option<u32>, #[arg(long)] provider:Option<String>, #[arg(long)] model:Option<String>, #[arg(long)] visuals:Option<String>, #[arg(long)] encoder:Option<String>, #[arg(long)] source:Option<String>, #[arg(long)] niche:Vec<String>, #[arg(long)] privacy:Option<String>, #[arg(long)] publish_to:Option<String>, #[arg(long)] publish_times:Option<String> },
    /// Render a local no-key demo video with procedural visuals and silent narration.
    Demo { #[arg(long,default_value="A short visual tour of curiosity")] topic:String, #[arg(long,default_value="explainer")] style:String, #[arg(long,visible_alias="lang",default_value="en")] language:String, #[arg(long,default_value_t=40)] duration:u32 },
    /// Draft a script without rendering.
    Draft { #[arg(long)] topic:Option<String>, #[arg(long)] url:Option<String>, #[arg(long)] from_file:Option<String>, #[arg(long,default_value="auto")] style:String, #[arg(long,visible_alias="lang",default_value="en")] language:String, #[arg(long,default_value_t=40)] duration:u32 },
    /// Clip a local or remote source video.
    Clip { source:String, #[arg(long)] count:Option<usize>, #[arg(long)] crop:Option<String>, #[arg(long)] prompt:Option<String>, #[arg(long)] no_jump_cuts:bool, #[arg(long)] no_zoom:bool, #[arg(long)] min_seconds:Option<u32>, #[arg(long)] max_seconds:Option<u32>, #[arg(long)] upload:bool, #[arg(long)] no_upload:bool },
    /// Plan ideas into the Studio queue.
    Plan { #[arg(long,default_value_t=10)] count:usize, #[arg(long)] niche:Vec<String> },
    /// Upload a rendered video by history ID.
    Upload { #[arg(long)] id:Option<i64>, #[arg(long)] pending:bool },
    /// Create a translated video variant while reusing the original visuals.
    Translate { id:i64, #[arg(long)] language:String },
    /// Run one or more autopilot cycles. No count means continue until interrupted.
    Run { #[arg(long)] count:Option<usize>, #[arg(long)] once:bool, #[arg(long)] batch:Option<usize>, #[arg(long)] workers:Option<usize>, #[arg(long)] delay:Option<u64>, #[arg(long)] topic:Option<String>, #[arg(long)] source:Option<String>, #[arg(long)] niche:Vec<String>, #[arg(long)] style:Option<String>, #[arg(long,visible_alias="lang")] language:Option<String>, #[arg(long)] duration:Option<u32>, #[arg(long)] provider:Option<String>, #[arg(long)] model:Option<String>, #[arg(long)] tts:Option<String>, #[arg(long)] voice:Option<String>, #[arg(long)] voice_b:Option<String>, #[arg(long)] no_review:bool, #[arg(long)] also_lang:Option<String>, #[arg(long)] visuals:Option<String>, #[arg(long)] caption_style:Option<String>, #[arg(long)] caption_position:Option<String>, #[arg(long)] grade:Option<String>, #[arg(long)] transition:Option<String>, #[arg(long)] aspect:Option<String>, #[arg(long)] resolution:Option<String>, #[arg(long)] fps:Option<u32>, #[arg(long)] encoder:Option<String>, #[arg(long)] no_music:bool, #[arg(long)] no_jump_cuts:bool, #[arg(long)] no_zoom:bool, #[arg(long)] no_ken_burns:bool, #[arg(long)] no_progress:bool, #[arg(long)] no_hook:bool, #[arg(long)] watermark:Option<String>, #[arg(long)] music_volume:Option<f64>, #[arg(long)] voice_volume:Option<f64>, #[arg(long)] sfx_volume:Option<f64>, #[arg(long)] crf:Option<u32>, #[arg(long,visible_alias="background")] background_video:Option<String>, #[arg(long,visible_alias="layout")] background_layout:Option<String>, #[arg(long)] no_sfx:bool, #[arg(long)] no_emoji:bool, #[arg(long)] no_upload:bool, #[arg(long)] privacy:Option<String>, #[arg(long)] publish_times:Option<String>, #[arg(long)] publish_to:Option<String> },
    /// Refresh and show channel analytics.
    Stats { #[arg(long,default_value_t=25)] limit:usize },
    /// Start the browser-based YouTube OAuth flow and print its URL.
    Auth,
    /// List configured model providers.
    Providers,
    /// List neural voices for a language.
    Voices { #[arg(long)] lang:Option<String> },
    /// Run an MCP stdio server; a local Studio service is started automatically when needed.
    Mcp {
        #[arg(long, env = "PURFFLE_ENGINE_URL", default_value = "http://127.0.0.1:8766")]
        url: String,
        /// Optional Studio API token. Prefer PURFFLE_ENGINE_TOKEN in the environment.
        #[arg(long, env = "PURFFLE_ENGINE_TOKEN", default_value = "")]
        token: String,
    },
    /// Print version information.
    Version,
}

async fn run_api(name:&str,args:serde_json::Value)->Result<serde_json::Value>{
    let url=std::env::var("PURFFLE_ENGINE_URL").unwrap_or_else(|_|"http://127.0.0.1:8766".into());
    let token=std::env::var("PURFFLE_ENGINE_TOKEN").unwrap_or_default();
    purffle_engine::mcp::run_tool(&url,&token,name,args).await
}

fn load_environment_from_args(args:&[std::ffi::OsString])->Result<()>{
 let mut index=0usize;
 while index<args.len(){
  let current=args[index].to_string_lossy();
  if current=="--env-file"{
   let path=args.get(index+1).context("--env-file requires a path")?;
   dotenvy::from_path_override(PathBuf::from(path.as_os_str())).context("could not load --env-file")?;
   return Ok(());
  }
  if let Some(path)=current.strip_prefix("--env-file="){
   dotenvy::from_path_override(PathBuf::from(path)).context("could not load --env-file")?;
   return Ok(());
  }
  index+=1;
 }
 dotenvy::dotenv().ok();
 Ok(())
}

fn history_path(config: &EngineConfig) -> PathBuf {
    PathBuf::from(config.string("DATA_DIR").unwrap_or(".purffle_assets")).join("history.db")
}

fn command_check(name: &str, args: &[&str]) -> (bool, String) {
    match Command::new(name).args(args).output() {
        Ok(output) if output.status.success() => {
            let text = String::from_utf8_lossy(&output.stdout);
            (true, text.lines().next().unwrap_or("available").trim().to_owned())
        }
        Ok(output) => (false, format!("exited with {}", output.status)),
        Err(_) => (false, "not found on PATH".into()),
    }
}

fn autopilot_should_stop(once:bool,count:Option<usize>,produced:usize,empty_batches:usize)->bool{ once || count.is_some_and(|n|produced>=n) || empty_batches>=3 }

fn comma_number(value:i64)->String{
    let digits=value.max(0).to_string();let mut grouped=String::new();
    for (index,ch) in digits.chars().rev().enumerate(){if index>0&&index%3==0{grouped.push(',');}grouped.push(ch);}
    grouped.chars().rev().collect()
}

fn print_json(value: &serde_json::Value, compact: bool) -> Result<()> {
    if compact { println!("{}", serde_json::to_string(value)?); }
    else { println!("{}", serde_json::to_string_pretty(value)?); }
    Ok(())
}

fn doctor(config: &EngineConfig, as_json: bool) -> Result<()> {
    let ffmpeg = command_check("ffmpeg", &["-version"]);
    let ffprobe = command_check("ffprobe", &["-version"]);
    let yt_dlp = command_check("yt-dlp", &["--version"]);
    let whisper = command_check("whisper-cli", &["--help"]);
    let provider = purffle_engine::providers::resolve_provider(config)
        .map(|p| format!("{} / {}", p.name, p.model))
        .unwrap_or_else(|e| format!("not configured: {e:#}"));
    let history = history_path(config);
    let history_ok = history.parent().is_some_and(|p| p.exists() || std::fs::create_dir_all(p).is_ok());
    let checks = vec![
        json!({"name":"Rust engine","ok":true,"detail":VERSION,"required":true}),
        json!({"name":"FFmpeg","ok":ffmpeg.0,"detail":ffmpeg.1,"required":true}),
        json!({"name":"FFprobe","ok":ffprobe.0,"detail":ffprobe.1,"required":true}),
        json!({"name":"yt-dlp","ok":yt_dlp.0,"detail":yt_dlp.1,"required":false}),
        json!({"name":"Whisper CLI","ok":whisper.0,"detail":whisper.1,"required":false}),
        json!({"name":"LLM provider","ok":!provider.starts_with("not configured"),"detail":provider,"required":true}),
        json!({"name":"History directory","ok":history_ok,"detail":history.display().to_string(),"required":true}),
        json!({"name":"Cloudflare image route","ok":config.cloudflare_account_id.is_some() && config.cloudflare_api_token.is_some(),"detail":config.cloudflare_image_model,"required":false}),
    ];
    let report = json!({"engine":"purffle-engine","version":VERSION,"checks":checks});
    if as_json { print_json(&report, false)?; }
    else {
        println!("Purffle Rust Engine {VERSION}");
        for item in report["checks"].as_array().context("doctor checks missing")? {
            let mark = if item["ok"].as_bool().unwrap_or(false) { "OK" } else if item["required"].as_bool().unwrap_or(false) { "MISSING" } else { "OPTIONAL" };
            println!("[{mark}] {} — {}", item["name"].as_str().unwrap_or("check"), item["detail"].as_str().unwrap_or(""));
        }
        println!("Secrets are never printed.");
    }
    Ok(())
}

#[tokio::main]
async fn main() -> Result<()> {
    let raw_args=std::env::args_os().skip(1).collect::<Vec<_>>();
    load_environment_from_args(&raw_args)?;
    let cli=Cli::parse();
    let default_filter=if cli.verbose{"debug"}else{"info"};
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new(default_filter)))
        .init();

    match cli.command {
        CommandKind::Make { topic, url, from_file, script, style, language, duration, aspect, count, also_lang, no_music, no_review, tts, voice, voice_b, grade, caption_style, caption_position, transition, resolution, fps, no_sfx, no_emoji, upload, no_upload, no_jump_cuts, no_zoom, no_ken_burns, no_progress, no_hook, watermark, background_video, background_layout, music_volume, voice_volume, sfx_volume, crf, provider, model, visuals, encoder, source, niche, privacy, publish_to, publish_times } => {
            let script_value=if let Some(path)=script{Some(serde_json::from_str::<serde_json::Value>(&std::fs::read_to_string(path)?)?)}else{None};
            let info=run_api("info",json!({})).await?;
            let configured_upload=info.pointer("/settings/UPLOAD").and_then(serde_json::Value::as_bool).unwrap_or(false);
            let upload_requested=if no_upload{false}else if upload{true}else{configured_upload};
            // Omitted generation options inherit the effective Studio configuration.
            let style=style.unwrap_or_else(||info.pointer("/settings/SCRIPT_STYLE").and_then(serde_json::Value::as_str).unwrap_or("auto").to_owned());
            let language=language.unwrap_or_else(||info.pointer("/settings/LANGUAGE").and_then(serde_json::Value::as_str).unwrap_or("en").to_owned());
            let duration=duration.unwrap_or_else(||info.pointer("/settings/TARGET_SECONDS").and_then(serde_json::Value::as_u64).unwrap_or(40) as u32);
            let aspect=aspect.unwrap_or_else(||std::env::var("ASPECT").ok().filter(|v|!v.trim().is_empty()).unwrap_or_else(||"9:16".into()));
            let background_layout=background_layout.unwrap_or_else(||info.pointer("/settings/BACKGROUND_LAYOUT").and_then(serde_json::Value::as_str).unwrap_or("full").to_owned());
            for _ in 0..count.max(1){
                let value=run_api("make_short",json!({"topic":topic,"url":url,"from_file":from_file,"script":script_value,
                    "style":style,"language":language,"duration":duration,"aspect":aspect,"music":if no_music{Some(false)}else{None},
                    "no_review":no_review,"tts":tts,"voice":voice,"voice_b":voice_b,"grade":grade,
                    "caption_style":caption_style,"caption_position":caption_position,"transition":transition,"resolution":resolution,"fps":fps,
                    "sound_effects":if no_sfx{Some(false)}else{None},"no_emoji":no_emoji,
                    "upload":upload_requested,
                    "clip_jump_cuts":if no_jump_cuts{Some(false)}else{None},"clip_zoom":if no_zoom{Some(false)}else{None},
                    "ken_burns":if no_ken_burns{Some(false)}else{None},"progress_bar":if no_progress{Some(false)}else{None},"hook_overlay":if no_hook{Some(false)}else{None},"watermark":watermark,
                    "background_video":background_video,"background_layout":background_layout,"music_volume":music_volume,
                    "voice_volume":voice_volume,"sfx_volume":sfx_volume,"crf":crf,"provider":provider,"model":model,"visual_sources":visuals.as_deref().map(|v|v.split(',').map(str::trim).filter(|s|!s.is_empty()).collect::<Vec<_>>()),"encoder":encoder,"source":source,"niches":niche,"privacy":privacy,"publish_to":publish_to.as_deref().map(|v|v.split(',').map(str::trim).filter(|s|!s.is_empty()).collect::<Vec<_>>()),
                    "also_languages":also_lang.as_deref().map(|v|v.split(',').map(str::trim).filter(|s|!s.is_empty()).collect::<Vec<_>>()),"publish_times":publish_times.as_deref().map(|v|v.split(',').map(str::trim).filter(|s|!s.is_empty()).collect::<Vec<_>>())})).await?;
                print_json(&value,false)?;
            }
        }
        CommandKind::Demo { topic, style, language, duration } => {
            let value=run_api("make_short",json!({"topic":topic,"style":style,"language":language,"duration":duration,
                "offline_demo":true,"music":false,"tts":"silent","no_review":true})).await?;
            print_json(&value,false)?;
        }
        CommandKind::Draft { topic, url, from_file, style, language, duration } => {
            let value=run_api("draft_script",json!({"topic":topic,"url":url,"from_file":from_file,"style":style,"language":language,"duration":duration})).await?;
            print_json(&value,false)?;
        }
        CommandKind::Clip { source, count, crop, prompt, no_jump_cuts, no_zoom, min_seconds, max_seconds, upload, no_upload } => {
            let info=run_api("info",json!({})).await?;
            let configured_upload=info.pointer("/settings/UPLOAD").and_then(serde_json::Value::as_bool).unwrap_or(false);
            let upload_requested=if no_upload{false}else if upload{true}else{configured_upload};
            let configured_count=info.pointer("/settings/CLIP_COUNT").and_then(serde_json::Value::as_u64).unwrap_or(3) as usize;
            let configured_crop=info.pointer("/settings/CLIP_CROP").and_then(serde_json::Value::as_str).unwrap_or("center").to_owned();
            let min_seconds=min_seconds.unwrap_or_else(||info.pointer("/settings/CLIP_MIN_SECONDS").and_then(serde_json::Value::as_u64).unwrap_or(20) as u32);
            let max_seconds=max_seconds.unwrap_or_else(||info.pointer("/settings/CLIP_MAX_SECONDS").and_then(serde_json::Value::as_u64).unwrap_or(58) as u32);
            let value=run_api("clip_video",json!({"source":source,"count":count.unwrap_or(configured_count),"crop":crop.unwrap_or(configured_crop),"prompt":prompt,
                "jump_cuts":if no_jump_cuts{Some(false)}else{None},"zoom":if no_zoom{Some(false)}else{None},"min_seconds":min_seconds,"max_seconds":max_seconds,"upload":upload_requested})).await?;
            print_json(&value,false)?;
        }
        CommandKind::Plan { count, niche } => {
            let value=run_api("plan_ideas",json!({"count":count,"niches":niche})).await?;
            print_json(&value,false)?;
        }
        CommandKind::Upload { id, pending } => {
            if pending {
                let value=run_api("upload_pending",json!({})).await?;
                print_json(&value,false)?;
            } else {
                let id=id.context("use --id ID or --pending")?;
                let value=run_api("upload_video",json!({"id":id})).await?;
                print_json(&value,false)?;
            }
        }
        CommandKind::Translate { id, language } => {
            let value=run_api("translate_video",json!({"id":id,"language":language})).await?;
            print_json(&value,false)?;
        }
        CommandKind::Run { count, once, batch, workers, delay, topic, source, niche, style, language, duration, provider, model, tts, voice, voice_b, no_review, also_lang, visuals, caption_style, caption_position, grade, transition, aspect, resolution, fps, encoder, no_music, no_jump_cuts, no_zoom, no_ken_burns, no_progress, no_hook, watermark, music_volume, voice_volume, sfx_volume, crf, background_video, background_layout, no_sfx, no_emoji, no_upload, privacy, publish_times, publish_to } => {
            let info=run_api("info",json!({})).await?;
            let configured_upload=info.pointer("/settings/UPLOAD").and_then(serde_json::Value::as_bool).unwrap_or(false);
            let upload=if no_upload{false}else{std::env::var("UPLOAD").map(|v|matches!(v.trim().to_ascii_lowercase().as_str(),"1"|"true"|"yes"|"on")).unwrap_or(configured_upload)};
            let overrides=json!({
                "topic":topic,"source":source,"niches":niche,"style":style,"language":language,"duration":duration,
                "provider":provider,"model":model,"tts":tts,"voice":voice,"voice_b":voice_b,"no_review":no_review,
                "also_languages":also_lang.as_deref().map(|v|v.split(',').map(str::trim).filter(|s|!s.is_empty()).collect::<Vec<_>>()),
                "visual_sources":visuals.as_deref().map(|v|v.split(',').map(str::trim).filter(|s|!s.is_empty()).collect::<Vec<_>>()),
                "caption_style":caption_style,"caption_position":caption_position,"grade":grade,"transition":transition,
                "aspect":aspect,"resolution":resolution,"fps":fps,"encoder":encoder,
                "music":if no_music{Some(false)}else{None},"clip_jump_cuts":if no_jump_cuts{Some(false)}else{None},"clip_zoom":if no_zoom{Some(false)}else{None},
                "ken_burns":if no_ken_burns{Some(false)}else{None},"progress_bar":if no_progress{Some(false)}else{None},"hook_overlay":if no_hook{Some(false)}else{None},"watermark":watermark,
                "music_volume":music_volume,"voice_volume":voice_volume,"sfx_volume":sfx_volume,"crf":crf,"background_video":background_video,"background_layout":background_layout,
                "sound_effects":if no_sfx{Some(false)}else{None},"no_emoji":no_emoji,"upload":upload,"privacy":privacy,
                "publish_times":publish_times.as_deref().map(|v|v.split(',').map(str::trim).filter(|s|!s.is_empty()).collect::<Vec<_>>()),
                "publish_to":publish_to.as_deref().map(|v|v.split(',').map(str::trim).filter(|s|!s.is_empty()).collect::<Vec<_>>())
            });
            let batch_size=batch.unwrap_or_else(||info.pointer("/settings/BATCH_SIZE").and_then(serde_json::Value::as_u64).unwrap_or(1) as usize).clamp(1,20);
            let concurrency=workers.unwrap_or_else(||info.pointer("/settings/WORKERS").and_then(serde_json::Value::as_u64).unwrap_or(1) as usize).clamp(1,8);
            let pause=delay.unwrap_or_else(||info.pointer("/settings/BATCH_DELAY").and_then(serde_json::Value::as_u64).unwrap_or(60));
            let mut made=0usize;
            let mut empty_batches=0usize;
            loop {
                if autopilot_should_stop(once,count,made,empty_batches){break;}
                let target=count.map(|n|batch_size.min(n.saturating_sub(made))).unwrap_or(batch_size);
                if target==0{break;}
                let mut launches=tokio::task::JoinSet::new();
                for _ in 0..target {
                    let mut request=overrides.clone();
                    request["upload"]=json!(upload);
                    request["workers"]=json!(concurrency);
                    launches.spawn(async move {run_api("make_next",request).await});
                }
                let mut job_ids=Vec::new();
                while let Some(result)=launches.join_next().await {
                    match result {
                        Ok(Ok(queued))=>{
                            print_json(&queued,false)?;
                            if let Some(id)=queued["job"].as_u64(){job_ids.push(id);}
                            else{eprintln!("Auto Creator did not return a job ID for one batch item.");}
                        }
                        Ok(Err(e))=>eprintln!("Could not queue an Auto Creator job: {e:#}"),
                        Err(e)=>eprintln!("Auto Creator queue task failed: {e}"),
                    }
                }
                let mut polls=tokio::task::JoinSet::new();
                for job_id in job_ids {
                    polls.spawn(async move {
                        loop {
                            match run_api("job_status",json!({"id":job_id})).await {
                                Ok(job)=>{
                                    let status=job["status"].as_str().unwrap_or("unknown");
                                    if matches!(status,"done"|"completed"|"succeeded"|"failed"|"cancelled"|"interrupted"){
                                        return Ok::<serde_json::Value,anyhow::Error>(job);
                                    }
                                }
                                Err(e)=>return Err(e),
                            }
                            tokio::time::sleep(std::time::Duration::from_secs(2)).await;
                        }
                    });
                }
                let mut succeeded=0usize;
                while let Some(result)=polls.join_next().await {
                    match result {
                        Ok(Ok(job))=>{
                            if matches!(job["status"].as_str(),Some("done"|"completed"|"succeeded")){succeeded+=1;}
                            print_json(&job,false)?;
                        }
                        Ok(Err(e))=>eprintln!("Auto Creator status polling failed: {e:#}"),
                        Err(e)=>eprintln!("Auto Creator polling task failed: {e}"),
                    }
                }
                made+=succeeded;
                empty_batches=if succeeded==0{empty_batches+1}else{0};
                if empty_batches>=3{eprintln!("Three batches in a row produced nothing; stopping Auto Creator. Check the preceding job errors.");}
                if autopilot_should_stop(once,count,made,empty_batches){break;}
                tokio::time::sleep(std::time::Duration::from_secs(pause)).await;
            }
        }
        CommandKind::Stats { limit } => {
            let refreshed=run_api("stats",json!({})).await?;
            let all_rows=run_api("history",json!({"limit":500})).await?.as_array().cloned().unwrap_or_default();
            let has_live=all_rows.iter().any(|row|row["youtube_id"].as_str().is_some_and(|id|!id.is_empty()));
            let mut rows=all_rows.into_iter().filter(|row|!row["views"].is_null()).collect::<Vec<_>>();
            rows.sort_by(|a,b|b["views"].as_i64().unwrap_or(0).cmp(&a["views"].as_i64().unwrap_or(0)));
            if rows.is_empty(){println!("No stats yet.");if has_live&&refreshed["updated"].as_u64().unwrap_or(0)==0{anyhow::bail!("Upload some videos first, and set YOUTUBE_API_KEY or connect YouTube again with LEARN_FROM_STATS=true.");}return Ok(());}
            println!("{:>9} {:>7} {:>5}  TITLE","VIEWS","LIKES","SCORE");
            for row in rows.iter().take(limit.clamp(1,1000)){
                let score=row["score"].as_i64().map(|v|v.to_string()).or_else(||row["score"].as_f64().map(|v|format!("{v:.0}"))).unwrap_or_else(||"-".into());
                println!("{:>9} {:>7} {:>5}  {}",comma_number(row["views"].as_i64().unwrap_or(0)),comma_number(row["likes"].as_i64().unwrap_or(0)),score,row["title"].as_str().unwrap_or("(untitled)"));
            }
            let calibration=&refreshed["report"]["calibration"];
            let correlation=calibration["score_vs_views"].as_f64().map(|v|format!("ρ = {v:.2}, ")).unwrap_or_default();
            println!("\nRetention score vs views: {}{} ({} scored video(s) public for 2+ days)",correlation,calibration["verdict"].as_str().unwrap_or("not enough mature data"),calibration["scored"].as_u64().unwrap_or(0));
            if let Some(styles)=calibration["styles"].as_array(){if !styles.is_empty(){let summary=styles.iter().take(6).map(|item|format!("{} {} ({})",item["style"].as_str().unwrap_or("other"),comma_number(item["median_views"].as_u64().unwrap_or(0) as i64),item["videos"].as_u64().unwrap_or(0))).collect::<Vec<_>>().join(", ");println!("Median views by format: {summary}");}}
            if let Some(hours)=calibration["hours"].as_array(){if !hours.is_empty(){let summary=hours.iter().take(5).map(|item|format!("{:02}:00 {}",item["hour"].as_u64().unwrap_or(0),comma_number(item["median_views"].as_u64().unwrap_or(0) as i64))).collect::<Vec<_>>().join(", ");println!("Best publish hours (local): {summary}");}}
        }
        CommandKind::Auth => { let value=run_api("auth",json!({})).await?;println!("Open this URL to connect YouTube:\n{}",value["url"].as_str().unwrap_or("")); }
        CommandKind::Providers => { let value=run_api("providers",json!({})).await?;print_json(&value,false)?; }
        CommandKind::Voices { lang } => { let params=lang.map(|lang|json!({"lang":lang})).unwrap_or_else(||json!({}));let value=run_api("voices",params).await?;print_json(&value,false)?; }
        CommandKind::Mcp { url, token } => { purffle_engine::mcp::serve(url, token).await?; }
        CommandKind::Version => println!("purffle-engine {VERSION}"),
        CommandKind::Doctor { json } => {
            let cfg = EngineConfig::from_env()?;
            doctor(&cfg, json)?;
        }
        CommandKind::Config { compact } => {
            let cfg = EngineConfig::from_env()?;
            print_json(&json!({"worker_limit":cfg.worker_limit,"http_timeout_secs":cfg.http_timeout_secs,
                "cache_dir":cfg.cache_dir,"settings":cfg.public_settings()}), compact)?;
        }
        CommandKind::History { limit, json: as_json } => {
            let cfg = EngineConfig::from_env()?;
            let db = History::open(&history_path(&cfg))?;
            let rows = db.recent(limit.clamp(1, 1000))?;
            if as_json { print_json(&json!(rows), false)?; }
            else {
                if rows.is_empty() { println!("No videos yet."); }
                else {
                    println!("{:>4}  {:19}  {:9}  TITLE", "ID", "CREATED", "STATUS");
                    for row in &rows {
                        let created=row["created_at"].as_str().unwrap_or("").chars().take(19).collect::<String>();
                        let title=row["title"].as_str().or(row["subject"].as_str()).unwrap_or("(untitled)");
                        let link=row["youtube_id"].as_str().filter(|v|!v.is_empty())
                            .map(|id|format!("  https://youtube.com/shorts/{id}")).unwrap_or_default();
                        println!("{:>4}  {:19}  {:9}  {}{}",row["id"].as_i64().unwrap_or_default(),
                            created,row["status"].as_str().unwrap_or("unknown"),title,link);
                    }
                    let stats=db.stats()?;
                    if !stats.is_empty() {
                        let summary=stats.iter().map(|(key,value)|format!("{key}: {}",value.as_i64().unwrap_or_default()))
                            .collect::<Vec<_>>().join(", ");
                        println!("\n{summary}");
                    }
                }
            }
        }
        CommandKind::Ideas { status, limit, add, style, remove, clear, json: as_json } => {
            anyhow::ensure!(["pending", "used"].contains(&status.as_str()), "status must be pending or used");
            let cfg = EngineConfig::from_env()?;
            let db = History::open(&history_path(&cfg))?;
            if clear { let count=db.clear_pending_ideas()?;println!("Cleared {count} pending ideas."); }
            else if let Some(id)=remove { db.delete_idea(id)?;println!("Removed idea #{id}."); }
            else if let Some(subject)=add { let id=db.add_idea(&subject,style.as_deref().unwrap_or("auto"),"")?;println!("Added idea #{id}: {subject}"); }
            else {
                let rows = db.ideas(&status, limit.clamp(1, 1000))?;
                let values = rows.iter().map(|i| json!({"id":i.id,"subject":i.subject,"style":i.style,"notes":i.notes})).collect::<Vec<_>>();
                if as_json { print_json(&json!(values), false)?; }
                else {
                    println!("{status} ideas ({})", values.len());
                    for idea in values { println!("#{} [{}] {}", idea["id"], idea["style"].as_str().unwrap_or("auto"), idea["subject"].as_str().unwrap_or("")); }
                }
            }
        }
        CommandKind::Serve { host, port } | CommandKind::Studio { host, port } => {
            let cfg = EngineConfig::from_env()?;
            server::serve(&host, port, cfg).await?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod autopilot_parity_tests {
 use super::*;
 #[test] fn count_means_successful_videos_not_attempts(){
  assert!(!autopilot_should_stop(false,Some(3),1,0));
  assert!(!autopilot_should_stop(false,Some(3),2,0));
  assert!(autopilot_should_stop(false,Some(3),3,0));
 }
 #[test] fn once_stops_after_one_batch(){
  assert!(autopilot_should_stop(true,None,0,0));
 }
 #[test] fn three_empty_batches_stop_a_failing_autopilot(){
  assert!(!autopilot_should_stop(false,None,0,2));
  assert!(autopilot_should_stop(false,None,0,3));
 }
 #[test] fn stats_table_number_grouping_matches_python_formatting(){
  assert_eq!(comma_number(0),"0");assert_eq!(comma_number(1234),"1,234");assert_eq!(comma_number(12345678),"12,345,678");
 }
}
