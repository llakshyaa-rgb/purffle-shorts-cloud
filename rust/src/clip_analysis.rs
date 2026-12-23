//! Optional transcript-aware clip ranking.
//! Uses a nearby SRT or whisper.cpp when installed, then the configured LLM to rank coherent moments.
//! If either dependency is absent, the caller keeps its deterministic scene-change fallback.
use anyhow::{Context,Result};
use serde_json::{json,Value};
use std::path::{Path,PathBuf};
use tokio::process::Command;
use tokio_util::sync::CancellationToken;
use crate::{config::EngineConfig,providers::{self,ProviderClient,ChatMessage}};

#[derive(Clone,Debug)]
struct Segment{start:f64,end:f64,text:String}
fn timestamp(s:&str)->Option<f64>{
 let value=s.trim().replace(',','.');
 let mut p=value.split(':');
 let h=p.next()?.parse::<f64>().ok()?;let m=p.next()?.parse::<f64>().ok()?;let sec=p.next()?.parse::<f64>().ok()?;
 Some(h*3600.0+m*60.0+sec)
}
fn parse_srt(raw:&str)->Vec<Segment>{
 let mut out=Vec::new();
 for block in raw.replace("\r\n","\n").split("\n\n"){
  let lines=block.lines().collect::<Vec<_>>();
  let Some((time,_))=lines.iter().find_map(|line|line.split_once("-->"))else{continue;};
  let mut times=time.split_whitespace();
  let Some(start)=times.next().and_then(timestamp)else{continue;};
  let end=lines.iter().find(|line|line.contains("-->")).and_then(|line|line.split_once("-->")).and_then(|(_,tail)|tail.split_whitespace().next()).and_then(timestamp).unwrap_or(start);
  let text=lines.iter().skip_while(|line|!line.contains("-->")).skip(1).map(|v|v.trim()).filter(|v|!v.is_empty()).collect::<Vec<_>>().join(" ");
  let text=text.chars().take(400).collect::<String>();
  if !text.is_empty()&&end>start{out.push(Segment{start,end,text});}
 }
 out
}
fn srt_time(seconds:f64)->String{
 let millis=(seconds.max(0.0)*1000.0).round() as u64;
 format!("{:02}:{:02}:{:02},{:03}",millis/3_600_000,(millis/60_000)%60,(millis/1000)%60,millis%1000)
}
fn clean_srt_text(value:&str)->String{
 let mut out=String::new();let mut in_tag=false;
 for ch in value.chars(){match ch{'<'=>in_tag=true,'>'=>in_tag=false,_ if !in_tag=>out.push(ch),_=>{}}}
 out.replace("&amp;","&").replace("&lt;","<").replace("&gt;",">").replace("&quot;","\"").trim().to_owned()
}
/// Build a clip-local subtitle sidecar and retime cues through the same kept intervals
/// used for audio/video jump cuts. Cues split across a cut are emitted as separate entries.
pub fn clip_captions_srt(raw:&str,clip_start:f64,keep_ranges:&[(f64,f64)])->String{
 let segments=parse_srt(raw);let mut cues=Vec::<(f64,f64,String)>::new();
 let mut offsets=Vec::new();let mut clock=0.0;
 for (a,b) in keep_ranges{offsets.push(clock);clock+=(b-a).max(0.0);}
 for segment in segments{
  let local_a=segment.start-clip_start;let local_b=segment.end-clip_start;
  for (index,(a,b)) in keep_ranges.iter().enumerate(){
   let from=local_a.max(*a);let to=local_b.min(*b);
   if to-from<0.04{continue;}
   let base=offsets[index];
   cues.push((base+from-a,base+to-a,clean_srt_text(&segment.text)));
  }
 }
 cues.sort_by(|a,b|a.0.total_cmp(&b.0));
 let mut out=String::new();
 for (index,(start,end,text)) in cues.into_iter().filter(|(_,_,text)|!text.is_empty()).enumerate(){
  out.push_str(&format!("{}\n{} --> {}\n{}\n\n",index+1,srt_time(start),srt_time(end),text));
 }
 out
}
fn model_path(config:&EngineConfig)->Option<PathBuf>{
 let mut candidates=Vec::new();
 if let Ok(v)=std::env::var("WHISPER_MODEL_PATH"){candidates.push(PathBuf::from(v));}
 if let Some(v)=config.string("WHISPER_MODEL"){if v!="auto"{candidates.push(PathBuf::from(v));}}
 candidates.extend(["models/ggml-base.en.bin","models/ggml-base.bin",".purffle_assets/whisper/ggml-base.en.bin"].into_iter().map(PathBuf::from));
 candidates.into_iter().find(|p|p.is_file())
}
fn parse_json(raw:&str)->Option<Value>{
 let clean=raw.trim();
 serde_json::from_str(clean).ok().or_else(||{
  let a=clean.find('{')?;let b=clean.rfind('}')?;serde_json::from_str(&clean[a..=b]).ok()
 })
}

