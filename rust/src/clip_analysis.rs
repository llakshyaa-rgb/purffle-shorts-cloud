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
 let raw=tokio::select!{_=token.cancelled()=>return Ok(None),r=client.complete(&provider,&messages,0.15,1200)=>r};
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
#[cfg(test)]mod tests{
 use super::*;
 #[test]fn parses_srt_timestamps_and_text(){let s=parse_srt("1\n00:00:01,200 --> 00:00:03,500\nHello there.\n\n2\n00:00:04,000 --> 00:00:05,000\nGoodbye.");assert_eq!(s.len(),2);assert!((s[0].start-1.2).abs()<0.001);assert_eq!(s[1].text,"Goodbye.");}
}
