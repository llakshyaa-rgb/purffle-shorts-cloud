//! Offline SEO phrase hygiene helpers; network autocomplete is implemented by the provider adapter.
use regex::Regex;
use std::sync::OnceLock;
fn off_topic()-> &'static Regex {
 static R:OnceLock<Regex>=OnceLock::new();
 R.get_or_init(||Regex::new(r"(?i)\b(in (hindi|tamil|telugu|urdu|bangla|bengali|marathi|english)|for kids|drawing|draw|song|songs|lyrics|podcast|documentary|full movie|movie|episode|edit|edits|meme|memes|tiktok|shorts|status|reaction|asmr|minecraft|roblox|fortnite|gta|live stream|livestream|trailer|ppt|pdf|class \d+|fancy dress|crochet|joe rogan|mukbang)\b").unwrap())
}
fn adult()-> &'static Regex {
 static R:OnceLock<Regex>=OnceLock::new();
 R.get_or_init(||Regex::new(r"(?i)\b(sex\w*|porn\w*|nude\w*|nsfw|xxx|onlyfans|hentai|boobs?|strip club|gaydar|18\+)\b").unwrap())
}
pub fn clean_phrase(s:&str)->String{s.to_lowercase().split_whitespace().collect::<Vec<_>>().join(" ").trim_matches(|c:char|"?!.,".contains(c)).to_owned()}
pub fn usable_phrase(s:&str)->bool{
 let n=s.split_whitespace().count();
 (2..=12).contains(&n)&&!off_topic().is_match(s)&&!adult().is_match(s)
}
pub fn keyword_block(phrases:&[String])->String{
 if phrases.is_empty(){return String::new();}
 let list=phrases.iter().map(|p|format!("- {p}")).collect::<Vec<_>>().join("\n");
 format!("Real searches people type into YouTube about this subject (most searched first):\n{list}\nWhere one matches the video you write, use its exact words naturally in the title or the first sentence of the description, and add the matching ones as tags. Never force one that doesn't fit.")
}
#[cfg(test)] mod tests{use super::*;#[test]fn filters_off_topic(){assert!(!usable_phrase("minecraft funny shorts"));assert!(usable_phrase("why octopuses change color"));}}
