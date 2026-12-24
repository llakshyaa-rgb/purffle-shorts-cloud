//! Procedural sound design matching Python's complete sound palette and event timing.
use anyhow::Result;
use std::{f64::consts::PI,path::Path};
use tokio::fs;
const RATE:u32=48000;
const PEAK:f64=0.5;
fn noise(seed:&mut u64)->f64{*seed^=*seed<<13;*seed^=*seed>>7;*seed^=*seed<<17;((*seed>>11) as f64/(1u64<<53) as f64)*2.0-1.0}
fn normalize(samples:&mut [f64],peak:f64){let max=samples.iter().fold(0.0_f64,|m,v|m.max(v.abs()));if max>0.0{for v in samples{*v=*v*peak/max;}}}
fn synth(kind:&str,seconds:f64,seed:&mut u64)->Vec<f64>{
 let n=(seconds*RATE as f64).max(1.0) as usize;let mut out=Vec::with_capacity(n);let mut phase=0.0;let(mut low,mut band)=(0.0,0.0);
 let whoosh_lo=280.0+noise(seed).abs()*140.0;let whoosh_top=2200.0+noise(seed).abs()*1000.0;
 let pop_f0=1250.0+noise(seed).abs()*250.0;let pop_f1=330.0+noise(seed).abs()*90.0;
 let hit_f0=140.0+noise(seed).abs()*30.0;let hit_f1=55.0+noise(seed).abs()*10.0;
 for i in 0..n{let t=i as f64/RATE as f64;let p=i as f64/n as f64;let value=match kind{
  "whoosh"=>{let attack=0.22/seconds;let sweep=if p<attack{p/attack}else{1.0-(p-attack)/(1.0-attack)*0.85};let fc=whoosh_lo+(whoosh_top-whoosh_lo)*sweep*sweep;let f=2.0*(PI*fc/RATE as f64).sin();low+=f*band;let high=noise(seed)-low-0.55*band;band+=f*high;let env=if p<attack{(PI*0.5*p/attack).sin().powi(2)}else{(-4.5*(p-attack)/(1.0-attack)).exp()};band*env},
  "pop"=>{let fc=pop_f1+(pop_f0-pop_f1)*(-t/0.012).exp();phase+=2.0*PI*fc/RATE as f64;phase.sin()*(-t/0.022).exp()+noise(seed)*0.3*(-t/0.0015).exp()},
  "hit"=>{let fc=hit_f1+(hit_f0-hit_f1)*(-t/0.06).exp();phase+=2.0*PI*fc/RATE as f64;let a=1.0-(-2.0*PI*900.0/RATE as f64).exp();low+=a*(noise(seed)-low);phase.sin()*(-t/0.22).exp()+low*1.8*(-t/0.035).exp()},
  "click"=>noise(seed)*(-t/0.006).exp(),
  "sparkle"=>[(1320.0,7.0),(1760.0,9.0),(2217.0,11.0)].iter().map(|(f,d)|(2.0*PI*f*t).sin()*(-t*d).exp()).sum::<f64>()*(0.65+0.35*(PI*(t/seconds).min(1.0)).sin()),
  "boing"=>{phase+=2.0*PI*(180.0+520.0*(-t*8.0).exp()*(t*18.0).sin().abs())/RATE as f64;phase.sin()*(-t*5.0).exp()},
  "bass_drop"=>{phase+=2.0*PI*(190.0*(-t*3.0).exp()+38.0)/RATE as f64;phase.sin()*(-t*3.2).exp()},
  "glitch"=>{let gate=if ((t*38.0) as usize)%3==0{0.12}else{1.0};let carrier=(2.0*PI*(180.0+1250.0*(((t*23.0) as usize%7) as f64/7.0))*t).sin();(carrier*0.65+noise(seed)*0.35)*gate*(-t*2.0).exp()},
  "riser"=>{let fc=250.0+3600.0*p*p;let f=2.0*(PI*fc.min(RATE as f64*0.20)/RATE as f64).sin();low+=f*band;let high=noise(seed)-low-0.45*band;band+=f*high;band*p*p},
  "record_scratch"=>{phase+=2.0*PI*(160.0+900.0*(0.5+0.5*(p*PI*5.0).sin()))/RATE as f64;(phase.sin()*0.7+noise(seed)*0.3)*(1.0-p).powf(1.4)},
  _=>0.0
 };out.push(value);}
 let peak=match kind{"pop"=>PEAK*0.8,"click"=>PEAK*0.55,"sparkle"=>PEAK*0.48,"boing"=>PEAK*0.62,"glitch"|"record_scratch"=>PEAK*0.55,"riser"=>PEAK*0.42,_=>PEAK};normalize(&mut out,peak);out
}
fn attack(kind:&str)->f64{match kind{"whoosh"=>0.22,"pop"=>0.004,"hit"=>0.006,"click"=>0.0,"sparkle"|"boing"|"record_scratch"=>0.04,"bass_drop"=>0.01,"glitch"=>0.02,"riser"=>0.85,_=>0.0}}
pub fn events_for(scene_starts:&[f64],message_starts:&[f64],hook:bool,min_gap:f64)->Vec<(f64,String)>{
 let mut events=Vec::new();if hook{events.push((0.05,"hit".into()));}
 if !message_starts.is_empty(){events.extend(message_starts.iter().filter(|t|t.is_finite()&&**t>=0.0).map(|t|(*t,"pop".into())));return events;}
 let palette=["whoosh","click","sparkle","bass_drop","glitch","boing","record_scratch","riser"];
 let seed=scene_starts.iter().map(|t|(*t*1000.0) as u64).fold(scene_starts.len() as u64*7919,|a,b|a.wrapping_add(b));
 let mut rng=seed.max(1);let mut last=if hook{0.05}else{-9.0};
 for (i,t) in scene_starts.iter().copied().enumerate(){if !t.is_finite()||t-last<min_gap{continue;}let pick=(i+(noise(&mut rng).abs()*palette.len() as f64) as usize)%palette.len();events.push((t,palette[pick].into()));last=t;}
 events
}
pub async fn track(events:&[(f64,String)],total:f64,dest:&Path,volume:f64,seed:u64)->Result<Option<String>>{
 if total<=0.0||volume<=0.0{return Ok(None);}let events=events.iter().filter(|(t,k)|*t>=0.0&&*t<total&&matches!(k.as_str(),"whoosh"|"pop"|"hit"|"click"|"sparkle"|"boing"|"bass_drop"|"glitch"|"riser"|"record_scratch")).collect::<Vec<_>>();if events.is_empty(){return Ok(None);}
 // Python allocates int(total * RATE) samples (floor), not a rounded-up tail sample.
 let count=(total*RATE as f64).floor() as usize;let mut pcm=vec![0i16;count];let mut rng=seed.max(1);
 for (time,kind) in events{let mut local=rng^time.to_bits()^(kind.len() as u64);let seconds=match kind.as_str(){"whoosh"=>0.5,"pop"=>0.09,"hit"=>0.65,"click"=>0.055,"sparkle"=>0.42,"boing"=>0.38,"bass_drop"=>0.72,"glitch"=>0.24,"riser"=>0.9,"record_scratch"=>0.32,_=>0.2};let samples=synth(kind,seconds,&mut local);// Python's int() truncates toward zero when converting the event offset to samples.
  let start=((*time-attack(kind))*RATE as f64) as isize;
  for (i,value) in samples.iter().enumerate(){let index=start+i as isize;if index<0||index as usize>=count{continue;}// Python converts each effect contribution to int before adding it to the PCM array.
   let contribution=(value*32767.0*volume) as i32;
   let mixed=pcm[index as usize] as i32+contribution;
   pcm[index as usize]=mixed.clamp(-32767,32767) as i16;}
  rng^=rng<<13;rng^=rng>>7;rng^=rng<<17;
 }
 let mut bytes=Vec::with_capacity(44+pcm.len()*2);bytes.extend_from_slice(b"RIFF");bytes.extend_from_slice(&((36+pcm.len()*2) as u32).to_le_bytes());bytes.extend_from_slice(b"WAVEfmt ");bytes.extend_from_slice(&16u32.to_le_bytes());bytes.extend_from_slice(&1u16.to_le_bytes());bytes.extend_from_slice(&1u16.to_le_bytes());bytes.extend_from_slice(&RATE.to_le_bytes());bytes.extend_from_slice(&(RATE*2).to_le_bytes());bytes.extend_from_slice(&2u16.to_le_bytes());bytes.extend_from_slice(&16u16.to_le_bytes());bytes.extend_from_slice(b"data");bytes.extend_from_slice(&((pcm.len()*2) as u32).to_le_bytes());for v in pcm{bytes.extend_from_slice(&v.to_le_bytes());}
 if let Some(parent)=dest.parent(){fs::create_dir_all(parent).await?;}fs::write(dest,bytes).await?;Ok(Some(dest.display().to_string()))
}
pub async fn build_with_director(scene_starts:&[f64],sounds:&[String],total:f64,dest:&Path,enabled:bool,volume:f64,chat_timeline:bool)->Result<Option<String>>{
 if !enabled{return Ok(None);}
 if chat_timeline{return build(scene_starts,total,dest,enabled,volume,true).await;}
 let mut events=Vec::new();let mut last=-10.0f64;
 for (time,kind) in scene_starts.iter().copied().zip(sounds.iter()){
  if !time.is_finite()||time-last<1.4||!matches!(kind.as_str(),"hit"|"pop"|"whoosh"){continue;}
  events.push((time,kind.clone()));last=time;
 }
 if events.is_empty(){return build(scene_starts,total,dest,enabled,volume,false).await;}
 track(&events,total,dest,volume,scene_starts.len() as u64+29).await
}
pub async fn build(scene_starts:&[f64],total:f64,dest:&Path,enabled:bool,volume:f64,chat_timeline:bool)->Result<Option<String>>{
 if !enabled{return Ok(None);}
 // Chat scenes are individual message beats: land a pop on every message instead of
 // stacking scene-transition whooshes over the conversation.
 let messages=if chat_timeline{scene_starts}else{&[]};
 let events=events_for(scene_starts,messages,true,1.2);
 track(&events,total,dest,volume,scene_starts.len() as u64+17).await
}
#[cfg(test)]mod tests{use super::*;#[test]fn sound_palette_is_complete(){for kind in ["whoosh","pop","hit","click","sparkle","boing","bass_drop","glitch","riser","record_scratch"]{let mut seed=7;let samples=synth(kind,0.1,&mut seed);assert!(!samples.is_empty());assert!(samples.iter().all(|v|v.is_finite()&&v.abs()<=PEAK+1e-9));}}#[test]fn event_planner_respects_gap_and_message_mode(){let scene=events_for(&[0.0,0.2,1.4,3.0],&[],true,1.2);assert_eq!(scene.len(),3);let chat=events_for(&[0.0,1.0],&[0.3,0.8],true,1.2);assert_eq!(chat.len(),3);assert_eq!(chat[1].1,"pop");}}
