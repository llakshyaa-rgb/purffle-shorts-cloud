//! Deterministic creative direction fallback ported from Purffle's Python director.
//! It provides useful shot-level instructions even when no second LLM call is available.
use regex::Regex;
use serde_json::{Value,json};
use std::sync::OnceLock;
use crate::story::ScriptDocument;

fn words()-> &'static Regex { static R:OnceLock<Regex>=OnceLock::new(); R.get_or_init(||Regex::new(r"[a-z]+").unwrap()) }
fn has(text:&str,terms:&[&str])->bool { terms.iter().any(|w|text.contains(w)) }
fn character(text:&str,style:&str)->&'static str {
    let w:Vec<String>=words().find_iter(&text.to_lowercase()).map(|m|m.as_str().into()).collect();
    if w.iter().any(|x|["detective","investigator","sleuth"].contains(&x.as_str())){"purffle_detective"}
    else if w.iter().any(|x|["scientist","researcher","laboratory"].contains(&x.as_str())){"purffle_scientist"}
    else if w.iter().any(|x|["explorer","astronaut","adventurer"].contains(&x.as_str())){"purffle_explorer"}
    else if w.iter().any(|x|["ghost","monster","stranger","shadow","mysterious","creature"].contains(&x.as_str())){"purffle_mystery"}
    else if ["story","reddit"].contains(&style)&&w.iter().any(|x|["narrator","hooded","purffle"].contains(&x.as_str())){"purffle_narrator"}
    else{"none"}
}
fn abstract_beat(narration:&str,query:&str)->bool {
    let n=narration.to_lowercase();
    let q=query.to_lowercase();
    let bridges=["which means","the real question","here is the catch","here's the catch","that is why","that's why","in other words","the answer is","so what does that mean","the takeaway is","what this tells us"];
    let concrete=["octopus","planet","saturn","earth","moon","heart","brain","person","people","human","animal","scientist","experiment","study","researcher","city","ocean","volcano","door","car","machine","cell","blood","water","fire","ice","camera","phone","satellite","evidence","species","patient","doctor","country","building","engine","rocket","tree","bird","dog","cat"];
    // A specific search query is stronger evidence than a short, generic narration:
    // never replace an identifiable subject with an abstract gradient.
    if has(&q,&concrete) { return false; }
    if has(&n,&concrete) { return false; }
    if bridges.iter().any(|p|n.contains(p)) { return true; }
    let filler=["it","this","that","they","we","you","something","everything","nothing","the idea","the concept","the process","the result","it matters"];
    let short=n.split_whitespace().count()<=7;
    short && filler.iter().any(|term|n.trim()==*term || n.starts_with(&format!("{term} ")))
}
fn format_grammar(style:&str)->(&'static str,&'static str) {
    match style {
        "gaming"=>("gameplay_native_edit","Use recognizable game-native environments, accurate game characters, mechanics, HUD where relevant and action continuity; avoid unrelated stock montage."),
        "fantasy"=>("cinematic_character_film","Build ONE continuous fictional film: preserve the same original character faces, clothing, props, location, time, light direction and screen direction across adjacent scenes. During dialogue keep the named speaker visibly framed for the entire line, with readable face and mouth; cut to the listener only for a separate reaction beat. Use motivated eye-lines, over-the-shoulders, side profiles and two-shots; characters address each other or the threat, never the camera. Cover action as cause → movement → result → reaction when the script supports it. Use grounded cinematic live-action/realistic CGI, believable lighting and materials, restrained VFX, vertical composition; no cartoon/vector art, random portraits, collage, fake subtitles or invented people/props."),
        "story"|"reddit"=>("narrative_scene_sequence","Use beginning-middle-end visual storytelling, recurring subjects, environmental clues, escalation and payoff; avoid fact cards."),
        "mystery"=>("investigation_evidence_board","Establish the mystery, show physical clues and locations, connect evidence and reveal; prioritize evidence close-ups."),
        "comedy"=>("comedic_performance_edit","Use character performance, readable reactions, escalating callbacks, deliberate pauses and punchline reveals."),
        "dialogue"=>("two_character_performance","Alternate speaker coverage, listener reactions, over-shoulders, two-shots and motivated blocking."),
        "chat"=>("messaging_story_interface","Use believable message timing, sender identity, typing rhythm, read states and interface reveals."),
        "auto"=>("format_selected_per_episode","Select a distinct format suited to this episode before planning visuals. Facts are one possible format, not the default; match the edit to story, comedy, mystery, conversation, adventure, hypothetical or factual material. Avoid applying documentary footage grammar to every topic; choose a coherent visual language that supports the actual narration."),
        "facts"=>("evidence_led_documentary","Use subject-specific evidence and real-world footage for concrete people, animals, places, objects and processes. Every shot must substantiate the exact sentence, not merely the broad topic. Vary establishing context, close-up evidence, action/process, comparison, consequence and payoff. Use diagrams only when a mechanism genuinely needs explaining; never use generic topic wallpaper, decorative repeated panels or unrelated humans. Search queries must name the concrete subject plus visible action or setting."),
        "myth"=>("claim_vs_evidence","Contrast the popular claim with available evidence, show what supports or contradicts it, and resolve uncertainty honestly without decorative repeated panels."),
        "listicle"=>("editorial_countdown","Give each ranked entry a distinct visual identity, escalating stakes and a strong final item; do not reuse one shot or card layout for every number."),
        "adventure"=>("adventure_action_coverage","Use geographic progression, goal-oriented movement, obstacles, wide establishing shots, action coverage, consequences and a destination payoff; preserve screen direction and props."),
        "explainer"=>("visual_explanation","Use demonstrations and diagrams only for mechanisms; teach through concrete examples rather than oversized text cards."),
        "news"=>("newsroom_visual_report","Use verified locations, objects, documents, context and consequences; distinguish fact from uncertainty."),
        "longform"=>("chaptered_documentary_or_story","Use chapter-level progression, varied evidence, establishing/detail shots and meaningful transitions; never stretch a Short template to fill long-form runtime."),
        "quiz"=>("interactive_question_reveal","Present a challenge, allow thinking space, reveal the answer and show the reasoning."),
        "whatif"=>("speculative_visual_simulation","Show a coherent hypothetical unfolding step by step with visible consequences and consistent world rules; make the hypothetical framing clear."),
        "motivational"=>("human_comeback_profile","Show obstacle, effort, setbacks, turning point and earned outcome through human action."),
        _=>("evidence_led_documentary","Use subject-specific evidence, relevant footage, details and comparisons; graphics only when useful.")
    }
}