async fn vision_storyboard_starts(config:&EngineConfig,source:&Path,work:&Path,duration:f64,
 clip_len:f64,count:usize,sentences:&[crate::clipper_parity::SentenceSpan],brief:&str,token:&CancellationToken)->Result<Option<Vec<f64>>>{
 if token.is_cancelled()||duration<=0.0{return Ok(None);}
 let provider=match providers::resolve_provider(config){Ok(v)=>v,Err(_)=>return Ok(None)};
 let folder=work.join("vision-storyboard");let _=tokio::fs::remove_dir_all(&folder).await;
 tokio::fs::create_dir_all(&folder).await?;
 let interval=(duration/12.0).max(1.0);let pattern=folder.join("frame-%02d.jpg");
 let output=tokio::select!{
  _=token.cancelled()=>return Ok(None),
  r=Command::new(crate::process::ffmpeg_bin()?).kill_on_drop(true).args(["-hide_banner","-loglevel","error","-y","-i"]).arg(source)
   .args(["-vf"]).arg(format!("fps={:.6},scale=384:-2:flags=fast_bilinear",1.0/interval)).args(["-frames:v","12","-q:v","7"]).arg(&pattern).output()=>r?
 };
 if !output.status.success(){return Ok(None);}
 let mut entries=tokio::fs::read_dir(&folder).await?;let mut files=Vec::new();
 while let Some(entry)=entries.next_entry().await?{files.push(entry.path());}
 files.sort();
 let mut images=Vec::new();use base64::Engine as _;
 for (index,path) in files.iter().enumerate(){
  if path.extension().and_then(|v|v.to_str())!=Some("jpg"){continue;}
  let Ok(bytes)=tokio::fs::read(path).await else{continue;};if bytes.is_empty(){continue;}
  images.push(providers::VisionImage{timestamp:index as f64*interval,mime:"image/jpeg".into(),
   base64:base64::engine::general_purpose::STANDARD.encode(bytes)});
 }
 if images.len()<2{return Ok(None);}
 let system="You are a precise short-form video editor. Use only visible storyboard evidence and the supplied transcript. Never invent events. Return only valid JSON.";
 let transcript=if sentences.is_empty(){"No transcript available; choose only visually clear action or scene changes.".to_owned()}
 else{sentences.iter().take(180).map(|s|format!("[{:.1}-{:.1}] {}",s.start,s.end,s.text)).collect::<Vec<_>>().join("\n")};
 let prompt=format!("Creator brief: {}\nStoryboard frames are chronological; adjacent images are approximately {:.1} seconds apart. Select up to {count} distinct clips from a source lasting {duration:.1}s. Each should be approximately {clip_len:.1}s (acceptable range {:.1}-{:.1}s), with a visible hook/action or meaningful spoken beat and a complete payoff. Avoid intros, repeated sections and overlaps. Align to complete transcript sentences where possible. Transcript:\n{transcript}\nReturn {{\"clips\":[{{\"start\":0.0,\"end\":30.0,\"score\":0-100,\"title\":\"...\",\"reason\":\"...\"}}]}}.",if brief.trim().is_empty(){"(none)"}else{brief},interval,(clip_len*0.75).max(5.0),clip_len*1.25);
 let client=ProviderClient::new(config.http_timeout(),8)?;
 let raw=tokio::select!{_=token.cancelled()=>return Ok(None),r=client.complete_vision(&provider,system,&prompt,&images,0.2,2400)=>match r{
  Ok(v)=>v,Err(e)=>{tracing::debug!("Storyboard vision selection unavailable: {e:#}");return Ok(None);}
 }};
 let Some(parsed)=parse_json(&raw)else{return Ok(None);};
 let mut selected=Vec::<(f64,f64,f64)>::new();
 for item in parsed["clips"].as_array().into_iter().flatten(){
  let (Some(start),Some(end))=(item["start"].as_f64(),item["end"].as_f64())else{continue;};
  if start<0.0||end>duration||end<=start{continue;}let length=end-start;
  if length<(clip_len*0.65).max(5.0)||length>clip_len*1.4{continue;}
  let (start,end)=if sentences.is_empty(){(start,end)}else{crate::clipper_parity::snap_to_sentences(start,end,duration,sentences,1.5)};
  if end<=start||end-start<(clip_len*0.65).max(5.0)||end-start>clip_len*1.4{continue;}
  if selected.iter().any(|(a,b,_)|start<*b&&end>*a){continue;}
  selected.push((start,end,item["score"].as_f64().unwrap_or(0.0)));if selected.len()>=count{break;}
 }
 if selected.is_empty(){return Ok(None);}selected.sort_by(|a,b|b.2.total_cmp(&a.2));
 let mut starts=selected.into_iter().map(|v|v.0).collect::<Vec<_>>();starts.truncate(count);
 Ok(Some(starts))
}

