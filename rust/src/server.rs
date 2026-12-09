use axum::{Json, Router, body::Body, extract::State, http::{Request, StatusCode}, middleware::{self, Next}, response::{Response, sse::{Event,KeepAlive,Sse}}, routing::{get, post}};
use serde::Serialize;
use futures::StreamExt;
use tokio_stream::wrappers::BroadcastStream;
use serde_json::{Value, json};
use std::{net::SocketAddr, sync::Arc, path::Path};
use tokio::net::TcpListener;
use tower_http::{trace::TraceLayer, services::ServeDir};
use crate::{config::EngineConfig, effects, generation::{GenerateRequest, GenerationEngine}, audio::{SpeechEngine, SpeechRequest}, media::{MediaClient,MediaSearch}, story::ScriptDocument, director, render::{RenderRequest,RenderScene,render as render_video}, providers, history::History, jobs::JobRegistry, VERSION};

#[derive(Clone)]
struct AppState { config:Arc<EngineConfig>, generation:GenerationEngine, speech:SpeechEngine, media:MediaClient, history:History, jobs:JobRegistry }
#[derive(Serialize)]
struct Health { status:&'static str,engine:&'static str,version:&'static str,workers:usize }
async fn require_studio_token(request: Request<Body>, next: Next)->Result<Response,(StatusCode,Json<Value>)>{
    let expected=std::env::var("STUDIO_TOKEN").unwrap_or_default();
    if !expected.is_empty() {
        let supplied=request.headers().get("X-Studio-Token").and_then(|v|v.to_str().ok()).unwrap_or("");
        if supplied != expected { return Err((StatusCode::FORBIDDEN,Json(json!({"error":"bad token"})))); }
    }
    Ok(next.run(request).await)
}
async fn studio_index()->axum::response::Html<String>{
    let html=include_str!("../web/index.html").replace("__TOKEN__", &std::env::var("STUDIO_TOKEN").unwrap_or_default()).replace("__VERSION__", VERSION);
    axum::response::Html(html)
}
async fn health(State(state):State<AppState>)->(StatusCode,Json<Health>){
    (StatusCode::OK,Json(Health{status:"ok",engine:"rust",version:VERSION,workers:state.config.worker_limit}))
}
async fn info(State(state):State<AppState>)->Json<Value>{
    let rows=state.history.recent(5000).unwrap_or_default();
    let by_status=state.history.stats().unwrap_or_default();
    let pending_ideas=state.history.ideas("pending",10000).map(|v|v.len()).unwrap_or(0);
    let uploaded=rows.iter().filter(|v|v.get("youtube_id").and_then(Value::as_str).is_some_and(|s|!s.is_empty())).count();
    let views=rows.iter().map(|v|v.get("views").and_then(Value::as_i64).unwrap_or(0)).sum::<i64>();
    let llm_ok=providers::resolve_provider(&state.config).is_ok();
    Json(json!({
        "name":"PurffleShorts Studio","engine":"rust","version":VERSION,"status":"ready",
        "workers":state.config.worker_limit,"settings":state.config.public_settings(),
        "history":by_status,"counts":{"uploaded":uploaded,"scheduled":by_status.get("scheduled").and_then(Value::as_i64).unwrap_or(0),
        "queued":by_status.get("queued").and_then(Value::as_i64).unwrap_or(0)},
        "total":rows.len(),"views":views,"ideas":pending_ideas,"llm_ok":llm_ok,
        "upload":false,"learn_from_stats":state.config.boolean("LEARN_FROM_STATS"),
        "publish_to":state.config.list("PUBLISH_TO"),"privacy":state.config.string("PRIVACY").unwrap_or("private")
    }))
}
fn decorate_video(mut v:Value)->Value{
 if let Some(o)=v.as_object_mut(){
  if let Some(created)=o.get("created_at").cloned(){o.insert("created".into(),created);}
  let video_path=o.get("video_path").and_then(Value::as_str).unwrap_or("");
  let name=Path::new(video_path).file_name().and_then(|x|x.to_str()).unwrap_or("video.mp4");
  o.insert("video".into(),json!(name));o.insert("has_cover".into(),json!(false));
 }
 v
}
async fn list_videos(State(state):State<AppState>,axum::extract::Query(filter):axum::extract::Query<VideoFilter>)->Json<Value>{
 let q=filter.q.unwrap_or_default().to_lowercase();
 let rows=state.history.recent(500).unwrap_or_default().into_iter().filter(|v|{
  let status_ok=filter.status.as_deref().is_none_or(|s|s.is_empty()||v.get("status").and_then(Value::as_str)==Some(s));
  let text=[v.get("title"),v.get("subject"),v.get("topic")].into_iter().flatten().filter_map(Value::as_str).collect::<Vec<_>>().join(" ").to_lowercase();
  status_ok&&(q.is_empty()||text.contains(&q))
 }).map(decorate_video).collect::<Vec<_>>();
 Json(json!(rows))
}
async fn get_video(State(state):State<AppState>,axum::extract::Path(id):axum::extract::Path<i64>)->Result<Json<Value>,(StatusCode,Json<Value>)>{
    match state.history.get_video(id){Ok(Some(v))=>{let mut v=decorate_video(v);if let Some(o)=v.as_object_mut(){o.insert("metadata".into(),json!({}));o.insert("script".into(),Value::Null);}Ok(Json(v))},Ok(None)=>Err((StatusCode::NOT_FOUND,Json(json!({"error":"video not found"})))),Err(e)=>Err((StatusCode::INTERNAL_SERVER_ERROR,Json(json!({"error":e.to_string()}))))}
}
async fn delete_video(State(state):State<AppState>,axum::extract::Path(id):axum::extract::Path<i64>)->Result<Json<Value>,(StatusCode,Json<Value>)>{
    match state.history.delete_video(id){Ok(())=>Ok(Json(json!({"ok":true,"id":id}))),Err(e)=>Err((StatusCode::INTERNAL_SERVER_ERROR,Json(json!({"error":e.to_string()}))))}
}
async fn list_ideas(State(state):State<AppState>)->Json<Value>{
    let ideas=state.history.ideas("pending",200).unwrap_or_default();
    Json(json!({"pending":ideas.iter().map(|i|json!({"id":i.id,"subject":i.subject,"style":i.style,"notes":i.notes})).collect::<Vec<_>>(),"used":[]}))
}
async fn add_idea(State(state):State<AppState>,Json(v):Json<Value>)->Result<Json<Value>,(StatusCode,Json<Value>)>{
    let subject=v.get("subject").and_then(Value::as_str).unwrap_or("").trim();
    if subject.is_empty(){return Err((StatusCode::BAD_REQUEST,Json(json!({"error":"subject is required"}))));}
    match state.history.add_idea(subject,v.get("style").and_then(Value::as_str).unwrap_or(""),v.get("notes").and_then(Value::as_str).unwrap_or("")){
        Ok(id)=>Ok(Json(json!({"ok":true,"id":id}))),Err(e)=>Err((StatusCode::INTERNAL_SERVER_ERROR,Json(json!({"error":e.to_string()}))))}
}
async fn delete_idea(State(state):State<AppState>,axum::extract::Path(id):axum::extract::Path<i64>)->Result<Json<Value>,(StatusCode,Json<Value>)>{
    match state.history.delete_idea(id){Ok(())=>Ok(Json(json!({"ok":true,"id":id}))),Err(e)=>Err((StatusCode::INTERNAL_SERVER_ERROR,Json(json!({"error":e.to_string()}))))}
}
async fn learning(State(state):State<AppState>)->Json<Value>{
    let notes=state.history.get_meta("learning_notes").ok().flatten().unwrap_or_default();
    let rows=state.history.recent(1000).unwrap_or_default();
    let uploaded=rows.iter().filter(|v|v.get("youtube_id").and_then(Value::as_str).is_some_and(|s|!s.is_empty())).count();
    let with_stats=rows.iter().filter(|v|v.get("views").and_then(Value::as_i64).unwrap_or(0)>0).count();
    let with_retention=rows.iter().filter(|v|v.get("average_view_percentage").and_then(Value::as_f64).unwrap_or(0.0)>0.0).count();
    Json(json!({"notes":notes,"manual_notes":notes,"enabled":state.config.boolean("LEARN_FROM_STATS"),
        "tracked_videos":uploaded,"videos_with_stats":with_stats,"videos_with_retention":with_retention,
        "mature_videos":with_stats,"stats_updated":0,"updated_at":null,"calibration":null}))
}
async fn save_learning(State(state):State<AppState>,Json(v):Json<Value>)->Result<Json<Value>,(StatusCode,Json<Value>)>{
    let notes=v.get("notes").and_then(Value::as_str).unwrap_or("");
    match state.history.set_meta("learning_notes",Some(notes)){Ok(())=>Ok(Json(json!({"ok":true,"notes":notes}))),Err(e)=>Err((StatusCode::INTERNAL_SERVER_ERROR,Json(json!({"error":e.to_string()}))))}
}
async fn channel(State(state):State<AppState>)->Json<Value>{
    let rows=state.history.recent(1000).unwrap_or_default();
    let report=crate::analytics::report(&rows);
    let mut videos=rows.iter().filter(|v|v.get("youtube_id").and_then(Value::as_str).is_some_and(|s|!s.is_empty())).cloned().collect::<Vec<_>>();
    videos.sort_by(|a,b|b.get("views").and_then(Value::as_i64).unwrap_or(0).cmp(&a.get("views").and_then(Value::as_i64).unwrap_or(0)));
    let by_style=report.get("styles").and_then(Value::as_array).cloned().unwrap_or_default().into_iter().map(|v|json!({
        "style":v.get("style").cloned().unwrap_or(json!("auto")),
        "avg_views":v.get("average_views").cloned().unwrap_or(json!(0))
    })).collect::<Vec<_>>();
    Json(json!({"connected":false,"synced":null,"engine":"rust","videos":videos,"by_style":by_style,
        "calibration":null,"message":"YouTube OAuth sync and publishing are not yet implemented in the Rust engine. Showing locally recorded upload metadata only."}))
}

async fn growth_refresh(State(state):State<AppState>)->Json<Value>{
 let rows=state.history.recent(1000).unwrap_or_default();
 let mut report=crate::analytics::report(&rows);
 if let Some(o)=report.as_object_mut(){o.insert("updated_at".into(),json!(chrono::Utc::now().to_rfc3339()));o.insert("errors".into(),json!([]));}
 Json(report)
}
async fn learning_refresh(State(state):State<AppState>)->Json<Value>{
 let (id,_token)=state.jobs.create("stats","Refresh local creator learning");
 let jobs=state.jobs.clone();let slots=state.jobs.clone();let history=state.history.clone();
 tokio::spawn(async move{
  let Some(_permit)=slots.acquire().await else{jobs.fail(id,"Job queue is shutting down".into());return;};
  jobs.update(id,"running",30,"analysing","Analysing locally recorded video performance");
  let rows=history.recent(1000).unwrap_or_default();
  let report=crate::analytics::report(&rows);
  let _=history.set_meta("learning_report",Some(&report.to_string()));
  jobs.finish(id,json!({"updated":rows.len(),"source":"local history","report":report}));
 });
 Json(json!({"job":id}))
}
async fn upload_unavailable()->(StatusCode,Json<Value>){
 (StatusCode::NOT_IMPLEMENTED,Json(json!({"error":"Publishing is not connected in the Rust engine yet. YouTube OAuth and upload support are Session 4 work; no upload was attempted."})))
}
async fn growth(State(state):State<AppState>)->Json<Value>{
    let rows=state.history.recent(1000).unwrap_or_default();
    Json(crate::analytics::report(&rows))
}
async fn stats(State(state):State<AppState>)->Json<Value>{
    Json(json!({"videos":state.history.recent(500).unwrap_or_default().len(),"by_status":state.history.stats().unwrap_or_default()}))
}
async fn jobs(State(state):State<AppState>)->Json<Value>{Json(json!(state.jobs.list()))}
async fn job_detail(State(state):State<AppState>,axum::extract::Path(id):axum::extract::Path<u64>)->Result<Json<Value>,(StatusCode,Json<Value>)>{
 state.jobs.get(id).map(Json).ok_or_else(||(StatusCode::NOT_FOUND,Json(json!({"error":"job not found"}))))
}
async fn job_cancel(State(state):State<AppState>,axum::extract::Path(id):axum::extract::Path<u64>)->Result<Json<Value>,(StatusCode,Json<Value>)>{
 if state.jobs.cancel(id){Ok(Json(json!({"ok":true,"job":id,"status":"cancelling"})))}else{Err((StatusCode::NOT_FOUND,Json(json!({"error":"job not found or already finished"}))))}
}
async fn job_history(State(state):State<AppState>)->Json<Value>{Json(json!(state.jobs.list()))}
async fn retry_job(State(state):State<AppState>,axum::extract::Path(id):axum::extract::Path<u64>)->Result<Json<Value>,(StatusCode,Json<Value>)>{
 let old=state.jobs.get(id).ok_or_else(||(StatusCode::NOT_FOUND,Json(json!({"error":"job not found"}))))?;
 let kind=old.get("kind").and_then(Value::as_str).unwrap_or("");
 let body=old.get("input").cloned().unwrap_or(Value::Null);
 match kind{
  "make"|"draft"=>enqueue_make(State(state),Json(body)).await,
  "plan"=>enqueue_plan(State(state),Json(body)).await,
  "clip"=>clip_video(State(state),Json(body)).await,
  _=>Err((StatusCode::CONFLICT,Json(json!({"error":"This job type cannot be retried by the Rust engine yet"}))))
 }
}
async fn events(State(state):State<AppState>)->Sse<impl futures::Stream<Item=Result<Event,std::convert::Infallible>>>{
 let rx=BroadcastStream::new(state.jobs.subscribe());
 let stream=rx.filter_map(|item|async move{item.ok().map(|data|Ok(Event::default().event("jobs").data(data)))});
 Sse::new(stream).keep_alive(KeepAlive::default())
}
async fn doctor(State(state):State<AppState>)->Json<Value>{
    let ffmpeg=std::process::Command::new("ffmpeg").arg("-version").output().ok();
    let ffmpeg_ok=ffmpeg.as_ref().map(|o|o.status.success()).unwrap_or(false);
    let ffmpeg_version=ffmpeg.and_then(|o|String::from_utf8(o.stdout).ok()).and_then(|v|v.lines().next().map(str::to_owned)).unwrap_or_else(||"not found".into());
    Json(json!({"engine":"rust","version":VERSION,"checks":[{"ok":true,"label":"Rust engine","detail":VERSION},{"ok":ffmpeg_ok,"label":"FFmpeg","detail":ffmpeg_version},{"ok":state.config.cloudflare_account_id.is_some() && state.config.cloudflare_api_token.is_some(),"label":"Cloudflare Images","detail":state.config.cloudflare_image_model},{"ok":std::env::var("PEXELS_API_KEY").is_ok() || std::env::var("PIXABAY_API_KEY").is_ok(),"label":"Stock footage","detail":"Pexels / Pixabay keys are optional; Wikimedia Commons is also searched"}] ,"settings":state.config.public_settings()}))
}
async fn provider_list()->Json<Value>{
    let presets=providers::PRESETS.iter().map(|p|json!({"name":p.name,"label":p.label,"default_model":p.default_model,"kind":p.kind,"local":p.local})).collect::<Vec<_>>();
    Json(json!({"providers":presets,"configured":providers::available_provider_names()}))
}
async fn effect_list()->Json<Value>{Json(json!({"count":120,"effects":effects::library()}))}
async fn generate(State(state):State<AppState>,Json(request):Json<GenerateRequest>)->Result<Json<Value>,(StatusCode,Json<Value>)>{
    match state.generation.generate(request).await{
        Ok(project)=>Ok(Json(serde_json::to_value(project).unwrap_or_else(|_|json!({"error":"serialization failed"})))),
        Err(error)=>{tracing::error!("generation request failed: {error:#}");Err((StatusCode::BAD_GATEWAY,Json(json!({"error":format!("{error:#}")}))))}
    }
}

async fn enqueue_make(State(state):State<AppState>,Json(body):Json<Value>)->Result<Json<Value>,(StatusCode,Json<Value>)>{
 let topic=body.get("topic").or_else(||body.get("prompt")).and_then(Value::as_str).or_else(||body.pointer("/script/title").and_then(Value::as_str)).or_else(||body.pointer("/script/topic").and_then(Value::as_str)).unwrap_or("").trim().to_owned();
 if topic.is_empty(){return Err((StatusCode::BAD_REQUEST,Json(json!({"error":"topic or prompt is required"}))));}
 let style=body.get("style").and_then(Value::as_str).unwrap_or("auto").to_owned();
 let language=body.get("language").and_then(Value::as_str).unwrap_or("en").to_owned();
 let seconds=body.get("duration").and_then(Value::as_u64).or_else(||body.get("duration").and_then(Value::as_str).and_then(|v|v.parse::<u64>().ok())).or_else(||state.config.number("TARGET_SECONDS").map(|v|v as u64)).unwrap_or(60).clamp(15,900) as u32;
 let kind=if body.get("draft_only").and_then(Value::as_bool).unwrap_or(false){"draft"}else{"make"};
 let (id,token)=state.jobs.create_with_input(kind,&topic,body.clone());
 let jobs=state.jobs.clone();let slots=state.jobs.clone();let engine=state.generation.clone();let speech=state.speech.clone();let history=state.history.clone();let config=state.config.clone();
 tokio::spawn(async move{
   let Some(_permit)=slots.acquire().await else{jobs.fail(id,"Job queue is shutting down".into());return;};
   jobs.update(id,"running",5,"writing_script","Writing the script");
   if token.is_cancelled(){jobs.fail(id,"Cancelled".into());return;}
   let request=GenerateRequest{prompt:topic.clone(),style:style.clone(),language:language.clone(),target_seconds:Some(seconds),generate_visuals:kind=="make"};
   let supplied=body.get("script").cloned();
   let work=async{
    if let Some(value)=supplied{
     let script:ScriptDocument=serde_json::from_value(value).map_err(|e|anyhow::anyhow!("Edited script is invalid: {e}"))?;
     engine.prepare_project(script,kind=="make").await
    }else{engine.generate(request).await}
   };
   let generated=tokio::select!{_ = token.cancelled()=>{jobs.fail(id,"Cancelled".into());return;},result=work=>result};
   match generated {
    Ok(project)=>{
      if token.is_cancelled(){jobs.fail(id,"Cancelled".into());return;}
      if kind=="draft"{
        jobs.finish(id,json!({"script":project.script,"script_path":project.script_path,"warnings":project.warnings}));
        return;
      }
      jobs.update(id,"running",42,"voice","Generating narration");
      let narration=project.script.narration_text();
      let audio_dir=Path::new(config.string("OUTPUT_DIR").unwrap_or("output_videos")).join("audio");
      let voice=body.get("voice").and_then(Value::as_str).unwrap_or("").to_owned();
      let engine_name=body.get("tts").and_then(Value::as_str).unwrap_or("").to_owned();
      let audio_request=SpeechRequest{text:narration,language:language.clone(),voice,engine:engine_name,filename:format!("job-{id}")};
      let audio_result=tokio::select!{_ = token.cancelled()=>{jobs.fail(id,"Cancelled".into());return;},result=speech.synthesize(audio_request,&audio_dir)=>result};
      let audio=match audio_result{
       Ok(a)=>a,Err(e)=>{jobs.fail(id,format!("Narration failed: {e:#}"));return;}
      };
      if token.is_cancelled(){jobs.fail(id,"Cancelled".into());return;}
      jobs.update(id,"running",58,"rendering","Rendering scenes and audio");
      let mut scenes=Vec::new();
      let shot_plan=director::direct(&project.script);
      for (index,scene) in project.script.scenes.iter().enumerate(){
       let Some(asset)=project.visuals.iter().find(|a|a.scene==index+1) else {continue;};
       let camera=shot_plan.get(index).and_then(|v|v.get("camera")).and_then(Value::as_str).unwrap_or("push_in").to_owned();
       scenes.push(RenderScene{path:asset.path.clone(),duration:scene.duration.unwrap_or((seconds as f64/project.script.scenes.len() as f64).max(1.0)),is_image:true,effect:String::new(),camera});
      }
      if scenes.is_empty(){jobs.fail(id,"No scene visuals were generated; configure Cloudflare image credentials or add a visual source.".into());return;}
      let (w,h)=crate::config::parse_resolution(config.string("RESOLUTION").unwrap_or("1080x1920"));
      let output_root=Path::new(config.string("OUTPUT_DIR").unwrap_or("output_videos"));
      let out_dir=output_root.join(id.to_string());
      let _=tokio::fs::create_dir_all(&out_dir).await;
      let output=out_dir.join("video.mp4");
      let music_path=if body.get("music").and_then(Value::as_bool).unwrap_or(true){
       let music_dir=Path::new(config.string("MUSIC_DIR").unwrap_or("music"));
       std::fs::read_dir(music_dir).ok().into_iter().flatten().filter_map(std::result::Result::ok).map(|e|e.path())
        .find(|p|p.extension().and_then(|x|x.to_str()).is_some_and(|x|["mp3","wav","m4a","aac","ogg"].contains(&x.to_ascii_lowercase().as_str())))
      }else{None};
      let request=RenderRequest{scenes,audio_path:audio.audio_path,output_path:output.display().to_string(),width:w,height:h,
       fps:config.number("FPS").unwrap_or(30.0) as u32,crf:config.number("CRF").unwrap_or(21.0) as u32,
       subtitles:None,music_path:music_path.map(|p|p.display().to_string()),music_volume:config.number("MUSIC_VOLUME").unwrap_or(0.12) as f32,
       transition:"random".into(),transition_seconds:0.35,grade:body.get("grade").and_then(Value::as_str).unwrap_or("").into(),
       ken_burns:true,title:Some(project.script.title.clone()),watermark:None,progress_bar:true,voice_volume:1.0,music_ducking:true};
      let rendered=tokio::select!{_ = token.cancelled()=>{jobs.fail(id,"Cancelled".into());return;},result=render_video(request)=>result};
      match rendered{
       Ok(result)=>{
        let mut fields=serde_json::Map::new();
        fields.insert("subject".into(),json!(topic));fields.insert("topic".into(),json!(project.script.topic));
        fields.insert("style".into(),json!(style));fields.insert("language".into(),json!(language));
        fields.insert("title".into(),json!(project.script.title));fields.insert("description".into(),json!(project.script.description));
        fields.insert("tags".into(),json!(project.script.tags));fields.insert("video_path".into(),json!(result.output_path));
        fields.insert("duration".into(),json!(result.duration));fields.insert("status".into(),json!("rendered"));
        fields.insert("folder".into(),json!(out_dir.display().to_string()));
        match history.add_video(&fields){
         Ok(video_id)=>jobs.finish(id,json!({"id":video_id,"title":project.script.title,"video_path":result.output_path,"duration":result.duration,"bytes":result.bytes,"script":project.script,"warnings":project.warnings})),
         Err(e)=>jobs.fail(id,format!("Video rendered but history save failed: {e:#}"))
        }
       },
       Err(e)=>jobs.fail(id,format!("Render failed: {e:#}"))
      }
    },
    Err(e)=>jobs.fail(id,format!("{e:#}"))
   }
 });
 Ok(Json(json!({"job":id})))
}

async fn enqueue_plan(State(state):State<AppState>,Json(body):Json<Value>)->Result<Json<Value>,(StatusCode,Json<Value>)>{
 let count=body.get("count").and_then(Value::as_u64).unwrap_or(10).clamp(3,30) as usize;
 let niche=body.get("niche").and_then(Value::as_str).unwrap_or("").trim().to_owned();
 let (id,token)=state.jobs.create_with_input("plan",&format!("Plan {count} ideas"),body.clone());
 let jobs=state.jobs.clone();let slots=state.jobs.clone();let engine=state.generation.clone();let history=state.history.clone();
 tokio::spawn(async move{
  let Some(_permit)=slots.acquire().await else{jobs.fail(id,"Job queue is shutting down".into());return;};
  jobs.update(id,"running",10,"research","Generating a varied idea slate");
  if token.is_cancelled(){jobs.fail(id,"Cancelled".into());return;}
  let niche_text=if niche.is_empty(){"the configured channel niches".to_owned()}else{niche};
  let prompt=format!("Create {count} distinct, highly clickable video concepts about {niche_text}. Make every scene a separate standalone idea with a one-sentence premise in narration and a concise searchable subject in search_query. Avoid duplicates and generic topics. Return at least {count} scenes.");
  let request=GenerateRequest{prompt,style:"auto".into(),language:"en".into(),target_seconds:Some((count as u32*12).clamp(60,360)),generate_visuals:false};
  let generated=tokio::select!{_ = token.cancelled()=>{jobs.fail(id,"Cancelled".into());return;},result=engine.generate(request)=>result};
  match generated{
   Ok(project)=>{
    let mut added=0usize;
    for scene in project.script.scenes.iter().take(count){
     if token.is_cancelled(){break;}
     let subject=if !scene.search_query.trim().is_empty(){scene.search_query.trim()}else{scene.narration.trim()};
     if subject.is_empty(){continue;}
     if history.add_idea(subject,&project.script.style,&scene.narration).is_ok(){added+=1;}
    }
    jobs.finish(id,json!({"ideas":added,"title":project.script.title}));
   },
   Err(e)=>jobs.fail(id,format!("Idea planning failed: {e:#}"))
  }
 });
 Ok(Json(json!({"job":id})))
}
async fn make_next(State(state):State<AppState>,Json(mut body):Json<Value>)->Result<Json<Value>,(StatusCode,Json<Value>)>{
 let idea=state.history.take_next_idea().map_err(|e|(StatusCode::INTERNAL_SERVER_ERROR,Json(json!({"error":e.to_string()}))))?;
 let Some(idea)=idea else{return Err((StatusCode::CONFLICT,Json(json!({"error":"The idea queue is empty"}))))};
 body["topic"]=json!(format!("{}{}",idea.subject,if idea.notes.is_empty(){String::new()}else{format!(" (angle: {})",idea.notes)}));
 body["style"]=json!(if idea.style.is_empty(){"auto"}else{&idea.style});
 match enqueue_make(State(state.clone()),Json(body)).await{
  Ok(v)=>{if let Some(id)=v.0.get("job").and_then(Value::as_u64){let _=state.history.set_meta(&format!("job_idea_{id}"),Some(&idea.id.to_string()));}Ok(v)},
  Err(e)=>{let _=state.history.release_idea(idea.id);Err(e)}
 }
}
#[derive(serde::Deserialize,Default)]
struct AssetFilter {q:Option<String>,kind:Option<String>}
async fn list_assets(State(state):State<AppState>,axum::extract::Query(filter):axum::extract::Query<AssetFilter>)->Json<Value>{
 let dir=state.config.cache_dir.join("visuals");
 let q=filter.q.unwrap_or_default().to_lowercase();
 let mut items=Vec::new();
 if let Ok(mut entries)=tokio::fs::read_dir(&dir).await{
  while let Ok(Some(entry))=entries.next_entry().await{
   let path=entry.path();let ext=path.extension().and_then(|v|v.to_str()).unwrap_or("").to_ascii_lowercase();
   if !["png","jpg","jpeg","webp"].contains(&ext.as_str()){continue;}
   let id=path.file_stem().and_then(|v|v.to_str()).unwrap_or("").to_owned();
   if !q.is_empty()&&!id.to_lowercase().contains(&q){continue;}
   let meta=entry.metadata().await.ok();
   items.push(json!({"id":id,"path":path.display().to_string(),"visual_type":"generated","query":id,"uses":0,"width":null,"height":null,"bytes":meta.map(|m|m.len()).unwrap_or(0)}));
  }
 }
 let _=filter.kind;
 Json(json!(items))
}

async fn clip_video(State(state):State<AppState>,Json(body):Json<Value>)->Result<Json<Value>,(StatusCode,Json<Value>)>{
 let source=body.get("source").and_then(Value::as_str).unwrap_or("").trim().to_owned();
 if source.is_empty(){return Err((StatusCode::BAD_REQUEST,Json(json!({"error":"source path or HTTPS URL is required"}))));}
 let count=body.get("count").and_then(Value::as_u64).unwrap_or(5).clamp(1,20) as usize;
 let (id,token)=state.jobs.create_with_input("clip",&format!("Clip {}",source),body.clone());
 let jobs=state.jobs.clone();let slots=state.jobs.clone();let media=state.media.clone();let history=state.history.clone();let config=state.config.clone();
 tokio::spawn(async move{
  let Some(_permit)=slots.acquire().await else{jobs.fail(id,"Job queue is shutting down".into());return;};
  jobs.update(id,"running",5,"source","Preparing source video");
  let input=if source.starts_with("https://"){
   let dir=Path::new(config.string("OUTPUT_DIR").unwrap_or("output_videos")).join("assets");
   match media.download(&source,&dir).await{Ok(p)=>p,Err(e)=>{jobs.fail(id,format!("Download failed: {e:#}"));return;}}
  }else{Path::new(&source).to_path_buf()};
  if !input.is_file(){jobs.fail(id,"Source file does not exist".into());return;}
  let probe=tokio::process::Command::new("ffprobe").args(["-v","error","-show_entries","format=duration","-of","default=noprint_wrappers=1:nokey=1"]).arg(&input).output().await;
  let duration=match probe{Ok(o) if o.status.success()=>String::from_utf8_lossy(&o.stdout).trim().parse::<f64>().unwrap_or(0.0),_=>0.0};
  if !duration.is_finite()||duration<2.0{jobs.fail(id,"Could not read source duration; install FFprobe and use a valid video".into());return;}
  let output_root=Path::new(config.string("OUTPUT_DIR").unwrap_or("output_videos"));
  let out_dir=output_root.join("clips").join(format!("job-{id}"));
  if let Err(e)=tokio::fs::create_dir_all(&out_dir).await{jobs.fail(id,e.to_string());return;}
  let clip_len=(duration/count as f64).min(45.0).max(2.0);
  let mut clips=Vec::new();
  for n in 0..count{
   if token.is_cancelled(){jobs.fail(id,"Cancelled".into());return;}
   let pos=if count==1{0.0}else{(duration-clip_len)*(n as f64/(count-1) as f64)};
   let output=out_dir.join(format!("clip-{:02}.mp4",n+1));
   jobs.update(id,"running",((n as f64/count as f64)*85.0+10.0) as u8,"cutting",&format!("Cutting clip {}/{}",n+1,count));
   let result=tokio::process::Command::new("ffmpeg").args(["-hide_banner","-loglevel","error","-y","-ss",&format!("{pos:.3}"),"-i"]).arg(&input)
    .args(["-t",&format!("{clip_len:.3}"),"-vf","scale=1080:1920:force_original_aspect_ratio=increase,crop=1080:1920,setsar=1","-c:v","libx264","-preset","veryfast","-crf","22","-c:a","aac","-movflags","+faststart"]).arg(&output).output().await;
   match result{
    Ok(o) if o.status.success()=>{
     let mut fields=serde_json::Map::new();fields.insert("subject".into(),json!(format!("Clip {} from {}",n+1,input.file_name().and_then(|x|x.to_str()).unwrap_or("source"))));
     fields.insert("title".into(),json!(format!("Clip {} · {}",n+1,input.file_stem().and_then(|x|x.to_str()).unwrap_or("video"))));
     fields.insert("source".into(),json!("clipper"));fields.insert("style".into(),json!(body.get("edit_style").and_then(Value::as_str).unwrap_or("clip")));
     fields.insert("video_path".into(),json!(output.display().to_string()));fields.insert("duration".into(),json!(clip_len));fields.insert("status".into(),json!("rendered"));
     if let Ok(video_id)=history.add_video(&fields){
      let video_dir=output_root.join(video_id.to_string());let _=tokio::fs::create_dir_all(&video_dir).await;
      let public_path=video_dir.join("video.mp4");
      if tokio::fs::copy(&output,&public_path).await.is_ok(){
       let mut patch=serde_json::Map::new();patch.insert("video_path".into(),json!(public_path.display().to_string()));patch.insert("folder".into(),json!(video_dir.display().to_string()));let _=history.update_video(video_id,&patch);
       clips.push(json!({"id":video_id,"path":public_path.display().to_string(),"duration":clip_len,"ok":true}));
      }else{clips.push(json!({"id":video_id,"ok":false,"error":"Could not publish clip into the Studio library"}));}
     }
    },
    Ok(o)=>{clips.push(json!({"ok":false,"error":String::from_utf8_lossy(&o.stderr).chars().take(500).collect::<String>()}));},
    Err(e)=>clips.push(json!({"ok":false,"error":e.to_string()}))
   }
  }
  let successful=clips.iter().filter(|v|v.get("ok").and_then(Value::as_bool)==Some(true)).count();
  jobs.finish(id,json!({"clips":clips,"count":successful,"source_duration":duration}));
 });
 Ok(Json(json!({"job":id})))
}
async fn set_approval(State(state):State<AppState>,axum::extract::Path(id):axum::extract::Path<i64>,Json(v):Json<Value>)->Result<Json<Value>,(StatusCode,Json<Value>)>{
 let approved=v.get("approved").and_then(Value::as_bool).unwrap_or(false);
 state.history.set_approval(id,approved).map_err(|e|(StatusCode::INTERNAL_SERVER_ERROR,Json(json!({"error":e.to_string()}))))?;
 Ok(Json(json!({"ok":true,"id":id,"approval_status":if approved{"approved"}else{"pending"}})))
}
async fn set_schedule(State(state):State<AppState>,axum::extract::Path(id):axum::extract::Path<i64>,Json(v):Json<Value>)->Result<Json<Value>,(StatusCode,Json<Value>)>{
 let value=v.get("publish_at").and_then(Value::as_str).filter(|s|!s.trim().is_empty());
 state.history.set_publish_at(id,value).map_err(|e|(StatusCode::INTERNAL_SERVER_ERROR,Json(json!({"error":e.to_string()}))))?;
 Ok(Json(json!({"ok":true,"id":id,"publish_at":value})))
}
async fn three_d_plan(Json(v):Json<Value>)->Json<Value>{
 let prompt=v.get("prompt").and_then(Value::as_str).unwrap_or("A simple 3D scene");
 Json(json!({"model":"Rust scene planner","plan":{"title":"Scene concept","description":prompt,"objects":[
  {"name":"Main subject","type":"sphere","position":[0,0,0],"scale":[1.2,1.2,1.2],"material":"standard","color":"#6d8cff"},
  {"name":"Ground","type":"plane","position":[0,-1.5,0],"scale":[8,1,8],"material":"standard","color":"#303846"}
 ],"camera":{"position":[4,3,6],"look_at":[0,0,0]},"lighting":{"ambient":0.7,"directional":1.0}}}))
}
async fn voices(axum::extract::Query(q):axum::extract::Query<std::collections::HashMap<String,String>>)->Json<Value>{
 let lang=q.get("lang").map(String::as_str).unwrap_or("en");
 let voices=if lang.starts_with("hi"){vec![("hi-IN-SwaraNeural","female","hi-IN"),("hi-IN-MadhurNeural","male","hi-IN")]}else{vec![("en-US-AriaNeural","female","en-US"),("en-US-GuyNeural","male","en-US"),("en-GB-SoniaNeural","female","en-GB"),("en-GB-RyanNeural","male","en-GB")]};
 Json(json!(voices.into_iter().map(|(name,gender,locale)|json!({"name":name,"gender":gender,"locale":locale})).collect::<Vec<_>>()))
}
async fn enqueue_draft(State(state):State<AppState>,Json(mut body):Json<Value>)->Result<Json<Value>,(StatusCode,Json<Value>)>{
 body["draft_only"]=json!(true);enqueue_make(State(state),Json(body)).await
}
async fn synthesize(State(state):State<AppState>,Json(request):Json<SpeechRequest>)->Result<Json<Value>,(StatusCode,Json<Value>)>{
    let out=Path::new(state.config.string("OUTPUT_DIR").unwrap_or("output_videos")).join("audio");
    match state.speech.synthesize(request,&out).await{
        Ok(result)=>Ok(Json(serde_json::to_value(result).unwrap_or_else(|_|json!({"error":"serialization failed"})))),
        Err(error)=>{tracing::error!("speech synthesis failed: {error:#}");Err((StatusCode::BAD_GATEWAY,Json(json!({"error":format!("{error:#}")}))))}
    }
}
async fn direct(Json(script):Json<ScriptDocument>)->Json<Value>{ Json(json!({"scenes":director::direct(&script)})) }
async fn render(State(_state):State<AppState>,Json(request):Json<RenderRequest>)->Result<Json<Value>,(StatusCode,Json<Value>)>{
    match render_video(request).await { Ok(result)=>Ok(Json(json!(result))),Err(error)=>{tracing::error!("render failed: {error:#}");Err((StatusCode::BAD_GATEWAY,Json(json!({"error":format!("{error:#}")}))))} }
}
async fn download_media(State(state):State<AppState>,Json(v):Json<Value>)->Result<Json<Value>,(StatusCode,Json<Value>)>{
    let url=v.get("url").and_then(Value::as_str).unwrap_or("");
    let dir=Path::new(state.config.string("OUTPUT_DIR").unwrap_or("output_videos")).join("assets");
    match state.media.download(url,&dir).await {Ok(path)=>Ok(Json(json!({"ok":true,"path":path}))),Err(e)=>Err((StatusCode::BAD_GATEWAY,Json(json!({"error":format!("{e:#}")}))))}
}
async fn search_media(State(state):State<AppState>,Json(request):Json<MediaSearch>)->Result<Json<Value>,(StatusCode,Json<Value>)>{
    match state.media.search(request).await{
        Ok(items)=>Ok(Json(json!({"items":items,"count":items.len()}))),
        Err(error)=>{tracing::error!("media search failed: {error:#}");Err((StatusCode::BAD_GATEWAY,Json(json!({"error":format!("{error:#}")}))))}
    }
}
pub async fn serve(host:&str,port:u16,config:EngineConfig)->anyhow::Result<()>{
    let address:SocketAddr=format!("{host}:{port}").parse()?;
    let config=Arc::new(config);
    let generation=GenerationEngine::new(config.clone())?;
    let speech=SpeechEngine::new((*config).clone())?;
    let media=MediaClient::new(config.http_timeout())?;
    let history_path=Path::new(config.string("DATA_DIR").unwrap_or(".purffle_assets")).join("history.db");
    let history=History::open(&history_path)?;
    let asset_dir=config.cache_dir.join("visuals");
    let output_dir=Path::new(config.string("OUTPUT_DIR").unwrap_or("output_videos")).to_path_buf();
    let jobs=JobRegistry::with_limit(config.worker_limit);
    let state=AppState{config,generation,speech,media,history,jobs};
    let app=Router::new()
        .route("/",get(studio_index))
        .route("/health",get(health))
        .route("/api/info",get(info))
        .route("/api/options",get(provider_list))
        .route("/api/channel",get(channel))
        .route("/api/stats",get(stats))
        .route("/api/growth",get(growth))
        .route("/api/growth/refresh",post(growth_refresh))
        .route("/api/learning/refresh",post(learning_refresh))
        .route("/api/upload/{id}",post(upload_unavailable))
        .route("/api/jobs",get(jobs))
        .route("/api/jobs/history",get(job_history))
        .route("/api/jobs/{id}/retry",post(retry_job))
        .route("/api/jobs/{id}",get(job_detail))
        .route("/api/jobs/{id}/cancel",post(job_cancel))
        .route("/api/events",get(events))
        .route("/api/make",post(enqueue_make))
        .route("/api/clip",post(clip_video))
        .route("/api/3d/plan",post(three_d_plan))
        .route("/api/make-next",post(make_next))
        .route("/api/plan",post(enqueue_plan))
        .route("/api/assets",get(list_assets))
        .route("/api/voices",get(voices))
        .route("/api/draft",post(enqueue_draft))
        .route("/api/doctor",get(doctor))
        .route("/api/videos",get(list_videos))
        .route("/api/videos/{id}",get(get_video).delete(delete_video))
        .route("/api/videos/{id}/delete",post(delete_video))
        .route("/api/videos/{id}/approval",post(set_approval))
        .route("/api/videos/{id}/schedule",post(set_schedule))
        .route("/api/ideas",get(list_ideas).post(add_idea))
        .route("/api/ideas/{id}",axum::routing::delete(delete_idea))
        .route("/api/ideas/{id}/delete",post(delete_idea))
        .route("/api/learning",get(learning))
        .route("/api/learning/notes",post(save_learning))
        .route("/api/providers",get(provider_list))
        .route("/api/effects",get(effect_list))
        .route("/api/generate",post(generate))
        .route("/api/tts",post(synthesize))
        .route("/api/media/search",post(search_media))
        .route("/api/media/download",post(download_media)) 
        .route("/api/director",post(direct))
        .route("/api/render",post(render))
        .nest_service("/static", ServeDir::new("rust/web"))
        .nest_service("/assets", ServeDir::new(asset_dir))
        .nest_service("/files", ServeDir::new(output_dir))
        .route_layer(middleware::from_fn(require_studio_token))
        .with_state(state)
        .layer(TraceLayer::new_for_http());
    let listener=TcpListener::bind(address).await?;
    tracing::info!("Purffle Rust engine listening on http://{address}");
    axum::serve(listener,app).await?;
    Ok(())
}