/// Apply an editorial shot-rhythm pass: vary framing, avoid repeated camera moves,
/// and make every visual prompt carry a concrete production instruction.
fn editorial_pass(script:&ScriptDocument,mut plan:Vec<Value>)->Vec<Value>{
 let roles=[
  ("hook","close_up","three_quarter","portrait_85mm","open directly on the specific subject or action already in progress"),
  ("establishing","wide","eye_level","wide_24mm","establish the real location and spatial context with a naturally composed frame"),
  ("action","medium","three_quarter","standard_35mm","show the specific physical action in progress with believable mechanics"),
  ("evidence_detail","insert","profile","macro_100mm","cut to the actual detail or evidence supporting this spoken beat"),
  ("human_reaction","medium_close","eye_level","portrait_85mm","show a candid human reaction only when a person belongs in this beat"),
  ("payoff","top_down","high","natural_50mm","show the consequence, result or revealing detail rather than another broad topic shot")
 ];
 let mut previous_frame=String::new();let mut previous_camera=String::new();let mut previous_subject=String::new();
 for (i,(scene,beat)) in script.scenes.iter().zip(plan.iter_mut()).enumerate(){
  let text=format!("{} {}",scene.narration,scene.search_query).to_lowercase();
  let tokens=words().find_iter(&text).map(|m|m.as_str()).collect::<Vec<_>>();
  let has_any=|set:&[&str]|tokens.iter().any(|w|set.contains(w));
  let role_index=if has_any(&["connects","signals","sends","pathway","flows","moves","moving","pulls","motion","causes","mechanism","process"]){2}
   else if has_any(&["person","people","talks","said","felt","feels","reacts","therapy","patient"]){3}
   else if has_any(&["result","therefore","finally","reveals","revealed","means","because"]){4}
   else if i==0{0}else{(i+1)%roles.len()};
  let mut role=roles[role_index];
  if role.1==previous_frame {role=*roles.iter().filter(|r|r.1!=previous_frame).nth(i%5).unwrap_or(&roles[2]);}
  let camera=beat["camera"].as_str().unwrap_or("static").to_owned();
  let camera=if camera==previous_camera {["pan_left","push_in","pull_out","pan_right"][i%4].to_owned()}else{camera};
  beat["camera"]=json!(camera);beat["framing"]=json!(role.1);beat["angle"]=json!(role.2);beat["lens"]=json!(role.3);
  beat["edit_role"]=json!(role.0);beat["edit_note"]=json!(role.4);
  let subject=if !scene.search_query.trim().is_empty(){scene.search_query.trim()}else{scene.narration.trim()};
  let repeat=if !previous_subject.is_empty()&&subject.eq_ignore_ascii_case(&previous_subject){
   format!(" Previous beat focused on {:?}; choose a visibly different moment, composition or evidence detail.",previous_subject.chars().take(90).collect::<String>())
  }else{String::new()};
  let visual_mode=beat["visual_mode"].as_str().unwrap_or("").to_owned();
  let tactile=match visual_mode.as_str(){
   "footage"|"photo"=>" HUMAN-MADE EDITORIAL FEEL: prefer authentic footage or editorial photography, natural available light, believable material texture, motivated depth and candid composition; avoid sterile centered stock poses, plastic surfaces and generic floating shapes.",
   "illustration"=>" HUMAN-MADE ART DIRECTION: deliberate editorial illustration, visible brush or print texture, expressive shape design and intentional negative space; avoid generic AI wallpaper and repeated icon layouts.",
   "diagram"=>" EDITORIAL GRAPHIC DESIGN: make the mechanism physically understandable with a few large connected elements and readable labels; avoid tiny flowchart text or decorative nodes.",
   _=>" EDITORIAL COMPOSITION: keep the frame purposeful, restrained and specific to this beat; avoid generic floating shapes or repeated topic wallpaper."
  };
  let old=beat["visual_prompt"].as_str().unwrap_or("").to_owned();
  beat["visual_prompt"]=json!(format!("{old} EDITOR'S SHOT PLAN ({}): {}. Preserve the exact narrated subject and action. {tactile}{repeat}",role.0,role.4).chars().take(1800).collect::<String>());
  let reason=beat["reason"].as_str().unwrap_or("").to_owned();
  beat["reason"]=json!(format!("{reason} Editor's beat: {}; {}.",role.0,role.4).chars().take(240).collect::<String>());
  previous_frame=role.1.into();previous_camera=camera.into();previous_subject=subject.into();
 }
 plan
}

