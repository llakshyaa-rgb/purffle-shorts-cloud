use serde::Serialize;

pub const SCHNELL: &str = "@cf/black-forest-labs/flux-1-schnell";
pub const KLEIN_4B: &str = "@cf/black-forest-labs/flux-2-klein-4b";
pub const DEV: &str = "@cf/black-forest-labs/flux-2-dev";

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum VisualComplexity { Simple, Standard, Hero }

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct ImageDecision {
    pub model: String,
    pub complexity: VisualComplexity,
    pub reason: String,
}

pub fn choose_model(prompt: &str, configured: &str) -> ImageDecision {
    if configured != "auto" {
        return ImageDecision { model: configured.to_owned(), complexity: VisualComplexity::Standard, reason: "explicit configuration".into() };
    }
    let p = prompt.to_ascii_lowercase();
    let hero = [
        "opening hook frame", "hero shot", "reusable character:", "character close-up",
        "intricate", "complex action", "cinematic key art", "main character",
        "high-detail", "high detail", "character consistency",
    ].iter().any(|needle| p.contains(needle));
    let simple = [
        "simple background", "minimal background", "flat illustration", "simple icon",
        "diagram", "symbolic visual", "abstract texture", "plain backdrop",
    ].iter().any(|needle| p.contains(needle));

    if hero {
        ImageDecision { model: DEV.into(), complexity: VisualComplexity::Hero, reason: "high visual complexity or hero frame".into() }
    } else if simple {
        ImageDecision { model: SCHNELL.into(), complexity: VisualComplexity::Simple, reason: "simple or graphic visual".into() }
    } else {
        ImageDecision { model: KLEIN_4B.into(), complexity: VisualComplexity::Standard, reason: "balanced default for normal scenes".into() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn routes_hero_to_dev() { assert_eq!(choose_model("cinematic hero shot", "auto").model, DEV); }
    #[test] fn routes_diagram_to_schnell() { assert_eq!(choose_model("clean educational diagram", "auto").model, SCHNELL); }
    #[test] fn routes_normal_scene_to_klein() { assert_eq!(choose_model("a forest village at dawn", "auto").model, KLEIN_4B); }
    #[test] fn respects_explicit_override() { assert_eq!(choose_model("hero shot", SCHNELL).model, SCHNELL); }
}
