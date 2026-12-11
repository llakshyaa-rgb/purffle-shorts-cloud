//! Deterministic procedural visual library for scenes that benefit from custom diagrams or illustrations.
use serde::{Deserialize,Serialize};
use sha2::{Digest,Sha256};

#[derive(Clone,Debug,Serialize,Deserialize)]
pub struct VisualSpec{pub query:String,pub prompt:String,pub style:String,#[serde(default)]pub mode:String,#[serde(default)]pub style_key:String,#[serde(default)]pub variation:u32,pub width:u32,pub height:u32,pub seed:u64}
fn words(s:&str)->Vec<String>{s.to_lowercase().split(|c:char|!c.is_alphanumeric()).filter(|v|!v.is_empty()).map(str::to_owned).collect()}
pub fn visual_type(query:&str,prompt:&str)-> &'static str{
 let t=format!("{} {}",query,prompt).to_lowercase().replace('_'," ");
 let diagram=["diagram","flowchart","how it works","how does","how the","mechanism","process","step by step","steps of","cause and effect","timeline","water cycle","cross section","cross-section","floor plan","map of","map route","orbit","food chain","life cycle","network","system architecture","anatomy","structure of","inside the engine","explained"].iter().any(|p|t.contains(p));
 let horror=["horror","haunted","ghost","shadow","dark","night","creepy","scary","door","wardrobe","basement","monster","mystery","secret","whisper","knock","boy","girl","room","discovered","behind","missing","vanished","disappear","stranger","haunting","eerie","attic","corridor"].iter().any(|w|words(&t).iter().any(|v|v==w));
 let explicit=["diagram","flowchart","how it works","step by step","cause and effect","anatomy","timeline"].iter().any(|p|t.contains(p));
 if diagram && !(horror && !explicit){"diagram"}else{"illustration"}
}
pub fn character_kind(text:&str)-> &'static str{
 let w=words(text);
 if w.iter().any(|x|["detective","investigator","sleuth"].contains(&x.as_str())){"detective"}
 else if w.iter().any(|x|["scientist","researcher","laboratory"].contains(&x.as_str())){"scientist"}
 else if w.iter().any(|x|["explorer","astronaut","adventurer"].contains(&x.as_str())){"explorer"}
 else if w.iter().any(|x|["ghost","creature","monster","shadow","mystery","mysterious"].contains(&x.as_str())){"mysterious_figure"}
 else if w.iter().any(|x|["narrator","hooded","mascot","host","purffle"].contains(&x.as_str())){"hooded_narrator"}
 else if w.iter().any(|x|["boy","girl","person","character","witness","stranger"].contains(&x.as_str())){"human_silhouette"}
 else{"symbolic_mascot"}
}
fn subject_kind(text:&str)->&'static str{
 let w=words(text);
 let map:[(&[&str],&str);57]=[
  (&["wardrobe","closet","cupboard"],"wardrobe"),(&["door"],"door"),(&["room"],"room"),(&["bedroom","bed"],"bedroom"),
  (&["boy","girl","person","man","woman"],"person"),(&["ghost","shadow","monster","creature"],"ghost"),
  (&["house"],"house"),(&["phone","message"],"phone"),(&["clock","time"],"clock"),(&["eye","watching"],"eye"),
  (&["letter","list","document"],"letter"),(&["key","lock"],"key"),(&["window"],"window"),(&["mirror"],"mirror"),
  (&["stairs","staircase"],"stairs"),(&["forest","tree"],"forest"),(&["mountain"],"mountain"),(&["ocean","sea","water"],"ocean"),
  (&["planet","moon","mars","earth","space"],"planet"),(&["brain"],"brain"),(&["heart"],"heart"),(&["fire","flame"],"fire"),
  (&["car"],"car"),(&["engine","machine","gear"],"gear"),(&["skull"],"skull"),(&["city","building","street"],"city"),
  (&["laboratory","lab","science"],"lab"),(&["microscope"],"microscope"),(&["atom"],"atom"),(&["electricity","circuit"],"circuit"),
  (&["computer"],"computer"),(&["robot"],"robot"),(&["airplane","plane"],"airplane"),(&["train","railway"],"train"),
  (&["bridge"],"bridge"),(&["cave","tunnel"],"cave"),(&["storm","lightning","rain","cloud"],"storm"),
  (&["dog","cat","bird","wolf","fish","snake","dinosaur","insect"],"animal"),(&["dna"],"dna"),(&["cell","bacteria","virus"],"cell"),
  (&["plant","flower"],"plant"),(&["book"],"book"),(&["map"],"map"),(&["compass"],"compass"),(&["rocket"],"rocket"),
  (&["satellite"],"satellite"),(&["volcano"],"volcano"),(&["desert"],"desert"),(&["snow"],"snow"),\n  (&["neuron","synapse","prefrontal","cortex","psychology"],"brain"),(&["lung","lungs","breathing"],"lab"),(&["kidney","liver","organ"],"cell"),(&["blood","vein","artery"],"heart"),(&["muscle","muscles","skeleton","bone"],"person"),(&["microbe","pathogen","bacteria","virus"],"cell"),(&["ecosystem","habitat"],"forest"),(&["voltage","circuitry"],"circuit")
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
 let mut hash=Sha256::new();
 let character_mode=spec.mode.eq_ignore_ascii_case("character");
 if character_mode && !spec.style_key.trim().is_empty(){hash.update(b"character:");hash.update(spec.style_key.to_lowercase().as_bytes());}
 else {hash.update(spec.query.as_bytes());hash.update(b"|");hash.update(spec.prompt.as_bytes());hash.update(b"|style:");hash.update(spec.style_key.to_lowercase().as_bytes());hash.update(b"|variation:");hash.update(spec.variation.to_string().as_bytes());}
 if !character_mode{hash.update(spec.seed.to_be_bytes());}let digest=hash.finalize();
 let seed=u64::from_be_bytes(digest[..8].try_into().unwrap_or([0;8]));let (bg,accent,secondary)=palette(seed);
 let title=esc(&spec.query.chars().take(90).collect::<String>());
 let kind=if character_mode{"character"}else if !spec.mode.trim().is_empty(){spec.mode.as_str()}else{visual_type(&spec.query,&spec.prompt)};
 let center_x=w as f64*0.5;let center_y=h as f64*0.46;let radius=(w.min(h) as f64*0.19).max(24.0);
 let (diagram_title,diagram_labels)=diagram_kind(&format!("{} {}",spec.query,spec.prompt));
 let subject=subject_kind(&format!("{} {}",spec.query,spec.prompt));
 let art=match kind{
  "diagram"=>format!(r#"<g stroke="{accent}" stroke-width="5" fill="{bg}" stroke-linecap="round"><path d="M {x1:.1} {cy:.1} H {x2:.1} M {x2:.1} {cy:.1} l -16 -12 m 16 12 l -16 12 M {x3:.1} {cy:.1} H {x4:.1}"/><rect x="{x1:.1}" y="{y:.1}" width="{bw:.1}" height="{bh:.1}" rx="22"/><rect x="{x2:.1}" y="{y:.1}" width="{bw:.1}" height="{bh:.1}" rx="22"/><rect x="{x3:.1}" y="{y:.1}" width="{bw:.1}" height="{bh:.1}" rx="22"/></g><g fill="#ffffff" font-family="sans-serif" font-size="{fs}" text-anchor="middle"><text x="{x1t:.1}" y="{ty:.1}">{label1}</text><text x="{x2t:.1}" y="{ty:.1}">{label2}</text><text x="{x3t:.1}" y="{ty:.1}">{label3}</text><text x="50%" y="20%" font-size="{headfs}" fill="{accent}">{heading}</text></g>"#,
   x1=center_x-radius*1.85,x2=center_x-radius*0.6,x3=center_x+radius*0.65,x4=center_x+radius*1.85,cy=center_y,
   y=center_y-radius*0.55,bw=radius*1.2,bh=radius*1.1,
   x1t=center_x-radius*1.25,x2t=center_x,x3t=center_x+radius*1.25,ty=center_y+radius*0.78,
   fs=(w.min(h) as f64*0.028).clamp(12.0,28.0) as u32,headfs=(w.min(h) as f64*0.045).clamp(18.0,42.0) as u32,
   label1=esc(diagram_labels[0]),label2=esc(diagram_labels[1]),label3=esc(diagram_labels[2]),heading=esc(diagram_title)),
  "character"=>format!(r#"<g stroke="{secondary}" stroke-width="9" fill="none"><path d="M {lx:.1} {bottom:.1} Q {left:.1} {shoulder:.1} {cx:.1} {shoulder:.1} Q {right:.1} {shoulder:.1} {rx:.1} {bottom:.1} L {rx:.1} {leg:.1} L {right:.1} {foot:.1} M {lx:.1} {leg:.1} L {left:.1} {foot:.1}" stroke="{accent}" stroke-width="14"/><path d="M {left:.1} {shoulder:.1} L {arm_l:.1} {arm_y:.1} M {right:.1} {shoulder:.1} L {arm_r:.1} {arm_y:.1}" stroke="{secondary}" stroke-width="12"/><path d="M {hood_l:.1} {head_y:.1} Q {cx:.1} {hood_top:.1} {hood_r:.1} {head_y:.1} L {hood_r:.1} {face_bottom:.1} Q {cx:.1} {face_bottom2:.1} {hood_l:.1} {face_bottom:.1} Z" fill="{bg}" stroke="{accent}"/><circle cx="{cx:.1}" cy="{face_y:.1}" r="{head_r:.1}" fill="{bg}" stroke="{secondary}"/><circle cx="{eye_l:.1}" cy="{eye_y:.1}" r="7" fill="{accent}" stroke="none"/><circle cx="{eye_r:.1}" cy="{eye_y:.1}" r="7" fill="{accent}" stroke="none"/><path d="M {cx:.1} {face_bottom:.1} L {cx:.1} {shoulder:.1}" stroke="{accent}" stroke-width="5"/></g>"#,
   cx=center_x,shoulder=center_y+radius*0.15,bottom=center_y+radius*1.55,left=center_x-radius*0.75,right=center_x+radius*0.75,
   lx=center_x-radius*0.45,rx=center_x+radius*0.45,leg=center_y+radius*1.15,foot=center_y+radius*1.65,
   arm_l=center_x-radius*1.2,arm_r=center_x+radius*1.2,arm_y=center_y+radius*0.45,
   hood_l=center_x-radius*0.52,hood_r=center_x+radius*0.52,head_y=center_y-radius*0.45,hood_top=center_y-radius*1.25,
   face_bottom=center_y-radius*0.05,face_bottom2=center_y+radius*0.05,face_y=center_y-radius*0.42,head_r=radius*0.38,
   eye_l=center_x-radius*0.14,eye_r=center_x+radius*0.14,eye_y=center_y-radius*0.45),
  "symbol"=>format!(r#"<g fill="none" stroke="{accent}" stroke-width="12"><circle cx="{center_x}" cy="{center_y}" r="{radius}"/><path d="M {:.1} {:.1} L {:.1} {:.1} L {:.1} {:.1} Z" fill="{secondary}" stroke="none"/><circle cx="{center_x}" cy="{center_y}" r="{:.1}" stroke="{secondary}"/></g>"#,center_x-radius*0.55,center_y+radius*0.2,center_x+radius*0.55,center_y+radius*0.2,center_x,center_y-radius*0.65,radius*0.32),
  _=>{let detail=match subject{
   "planet"=>format!(r#"<circle cx="{center_x}" cy="{center_y}" r="{radius}" fill="{secondary}" fill-opacity=".18" stroke="{accent}" stroke-width="12"/><ellipse cx="{center_x}" cy="{center_y}" rx="{:.1}" ry="{:.1}" fill="none" stroke="{secondary}" stroke-width="12" transform="rotate(-22 {center_x} {center_y})"/>"#,radius*1.5,radius*0.42),
   "clock"=>format!(r#"<circle cx="{center_x}" cy="{center_y}" r="{radius}" fill="{bg}" stroke="{accent}" stroke-width="14"/><path d="M {center_x} {center_y} v -{:.1} M {center_x} {center_y} l {:.1} {:.1}" stroke="{secondary}" stroke-width="16" stroke-linecap="round"/>"#,radius*0.58,radius*0.48,radius*0.24),
   "eye"=>format!(r#"<path d="M {:.1} {:.1} Q {center_x} {:.1} {center_x} {:.1} Q {center_x} {:.1} {:.1} {:.1} Q {center_x} {:.1} {center_x} {:.1} Q {center_x} {:.1} {:.1} {:.1}" fill="none" stroke="{accent}" stroke-width="15"/><circle cx="{center_x}" cy="{center_y}" r="{:.1}" fill="{secondary}"/><circle cx="{center_x}" cy="{center_y}" r="{:.1}" fill="{bg}"/>"#,center_x-radius,center_y,center_y-radius*0.7,center_y+radius*0.7,center_y+radius*0.7,center_y+radius*0.7,center_x+radius,center_y,center_y+radius*0.7,center_y-radius*0.7,center_y-radius*0.7,center_y-radius*0.7,radius*0.38,radius*0.16),
   "gear"=>format!(r#"<circle cx="{center_x}" cy="{center_y}" r="{:.1}" fill="none" stroke="{accent}" stroke-width="20"/><circle cx="{center_x}" cy="{center_y}" r="{:.1}" fill="none" stroke="{secondary}" stroke-width="16"/>"#,radius*0.78,radius*0.25),
   "heart"=>format!(r#"<path d="M {cx:.1} {bottom:.1} C {lx:.1} {y1:.1} {lx2:.1} {top:.1} {cx:.1} {mid:.1} C {rx2:.1} {top:.1} {rx:.1} {y1:.1} {cx:.1} {bottom:.1} Z" fill="{secondary}" fill-opacity=".22" stroke="{accent}" stroke-width="14"/>"#,
    cx=center_x,bottom=center_y+radius*0.9,lx=center_x-radius*1.2,y1=center_y-radius*0.2,lx2=center_x-radius*0.4,top=center_y-radius*1.1,mid=center_y-radius*0.45,rx2=center_x+radius*0.4,rx=center_x+radius*1.2),
   _=>format!(r#"<circle cx="{center_x}" cy="{center_y}" r="{radius}" fill="{secondary}" fill-opacity=".14" stroke="{accent}" stroke-width="14"/><path d="M {:.1} {:.1} Q {center_x} {:.1} {:.1} {:.1} M {:.1} {:.1} L {:.1} {:.1}" stroke="{secondary}" stroke-width="12" fill="none"/>"#,center_x-radius*0.5,center_y,center_y-radius*0.6,center_x+radius*0.5,center_y,center_x-radius*0.65,center_y+radius*0.45,center_x+radius*0.65,center_y+radius*0.45)
  };format!(r#"<g>{detail}</g>"#)}
 };

 format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}" viewBox="0 0 {w} {h}"><defs><radialGradient id="g"><stop stop-color="{accent}" stop-opacity=".22"/><stop offset="1" stop-color="{bg}"/></radialGradient></defs><rect width="100%" height="100%" fill="{bg}"/><rect width="100%" height="100%" fill="url(#g)"/><rect x="4%" y="3%" width="92%" height="94%" rx="28" fill="none" stroke="#ffffff" stroke-opacity=".18" stroke-width="3"/>{art}<text x="50%" y="91%" fill="#ffffff" font-family="sans-serif" font-size="{}" text-anchor="middle" opacity=".92">{title}</text></svg>"#,(w.min(h) as f64*0.045).clamp(18.0,64.0) as u32)
}
#[cfg(test)]mod tests{use super::*;#[test]fn picks_diagrams_for_mechanisms(){assert_eq!(visual_type("gravity mechanism",""),"diagram");}#[test]fn detects_python_visual_library_scene_types(){assert_eq!(visual_type("How the water cycle works",""),"diagram");assert_eq!(subject_kind("A wardrobe door opens in a haunted bedroom"),"wardrobe");assert_eq!(subject_kind("The planet orbiting a star"),"planet");assert_eq!(diagram_kind("neuron signal pathway").0,"SIGNAL PATHWAY");}#[test]fn character_archetypes_are_recognized(){assert_eq!(character_kind("A hooded narrator"),"hooded_narrator");assert_eq!(character_kind("A detective investigates"),"detective");assert_eq!(character_kind("A mysterious ghost"),"mysterious_figure");assert_eq!(character_kind("A person"),"human_silhouette");assert_eq!(character_kind("Purffle mascot"),"hooded_narrator");}
 #[test]fn story_prompts_are_not_misclassified_as_diagrams(){assert_eq!(visual_type("A haunted room and a mysterious door","how the ghost appeared"),"illustration");assert_eq!(visual_type("How the water cycle works",""),"diagram");}
 #[test]fn subject_library_covers_more_python_archetypes(){assert_eq!(subject_kind("a satellite above a volcano"),"satellite");assert_eq!(subject_kind("a microscope in a laboratory"),"lab");assert_eq!(subject_kind("a wolf in a forest"),"forest");}#[test]fn svg_escapes_user_text(){let s=make_visual(&VisualSpec{query:"A < B".into(),prompt:String::new(),style:String::new(),mode:String::new(),style_key:String::new(),variation:0,width:512,height:512,seed:1});assert!(s.contains("A &lt; B"));}}