/// Select a format-native animation language before generic topic inference.
pub fn animation_style(script:&ScriptDocument)->(String,String){
 let text=format!("{} {} {}",script.topic,script.title,script.scenes.iter().map(|s|s.visual_prompt.as_str()).collect::<Vec<_>>().join(" ")).to_lowercase();
 let presets:[(&[&str],&str,&str);7]=[
  (&["anime","japanese animation","anime edit","shonen","shojo","seinen"],"anime","premium 2D Japanese anime key art, clean expressive linework, deliberate cel shading, rich controlled color design, dynamic perspective and readable silhouettes"),
  (&["manga","manga style"],"manga","high-contrast manga illustration, confident ink lines, screentone texture and dramatic composition"),
  (&["chibi","super deformed"],"chibi","polished chibi 2D animation design, compact proportions and expressive consistent costume"),
  (&["3d animation","3d animated","stylized 3d"],"stylized_3d","high-quality stylized 3D animated film look, original character design, expressive posing and cinematic lighting"),
  (&["stop motion","claymation","clay animation"],"stop_motion","crafted stop-motion puppet aesthetic, tactile miniature sets and practical lighting"),
  (&["pixel art","pixel animation","8-bit","16-bit"],"pixel","coherent pixel-art animation, limited palette and crisp readable silhouettes"),
  (&["cartoon","2d animation","western animation"],"2d_cartoon","polished original 2D cartoon, strong shape language and expressive poses")
 ];
 for (terms,key,prompt) in presets {if terms.iter().any(|v|text.contains(v)){return(key.into(),prompt.into());}}
 let (key,prompt)=match script.style.as_str(){
  "gaming"=>("gameplay_native_visuals","accurate game-native environment, recognizable characters and actual mechanics; no generic wallpaper"),
  "fantasy"=>("cinematic_fantasy_film","grounded cinematic fantasy film frame, coherent practical environments, expressive acting and prop continuity"),
  "story"=>("narrative_cinematic_illustration","cinematic narrative illustration, expressive acting and environmental storytelling"),
  "reddit"=>("editorial_confessional_illustration","first-person confessional storytelling, sequential incidents and restrained graphic-novel composition"),
  "chat"=>("messaging_interface_story","believable smartphone messaging interface, legible hierarchy and timing-led reveals"),
  "dialogue"=>("performed_conversation_cinema","two-person conversation coverage, expressive faces, listener reactions and natural eye-lines"),
  "mystery"=>("noir_investigation_visuals","investigative noir, evidence close-ups, practical objects and clue continuity"),
  "adventure"=>("adventure_concept_cinema","geographic progression, dynamic action silhouettes and consistent props"),
  "comedy"=>("expressive_comedy_storyboards","expressive poses, readable reactions, visual callbacks and timing-aware composition"),
  "whatif"=>("speculative_visual_simulation","coherent speculative world, visible cause and effect and consistent hypothetical rules"),
  "motivational"=>("human_profile_documentary","human-centered documentary photography, candid action and natural light"),
  "facts"=>("evidence_documentary","realistic documentary imagery, accurate subject detail and evidence-led composition"),
  "explainer"=>("visual_explanation_design","precise explanatory design, concrete demonstrations and restrained mechanism diagrams"),
  "quiz"=>("question_reveal_graphics","clear challenge frame, deliberate reveal space and concise supporting evidence"),
  "myth"=>("claim_evidence_editorial","grounded claim-versus-evidence visuals and clear comparisons"),
  "listicle"=>("editorial_countdown_design","distinct ranked-entry treatment and escalating visual impact"),
  "news"=>("newsroom_reportage","restrained reportage, documentary event imagery and verified documents"),
  "longform"=>("chaptered_documentary_cinema","chaptered progression, varied evidence and meaningful visual development"),
  _=>("episode_specific_visual_identity","choose a visual medium matching the episode; avoid generic fact-card layouts")
 };
 (key.into(),prompt.into())
}

