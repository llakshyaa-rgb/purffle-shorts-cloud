//! Weighted, deduplicated topic discovery ported from Python Auto Creator.
use crate::{config::EngineConfig,history::History};
use anyhow::Result;
use chrono::Datelike;
use serde_json::Value;
use std::{path::Path,time::{SystemTime,UNIX_EPOCH}};
#[derive(Clone,Debug,Default)] pub struct TopicPick{pub subject:String,pub source:String,pub key:String,pub context:String,pub keywords:Vec<String>}
fn decode(s:&str)->String{s.replace("<![CDATA[","").replace("]]>","").replace("&amp;","&").replace("&quot;","\"").replace("&apos;","'").replace("&#39;","'").replace("&lt;","<").replace("&gt;",">").replace("&nbsp;"," ")}
fn tag(s:&str,n:&str)->String{regex::Regex::new(&format!(r"(?is)<(?:[\w.-]+:)?{n}\b[^>]*>(.*?)</(?:[\w.-]+:)?{n}\s*>")).ok().and_then(|r|r.captures(s).and_then(|c|c.get(1).map(|m|m.as_str().to_owned()))).map(|v|decode(&v)).unwrap_or_default().trim().to_owned()}
/// Read RSS text links and Atom's self-closing <link href="…"/> entries.
fn feed_link(entry:&str)->String{
 let Ok(re)=regex::Regex::new(r#"(?is)<(?:[\w.-]+:)?link\b([^>]*)>(.*?)</(?:[\w.-]+:)?link\s*>|<(?:[\w.-]+:)?link\b([^>]*)/\s*>"#)else{return String::new();};
 let href_re=regex::Regex::new(r#"(?i)\bhref\s*=\s*["']([^"']+)["']"#).unwrap();
 let rel_re=regex::Regex::new(r#"(?i)\brel\s*=\s*["']([^"']+)["']"#).unwrap();
 let mut fallback=String::new();
 for cap in re.captures_iter(entry){
  let attrs=cap.get(1).or_else(||cap.get(3)).map(|m|m.as_str()).unwrap_or("");
  let value=href_re.captures(attrs).and_then(|m|m.get(1).map(|v|decode(v.as_str())))
   .or_else(||cap.get(2).map(|m|clean(m.as_str())));
  let Some(value)=value.filter(|v|v.starts_with("http://")||v.starts_with("https://"))else{continue;};
  let rel=rel_re.captures(attrs).and_then(|m|m.get(1)).map(|m|m.as_str()).unwrap_or("");
  if rel.is_empty()||rel.eq_ignore_ascii_case("alternate"){return value;}
  if fallback.is_empty(){fallback=value;}
 }
 fallback
}
fn blocks(s:&str,n:&str)->Vec<String>{let r=regex::Regex::new(&format!(r"(?is)<(?:[\w.-]+:)?{n}\b[^>]*>(.*?)</(?:[\w.-]+:)?{n}\s*>")).unwrap();r.captures_iter(s).filter_map(|c|c.get(1).map(|m|m.as_str().to_owned())).collect()}
fn clean(s:&str)->String{regex::Regex::new(r"(?is)<[^>]+>").unwrap().replace_all(&decode(s)," ").split_whitespace().collect::<Vec<_>>().join(" ")}
fn sensitive()->regex::Regex{regex::Regex::new(r"(?i)\b(dies|died|dead|death|killed|kills|murder\w*|shooting|shot|crash\w*|funeral|obituary|suicide|attack\w*|wars?|bomb\w*|hostage|victims?|arrested|charged|rape|abuse|massacre|genocide|terror\w*|assassinat\w*|coup|elect\w*|ballot|campaign|president|prime minister|parliament)\b").unwrap()}
fn fresh(h:&History,k:&str)->bool{h.topic_used(k).map(|v|!v).unwrap_or(false)}
fn niche(c:&EngineConfig,h:&History)->TopicPick{let mut ns=c.list("NICHES");let mut seen=std::collections::HashSet::new();ns.retain(|value|seen.insert(value.clone()));if ns.is_empty(){ns.push("interesting stories and unusual ideas".into());}let used=h.recent(35).unwrap_or_default().into_iter().filter_map(|v|v.get("topic").and_then(Value::as_str).filter(|topic|!topic.trim().is_empty()).or_else(||v.get("subject").and_then(Value::as_str)).map(|topic|topic.trim().to_lowercase())).collect::<std::collections::HashSet<_>>();let fresh=ns.iter().filter(|v|!used.contains(&v.to_lowercase())).cloned().collect::<Vec<_>>();let pool=if fresh.is_empty(){ns}else{fresh};let n=SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos() as usize;TopicPick{subject:pool[n%pool.len()].clone(),source:"niche".into(),..Default::default()}}
async fn get(c:&reqwest::Client,u:&str,q:&[(&str,&str)])->Result<String>{Ok(c.get(u).query(q).send().await?.error_for_status()?.text().await?)}
async fn question_topics(cfg:&EngineConfig,h:&History,c:&reqwest::Client,niche:&str)->Result<Vec<String>>{
 let words=regex::Regex::new(r"[^\W\d_][\w'-]*").unwrap();
 let generic=["facts","fact","mind","blowing","mind-blowing","strange","but","true","and","the","of","tips","stories","story","things","about","around","world","weird","famous","amazing","interesting","random","cool","fun","best","top","for","with","how","why","what"];
 let lower=niche.to_lowercase();
 let niche_words=words.find_iter(&lower).map(|m|m.as_str().to_owned()).filter(|w|w.len()>2&&!generic.contains(&w.as_str())).take(3).collect::<Vec<_>>();
 if niche_words.is_empty(){return Ok(Vec::new());}
 let stems=|s:&str|->std::collections::HashSet<String>{let lower=s.to_lowercase();words.find_iter(&lower).map(|m|m.as_str().trim_matches(['-','\'']).to_owned()).filter(|w|w.len()>2&&!generic.contains(&w.as_str())).map(|w|if w.ends_with("ies")&&w.len()>4{format!("{}y",&w[..w.len()-3])}else if w.ends_with('s')&&w.len()>3{w[..w.len()-1].to_owned()}else{w}).collect()};
 let mut starts=vec!["why do","why is","how do","how does","what if","what happens when"];
 // Rotate question stems between runs so discovery does not always favour the
 // same first autocomplete seeds while keeping one run internally deterministic.
 let rotation=(SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs() as usize)%starts.len();
 starts.rotate_left(rotation);
 let lang=cfg.string("LANGUAGE").unwrap_or("en").split('-').next().unwrap_or("en");let geo=cfg.string("TRENDS_GEO").unwrap_or("US");
 let mut scored=Vec::<(usize,usize,String)>::new();let mut seen=std::collections::HashSet::new();
 let niche_stems=stems(niche);let main_stems=stems(&niche_words[0]);
 for (word_index,word) in niche_words.iter().take(2).enumerate(){let word_stems=stems(word);for (seed_index,start) in starts.iter().take(4).enumerate(){
  let q=format!("{start} {word}");let response=c.get("https://suggestqueries.google.com/complete/search").query(&[("client","firefox"),("ds","yt"),("hl",lang),("gl",geo),("q",q.as_str())]).send().await;
  let Ok(response)=response else{continue;};let Ok(value)=response.json::<Value>().await else{continue;};
  let mut taken=0usize;
  for phrase in value.get(1).and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str){
   let p=crate::seo::clean_phrase(phrase);let count=p.split_whitespace().count();
   if taken>=3{break;}
   if count<4||!crate::seo::usable_phrase(&p)||sensitive().is_match(&p)||!p.starts_with(start)||!crate::seo::matches_subject(&p,&word_stems,1)||!fresh(h,&format!("search:{p}"))||!seen.insert(p.clone()){continue;}
   let rank=crate::seo::relevance(&p,&niche_stems,&main_stems);
   scored.push((usize::MAX-rank,word_index*starts.len()+seed_index,p));taken+=1;
  }
 }}
 scored.sort_by(|a,b|(a.0,a.1).cmp(&(b.0,b.1)));
 let limit=cfg.number("SEO_KEYWORD_LIMIT").unwrap_or(8.0).clamp(1.0,15.0) as usize;
 Ok(scored.into_iter().take(limit).map(|v|v.2).collect())
}
async fn source(n:&str,cfg:&EngineConfig,h:&History,c:&reqwest::Client)->Result<Option<TopicPick>>{let bad=sensitive();match n{
"file"=>{let p=Path::new(cfg.string("TOPICS_FILE").unwrap_or("topics.txt"));if !p.is_file(){return Ok(None)}for l in tokio::fs::read_to_string(p).await?.lines(){let s=l.trim();if s.is_empty()||s.starts_with('#'){continue}let k=format!("file:{s}");if fresh(h,&k){return Ok(Some(TopicPick{subject:s.into(),source:n.into(),key:k,..Default::default()}))}}Ok(None)},
"trending"=>{let geo=cfg.string("TRENDS_GEO").unwrap_or("US");let xml=get(c,"https://trends.google.com/trending/rss",&[("geo",geo)]).await?;for item in blocks(&xml,"item"){let title=tag(&item,"title");let context=blocks(&item,"news_item").into_iter().take(3).map(|x|format!("{} — {}",tag(&x,"news_item_title"),tag(&x,"news_item_snippet"))).collect::<Vec<_>>().join("\n");let key=format!("trend:{title}");if !title.is_empty()&&fresh(h,&key)&&!bad.is_match(&format!("{title} {context}")){return Ok(Some(TopicPick{subject:title,source:n.into(),key,context,..Default::default()}))}}Ok(None)},
"wikipedia"=>{let lang=cfg.string("LANGUAGE").unwrap_or("en").split('-').next().unwrap_or("en");let d=chrono::Utc::now();let url=format!("https://{lang}.wikipedia.org/api/rest_v1/feed/onthisday/events/{:02}/{:02}",d.month(),d.day());let v:Value=c.get(url).send().await?.error_for_status()?.json().await?;let mut es=v["events"].as_array().cloned().unwrap_or_default();let seed=SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs() as usize;if !es.is_empty(){let len=es.len();es.rotate_left(seed%len)}for e in es{let t=e["text"].as_str().unwrap_or("");let y=e["year"].as_i64().unwrap_or(0);let k=format!("wiki:{y}:{}",t.chars().take(80).collect::<String>());if t.is_empty()||!fresh(h,&k)||bad.is_match(t){continue}let ctx=e["pages"].as_array().and_then(|a|a.iter().find_map(|p|p["extract"].as_str())).unwrap_or("").chars().take(1500).collect();return Ok(Some(TopicPick{subject:format!("On this day in {y}: {t}"),source:n.into(),key:k,context:ctx,..Default::default()}))}Ok(None)},
"reddit"=>{let xml=get(c,"https://www.reddit.com/r/todayilearned/top/.rss",&[("t","day")]).await?;for e in blocks(&xml,"entry"){let raw=tag(&e,"title");let s=regex::Regex::new(r"(?i)^TIL\s*(that\s*)?").unwrap().replace(&raw,"").trim_matches([' ',':','-']).to_owned();let id=tag(&e,"id");let k=format!("reddit:{}",if id.is_empty(){raw.clone()}else{id});if !s.is_empty()&&fresh(h,&k)&&!bad.is_match(&s){return Ok(Some(TopicPick{subject:s,source:n.into(),key:k,context:raw,..Default::default()}))}}Ok(None)},
"rss"=>{for url in cfg.list("RSS_FEEDS"){let Ok(xml)=get(c,&url,&[]).await else{continue};let entries=if xml.contains("<item"){blocks(&xml,"item")}else{blocks(&xml,"entry")};for e in entries{let title=clean(&tag(&e,"title"));let summary=clean(&if tag(&e,"description").is_empty(){tag(&e,"summary")}else{tag(&e,"description")});let link=feed_link(&e);let k=format!("rss:{}",if link.is_empty(){title.clone()}else{link});if !title.is_empty()&&fresh(h,&k)&&!bad.is_match(&format!("{title} {summary}")){return Ok(Some(TopicPick{subject:title,source:n.into(),key:k,context:summary.chars().take(2500).collect(),..Default::default()}))}}}Ok(None)},
"search"=>{let mut ns=cfg.list("NICHES");let seed=SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs() as usize;if !ns.is_empty(){let len=ns.len();ns.rotate_left(seed%len)}for subject in ns.into_iter().take(3){let words=question_topics(cfg,h,c,&subject).await?;if let Some(first)=words.first(){let key=format!("search:{first}");let context=format!("Unmade questions people search for about {subject}:\n{}\nChoose one that best fits the channel and answer it accurately; do not force unrelated keywords.",words.iter().map(|x|format!("- {x}")).collect::<Vec<_>>().join("\n"));return Ok(Some(TopicPick{subject,source:n.into(),key,context,keywords:words}))}}Ok(None)},_=>Ok(None)}}
pub async fn pick(cfg:&EngineConfig,h:&History)->TopicPick{pick_from(cfg,h,None).await}
pub async fn pick_from(cfg:&EngineConfig,h:&History,source_override:Option<&str>)->TopicPick{
 if cfg.boolean("OFFLINE"){return TopicPick{subject:"octopus superpowers".into(),source:"manual".into(),..Default::default()}}
 let c=match reqwest::Client::builder().timeout(std::time::Duration::from_secs(20)).user_agent("PurffleEngine/0.1").build(){Ok(v)=>v,Err(_)=>return niche(cfg,h)};
 let list=if let Some(name)=source_override.filter(|v|!v.trim().is_empty()){vec![format!("{}:1",name.trim().to_ascii_lowercase())]}else{let configured=cfg.list("TOPIC_SOURCES");if configured.is_empty(){vec!["niche".into()]}else{configured}};let parsed=list.iter().map(|s|{let mut p=s.splitn(2,':');(p.next().unwrap_or("niche").trim().to_lowercase(),p.next().and_then(|v|v.parse::<f64>().ok()).unwrap_or(1.0).max(0.0))}).collect::<Vec<_>>();let total=parsed.iter().map(|x|x.1).sum::<f64>();let seed=SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos()%1_000_000_000;let mut target=seed as f64/1_000_000_000.0*total;let mut selected="niche";for (name,w) in &parsed{if *w>0.0{if target<*w{selected=name.as_str();break}target-=*w}}if selected=="niche"{return niche(cfg,h)}match source(selected,cfg,h,&c).await{Ok(Some(v))=>v,Ok(None)=>niche(cfg,h),Err(e)=>{tracing::warn!("Topic source {selected} failed: {e:#}; using niche");niche(cfg,h)}}}

pub async fn youtube_keywords(query:&str,cfg:&EngineConfig)->Vec<String>{
 let limit=cfg.number("SEO_KEYWORD_LIMIT").unwrap_or(8.0).clamp(1.0,15.0) as usize;
 youtube_keywords_with_limit(query,cfg,limit).await
}
pub async fn youtube_keywords_with_limit(query:&str,cfg:&EngineConfig,requested_limit:usize)->Vec<String>{
 let core=query.split_whitespace().take(6).collect::<Vec<_>>().join(" ");
 if core.is_empty(){return Vec::new();}
 let language=cfg.string("LANGUAGE").unwrap_or("en");
 let lang=language.split('-').next().unwrap_or("en");
 let geo=cfg.string("TRENDS_GEO").unwrap_or("US");
 let Ok(client)=reqwest::Client::builder().timeout(std::time::Duration::from_secs(8)).user_agent("PurffleEngine/0.1").build()else{return Vec::new();};
 let subject=crate::seo::subject_terms(&core);if subject.is_empty(){return Vec::new();}
 let need=2.min(subject.len());
 let mut seeds=vec![core.clone()];
 if lang=="en"{
  if let Some(main)=core.split_whitespace().find(|w|!crate::seo::subject_terms(w).is_empty()){
   seeds.extend([format!("why do {main}"),format!("why is {main}"),format!("how do {main}")]);
  }
 }
 let limit=requested_limit.clamp(1,15);
 let mut seen=std::collections::HashSet::new();let mut out=Vec::new();
 for seed in seeds{
  let response=client.get("https://suggestqueries.google.com/complete/search")
   .query(&[("client","firefox"),("ds","yt"),("hl",lang),("gl",geo),("q",seed.as_str())]).send().await;
  let Ok(response)=response else{continue;};let Ok(value)=response.json::<Value>().await else{continue;};
  for phrase in value.get(1).and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str){
   let cleaned=crate::seo::clean_phrase(phrase);
   if cleaned==crate::seo::clean_phrase(&seed)||!crate::seo::usable_phrase(&cleaned)
    ||!crate::seo::matches_subject(&cleaned,&subject,need)||!seen.insert(cleaned.clone()){continue;}
   out.push(cleaned);if out.len()>=limit{return out;}
  }
 }
 out
}

#[cfg(test)]
mod feed_link_tests{
 use super::*;
 #[test]
 fn atom_self_closing_link_href_is_extracted(){
  let entry=r#"<entry><title>Example</title><link rel="alternate" type="text/html" href="https://example.test/story?a=1&amp;b=2"/></entry>"#;
  assert_eq!(feed_link(entry),"https://example.test/story?a=1&b=2");
 }
 #[test]
 fn rss_text_link_is_extracted(){
  let entry="<item><title>Example</title><link>https://example.test/story</link></item>";
  assert_eq!(feed_link(entry),"https://example.test/story");
 }
 #[test]
 fn atom_prefers_alternate_over_other_link_relations(){
  let entry=r#"<entry><link rel="self" href="https://example.test/feed"/><link rel="alternate" href="https://example.test/article"/></entry>"#;
  assert_eq!(feed_link(entry),"https://example.test/article");
 }
}
