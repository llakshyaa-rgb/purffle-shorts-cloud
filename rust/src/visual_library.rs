//! Deterministic procedural visual library for scenes that benefit from custom diagrams or illustrations.
use anyhow::{Context,Result};
use serde::{Deserialize,Serialize};
use std::path::Path;

#[derive(Clone,Debug,Serialize,Deserialize)]
pub struct VisualSpec{pub query:String,pub prompt:String,pub style:String,#[serde(default)]pub mode:String,#[serde(default)]pub style_key:String,#[serde(default)]pub variation:u32,pub width:u32,pub height:u32,pub seed:u64}
fn sha1_prefix_u32(input:&[u8])->u32{
 let mut bytes=input.to_vec();let bit_len=(bytes.len() as u64).wrapping_mul(8);bytes.push(0x80);
 while bytes.len()%64!=56{bytes.push(0);}bytes.extend_from_slice(&bit_len.to_be_bytes());
 let mut state=[0x67452301u32,0xEFCDAB89,0x98BADCFE,0x10325476,0xC3D2E1F0];
 for chunk in bytes.chunks_exact(64){
  let mut words=[0u32;80];
  for i in 0..16{words[i]=u32::from_be_bytes([chunk[i*4],chunk[i*4+1],chunk[i*4+2],chunk[i*4+3]]);}
  for i in 16..80{words[i]=(words[i-3]^words[i-8]^words[i-14]^words[i-16]).rotate_left(1);}
  let(mut a,mut b,mut c,mut d,mut e)=(state[0],state[1],state[2],state[3],state[4]);
  for i in 0..80{
   let(f,k)=match i{0..=19=>((b&c)|(!b&d),0x5A827999),20..=39=>(b^c^d,0x6ED9EBA1),40..=59=>((b&c)|(b&d)|(c&d),0x8F1BBCDC),_ =>(b^c^d,0xCA62C1D6)};
   let temp=a.rotate_left(5).wrapping_add(f).wrapping_add(e).wrapping_add(k).wrapping_add(words[i]);
   e=d;d=c;c=b.rotate_left(30);b=a;a=temp;
  }
  state[0]=state[0].wrapping_add(a);state[1]=state[1].wrapping_add(b);state[2]=state[2].wrapping_add(c);
  state[3]=state[3].wrapping_add(d);state[4]=state[4].wrapping_add(e);
 }
 state[0]
}
fn words(s:&str)->Vec<String>{s.to_lowercase().split(|c:char|!c.is_alphanumeric()).filter(|v|!v.is_empty()).map(str::to_owned).collect()}
pub fn visual_type(query:&str,prompt:&str)-> &'static str{
 let t=format!("{} {}",query,prompt).to_lowercase().replace('_'," ");
 let diagram=["diagram","flowchart","how it works","how does","how the","mechanism","process","step by step","steps of","cause and effect","timeline","water cycle","cross section","cross-section","floor plan","map of","map route","route of","orbit","food chain","life cycle","network","system architecture","anatomy","structure of","inside the engine","explained"].iter().any(|p|t.contains(p));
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
 if w.iter().any(|token|token=="microscope"){return "lab";}
 if w.iter().any(|token|token=="forest") && w.iter().any(|token|token=="wolf"){return "forest";}
 let map:[(&[&str],&str);57]=[
  (&["wardrobe","closet","cupboard"],"wardrobe"),(&["door"],"door"),(&["room"],"room"),(&["bedroom","bed"],"bedroom"),
  (&["boy","girl","person","man","woman"],"person"),(&["ghost","shadow","monster","creature"],"ghost"),
  (&["house"],"house"),(&["phone","message"],"phone"),(&["clock","time"],"clock"),(&["eye","watching"],"eye"),
  (&["letter","list","document"],"letter"),(&["key","lock"],"key"),(&["window"],"window"),(&["mirror"],"mirror"),
  (&["stairs","staircase"],"stairs"),(&["forest","tree"],"forest"),(&["mountain"],"mountain"),(&["ocean","sea","water"],"ocean"),
  (&["planet","moon","mars","earth","space"],"planet"),(&["brain"],"brain"),(&["heart"],"heart"),(&["fire","flame"],"fire"),
  (&["car"],"car"),(&["engine","machine","gear"],"gear"),(&["skull"],"skull"),(&["city","building","street"],"city"),
  (&["laboratory","lab","science","microscope"],"lab"),(&["microscope"],"lab"),(&["atom"],"atom"),(&["electricity","circuit"],"circuit"),
  (&["computer"],"computer"),(&["robot"],"robot"),(&["airplane","plane"],"airplane"),(&["train","railway"],"train"),
  (&["bridge"],"bridge"),(&["cave","tunnel"],"cave"),(&["storm","lightning","rain","cloud"],"storm"),
  (&["dog","cat","bird","wolf","fish","snake","dinosaur","insect"],"animal"),(&["dna"],"dna"),(&["cell","bacteria","virus"],"cell"),
  (&["plant","flower"],"plant"),(&["book"],"book"),(&["map"],"map"),(&["compass"],"compass"),(&["rocket"],"rocket"),
  (&["satellite"],"satellite"),(&["volcano"],"volcano"),(&["desert"],"desert"),(&["snow"],"snow"),
  (&["neuron","synapse","prefrontal","cortex","psychology"],"brain"),(&["lung","lungs","breathing"],"lab"),(&["kidney","liver","organ"],"cell"),(&["blood","vein","artery"],"heart"),(&["muscle","muscles","skeleton","bone"],"person"),(&["microbe","pathogen","bacteria","virus"],"cell"),(&["ecosystem","habitat"],"forest"),(&["voltage","circuitry"],"circuit")
 ];
 for token in text.to_ascii_lowercase().split(|ch:char|!ch.is_ascii_lowercase()){
  if token.is_empty(){continue;}
  for &(terms,kind) in map.iter(){if terms.contains(&token){return kind;}}
 }
 if w.iter().any(|x|["someone","stranger","figure","waiting","knocked"].contains(&x.as_str())){"person"}else{"eye"}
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
fn palette(seed:u64)->(&'static str,&'static str,&'static str,&'static str){
 let p=[("#0b1120","#5bdcd3","#ffae69","#ebeff8"),("#131023","#b38fff","#ff6885","#f4f0ff"),("#0d1b22","#7cdea9","#ffcf69","#ebf6f2"),("#1e1319","#ff9371","#a0beff","#ffeee0")];
 p[(seed as usize)%p.len()]
}
pub fn make_visual(spec:&VisualSpec)->String{
 let w=spec.width.clamp(128,4096);let h=spec.height.clamp(128,4096);
 let character_mode=spec.mode.eq_ignore_ascii_case("character");
 let seed_text=if character_mode{format!("character|{}",spec.style_key.to_lowercase())}
  else{format!("{}|{}|style:{}|variation:{}",spec.query,spec.prompt,spec.style_key,spec.variation)};
 let seed=sha1_prefix_u32(seed_text.as_bytes()) as u64;let (bg,accent,secondary,ink)=palette(seed);
 let title=esc(&spec.query.chars().take(90).collect::<String>());
 let kind=if character_mode{"character"}else if !spec.mode.trim().is_empty(){spec.mode.as_str()}else{visual_type(&spec.query,&spec.prompt)};
 // Deterministic per-shot composition shifts keep repeated subjects from becoming identical icons.
 let composition=(seed%4) as usize;
 let x_shift=[-0.045,0.035,0.0,0.055][composition]*w as f64;
 let y_shift=[-0.035,0.015,0.05,-0.01][composition]*h as f64;
 let scale=[0.18,0.20,0.17,0.21][composition];
 let center_x=w as f64*0.5+x_shift;let center_y=h as f64*0.46+y_shift;let radius=(w.min(h) as f64*scale).max(24.0);
 let (diagram_title,diagram_labels)=diagram_kind(&format!("{} {}",spec.query,spec.prompt));
 let scene_text=format!("{} {}",spec.query,spec.prompt);
 let subject=subject_kind(&scene_text);
 let scene_words=words(&scene_text);
 let horror=scene_words.iter().any(|word|["horror","haunted","ghost","shadow","dark","night","creepy","scary","door","wardrobe","basement","monster","mystery","secret","whisper","knock","boy","girl","room","discovered","behind","missing","vanished","disappear","stranger","haunting","eerie","attic","corridor"].contains(&word.as_str()));
 let room_context=if !matches!(kind,"character"|"diagram")&&(["wardrobe","door","bedroom","room"].iter().any(|v|*v==subject)||(horror&&["behind","knock","sealed","opened"].iter().any(|word|scene_words.iter().any(|w|w==word)))){
  format!(r##"<g fill="none" stroke="#44506a" stroke-width="5" opacity=".8"><path d="M {x1:.1} {y1:.1} H {x2:.1} V {y2:.1} H {x1:.1} Z M {x1:.1} {y1:.1} L {cx:.1} {roof:.1} L {x2:.1} {y1:.1}"/></g><rect x="{wx:.1}" y="{wy:.1}" width="{ww:.1}" height="{wh:.1}" fill="#10192f" stroke="{secondary}" stroke-width="5"/><path d="M {wxm:.1} {wy:.1} V {wyb:.1} M {wx:.1} {wym:.1} H {wxb:.1}" stroke="{secondary}" stroke-width="4"/><path d="M {bx:.1} {by:.1} L {br:.1} {by:.1} L {bedr:.1} {bedb:.1} L {bedl:.1} {bedb:.1} Z" fill="#20253a" stroke="{accent}" stroke-width="5"/><path d="M {bedl:.1} {bedb:.1} L {legl:.1} {legb:.1} M {bedr:.1} {bedb:.1} L {legr:.1} {legb:.1}" stroke="{secondary}" stroke-width="6"/>"##,
   x1=w as f64*0.1,y1=h as f64*0.2,x2=w as f64*0.9,y2=h as f64*0.64,cx=w as f64*0.5,roof=h as f64*0.34,
   wx=w as f64*0.68,wy=h as f64*0.28,ww=w as f64*0.14,wh=h as f64*0.20,wxm=w as f64*0.75,wyb=h as f64*0.48,wym=h as f64*0.38,wxb=w as f64*0.82,
   bx=w as f64*0.16,by=h as f64*0.61,br=w as f64*0.68,bedr=w as f64*0.82,bedb=h as f64*0.75,bedl=w as f64*0.23,legl=w as f64*0.21,legb=h as f64*0.82,legr=w as f64*0.79,accent=accent,secondary=secondary)
 }else{String::new()};
 let room_figure=if !room_context.is_empty()&&!matches!(kind,"character"|"diagram")&&scene_words.iter().any(|word|["boy","girl","person","someone","figure","standing"].contains(&word.as_str())){
  format!(r#"<g fill="{secondary}" fill-opacity=".25" stroke="{accent}" stroke-width="7"><circle cx="{cx:.1}" cy="{head:.1}" r="{headr:.1}"/><path d="M {cx:.1} {neck:.1} L {cx:.1} {body:.1} M {cx:.1} {arm:.1} L {left:.1} {hand:.1} M {cx:.1} {arm:.1} L {right:.1} {hand:.1} M {cx:.1} {body:.1} L {left:.1} {feet:.1} M {cx:.1} {body:.1} L {right:.1} {feet:.1}"/></g>"#,
   cx=w as f64*0.72,head=h as f64*0.50,headr=w.min(h) as f64*0.035,neck=h as f64*0.55,body=h as f64*0.68,arm=h as f64*0.60,left=w as f64*0.67,right=w as f64*0.77,hand=h as f64*0.64,feet=h as f64*0.77,secondary=secondary,accent=accent)
 }else{String::new()};

 let character_source=if spec.style_key.trim().is_empty(){format!("{} {}",spec.query,spec.prompt)}else{spec.style_key.clone()};
 let character_type=character_kind(&character_source);
 let character_detail=match character_type{
  "detective"=>format!(r#"<path d="M {x1:.1} {y:.1} Q {cx:.1} {hat:.1} {x2:.1} {y:.1} L {x2:.1} {brim:.1} L {x1:.1} {brim:.1} Z" fill="{secondary}" stroke="{accent}" stroke-width="8"/><circle cx="{glass:.1}" cy="{gy:.1}" r="{gr:.1}" fill="none" stroke="{accent}" stroke-width="8"/><path d="M {glass:.1} {gy:.1} L {handle:.1} {hy:.1}" stroke="{accent}" stroke-width="9"/>"#,
   x1=center_x-radius*0.5,x2=center_x+radius*0.5,cx=center_x,y=center_y-radius*0.92,hat=center_y-radius*1.38,brim=center_y-radius*0.72,
   glass=center_x+radius*0.58,gy=center_y+radius*0.05,gr=radius*0.22,handle=center_x+radius*0.9,hy=center_y+radius*0.42),
  "scientist"=>format!(r#"<circle cx="{x1:.1}" cy="{y:.1}" r="{r:.1}" fill="none" stroke="{accent}" stroke-width="8"/><circle cx="{x2:.1}" cy="{y:.1}" r="{r:.1}" fill="none" stroke="{accent}" stroke-width="8"/><path d="M {x1:.1} {y:.1} H {x2:.1} M {cx:.1} {chest:.1} L {left:.1} {bottom:.1} L {cx:.1} {tie:.1} L {right:.1} {bottom:.1}" fill="none" stroke="{secondary}" stroke-width="9"/>"#,
   x1=center_x-radius*0.14,x2=center_x+radius*0.14,y=center_y-radius*0.45,r=radius*0.13,cx=center_x,chest=center_y+radius*0.3,left=center_x-radius*0.4,bottom=center_y+radius*1.25,tie=center_y+radius*0.95,right=center_x+radius*0.4),
  "explorer"=>format!(r#"<path d="M {x1:.1} {y:.1} Q {cx:.1} {top:.1} {x2:.1} {y:.1} L {x2:.1} {brim:.1} L {x1:.1} {brim:.1} Z" fill="{secondary}" stroke="{accent}" stroke-width="8"/><path d="M {strap1:.1} {y1:.1} L {strap2:.1} {y2:.1}" stroke="{accent}" stroke-width="12"/><rect x="{bag:.1}" y="{bagy:.1}" width="{bw:.1}" height="{bh:.1}" rx="12" fill="{secondary}" stroke="{accent}" stroke-width="7"/>"#,
   x1=center_x-radius*0.55,x2=center_x+radius*0.55,cx=center_x,y=center_y-radius*0.88,top=center_y-radius*1.35,brim=center_y-radius*0.65,
   strap1=center_x-radius*0.25,y1=center_y+radius*0.2,strap2=center_x+radius*0.35,y2=center_y+radius*1.25,
   bag=center_x+radius*0.38,bagy=center_y+radius*0.55,bw=radius*0.42,bh=radius*0.55),
  "mysterious_figure"=>format!(r#"<path d="M {x1:.1} {y:.1} Q {cx:.1} {top:.1} {x2:.1} {y:.1}" fill="none" stroke="{secondary}" stroke-width="7" opacity=".75"/><path d="M {x1:.1} {y2:.1} Q {cx:.1} {y3:.1} {x2:.1} {y2:.1}" fill="none" stroke="{accent}" stroke-width="5" opacity=".7"/>"#,
   x1=center_x-radius*0.9,x2=center_x+radius*0.9,cx=center_x,y=center_y-radius*0.9,top=center_y-radius*1.6,y2=center_y+radius*0.95,y3=center_y+radius*0.55),
  "hooded_narrator"=>format!(r#"<path d="M {cx:.1} {y1:.1} L {x2:.1} {cy:.1} L {cx:.1} {y2:.1} L {x1:.1} {cy:.1} Z" fill="{accent}" fill-opacity=".9" stroke="{secondary}" stroke-width="5"/>"#,
   cx=center_x,cy=center_y+radius*0.75,x1=center_x-radius*0.18,x2=center_x+radius*0.18,y1=center_y+radius*0.55,y2=center_y+radius*0.95),
  "human_silhouette"=>format!(r#"<path d="M {x1:.1} {y:.1} Q {cx:.1} {bottom:.1} {x2:.1} {y:.1}" fill="none" stroke="{accent}" stroke-width="7"/>"#,
   x1=center_x-radius*0.15,x2=center_x+radius*0.15,cx=center_x,y=center_y-radius*0.25,bottom=center_y-radius*0.1),
  _=>format!(r#"<path d="M {cx:.1} {y1:.1} L {x2:.1} {cy:.1} L {cx:.1} {y2:.1} L {x1:.1} {cy:.1} Z" fill="{accent}" fill-opacity=".75"/>"#,
   cx=center_x,cy=center_y+radius*0.75,x1=center_x-radius*0.15,x2=center_x+radius*0.15,y1=center_y+radius*0.55,y2=center_y+radius*0.95)
 };
 let art=match kind{
  "diagram"=>format!(r#"<g stroke="{accent}" stroke-width="5" fill="{bg}" stroke-linecap="round"><path d="M {x1:.1} {cy:.1} H {x2:.1} M {x2:.1} {cy:.1} l -16 -12 m 16 12 l -16 12 M {x3:.1} {cy:.1} H {x4:.1}"/><rect x="{x1:.1}" y="{y:.1}" width="{bw:.1}" height="{bh:.1}" rx="22"/><rect x="{x2:.1}" y="{y:.1}" width="{bw:.1}" height="{bh:.1}" rx="22"/><rect x="{x3:.1}" y="{y:.1}" width="{bw:.1}" height="{bh:.1}" rx="22"/></g><g fill="{ink}" font-family="sans-serif" font-size="{fs}" text-anchor="middle"><text x="{x1t:.1}" y="{ty:.1}">{label1}</text><text x="{x2t:.1}" y="{ty:.1}">{label2}</text><text x="{x3t:.1}" y="{ty:.1}">{label3}</text><text x="50%" y="20%" font-size="{headfs}" fill="{accent}">{heading}</text></g>"#,
   x1=center_x-radius*1.85,x2=center_x-radius*0.6,x3=center_x+radius*0.65,x4=center_x+radius*1.85,cy=center_y,
   y=center_y-radius*0.55,bw=radius*1.2,bh=radius*1.1,
   x1t=center_x-radius*1.25,x2t=center_x,x3t=center_x+radius*1.25,ty=center_y+radius*0.78,
   fs=(w.min(h) as f64*0.028).clamp(12.0,28.0) as u32,headfs=(w.min(h) as f64*0.045).clamp(18.0,42.0) as u32,
   label1=esc(diagram_labels[0]),label2=esc(diagram_labels[1]),label3=esc(diagram_labels[2]),heading=esc(diagram_title),ink=ink),
  "character"=>format!(r#"<g stroke="{secondary}" stroke-width="9" fill="none"><path d="M {lx:.1} {bottom:.1} Q {left:.1} {shoulder:.1} {cx:.1} {shoulder:.1} Q {right:.1} {shoulder:.1} {rx:.1} {bottom:.1} L {rx:.1} {leg:.1} L {right:.1} {foot:.1} M {lx:.1} {leg:.1} L {left:.1} {foot:.1}" stroke="{accent}" stroke-width="14"/><path d="M {left:.1} {shoulder:.1} L {arm_l:.1} {arm_y:.1} M {right:.1} {shoulder:.1} L {arm_r:.1} {arm_y:.1}" stroke="{secondary}" stroke-width="12"/><path d="M {hood_l:.1} {head_y:.1} Q {cx:.1} {hood_top:.1} {hood_r:.1} {head_y:.1} L {hood_r:.1} {face_bottom:.1} Q {cx:.1} {face_bottom2:.1} {hood_l:.1} {face_bottom:.1} Z" fill="{bg}" stroke="{accent}"/><circle cx="{cx:.1}" cy="{face_y:.1}" r="{head_r:.1}" fill="{bg}" stroke="{secondary}"/><circle cx="{eye_l:.1}" cy="{eye_y:.1}" r="7" fill="{accent}" stroke="none"/><circle cx="{eye_r:.1}" cy="{eye_y:.1}" r="7" fill="{accent}" stroke="none"/><path d="M {cx:.1} {face_bottom:.1} L {cx:.1} {shoulder:.1}" stroke="{accent}" stroke-width="5"/>{character_detail}</g>"#,
   cx=center_x,shoulder=center_y+radius*0.15,bottom=center_y+radius*1.55,left=center_x-radius*0.75,right=center_x+radius*0.75,
   lx=center_x-radius*0.45,rx=center_x+radius*0.45,leg=center_y+radius*1.15,foot=center_y+radius*1.65,
   arm_l=center_x-radius*1.2,arm_r=center_x+radius*1.2,arm_y=center_y+radius*0.45,
   hood_l=center_x-radius*0.52,hood_r=center_x+radius*0.52,head_y=center_y-radius*0.45,hood_top=center_y-radius*1.25,
   face_bottom=center_y-radius*0.05,face_bottom2=center_y+radius*0.05,face_y=center_y-radius*0.42,head_r=radius*0.38,
   eye_l=center_x-radius*0.14,eye_r=center_x+radius*0.14,eye_y=center_y-radius*0.45,character_detail=character_detail),
  "symbol"=>format!(r#"<g fill="none" stroke="{accent}" stroke-width="12"><circle cx="{center_x}" cy="{center_y}" r="{radius}"/><path d="M {:.1} {:.1} L {:.1} {:.1} L {:.1} {:.1} Z" fill="{secondary}" stroke="none"/><circle cx="{center_x}" cy="{center_y}" r="{:.1}" stroke="{secondary}"/></g>"#,center_x-radius*0.55,center_y+radius*0.2,center_x+radius*0.55,center_y+radius*0.2,center_x,center_y-radius*0.65,radius*0.32),
  _=>{let detail=match subject{
   "planet"=>format!(r#"<circle cx="{center_x}" cy="{center_y}" r="{radius}" fill="{secondary}" fill-opacity=".18" stroke="{accent}" stroke-width="12"/><ellipse cx="{center_x}" cy="{center_y}" rx="{:.1}" ry="{:.1}" fill="none" stroke="{secondary}" stroke-width="12" transform="rotate(-22 {center_x} {center_y})"/>"#,radius*1.5,radius*0.42),
   "clock"=>format!(r#"<circle cx="{center_x}" cy="{center_y}" r="{radius}" fill="{bg}" stroke="{accent}" stroke-width="14"/><path d="M {center_x} {center_y} v -{:.1} M {center_x} {center_y} l {:.1} {:.1}" stroke="{secondary}" stroke-width="16" stroke-linecap="round"/>"#,radius*0.58,radius*0.48,radius*0.24),
   "eye"=>format!(r#"<path d="M {:.1} {:.1} Q {center_x} {:.1} {center_x} {:.1} Q {center_x} {:.1} {:.1} {:.1} Q {center_x} {:.1} {center_x} {:.1} Q {center_x} {:.1} {:.1} {:.1}" fill="none" stroke="{accent}" stroke-width="15"/><circle cx="{center_x}" cy="{center_y}" r="{:.1}" fill="{secondary}"/><circle cx="{center_x}" cy="{center_y}" r="{:.1}" fill="{bg}"/>"#,center_x-radius,center_y,center_y-radius*0.7,center_y+radius*0.7,center_y+radius*0.7,center_y+radius*0.7,center_x+radius,center_y,center_y+radius*0.7,center_y-radius*0.7,center_y-radius*0.7,center_y-radius*0.7,radius*0.38,radius*0.16),
   "gear"=>format!(r#"<circle cx="{center_x}" cy="{center_y}" r="{:.1}" fill="none" stroke="{accent}" stroke-width="20"/><circle cx="{center_x}" cy="{center_y}" r="{:.1}" fill="none" stroke="{secondary}" stroke-width="16"/>"#,radius*0.78,radius*0.25),
   "heart"=>format!(r#"<path d="M {cx:.1} {bottom:.1} C {lx:.1} {y1:.1} {lx2:.1} {top:.1} {cx:.1} {mid:.1} C {rx2:.1} {top:.1} {rx:.1} {y1:.1} {cx:.1} {bottom:.1} Z" fill="{secondary}" fill-opacity=".22" stroke="{accent}" stroke-width="14"/>"#,
    cx=center_x,bottom=center_y+radius*0.9,lx=center_x-radius*1.2,y1=center_y-radius*0.2,lx2=center_x-radius*0.4,top=center_y-radius*1.1,mid=center_y-radius*0.45,rx2=center_x+radius*0.4,rx=center_x+radius*1.2),
   "fire"=>format!(r#"<path d="M {center_x} {cy1} C {x1} {y1} {x2} {y2} {center_x} {cy2} C {x3} {y3} {x4} {y4} {center_x} {cy1} Z" fill="{secondary}" fill-opacity=".2" stroke="{accent}" stroke-width="12"/><path d="M {center_x} {cy3} Q {x5} {y4b} {center_x} {cy4} Q {x6} {y5} {center_x} {cy3}" fill="none" stroke="{secondary}" stroke-width="10"/>"#,
    cy1=center_y+radius*0.9,x1=center_x-radius*1.0,y1=center_y+radius*0.1,x2=center_x-radius*0.5,y2=center_y-radius*0.7,cy2=center_y-radius*1.15,x3=center_x+radius*0.8,y3=center_y-radius*0.35,x4=center_x+radius*0.9,y4=center_y+radius*0.5,cy3=center_y+radius*0.45,x5=center_x-radius*0.35,y4b=center_y+radius*0.9,x6=center_x+radius*0.35,y5=center_y+radius*0.75,cy4=center_y+radius*0.85),
   "ocean"=>format!(r#"<path d="M {x1} {y1} Q {xm} {y2} {x2} {y1} T {x3} {y1} M {x1} {y3} Q {xm} {y4} {x2} {y3} T {x3} {y3} M {x1} {y5} Q {xm} {y6} {x2} {y5} T {x3} {y5}" fill="none" stroke="{accent}" stroke-width="12" stroke-linecap="round"/>"#,
    x1=center_x-radius*1.1,x2=center_x+radius*1.1,x3=center_x+radius*1.1,xm=center_x,y1=center_y-radius*0.35,y2=center_y-radius*0.7,y3=center_y+radius*0.1,y4=center_y-radius*0.2,y5=center_y+radius*0.55,y6=center_y+radius*0.25),
   "mountain"=>format!(r#"<path d="M {x1} {y1} L {x2} {y2} L {x3} {y3} L {x4} {y4} L {x5} {y1} Z" fill="{secondary}" fill-opacity=".15" stroke="{accent}" stroke-width="12"/><path d="M {x2} {y2} L {x6} {y6} L {x3} {y3}" fill="none" stroke="{bg}" stroke-width="9"/>"#,
    x1=center_x-radius*1.1,y1=center_y+radius*0.8,x2=center_x-radius*0.35,y2=center_y-radius*0.9,x3=center_x+radius*0.05,y3=center_y-radius*0.2,x4=center_x+radius*0.55,y4=center_y-radius*0.7,x5=center_x+radius*1.1,x6=center_x-radius*0.1,y6=center_y-radius*0.45),
   "forest"=>format!(r#"<g fill="{secondary}" fill-opacity=".16" stroke="{accent}" stroke-width="8"><path d="M {cx} {y1} L {x1} {y2} H {x2} Z"/><path d="M {cx} {y3} L {x3} {y4} H {x4} Z"/><path d="M {cx} {y5} L {x5} {y6} H {x6} Z"/></g><path d="M {cx} {y2} V {y7} M {x3} {y4} V {y7} M {x5} {y6} V {y7}" stroke="{secondary}" stroke-width="10"/>"#,
    cx=center_x,y1=center_y-radius*1.1,x1=center_x-radius*1.05,x2=center_x+radius*1.05,y2=center_y+radius*0.05,y3=center_y-radius*0.8,x3=center_x-radius*0.7,x4=center_x+radius*0.7,y4=center_y+radius*0.25,y5=center_y-radius*0.85,x5=center_x-radius*0.65,x6=center_x+radius*0.65,y6=center_y+radius*0.2,y7=center_y+radius*0.9),
   "person"=>format!(r#"<circle cx="{center_x}" cy="{head_y}" r="{hr}" fill="{secondary}" fill-opacity=".22" stroke="{accent}" stroke-width="12"/><path d="M {cx} {neck} L {cx} {body} M {cx} {body} L {lx} {bottom} M {cx} {body} L {rx} {bottom} M {cx} {shoulder} L {ax1} {arm_y} M {cx} {shoulder} L {ax2} {arm_y}" fill="none" stroke="{accent}" stroke-width="22" stroke-linecap="round"/><path d="M {lx} {bottom} Q {cx} {body} {rx} {bottom}" fill="none" stroke="{secondary}" stroke-width="8"/>"#,
    cx=center_x,head_y=center_y-radius*0.8,hr=radius*0.34,neck=center_y-radius*0.42,shoulder=center_y-radius*0.2,body=center_y+radius*0.8,
    lx=center_x-radius*0.55,rx=center_x+radius*0.55,bottom=center_y+radius*1.35,ax1=center_x-radius*0.95,ax2=center_x+radius*0.95,arm_y=center_y+radius*0.25),
   "ghost"=>format!(r#"<path d="M {cx} {top} C {left} {top} {x1} {y1} {x1} {mid} L {x1} {bottom} Q {x2} {wave} {x3} {bottom} Q {x4} {wave} {x5} {bottom} L {x5} {mid} C {x5} {y1} {right} {top} {cx} {top} Z" fill="{secondary}" fill-opacity=".22" stroke="{accent}" stroke-width="12"/><ellipse cx="{eye1}" cy="{eyes}" rx="10" ry="16" fill="{accent}"/><ellipse cx="{eye2}" cy="{eyes}" rx="10" ry="16" fill="{accent}"/><path d="M {cx} {mouth} q 12 18 24 0" stroke="{accent}" stroke-width="7" fill="none"/>"#,
    cx=center_x,top=center_y-radius*1.15,left=center_x-radius*0.8,right=center_x+radius*0.8,x1=center_x-radius*0.9,x2=center_x-radius*0.45,x3=center_x,x4=center_x+radius*0.45,x5=center_x+radius*0.9,
    y1=center_y-radius*0.35,mid=center_y+radius*0.5,bottom=center_y+radius*1.0,wave=center_y+radius*0.8,eye1=center_x-radius*0.28,eye2=center_x+radius*0.28,eyes=center_y-radius*0.25,mouth=center_y+radius*0.05),
   "wardrobe"=>format!(r#"<rect x="{x}" y="{y}" width="{w}" height="{h}" rx="14" fill="{secondary}" fill-opacity=".14" stroke="{accent}" stroke-width="13"/><path d="M {mid} {y} V {yb} M {x1} {y1} H {x2} M {x1} {y2} H {x2}" stroke="{secondary}" stroke-width="7"/><circle cx="{knob1}" cy="{ky}" r="8" fill="{accent}"/><circle cx="{knob2}" cy="{ky}" r="8" fill="{accent}"/><path d="M {cx} {y3} q 0 -28 28 -28 q 28 0 28 28 M {cx} {y3} v 40" fill="none" stroke="{accent}" stroke-width="7"/>"#,
    x=center_x-radius*0.9,y=center_y-radius*1.0,w=radius*1.8,h=radius*2.0,mid=center_x,yb=center_y+radius,x1=center_x-radius*0.72,x2=center_x-radius*0.08,y1=center_y-radius*0.4,y2=center_y+radius*0.45,knob1=center_x-radius*0.12,knob2=center_x+radius*0.12,ky=center_y, cx=center_x-20.0,y3=center_y-radius*0.65),
   "bedroom"|"room"=>format!(r#"<rect x="{x}" y="{y}" width="{w}" height="{h}" fill="none" stroke="{accent}" stroke-width="10"/><rect x="{wx}" y="{wy}" width="{ww}" height="{wh}" fill="{secondary}" fill-opacity=".18" stroke="{secondary}" stroke-width="8"/><path d="M {wxm} {wy} V {wyb} M {wx} {wym} H {wxb}" stroke="{accent}" stroke-width="6"/><path d="M {bx} {by} h {bw} v {bh} h -{bw} z M {bx} {by} v -{pillow} h {pw} v {pillow}" fill="{secondary}" fill-opacity=".16" stroke="{accent}" stroke-width="10"/><path d="M {lx} {ly} v {lh} M {lx} {ly} q -28 -48 0 -70 q 28 22 0 70" fill="none" stroke="{secondary}" stroke-width="9"/>"#,
    x=center_x-radius*1.4,y=center_y-radius*1.1,w=radius*2.8,h=radius*2.1,wx=center_x-radius*1.0,wy=center_y-radius*0.85,ww=radius*0.65,wh=radius*0.62,wxm=center_x-radius*0.675,wyb=center_y-radius*0.23,wym=center_y-radius*0.54,wxb=center_x-radius*0.35,
    bx=center_x-radius*0.25,by=center_y+radius*0.3,bw=radius*1.45,bh=radius*0.55,pillow=radius*0.2,pw=radius*0.38,lx=center_x+radius*1.0,ly=center_y+radius*0.3,lh=radius*0.6),
   "window"=>format!(r#"<rect x="{x}" y="{y}" width="{w}" height="{h}" rx="8" fill="{secondary}" fill-opacity=".12" stroke="{accent}" stroke-width="14"/><path d="M {mx} {y} V {yb} M {x} {my} H {xb}" stroke="{accent}" stroke-width="9"/><path d="M {cx} {y} q -40 70 0 140 M {cx} {y} q 40 70 0 140" fill="none" stroke="{secondary}" stroke-width="9"/><circle cx="{sx}" cy="{sy}" r="22" fill="{secondary}" fill-opacity=".45"/>"#,
    x=center_x-radius*0.75,y=center_y-radius*0.95,w=radius*1.5,h=radius*1.9,mx=center_x,my=center_y, yb=center_y+radius*0.95,xb=center_x+radius*0.75,cx=center_x,sx=center_x+radius*0.38,sy=center_y-radius*0.45),
   "mirror"=>format!(r##"<ellipse cx="{center_x}" cy="{center_y}" rx="{rx}" ry="{ry}" fill="{secondary}" fill-opacity=".14" stroke="{accent}" stroke-width="18"/><path d="M {center_x} {y1} Q {x1} {center_y} {center_x} {y2} M {x2} {y3} l {dx} {dy}" stroke="#ffffff" stroke-opacity=".6" stroke-width="10" fill="none"/><path d="M {center_x} {yb} v {base} M {lx} {foot} h {rx2}" stroke="{secondary}" stroke-width="14" stroke-linecap="round"/>"##,
    rx=radius*0.75,ry=radius*1.05,y1=center_y-radius*0.75,x1=center_x-radius*0.4,y2=center_y+radius*0.75,x2=center_x+radius*0.15,y3=center_y-radius*0.25,dx=radius*0.3,dy=-radius*0.35,yb=center_y+radius*1.0,base=radius*0.6,lx=center_x-radius*0.5,foot=center_y+radius*1.6,rx2=radius),
   "brain"=>format!(r#"<path d="M {cx} {top} C {x1} {top} {x2} {y1} {left} {mid} C {x3} {y2} {x4} {bottom} {cx} {bottom} C {x5} {y2} {x6} {y1} {right} {mid} C {x7} {top} {x8} {top} {cx} {top} Z" fill="{secondary}" fill-opacity=".2" stroke="{accent}" stroke-width="12"/><path d="M {cx} {top} Q {leftfold} {yfold} {foldx} {foldy} M {cx} {mid} Q {rightfold} {yfold} {cx} {bottom} M {xmid} {y1} q -40 35 0 65 M {xmid2} {y2} q 40 -35 0 -65" fill="none" stroke="{accent}" stroke-width="7" stroke-linecap="round"/>"#,
    cx=center_x,top=center_y-radius*0.95,left=center_x-radius*1.05,right=center_x+radius*1.05,mid=center_y-radius*0.05,bottom=center_y+radius*0.95,
    x1=center_x-radius*0.7,x2=center_x-radius*1.1,y1=center_y-radius*0.75,x3=center_x-radius*1.1,x4=center_x-radius*0.6,y2=center_y+radius*0.65,
    x5=center_x+radius*0.6,x6=center_x+radius*1.1,x7=center_x+radius*1.1,x8=center_x+radius*0.7,
    leftfold=center_x-radius*0.8,yfold=center_y-radius*0.5,foldx=center_x-radius*0.2,foldy=center_y-radius*0.2,
    rightfold=center_x+radius*0.8,xmid=center_x-radius*0.45,xmid2=center_x+radius*0.45),
   "skull"=>format!(r#"<path d="M {cx} {top} C {x1} {top} {left} {y1} {left} {mid} Q {left} {jaw} {jawx} {jawy} H {jawr} Q {right} {jaw} {right} {mid} C {right} {y1} {x2} {top} {cx} {top} Z" fill="{secondary}" fill-opacity=".16" stroke="{accent}" stroke-width="13"/><circle cx="{eye1}" cy="{eyes}" r="{er}" fill="{bg}" stroke="{accent}" stroke-width="7"/><circle cx="{eye2}" cy="{eyes}" r="{er}" fill="{bg}" stroke="{accent}" stroke-width="7"/><path d="M {cx} {nose1} l -18 28 h 36 z M {teeth} {jawy} v 38 M {teeth2} {jawy} v 38" fill="none" stroke="{accent}" stroke-width="7"/>"#,
    cx=center_x,top=center_y-radius*0.95,x1=center_x-radius*0.9,x2=center_x+radius*0.9,left=center_x-radius*0.85,right=center_x+radius*0.85,y1=center_y-radius*0.2,mid=center_y+radius*0.45,jaw=center_y+radius*0.8,jawx=center_x-radius*0.45,jawr=center_x+radius*0.45,jawy=center_y+radius*1.05,eye1=center_x-radius*0.38,eye2=center_x+radius*0.38,eyes=center_y+radius*0.15,er=radius*0.2,nose1=center_y+radius*0.35,teeth=center_x-radius*0.2,teeth2=center_x+radius*0.2),
   "car"=>format!(r#"<path d="M {x1} {body} L {x2} {roof} Q {cx} {top} {x3} {roof} L {x4} {body} H {x5} V {bottom} H {x1} Z" fill="{secondary}" fill-opacity=".2" stroke="{accent}" stroke-width="13" stroke-linejoin="round"/><path d="M {wx1} {roof} H {wx2} L {wx3} {body} H {wx4} Z" fill="{bg}" stroke="{secondary}" stroke-width="7"/><circle cx="{wheel1}" cy="{bottom}" r="{wr}" fill="{bg}" stroke="{accent}" stroke-width="12"/><circle cx="{wheel2}" cy="{bottom}" r="{wr}" fill="{bg}" stroke="{accent}" stroke-width="12"/>"#,
    x1=center_x-radius*1.2,x2=center_x-radius*0.85,x3=center_x+radius*0.85,x4=center_x+radius*1.1,x5=center_x+radius*1.2,cx=center_x,top=center_y-radius*0.85,roof=center_y-radius*0.5,body=center_y+radius*0.25,bottom=center_y+radius*0.72,
    wx1=center_x-radius*0.65,wx2=center_x+radius*0.25,wx3=center_x+radius*0.55,wx4=center_x-radius*0.25,wheel1=center_x-radius*0.7,wheel2=center_x+radius*0.7,wr=radius*0.22),
   "house"|"door"=>format!(r#"<rect x="{x}" y="{y}" width="{d}" height="{d}" rx="10" fill="{secondary}" fill-opacity=".12" stroke="{accent}" stroke-width="12"/><path d="M {cx} {y} V {yb} M {x} {ym} H {xb}" stroke="{secondary}" stroke-width="8"/><circle cx="{knob}" cy="{yk}" r="7" fill="{accent}"/>"#,
    x=center_x-radius*0.7,y=center_y-radius,d=radius*1.4,cx=center_x,yb=center_y+radius,ym=center_y-radius*0.1,xb=center_x+radius*0.7,knob=center_x+radius*0.48,yk=center_y+radius*0.1),
   "phone"|"computer"=>format!(r#"<rect x="{x}" y="{y}" width="{d}" height="{h}" rx="24" fill="{secondary}" fill-opacity=".1" stroke="{accent}" stroke-width="12"/><rect x="{sx}" y="{sy}" width="{sw}" height="{sh}" rx="8" fill="{bg}" stroke="{secondary}" stroke-width="5"/><path d="M {cx} {by} h 18" stroke="{accent}" stroke-width="8" stroke-linecap="round"/>"#,
    x=center_x-radius*0.62,y=center_y-radius,d=radius*1.24,h=radius*2.0,sx=center_x-radius*0.48,sy=center_y-radius*0.78,sw=radius*0.96,sh=radius*1.48,cx=center_x,by=center_y+radius*0.82),
   "letter"|"book"=>format!(r#"<path d="M {x} {y} H {xr} V {yb} H {x} Z" fill="{secondary}" fill-opacity=".1" stroke="{accent}" stroke-width="12"/><path d="M {x} {y} L {cx} {ym} L {xr} {y} M {xl} {yl} H {x2} M {xl} {yl2} H {x2}" fill="none" stroke="{secondary}" stroke-width="8"/>"#,
    x=center_x-radius*0.9,y=center_y-radius*0.65,xr=center_x+radius*0.9,yb=center_y+radius*0.75,cx=center_x,ym=center_y-radius*0.1,xl=center_x-radius*0.55,x2=center_x+radius*0.55,yl=center_y+radius*0.15,yl2=center_y+radius*0.4),
   "key"=>format!(r#"<circle cx="{x}" cy="{center_y}" r="{rr}" fill="none" stroke="{accent}" stroke-width="14"/><path d="M {x2} {center_y} H {xr} V {yb} H {xr2}" stroke="{secondary}" stroke-width="14" fill="none" stroke-linecap="round"/>"#,
    x=center_x-radius*0.55,rr=radius*0.38,x2=center_x-radius*0.17,xr=center_x+radius*1.0,yb=center_y+radius*0.45,xr2=center_x+radius*0.65),
   "stairs"=>format!(r#"<path d="M {x1} {y1} H {x2} V {y2} H {x3} V {y3} H {x4} V {y4} H {x5}" fill="none" stroke="{accent}" stroke-width="14" stroke-linejoin="round"/>"#,
    x1=center_x-radius*0.95,y1=center_y+radius*0.75,x2=center_x-radius*0.55,y2=center_y+radius*0.35,x3=center_x-radius*0.15,y3=center_y-radius*0.05,x4=center_x+radius*0.25,y4=center_y-radius*0.45,x5=center_x+radius*0.95),
   "city"=>format!(r#"<g fill="{secondary}" fill-opacity=".15" stroke="{accent}" stroke-width="7"><rect x="{x1}" y="{y1}" width="{bw}" height="{bh1}"/><rect x="{x2}" y="{y2}" width="{bw}" height="{bh2}"/><rect x="{x3}" y="{y3}" width="{bw}" height="{bh3}"/><rect x="{x4}" y="{y4}" width="{bw}" height="{bh4}"/></g>"#,
    x1=center_x-radius*1.0,y1=center_y-radius*0.2,bw=radius*0.42,bh1=radius*1.0,x2=center_x-radius*0.48,y2=center_y-radius*0.9,bh2=radius*1.7,x3=center_x,y3=center_y-radius*0.45,bh3=radius*1.25,x4=center_x+radius*0.52,y4=center_y-radius*0.7,bh4=radius*1.5),
   "atom"=>format!(r#"<circle cx="{center_x}" cy="{center_y}" r="{:.1}" fill="{secondary}" fill-opacity=".24" stroke="{accent}" stroke-width="10"/><ellipse cx="{center_x}" cy="{center_y}" rx="{:.1}" ry="{:.1}" fill="none" stroke="{accent}" stroke-width="9" transform="rotate(0 {center_x} {center_y})"/><ellipse cx="{center_x}" cy="{center_y}" rx="{:.1}" ry="{:.1}" fill="none" stroke="{secondary}" stroke-width="9" transform="rotate(60 {center_x} {center_y})"/><ellipse cx="{center_x}" cy="{center_y}" rx="{:.1}" ry="{:.1}" fill="none" stroke="{secondary}" stroke-width="9" transform="rotate(120 {center_x} {center_y})"/>"#,radius*0.22,radius*1.2,radius*0.48,radius*1.2,radius*0.48,radius*1.2,radius*0.48),
   "dna"=>format!(r#"<path d="M {x1} {y1} C {x2} {y1} {x3} {y2} {x4} {y2} S {x5} {y3} {x6} {y3} M {x6} {y1} C {x5} {y1} {x4} {y2} {x3} {y2} S {x2} {y3} {x1} {y3}" fill="none" stroke="{accent}" stroke-width="13" stroke-linecap="round"/><path d="M {x1} {y1} L {x6} {y1} M {x2} {ym1} L {x5} {ym1} M {x3} {y2} L {x4} {y2} M {x2} {ym2} L {x5} {ym2} M {x1} {y3} L {x6} {y3}" stroke="{secondary}" stroke-width="8"/>"#,
    x1=center_x-radius*0.55,x2=center_x-radius*0.2,x3=center_x+radius*0.2,x4=center_x+radius*0.55,x5=center_x+radius*0.2,x6=center_x-radius*0.55,
    y1=center_y-radius,y2=center_y,y3=center_y+radius,ym1=center_y-radius*0.5,ym2=center_y+radius*0.5),
   "cell"=>format!(r#"<ellipse cx="{center_x}" cy="{center_y}" rx="{:.1}" ry="{:.1}" fill="{secondary}" fill-opacity=".12" stroke="{accent}" stroke-width="13"/><ellipse cx="{:.1}" cy="{:.1}" rx="{:.1}" ry="{:.1}" fill="{secondary}" fill-opacity=".3" stroke="{secondary}" stroke-width="9"/><circle cx="{:.1}" cy="{:.1}" r="{:.1}" fill="{accent}"/><circle cx="{:.1}" cy="{:.1}" r="{:.1}" fill="{accent}" fill-opacity=".65"/><circle cx="{:.1}" cy="{:.1}" r="{:.1}" fill="{accent}" fill-opacity=".65"/>"#,
    radius*1.05,radius*0.8,center_x-radius*0.18,center_y+radius*0.05,radius*0.35,radius*0.28,center_x+radius*0.42,center_y-radius*0.2,radius*0.12,center_x-radius*0.55,center_y-radius*0.25,radius*0.09,center_x+radius*0.25,center_y+radius*0.45,radius*0.1),
   "plant"=>format!(r#"<path d="M {center_x} {bottom} Q {cx} {mid} {center_x} {top}" fill="none" stroke="{accent}" stroke-width="14" stroke-linecap="round"/><path d="M {center_x} {y1} C {lx} {y2} {lx} {y3} {center_x} {y4} C {rx} {y3} {rx} {y2} {center_x} {y1} M {center_x} {y5} C {lx2} {y6} {lx2} {y7} {center_x} {y8} C {rx2} {y7} {rx2} {y6} {center_x} {y5}" fill="{secondary}" fill-opacity=".2" stroke="{accent}" stroke-width="9"/><circle cx="{center_x}" cy="{top}" r="{flower_radius:.1}" fill="{secondary}" stroke="{accent}" stroke-width="8"/>"#,
    bottom=center_y+radius*1.0,cx=center_x-radius*0.2,mid=center_y+radius*0.1,top=center_y-radius*0.95,y1=center_y-radius*0.55,lx=center_x-radius*0.9,y2=center_y-radius*1.0,y3=center_y-radius*0.2,y4=center_y-radius*0.1,rx=center_x+radius*0.9,y5=center_y+radius*0.15,lx2=center_x-radius*0.95,y6=center_y-radius*0.1,y7=center_y+radius*0.55,y8=center_y+radius*0.65,rx2=center_x+radius*0.95,flower_radius=radius*0.16),
   "rocket"=>format!(r#"<path d="M {center_x} {top} C {x1} {y1} {x2} {y2} {center_x} {bottom} L {x3} {fin} L {center_x} {bottom} L {x4} {fin} Z" fill="{secondary}" fill-opacity=".22" stroke="{accent}" stroke-width="12"/><circle cx="{center_x}" cy="{window}" r="{eye_radius:.1}" fill="{bg}" stroke="{accent}" stroke-width="8"/><path d="M {center_x} {bottom} Q {x5} {flame} {center_x} {tail} Q {x6} {flame} {center_x} {bottom}" fill="{secondary}" stroke="{accent}" stroke-width="7"/>"#,
    top=center_y-radius*1.25,x1=center_x-radius*0.7,y1=center_y-radius*0.4,x2=center_x-radius*0.65,y2=center_y+radius*0.35,bottom=center_y+radius*0.95,x3=center_x-radius*0.9,fin=center_y+radius*0.5,x4=center_x+radius*0.9,window=center_y-radius*0.25,eye_radius=radius*0.22,x5=center_x-radius*0.25,flame=center_y+radius*1.35,tail=center_y+radius*1.55,x6=center_x+radius*0.25),
   "satellite"=>format!(r#"<rect x="{:.1}" y="{:.1}" width="{:.1}" height="{:.1}" rx="14" fill="{secondary}" fill-opacity=".22" stroke="{accent}" stroke-width="12"/><rect x="{:.1}" y="{:.1}" width="{:.1}" height="{:.1}" fill="none" stroke="{accent}" stroke-width="9"/><rect x="{:.1}" y="{:.1}" width="{:.1}" height="{:.1}" fill="none" stroke="{accent}" stroke-width="9"/><path d="M {center_x} {y1} V {y2} M {center_x} {y2} l -24 22 M {center_x} {y2} l 24 22" stroke="{secondary}" stroke-width="10"/>"#,
    center_x-radius*0.35,center_y-radius*0.35,radius*0.7,radius*0.7,center_x-radius*1.5,center_y-radius*0.5,radius*0.9,radius,center_x+radius*0.6,center_y-radius*0.5,radius*0.9,radius,y1=center_y-radius*0.9,y2=center_y+radius*0.9),
   "volcano"=>format!(r#"<path d="M {x1} {bottom} L {left} {mid} L {cx} {top} L {right} {mid} L {x2} {bottom} Z" fill="{secondary}" fill-opacity=".18" stroke="{accent}" stroke-width="13"/><path d="M {cx} {top} Q {x3} {lava} {x4} {mid} Q {x5} {lava} {x6} {bottom}" fill="none" stroke="{secondary}" stroke-width="16" stroke-linecap="round"/><circle cx="{smoke1}" cy="{smokey}" r="{smoke_r1:.1}" fill="{bg}" stroke="{accent}" stroke-width="7"/><circle cx="{smoke2}" cy="{smokey2}" r="{smoke_r2:.1}" fill="{bg}" stroke="{accent}" stroke-width="7"/>"#,
    x1=center_x-radius*1.2,x2=center_x+radius*1.2,left=center_x-radius*0.65,right=center_x+radius*0.65,cx=center_x,top=center_y-radius*0.95,mid=center_y+radius*0.05,bottom=center_y+radius*1.0,x3=center_x-radius*0.4,lava=center_y-radius*0.1,x4=center_x-radius*0.3,x5=center_x+radius*0.4,x6=center_x+radius*0.7,smoke1=center_x-radius*0.35,smokey=center_y-radius*1.25,smoke_r1=radius*0.18,smoke2=center_x+radius*0.25,smokey2=center_y-radius*1.5,smoke_r2=radius*0.14),
   "desert"=>format!(r#"<circle cx="{:.1}" cy="{:.1}" r="{:.1}" fill="{secondary}" fill-opacity=".22" stroke="{accent}" stroke-width="8"/><path d="M 0 {y1} Q {x1} {y2} {x2} {y1} T {x3} {y1} T {x4} {y1} L {x4} {bottom} H 0 Z M 0 {y3} Q {x1} {y4} {x2} {y3} T {x3} {y3} T {x4} {y3}" fill="{secondary}" fill-opacity=".16" stroke="{accent}" stroke-width="10"/>"#,
    center_x+radius*0.55,center_y-radius*0.65,radius*0.32,y1=center_y+radius*0.15,x1=center_x-radius*0.7,y2=center_y-radius*0.35,x2=center_x-radius*0.1,x3=center_x+radius*0.55,x4=center_x+radius*1.4,bottom=center_y+radius*1.2,y3=center_y+radius*0.55,y4=center_y+radius*0.05),
   "snow"=>format!(r#"<g stroke="{accent}" stroke-width="12" stroke-linecap="round"><path d="M {center_x} {y1} V {y2} M {x1} {y3} L {x2} {y4} M {x2} {y3} L {x1} {y4} M {center_x} {y1} l -18 26 M {center_x} {y1} l 18 26 M {center_x} {y2} l -18 -26 M {center_x} {y2} l 18 -26" fill="none"/></g><circle cx="{center_x}" cy="{center_y}" r="8" fill="{secondary}"/>"#,
    y1=center_y-radius,y2=center_y+radius,x1=center_x-radius*0.86,x2=center_x+radius*0.86,y3=center_y-radius*0.5,y4=center_y+radius*0.5),
   "bridge"=>format!(r#"<path d="M {x1} {deck} H {x2} M {p1} {bottom} V {top} M {p2} {bottom} V {top} M {p1} {top} Q {center_x} {arch} {p2} {top} M {p1} {top} L {x1} {deck} M {p2} {top} L {x2} {deck}" stroke="{accent}" stroke-width="12" fill="none"/><path d="M {p1} {top} L {x3} {deck} M {p1} {top} L {x4} {deck} M {p2} {top} L {x5} {deck} M {p2} {top} L {x6} {deck}" stroke="{secondary}" stroke-width="7"/>"#,
    x1=center_x-radius*1.4,x2=center_x+radius*1.4,deck=center_y+radius*0.45,p1=center_x-radius*0.75,p2=center_x+radius*0.75,bottom=center_y+radius*1.2,top=center_y-radius*0.65,arch=center_y-radius*0.2,x3=center_x-radius*1.0,x4=center_x-radius*0.5,x5=center_x+radius*0.5,x6=center_x+radius*1.0),
   "train"=>format!(r#"<rect x="{:.1}" y="{:.1}" width="{:.1}" height="{:.1}" rx="20" fill="{secondary}" fill-opacity=".18" stroke="{accent}" stroke-width="12"/><rect x="{:.1}" y="{:.1}" width="{:.1}" height="{:.1}" fill="{bg}" stroke="{accent}" stroke-width="7"/><rect x="{:.1}" y="{:.1}" width="{:.1}" height="{:.1}" fill="{bg}" stroke="{accent}" stroke-width="7"/><circle cx="{:.1}" cy="{:.1}" r="{:.1}" fill="{bg}" stroke="{accent}" stroke-width="9"/><circle cx="{:.1}" cy="{:.1}" r="{:.1}" fill="{bg}" stroke="{accent}" stroke-width="9"/>"#,
    center_x-radius*1.25,center_y-radius*0.45,radius*2.5,radius*1.1,center_x-radius*0.9,center_y-radius*0.25,radius*0.55,radius*0.45,center_x-radius*0.2,center_y-radius*0.25,radius*0.55,radius*0.45,center_x-radius*0.7,center_y+radius*0.68,radius*0.18,center_x+radius*0.7,center_y+radius*0.68,radius*0.18),
   "airplane"=>format!(r#"<path d="M {center_x} {top} L {nose} {wing} L {tail} {body} L {center_x} {tail} L {x1} {body} L {left} {wing} Z" fill="{secondary}" fill-opacity=".2" stroke="{accent}" stroke-width="13" stroke-linejoin="round"/><path d="M {center_x} {top} V {tail}" stroke="{accent}" stroke-width="8"/>"#,
    top=center_y-radius*1.2,nose=center_x+radius*0.18,wing=center_y-radius*0.1,tail=center_y+radius*1.1,body=center_y+radius*0.55,x1=center_x-radius*0.18,left=center_x-radius*1.3),
   "microscope"=>format!(r#"<path d="M {x1} {top} L {x2} {top} L {x3} {y1} L {x4} {y2} Q {x5} {y3} {x6} {y2} L {x7} {y4} M {x8} {y5} H {x9} M {x10} {y6} H {x11} M {x12} {y7} H {x13}" stroke="{accent}" stroke-width="14" fill="none" stroke-linecap="round"/><circle cx="{center_x}" cy="{center_y}" r="10" fill="{secondary}"/>"#,
    x1=center_x-radius*0.65,top=center_y-radius*1.0,x2=center_x-radius*0.15,x3=center_x+radius*0.2,y1=center_y-radius*0.35,x4=center_x+radius*0.55,y2=center_y+radius*0.05,x5=center_x+radius*0.4,y3=center_y+radius*0.6,x6=center_x-radius*0.15,x7=center_x-radius*0.55,y4=center_y+radius*0.8,x8=center_x-radius*0.8,y5=center_y+radius*1.0,x9=center_x+radius*0.8,x10=center_x-radius*0.25,y6=center_y+radius*0.3,x11=center_x+radius*0.65,x12=center_x-radius*0.3,y7=center_y+radius*1.35,x13=center_x+radius*0.7),
   "circuit"=>format!(r#"<g fill="none" stroke="{accent}" stroke-width="11" stroke-linecap="round"><path d="M {x1} {center_y} H {x2} V {y1} H {x3} M {x2} {center_y} V {y2} H {x4} M {x3} {y1} V {y3} H {x5} M {x4} {y2} V {y4} H {x6}"/></g><g fill="{secondary}" stroke="{accent}" stroke-width="7"><circle cx="{x1}" cy="{center_y}" r="15"/><circle cx="{x3}" cy="{y1}" r="15"/><circle cx="{x4}" cy="{y2}" r="15"/><circle cx="{x5}" cy="{y3}" r="15"/><circle cx="{x6}" cy="{y4}" r="15"/></g>"#,
    x1=center_x-radius*1.3,x2=center_x-radius*0.6,y1=center_y-radius*0.6,x3=center_x+radius*0.8,y2=center_y+radius*0.6,x4=center_x+radius*1.3,y3=center_y-radius*1.2,x5=center_x+radius*0.1,y4=center_y+radius*1.2,x6=center_x-radius*0.1),
   "robot"=>format!(r#"<rect x="{:.1}" y="{:.1}" width="{:.1}" height="{:.1}" rx="22" fill="{secondary}" fill-opacity=".18" stroke="{accent}" stroke-width="12"/><rect x="{:.1}" y="{:.1}" width="{:.1}" height="{:.1}" rx="12" fill="none" stroke="{accent}" stroke-width="10"/><circle cx="{:.1}" cy="{:.1}" r="11" fill="{accent}"/><circle cx="{:.1}" cy="{:.1}" r="11" fill="{accent}"/><path d="M {center_x} {y1} V {y2} M {x1} {y3} H {x2} M {x3} {y3} H {x4}" stroke="{secondary}" stroke-width="11" stroke-linecap="round"/>"#,
    center_x-radius*0.75,center_y-radius*0.85,radius*1.5,radius*1.2,center_x-radius*0.65,center_y-radius*0.65,radius*1.3,radius*0.8,center_x-radius*0.28,center_y-radius*0.25,center_x+radius*0.28,center_y-radius*0.25,y1=center_y-radius*1.1,y2=center_y-radius*1.45,y3=center_y+radius*0.45,x1=center_x-radius*1.3,x2=center_x-radius*0.8,x3=center_x+radius*0.8,x4=center_x+radius*1.3),
   "compass"=>format!(r#"<circle cx="{center_x}" cy="{center_y}" r="{radius}" fill="{secondary}" fill-opacity=".1" stroke="{accent}" stroke-width="12"/><path d="M {center_x} {y1} L {x1} {center_y} L {center_x} {y2} L {x2} {center_y} Z" fill="{secondary}" stroke="{accent}" stroke-width="7"/><circle cx="{center_x}" cy="{center_y}" r="12" fill="{accent}"/><path d="M {center_x} {y3} V {y4} M {x3} {center_y} H {x4}" stroke="{accent}" stroke-width="6"/>"#,
    y1=center_y-radius*0.85,x1=center_x-radius*0.18,y2=center_y+radius*0.85,x2=center_x+radius*0.18,y3=center_y-radius*1.15,y4=center_y-radius*0.95,x3=center_x-radius*1.15,x4=center_x-radius*0.95),
   "lab"=>format!(r#"<path d="M {cx} {top} V {neck} L {left} {bottom} Q {cx} {base} {right} {bottom} L {right} {bottom} L {left} {bottom} Z" fill="{secondary}" fill-opacity=".2" stroke="{accent}" stroke-width="13" stroke-linejoin="round"/><path d="M {left2} {liquid} Q {cx} {liquid2} {right2} {liquid} L {right} {bottom} H {left} Z" fill="{secondary}" fill-opacity=".45"/><circle cx="{b1}" cy="{bubble}" r="12" fill="{accent}"/><circle cx="{b2}" cy="{bubble2}" r="8" fill="{accent}"/>"#,
    cx=center_x,top=center_y-radius*1.0,neck=center_y-radius*0.25,left=center_x-radius*0.7,right=center_x+radius*0.7,bottom=center_y+radius*0.9,base=center_y+radius*1.15,left2=center_x-radius*0.48,right2=center_x+radius*0.48,liquid=center_y+radius*0.35,liquid2=center_y+radius*0.15,b1=center_x-radius*0.22,b2=center_x+radius*0.25,bubble=center_y+radius*0.05,bubble2=center_y+radius*0.2),
   "computer"=>format!(r#"<rect x="{x}" y="{y}" width="{w}" height="{h}" rx="18" fill="{secondary}" fill-opacity=".16" stroke="{accent}" stroke-width="14"/><rect x="{sx}" y="{sy}" width="{sw}" height="{sh}" rx="8" fill="{bg}" stroke="{secondary}" stroke-width="8"/><path d="M {cx} {base} V {stand} M {lx} {stand} H {rx}" stroke="{accent}" stroke-width="14" stroke-linecap="round"/><path d="M {sx2} {line1} H {ex1} M {sx2} {line2} H {ex2}" stroke="{secondary}" stroke-width="8"/>"#,
    x=center_x-radius*1.0,y=center_y-radius*0.7,w=radius*2.0,h=radius*1.3,sx=center_x-radius*0.82,sy=center_y-radius*0.52,sw=radius*1.64,sh=radius*0.92,cx=center_x,base=center_y+radius*0.6,stand=center_y+radius*1.0,lx=center_x-radius*0.55,rx=center_x+radius*0.55,sx2=center_x-radius*0.55,ex1=center_x+radius*0.5,line1=center_y-radius*0.2,line2=center_y+radius*0.05,ex2=center_x+radius*0.2),
   "book"=>format!(r#"<path d="M {cx} {top} Q {left} {y1} {left} {top2} V {bottom} Q {left} {mid} {cx} {base} Q {right} {mid} {right} {bottom} V {top2} Q {right} {y1} {cx} {top} Z" fill="{secondary}" fill-opacity=".16" stroke="{accent}" stroke-width="13"/><path d="M {cx} {top} V {base} M {l1} {y2} H {l2} M {r1} {y2} H {r2} M {l1} {y3} H {l2} M {r1} {y3} H {r2}" stroke="{secondary}" stroke-width="8" fill="none"/>"#,
    cx=center_x,top=center_y-radius*0.85,left=center_x-radius*1.05,right=center_x+radius*1.05,y1=center_y-radius*0.6,top2=center_y-radius*0.45,bottom=center_y+radius*0.9,mid=center_y+radius*0.55,base=center_y+radius*1.0,l1=center_x-radius*0.8,l2=center_x-radius*0.15,r1=center_x+radius*0.15,r2=center_x+radius*0.8,y2=center_y-radius*0.15,y3=center_y+radius*0.2),
   "cave"=>format!(r#"<path d="M {x1} {bottom} L {x1} {y1} L {x2} {y2} L {cx} {top} L {x3} {y2} L {x4} {y1} L {x4} {bottom} Z" fill="{secondary}" fill-opacity=".2" stroke="{accent}" stroke-width="14" stroke-linejoin="round"/><path d="M {x2} {bottom} Q {cx} {mid} {x3} {bottom} Z" fill="{bg}" stroke="{secondary}" stroke-width="9"/><circle cx="{cx}" cy="{glow_y}" r="{glow_r}" fill="{accent}" fill-opacity=".55"/>"#,
    x1=center_x-radius*1.25,x2=center_x-radius*0.75,x3=center_x+radius*0.75,x4=center_x+radius*1.25,bottom=center_y+radius*1.0,y1=center_y-radius*0.2,y2=center_y-radius*0.75,cx=center_x,top=center_y-radius*1.2,mid=center_y+radius*0.2,glow_y=center_y+radius*0.45,glow_r=radius*0.18),
   "storm"=>format!(r#"<g fill="{secondary}" fill-opacity=".18" stroke="{accent}" stroke-width="12"><circle cx="{x1}" cy="{cy}" r="{r1}"/><circle cx="{cx}" cy="{cy2}" r="{r2}"/><circle cx="{x2}" cy="{cy}" r="{r1}"/><path d="M {x1} {cy} Q {cx} {top} {x2} {cy} Q {right} {bottom} {x1} {bottom} Z"/></g><path d="M {cx} {bottom} L {lx} {bolt1} L {mx} {bolt1} L {rx} {bolt2} L {cx} {bottom}" fill="{accent}" stroke="{secondary}" stroke-width="8"/><path d="M {left} {low} Q {cx} {low2} {right} {low}" fill="none" stroke="{secondary}" stroke-width="8"/>"#,
    x1=center_x-radius*0.55,x2=center_x+radius*0.55,cx=center_x,cy=center_y-radius*0.25,cy2=center_y-radius*0.4,r1=radius*0.55,r2=radius*0.65,top=center_y-radius*0.9,right=center_x+radius,bottom=center_y+radius*0.15,left=center_x-radius,low=center_y+radius*0.9,low2=center_y+radius*0.65,lx=center_x-radius*0.35,mx=center_x+radius*0.05,rx=center_x+radius*0.35,bolt1=center_y+radius*0.5,bolt2=center_y+radius*1.0),
   "animal"=>format!(r#"<ellipse cx="{cx}" cy="{body}" rx="{body_r}" ry="{body_h}" fill="{secondary}" fill-opacity=".2" stroke="{accent}" stroke-width="13"/><circle cx="{head}" cy="{head_y}" r="{head_r}" fill="{secondary}" fill-opacity=".2" stroke="{accent}" stroke-width="12"/><path d="M {ear1} {ear_y} L {ear2} {ear_top} L {ear3} {ear_y} M {tail1} {body} Q {tail2} {tail_y} {tail3} {tail_end} M {leg1} {feet} V {ground} M {leg2} {feet} V {ground} M {leg3} {feet} V {ground} M {leg4} {feet} V {ground}" fill="none" stroke="{accent}" stroke-width="12" stroke-linecap="round"/><circle cx="{eye1}" cy="{eye_y}" r="9" fill="{accent}"/><circle cx="{eye2}" cy="{eye_y}" r="9" fill="{accent}"/>"#,
    cx=center_x,body=center_y+radius*0.15,body_r=radius*0.95,body_h=radius*0.52,head=center_x+radius*0.75,head_y=center_y-radius*0.35,head_r=radius*0.48,ear1=center_x+radius*0.55,ear2=center_x+radius*0.7,ear3=center_x+radius*0.88,ear_y=center_y-radius*0.65,ear_top=center_y-radius*1.05,tail1=center_x-radius*0.8,tail2=center_x-radius*1.25,tail_y=center_y-radius*0.4,tail3=center_x-radius*1.25,tail_end=center_y-radius*0.1,leg1=center_x-radius*0.55,leg2=center_x-radius*0.1,leg3=center_x+radius*0.45,leg4=center_x+radius*0.85,feet=center_y+radius*0.55,ground=center_y+radius*1.15,eye1=center_x+radius*0.65,eye2=center_x+radius*0.85,eye_y=center_y-radius*0.45),
   "map"=>format!(r#"<path d="M {x1} {y1} L {x2} {y2} L {x3} {y3} L {x4} {y4} L {x5} {y5} L {x6} {y6} Z" fill="{secondary}" fill-opacity=".14" stroke="{accent}" stroke-width="13" stroke-linejoin="round"/><path d="M {p1} {p2} L {p3} {p4} L {p5} {p6} L {p7} {p8}" fill="none" stroke="{secondary}" stroke-width="12" stroke-dasharray="16 12"/><circle cx="{p7}" cy="{p8}" r="18" fill="{accent}"/>"#,
    x1=center_x-radius*1.2,y1=center_y-radius*0.8,x2=center_x-radius*0.3,y2=center_y-radius*1.0,x3=center_x+radius*1.2,y3=center_y-radius*0.75,x4=center_x+radius*1.1,y4=center_y+radius*0.85,x5=center_x+radius*0.1,y5=center_y+radius*1.0,x6=center_x-radius*1.2,y6=center_y+radius*0.75,p1=center_x-radius*0.85,p2=center_y+radius*0.5,p3=center_x-radius*0.35,p4=center_y+radius*0.1,p5=center_x+radius*0.15,p6=center_y+radius*0.35,p7=center_x+radius*0.8,p8=center_y-radius*0.45),
   _=>format!(r#"<circle cx="{center_x}" cy="{center_y}" r="{radius}" fill="{secondary}" fill-opacity=".14" stroke="{accent}" stroke-width="14"/><path d="M {x1} {center_y} Q {center_x} {y1} {x2} {center_y} M {x3} {y2} L {x4} {y3}" stroke="{secondary}" stroke-width="12" fill="none"/>"#,
    x1=center_x-radius*0.5,y1=center_y-radius*0.6,x2=center_x+radius*0.5,x3=center_x-radius*0.65,y2=center_y+radius*0.45,x4=center_x+radius*0.65,y3=center_y+radius*0.45)
  };format!(r#"<g>{detail}</g>"#)}
 };

 format!(r##"<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}" viewBox="0 0 {w} {h}"><defs><radialGradient id="g"><stop stop-color="{accent}" stop-opacity=".22"/><stop offset="1" stop-color="{bg}"/></radialGradient></defs><rect width="100%" height="100%" fill="{bg}"/><rect width="100%" height="100%" fill="url(#g)"/><rect x="4%" y="3%" width="92%" height="94%" rx="28" fill="none" stroke="#ffffff" stroke-opacity=".18" stroke-width="3"/>{room_context}{art}{room_figure}<text x="50%" y="91%" fill="{ink}" font-family="sans-serif" font-size="{}" text-anchor="middle" opacity=".92">{title}</text></svg>"##,(w.min(h) as f64*0.045).clamp(18.0,64.0) as u32,ink=ink)
}

/// Rasterize a generated SVG into a real PNG using the pure-Rust resvg/tiny-skia stack.
/// Output dimensions are bounded to the same 4096px maximum used by the SVG generator.
pub fn rasterize_png(svg:&str,path:impl AsRef<Path>,width:u32,height:u32)->Result<()>{
 let width=width.clamp(128,4096);let height=height.clamp(128,4096);
 let mut options=resvg::usvg::Options::default();
 options.fontdb_mut().load_system_fonts();
 let tree=resvg::usvg::Tree::from_str(svg,&options)
  .map_err(|e|anyhow::anyhow!("native SVG parse failed: {e}"))?;
 let mut pixmap=resvg::tiny_skia::Pixmap::new(width,height)
  .ok_or_else(||anyhow::anyhow!("could not allocate {width}x{height} local artwork"))?;
 resvg::render(&tree,resvg::tiny_skia::Transform::default(),&mut pixmap.as_mut());
 pixmap.save_png(path.as_ref()).with_context(||format!("could not rasterize native artwork to {}",path.as_ref().display()))?;
 Ok(())
}

#[cfg(test)]mod tests{use super::*;#[test]fn picks_diagrams_for_mechanisms(){assert_eq!(visual_type("gravity mechanism",""),"diagram");}#[test]fn detects_python_visual_library_scene_types(){assert_eq!(visual_type("How the water cycle works",""),"diagram");assert_eq!(subject_kind("A wardrobe door opens in a haunted bedroom"),"wardrobe");assert_eq!(subject_kind("The planet orbiting a star"),"planet");assert_eq!(diagram_kind("neuron signal pathway").0,"SIGNAL PATHWAY");}#[test]fn character_archetypes_are_recognized(){assert_eq!(character_kind("A hooded narrator"),"hooded_narrator");assert_eq!(character_kind("A detective investigates"),"detective");assert_eq!(character_kind("A mysterious ghost"),"mysterious_figure");assert_eq!(character_kind("A person"),"human_silhouette");assert_eq!(character_kind("Purffle mascot"),"hooded_narrator");}
 #[test]fn story_prompts_are_not_misclassified_as_diagrams(){assert_eq!(visual_type("A haunted room and a mysterious door","how the ghost appeared"),"illustration");assert_eq!(visual_type("How the water cycle works",""),"diagram");}
 #[test]fn subject_library_covers_more_python_archetypes(){assert_eq!(subject_kind("a satellite above a volcano"),"satellite");assert_eq!(subject_kind("a microscope in a laboratory"),"lab");assert_eq!(subject_kind("a wolf in a forest"),"forest");}#[test]fn svg_escapes_user_text(){let s=make_visual(&VisualSpec{query:"A < B".into(),prompt:String::new(),style:String::new(),mode:String::new(),style_key:String::new(),variation:0,width:512,height:512,seed:1});assert!(s.contains("A &lt; B"));}
 #[test]fn native_svg_rasterizer_writes_png(){
  let root=std::env::temp_dir().join(format!("purffle-svg-raster-{}.png",std::process::id()));
  let svg=make_visual(&VisualSpec{query:"A neuron pathway".into(),prompt:"diagram".into(),style:String::new(),mode:"diagram".into(),style_key:String::new(),variation:0,width:256,height:384,seed:7});
  rasterize_png(&svg,&root,256,384).unwrap();
  let bytes=std::fs::read(&root).unwrap();assert!(bytes.starts_with(b"\x89PNG\r\n\x1a\n"));
  let _=std::fs::remove_file(root);
 }}

#[cfg(test)]mod character_detail_tests{
 use super::*;
 fn spec(query:&str,identity:&str)->VisualSpec{VisualSpec{query:query.into(),prompt:String::new(),style:String::new(),mode:"character".into(),style_key:identity.into(),variation:0,width:720,height:1280,seed:7}}
 #[test]fn native_character_roles_have_distinct_visual_details(){
  let detective=make_visual(&spec("A detective in a city","detective"));
  let scientist=make_visual(&spec("A scientist in a laboratory","scientist"));
  let explorer=make_visual(&spec("An explorer in a cave","explorer"));
  assert_ne!(detective,scientist);assert_ne!(scientist,explorer);assert_ne!(detective,explorer);
  assert!(detective.contains("magnifying")||detective.contains("stroke-width=\"8\""));
  assert!(scientist.contains("stroke-width=\"8\""));
  assert!(explorer.contains("rect"));
 }
}
#[cfg(test)]mod python_seed_tests{use super::*;#[test]fn sha1_prefix_matches_standard_digest(){assert_eq!(sha1_prefix_u32(b"abc"),0xA9993E36);}}
#[cfg(test)]mod narrative_room_tests{use super::*;#[test]fn horror_room_prompts_receive_perspective_context(){
 let door=make_visual(&VisualSpec{query:"A sealed door behind a wardrobe".into(),prompt:"A person standing in a dark hallway".into(),style:String::new(),mode:"illustration".into(),style_key:String::new(),variation:0,width:720,height:1280,seed:1});
 let brain=make_visual(&VisualSpec{query:"A human brain".into(),prompt:"Neural pathways".into(),style:String::new(),mode:"illustration".into(),style_key:String::new(),variation:0,width:720,height:1280,seed:1});
 assert!(door.contains("#44506a"));assert!(!brain.contains("#44506a"));
}}
#[cfg(test)]mod subject_order_tests{use super::*;#[test]fn first_python_object_token_controls_the_illustration(){
 assert_eq!(subject_kind("cat inside a room"),"animal");
 assert_eq!(subject_kind("room with a cat"),"room");
 assert_eq!(subject_kind("someone waiting in the dark"),"person");
}}
#[cfg(test)]mod composition_tests{
 use super::*;
 #[test]fn local_art_composition_changes_with_shot_variation(){
  let base=VisualSpec{query:"a human brain".into(),prompt:"A detailed brain in a research laboratory".into(),style:String::new(),mode:"illustration".into(),style_key:String::new(),variation:0,width:720,height:1280,seed:10};
  let mut next=base.clone();next.variation=1;
  assert_ne!(make_visual(&base),make_visual(&next));
 }
}
#[cfg(test)]mod native_subject_art_tests{
 use super::*;
 #[test]fn common_subjects_render_nontrivial_native_art(){
  for (query,kind) in [("a burning fire","fire"),("ocean waves","ocean"),("forest trees","forest"),("a city skyline","city"),("a phone message","phone"),("a key and lock","key"),("a frightened person","person"),("a ghost in the hallway","ghost"),("a bedroom at night","bedroom"),("a mirror in a dark room","mirror"),("a human brain","brain"),("an old skull","skull"),("a red car","car"),("a wooden wardrobe","wardrobe"),("an atom","atom"),("a DNA molecule","dna"),("a biological cell","cell"),("a green plant","plant"),("a rocket launch","rocket"),("a satellite in orbit","satellite"),("a volcano erupting","volcano"),("a desert landscape","desert"),("falling snow","snow"),("a suspension bridge","bridge"),("a passenger train","train"),("an airplane in flight","airplane"),("a microscope","microscope"),("an electronic circuit","circuit"),("a robot","robot"),("a compass","compass"),("a storm with lightning","storm"),("a wolf in the woods","animal"),("a cave entrance","cave"),("a map route","map"),("a lab flask","lab"),("a desktop computer","computer"),("an open book","book")]{
   let svg=make_visual(&VisualSpec{query:query.into(),prompt:String::new(),style:String::new(),mode:String::new(),style_key:String::new(),variation:0,width:720,height:1280,seed:7});
   assert!(svg.contains("<svg"));
   assert!(svg.len()>500,"{kind} artwork fell back to a trivial placeholder");
  }
 }
}