/// Stable fictional character identity seeded from episode details.
pub fn character_bible(script:&ScriptDocument,character:&str,style_prompt:&str)->String{
 use std::hash::{Hash,Hasher};
 let mut hasher=std::collections::hash_map::DefaultHasher::new();
 format!("{}|{}|{}",script.topic,character,style_prompt).to_lowercase().hash(&mut hasher);
 let seed=hasher.finish() as usize;
 let palettes=["midnight blue and copper","jade green and warm ivory","plum and antique gold","charcoal and vermilion","teal and silver","ochre and deep violet"];
 let hair=["short tousled dark hair","long braided auburn hair","silver undercut","curly black hair","dark hair tied in a high knot","shoulder-length ash-brown hair"];
 let details=["small star-shaped hair clip","single geometric earring","distinctive scarf clasp","thin cheek scar","round glasses","embroidered sleeve insignia"];
 format!("original fictional character, {}, {} signature palette, {}; fixed face, hairstyle, proportions, costume and palette across every scene; only pose, expression and action may change; {}",hair[seed%6],palettes[(seed/7)%6],details[(seed/13)%6],style_prompt)
}

/// Render concise, user-facing production notes from a completed scene plan.
pub fn notes_markdown(script:&ScriptDocument,plan:&[Value])->String{
 let mut out=format!("# Director's Notes — {}\n\nBackground production plan. These are concise production decisions, not private reasoning.\n\n",script.title);
 for beat in plan{
  let i=beat["scene"].as_u64().unwrap_or(0) as usize;
  let narration=if i>0&&i<=script.scenes.len(){script.scenes[i-1].narration.as_str()}else{""};
  let field=|k:&str,default:&str|beat[k].as_str().unwrap_or(default).replace('_'," ");
  out.push_str(&format!("## Scene {i}: {}\n- **Narration:** {narration}\n- **Visual:** {} — {}\n- **Character:** {}\n- **Camera:** {}\n- **Framing / angle / lens:** {} / {} / {}\n- **Lighting:** {}\n- **Emotion:** {}\n- **Continuity:** {}\n- **Transition:** {}\n- **Sound:** {}\n- **Why:** {}\n\n",
   field("purpose","beat"),field("visual_mode","illustration"),field("visual_prompt",""),field("character","none"),
   field("camera","static"),field("framing","medium"),field("angle","eye_level"),field("lens","natural_50mm"),
   field("lighting",""),field("emotion",""),field("continuity_anchor",""),field("transition","cut"),field("sound","none"),field("reason","")));
 }
 out
}


