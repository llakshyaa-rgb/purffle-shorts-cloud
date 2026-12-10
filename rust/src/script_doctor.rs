//! Non-blocking script lint and rubric helpers ported from Python script.py.
use crate::story::ScriptDocument;
use serde_json::{json,Value};
use std::collections::HashSet;

const RUBRIC:&[(&str,f64)]=&[
 ("hook",0.30),("curiosity",0.15),("pacing",0.15),("specificity",0.15),("payoff",0.15),("accuracy",0.10),
];
fn words(s:&str)->Vec<String>{s.to_lowercase().split(|c:char|!c.is_alphanumeric()&&c!='\'').filter(|v|v.chars().count()>2).map(str::to_owned).collect()}
fn overlap(a:&HashSet<String>,b:&HashSet<String>)->f64{if a.is_empty()||b.is_empty(){return 1.0;}a.intersection(b).count() as f64/a.len().min(b.len()) as f64}

/// Concrete, advisory-only checks. Nothing here blocks a usable script or forces a rewrite.
pub fn lint(script:&ScriptDocument,target_seconds:u32)->Vec<String>{
 let mut out=Vec::new();if script.scenes.is_empty(){return out;}
 let language=script.language.split('-').next().unwrap_or("en");
 let first=&script.scenes[0].narration;let hook_words=first.split_whitespace().count();
 if !matches!(script.style.as_str(),"chat"|"dialogue"|"fantasy")&&hook_words>16{
  out.push(format!("The opening scene has {hook_words} words; consider tightening the first spoken sentence."));
 }
 if language=="en"&&["hi ","hey ","hello ","welcome","in this video","today we're","today we are"].iter().any(|v|first.trim().to_lowercase().starts_with(v)){
  out.push("The hook opens with a greeting or generic intro; consider starting closer to the subject.".into());
 }
 let total=script.narration_text().split_whitespace().count();
 let expected=(target_seconds.max(1) as f64*3.8).round() as usize;
 let scene_cap=match script.style.as_str(){"longform"=>90,"fantasy"=>60,"chat"=>20,_=>16};
 let ideal=match script.style.as_str(){"longform"=>(target_seconds as f64/8.0).round() as usize,"chat"=>(target_seconds as f64/2.8).round() as usize,_=>(target_seconds as f64/3.5).round() as usize}.clamp(3,scene_cap);
 let min_scenes=ideal.saturating_sub(2).max(3);let max_scenes=(ideal+3).min(scene_cap);
 if script.scenes.len()<min_scenes||script.scenes.len()>max_scenes{
  out.push(format!("{} scenes for this runtime; about {ideal} distinct visual beats is a useful target, not a hard limit.",script.scenes.len()));
 }
 if script.style=="chat"&&script.scenes.iter().any(|s|s.narration.split_whitespace().count().max(s.dialogue.split_whitespace().count())>18){
  out.push("A chat message exceeds the 18-word guideline; split it into natural messages where useful.".into());
 }
 if script.style=="dialogue"&&script.scenes.windows(2).any(|pair|pair[0].speaker==pair[1].speaker){
  out.push("Dialogue scenes do not alternate speakers consistently; check the conversation turn-taking.".into());
 }
 if script.style=="fantasy"&&script.scenes.iter().any(|s|!s.narration.trim().is_empty()){
  out.push("Character Film contains narration; convert it to visible character dialogue or a silent visual beat.".into());
 }
 if script.style=="reddit"&&script.scenes.first().is_some_and(|s|s.narration.split_whitespace().count()>16){
  out.push("The Reddit-style opening post title exceeds 16 words; shorten the first scene.".into());
 }
 if expected>0&&total.abs_diff(expected)>expected/4{
  out.push(format!("About {total} spoken words for a {target_seconds}-second video; roughly {expected} is a useful pacing estimate, not a hard limit."));
 }
 if script.scenes.len()>1{
  let queries=script.scenes.iter().map(|s|s.search_query.to_lowercase().split_whitespace().collect::<Vec<_>>().join(" ")).collect::<Vec<_>>();
  for i in 1..queries.len(){if !queries[i].is_empty()&&queries[i]==queries[i-1]{out.push(format!("Scenes {i} and {} reuse the same visual search; vary the shot when the narrated beat changes.",i+1));break;}}
  for (i,s) in script.scenes.iter().enumerate(){
   if s.search_query.split_whitespace().count()<2{out.push(format!("Scene {} has a vague visual search; use two to five concrete words.",i+1));break;}
   if s.visual_prompt.split_whitespace().count()<5{out.push(format!("Scene {} has an underspecified visual prompt; describe a concrete subject, action and shot.",i+1));break;}
  }
 }
 let title=words(&script.title).into_iter().collect::<HashSet<_>>();
 let opening=words(first).into_iter().collect::<HashSet<_>>();
 if title.len()>=3&&opening.len()>=2&&overlap(&title,&opening)<0.2{
  out.push("The title and spoken opening may promise different subjects; align the first line with the title.".into());
 }
 let last=script.scenes.last().map(|s|s.narration.as_str()).unwrap_or("").trim().to_lowercase();
 if last.split_whitespace().count()<=12&&["follow","subscribe","comment","like","share"].iter().any(|w|last.contains(w)){
  out.push("The final beat leans on a call to action; consider ending on the answer or story payoff instead.".into());
 }
 if matches!(script.style.as_str(),"story"|"reddit"|"chat")&&["just in case","for some reason"].iter().any(|v|last.contains(v)){
  out.push("The ending may leave a vague dangling implication; explain what the character fears and why, or end on the actual consequence.".into());
 }
 let mut seen=HashSet::new();
 for (i,s) in script.scenes.iter().enumerate(){
  let line=s.narration.to_lowercase().split_whitespace().collect::<Vec<_>>().join(" ");
  if !line.is_empty()&&!seen.insert(line){out.push(format!("Scene {} repeats narration already used elsewhere; remove the duplicate beat.",i+1));break;}
 }
 if matches!(script.style.as_str(),"facts"|"listicle"|"myth"|"news"|"explainer"|"quiz")&&!script.narration_text().chars().any(|c|c.is_ascii_digit()){
  out.push("No concrete number appears in the script; a precise figure can help when it is relevant and verified, but is not mandatory.".into());
 }
 out.truncate(12);out
}