pub async fn semantic_starts(config:&EngineConfig,source:&Path,work:&Path,duration:f64,clip_len:f64,count:usize,brief:&str,token:&CancellationToken)->Result<Option<Vec<f64>>>{
 if token.is_cancelled(){return Ok(None);}
 let srt=source.with_extension("srt");
 let transcript=if srt.is_file(){Some(srt)}else{
  let Some(model)=model_path(config)else{
   if let Some(vision)=vision_storyboard_starts(config,source,work,duration,clip_len,count,&[],brief,token).await?{if !vision.is_empty(){return Ok(Some(vision));}}
   return Ok(None);
  };
  let help=Command::new("whisper-cli").arg("--help").output().await;
  if help.is_err(){return Ok(None);}
  tokio::fs::create_dir_all(work).await?;
  let audio=work.join("transcript-audio.wav");let output=work.join("transcript");
  let extracted=tokio::select!{_=token.cancelled()=>return Ok(None),r=Command::new(crate::process::ffmpeg_bin()?).kill_on_drop(true).args(["-hide_banner","-loglevel","error","-y","-i"]).arg(source).args(["-vn","-ac","1","-ar","16000","-c:a","pcm_s16le"]).arg(&audio).output()=>r};
  if !extracted?.status.success(){return Ok(None);}
  let mut whisper=Command::new("whisper-cli");whisper.args(["-m"]).arg(model).arg("-f").arg(&audio).args(["-osrt","-of"]).arg(&output).arg("-ng");
  let result=tokio::select!{_=token.cancelled()=>return Ok(None),r=whisper.output()=>r};
  if !result?.status.success(){return Ok(None);}
  let path=output.with_extension("srt");if !path.is_file(){return Ok(None);}Some(path)
 };
 let Some(transcript)=transcript else{return Ok(None);};
 let raw=tokio::fs::read_to_string(transcript).await.context("read Whisper transcript")?;
 let segments=parse_srt(&raw);if segments.len()<2{return Ok(None);}
 let sentence_spans=segments.iter().enumerate().map(|(i,s)|crate::clipper_parity::SentenceSpan{start:s.start,end:s.end,text:s.text.clone(),word_start:i,word_end:i+1}).collect::<Vec<_>>();
 let mut starts=Vec::<f64>::new();
 for seg in &segments{
  let start=(seg.start-1.0).clamp(0.0,(duration-clip_len).max(0.0));
  if starts.iter().all(|v|(*v-start).abs()>clip_len*0.35){starts.push(start);}
  if starts.len()>=48{break;}
 }
 if starts.len()<count{for i in 0..count{let v=(duration-clip_len).max(0.0)*i as f64/(count.saturating_sub(1).max(1) as f64);if starts.iter().all(|x|(*x-v).abs()>clip_len*0.35){starts.push(v);}}}
 if starts.len()<count{return Ok(None);}
 let candidates=starts.iter().take(48).enumerate().map(|(i,start)|{
  let end=(start+clip_len).min(duration);
  let text=segments.iter().filter(|s|s.end>=*start&&s.start<=end).map(|s|s.text.as_str()).collect::<Vec<_>>().join(" ");
  json!({"index":i,"start":(start*100.0).round()/100.0,"transcript":text.chars().take(700).collect::<String>()})
 }).collect::<Vec<_>>();
 if let Some(vision)=vision_storyboard_starts(config,source,work,duration,clip_len,count,&sentence_spans,brief,token).await?{
  if !vision.is_empty(){return Ok(Some(vision));}
 }
 let provider=match providers::resolve_provider(config){Ok(p)=>p,Err(_)=>return Ok(None)};
 let client=ProviderClient::new(config.http_timeout(),8)?;
 let system="You select the strongest short-form video excerpts from timestamped transcripts. Choose moments with a clear hook, self-contained context, useful information or payoff, and a satisfying ending. Avoid intros, repeated points, incomplete sentences, and context-dependent fragments. Do not invent transcript content. Return ONLY JSON: {\"selected\":[{\"index\":0,\"score\":0-100}]} sorted strongest first.";
 let prompt=format!("Select {count} non-overlapping excerpts, each approximately {clip_len:.1} seconds, from this transcript candidate list. Return exactly {count} indices where possible. Candidates:\n{}",Value::Array(candidates));
 let messages=[ChatMessage{role:"system".into(),content:system.into()},ChatMessage{role:"user".into(),content:prompt}];
 let raw=tokio::select!{_=token.cancelled()=>return Ok(None),r=client.complete_with_fallback(config,&provider,&messages,0.15,1200)=>r};
 let parsed=match parse_json(&raw?){Some(v)=>v,None=>return Ok(None)};
 let mut selected=Vec::<(f64,f64)>::new();
 for item in parsed["selected"].as_array().into_iter().flatten(){
  let index=item["index"].as_u64().unwrap_or(u64::MAX) as usize;
  let Some(start)=starts.get(index).copied()else{continue;};
  let (snapped,_) = crate::clipper_parity::snap_to_sentences(start,start+clip_len,duration,&sentence_spans,1.2);
  if selected.iter().all(|(other,_)|(*other-snapped).abs()>=clip_len*0.7){selected.push((snapped,item["score"].as_f64().unwrap_or(0.0)));}
  if selected.len()>=count{break;}
 }
 selected.sort_by(|a,b|b.1.total_cmp(&a.1));
 let mut result=selected.into_iter().map(|v|v.0).collect::<Vec<_>>();
 if result.len()<count{return Ok(None);}
 result.truncate(count);Ok(Some(result))
}