/// Append optional director suggestions to the authored visual prompt without replacing it.
pub fn apply_to_script(script:&mut ScriptDocument,plan:&[Value]){
 if plan.is_empty(){return;}
 let markers=[("gradient","ABSTRACT GRADIENT BACKGROUND:"),("illustration","ORIGINAL DRAWN ILLUSTRATION:"),("diagram","DIAGRAM / EXPLANATORY GRAPHIC:"),("footage","REAL-WORLD DOCUMENTARY FOOTAGE:"),("photo","REALISTIC EDITORIAL PHOTOGRAPH:"),("symbolic","SYMBOLIC VISUAL METAPHOR:")];
 let cast=script.extra.get("cast").and_then(Value::as_array);
 for (index,scene) in script.scenes.iter_mut().enumerate(){
  let Some(beat)=plan.get(index)else{continue;};
  let original=scene.visual_prompt.trim().to_owned();let mut base=original.clone();let mut suggestions=Vec::new();
  let prompt=beat["visual_prompt"].as_str().unwrap_or("").trim();
  if !prompt.is_empty()&&!original.to_lowercase().contains(&prompt.to_lowercase()){suggestions.push(prompt.chars().take(700).collect::<String>());}
  let mode=beat["visual_mode"].as_str().unwrap_or("").to_lowercase();
  if let Some((_,marker))=markers.iter().find(|(key,_)|*key==mode.as_str()){
   let marker=if mode=="footage"&&script.style=="fantasy"{"FANTASY CINEMATIC FOOTAGE:"}
    else if mode=="footage"&&script.style=="gaming"{"GAMEPLAY NATIVE FOOTAGE:"}else{marker};
   if !base.to_ascii_uppercase().starts_with(marker){base=format!("{marker} {base}").trim().to_owned();}
   suggestions.push(format!("Optional visual approach: {mode}."));
  }
  let camera=beat["camera"].as_str().unwrap_or("");
  if ["push_in","pull_out","pan_left","pan_right","static","shake"].contains(&camera)&&camera!="static"{suggestions.push(format!("Optional camera idea: {}.",camera.replace('_'," ")));}
  let framing=beat["framing"].as_str().unwrap_or("");
  if !framing.is_empty(){suggestions.push(format!("Possible framing: {}.",framing.replace('_'," ")));}
  let emotion=beat["emotion"].as_str().unwrap_or("");
  if !emotion.is_empty(){suggestions.push(format!("Possible mood: {}.",emotion.chars().take(100).collect::<String>()));}
  if script.style=="fantasy"{
   if let Some(cast)=cast{
    let speaker=scene.speaker.to_uppercase();let idx=if speaker.len()==1{speaker.chars().next().and_then(|v|v.to_digit(36)).and_then(|v|v.checked_sub(10)).unwrap_or(0) as usize}else{0};
    if let Some(person)=cast.get(idx).and_then(Value::as_str){suggestions.push(format!("Character continuity reference: {person} remains the same fictional character as in the other scenes."));}
   }
  }
  if !suggestions.is_empty(){
   let suffix=format!("\nOPTIONAL CREATIVE DIRECTOR IDEAS (use only if helpful): {}",suggestions.join(" "));
   scene.visual_prompt=if base.is_empty(){format!("Optional creative direction (adapt freely): {}",suggestions.join(" ")).chars().take(2600).collect()}
    else{format!("{base}{suffix}").chars().take(2600).collect()};
  }
 }
}

