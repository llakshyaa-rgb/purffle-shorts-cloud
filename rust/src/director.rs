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
    let n=narration.to_lowercase();let q=query.to_lowercase();
    let bridges=["which means","the real question","here is the catch","here's the catch","that is why","that's why","in other words","the answer is","so what does that mean","the takeaway is","what this tells us"];
    if bridges.iter().any(|p|n.contains(p)){return true;}
    let generic=q.trim().is_empty()||["abstract","transition","background","gradient"].contains(&q.trim());
    let concrete=["octopus","planet","saturn","earth","moon","heart","brain","person","human","animal","scientist","experiment","study","researcher","city","ocean","volcano","door","car","machine","cell","blood","water","fire","ice","camera","phone","satellite","evidence"];
    generic&&n.split_whitespace().count()<=6&&!has(&n,&concrete)
}
fn format_grammar(style:&str)->(&'static str,&'static str) {
    match style {
        "gaming"=>("gameplay_native_edit","Use recognizable game-native environments, accurate game characters, mechanics, HUD where relevant and action continuity; avoid unrelated stock montage."),
        "fantasy"=>("cinematic_character_film","Build one continuous fictional film with stable cast, locations, motivated blocking, dialogue coverage, reactions and prop continuity."),
        "story"|"reddit"=>("narrative_scene_sequence","Use beginning-middle-end visual storytelling, recurring subjects, environmental clues, escalation and payoff; avoid fact cards."),
        "mystery"=>("investigation_evidence_board","Establish the mystery, show physical clues and locations, connect evidence and reveal; prioritize evidence close-ups."),
        "comedy"=>("comedic_performance_edit","Use character performance, readable reactions, escalating callbacks, deliberate pauses and punchline reveals."),
        "dialogue"=>("two_character_performance","Alternate speaker coverage, listener reactions, over-shoulders, two-shots and motivated blocking."),
        "chat"=>("messaging_story_interface","Use believable message timing, sender identity, typing rhythm, read states and interface reveals."),
        "explainer"=>("visual_explanation","Use demonstrations and diagrams only for mechanisms; teach through concrete examples rather than oversized text cards."),
        "news"=>("newsroom_visual_report","Use verified locations, objects, documents, context and consequences; distinguish fact from uncertainty."),
        "longform"=>("chaptered_documentary_or_story","Use chapter-level progression, varied evidence, establishing/detail shots and meaningful transitions."),
        "quiz"=>("interactive_question_reveal","Present a challenge, allow thinking space, reveal the answer and show the reasoning."),
        "whatif"=>("speculative_visual_simulation","Show a coherent hypothetical unfolding step by step with consistent world rules."),
        "motivational"=>("human_comeback_profile","Show obstacle, effort, setbacks, turning point and earned outcome through human action."),
        _=>("evidence_led_documentary","Use subject-specific evidence, relevant footage, details and comparisons; graphics only when useful.")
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
    let abstract_words=["which means","the real question","here is the catch","here's the catch","that is why","that's why","in other words","the answer is","so what does that mean"];
    for (i,scene) in script.scenes.iter().enumerate(){
        let n=scene.narration.to_lowercase();let q=scene.search_query.to_lowercase();
        let text=format!("{} {} {}",n,q,scene.visual_prompt.to_lowercase());
        let generic=q.trim().is_empty()||["abstract","transition","background","gradient"].contains(&q.trim());
        let is_abstract=abstract_words.iter().any(|p|n.contains(p))||(generic&&n.split_whitespace().count()<=8);
        let mode=if is_abstract&&style!="fantasy"&&style!="gaming"{"gradient"}
            else if style=="fantasy"||style=="gaming"{"footage"}
            else if has(&text,&diagram_words)&&!["story","reddit","chat"].contains(&style)&&i%3!=2{"diagram"}
            else if ["story","reddit","chat"].contains(&style)||(!["facts","explainer","news","quiz","myth"].contains(&style)&&has(&text,&story_words)){"illustration"}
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
        let framing=if (i==0&&mode!="gradient")||has(&text,&["detail","eye","hand","key","clue"]){"close_up"}else if i==0{"wide"}else{"medium"};
        let angle=if has(&text,&["tower","king","power","towering"]){"low"}else if has(&text,&["small","below","overhead","map"]){"high"}else{"eye_level"};
        let lens=if i==0||has(&text,&["detail","texture","tiny","micro"]){"macro_100mm"}else if i==0{"wide_24mm"}else{"natural_50mm"};
        let purpose=if i==0{"hook"}else if has(&text,&["therefore","because","finally","the truth","so that"]){"payoff"}else{"evidence"};
        let reason=format!("Use {mode} to make the narrated beat immediately legible; {} keeps the shot alive without distracting from the words.",camera.replace('_'," "));
        plan.push(json!({"scene":i+1,"purpose":purpose,"visual_mode":mode,"visual_prompt":prompt.chars().take(1800).collect::<String>(),
            "camera":camera,"transition":transition,"sound":sound,"reason":reason,"character":character(&text,&style),
            "framing":framing,"angle":angle,"lens":lens,"lighting":if ["story","fantasy","reddit","chat"].contains(&style){"hard directional cinematic light with motivated practical sources"}else{"clear documentary lighting with readable subject separation"},
            "emotion":if has(&text,&["fear","danger","mystery","threat","reveal"]){"tension and anticipation"}else{"curiosity and discovery"},
            "continuity_anchor":query.chars().take(180).collect::<String>(),"visual_treatment":treatment,"format_grammar":grammar}));
    }
    plan
}

#[cfg(test)]
mod tests{
    use super::*;
    #[test]fn abstract_beats_use_gradients(){
        let s=ScriptDocument::from_json(r#"{"style":"facts","scenes":[{"narration":"And that is why it matters.","search_query":""}]}"#).unwrap();
        assert_eq!(direct(&s)[0]["visual_mode"],"gradient");
    }
    #[test]fn fantasy_stays_cinematic_footage(){
        let s=ScriptDocument::from_json(r#"{"style":"fantasy","scenes":[{"narration":"The knight opens the door.","search_query":"castle door"}]}"#).unwrap();
        assert_eq!(direct(&s)[0]["visual_mode"],"footage");
        assert!(direct(&s)[0]["visual_prompt"].as_str().unwrap().contains("photoreal"));
    }
}