/// Return an FFmpeg crop/scale chain that follows the largest detected face through a clip.
/// Detection is local and anonymous (centre points only); it never stores face images or identities.
/// OpenCV is optional: None means the caller should keep its normal centre-crop fallback.
pub async fn face_crop_filter(source:&Path,start:f64,duration:f64,out_w:u32,out_h:u32,cache_dir:&Path)->Result<Option<String>>{
 let media=match crate::process::probe(source).await{Ok(value)=>value,Err(_)=>return Ok(None)};
  let sw=media.width;let sh=media.height;
  if sw==0||sh==0{return Ok(None);}
  let target=out_w as f64/out_h.max(1) as f64;
 if sw as f64/sh as f64<=target+0.01{return Ok(None);}
 let model_dir=cache_dir.join("models");
 tokio::fs::create_dir_all(&model_dir).await?;
 let yunet=model_dir.join("face_detection_yunet_2023mar.onnx");
 let py=r#"import cv2,json,sys,os,urllib.request
path,start,duration,yunet=sys.argv[1],float(sys.argv[2]),float(sys.argv[3]),sys.argv[4]
cap=cv2.VideoCapture(path)
if not cap.isOpened(): print("[]"); raise SystemExit(0)
# Prefer OpenCV Zoo YuNet, then MediaPipe, then Haar.
kind=None; detector=None
try:
 if hasattr(cv2,"FaceDetectorYN"):
  if not os.path.isfile(yunet) or os.path.getsize(yunet)<100000:
   os.makedirs(os.path.dirname(yunet),exist_ok=True)
   tmp=yunet+".part"
   with urllib.request.urlopen("https://github.com/opencv/opencv_zoo/raw/main/models/face_detection_yunet/face_detection_yunet_2023mar.onnx",timeout=20) as response:
    data=response.read(5*1024*1024+1)
   if not data or len(data)>5*1024*1024: raise RuntimeError("YuNet model missing or too large")
   with open(tmp,"wb") as model_file: model_file.write(data)
   os.replace(tmp,yunet)
  detector=cv2.FaceDetectorYN.create(yunet,"",(320,320),0.6,0.3,20); kind="yunet"
except Exception: detector=None
if detector is None:
 try:
  import mediapipe as mp
  detector=mp.solutions.face_detection.FaceDetection(model_selection=1,min_detection_confidence=0.5);kind="mediapipe"
 except Exception: detector=None
cascade=None
if detector is None:
 cascade=cv2.CascadeClassifier(cv2.data.haarcascades+"haarcascade_frontalface_default.xml")
 if cascade.empty(): print("[]"); raise SystemExit(0)
samples=[]
count=max(1,min(100,int(duration/0.5+0.999999)))
for i in range(count):
 t=min(duration,(i+0.5)*0.5)
 cap.set(cv2.CAP_PROP_POS_MSEC,(start+t)*1000)
 ok,frame=cap.read()
 if not ok: continue
 scale=min(1.0,640.0/max(frame.shape[1],1))
 if scale<1: frame=cv2.resize(frame,None,fx=scale,fy=scale,interpolation=cv2.INTER_AREA)
 h0,w0=frame.shape[:2]
 boxes=[]
 if kind=="yunet":
  detector.setInputSize((w0,h0)); _,faces=detector.detect(frame)
  for face in (faces if faces is not None else []):
   x,y,w,h=map(float,face[:4]); boxes.append((x+w/2,y+h/2,w*h,float(face[-1])))
 elif kind=="mediapipe":
  result=detector.process(cv2.cvtColor(frame,cv2.COLOR_BGR2RGB))
  for detection in (result.detections or []):
   box=detection.location_data.relative_bounding_box
   x=max(0.0,box.xmin); y=max(0.0,box.ymin); w=max(0.0,box.width); h=max(0.0,box.height)
   boxes.append(((x+w/2)*w0,(y+h/2)*h0,w*h*w0*h0,float(detection.score[0]) if detection.score else 0.0))
 else:
  gray=cv2.cvtColor(frame,cv2.COLOR_BGR2GRAY)
  for x,y,w,h in cascade.detectMultiScale(gray,scaleFactor=1.10,minNeighbors=5,minSize=(24,24)):
   boxes.append((x+w/2,y+h/2,w*h,1.0))
 if boxes:
  cx=max(boxes,key=lambda b:b[2]*b[3])[0]/max(w0,1)
  samples.append([round(t,3),round(min(1.0,max(0.0,cx)),6)])
cap.release()
if kind=="mediapipe": detector.close()
print(json.dumps(samples))
"#;
 let mut centres:Vec<(f64,f64)>=Vec::new();
 for python in ["python3","python"]{
  let result=Command::new(python).arg("-c").arg(py).arg(source).arg(format!("{start:.3}")).arg(format!("{duration:.3}")).arg(&yunet).output().await;
  if let Ok(output)=result{
   if output.status.success(){
    if let Ok(rows)=serde_json::from_slice::<Vec<Vec<f64>>>(&output.stdout){
     centres=rows.into_iter().filter_map(|r|if r.len()>=2&&r[0].is_finite()&&r[1].is_finite(){Some((r[0].clamp(0.0,duration),r[1].clamp(0.0,1.0)))}else{None}).collect();
     if !centres.is_empty(){break;}
    }
   }
  }
 }
 if centres.is_empty(){return Ok(None);}
 centres.sort_by(|a,b|a.0.total_cmp(&b.0));
 let target=out_w as f64/out_h.max(1) as f64;
 let (crop_w,crop_h)=if sw as f64/sh as f64>target{(((sh as f64*target) as u32/2*2) as f64,(sh/2*2) as f64)}else{((sw/2*2) as f64,((sw as f64/target) as u32/2*2) as f64)};
 let max_x=(sw as f64-crop_w).max(0.0);
 let mut points=centres.into_iter().map(|(t,n)|(t,(n*sw as f64-crop_w/2.0).clamp(0.0,max_x))).collect::<Vec<_>>();
 // Python smooths only real detections; synthetic first/last hold points are added afterwards.
 let raw=points.clone();
 for i in 0..points.len(){
  let lo=i.saturating_sub(2);let hi=(i+3).min(raw.len());
  let mut window=raw[lo..hi].iter().map(|p|p.1).collect::<Vec<_>>();
  window.sort_by(f64::total_cmp);
  let mid=window.len()/2;
  points[i].1=if window.len()%2==1{window[mid]}else if (window[mid-1]-raw[i].1).abs()<=(window[mid]-raw[i].1).abs(){window[mid-1]}else{window[mid]};
 }
 if points[0].0>0.0{let x=points[0].1;points.insert(0,(0.0,x));}
 if points.last().is_some_and(|p|p.0<duration){let x=points.last().map(|p|p.1).unwrap_or(max_x/2.0);points.push((duration,x));}
 let median_value=|values:&[f64]|{
  let mut sorted=values.to_vec();sorted.sort_by(f64::total_cmp);
  let mid=sorted.len()/2;
  if sorted.len()%2==1{sorted[mid]}else{(sorted[mid-1]+sorted[mid])/2.0}
 };
 let mut segments:Vec<(f64,Vec<f64>)>=Vec::new();
 for (t,x) in &points{
  if let Some((_,xs))=segments.last_mut(){
   let med=median_value(xs);
   if (x-med).abs()<=sw as f64*0.12{xs.push(*x);continue;}
  }
  segments.push((*t,vec![*x]));
 }
 let mut merged:Vec<(f64,Vec<f64>)>=Vec::new();
 for i in 0..segments.len(){
  let (t,xs)=&segments[i];
  let finish=segments.get(i+1).map(|v|v.0).unwrap_or(duration);
  if !merged.is_empty()&&finish-*t<1.0{merged.last_mut().unwrap().1.extend(xs.iter().copied());}
  else{merged.push((*t,xs.clone()));}
 }
 let plan=merged.iter().enumerate().map(|(i,(t,xs))|{
  let median=median_value(xs);
  (if i==0{0.0}else{(((*t-0.25)*100.0).round()/100.0).max(0.0)},median)
 }).collect::<Vec<_>>();
 if plan.is_empty(){return Ok(None);}
 let left=|centre:f64|((centre-crop_w/2.0).clamp(0.0,max_x)/2.0).floor()*2.0;
 let mut expr=format!("{:.0}",left(plan.last().unwrap().1));
 for pair in plan.windows(2).rev(){
  expr=format!("if(lt(t\\,{:.2})\\,{:.0}\\,{expr})",pair[1].0,left(pair[0].1));
 }
 if plan.len()==1{expr=format!("{:.0}",left(plan[0].1));}
 Ok(Some(format!("crop=w={crop_w:.0}:h={crop_h:.0}:x='{expr}':y=0,scale={out_w}:{out_h}:flags=lanczos,setsar=1")))
}


