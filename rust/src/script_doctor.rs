//! Non-blocking script lint and rubric helpers ported from Python script.py.
use crate::story::ScriptDocument;
use serde_json::{json,Value};
use std::collections::HashSet;

const RUBRIC:&[(&str,f64)]=&[
 ("hook",0.30),("curiosity",0.15),("pacing",0.15),("specificity",0.15),("payoff",0.15),("accuracy",0.10),
];
fn words(s:&str)->Vec<String>{s.to_lowercase().split(|c:char|!c.is_alphanumeric()&&c!='\'').filter(|v|v.chars().count()>2).map(str::to_owned).collect()}
fn overlap(a:&HashSet<String>,b:&HashSet<String>)->f64{if a.is_empty()||b.is_empty(){return 1.0;}a.intersection(b).count() as f64/a.len().min(b.len()) as f64}


fn ascii_words(value:&str)->Vec<String>{
 value.to_ascii_lowercase().split(|c:char|!c.is_ascii_alphanumeric()&&c!='\'')
  .filter(|v|!v.is_empty()).map(str::to_owned).collect()
}
fn content_words(value:&str)->HashSet<String>{
 const COMMON:&[&str]=&["about","after","again","and","are","all","because","before","being","but","can","could","every","first","for","from","had","has","have","her","his","into","its","just","not","other","really","still","that","the","their","them","there","these","they","thing","things","this","those","was","were","what","where","which","while","will","with","would","you","your"];
 ascii_words(value).into_iter().filter(|w|w.len()>3&&!COMMON.contains(&w.as_str())).collect()
}
fn contains_word(text:&str,needle:&str)->bool{
 let padded=format!(" {} ",text.to_ascii_lowercase().split(|c:char|!c.is_ascii_alphanumeric()).filter(|v|!v.is_empty()).collect::<Vec<_>>().join(" "));
 padded.contains(&format!(" {} ",needle))
}
fn echo_root(word:&str)->String{
 if word.len()>6&&word.ends_with("ing"){word[..word.len()-3].to_owned()}
 else if word.len()>5&&word.ends_with("es"){word[..word.len()-2].to_owned()}
 else if word.len()>4&&word.ends_with('s'){word[..word.len()-1].to_owned()}
 else if word.len()>5&&word.ends_with("ed"){word[..word.len()-2].to_owned()}
 else{word.to_owned()}
}
fn contains_python_number(value:&str)->bool{
 if value.chars().any(char::is_numeric){return true;}
 const NUMBERS:&[&str]=&["one","two","three","four","five","six","seven","eight","nine","ten","eleven","twelve","thirteen","fourteen","fifteen","sixteen","seventeen","eighteen","nineteen","twenty","thirty","forty","fifty","sixty","seventy","eighty","ninety","hundred","thousand","million","billion","trillion","half","twice","dozen","percent"];
 ascii_words(value).iter().any(|word|NUMBERS.contains(&word.as_str()))
}
fn contains_python_cta(value:&str)->bool{
 let words=ascii_words(value);let padded=format!(" {} ",words.join(" "));
 ["follow","comment","subscribe","share","like","save","tell me","let me know","which one","would you"]
  .iter().any(|phrase|padded.contains(&format!(" {} ",phrase)))
}
fn opens_with_python_greeting(value:&str)->bool{
 let text=value.trim().to_lowercase();
 for prefix in ["hi","hey","hello","welcome","what's up","whats up","in this video","today we","today i","let's talk","lets talk"]{
  if let Some(rest)=text.strip_prefix(prefix){
   if rest.chars().next().map_or(true,|ch|!ch.is_alphanumeric()&&ch!='_'){return true;}
  }
 }
 false
}
fn sentence_parts(value:&str)->Vec<&str>{
 let chars=value.char_indices().collect::<Vec<_>>();let mut out=Vec::new();let mut start=0usize;
 for (i,(index,ch)) in chars.iter().enumerate(){
  if matches!(ch,'.'|'!'|'?'|'。'|'！'|'？')&&chars.get(i+1).is_some_and(|(_,next)|next.is_whitespace()){
   let end=*index+ch.len_utf8();let part=value[start..end].trim();if !part.is_empty(){out.push(part);}
   let mut next=i+1;while next<chars.len()&&chars[next].1.is_whitespace(){next+=1;}
   start=chars.get(next).map(|(offset,_)|*offset).unwrap_or(value.len());
  }
 }
 let tail=value[start..].trim();if !tail.is_empty(){out.push(tail);}out
}
fn python_round_usize(value:f64)->usize{
 let floor=value.floor();let fraction=value-floor;
 let rounded=if fraction<0.5{floor}else if fraction>0.5{floor+1.0}else if (floor as u64)%2==0{floor}else{floor+1.0};
 rounded.max(0.0) as usize
}
fn python_narration_only(script:&ScriptDocument)->String{
 script.scenes.iter().map(|scene|{
  let narration=scene.narration.trim();
  if narration.is_empty(){scene.dialogue.trim()}else{narration}
 }).filter(|text|!text.is_empty()).collect::<Vec<_>>().join(" ")
}
fn spoken_count(value:&str,language:&str)->usize{
 let language=language.split('-').next().unwrap_or("en");
 if language=="zh"||language=="ja"{python_round_usize(value.chars().filter(|c|!c.is_whitespace()).count() as f64/2.2)}
 else{value.split_whitespace().count()}
}
fn python_parity_checks(script:&ScriptDocument)->Vec<String>{
 let mut out=Vec::new();let lang=script.language.split('-').next().unwrap_or("en");let english=lang=="en";
 if !script.scenes.is_empty(){
  let normalized=script.scenes.iter().map(|sc|sc.search_query.to_ascii_lowercase().chars().filter(|c|c.is_ascii_alphanumeric()||*c==' ').collect::<String>().trim().to_owned()).collect::<Vec<_>>();
  let mut seen=std::collections::HashMap::<String,usize>::new();
  for (i,q) in normalized.iter().enumerate(){
   if q.is_empty(){out.push(format!("Scene {} has no usable visual search query; provide a concrete subject that can be found or illustrated.",i+1));break;}
   if let Some(first)=seen.get(q){if script.scenes.len()>=3{out.push(format!("Scenes {first} and {} reuse the same visual search; vary the shot when the narrated beat changes.",i+1));break;}}
   seen.insert(q.clone(),i+1);
  }
  for (i,sc) in script.scenes.iter().enumerate(){
   if sc.visual_prompt.split_whitespace().count()<7{out.push(format!("Scene {} needs a specific visual prompt with subject, visible action, setting, and framing.",i+1));break;}
  }
 }
 if english{
  let title=content_words(&script.title);let opening=content_words(script.scenes.first().map(|s|s.narration.as_str()).unwrap_or(""));
  if title.len()>=3&&!opening.is_empty()&&overlap(&title,&opening)<0.20{
   out.push("Title and spoken opening may promise different subjects; align the title with what the first line actually delivers.".into());
  }
  if matches!(script.style.as_str(),"story"|"reddit"|"chat")&&script.scenes.len()>=3{
   let ending=content_words(&script.scenes.iter().rev().take(2).map(|s|s.narration.as_str()).collect::<Vec<_>>().join(" "));
   if !opening.is_empty()&&ending.is_disjoint(&opening){
    out.push("The ending may not reconnect to the opening; make the final two scenes resolve the central question or explain the reveal's consequence.".into());
   }
  }
  let mut previous=String::new();
  for (i,sc) in script.scenes.iter().enumerate(){
   let line=ascii_words(&sc.narration).join(" ");
   if !line.is_empty()&&line==previous{
    out.push(format!("Scenes {} and {} repeat the same narration; remove the duplicate.",i,i+1));break;
   }
   previous=line;
  }
  for (scene_no,sc) in script.scenes.iter().enumerate(){
   let mut found=false;
   for sentence in sentence_parts(&sc.narration){
    let words=ascii_words(sentence);let roots=words.iter().map(|w|echo_root(w)).collect::<Vec<_>>();
    for i in 0..words.len(){
     let root=&roots[i];
     if root.len()<4||["the","and","but","for","with","that","this","was","are","you","your","its","his","her","they","them","their","from","have","has","had","not","all","can","will","just","into"].contains(&root.as_str())||words[i]==*root{continue;}
     for j in i+1..words.len().min(i+8){
      if root==&roots[j]&&words[i]!=words[j]{
       out.push(format!("Scene {} has a word-echo ('{}' and '{}') that repeats the same idea; rewrite the sentence.",scene_no+1,words[i],words[j]));found=true;break;
      }
     }
     if found{break;}
    }
    if found{break;}
   }
   if found{break;}
  }
  let topic=ascii_words(&script.topic).into_iter().collect::<HashSet<_>>();
  let mut counts=std::collections::HashMap::<String,usize>::new();
  for word in ascii_words(&python_narration_only(script)){
   if word.len()>4&&!topic.contains(&word)&&!["about","after","again","also","because","before","being","could","does","from","have","into","just","like","more","most","that","their","there","these","they","this","through","very","what","when","where","which","while","with","would","your","then","than","were","will"].contains(&word.as_str()){
    *counts.entry(word).or_default()+=1;
   }
  }
  if let Some((word,count))=counts.into_iter().max_by_key(|(_,n)|*n){if count>=4{out.push(format!("'{word}' is said {count} times; vary the wording."));}}
  let filler=["basically","actually","literally","really","very","just","kind of","sort of","you know","honestly"];
  let narration=python_narration_only(script).to_ascii_lowercase();
  let fillers=filler.iter().map(|w|narration.matches(w).count()).sum::<usize>();
  if fillers>3{out.push(format!("{fillers} filler words (basically, really, just...) slow the pace."));}
 }
 if lang!="zh"&&lang!="ja"{
  for (i,sc) in script.scenes.iter().enumerate(){
   let longest=sentence_parts(&sc.narration).iter().map(|v|v.split_whitespace().count()).max().unwrap_or(0);
   if longest>22{out.push(format!("Scene {} has a {longest}-word sentence; shorten it for natural spoken delivery.",i+1));break;}
   let count=sc.narration.split_whitespace().count();
   if count>34{out.push(format!("Scene {} has {count} words; break the narration into shorter spoken beats.",i+1));break;}
  }
 }
 if english&&matches!(script.style.as_str(),"story"|"reddit"|"chat"){
  let narration=script.scenes.iter().map(|s|s.narration.as_str()).collect::<Vec<_>>().join(" ").to_ascii_lowercase();
  let has_animal=["kitten","cat","hamster","puppy","dog","bird","rabbit","bunny","mouse","mice","rat","pet","animal","creature"].iter().any(|w|contains_word(&narration,w));
  let hidden=["sealed door","sealed hatch","sealed panel","sealed opening","hidden door","hidden hatch","hidden panel","hidden opening","locked door","locked hatch","locked panel","tiny door","tiny hatch","tiny panel","tiny opening","small door","small hatch","small panel","small opening","behind the wardrobe","behind wardrobe","behind the wall","behind the walls","behind wall","behind panel","behind the panel","behind the sealed door","inside the wall","inside the walls","inside wall","inside the crawlspace","crawlspace","wall cavity","trapped inside","trapped behind","trapped within"].iter().any(|p|narration.contains(p));
  let access=["through a gap","through the gap","through a hole","through the hole","through a vent","through the vent","through an opening","through the opening","through a crack","through the crack","through a duct","through the duct","through a pipe","through the pipe","through a crawlspace","through the crawlspace","through a loose board","through the loose board","through a broken panel","through the broken panel","gap let it","gap allowed it","gap gave it","gap provided a way","hole let it","hole allowed it","vent let it","opening let it","opening allowed it","squeezed through","slipped through","crawled through","climbed through","fell through","came through","got inside","got in","entered through","wandered in","left open","from outside"].iter().any(|p|narration.contains(p));
  let magic=["magic","magical","supernatural","ghost","haunted","curse","enchanted","teleported","impossible"].iter().any(|p|narration.contains(p));
  if has_animal&&hidden&&!access&&!magic{
   out.push("Fiction continuity: an animal is found behind a sealed/hidden barrier, but the narration never explains how it entered. Plant a believable route in (gap, hole, vent, opening), or establish a consistent supernatural rule.".into());
  }
  let knocking=["knock","knocks","knocked","knocking","rattle","rattled","taps","tapped"].iter().any(|w|contains_word(&narration,w));
  let physical=["struck the door","hit the door","banged the door","thumped the door","kicked the door","struck the panel","hit the panel","banged the panel","thumped the panel","struck the wall","hit the wall","banged the wall","thumped the wall","pawed at the door","pawed against the door","pawed on the door","scratched at the door","scratched against the door","scratched on the door","clawed at the door","clawed against the door","bumped at the door","bumped against the door","thumped against the door","body struck the door","tail hit the door","paw struck the panel","claw hit the panel","rattled the door","shook the door","banged against the door","banged against the panel"].iter().any(|p|narration.contains(p));
  if has_animal&&knocking&&!physical&&!magic{
   out.push("Fiction continuity: the knocking is not physically connected to the animal's actions. Show what strikes or moves against the door/panel, or establish a consistent supernatural rule.".into());
  }
  let long_confinement=["all summer","for weeks","for several weeks","for the past weeks","for months","for several months","for the past months","for years","for several years","for the past year","since january","since february","since march","since april","since may","since june","since july","since august","since september","since october","since november","since december"].iter().any(|p|narration.contains(p));
  let supplies=["food","water","drank","ate","fed","feeding","rainwater","drain","pipe","supplies","kept it alive","survived because","survived on","could reach"].iter().any(|p|narration.contains(p));
  if has_animal&&hidden&&long_confinement&&!supplies&&!magic{
   out.push("Fiction continuity: an animal appears to survive a long confinement, but the narration does not explain access to food/water or another credible survival mechanism. Shorten the duration or establish the mechanism before the reveal.".into());
  }
 }
 out
}

