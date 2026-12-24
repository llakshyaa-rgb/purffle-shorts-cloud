//! Stable, forward-compatible story/script data model for all Purffle formats.
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::{fs, path::Path};

fn deserialize_string_value<'de,D>(deserializer:D)->std::result::Result<String,D::Error>
where D:serde::Deserializer<'de>{
 let value=Value::deserialize(deserializer)?;
 Ok(match value{Value::Null=>String::new(),Value::String(v)=>v,other=>other.to_string()})
}
fn deserialize_string_list<'de,D>(deserializer:D)->std::result::Result<Vec<String>,D::Error>
where D:serde::Deserializer<'de>{
 let value=Value::deserialize(deserializer)?;
 Ok(match value{
  Value::Null=>Vec::new(),
  Value::String(v)=>if v.is_empty(){Vec::new()}else{vec![v]},
  Value::Array(items)=>items.into_iter().filter(|v|!v.is_null()).map(|v|match v{Value::String(s)=>s,other=>other.to_string()}).collect(),
  other=>vec![other.to_string()]
 })
}
fn deserialize_optional_score<'de,D>(deserializer:D)->std::result::Result<Option<u32>,D::Error>
where D:serde::Deserializer<'de>{
 let value=Option::<Value>::deserialize(deserializer)?;
 Ok(value.and_then(|value|match value{
  Value::Number(number)=>number.as_i64().map(|v|v.clamp(0,100) as u32)
   .or_else(||number.as_f64().filter(|v|v.is_finite()).map(|v|v.trunc().clamp(0.0,100.0) as u32)),
  Value::String(value)=>value.trim().parse::<i64>().ok().map(|v|v.clamp(0,100) as u32),
  Value::Bool(value)=>Some(if value{1}else{0}),
  _=>None
 }))
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ScriptDocument {
    #[serde(default,deserialize_with="deserialize_string_value")] pub title: String,
    #[serde(default,deserialize_with="deserialize_string_value")] pub hook_text: String,
    #[serde(default,deserialize_with="deserialize_string_value")] pub topic: String,
    #[serde(default,deserialize_with="deserialize_string_value")] pub style: String,
    #[serde(default,deserialize_with="deserialize_string_value")] pub language: String,
    #[serde(default,deserialize_with="deserialize_string_value")] pub description: String,
    #[serde(default,deserialize_with="deserialize_string_list")] pub hashtags: Vec<String>,
    #[serde(default,deserialize_with="deserialize_string_value")] pub category: String,
    #[serde(default,deserialize_with="deserialize_string_list")] pub cast: Vec<String>,
    #[serde(default,deserialize_with="deserialize_optional_score")] pub score: Option<u32>,
    #[serde(default,deserialize_with="deserialize_string_list")] pub review: Vec<String>,
    #[serde(default)] pub rubric: Map<String, Value>,
    #[serde(default,deserialize_with="deserialize_string_list")] pub tags: Vec<String>,
    #[serde(default)] pub scenes: Vec<Scene>,
    #[serde(flatten)] pub extra: Map<String, Value>,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Scene {
    #[serde(default,deserialize_with="deserialize_string_value")] pub narration: String,
    #[serde(default,deserialize_with="deserialize_string_value")] pub dialogue: String,
    #[serde(default,deserialize_with="deserialize_string_value")] pub speaker: String,
    #[serde(default,deserialize_with="deserialize_string_list")] pub emphasis: Vec<String>,
    #[serde(default,deserialize_with="deserialize_string_value")] pub emoji: String,
    #[serde(default,deserialize_with="deserialize_string_value")] pub search_query: String,
    #[serde(default,alias="image_prompt",deserialize_with="deserialize_string_value")] pub visual_prompt: String,
    #[serde(default)] pub duration: Option<f64>,
    #[serde(flatten)] pub extra: Map<String, Value>,
}
fn strip_emoji_text(value:&str)->String{
 value.chars().filter(|ch|{
  let n=*ch as u32;
  (!(0x1F000..=0x1FAFF).contains(&n)||(0x1F3FB..=0x1F3FF).contains(&n))&&!(0x2600..=0x27BF).contains(&n)
   &&n!=0xFE0F&&n!=0x200D&&!(0x2190..=0x21FF).contains(&n)
   &&!(0x2B00..=0x2BFF).contains(&n)
 }).collect()
}
fn emphasis_key_compat(value:&str)->String{
 let mut chars=value.chars().collect::<Vec<_>>();
 while chars.first().is_some_and(|c|!c.is_alphanumeric()&&*c!='_'){chars.remove(0);}
 while chars.last().is_some_and(|c|!c.is_alphanumeric()&&*c!='_'){chars.pop();}
 chars.into_iter().collect::<String>().to_lowercase()
}
fn clean_narration_text(value:&str)->String{
 let plain=strip_emoji_text(value);let mut stripped=String::new();let chars=plain.chars().collect::<Vec<_>>();let mut i=0usize;
 while i<chars.len(){
  if chars[i]=='['{
   if let Some(end)=(i+1..chars.len()).find(|j|chars[*j]==']'){i=end+1;stripped.push(' ');continue;}
  }
  if chars[i]=='('{
   let end=(i+1..chars.len()).find(|j|chars[*j]==')');
   if let Some(end)=end{
    let content=chars[i+1..end].iter().copied().collect::<String>().to_ascii_lowercase();
    if ["pause","beat","music","sfx","laugh"].iter().any(|term|content.trim_start().starts_with(term)){
     i=end+1;stripped.push(' ');continue;
    }
   }
  }
  if chars[i]=='h'{
   let rest=chars[i..].iter().copied().collect::<String>().to_ascii_lowercase();
   if ["https://","http://"].iter().any(|url|rest.starts_with(url)){
    while i<chars.len()&&!chars[i].is_whitespace(){i+=1;}stripped.push(' ');continue;
   }
  }
  if chars[i]=='#'&&(i==0||!chars[i-1].is_alphanumeric()&&chars[i-1]!='_'){
   let mut end=i+1;while end<chars.len()&&(chars[end].is_alphanumeric()||chars[end]=='_'){end+=1;}
   if end>i+1{i=end;stripped.push(' ');continue;}
  }
  let ch=chars[i];if matches!(ch,'*'|'_'|'~'|'>'|'|')||(ch as u32)==96{stripped.push(' ');}
  else if ch=='—'||ch=='–'{stripped.push_str(", ");}
  else{stripped.push(ch);}
  i+=1;
 }
 let mut output=Vec::new();
 for line in stripped.lines(){
  let mut line=line.trim().to_owned();let lower=line.to_ascii_lowercase();
  for label in ["narrator:","voice over:","voiceover:","vo:","host:","hook:","cta:"]{
   if lower.starts_with(label){line=line[label.len()..].trim().to_owned();break;}
  }
  if let Some(rest)=lower.strip_prefix("scene "){
   let number=rest.chars().take_while(|c|c.is_ascii_digit()).count();
   if number>0&&rest[number..].trim_start().starts_with(':'){let pos=line.find(':').unwrap();line=line[pos+1..].trim().to_owned();}
  }
  if !line.is_empty(){output.push(line);}
 }
 let mut text=output.join(" ").split_whitespace().collect::<Vec<_>>().join(" ");
 for punctuation in [",",".","!","?",";",":"]{text=text.replace(&format!(" {punctuation}"),punctuation);}
 for punctuation in [".","!","?",";",":"]{text=text.replace(&format!(", {punctuation}"),punctuation);}
 text
}
fn clean_description_text(value:&str)->String{
 let plain=strip_emoji_text(value);
 let chars=plain.chars().collect::<Vec<_>>();let mut out=String::new();let mut i=0usize;
 while i<chars.len(){
  if chars[i]=='#'&&(i==0||(!chars[i-1].is_alphanumeric()&&chars[i-1]!='_')){
   let mut end=i+1;while end<chars.len()&&(chars[end].is_alphanumeric()||chars[end]=='_'){end+=1;}
   if end>i+1{i=end;continue;}
  }
  out.push(chars[i]);i+=1;
 }
 out.split_whitespace().collect::<Vec<_>>().join(" ")
}
fn truncate_words_compat(value:&str,limit:usize)->String{
 let text=value.trim();
 let chars=text.chars().collect::<Vec<_>>();
 if chars.len()<=limit{return text.to_owned();}
 let prefix=chars.iter().take(limit).collect::<String>();
 let cut=prefix.rsplit_once(' ').map(|(left,_)|left).unwrap_or(&prefix)
  .trim_end_matches(|c:char|" ,.;:-".contains(c));
 if cut.is_empty(){prefix}else{cut.to_owned()}
}
fn clean_search_text(value:&str)->String{
 strip_emoji_text(value).chars().filter(|ch|!matches!(ch,'<'|'>'|'"'|'#')).collect::<String>()
  .split_whitespace().collect::<Vec<_>>().join(" ")
}
fn normalized_speaker(value:&str)->String{
 let speaker=value.trim().to_ascii_uppercase();
 if ["A","B","C","D","E","F"].contains(&speaker.as_str()){speaker}else{"A".into()}
}
fn reddit_handle(name:&str,prefix:&str)->String{
 let mut raw=name.trim();
 if let Some(rest)=raw.strip_prefix('/'){raw=rest;}
 if raw.as_bytes().get(1)==Some(&b'/')&&raw.as_bytes().first().is_some_and(|c|matches!(c.to_ascii_lowercase(),b'r'|b'u')){raw=&raw[2..];}
 let core=raw.split_whitespace().collect::<Vec<_>>().join("_").trim_matches(&['_','/'][..]).to_owned();
 let core=if core.is_empty(){"anonymous"}else{core.as_str()};
 format!("{prefix}{}",core.chars().take(22).collect::<String>())
}
fn first_emoji(value:&str)->String{
 let chars=value.chars().collect::<Vec<_>>();
 let start=chars.iter().position(|ch|{
  let n=*ch as u32;(0x1F000..=0x1FAFF).contains(&n)||(0x2600..=0x27BF).contains(&n)||(0x2B00..=0x2BFF).contains(&n)
 });
 let Some(index)=start else{return String::new();};
 let mut out=String::new();let mut joined=false;
 for ch in chars.into_iter().skip(index){
  let n=ch as u32;
  if out.is_empty()||(0xFE00..=0xFE0F).contains(&n)||ch=='\u{200D}'||(0x1F3FB..=0x1F3FF).contains(&n)||joined{
   out.push(ch);joined=ch=='\u{200D}';
  }else{break;}
 }
 out.trim_end_matches('\u{200D}').to_owned()
}
impl ScriptDocument {
    pub fn from_json(input: &str) -> Result<Self> {
        let mut value: Value = serde_json::from_str(input).context("script is not valid JSON")?;
        if let Some(scenes)=value.get_mut("scenes").and_then(Value::as_array_mut){
            for scene in scenes.iter_mut(){if let Some(line)=scene.as_str().map(str::to_owned){*scene=json!({"narration":line});}}
        }
        let mut doc: Self = serde_json::from_value(value).context("script does not match the supported script shape")?;
        doc.scenes.retain(|scene|!scene.narration.trim().is_empty()||!scene.dialogue.trim().is_empty());
        doc.validate()?; Ok(doc)
    }
    pub fn load(path: &Path) -> Result<Self> {
        Self::from_json(&fs::read_to_string(path).with_context(|| format!("cannot read {}", path.display()))?)
    }
    pub fn save_atomic(&self, path: &Path) -> Result<()> {
        self.validate()?;
        let parent = path.parent().unwrap_or_else(|| Path::new("."));
        fs::create_dir_all(parent)?;
        let tmp = path.with_extension("json.tmp");
        fs::write(&tmp, serde_json::to_vec_pretty(self)?)?;
        fs::rename(tmp, path)?;
        Ok(())
    }
    /// Apply the core Python normalize() contract without rejecting merely imperfect editorial output.
    pub fn normalize(&mut self,subject:&str,style:&str,language:&str,target_seconds:u32)->Result<()>{
        self.topic=if self.topic.trim().is_empty(){subject.trim().to_owned()}else{self.topic.trim().to_owned()};
        // An explicit requested format is authoritative. In auto mode, retain the
        // model-selected style from the prompt, but reject unknown labels.
        if style.eq_ignore_ascii_case("auto"){
            let candidate=self.style.trim().to_ascii_lowercase();
            self.style=if matches!(candidate.as_str(),"hybrid"|"story"|"fantasy"|"character_film"|"longform"|"long_form"|"mystery"|"adventure"|"comedy"|"dialogue"|"chat"|"reddit"|"gaming"|"facts"|"explainer"|"quiz"|"myth"|"listicle"|"motivational"|"news"|"whatif"){
                if candidate=="character_film"{"fantasy".into()}else if candidate=="long_form"{"longform".into()}else{candidate}
            }else{"story".into()};
        }else{let requested=style.trim().to_ascii_lowercase().replace('-',"_").replace(' ',"_");self.style=if requested=="character_film"{"fantasy".into()}else if requested=="long_form"{"longform".into()}else{requested};}
        self.language=language.to_owned();
        self.title=regex::Regex::new(r"(?u)#\w+").unwrap().replace_all(&strip_emoji_text(&self.title)," ").to_string().split_whitespace().collect::<Vec<_>>().join(" ")
            .chars().filter(|ch|!matches!(ch,'<'|'>'|'"'|'“'|'”')).collect::<String>().trim().trim_matches(['-','\'',':']).to_owned();
        self.title=truncate_words_compat(&self.title,90);
        if self.title.is_empty(){self.title=if subject.trim().is_empty(){"Untitled video".into()}else{truncate_words_compat(subject,90)};}
        self.hook_text=truncate_words_compat(&strip_emoji_text(&self.hook_text).chars().filter(|ch|!matches!(ch,'<'|'>'|'"'|'“'|'”')).collect::<String>(),48);
        if self.hook_text.is_empty(){self.hook_text=truncate_words_compat(&self.title,40);}
        self.description=clean_description_text(&self.description);
        self.category=self.category.to_ascii_lowercase();
        if !["education","science","entertainment","people","howto","news","gaming","autos","sports","travel","comedy","film","music","pets"].contains(&self.category.as_str()){self.category="education".into();}
        let mut cast=Vec::new();
        for name in self.cast.drain(..){
            let name=strip_emoji_text(&name).chars().filter(|ch|!matches!(ch,'<'|'>'|'"'|'{'|'}'|'['|']')).collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ");
            let name=truncate_words_compat(&name,24);
            if !name.is_empty(){cast.push(name);}
        }
        let defaults:Vec<&str>=match self.style.as_str(){"dialogue"=>vec!["Alex","Sam"],"chat"=>vec!["Unknown","Me"],"reddit"=>vec!["r/stories","u/throwaway"],"fantasy"=>vec!["Mira","Kael"],_=>Vec::new()};
        if matches!(self.style.as_str(),"dialogue"|"chat"|"fantasy"|"reddit"){
            if self.style=="fantasy"{let mut unique=std::collections::HashSet::new();cast.retain(|name|unique.insert(name.clone()));cast.truncate(6);}
            else{
                cast.truncate(2);
                while cast.len()<2{cast.push(defaults.get(cast.len()).copied().unwrap_or("Character").into());}
            }
            if self.style=="reddit"&&cast.len()>=2{cast=vec![reddit_handle(&cast[0],"r/"),reddit_handle(&cast[1],"u/")];}
        }else{cast.clear();}
        self.cast=cast;
        if let Some(score)=self.score.as_mut(){*score=(*score).min(100);}
        self.review.truncate(8);
        if let Some(score)=crate::script_doctor::rubric_score(&Value::Object(self.rubric.clone())){self.score=Some(score as u32);}
        let rubric_keys=["hook","curiosity","pacing","specificity","payoff","accuracy"];
        self.rubric.retain(|key,value|{
            if !rubric_keys.contains(&key.as_str()){return false;}
            let number=match value{
                Value::Number(n)=>n.as_i64().or_else(||n.as_f64().filter(|v|v.is_finite()).map(|v|v.trunc() as i64)),
                Value::Bool(value)=>Some(if *value{1}else{0}),
                _=>None
            };
            if let Some(number)=number{*value=json!(number.clamp(0,10));true}else{false}
        });
        let mut clean=Vec::new();
        for mut scene in self.scenes.drain(..){
            scene.narration=clean_narration_text(&scene.narration);
            scene.dialogue=clean_narration_text(&scene.dialogue);
            if self.style=="fantasy"&&!scene.dialogue.is_empty(){scene.narration=scene.dialogue.clone();}
            if scene.narration.is_empty()&&scene.dialogue.is_empty(){continue;}
            if scene.search_query.trim().is_empty(){scene.search_query=subject.to_owned();}
            scene.search_query=truncate_words_compat(&clean_search_text(&scene.search_query),60);
            let spoken=scene.narration.split_whitespace().chain(scene.dialogue.split_whitespace())
                .map(emphasis_key_compat).filter(|v|!v.is_empty()).collect::<std::collections::HashSet<_>>();
            let stop=["the","and","but","for","with","that","this","was","are","you","your","its","his","her","they","them","their","from","have","has","had","not","all","can","will","just","into"];
            let mut seen_emphasis=std::collections::HashSet::new();
            scene.emphasis=scene.emphasis.iter().flat_map(|v|v.split_whitespace()).map(|v|emphasis_key_compat(v))
                .filter(|v|!v.is_empty()&&v.chars().any(|ch|ch.is_alphanumeric()||ch=='_')&&!stop.contains(&v.as_str())&&spoken.contains(v)&&seen_emphasis.insert(v.clone())).take(3).collect();
            scene.emoji=first_emoji(&scene.emoji);
            if matches!(self.style.as_str(),"dialogue"|"chat"|"fantasy"){scene.speaker=normalized_speaker(&scene.speaker);}
            else{scene.speaker="A".into();}
            scene.visual_prompt=scene.visual_prompt.trim().to_owned();
            if scene.visual_prompt.is_empty(){scene.visual_prompt=scene.search_query.clone();}
            clean.push(scene);
        }
        self.scenes=clean;
        if self.style=="fantasy"{
            let mut used=self.scenes.iter().map(|scene|normalized_speaker(&scene.speaker)).collect::<Vec<_>>();
            used.sort();used.dedup();
            let original=self.cast.clone();let mut remap=std::collections::HashMap::new();let mut speaking_cast=Vec::new();
            for old in used{
                let index=old.chars().next().unwrap_or('A') as usize-'A' as usize;
                let name=original.get(index).cloned().unwrap_or_else(||format!("Character {old}"));
                let new_speaker=char::from(b'A'+speaking_cast.len().min(5) as u8).to_string();
                remap.insert(old,new_speaker);speaking_cast.push(name);
            }
            if speaking_cast.is_empty(){speaking_cast.push("Narrator".into());}
            self.cast=speaking_cast;
            let cast_names=self.cast.join(", ");
            for scene in &mut self.scenes{
                scene.speaker=remap.get(&scene.speaker).cloned().unwrap_or_else(||"A".into());
                let index=scene.speaker.chars().next().unwrap_or('A') as usize-'A' as usize;
                let speaker_name=self.cast.get(index).map(String::as_str).unwrap_or("Narrator");
                if !scene.visual_prompt.contains("CLOSED CAST / SHOT LOCK:"){
                    scene.visual_prompt.push_str(&format!("\n\nCLOSED CAST / SHOT LOCK: The only characters permitted anywhere in this film are these named speaking cast members: {cast_names}. This shot's active speaker is {speaker_name}; make this exact character the clear foreground subject with their face and mouth visible while their supplied line plays. A listener may appear only if they are another named speaking cast member. No unnamed extras, crowds, guards, villagers, passers-by, silhouettes, background faces, newly invented people or creatures, or silent recurring characters. Preserve each cast member's established face, hair, body, costume, colors and signature props across every appearance."));
                }
            }
        }
        anyhow::ensure!(!self.scenes.is_empty(),"script has no usable narration or dialogue");
        let limit=match self.style.as_str(){"longform"=>90,"fantasy"=>60,"chat"=>20,_=>16};
        while self.scenes.len()>limit{
            let pair=(0..self.scenes.len()-1).filter(|i|self.scenes[*i].speaker==self.scenes[*i+1].speaker)
                .min_by_key(|i|self.scenes[*i].narration.len()+self.scenes[*i+1].narration.len());
            let Some(i)=pair else{break;};
            let next=self.scenes.remove(i+1);
            let first=&mut self.scenes[i];
            if !next.narration.is_empty(){if !first.narration.is_empty(){first.narration.push(' ');}first.narration.push_str(&next.narration);}
            if !next.dialogue.is_empty(){if !first.dialogue.is_empty(){first.dialogue.push(' ');}first.dialogue.push_str(&next.dialogue);}
            let mut query_parts=Vec::new();
            for part in [&first.search_query,&next.search_query]{
                let part=part.trim().trim_end_matches([' ',',',';']);
                if !part.is_empty()&&!query_parts.iter().any(|v:&String|v.to_lowercase()==part.to_lowercase()){query_parts.push(part.to_owned());}
            }
            first.search_query=truncate_words_compat(&query_parts.join(" "),12);
            if first.search_query.is_empty(){first.search_query=subject.to_owned();}
            let prompt_parts=[first.visual_prompt.trim(),next.visual_prompt.trim()].into_iter().filter(|v|!v.is_empty()).map(str::to_owned).collect::<Vec<_>>();
            if prompt_parts.len()>1&&prompt_parts[0].to_lowercase()!=prompt_parts[1].to_lowercase(){
                first.visual_prompt=format!("A coherent documentary shot connecting {} with {}. Keep both subjects visually clear; natural lighting, clear composition, vertical framing, no text.",prompt_parts[0].trim_end_matches('.'),prompt_parts[1].trim_end_matches('.'));
            }else if let Some(prompt)=prompt_parts.first(){first.visual_prompt=prompt.clone();}
            for word in next.emphasis{if first.emphasis.len()<3&&!first.emphasis.contains(&word){first.emphasis.push(word);}}
            if first.emoji.is_empty(){first.emoji=next.emoji;}
        }
        let duration=target_seconds.max(1) as f64/self.scenes.len() as f64;
        for scene in &mut self.scenes{if scene.duration.is_none(){scene.duration=Some(duration);}}
        let supplied_total=self.scenes.iter().map(|scene|scene.duration.unwrap_or(duration).max(0.0)).sum::<f64>();
        if supplied_total>0.0{
            let scale=target_seconds.max(1) as f64/supplied_total;
            for scene in &mut self.scenes{scene.duration=Some((scene.duration.unwrap_or(duration)*scale).max(0.15));}
        }
        let mut tags=Vec::new();let mut seen=std::collections::HashSet::new();let mut tag_total=0usize;
        let mut tag_candidates=self.tags.drain(..).collect::<Vec<_>>();
        tag_candidates.push(subject.to_owned());
        if self.style!="longform"{tag_candidates.push("shorts".into());}
        for tag in tag_candidates{
            let clean=strip_emoji_text(&tag).chars().filter(|ch|!matches!(ch,'<'|'>'|'#'|'"')).collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ")
                .to_string();
            let clean=truncate_words_compat(&clean,60);
            let cost=clean.chars().count()+if clean.contains(' '){3}else{1};
            if !clean.is_empty()&&seen.insert(clean.to_lowercase())&&tag_total+cost<=450{
                tag_total+=cost;tags.push(clean);
            }
        }
        self.tags=tags;
        let mut hashtags=Vec::new();let mut seen_hash=std::collections::HashSet::new();
        if self.style!="longform"{hashtags.push("#shorts".to_owned());seen_hash.insert("#shorts".to_owned());}
        for tag in self.hashtags.drain(..){
            let word=tag.trim().trim_start_matches('#').chars().filter(|ch|ch.is_alphanumeric()||*ch=='_').collect::<String>();
            if self.style=="longform"&&word.eq_ignore_ascii_case("shorts"){continue;}
            if !word.is_empty()&&seen_hash.insert(format!("#{}",word.to_lowercase())){hashtags.push(format!("#{word}"));}
            if hashtags.len()>=6{break;}
        }
        if hashtags.len()<6{
            for word in format!("{} {}",subject,self.topic).split_whitespace().filter(|w|w.chars().count()>=4&&!["with","from","that","this","about","your","have","what","when"].contains(&w.to_ascii_lowercase().as_str())){
                let tag=format!("#{}",word.chars().filter(|ch|ch.is_alphanumeric()).collect::<String>());
                if tag.len()>1&&seen_hash.insert(tag.to_lowercase()){hashtags.push(tag);}
                if hashtags.len()>=6{break;}
            }
        }
        for fallback in ["#learnsomething","#didyouknow","#interestingfacts","#explained"]{
            if hashtags.len()>=6{break;}
            if self.style!="longform"&&seen_hash.insert(fallback.to_owned()){hashtags.push(fallback.into());}
        }
        self.hashtags=hashtags;
        self.validate()
    }
    pub fn validate(&self) -> Result<()> {
        if self.scenes.is_empty() { bail!("script must contain at least one scene"); }
        if self.scenes.len() > 1000 { bail!("script contains too many scenes"); }
        for (i, scene) in self.scenes.iter().enumerate() {
            if scene.narration.trim().is_empty() && scene.dialogue.trim().is_empty() {
                bail!("scene {} has no narration or dialogue", i + 1);
            }
            if scene.duration.is_some_and(|d| !d.is_finite() || d < 0.0) {
                bail!("scene {} has an invalid duration", i + 1);
            }
        }
        Ok(())
    }
    pub fn narration_text(&self) -> String {
        self.scenes.iter().map(|s| if s.dialogue.is_empty() { s.narration.as_str() } else { s.dialogue.as_str() })
            .filter(|s| !s.trim().is_empty()).collect::<Vec<_>>().join(" ")
    }
}
#[cfg(test)] mod normalization_edge_parity_tests{use super::*;#[test]fn unmatched_bracket_is_preserved(){assert_eq!(clean_narration_text("Keep [this open"),"Keep [this open");}
#[test]fn merge_query_deduplicates_exact_case_insensitive_parts(){let parts=vec!["art".to_owned(),"cartoon".to_owned()];assert_eq!(truncate_words_compat(&parts.join(" "),12),"art cartoon");}
}
#[cfg(test)] mod emoji_range_parity_tests{use super::*;#[test]fn strip_ranges_match_python_emoji_regex(){
 assert_eq!(strip_emoji_text("arrow ← plus ➕ smile 😀"),"arrow  plus  smile ");
 assert_eq!(strip_emoji_text("skin 🏽 keycap ️⃣"),"skin 🏽 keycap ⃣");
}}
#[cfg(test)] mod narration_edge_parity_tests{use super::*;#[test]fn emphasis_keeps_internal_hyphens_and_underscores(){assert_eq!(emphasis_key_compat("—Well-known!"),"well-known");assert_eq!(emphasis_key_compat("_hidden_"),"_hidden_");}
#[test]fn bare_hash_is_not_removed_as_a_hashtag(){assert_eq!(clean_narration_text("C# is a language"),"C# is a language");}
#[test]fn only_numbered_scene_labels_are_removed(){assert_eq!(clean_narration_text("Scene 12: Hello there"),"Hello there");assert_eq!(clean_narration_text("Scene setting: Hello there"),"Scene setting: Hello there");}}
#[cfg(test)] mod truncate_parity_tests{use super::*;#[test]fn truncates_by_characters_on_word_boundaries(){
 assert_eq!(truncate_words_compat("one two three four",9),"one two");
 assert_eq!(truncate_words_compat("supercalifragilistic",5),"super");
 assert_eq!(truncate_words_compat("one two three",30),"one two three");
 assert_eq!(truncate_words_compat("one two, three!!!",8),"one");
}}
#[cfg(test)] mod tests {
 use super::*;
 #[test] fn normalize_restores_python_metadata_and_tag_contract(){
  let mut d=ScriptDocument::from_json(r##"{"title":"#shorts \"A <Great> Title\"","hook_text":"","topic":"Ocean Animals","category":"not-a-category","tags":["ocean facts"],"hashtags":["#ocean"],"scenes":[{"narration":"The ocean is HUGE and blue.","emphasis":["HUGE","notspoken","HUGE"]}]}"##).unwrap();
  d.normalize("Ocean Animals","hybrid","en",40).unwrap();
  assert_eq!(d.title,"A Great Title");
  assert_eq!(d.hook_text,"A Great Title");
  assert_eq!(d.category,"education");
  assert_eq!(d.scenes[0].emphasis,vec!["huge"]);
  assert!(d.tags.iter().any(|v|v=="Ocean Animals"));
  assert!(d.tags.iter().any(|v|v=="shorts"));
  assert!(d.hashtags.iter().any(|v|v=="#shorts"));
 }
 #[test] fn speaker_normalization_requires_an_exact_python_enum_value(){
 assert_eq!(normalized_speaker("b"),"B");assert_eq!(normalized_speaker("B extra"),"A");assert_eq!(normalized_speaker("speaker C"),"A");
}
#[test] fn description_hashtag_cleanup_matches_python_word_boundary(){
  assert_eq!(clean_description_text("Facts #science and C#Sharp are useful"),"Facts and C#Sharp are useful");
 }
 #[test] fn strips_the_full_python_emoji_ranges_from_spoken_text(){
  assert_eq!(strip_emoji_text("Plus ➕ and star ⭐ and brain 🧠"),"Plus  and star  and brain ");
 }
 #[test] fn accepts_python_string_or_list_shapes_and_coerces_scalar_fields(){
  let mut d=ScriptDocument::from_json(r##"{"title":42,"hashtags":"#ocean","cast":[1,"Mira"],"scenes":[{"narration":99,"speaker":2,"search_query":false,"emphasis":"99","image_prompt":17}]}"##).unwrap();
  d.normalize("topic","reddit","en",40).unwrap();
  assert_eq!(d.title,"42");
  assert_eq!(d.scenes[0].narration,"99");
  assert_eq!(d.scenes[0].speaker,"A");
  assert_eq!(d.scenes[0].emphasis,vec!["99"]);
  assert_eq!(d.scenes[0].visual_prompt,"17");
 }
 #[test] fn accepts_python_numeric_script_scores(){
  let d=ScriptDocument::from_json(r#"{"score":82.7,"scenes":[{"narration":"A line"}]}"#).unwrap();
  assert_eq!(d.score,Some(82));
  let d=ScriptDocument::from_json(r#"{"score":"not a score","scenes":[{"narration":"A line"}]}"#).unwrap();
  assert_eq!(d.score,None);
 }
 #[test] fn preserves_unknown_metadata() {
  let d=ScriptDocument::from_json(r#"{"title":"x","scenes":[{"narration":"hello","new_field":7}],"custom":{"x":1}}"#).unwrap();
  assert_eq!(d.scenes[0].extra["new_field"],7);
  assert_eq!(d.extra["custom"]["x"],1);
 }
 #[test] fn rejects_empty_scenes(){assert!(ScriptDocument::from_json(r#"{"scenes":[]}"#).is_err());}
 #[test] fn normalizes_python_image_prompt_and_missing_visual_fields(){
  let mut d=ScriptDocument::from_json(r#"{"title":"Test","scenes":[{"narration":"A very clear narrated scene.","image_prompt":"A person opens a red door in a dark hallway."}]}"#).unwrap();
  assert_eq!(d.scenes[0].visual_prompt,"A person opens a red door in a dark hallway.");
  d.normalize("test subject","hybrid","en",40).unwrap();
  assert!(!d.scenes[0].search_query.is_empty());assert!(d.scenes[0].duration.is_some());
 }
 #[test] fn accepts_string_scenes(){
  let mut d=ScriptDocument::from_json(r#"{"scenes":["A spoken line"]}"#).unwrap();
  d.normalize("topic","hybrid","en",30).unwrap();assert_eq!(d.scenes[0].narration,"A spoken line");
 }
 #[test] fn reddit_handles_match_case_insensitive_python_cleanup(){
  assert_eq!(reddit_handle("/R/confessions","r/"),"r/confessions");
  assert_eq!(reddit_handle("U/Throw Away","u/"),"u/Throw_Away");
  assert_eq!(reddit_handle("///","r/"),"r/anonymous");
 }
 #[test] fn character_film_uses_dialogue_as_spoken_track_not_narrator_voiceover(){
  let mut d=ScriptDocument::from_json(r#"{"title":"The escape","cast":["Mira"],"scenes":[{"narration":"A narrator explains that Mira is afraid.","dialogue":"Mira: We have to leave now.","speaker":"A"}]}"#).unwrap();
  d.normalize("The escape","fantasy","en",40).unwrap();
  assert_eq!(d.scenes[0].narration,"Mira: We have to leave now.");
  assert_eq!(d.narration_text(),"Mira: We have to leave now.");
 }
 #[test] fn long_form_style_alias_normalizes_to_longform(){
  let mut d=ScriptDocument::from_json(r#"{"title":"A long journey","scenes":[{"narration":"The journey begins."}]}"#).unwrap();
  d.normalize("A long journey","Long-Form","en",360).unwrap();
  assert_eq!(d.style,"longform");
 }
 #[test] fn character_film_alias_uses_fantasy_continuity_rules(){
  let mut d=ScriptDocument::from_json(r#"{"title":"The voyage","cast":["Mira","Kael"],"scenes":[{"speaker":"B","narration":"The explorer opens the ancient gate."}]}"#).unwrap();
  d.normalize("The voyage","character_film","en",40).unwrap();
  assert_eq!(d.style,"fantasy");
  assert!(d.scenes[0].visual_prompt.contains("CLOSED CAST / SHOT LOCK:"));
 }
 #[test] fn reddit_is_card_style_not_multi_speaker_and_metadata_is_cleaned(){
  let mut d=ScriptDocument::from_json(r##"{"title":"A 🧠 test #shorts","description":"A useful 🧠 fact #shorts and #science.","tags":["🧠 brain facts"],"scenes":[{"speaker":"B","narration":"A person posts a strange story."}]}"##).unwrap();
  d.normalize("topic","reddit","en",40).unwrap();
  assert_eq!(d.scenes[0].speaker,"A");
  assert!(!d.title.contains("#shorts")&&!d.title.contains("🧠"));
  assert!(!d.description.contains("#shorts")&&!d.description.contains("🧠"));
  assert!(!d.tags[0].contains("🧠"));
 }
 #[test] fn preserves_emphasis_and_scene_emoji(){
  let mut d=ScriptDocument::from_json(r#"{"scenes":[{"narration":"This is absolutely HUGE.","emphasis":["HUGE","HUGE"],"emoji":"🔥"}]}"#).unwrap();
  d.normalize("topic","hybrid","en",30).unwrap();assert_eq!(d.scenes[0].emphasis,vec!["huge"]);assert_eq!(d.scenes[0].emoji,"🔥");
 }
}