/// Weighted 0–100 score; absent dimensions count as average, matching Python's rubric semantics.
pub fn rubric_score(rubric:&Value)->Option<u8>{
 let object=rubric.as_object()?;let mut total=0.0;
 for (key,weight) in RUBRIC{
  let value=object.get(*key)?.as_f64()?.clamp(0.0,10.0);
  total+=*weight*value;
 }
 Some((total*10.0).round().clamp(0.0,100.0) as u8)
}

pub fn attach_lint(script:&mut ScriptDocument,target_seconds:u32)->Vec<String>{
 let checks=lint(script,target_seconds);
 if !checks.is_empty(){script.extra.insert("script_lint".into(),json!(checks));}
 checks
}
#[cfg(test)]mod tests{
 use super::*;
 #[test]fn rubric_uses_python_weighted_six_dimension_score(){let value=json!({"hook":10.0,"curiosity":10.0,"pacing":10.0,"specificity":10.0,"payoff":10.0,"accuracy":10.0});assert_eq!(rubric_score(&value),Some(100));}
 #[test]fn lint_is_advisory_and_finds_repeated_visuals(){let mut s=ScriptDocument::default();s.title="Why birds migrate".into();s.style="facts".into();s.language="en".into();s.scenes=vec![crate::story::Scene{narration:"Birds travel across continents each season.".into(),search_query:"birds migration".into(),visual_prompt:"A flock of birds over a wide landscape".into(),..Default::default()},crate::story::Scene{narration:"They follow changing weather and food.".into(),search_query:"birds migration".into(),visual_prompt:"A flock of birds over a wide landscape".into(),..Default::default()}];assert!(lint(&s,40).iter().any(|v|v.contains("same visual search")));}
}
