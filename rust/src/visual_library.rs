//! Deterministic procedural visual library for scenes that benefit from custom diagrams or illustrations.
use serde::{Deserialize,Serialize};
use sha2::{Digest,Sha256};

#[derive(Clone,Debug,Serialize,Deserialize)]
pub struct VisualSpec{pub query:String,pub prompt:String,pub style:String,pub width:u32,pub height:u32,pub seed:u64}
fn words(s:&str)->Vec<String>{s.to_lowercase().split(|c:char|!c.is_alphanumeric()).filter(|v|!v.is_empty()).map(str::to_owned).collect()}
pub fn visual_type(query:&str,prompt:&str)-> &'static str{
 let t=format!("{} {}",query.to_lowercase(),prompt.to_lowercase());
 if ["diagram","flowchart","how it works","how does","how the","mechanism","process","step by step","steps of","cause and effect","timeline","water cycle","cross section","cross-section","floor plan","map of","map route","orbit","food chain","life cycle","network","system architecture","anatomy","structure of","inside the engine","explained"].iter().any(|w|t.contains(w)){"diagram"}
 else if ["person","character","scientist","detective","explorer","human","face","body","animal"].iter().any(|w|t.contains(w)){"character"}
 else if ["symbol","logo","icon","object","artifact","map","planet","brain","heart","cell"].iter().any(|w|t.contains(w)){"symbol"}
 else{"illustration"}
}
pub fn character_kind(text:&str)-> &'static str{
 let w=words(text);if w.iter().any(|x|["detective","investigator","sleuth"].contains(&x.as_str())){"detective"}
 else if w.iter().any(|x|["scientist","researcher","laboratory"].contains(&x.as_str())){"scientist"}
 else if w.iter().any(|x|["explorer","astronaut","adventurer"].contains(&x.as_str())){"explorer"}
 else if w.iter().any(|x|["ghost","monster","creature","shadow","haunted"].contains(&x.as_str())){"mystery"}
 else if w.iter().any(|x|["hooded","anonymous","narrator","storyteller"].contains(&x.as_str())){"hooded_narrator"}
 else{"narrator"}
}
fn subject_kind(text:&str)->&'static str{
 let w=words(text);
 let map:[(&[&str],&str);18]=[
  (&["wardrobe","closet","cupboard"],"wardrobe"),(&["door","entrance","gate"],"door"),(&["bedroom","bed"],"bedroom"),
  (&["ghost","shadow","monster","creature"],"ghost"),(&["person","people","boy","girl","man","woman","stranger","detective"],"person"),
  (&["planet","moon","mars","earth","jupiter","saturn"],"planet"),(&["clock","time","hour"],"clock"),(&["eye","watching","vision"],"eye"),
  (&["engine","machine","gear","mechanism"],"gear"),(&["heart","heartbeat","cardiac"],"heart"),(&["brain","neuron","memory"],"brain"),
  (&["fire","flame","burning"],"fire"),(&["water","ocean","sea","wave"],"ocean"),(&["forest","tree","woodland"],"forest"),
  (&["house","home","building","city"],"city"),(&["car","vehicle","automobile"],"car"),(&["phone","message","text"],"phone"),
  (&["key","lock"],"key")
 ];
 for (terms,kind) in map{if w.iter().any(|x|terms.contains(&x.as_str())){return kind;}}
 "eye"
}
fn diagram_kind(text:&str)->(&'static str,[&'static str;3]){
 let t=text.to_lowercase();
 if ["orbit","planet","solar system","moon"].iter().any(|x|t.contains(x)){("ORBITAL SYSTEM",["STAR","ORBIT","PLANET"])}
 else if ["brain","neuron","memory","nervous system"].iter().any(|x|t.contains(x)){("SIGNAL PATHWAY",["SIGNAL IN","PROCESSING","RESPONSE"])}
 else if ["engine","machine","mechanism","gear","how it works"].iter().any(|x|t.contains(x)){("HOW IT WORKS",["INPUT","MECHANISM","OUTPUT"])}
 else if ["water cycle","life cycle","cycle of","cycle"].iter().any(|x|t.contains(x)){("REPEATING CYCLE",["START","TRANSFORM","RETURN"])}
 else if ["food chain","ecosystem"].iter().any(|x|t.contains(x)){("FOOD CHAIN",["ENERGY SOURCE","CONSUMER","PREDATOR"])}
 else if ["timeline","history","evolution"].iter().any(|x|t.contains(x)){("TIMELINE",["ORIGIN","CHANGE","OUTCOME"])}
 else if ["floor plan","room layout","house layout","map","route"].iter().any(|x|t.contains(x)){("SPACE & ROUTE",["START","LANDMARK","DESTINATION"])}
 else if ["network","system architecture","internet"].iter().any(|x|t.contains(x)){("CONNECTED NETWORK",["NODE A","NODE B","NODE C"])}
 else if ["anatomy","cross section","structure of","cell"].iter().any(|x|t.contains(x)){("STRUCTURE",["OUTER LAYER","INNER PART","CORE"])}
 else{("CAUSE & EFFECT",["CAUSE","PROCESS","EFFECT"])}
}
fn esc(s:&str)->String{s.replace('&',"&amp;").replace('<',"&lt;").replace('>',"&gt;").replace('"',"&quot;").replace('\'',"&apos;")}
fn palette(seed:u64)->(&'static str,&'static str,&'static str){let p=[("#101827","#65d6ce","#f4b860"),("#17142b","#b6a0ff","#ff8c9b"),("#0e2230","#80c7ff","#a8e6a1"),("#241b18","#ffb36b","#f4e7ce")];p[(seed as usize)%p.len()]}
pub fn make_visual(spec:&VisualSpec)->String{
 let w=spec.width.clamp(128,4096);let h=spec.height.clamp(128,4096);
 let mut hash=Sha256::new();hash.update(spec.query.as_bytes());hash.update(spec.prompt.as_bytes());hash.update(spec.seed.to_be_bytes());let digest=hash.finalize();
 let seed=u64::from_be_bytes(digest[..8].try_into().unwrap_or([0;8]));let (bg,accent,secondary)=palette(seed);
 let title=esc(&spec.query.chars().take(90).collect::<String>());
 let kind=visual_type(&spec.query,&spec.prompt);
 let center_x=w as f64*0.5;let center_y=h as f64*0.46;let radius=(w.min(h) as f64*0.19).max(24.0);
 let art=match kind{
  "diagram"=>format!(r#"<g stroke="{accent}" stroke-width="5" fill="none" stroke-linecap="round"><rect x="{:.1}" y="{:.1}" width="{:.1}" height="{:.1}" rx="22"/><rect x="{:.1}" y="{:.1}" width="{:.1}" height="{:.1}" rx="22"/><path d="M {:.1} {:.1} H {:.1} M {:.1} {:.1} l -14 -12 m 14 12 l -14 12"/></g>"#,center_x-radius*1.9,center_y-radius*1.35,radius*1.25,radius*0.85,center_x+radius*0.65,center_y-radius*1.35,radius*1.25,radius*0.85,center_x-radius*0.65,center_y,center_x+radius*0.65,center_x+radius*0.65,center_y),
  "character"=>format!(r#"<g fill="{accent}" stroke="{secondary}" stroke-width="8"><circle cx="{center_x}" cy="{:.1}" r="{:.1}"/><path d="M {:.1} {:.1} Q {:.1} {:.1} {:.1} {:.1} L {:.1} {:.1} Q {:.1} {:.1} {:.1} {:.1} Z"/></g><path d="M {:.1} {:.1} Q {:.1} {:.1} {:.1} {:.1}" stroke="{bg}" stroke-width="8" fill="none"/>"#,center_y-radius*0.65,radius*0.55,center_x-radius*0.85,center_y+radius*1.5,center_x-radius*0.75,center_y+radius*0.15,center_x,center_y+radius*0.05,center_x+radius*0.75,center_y+radius*0.15,center_x+radius*0.85,center_y+radius*1.5,center_x-radius*0.3,center_y-radius*0.65,center_x-radius*0.12,center_y-radius*0.6,center_x+radius*0.3,center_y-radius*0.65),
  "symbol"=>format!(r#"<g fill="none" stroke="{accent}" stroke-width="12"><circle cx="{center_x}" cy="{center_y}" r="{radius}"/><path d="M {:.1} {:.1} L {:.1} {:.1} L {:.1} {:.1} Z" fill="{secondary}" stroke="none"/><circle cx="{center_x}" cy="{center_y}" r="{:.1}" stroke="{secondary}"/></g>"#,center_x-radius*0.55,center_y+radius*0.2,center_x+radius*0.55,center_y+radius*0.2,center_x,center_y-radius*0.65,radius*0.32),
  _=>format!(r#"<g fill="none" stroke="{accent}" stroke-width="10"><path d="M {:.1} {:.1} C {:.1} {:.1} {:.1} {:.1} {:.1} {:.1}" /><circle cx="{center_x}" cy="{center_y}" r="{radius}"/><path d="M {:.1} {:.1} L {:.1} {:.1}" stroke="{secondary}" stroke-width="16"/></g>"#,center_x-radius*1.5,center_y+radius,center_x-radius*0.5,center_y-radius*1.8,center_x+radius*0.5,center_y+radius*1.8,center_x+radius*1.5,center_y+radius,center_x-radius*0.7,center_y-radius*0.9,center_x+radius*0.7,center_y+radius*0.9)
 };
 format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}" viewBox="0 0 {w} {h}"><defs><radialGradient id="g"><stop stop-color="{accent}" stop-opacity=".22"/><stop offset="1" stop-color="{bg}"/></radialGradient></defs><rect width="100%" height="100%" fill="{bg}"/><rect width="100%" height="100%" fill="url(#g)"/>{art}<text x="50%" y="88%" fill="#ffffff" font-family="sans-serif" font-size="{}" text-anchor="middle" opacity=".92">{title}</text></svg>"#,(w.min(h) as f64*0.045).clamp(18.0,64.0) as u32)
}
#[cfg(test)]mod tests{use super::*;#[test]fn picks_diagrams_for_mechanisms(){assert_eq!(visual_type("gravity mechanism",""),"diagram");}#[test]fn svg_escapes_user_text(){let s=make_visual(&VisualSpec{query:"A < B".into(),prompt:String::new(),style:String::new(),width:512,height:512,seed:1});assert!(s.contains("A &lt; B"));}}