/// Concrete, advisory-only checks. Nothing here blocks a usable script or forces a rewrite.
pub fn lint(script:&ScriptDocument,target_seconds:u32)->Vec<String>{
 let mut out=Vec::new();if script.scenes.is_empty(){return out;}
 let language=script.language.split('-').next().unwrap_or("en");
 let first=&script.scenes[0].narration;
 let opening_sentence=sentence_parts(first).first().copied().unwrap_or(first.as_str());
 let hook_words=spoken_count(opening_sentence,&script.language);
 if script.style!="reddit"&&!matches!(script.style.as_str(),"chat"|"dialogue"|"fantasy")&&hook_words>16{
  out.push(format!("The opening scene has {hook_words} words; consider tightening the first spoken sentence."));
 }
 if language=="en"&&opens_with_python_greeting(first){
  out.push("The hook opens with a greeting or generic intro; consider starting closer to the subject.".into());
 }
 let total=spoken_count(&python_narration_only(script),&script.language);
 let expected=(target_seconds.max(1) as f64*3.8) as usize;
 let scene_cap=match script.style.as_str(){"longform"=>90,"fantasy"=>60,"chat"=>20,_=>16};
 let ideal=match script.style.as_str(){"longform"=>python_round_usize(target_seconds as f64/8.0),"chat"=>python_round_usize(target_seconds as f64/2.8),_=>python_round_usize(target_seconds as f64/3.5)}.clamp(3,scene_cap);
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
 if script.style=="reddit"&&script.scenes.first().is_some_and(|s|s.narration.split_whitespace().count()>16){
  out.push("The Reddit-style opening post title exceeds 16 words; shorten the first scene.".into());
 }
 if expected>0&&total.abs_diff(expected)>expected/4{
  out.push(format!("About {total} spoken words for a {target_seconds}-second video; roughly {expected} is a useful pacing estimate, not a hard limit."));
 }
 if script.scenes.len()>=4{
  let short_scenes=script.scenes.iter().filter(|scene|scene.narration.split_whitespace().count()<=2).count();
  if short_scenes>=3.max(script.scenes.len()/2){
   out.push("Too many scenes are only a couple of words; combine beats that do not need their own visual cut.".into());
  }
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
 if last.split_whitespace().count()<=12&&contains_python_cta(&last){
  out.push("The final beat leans on a call to action; consider ending on the answer or story payoff instead.".into());
 }
 if matches!(script.style.as_str(),"story"|"reddit"|"chat")&&["just in case","for some reason"].iter().any(|v|last.contains(v)){
  out.push("The ending may leave a vague dangling implication; explain what the character fears and why, or end on the actual consequence.".into());
 }
 let mut previous=String::new();
 for (i,scene) in script.scenes.iter().enumerate(){
  let line=ascii_words(&scene.narration).join(" ");
  if !line.is_empty()&&line==previous{out.push(format!("Scenes {} and {} repeat the same narration; remove the duplicate.",i,i+1));break;}
  previous=line;
 }
 if matches!(script.style.as_str(),"facts"|"listicle"|"myth"|"news"|"explainer"|"quiz")&&!contains_python_number(&python_narration_only(script)){
  out.push("No concrete number appears in the script; a precise figure can help when it is relevant and verified, but is not mandatory.".into());
 }
 out.extend(python_parity_checks(script));
 out.truncate(32);out
}

/// Weighted 0–100 score; absent dimensions count as average, matching Python's rubric semantics.
pub fn rubric_score(rubric:&Value)->Option<u8>{
 let object=rubric.as_object()?;let mut total=0.0;let mut seen=0usize;
 for (key,weight) in RUBRIC{
  let supplied=object.get(*key).and_then(|value|{
   value.as_f64().or_else(||value.as_str().and_then(|v|v.parse::<f64>().ok()))
    .or_else(||value.as_bool().map(|v|if v{1.0}else{0.0})).filter(|v|v.is_finite())
  });
  let value=if let Some(value)=supplied{seen+=1;value.clamp(0.0,10.0)}else{5.0};
  total+=*weight*value;
 }
 if seen==0{None}else{Some(python_round_usize(total*10.0).min(100) as u8)}
}

pub fn attach_lint(script:&mut ScriptDocument,target_seconds:u32)->Vec<String>{
 let checks=lint(script,target_seconds);
 if !checks.is_empty(){script.extra.insert("script_lint".into(),json!(checks));}
 checks
}
#[cfg(test)]mod tests{
 use super::*;
 #[test]fn query_normalization_removes_punctuation_without_inserting_spaces(){
  let normalize=|value:&str|value.to_ascii_lowercase().chars().filter(|c|c.is_ascii_alphanumeric()||*c==' ').collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ");
  assert_eq!(normalize("new-york"),"newyork");assert_eq!(normalize("new york"),"new york");
 }
 #[test]fn lint_does_not_count_rust_dialogue_as_python_narration(){
  let script=ScriptDocument{scenes:vec![crate::story::Scene{narration:"The ocean is vast.".into(),dialogue:"There are three fish.".into(),..Default::default()}],..Default::default()};
  assert!(!contains_python_number(&python_narration_only(&script)));
 }
 #[test]fn factual_number_lint_accepts_number_words(){
  assert!(contains_python_number("There are three reasons."));
  assert!(contains_python_number("It happened twice."));
  assert!(contains_python_number("One hundred people."));
  assert!(!contains_python_number("A strange fact about oceans."));
 }
 #[test]fn cta_lint_observes_python_word_boundaries(){
  assert!(contains_python_cta("Please LIKE and subscribe."));
  assert!(contains_python_cta("Tell me which one you prefer."));
  assert!(!contains_python_cta("This is a likeable result."));
 }
 #[test]fn greeting_lint_observes_python_word_boundaries(){
  assert!(opens_with_python_greeting("Hi, everyone."));
  assert!(opens_with_python_greeting("Today we explore the ocean."));
  assert!(opens_with_python_greeting("Today I'm showing you something."));
  assert!(!opens_with_python_greeting("History begins with a map."));
  assert!(!opens_with_python_greeting("Heyday of the Roman empire."));
 }
 #[test]fn python_rounding_uses_ties_to_even(){assert_eq!(python_round_usize(2.5),2);assert_eq!(python_round_usize(3.5),4);}
 #[test]fn rubric_uses_python_weighted_six_dimension_score(){let value=json!({"hook":10.0,"curiosity":10.0,"pacing":10.0,"specificity":10.0,"payoff":10.0,"accuracy":10.0});assert_eq!(rubric_score(&value),Some(100));}
 #[test]fn character_film_dialogue_lines_are_not_misreported_as_voiceover(){
  let mut script=ScriptDocument::default();script.style="fantasy".into();script.language="en".into();
  script.scenes=vec![crate::story::Scene{narration:"Mira says, We have to leave now.".into(),speaker:"A".into(),search_query:"Mira leaves castle".into(),visual_prompt:"Mira speaks urgently beside the castle gate at dusk".into(),..Default::default()}];
  assert!(!lint(&script,40).iter().any(|v|v.contains("contains narration")));
 }
 #[test]fn parity_lint_flags_unexplained_fiction_barrier_and_word_echo(){
  let mut script=ScriptDocument::default();script.style="story".into();script.language="en".into();script.title="The hidden kitten".into();
  script.scenes=vec![
   crate::story::Scene{narration:"A tiny kitten is trapped behind a sealed door. It knocks softly.".into(),search_query:"kitten sealed door".into(),visual_prompt:"A tiny kitten trapped behind a sealed wooden door in a dark hallway".into(),..Default::default()},
   crate::story::Scene{narration:"The animal waits there for months.".into(),search_query:"kitten behind door".into(),visual_prompt:"A kitten waiting behind the old wooden door for months".into(),..Default::default()},
   crate::story::Scene{narration:"The hidden secret finally appears.".into(),search_query:"hidden secret reveal".into(),visual_prompt:"A close-up reveals the hidden secret in the old house".into(),..Default::default()}
  ];
  let checks=lint(&script,40);
  assert!(checks.iter().any(|v|v.contains("never explains how it entered")));
  assert!(checks.iter().any(|v|v.contains("knocking is not physically connected")));
 }
 #[test]fn parity_lint_detects_morphology_echo_and_long_sentences(){
  let mut script=ScriptDocument::default();script.style="facts".into();script.language="en".into();script.title="A bustling city".into();
  script.scenes=vec![crate::story::Scene{narration:"The bustling city bustles through the night while people keep walking along the streets and looking at every bright sign, creating a restless rhythm that continues until dawn.".into(),search_query:"bustling city streets".into(),visual_prompt:"A bustling city street filled with people walking under bright neon signs at night".into(),..Default::default()}];
  let checks=lint(&script,40);
  assert!(checks.iter().any(|v|v.contains("word-echo")));
  assert!(checks.iter().any(|v|v.contains("word sentence")));
 }
 #[test]fn sentence_splitting_requires_python_whitespace_boundary(){
  assert_eq!(sentence_parts("Hello.World again"),vec!["Hello.World again"]);
  assert_eq!(sentence_parts("Hello. World again"),vec!["Hello.","World again"]);
 }
 #[test]fn reddit_card_style_is_exempt_from_short_hook_warning(){
  let mut script=ScriptDocument::default();script.style="reddit".into();script.language="en".into();
  script.scenes=vec![crate::story::Scene{narration:"This is a deliberately very long opening sentence with more than sixteen words to introduce the Reddit post.".into(),search_query:"reddit post".into(),visual_prompt:"A person reading a dramatic post on a phone at night".into(),..Default::default()}];
  assert!(!lint(&script,40).iter().any(|v|v.contains("tightening the first spoken sentence")));
 }
 #[test]fn cjk_script_lint_uses_python_character_word_heuristic(){
  let mut script=ScriptDocument::default();script.language="ja".into();script.style="facts".into();
  script.scenes=vec![crate::story::Scene{narration:"こんにちは世界。今日は天気がいいです。".into(),search_query:"天気 今日は".into(),visual_prompt:"晴れた日の街並みを歩く人々の風景".into(),..Default::default()}];
  assert_eq!(spoken_count(&script.scenes[0].narration,"ja"),9);
 }
 #[test]fn partial_rubric_defaults_missing_dimensions_to_average(){
  assert_eq!(rubric_score(&json!({"hook":10.0})),Some(65));
  assert_eq!(rubric_score(&json!({"hook":"10","accuracy":0})),Some(60));
  assert_eq!(rubric_score(&json!({"unknown":9})),None);
 }
 #[test]fn lint_is_advisory_and_finds_repeated_visuals(){let mut s=ScriptDocument::default();s.title="Why birds migrate".into();s.style="facts".into();s.language="en".into();s.scenes=vec![crate::story::Scene{narration:"Birds travel across continents each season.".into(),search_query:"birds migration".into(),visual_prompt:"A flock of birds over a wide landscape".into(),..Default::default()},crate::story::Scene{narration:"They follow changing weather and food.".into(),search_query:"birds migration".into(),visual_prompt:"A flock of birds over a wide landscape".into(),..Default::default()}];assert!(lint(&s,40).iter().any(|v|v.contains("same visual search")));}
}
