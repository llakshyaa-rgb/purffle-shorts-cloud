//! Deterministic, context-aware effects library. 30 families × 4 strengths = 120 presets.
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
struct StableRng(u64);
impl StableRng{
 fn next(&mut self)->u64{let mut x=self.0;x^=x<<13;x^=x>>7;x^=x<<17;self.0=x.max(1);self.0}
 fn unit(&mut self)->f64{(self.next()>>11) as f64/(1u64<<53) as f64}
 fn index(&mut self,n:usize)->usize{if n==0{0}else{(self.unit()*n as f64) as usize % n}}
}
/// Deterministic, topic-aware, sparse effect selection equivalent to Python's
/// choose_effects: most shots remain clean and adjacent looks do not repeat.
pub fn choose_effects(script:&crate::story::ScriptDocument,shots:&[crate::timing::SceneTiming])->Vec<Effect>{
 use sha2::{Digest,Sha256};
 let seed=Sha256::digest(format!("{}|{}",script.topic,script.title).as_bytes());
 let state=u64::from_be_bytes(seed[..8].try_into().unwrap_or([1;8])).max(1);
 let mut rng=StableRng(state);let mut previous=String::new();let mut recent=Vec::<String>::new();
 let mut selected=Vec::with_capacity(shots.len());
 for shot in shots{
  let scene=script.scenes.get(shot.index);
  let words=scene.map(|s|format!("{} {}",s.narration,s.search_query).to_lowercase()).unwrap_or_default();
  let heightened=["comedy","gaming","fantasy","story","mystery"].contains(&script.style.to_ascii_lowercase().as_str());
  let chance=if shot.index==0{if heightened{0.30}else{0.20}}else if heightened{0.24}else{0.14};
  if rng.unit()>chance{
   selected.push(Effect{id:"clean".into(),name:"Clean shot".into(),category:"clean".into(),filter:String::new(),strength:1.0});continue;
  }
  let mut preferred=Vec::<&str>::new();
  if ["night","dark","ghost","mystery","secret","shadow","fear"].iter().any(|w|words.contains(w)){preferred.extend(["mystery","noir","cinema","twilight"]);}
  if ["sun","desert","gold","summer","warm","fire"].iter().any(|w|words.contains(w)){preferred.extend(["warm","sunset","amber","earth"]);}
  if ["space","ice","ocean","underwater","winter","arctic"].iter().any(|w|words.contains(w)){preferred.extend(["arctic","ice","cool","teal"]);}
  if ["comedy","gaming"].contains(&script.style.to_ascii_lowercase().as_str()){preferred.extend(["comic","vivid","punch","neon"]);}
  if ["fantasy","story","adventure"].contains(&script.style.to_ascii_lowercase().as_str()){preferred.extend(["cinema","dream","dramatic","deep"]);}
  let mut categories=Vec::<&str>::new();
  for id in preferred.into_iter().chain(FAMILIES.iter().map(|f|f.0)){
   if !categories.contains(&id)&&!recent.iter().any(|v|v.as_str()==id)&&previous.as_str()!=id{categories.push(id);}
  }
  if categories.is_empty(){categories=FAMILIES.iter().map(|f|f.0).collect();}
  let category=categories[rng.index(categories.len())];
  let family=FAMILIES.iter().find(|f|f.0==category).unwrap_or(&FAMILIES[0]);
  let roll=rng.unit();let strength=if roll<0.58{STRENGTHS[0]}else if roll<0.88{STRENGTHS[1]}else if roll<0.98{STRENGTHS[2]}else{STRENGTHS[3]};
  selected.push(Effect{id:format!("{}_{}",family.0,strength.0),name:format!("{} · {}",family.1,capitalize(strength.0)),category:family.0.into(),filter:family.2.into(),strength:strength.1});
  previous=category.to_owned();recent.push(category.to_owned());if recent.len()>2{recent.remove(0);}
 }
  selected
}

/// Python's choose_effects zips shot timings with available media; preserve that
/// bounded plan length when the caller knows how many media entries were selected.
pub fn choose_effects_with_media(script:&crate::story::ScriptDocument,shots:&[crate::timing::SceneTiming],media_count:usize)->Vec<Effect>{
 let mut selected=choose_effects(script,shots);
 selected.truncate(media_count.min(shots.len()));
 selected
}

#[cfg(test)]mod tests{use super::*;#[test]fn all_presets_available(){assert_eq!(library().len(),120);}#[test]fn clean_effect_is_empty(){let e=Effect{id:"clean".into(),name:"Clean".into(),category:"clean".into(),filter:String::new(),strength:1.0};assert!(scaled_filter(&e).is_empty());}
#[test]fn effect_selection_is_stable_and_sparse(){let script=crate::story::ScriptDocument{title:"Test".into(),topic:"space ocean".into(),style:"hybrid".into(),scenes:vec![crate::story::Scene{narration:"The ocean is dark".into(),search_query:"deep sea".into(),..Default::default()}],..Default::default()};let shots=vec![crate::timing::SceneTiming{index:0,start:0.0,end:5.0,part:0};30];let a=choose_effects(&script,&shots);let b=choose_effects(&script,&shots);assert_eq!(a.iter().map(|e|&e.id).collect::<Vec<_>>(),b.iter().map(|e|&e.id).collect::<Vec<_>>());assert!(a.iter().all(|e|e.filter.is_empty()==(e.id=="clean")));}
}
