//! Deterministic, context-aware effects library. 29 families × 4 strengths = 116 presets.
use serde::Serialize;
#[derive(Clone,Debug,Serialize)]
pub struct Effect {pub id:String,pub name:String,pub category:String,pub filter:String,pub strength:f32}
const FAMILIES:&[(&str,&str,&str)]=&[
("cinema","Cinematic","eq=contrast=1.10:saturation=0.92:gamma=0.98,vignette=PI/5"),
("vivid","Vivid","eq=contrast=1.08:saturation=1.28"),("warm","Golden hour","colorbalance=rs=0.07:gs=0.025:bs=-0.055,eq=saturation=1.08"),
("cool","Cool steel","colorbalance=rs=-0.045:gs=0.015:bs=0.075,eq=saturation=1.08"),("teal","Teal contrast","colorbalance=rs=-0.035:gs=0.025:bs=0.075:rh=0.035:bh=-0.025,eq=contrast=1.08"),
("mono","Monochrome","hue=s=0,eq=contrast=1.14"),("noir","Noir","hue=s=0,eq=contrast=1.28:brightness=-0.015,vignette=PI/4"),
("bleach","Bleach bypass","hue=s=0.48,eq=contrast=1.20:brightness=0.015"),("soft","Soft focus","gblur=sigma=0.45,eq=contrast=1.04"),
("crisp","Crisp detail","unsharp=5:5:0.75:5:5:0.0,eq=contrast=1.04"),("grain","Film grain","noise=alls=7:allf=t+u"),
("vhs","Retro tape","noise=alls=10:allf=t,eq=saturation=0.82:contrast=1.08"),("dream","Dream glow","gblur=sigma=0.35,eq=brightness=0.018:saturation=1.12"),
("punch","Impact punch","eq=contrast=1.20:saturation=1.16:brightness=0.012"),("faded","Faded film","eq=contrast=0.92:saturation=0.82:brightness=0.025"),
("sunset","Sunset","colorbalance=rs=0.09:gs=0.015:bs=-0.08,eq=saturation=1.16"),("arctic","Arctic","colorbalance=rs=-0.075:gs=0.005:bs=0.095,eq=saturation=1.12"),
("mystery","Shadow detail","eq=contrast=1.16:brightness=-0.025:saturation=0.88,vignette=PI/5"),("comic","Comic pop","eq=contrast=1.24:saturation=1.30,unsharp=5:5:0.65"),
("pastel","Pastel","eq=contrast=0.94:saturation=0.82:brightness=0.035"),("neon","Neon","eq=contrast=1.18:saturation=1.42,hue=h=4"),
("earth","Earth tones","colorbalance=rs=0.035:gs=0.025:bs=-0.035,eq=saturation=0.94"),("silver","Silver screen","hue=s=0.22,eq=contrast=1.16"),
("bright","Bright clarity","eq=brightness=0.035:contrast=1.06:saturation=1.05"),("deep","Deep color","eq=contrast=1.14:saturation=1.12:gamma=0.94"),
("twilight","Twilight","colorbalance=rs=0.015:gs=-0.025:bs=0.065,eq=contrast=1.08"),("amber","Amber glow","colorbalance=rs=0.085:gs=0.025:bs=-0.065"),
("ice","Ice blue","colorbalance=rs=-0.055:gs=0.01:bs=0.085"),("dramatic","Dramatic","eq=contrast=1.22:saturation=0.90,vignette=PI/6"),
("natural","Natural lift","eq=contrast=1.035:saturation=1.06:gamma=1.015")];
const STRENGTHS:&[(&str,f32)]=&[("subtle",0.72),("light",0.86),("balanced",1.0),("bold",1.12)];
pub fn library()->Vec<Effect>{FAMILIES.iter().flat_map(|(id,label,filter)|STRENGTHS.iter().map(move |(strength,value)|Effect{id:format!("{id}_{strength}"),name:format!("{label} · {}",capitalize(strength)),category:(*id).into(),filter:(*filter).into(),strength:*value})).collect()}
fn capitalize(s:&str)->String{let mut c=s.chars();c.next().map(|x|x.to_uppercase().to_string()+c.as_str()).unwrap_or_default()}
pub fn scaled_filter(effect:&Effect)->String{
 if effect.filter.trim().is_empty(){return String::new();}
 let contrast=0.90+0.10*effect.strength;let saturation=0.85+0.15*effect.strength;
 format!("{},eq=contrast={contrast:.3}:saturation={saturation:.3}",effect.filter.trim().trim_matches(','))
}
#[cfg(test)]mod tests{use super::*;#[test]fn all_presets_available(){assert_eq!(library().len(),116);}#[test]fn clean_effect_is_empty(){let e=Effect{id:"clean".into(),name:"Clean".into(),category:"clean".into(),filter:String::new(),strength:1.0};assert!(scaled_filter(&e).is_empty());}}