pub fn direct(script:&ScriptDocument)->Vec<Value>{
    let style=script.style.to_lowercase();
    let (treatment,grammar)=format_grammar(&style);
    let fantasy_rules=if style=="fantasy"{crate::fantasy::production_rules(&script.topic)}else{String::new()};
    let mut plan=Vec::new();let mut previous_camera="";
    let cameras=["push_in","pan_left","push_in","pan_right","pull_out","static"];
    let story_words=["door","room","shadow","dark","heard","knock","footsteps","ran","screamed","blood","monster","stranger","alone","silhouette"];
    let diagram_words=["process","flowchart","cause and effect","mechanism","cross-section","cutaway","step by step","orbit around","gravity pulls","energy transfer"];
    for (i,scene) in script.scenes.iter().enumerate(){
        let n=scene.narration.to_lowercase();let q=scene.search_query.to_lowercase();
        let text=format!("{} {} {}",n,q,scene.visual_prompt.to_lowercase());
        let is_abstract=abstract_beat(&scene.narration,&scene.search_query);
        let mode=if is_abstract&&style!="fantasy"&&style!="gaming"{"gradient"}
            else if style=="fantasy"||style=="gaming"{"footage"}
            else if has(&text,&diagram_words)&&!["story","reddit","chat"].iter().any(|s|*s==style)&&i%3!=2{"diagram"}
            else if ["story","reddit","chat"].iter().any(|s|*s==style)||(!["facts","explainer","news","quiz","myth"].iter().any(|s|*s==style)&&has(&text,&story_words)){"illustration"}
            else{"footage"};
        let mut camera=cameras[i%cameras.len()];
        let reveal=["reveal","realize","suddenly","impossible","finally","truth"];
        let dramatic=has(&text,&reveal);
        if dramatic {camera="push_in";}
        if camera==previous_camera {camera=if i%2==0{"pan_left"}else{"pull_out"};}
        previous_camera=camera;
        let sound=if dramatic||i==0{"hit"}else if i%2==1{"whoosh"}else{"none"};
        let transition=if i==0{"cut"}else if i%3==0{"match_cut"}else{"cut"};
        let query=if scene.search_query.trim().is_empty(){scene.narration.as_str()}else{scene.search_query.as_str()};
        let prompt=if scene.visual_prompt.trim().is_empty(){query}else{scene.visual_prompt.as_str()};
        let hint=match mode{
            "gradient"=>"intentional animated gradient background, deep cinematic color, restrained slow light movement, clean negative space; no people, stock photo or icons",
            "illustration"=>"original cinematic illustrated scene, clear readable silhouette and specific visible action",
            "diagram"=>"clean custom explanatory diagram, labeled only when useful, simple visual cause and effect",
            _ if style=="fantasy"=>"photoreal live-action fantasy film or premium realistic CGI, consistent cast and location, motivated camera movement; no cartoon, vector art, text or logos",
            _ if style=="gaming"=>"recognizable game-native gameplay or in-engine cinematic from the exact named game, accurate game world and visible action; no unrelated stock footage",
            _=>"documentary-style real-world footage, one clear subject and visible action"
        };
        let prompt=if i==0&&mode!="gradient"{format!("OPENING HOOK FRAME: begin immediately on the clearest surprising relevant detail or action already in progress; no fade-in. {prompt}. {hint}")}else{format!("{prompt}. {hint}")};
        let prompt=if style=="fantasy"{format!("{prompt}. {fantasy_rules}")}else{prompt};
        // Python's deterministic director fallback injects the selected format grammar
        // into the actual image prompt; metadata alone is not consumed by image providers.
        let prompt=format!("{prompt}. HUMAN-MADE VISUAL QUALITY: purposeful handcrafted art direction, intentional composition, tactile material detail, varied shot design; avoid generic AI wallpaper and repeated abstract motifs. FORMAT-SPECIFIC VISUAL GRAMMAR: {grammar}");
        let framing=if (i==0&&mode!="gradient")||has(&text,&["detail","eye","hand","key","clue"]){"close_up"}else if i==0{"wide"}else{"medium"};
        let angle=if has(&text,&["tower","king","power","towering"]){"low"}else if has(&text,&["small","below","overhead","map"]){"high"}else{"eye_level"};
        let lens=if i==0||has(&text,&["detail","texture","tiny","micro"]){"macro_100mm"}else if i==0{"wide_24mm"}else{"natural_50mm"};
        let purpose=if i==0{"hook"}else if has(&text,&["therefore","because","finally","the truth","so that"]){"payoff"}else{"evidence"};
        let reason=format!("Use {mode} to make the narrated beat immediately legible; {} keeps the shot alive without distracting from the words.",camera.replace('_'," "));
        plan.push(json!({"scene":i+1,"purpose":purpose,"visual_mode":mode,"visual_prompt":prompt.chars().take(1800).collect::<String>(),
            "camera":camera,"transition":transition,"sound":sound,"reason":reason,"character":character(&text,&style),
            "framing":framing,"angle":angle,"lens":lens,"lighting":if ["story","fantasy","reddit","chat"].contains(&style.as_str()){"hard directional cinematic light with motivated practical sources"}else{"clear documentary lighting with readable subject separation"},
            "emotion":if has(&text,&["fear","danger","mystery","threat","reveal"]){"tension and anticipation"}else{"curiosity and discovery"},
            "continuity_anchor":query.chars().take(180).collect::<String>(),"visual_treatment":treatment,"format_grammar":grammar}));
    }
    editorial_pass(script,plan)
}