#[derive(Clone,Debug)]
pub struct VisualFeature{pub time:f64,pub luminance:f64,pub contrast:f64,pub edge:f64,pub colour:f64,pub change:f64,pub face_signal:f64,pub eye_signal:f64,pub animation_texture:f64,pub ocr_signal:f64,pub scene_cut:bool}
#[derive(Clone,Debug)]
pub struct VisualMoment{pub start:f64,pub end:f64,pub score:u8,pub reason:String}

/// Decode a small RGB storyboard and calculate model-free pixel signals, matching Python's
/// native_visual_features path (scene change, motion, luminance, contrast, edges and colour spread).
pub async fn native_visual_features(source:&Path,duration:f64,work:&Path,sample_every:f64,max_samples:usize,token:&CancellationToken)->Result<Vec<VisualFeature>>{
 if duration<=0.0||max_samples<2{return Ok(Vec::new());}
 tokio::fs::create_dir_all(work).await?;
 let every=sample_every.max(duration/max_samples as f64);
 let frames=(duration/every).ceil().clamp(1.0,max_samples as f64) as usize;
 let width=96usize;let height=54usize;let frame_bytes=width*height*3;
 let mut command=Command::new(crate::process::ffmpeg_bin()?).kill_on_drop(true);
 command.args(["-hide_banner","-loglevel","error","-i"]).arg(source)
  .args(["-vf",&format!("fps={:.8},scale={width}:{height}:flags=area,format=rgb24",1.0/every),"-frames:v",&frames.to_string(),"-f","rawvideo","pipe:1"]);
 command.kill_on_drop(true);
 let output=tokio::select!{_=token.cancelled()=>return Ok(Vec::new()),r=command.output()=>r?};
 if !output.status.success(){anyhow::bail!("FFmpeg native visual scan failed: {}",String::from_utf8_lossy(&output.stderr));}
 let mut result=Vec::new();let mut previous:Option<Vec<u8>>=None;
 for (index,frame) in output.stdout.chunks_exact(frame_bytes).enumerate(){
  if token.is_cancelled(){return Ok(Vec::new());}
  let mut gray=Vec::with_capacity(width*height);let mut hist=[0usize;768];let mut sum=0.0;let mut sum_sq=0.0;
  for px in frame.chunks_exact(3){
   let r=px[0] as f64;let g=px[1] as f64;let b=px[2] as f64;
   let y=(0.299*r+0.587*g+0.114*b).round().clamp(0.0,255.0) as u8;gray.push(y);
   sum+=y as f64;sum_sq+=(y as f64).powi(2);
   hist[px[0] as usize]+=1;hist[256+px[1] as usize]+=1;hist[512+px[2] as usize]+=1;
  }
  let total=gray.len() as f64;let mean=sum/total;let std=(sum_sq/total-mean*mean).max(0.0).sqrt();
  let mut edges=0u64;for y in 0..height{for x in 0..width{let i=y*width+x;if x+1<width{edges+=gray[i].abs_diff(gray[i+1]) as u64;}if y+1<height{edges+=gray[i].abs_diff(gray[i+width]) as u64;}}}
  let edge=(edges as f64/(2.0*width as f64*height as f64*255.0*0.22)).min(1.0);
  let spread=hist.iter().filter(|v|**v as f64>total*3.0*0.002).count() as f64/96.0;
  let change=previous.as_ref().map(|old|gray.iter().zip(old).map(|(a,b)|a.abs_diff(*b) as f64).sum::<f64>()/total/64.0).unwrap_or(0.0).min(1.0);
  result.push(VisualFeature{time:(index as f64*every).min(duration),luminance:mean/255.0,contrast:(std/96.0).min(1.0),edge,colour:spread.min(1.0),change,face_signal:0.0,eye_signal:0.0,animation_texture:0.0,ocr_signal:0.0,scene_cut:change>=0.42});
  previous=Some(gray);
 }
 Ok(result)
}

