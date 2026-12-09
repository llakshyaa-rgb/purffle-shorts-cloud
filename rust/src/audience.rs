//! Conservative YouTube Made-for-Kids classification. Ambiguity remains None.
use regex::Regex;
use serde_json::Value;
use std::sync::OnceLock;
fn pattern() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?i)\b(?:made\s+for\s+kids|for\s+(?:young\s+)?children|for\s+kids|kids?\s+(?:learning|education|educational|science|facts|stories)|children['’]?s\s+(?:education|learning|stories|content)|preschool(?:ers)?|pre-school|toddlers?|kindergarten|nursery\s+(?:rhymes|learning)|learn\s+(?:the\s+)?(?:abc|alphabet|numbers|counting|colou?rs)\s+for\s+kids|abc(?:s|['’]s)?\s+for\s+kids|nursery\s+rhymes)\b").expect("valid audience regex"))
}
pub fn classify_made_for_kids(title: &str, description: &str, script: Option<&Value>) -> Option<bool> {
    let mut text = format!("{title} {description}");
    if let Some(value) = script {
        for key in ["title","topic","description","audience","style","format"] {
            if let Some(s) = value.get(key).and_then(Value::as_str) { text.push(' '); text.push_str(s); }
        }
        if let Some(scenes) = value.get("scenes").and_then(Value::as_array) {
            for scene in scenes {
                for key in ["narration","text","visual_prompt","dialogue"] {
                    if let Some(s) = scene.get(key).and_then(Value::as_str) { text.push(' '); text.push_str(s); }
                }
            }
        }
    }
    if pattern().is_match(&text) { Some(true) } else { None }
}
#[cfg(test)] mod tests {
 use super::*;
 #[test] fn explicit_kids_signal_is_true(){assert_eq!(classify_made_for_kids("ABC learning for kids","",None),Some(true));}
 #[test] fn generic_fantasy_is_ambiguous(){assert_eq!(classify_made_for_kids("Fantasy facts","",None),None);}
}
