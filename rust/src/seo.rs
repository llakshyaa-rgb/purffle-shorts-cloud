//! Offline SEO phrase hygiene helpers; network autocomplete is implemented by the provider adapter.
use regex::Regex;
use std::sync::OnceLock;
fn off_topic()-> &'static Regex {
 static R:OnceLock<Regex>=OnceLock::new();
 R.get_or_init(||Regex::new(r"(?i)\b(in (hindi|tamil|telugu|urdu|bangla|bengali|marathi|english)|for kids|drawing|draw|song|songs|lyrics|podcast|documentary|full movie|movie|episode|edit|edits|meme|memes|tiktok|shorts|status|reaction|asmr|minecraft|roblox|fortnite|gta|live stream|livestream|trailer|ppt|pdf|class \d+|fancy dress|crochet|joe rogan|mukbang)\b").unwrap())
}
fn sensitive()-> &'static Regex {
 static R:OnceLock<Regex>=OnceLock::new();
 R.get_or_init(||Regex::new(r"(?i)\b(dies|died|dead|death|killed|kills|murder\w*|shooting|shot|crash\w*|funeral|obituary|suicide|attack\w*|wars?|bomb\w*|hostage|victims?|arrested|charged|rape|abuse|massacre|genocide|terror\w*|assassinat\w*|coup|elect\w*|ballot|campaign|president|prime minister|parliament)\b").unwrap())
}
fn adult()-> &'static Regex {
 static R:OnceLock<Regex>=OnceLock::new();
 R.get_or_init(||Regex::new(r"(?i)\b(sex\w*|porn\w*|nude\w*|nsfw|xxx|onlyfans|hentai|boobs?|strip club|gaydar|18\+)\b").unwrap())
}
pub fn clean_phrase(s:&str)->String{s.to_lowercase().split_whitespace().collect::<Vec<_>>().join(" ").trim_matches(|c:char|"?!.,".contains(c)).to_owned()}
pub fn usable_phrase(s:&str)->bool{
 let n=s.split_whitespace().count();
 (2..=12).contains(&n)&&!off_topic().is_match(s)&&!adult().is_match(s)&&!sensitive().is_match(s)
}

const GENERIC:&[&str]=&["facts","fact","mind","blowing","mind-blowing","strange","but","true","and","the","of","tips","stories","story","things","about","around","world","weird","famous","amazing","interesting","random","cool","fun","best","top","for","with","how","why","what","are","in","is","was","were","popular","people","can","does","do"];
fn stem_word(word:&str)->String{
 let mut w=word.to_lowercase();
 if w.chars().count()<=3{return w;}
 if w.ends_with("ies")&&w.len()>4{w=format!("{}y",&w[..w.len()-3]);}
 else if ["sses","shes","ches","xes","zes","uses"].iter().any(|s|w.ends_with(s)){w.truncate(w.len()-2);}
 else if w.ends_with('s')&&!["ss","us","is"].iter().any(|s|w.ends_with(s)){w.pop();}
 if w.ends_with("ing")&&w.len()>5{w.truncate(w.len()-3);}
 else if w.ends_with("ed")&&w.len()>4{w.truncate(w.len()-2);}
 let chars=w.chars().collect::<Vec<_>>();
 if chars.len()>3&&chars[chars.len()-1]==chars[chars.len()-2]&&!['l','s'].contains(&chars[chars.len()-1]){w.pop();}
 if w.len()>3&&w.ends_with('e'){w.pop();}
 w
}
pub fn subject_terms(text:&str)->std::collections::HashSet<String>{
 static WORDS:OnceLock<Regex>=OnceLock::new();
 let re=WORDS.get_or_init(||Regex::new(r"[^\W\d_][\w'-]*").unwrap());
 re.find_iter(&text.to_lowercase()).map(|m|m.as_str()).filter(|w|w.chars().count()>2&&!GENERIC.contains(w))
  .map(stem_word).collect()
}
pub fn matches_subject(phrase:&str,subject:&std::collections::HashSet<String>,need:usize)->bool{
 {let terms=subject_terms(phrase);let hits=terms.intersection(subject).count();hits>=need&&hits*2>terms.len()}
}
pub fn relevance(phrase:&str,subject:&std::collections::HashSet<String>,main:&std::collections::HashSet<String>)->usize{
 let terms=subject_terms(phrase);
 2*terms.intersection(subject).count()+if terms.is_disjoint(main){0}else{1}
}

pub fn keyword_block(phrases:&[String])->String{
 if phrases.is_empty(){return String::new();}
 let list=phrases.iter().map(|p|format!("- {p}")).collect::<Vec<_>>().join("\n");
 format!("Real searches people type into YouTube about this subject (most searched first):\n{list}\nWhere one matches the video you write, use its exact words naturally in the title or the first sentence of the description, and add the matching ones as tags. Never force one that doesn't fit.")
}
#[cfg(test)] mod parity_tests{use super::*;#[test]fn stems_match_python_media_rules(){
 assert_eq!(stem_word("octopuses"),"octopus");assert_eq!(stem_word("swimming"),"swim");assert_eq!(stem_word("swims"),"swim");assert_eq!(stem_word("cities"),"city");assert_eq!(stem_word("diving"),"div");assert_eq!(stem_word("bodybuilders"),"bodybuilder");
}
#[test]fn generic_terms_match_python_search_filter(){assert!(subject_terms("around the world").is_empty());assert!(!subject_terms("ocean around the world").is_empty());}
}
#[cfg(test)] mod tests{use super::*;#[test]fn filters_off_topic(){assert!(!usable_phrase("minecraft funny shorts"));assert!(usable_phrase("why octopuses change color"));}#[test]fn filters_sensitive_topic_events(){assert!(!usable_phrase("president election campaign"));assert!(!usable_phrase("famous historical massacre facts"));assert!(usable_phrase("why octopuses change color"));}#[test]fn subject_matching_uses_stems_and_whole_words(){let s=subject_terms("space marines");assert!(matches_subject("why space marines are popular",&s,2));assert!(!matches_subject("bodybuilders in space",&s,1));}#[test]fn relevance_rewards_main_subject(){let s=subject_terms("ocean mysteries");let m=subject_terms("ocean");assert!(relevance("ocean mysteries explained",&s,&m)>relevance("mysteries explained",&s,&m));}}