/// Optional local CV/OCR enrichment. Missing OpenCV/Tesseract leaves the pixel-only analysis intact.
pub async fn enrich_native_visual_context(source:&Path,duration:f64,work:&Path,features:&mut [VisualFeature],every:f64,max_samples:usize,token:&CancellationToken)->Result<Value>{
 if token.is_cancelled(){anyhow::bail!("clip analysis cancelled");}
 let mut result=json!({"face_frames":0,"eye_frames":0,"face_tracks":0,"ocr_frames":0,"texts":[],"animation_like_frames":0,"scene_changes":0});
 if features.is_empty()||duration<=0.0{return Ok(result);}
 for frame in features.iter_mut(){frame.scene_cut=frame.change>=0.42;}
 result["scene_changes"]=json!(features.iter().filter(|f|f.scene_cut).count());
 let folder=work.join("native-context");tokio::fs::create_dir_all(&folder).await?;
 if let Ok(mut entries)=tokio::fs::read_dir(&folder).await{while let Ok(Some(entry))=entries.next_entry().await{
  if entry.path().extension().and_then(|v|v.to_str())==Some("jpg"){let _=tokio::fs::remove_file(entry.path()).await;}
 }}
 let interval=every.max(duration/max_samples.max(1) as f64);let pattern=folder.join("context-%04d.jpg");
 let extracted=tokio::select!{
  _=token.cancelled()=>anyhow::bail!("clip analysis cancelled"),
  result=Command::new(crate::process::ffmpeg_bin()?).kill_on_drop(true).args(["-hide_banner","-loglevel","error","-y","-i"]).arg(source)
   .args(["-vf",&format!("fps={:.6},scale=320:180:flags=area",1.0/interval),"-frames:v",&max_samples.to_string(),"-q:v","7"])
   .arg(&pattern).output()=>result?,
 };
 if !extracted.status.success(){return Ok(result);}
 let py=r#"import json,os,sys,subprocess,glob
try:
 import cv2
except Exception:
 cv2=None
folder,interval,duration=sys.argv[1],float(sys.argv[2]),float(sys.argv[3])
out={"face_frames":0,"eye_frames":0,"face_tracks":0,"ocr_frames":0,"texts":[],"animation_like_frames":0,"face_track_spans":[],"frame_signals":[]}
face=eye=None
if cv2 is not None:
 try:
  face=cv2.CascadeClassifier(cv2.data.haarcascades+"haarcascade_frontalface_default.xml")
  eye=cv2.CascadeClassifier(cv2.data.haarcascades+"haarcascade_eye_tree_eyeglasses.xml")
  if face.empty(): face=None
  if eye.empty(): eye=None
 except Exception: face=eye=None
tracks=[]
for index,path in enumerate(sorted(glob.glob(os.path.join(folder,"context-*.jpg")))):
 has_face=False;has_eye=False;animation_like=False
 if cv2 is not None:
  frame=cv2.imread(path)
  if frame is not None:
   gray=cv2.cvtColor(frame,cv2.COLOR_BGR2GRAY)
   faces=face.detectMultiScale(gray,scaleFactor=1.12,minNeighbors=4,minSize=(22,22)) if face is not None else []
   has_face=len(faces)>0
   if has_face:
    out["face_frames"]+=1
    for x,y,w,h in faces[:5]:
     centre=((x+w/2)/max(1,frame.shape[1]),(y+h/2)/max(1,frame.shape[0]))
     match=next((t for t in tracks if index*interval-t["last"]<=5.0 and ((t["centre"][0]-centre[0])**2+(t["centre"][1]-centre[1])**2)**0.5<0.22),None)
     if match is None: tracks.append({"first":index*interval,"last":index*interval,"centre":centre,"hits":1})
     else: match["last"]=index*interval;match["centre"]=centre;match["hits"]+=1
     if eye is not None and len(eye.detectMultiScale(gray[y:y+h,x:x+w],scaleFactor=1.1,minNeighbors=3,minSize=(5,5)))>=1: has_eye=True;out["eye_frames"]+=1
   animation_like=cv2.Canny(gray,80,160).mean()/255.0>0.16 and cv2.cvtColor(frame,cv2.COLOR_BGR2HSV)[:,:,1].mean()/255.0>0.42
 if animation_like: out["animation_like_frames"]+=1
 has_ocr=False
 if index%3==0:
  try:
   p=subprocess.run(["tesseract",path,"stdout","--psm","11"],capture_output=True,text=True,timeout=4,check=False)
   detected=" ".join(p.stdout.split())
   if len(detected)>=4:
    has_ocr=True
    if detected not in out["texts"] and len(out["texts"])<20: out["texts"].append(detected[:160]);out["ocr_frames"]+=1
  except (OSError,subprocess.TimeoutExpired): pass
 out["frame_signals"].append({"time":round(index*interval,3),"face":has_face,"eye":has_eye,"animation":animation_like,"ocr":has_ocr})
out["face_tracks"]=sum(1 for t in tracks if t["hits"]>=2)
out["face_track_spans"]=[{"start":round(t["first"],2),"end":round(t["last"],2),"observations":t["hits"]} for t in tracks if t["hits"]>=2][:30]
print(json.dumps(out))
"#;
 for python in ["python3","python"]{
  let run=tokio::select!{
   _=token.cancelled()=>anyhow::bail!("clip analysis cancelled"),
   result=Command::new(python).kill_on_drop(true).arg("-c").arg(py).arg(&folder).arg(format!("{interval:.6}")).arg(format!("{duration:.3}")).output()=>result,
  };
  if let Ok(output)=run{if output.status.success(){if let Ok(value)=serde_json::from_slice::<Value>(&output.stdout){
   let signals=value["frame_signals"].as_array().cloned().unwrap_or_default();
   let n=features.len() as f64;
   let face=value["face_frames"].as_f64().unwrap_or(0.0)/n;
   let eye=value["eye_frames"].as_f64().unwrap_or(0.0)/n;
   let animation=value["animation_like_frames"].as_f64().unwrap_or(0.0)/n;
   for f in features.iter_mut(){
    let index=(f.time/interval).round().max(0.0) as usize;
    if let Some(signal)=signals.get(index){
     f.face_signal=if signal["face"].as_bool()==Some(true){1.0}else{0.0};
     f.eye_signal=if signal["eye"].as_bool()==Some(true){1.0}else{0.0};
     f.animation_texture=if signal["animation"].as_bool()==Some(true){1.0}else{0.0};
     f.ocr_signal=if signal["ocr"].as_bool()==Some(true){1.0}else{0.0};
    }else{f.face_signal=face.min(1.0);f.eye_signal=eye.min(1.0);f.animation_texture=animation.min(1.0);f.ocr_signal=0.0;}
   }
   result=value;break;
  }}}
 }
 Ok(result)
}

