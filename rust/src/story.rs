//! Stable, forward-compatible story/script data model for all Purffle formats.
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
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
    #[serde(default)] pub search_query: String,
    #[serde(default)] pub visual_prompt: String,
    #[serde(default)] pub duration: Option<f64>,
    #[serde(flatten)] pub extra: Map<String, Value>,
}
impl ScriptDocument {
    pub fn from_json(input: &str) -> Result<Self> {
        let value: Value = serde_json::from_str(input).context("script is not valid JSON")?;
        let doc: Self = serde_json::from_value(value).context("script does not match the supported script shape")?;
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
}