#[cfg(test)]
mod tests{
    use super::*;
    #[test]fn short_concrete_beats_do_not_become_gradients(){
        let s=ScriptDocument::from_json(r#"{"style":"facts","scenes":[{"narration":"The octopus changes color.","search_query":""}]}"#).unwrap();
        assert_ne!(direct(&s)[0]["visual_mode"],"gradient");
    }
    #[test]fn abstract_beats_use_gradients(){
        let s=ScriptDocument::from_json(r#"{"style":"facts","scenes":[{"narration":"And that is why it matters.","search_query":""}]}"#).unwrap();
        assert_eq!(direct(&s)[0]["visual_mode"],"gradient");
    }
    #[test]fn concrete_query_prevents_abstract_gradient_even_for_bridge_narration(){
        let s=ScriptDocument::from_json(r#"{"style":"facts","scenes":[{"narration":"And that is why it matters.","search_query":"octopus changing color underwater"}]}"#).unwrap();
        assert_ne!(direct(&s)[0]["visual_mode"],"gradient");
    }
    #[test]fn generic_short_filler_can_use_gradient(){
        let s=ScriptDocument::from_json(r#"{"style":"facts","scenes":[{"narration":"It matters.","search_query":""}]}"#).unwrap();
        assert_eq!(direct(&s)[0]["visual_mode"],"gradient");
    }
    #[test]fn fantasy_stays_cinematic_footage(){
        let s=ScriptDocument::from_json(r#"{"style":"fantasy","scenes":[{"narration":"The knight opens the door.","search_query":"castle door"}]}"#).unwrap();
        assert_eq!(direct(&s)[0]["visual_mode"],"footage");
        assert!(direct(&s)[0]["visual_prompt"].as_str().unwrap().contains("photoreal"));
    }
    #[test]fn editorial_pass_adds_shot_roles_and_varies_framing(){
        let s=ScriptDocument::from_json(r#"{"title":"Test","style":"facts","scenes":[{"narration":"A person opens a door","search_query":"person opening door"},{"narration":"The mechanism moves and connects","search_query":"mechanism movement"}]}"#).unwrap();
        let plan=direct(&s);
        assert!(plan[0].get("edit_role").is_some());
        assert_ne!(plan[0]["framing"],plan[1]["framing"]);
        assert!(plan[1]["visual_prompt"].as_str().unwrap().contains("HUMAN-MADE"));
    }
    #[test]fn character_bible_is_stable_for_same_episode(){
        let s=ScriptDocument::from_json(r#"{"topic":"A mystery","scenes":[{"narration":"A detective finds a clue"}]}"#).unwrap();
        let a=character_bible(&s,"purffle_detective","cinematic illustration");
        let b=character_bible(&s,"purffle_detective","cinematic illustration");
        assert_eq!(a,b);assert!(a.contains("fixed face"));
    }
    #[test]fn animation_style_is_format_aware(){
        let s=ScriptDocument::from_json(r#"{"style":"fantasy","scenes":[{"narration":"A knight enters"}]}"#).unwrap();
        assert_eq!(animation_style(&s).0,"cinematic_fantasy_film");
    }
    #[test]fn format_grammar_covers_auto_myth_listicle_and_adventure(){
        assert!(format_grammar("auto").1.contains("not the default"));
        assert!(format_grammar("myth").1.contains("popular claim"));
        assert!(format_grammar("listicle").1.contains("distinct visual identity"));
        assert!(format_grammar("adventure").1.contains("geographic progression"));
    }
    #[test]fn director_keeps_factual_and_story_treatments_distinct(){
        let factual=ScriptDocument::from_json(r#"{"style":"facts","scenes":[{"narration":"A satellite measures ocean temperature","search_query":"satellite ocean temperature"}]}"#).unwrap();
        let story=ScriptDocument::from_json(r#"{"style":"story","scenes":[{"narration":"A stranger knocks at the door","search_query":"stranger knocking door"}]}"#).unwrap();
        assert_eq!(direct(&factual)[0]["visual_mode"],"footage");
        assert_eq!(direct(&story)[0]["visual_mode"],"illustration");
        assert_ne!(direct(&factual)[0]["visual_treatment"],direct(&story)[0]["visual_treatment"]);
    }
    #[test]fn apply_to_script_preserves_authored_prompt_and_adds_advisory_marker(){
        let mut s=ScriptDocument::from_json(r#"{"style":"facts","scenes":[{"narration":"A person opens a door","image_prompt":"Original red door shot"}]}"#).unwrap();
        let plan=direct(&s);apply_to_script(&mut s,&plan);
        assert!(s.scenes[0].visual_prompt.contains("Original red door shot"));
        assert!(s.scenes[0].visual_prompt.contains("OPTIONAL CREATIVE DIRECTOR IDEAS"));
        assert!(s.scenes[0].visual_prompt.contains("ORIGINAL DRAWN ILLUSTRATION:")||s.scenes[0].visual_prompt.contains("REAL-WORLD DOCUMENTARY FOOTAGE:"));
    }
}