/// Rank variable-length moments using motion, scene changes, visual detail, people,
/// animation texture and OCR evidence. Short, medium and long windows are all considered;
/// a single fixed window used to hide strong hooks that happened near either edge.
pub fn rank_native_visual_moments(features:&[VisualFeature],duration:f64,count:usize,min_seconds:f64,max_seconds:f64)->Vec<VisualMoment>{
 if features.len()<2||!duration.is_finite()||duration<=0.0||count==0{return Vec::new();}
 let min_len=min_seconds.max(5.0).min(duration);
 let max_len=max_seconds.max(min_len).min(duration);
 let mid_len=((min_len+max_len)/2.0).clamp(min_len,max_len);
 let mut spans=vec![min_len,mid_len,max_len];
 spans.sort_by(f64::total_cmp);spans.dedup_by(|a,b|(*a-*b).abs()<0.5);
 let mut candidates=Vec::<VisualMoment>::new();
 for span in spans{
  let step=5.0_f64.max(span*0.30);
  let mut starts=Vec::new();let mut cursor=0.0;
  while cursor+span<=duration+0.01&&starts.len()<300{starts.push(cursor);cursor+=step;}
  let tail=(duration-span).max(0.0);
  if starts.last().is_none_or(|last|tail-*last>1.0){starts.push(tail);}
  for start in starts{
   let end=(start+span).min(duration);
   let inside=features.iter().filter(|f|f.time>=start&&f.time<=end).collect::<Vec<_>>();
   if inside.len()<2{continue;}
   let changes=inside.iter().skip(1).map(|f|f.change.clamp(0.0,1.0)).collect::<Vec<_>>();
   let events=changes.iter().filter(|v|**v>=0.34).count();
   let motion=changes.iter().sum::<f64>()/changes.len().max(1) as f64;
   let detail=inside.iter().map(|f|f.edge.clamp(0.0,1.0)).sum::<f64>()/inside.len() as f64;
   let contrast=inside.iter().map(|f|f.contrast.clamp(0.0,1.0)).sum::<f64>()/inside.len() as f64;
   let colour=inside.iter().map(|f|f.colour.clamp(0.0,1.0)).sum::<f64>()/inside.len() as f64;
   let faces=inside.iter().map(|f|f.face_signal.clamp(0.0,1.0)).sum::<f64>()/inside.len() as f64;
   let eyes=inside.iter().map(|f|f.eye_signal.clamp(0.0,1.0)).sum::<f64>()/inside.len() as f64;
   let animation=inside.iter().map(|f|f.animation_texture.clamp(0.0,1.0)).sum::<f64>()/inside.len() as f64;
   let ocr=inside.iter().map(|f|f.ocr_signal.clamp(0.0,1.0)).sum::<f64>()/inside.len() as f64;
   let cuts=inside.iter().filter(|f|f.scene_cut).count();
   let event_score=(events as f64/3.0).min(1.0);
   let motion_score=(motion*2.2).min(1.0);
   // OCR is a modest cue, not a requirement: title cards/subtitles can identify
   // a useful moment, but text-free footage must remain fully rankable.
   let score=(100.0*(0.26*event_score+0.22*motion_score+0.15*detail+0.09*contrast
    +0.06*colour+0.07*faces+0.02*eyes+0.05*animation+0.08*ocr)).clamp(0.0,100.0) as u8;
   if score>0{
    candidates.push(VisualMoment{start,end,score,reason:format!(
     "Native visual evidence: {events} activity spikes, {cuts} scene cuts; motion {motion:.2}, detail {detail:.2}, face {faces:.2}, animation {animation:.2}, on-screen text {ocr:.2}"
    )});
   }
  }
 }
 candidates.sort_by(|a,b|b.score.cmp(&a.score).then_with(||a.start.total_cmp(&b.start)));
 let mut selected:Vec<VisualMoment>=Vec::new();
 for item in candidates{
  if selected.iter().any(|v|item.start<v.end&&item.end>v.start){continue;}
  selected.push(item);if selected.len()>=count{break;}
 }
 selected
}

