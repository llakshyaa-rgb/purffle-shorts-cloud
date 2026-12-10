//! Tiny procedural sound-design track. No downloaded samples, codecs or external packages.
use anyhow::Result;
use std::{f64::consts::PI,path::Path};
use tokio::fs;

const RATE:u32=48000;
fn clamp(v:f64)->f64{v.clamp(-0.95,0.95)}
fn sample(kind:&str,t:f64,phase:&mut f64,noise:&mut u64)->f64{
 let n=|seed:&mut u64|{*seed^=*seed<<13;*seed^=*seed>>7;*seed^=*seed<<17;((*seed>>11) as f64/(1u64<<53) as f64)*2.0-1.0};
 match kind{
  "hit"=>{let f=145.0* (-t*3.8).exp()+42.0;*phase+=2.0*PI*f/RATE as f64;clamp(0.42*phase.sin()*(-t*4.2).exp()+0.08*n(noise)*(-t*42.0).exp())}
  "pop"=>{let f=360.0+1050.0*(-t/0.012).exp();*phase+=2.0*PI*f/RATE as f64;clamp(0.22*phase.sin()*(-t/0.022).exp()+0.035*n(noise)*(-t/0.0015).exp())}
  "click"=>clamp(0.12*n(noise)*(-t/0.006).exp()),
  "sparkle"=>{*phase+=2.0*PI*1450.0/RATE as f64;clamp(0.12*phase.sin()*(-t*7.0).exp())}
  _=>{let p=(t/0.48).clamp(0.0,1.0);let fc=320.0+2300.0*(p*p);*phase+=2.0*PI*fc/RATE as f64;let env=if p<0.46{(PI*0.5*p/0.46).sin().powi(2)}else{(-4.5*(p-0.46)/0.54).exp()};clamp(0.12*n(noise)*env+0.05*phase.sin()*env)}
 }
}
fn event(kind:&str,peak:f64)->(f64,f64){match kind{"hit"=>(peak-0.006,0.65),"pop"=>(peak-0.004,0.09),"click"=>(peak,0.055),"sparkle"=>(peak-0.04,0.42),_=>(peak-0.22,0.5)}}
pub async fn build(scene_starts:&[f64],total:f64,dest:&Path,enabled:bool,volume:f64)->Result<Option<String>>{
 if !enabled||volume<=0.0||total<=0.0{return Ok(None);}
 let count=(total*RATE as f64).ceil() as usize;let mut pcm=vec![0i16;count];
 let mut events=Vec::<(f64,&str)>::new();events.push((0.05,"hit"));
 let palette=["whoosh","click","sparkle","pop"];
 let mut last=-10.0;
 for (i,t) in scene_starts.iter().copied().enumerate(){
  if t-last<1.2{continue;}let kind=palette[i%palette.len()];events.push((t,kind));last=t;
 }
 for (peak,kind) in events{
  let (start,duration)=event(kind,peak);let offset=(start*RATE as f64).round() as isize;
  let samples=(duration*RATE as f64).round() as usize;let mut phase=0.0;let mut seed=(peak.to_bits()^((kind.len() as u64)<<24)^0x9e3779b97f4a7c15).max(1);
  for i in 0..samples{
   let index=offset+i as isize;if index<0||index as usize>=count{continue;}
   let value=sample(kind,i as f64/RATE as f64,&mut phase,&mut seed)*volume.clamp(0.0,2.0);
   let mixed=pcm[index as usize] as f64+value*32767.0;pcm[index as usize]=mixed.round().clamp(-32767.0,32767.0) as i16;
  }
 }
 let mut bytes=Vec::with_capacity(44+pcm.len()*2);bytes.extend_from_slice(b"RIFF");bytes.extend_from_slice(&((36+pcm.len()*2) as u32).to_le_bytes());bytes.extend_from_slice(b"WAVEfmt ");bytes.extend_from_slice(&16u32.to_le_bytes());bytes.extend_from_slice(&1u16.to_le_bytes());bytes.extend_from_slice(&1u16.to_le_bytes());bytes.extend_from_slice(&RATE.to_le_bytes());bytes.extend_from_slice(&(RATE*2).to_le_bytes());bytes.extend_from_slice(&2u16.to_le_bytes());bytes.extend_from_slice(&16u16.to_le_bytes());bytes.extend_from_slice(b"data");bytes.extend_from_slice(&((pcm.len()*2) as u32).to_le_bytes());for v in pcm{bytes.extend_from_slice(&v.to_le_bytes());}
 if let Some(parent)=dest.parent(){fs::create_dir_all(parent).await?;}fs::write(dest,bytes).await?;Ok(Some(dest.display().to_string()))
}
#[cfg(test)]mod tests{use super::*;#[test]fn generated_sound_is_bounded(){let mut p=0.0;let mut n=7;for t in 0..1000{let x=sample("whoosh",t as f64/RATE as f64,&mut p,&mut n);assert!(x.is_finite()&&x.abs()<=0.95);}}}
