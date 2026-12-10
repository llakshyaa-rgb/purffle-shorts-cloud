//! Stable, forward-compatible story/script data model for all Purffle formats.
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::{fs, path::Path};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ScriptDocument {
    #[serde(default)] pub title: String,
    #[serde(default)] pub topic: String,
    #[serde(default)] pub style: String,
    #[serde(default)] pub language: String,
    #[serde(default)] pub description: String,
    #[serde(default)] pub hashtags: Vec<String>,
    #[serde(default)] pub tags: Vec<String>,
    #[serde(default)] pub scenes: Vec<Scene>,
    #[serde(flatten)] pub extra: Map<String, Value>,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Scene {
    #[serde(default)] pub narration: String,
    #[serde(default)] pub dialogue: String,
    #[serde(default)] pub speaker: String,
    #[serde(default)] pub emphasis: Vec<String>,
    #[serde(default)] pub emoji: String,
    #[serde(default)] pub search_query: String,
    #[serde(default,alias="image_prompt")] pub visual_prompt: String,
    #[serde(default)] pub duration: Option<f64>,
    #[serde(flatten)] pub extra: Map<String, Value>,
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
        if self.topic.trim().is_empty(){self.topic=subject.trim().to_owned();}
        if self.style.trim().is_empty(){self.style=style.to_owned();}
        if self.language.trim().is_empty(){self.language=language.to_owned();}
        self.title=self.title.trim().trim_matches(['-','\'',':']).chars().take(90).collect();
        if self.title.is_empty(){self.title=if subject.trim().is_empty(){"Untitled video".into()}else{subject.trim().chars().take(90).collect()};}
        self.description=self.description.trim().to_owned();
        let mut clean=Vec::new();
        for mut scene in self.scenes.drain(..){
            scene.narration=scene.narration.split_whitespace().collect::<Vec<_>>().join(" ");
            scene.dialogue=scene.dialogue.split_whitespace().collect::<Vec<_>>().join(" ");
            if scene.narration.is_empty()&&scene.dialogue.is_empty(){continue;}
            if scene.search_query.trim().is_empty(){
                let source=if scene.narration.is_empty(){&scene.dialogue}else{&scene.narration};
                scene.search_query=source.split_whitespace().filter(|w|w.chars().count()>2)
                    .take(6).collect::<Vec<_>>().join(" ");
                if scene.search_query.is_empty(){scene.search_query=self.topic.clone();}
            }
            scene.search_query=scene.search_query.split_whitespace().take(12).collect::<Vec<_>>().join(" ");
            let mut seen_emphasis=std::collections::HashSet::new();
            scene.emphasis=scene.emphasis.iter().map(|v|v.trim().to_lowercase()).filter(|v|!v.is_empty()&&seen_emphasis.insert(v.clone())).collect();
            scene.emoji=scene.emoji.trim().chars().take(8).collect();
            if scene.visual_prompt.trim().is_empty(){
                scene.visual_prompt=format!("A clear, specific cinematic shot showing {} in a relevant real-world setting, vertical composition, no text.",scene.search_query);
            }
            clean.push(scene);
        }
        self.scenes=clean;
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
            if !next.search_query.is_empty()&&!first.search_query.to_lowercase().contains(&next.search_query.to_lowercase()){
                first.search_query=format!("{} {}",first.search_query,next.search_query).split_whitespace().take(12).collect::<Vec<_>>().join(" ");
            }
            if !next.visual_prompt.is_empty()&&!first.visual_prompt.to_lowercase().contains(&next.visual_prompt.to_lowercase()){
                first.visual_prompt=format!("A coherent documentary shot connecting {} with {}; keep both subjects clear, vertical framing, no text.",first.visual_prompt.trim_end_matches('.'),next.visual_prompt.trim_end_matches('.'));
            }
        }
        let duration=target_seconds.max(1) as f64/self.scenes.len() as f64;
        for scene in &mut self.scenes{if scene.duration.is_none(){scene.duration=Some(duration);}}
        let supplied_total=self.scenes.iter().map(|scene|scene.duration.unwrap_or(duration).max(0.0)).sum::<f64>();
        if supplied_total>0.0{
            let scale=target_seconds.max(1) as f64/supplied_total;
            for scene in &mut self.scenes{scene.duration=Some((scene.duration.unwrap_or(duration)*scale).max(0.15));}
        }
        let mut tags=Vec::new();let mut seen=std::collections::HashSet::new();
        for tag in self.tags.drain(..){
            let clean=tag.chars().filter(|c|!matches!(c,'<'|'>'|'#')).collect::<String>().trim().to_owned();
            if !clean.is_empty()&&seen.insert(clean.to_lowercase())&&tags.iter().map(|s:&String|s.len()+1).sum::<usize>()+clean.len()<=450{tags.push(clean);}
        }
        if tags.is_empty()&&!self.topic.is_empty(){tags.push(self.topic.chars().take(60).collect());}
        self.tags=tags;
        let mut hashtags=Vec::new();let mut seen_hash=std::collections::HashSet::new();
        if self.style!="longform"{hashtags.push("#shorts".to_owned());seen_hash.insert("#shorts".to_owned());}
        for tag in self.hashtags.drain(..){
            let word=tag.trim().trim_start_matches('#').chars().filter(|c|c.is_alphanumeric()||*c=='_').collect::<String>();
            if !word.is_empty()&&seen_hash.insert(format!("#{}",word.to_lowercase())){hashtags.push(format!("#{word}"));}
            if hashtags.len()>=6{break;}
        }
        if hashtags.len()<6{for word in self.topic.split_whitespace().filter(|w|w.chars().count()>=4){let tag=format!("#{}",word.chars().filter(|c|c.is_alphanumeric()).collect::<String>());if tag.len()>1&&seen_hash.insert(tag.to_lowercase()){hashtags.push(tag);}if hashtags.len()>=6{break;}}}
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
#[cfg(test)] mod tests {
 use super::*;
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
 #[test] fn preserves_emphasis_and_scene_emoji(){
  let mut d=ScriptDocument::from_json(r#"{"scenes":[{"narration":"This is absolutely HUGE.","emphasis":["HUGE","HUGE"],"emoji":"🔥"}]}"#).unwrap();
  d.normalize("topic","hybrid","en",30).unwrap();assert_eq!(d.scenes[0].emphasis,vec!["huge"]);assert_eq!(d.scenes[0].emoji,"🔥");
 }
}