#[cfg(test)]mod tests{
 use super::*;
 #[test]fn parses_srt_timestamps_and_text(){let s=parse_srt("1\n00:00:01,200 --> 00:00:03,500\nHello there.\n\n2\n00:00:04,000 --> 00:00:05,000\nGoodbye.");assert_eq!(s.len(),2);assert!((s[0].start-1.2).abs()<0.001);assert_eq!(s[1].text,"Goodbye.");}
 #[test]fn clip_captions_follow_cut_ranges_and_continuous_output_clock(){
  let raw="1\n00:00:01,000 --> 00:00:02,000\nFirst line.\n\n2\n00:00:02,500 --> 00:00:04,000\nSecond line.\n";
  let result=clip_captions_srt(raw,0.0,&[(0.0,2.0),(3.0,5.0)]);
  assert!(result.contains("00:00:01,000 --> 00:00:02,000\nFirst line."));
  assert!(result.contains("00:00:02,000 --> 00:00:03,000\nSecond line."));
 }
 #[test]fn native_ranker_returns_non_overlapping_activity_moments(){
  let features=(0..120).map(|i|VisualFeature{time:i as f64,luminance:0.5,contrast:0.6,edge:0.7,colour:0.6,change:if i%4==0{0.9}else{0.1},face_signal:0.0,eye_signal:0.0,animation_texture:0.0,ocr_signal:0.0,scene_cut:i%4==0}).collect::<Vec<_>>();
  let ranked=rank_native_visual_moments(&features,120.0,4,10.0,20.0);
  assert!(!ranked.is_empty());for pair in ranked.windows(2){assert!(pair[0].end<=pair[1].start||pair[1].end<=pair[0].start);}
 }
 #[test]fn native_ranker_considers_variable_clip_lengths_and_ocr_evidence(){
  let features=(0..100).map(|i|{
   let action=(38..=47).contains(&i);
   VisualFeature{time:i as f64,luminance:0.5,contrast:if action{0.9}else{0.3},edge:if action{0.95}else{0.25},
    colour:0.5,change:if action&&i%2==0{0.95}else{0.05},face_signal:if action{0.8}else{0.0},
    eye_signal:0.0,animation_texture:0.0,ocr_signal:if action{0.9}else{0.0},scene_cut:action&&i%3==0}
  }).collect::<Vec<_>>();
  let ranked=rank_native_visual_moments(&features,100.0,3,10.0,30.0);
  assert!(!ranked.is_empty());
  assert!(ranked.iter().any(|v|v.end-v.start>=10.0&&v.end-v.start<=30.0));
  assert!(ranked.iter().any(|v|v.reason.contains("on-screen text")));
  for a in 0..ranked.len(){for b in a+1..ranked.len(){assert!(ranked[a].end<=ranked[b].start||ranked[b].end<=ranked[a].start);}}
 }
}

/// Produce the same publish-ready metadata as Python's clip planner, using the selected
/// moments and transcript evidence. If no LLM is configured, callers retain their local fallback.
pub async fn enrich_clip_metadata(config:&EngineConfig,transcript:&str,starts:&[f64],durations:&[f64],clip_len:f64,
 brief:&str,language:&str,token:&CancellationToken)->Result<Vec<Value>>{
 if starts.is_empty()||token.is_cancelled(){return Ok(Vec::new());}
 let provider=match providers::resolve_provider(config){Ok(v)=>v,Err(_)=>return Ok(Vec::new())};
 let segments=parse_srt(transcript);
 let candidates=starts.iter().enumerate().map(|(index,start)|{
  let span=durations.get(index).copied().unwrap_or(clip_len).max(0.1);
  let end=(*start+span).max(*start);
  let excerpt=segments.iter().filter(|s|s.end>*start&&s.start<end)
   .map(|s|format!("[{:.1}-{:.1}] {}",s.start,s.end,s.text)).collect::<Vec<_>>().join("\n");
  json!({"index":index,"start":start,"end":end,"transcript":if excerpt.is_empty(){"(No transcript available; use only the supplied moment boundaries and avoid inventing spoken content.)".to_owned()}else{excerpt}})
 }).collect::<Vec<_>>();
 let system="You are an expert short-form video editor. Create accurate, publish-ready metadata for selected standalone clips. Never invent events or spoken claims. Return one JSON object only.";
 let prompt=format!("Creator brief: {}\nVideo language: {}\nEach candidate is already selected; do not change its start or end. For every candidate, create a curiosity-driven honest title (maximum 60 characters), an on-screen opening hook (maximum 6 words), a two-sentence description ending with a useful question, 3-5 relevant hashtags, 8-12 search tags, a retention score from 0-100 and one concise evidence-based reason. The opening must make sense to a viewer who has not seen the original video. Use the transcript only; if it is missing, do not invent dialogue. Return {{\"clips\":[{{\"index\":0,\"title\":\"...\",\"hook_text\":\"...\",\"description\":\"...\",\"hashtags\":[],\"tags\":[],\"score\":0,\"reason\":\"...\"}}]}}.\nCandidates:\n{}",if brief.trim().is_empty(){"(No special brief)"}else{brief},if language.trim().is_empty(){"und"}else{language},Value::Array(candidates));
 let client=ProviderClient::new(config.http_timeout(),8)?;
 let messages=[ChatMessage{role:"system".into(),content:system.into()},ChatMessage{role:"user".into(),content:prompt}];
 let raw=tokio::select!{_ = token.cancelled()=>return Ok(Vec::new()),r=client.complete_with_fallback(config,&provider,&messages,0.2,3000)=>match r{Ok(v)=>v,Err(e)=>{tracing::debug!("Clip metadata enrichment unavailable: {e:#}");return Ok(Vec::new());}}};
 let Some(parsed)=parse_json(&raw)else{return Ok(Vec::new());};
 let mut out=vec![Value::Null;starts.len()];
 for item in parsed["clips"].as_array().into_iter().flatten(){
  let index=item["index"].as_u64().unwrap_or(u64::MAX) as usize;if index>=out.len(){continue;}
  let clean=|key:&str,max:usize|item[key].as_str().unwrap_or("").trim().chars().take(max).collect::<String>();
  let list=|key:&str,max:usize|item[key].as_array().into_iter().flatten().filter_map(Value::as_str)
   .map(|s|s.trim().to_owned()).filter(|s|!s.is_empty()).take(max).collect::<Vec<_>>();
  let mut hashtags=list("hashtags",5).into_iter().map(|s|if s.starts_with('#'){s}else{format!("#{s}")}).collect::<Vec<_>>();
  if hashtags.is_empty(){hashtags.push("#shorts".into());}
  let tags=list("tags",12);
  let hook=clean("hook_text",100).split_whitespace().take(6).collect::<Vec<_>>().join(" ");
  out[index]=json!({"title":clean("title",60),"hook_text":hook,"description":clean("description",1200),
   "hashtags":hashtags,"tags":tags,"score":item["score"].as_i64().unwrap_or(0).clamp(0,100),
   "reason":clean("reason",500)});
 }
 Ok(out)
}
