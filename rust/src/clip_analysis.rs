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
pub async fn semantic_starts(config:&EngineConfig,source:&Path,work:&Path,duration:f64,clip_len:f64,count:usize,token:&CancellationToken)->Result<Option<Vec<f64>>>{
 if token.is_cancelled(){return Ok(None);}
 let srt=source.with_extension("srt");
 let transcript=if srt.is_file(){Some(srt)}else{
  let Some(model)=model_path(config)else{return Ok(None);};
  let help=Command::new("whisper-cli").arg("--help").output().await;
  if help.is_err(){return Ok(None);}
  tokio::fs::create_dir_all(work).await?;
  let audio=work.join("transcript-audio.wav");let output=work.join("transcript");
  let extracted=tokio::select!{_=token.cancelled()=>return Ok(None),r=Command::new("ffmpeg").args(["-hide_banner","-loglevel","error","-y","-i"]).arg(source).args(["-vn","-ac","1","-ar","16000","-c:a","pcm_s16le"]).arg(&audio).output()=>r};
  if !extracted?.status.success(){return Ok(None);}
  let mut whisper=Command::new("whisper-cli");whisper.args(["-m"]).arg(model).arg("-f").arg(&audio).args(["-osrt","-of"]).arg(&output).arg("-ng");
  let result=tokio::select!{_=token.cancelled()=>return Ok(None),r=whisper.output()=>r};
  if !result?.status.success(){return Ok(None);}
  let path=output.with_extension("srt");if !path.is_file(){return Ok(None);}Some(path)
 };
 let Some(transcript)=transcript else{return Ok(None);};
 let raw=tokio::fs::read_to_string(transcript).await.context("read Whisper transcript")?;
 let segments=parse_srt(&raw);if segments.len()<2{return Ok(None);}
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
  if selected.iter().all(|(other,_)|(*other-start).abs()>=clip_len*0.7){selected.push((start,item["score"].as_f64().unwrap_or(0.0)));}
  if selected.len()>=count{break;}
 }
 selected.sort_by(|a,b|b.1.total_cmp(&a.1));
 let mut result=selected.into_iter().map(|v|v.0).collect::<Vec<_>>();
 if result.len()<count{return Ok(None);}
 result.truncate(count);result.sort_by(f64::total_cmp);Ok(Some(result))
}

/// Return an FFmpeg crop/scale chain that follows the largest detected face through a clip.
/// Detection is local and anonymous (centre points only); it never stores face images or identities.
/// OpenCV is optional: None means the caller should keep its normal centre-crop fallback.
pub async fn face_crop_filter(source:&Path,start:f64,duration:f64,out_w:u32,out_h:u32,cache_dir:&Path)->Result<Option<String>>{
 let probe=Command::new("ffprobe").args(["-v","error","-select_streams","v:0","-show_entries","stream=width,height","-of","csv=p=0:s=x"]).arg(source).output().await;
 let Ok(probe)=probe else{return Ok(None);};
 if !probe.status.success(){return Ok(None);}
 let dimensions=String::from_utf8_lossy(&probe.stdout);
 let Some((sw,sh))=dimensions.trim().split_once('x').and_then(|(w,h)|Some((w.parse::<u32>().ok()?,h.parse::<u32>().ok()?)))else{return Ok(None);};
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
 if points[0].0>0.0{let x=points[0].1;points.insert(0,(0.0,x));}
 if points.last().is_some_and(|p|p.0<duration){let x=points.last().map(|p|p.1).unwrap_or(max_x/2.0);points.push((duration,x));}
 // Match Python's running-median smoothing and shot-aware reframing.
 let raw=points.clone();
 for i in 0..points.len(){
  let lo=i.saturating_sub(2);let hi=(i+3).min(raw.len());
  let mut window=raw[lo..hi].iter().map(|p|p.1).collect::<Vec<_>>();
  window.sort_by(f64::total_cmp);
  let mid=window.len()/2;
  points[i].1=if window.len()%2==1{window[mid]}else if (window[mid-1]-raw[i].1).abs()<=(window[mid]-raw[i].1).abs(){window[mid-1]}else{window[mid]};
 }
 let mut segments:Vec<(f64,Vec<f64>)>=Vec::new();
 for (t,x) in &points{
  if let Some((_,xs))=segments.last_mut(){
   let mut sorted=xs.clone();sorted.sort_by(f64::total_cmp);
   let med=sorted[sorted.len()/2];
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
  let mut values=xs.clone();values.sort_by(f64::total_cmp);
  let median=values[values.len()/2];
  (if i==0{0.0}else{(*t-0.25).max(0.0)},median)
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

#[cfg(test)]mod tests{
 use super::*;
 #[test]fn parses_srt_timestamps_and_text(){let s=parse_srt("1\n00:00:01,200 --> 00:00:03,500\nHello there.\n\n2\n00:00:04,000 --> 00:00:05,000\nGoodbye.");assert_eq!(s.len(),2);assert!((s[0].start-1.2).abs()<0.001);assert_eq!(s[1].text,"Goodbye.");}
}
