//! Stock-media discovery and asset download adapters for Pexels, Pixabay and Wikimedia Commons.
use anyhow::{Context, Result};
use reqwest::Client;
use regex::Regex;
use futures::StreamExt;
use tokio::io::AsyncWriteExt;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{collections::HashMap,path::{Path,PathBuf},sync::Arc,time::Duration};
use tokio::sync::Mutex;
use tokio::fs;

#[derive(Clone,Debug,Deserialize)]
pub struct MediaSearch { pub query:String, #[serde(default="default_kind")] pub kind:String, #[serde(default="default_orientation")] pub orientation:String, #[serde(default)] pub limit:usize, #[serde(default)] pub need_seconds:f64, #[serde(default)] pub prefer_4k:bool, #[serde(default)] pub sources:Vec<String> }
fn default_kind()->String{"video".into()}
fn default_orientation()->String{"portrait".into()}
fn default_media_kind()->String{"video".into()}

#[derive(Clone,Debug,Serialize,Deserialize)]
pub struct MediaAsset {
    pub source:String,pub id:String,pub title:String,pub url:String,pub preview:String,
    #[serde(default="default_media_kind")] pub kind:String,
    pub width:u32,pub height:u32,pub duration:Option<f64>,pub attribution:String,
    #[serde(default)] pub rank:usize, #[serde(default)] pub text:String, #[serde(default)] pub description:String, #[serde(default)] pub categories:String,
}


fn stem_media_word(word:&str)->String{
 let mut w=word.to_ascii_lowercase();
 if w.len()<=3{return w;}
 if w.ends_with("ies")&&w.len()>4{w.truncate(w.len()-3);w.push('y');}
 else if ["sses","shes","ches","xes","zes","uses"].iter().any(|suffix|w.ends_with(suffix)){w.truncate(w.len()-2);}
 else if w.ends_with('s')&&!["ss","us","is"].iter().any(|suffix|w.ends_with(suffix)){w.pop();}
 if w.ends_with("ing")&&w.len()>5{w.truncate(w.len()-3);}
 else if w.ends_with("ed")&&w.len()>4{w.truncate(w.len()-2);}
 let bytes=w.as_bytes();
 if w.len()>3&&bytes[w.len()-1]==bytes[w.len()-2]&&bytes[w.len()-1]!=b'l'&&bytes[w.len()-1]!=b's'{w.pop();}
 if w.len()>3&&w.ends_with('e'){w.pop();}
 w
}
pub(crate) fn media_terms(text:&str)->std::collections::HashSet<String>{
 const STOP:&[&str]=&["the","a","an","of","and","in","on","with","for","to","at","by","from","closeup","how","what","why","when","where","who","show","explain","describe","tell","make","create","communicate","communicates","communicating","communicated"];
 text.to_lowercase().split(|c:char|!c.is_alphanumeric()).filter(|w|w.len()>1&&!STOP.contains(w))
  .map(stem_media_word).map(|w|match w.as_str(){"people"=>"person".into(),"men"|"women"=>"person".into(),"children"=>"child".into(),_=>w}).collect()
}

fn query_variants(query:&str)->Vec<String>{
 // Match Python media.simplify_query/search fallback: keep concrete subject/action
 // words, not presentation language or instructions to the search engine.
 let stop=["the","a","an","of","and","in","on","with","for","to","at","by","from","into","about",
  "how","what","why","when","where","who","show","explain","describe","tell","make","create",
  "communicate","communicates","communicating","communicated","video","footage","photo","picture",
  "image","images","illustration","beautiful","amazing","surprising","closeup"];
 let words=query.to_lowercase().split(|c:char|!c.is_alphanumeric())
  .filter(|w|w.len()>1&&!stop.contains(w)).map(str::to_owned).collect::<Vec<_>>();
 let mut out=Vec::new();
 if words.len()>=3{out.push(words.iter().take(6).cloned().collect::<Vec<_>>().join(" "));}
 if words.len()>=2{out.push(words.iter().take(4).cloned().collect::<Vec<_>>().join(" "));}
 out.retain(|v|!v.is_empty()&&!v.eq_ignore_ascii_case(query));
 out.dedup();out.truncate(2);out
}
fn commons_query_expansions(query:&str)->Vec<String>{
 let q=query.to_ascii_lowercase();let mut out=Vec::new();
 if ["astrocyte","neuron","microscopy"].iter().any(|w|q.contains(w)){
  out.extend(["astrocytes neurons microscopy","astrocyte immunofluorescence","neurons glial cells microscopy","brain cells fluorescence microscopy"].map(str::to_owned));
 }
 if ["myelin","myelinated","nerve fiber","nerve fibers"].iter().any(|w|q.contains(w)){
  out.extend(["myelinated nerve fibers microscopy","myelin immunofluorescence","nerve fiber microscopy"].map(str::to_owned));
 }
 if q.contains("brain")&&["glowing","neon","light","illustration","visual"].iter().any(|w|q.contains(w)){
  out.extend(["brain neural network illustration","human brain MRI scan","brain scientific illustration"].map(str::to_owned));
 }
 if q.contains("brain")&&["sagittal","anatomy","section","mri"].iter().any(|w|q.contains(w)){
  out.extend(["human brain sagittal section","brain sagittal MRI","brain anatomy medical illustration"].map(str::to_owned));
 }
 if q.contains("black hole"){
  out.extend(["black hole accretion disk","black hole space astronomy","black hole illustration"].map(str::to_owned));
 }
 let mut seen=std::collections::HashSet::new();
 std::iter::once(query.trim().to_owned()).chain(out).filter(|v|!v.is_empty()&&seen.insert(v.to_ascii_lowercase())).collect()
}
pub(crate) fn director_search_query(prompt:&str)->String{
 let mut p=prompt.trim().to_owned();if p.is_empty(){return String::new();}
 let labels=["DIAGRAM / EXPLANATORY GRAPHIC:","ORIGINAL DRAWN ILLUSTRATION:","SYMBOLIC VISUAL METAPHOR:",
  "REAL-WORLD DOCUMENTARY FOOTAGE:","REALISTIC EDITORIAL PHOTOGRAPH:","FANTASY CINEMATIC FOOTAGE:","GAMEPLAY NATIVE FOOTAGE:"];
 for label in labels{if p.to_ascii_uppercase().starts_with(label){p=p[label.len()..].trim().to_owned();break;}}
 if let Some(pos)=p.to_ascii_uppercase().find("REUSABLE CHARACTER:"){p.truncate(pos);}
 if p.to_ascii_uppercase().starts_with("OPENING HOOK FRAME:"){
  if let Some(pos)=p.find(". "){p=p[pos+2..].to_owned();}
 }
 let mut sentence_end=None;
 for (index,ch) in p.char_indices(){
  if matches!(ch,'.'|'!'|'?')&&p[index+ch.len_utf8()..].chars().next().is_some_and(char::is_whitespace){sentence_end=Some(index+ch.len_utf8());break;}
 }
 let first=sentence_end.map(|end|&p[..end]).unwrap_or(&p);
 let generic=Regex::new(r"(?i)\b(cinematic|documentary-style|real-world|realistic|editorial|photograph|portrait|vertical|framing|no text|no letters|no watermark|clear|specific|visible|action|lighting|composition|illustration|footage|photography)\b").unwrap();
 let cleaned=generic.replace_all(first," ");
 let token_re=Regex::new(r"[A-Za-z0-9'-]+").unwrap();
 let words=token_re.find_iter(&cleaned).take(9).map(|m|m.as_str().trim_matches(['-','\''])).filter(|w|!w.is_empty()).collect::<Vec<_>>();
 let candidate=words.join(" ");
 if candidate.split_whitespace().count()<2{String::new()}else{candidate}
}
fn strip_metadata_html(value:&str)->String{
 let mut out=String::with_capacity(value.len());let mut inside=false;
 for ch in value.chars(){match ch{'<' => inside=true,'>' => inside=false,_ if !inside=>out.push(ch),_=>{}}}
 out.split_whitespace().collect::<Vec<_>>().join(" ")
}
fn media_url_slug(url:&str)->String{
 let slug=url.trim_end_matches('/').rsplit('/').next().unwrap_or("").split('?').next().unwrap_or("");
 slug.split(|ch|ch=='-'||ch=='_').filter(|word|!word.is_empty()&&!word.chars().all(|ch|ch.is_ascii_digit())).collect::<Vec<_>>().join(" ")
}
fn commons_license_allowed(meta:&Value)->bool{
 let clean=|key:&str|meta.pointer(&format!("/{key}/value")).and_then(Value::as_str).unwrap_or("").to_lowercase();
 let license=clean("LicenseShortName");let terms=clean("UsageTerms");
 if license.trim().is_empty(){return false;}
 let combined=format!("{license} {terms}");
 !combined.contains("noncommercial")&&!combined.contains("non-commercial")&&!combined.contains("by-nc")&&!combined.contains("nc 4.0")
  &&!combined.contains("no derivatives")&&!combined.contains("no-derivatives")&&!combined.contains("by-nd")&&!combined.contains("by nd")
  &&!combined.contains("nd 2.0")&&!combined.contains("nd 3.0")&&!combined.contains("nd 4.0")
  &&(combined.contains("public domain")||combined.contains("cc0")||combined.contains("cc by")||combined.contains("cc-by"))
}

fn media_relevance(item:&MediaAsset,query:&str)->f64{
 let want=media_terms(query);
 if want.is_empty(){return 0.0;}
 let presentation=media_terms("beautiful amazing surprising photo picture photograph image images illustration video clip");
 let subject=want.difference(&presentation).cloned().collect::<std::collections::HashSet<_>>();
 if subject.is_empty(){return 0.0;}
 let searchable=format!("{} {} {}",item.text,item.description,item.categories);
 if item.source!="commons"&&searchable.trim().is_empty(){return 0.5;}
 if item.source=="commons"{
  let filename=media_terms(&item.title);
  let categories=media_terms(&item.categories);
  let description=media_terms(&item.description);
  let filename_hits=subject.intersection(&filename).count();
  let category_hits=subject.intersection(&categories).count();
  let description_hits=subject.intersection(&description).count();
  // Python counts independent filename/category evidence as a set union.
  // Adding the two counts double-counted words present in both fields and let
  // weak Commons matches pass the strict subject gate.
  let strong_hits=filename.union(&categories).filter(|word|subject.contains(*word)).count();
  if filename_hits==0{return 0.0;}
  let missing=subject.iter().filter(|w|!filename.contains(*w)&&!categories.contains(*w)).map(String::as_str).collect::<std::collections::HashSet<_>>();
  if missing.iter().any(|w|["antarctica","arctic","moon","mars","earth"].contains(w)){return 0.0;}
  if subject.len()>=3&&strong_hits<2{return 0.0;}
  let filename_score=filename_hits as f64/subject.len() as f64;
  let category_score=category_hits as f64/subject.len() as f64;
  let description_score=description_hits as f64/subject.len() as f64;
  return (0.70*filename_score+0.20*category_score+0.10*description_score).min(1.0);
 }
 let evidence=media_terms(&searchable);
 let hits=subject.intersection(&evidence).count();
 if hits==0{return 0.0;}
 hits as f64/subject.len() as f64
}
fn media_score(item:&MediaAsset,request:&MediaSearch)->f64{
 let relevance=media_relevance(item,&request.query);
 let shape=if item.height>item.width{"portrait"}else if item.width>item.height{"landscape"}else{"square"};
 let mut score=4.0*relevance+2.0/(1.0+0.25*item.rank as f64);
 if shape==request.orientation||(request.orientation=="square"&&item.width>0&&item.height>0){score+=2.5;}
 if item.kind=="video"&&item.duration.is_some(){let duration=item.duration.unwrap_or(0.0);let need=request.need_seconds.max(0.0);if need>0.0{score+=if duration>=need{2.0}else if duration>=need*0.6{1.0}else{0.0};}}
 if item.width.min(item.height)>=1080{score+=1.0;}
 score
}

#[derive(Clone,Serialize,Deserialize)]
struct SearchCacheEntry{saved_at:i64,items:Vec<MediaAsset>}
#[derive(Clone)]
pub struct MediaClient { http:Client, pexels:Option<String>, pixabay:Option<String>,cache:Arc<Mutex<HashMap<String,SearchCacheEntry>>>,cache_path:PathBuf }
impl MediaClient {
    pub fn new(timeout:Duration)->Result<Self>{
        let media_dir=std::env::var("MEDIA_DIR").unwrap_or_else(|_|"media".into());
        Ok(Self{http:Client::builder().connect_timeout(Duration::from_secs(10)).timeout(timeout).pool_max_idle_per_host(8).build()?,
            pexels:std::env::var("PEXELS_API_KEY").ok().filter(|s|!s.trim().is_empty()),
            pixabay:std::env::var("PIXABAY_API_KEY").ok().filter(|s|!s.trim().is_empty()),
            cache:Arc::new(Mutex::new(HashMap::new())),cache_path:PathBuf::from(media_dir).join(".purffle_search_cache_rust.json")})
    }
    async fn send_with_retry<F>(&self,mut build:F,label:&str)->Result<reqwest::Response>
    where F:FnMut()->reqwest::RequestBuilder{
        let mut last=String::new();
        for attempt in 0..3{
            match build().send().await{
                Ok(response) if response.status().is_success()=>return Ok(response),
                Ok(response)=>{
                    let status=response.status();let body=response.text().await.unwrap_or_default();
                    last=format!("HTTP {status}: {}",body.chars().take(400).collect::<String>());
                    if !status.is_server_error()&&status!=reqwest::StatusCode::TOO_MANY_REQUESTS{
                        anyhow::bail!("{label} failed: {last}");
                    }
                }
                Err(error)=>last=error.to_string(),
            }
            if attempt<2{tokio::time::sleep(std::time::Duration::from_secs((attempt+1) as u64)).await;}
        }
        anyhow::bail!("{label} failed after three attempts: {last}")
    }
    pub async fn search(&self,request:MediaSearch)->Result<Vec<MediaAsset>>{
        anyhow::ensure!(!request.query.trim().is_empty(),"media query cannot be empty");
        let limit=request.limit.clamp(1,30);
        let cache_key=format!("{}|{}|{}|{}|{}|{:.2}|{}",request.sources.join(","),request.kind,request.orientation,limit,request.query.trim().to_lowercase(),request.need_seconds,request.prefer_4k);
        let now=chrono::Utc::now().timestamp();
        {
            let mut cache=self.cache.lock().await;
            if cache.is_empty(){
                if let Ok(raw)=fs::read_to_string(&self.cache_path).await{
                    if let Ok(saved)=serde_json::from_str::<HashMap<String,SearchCacheEntry>>(&raw){*cache=saved;}
                }
            }
            if let Some(entry)=cache.get(&cache_key){
                let ttl=if entry.items.is_empty(){900}else{86400};
                if now-entry.saved_at<ttl{return Ok(entry.items.clone());}
            }
        }
        let mut out=Vec::new();
        let allow=if request.sources.is_empty(){vec!["commons".to_owned(),"pixabay".to_owned(),"pexels".to_owned()]}else{request.sources.iter().map(|v|v.to_ascii_lowercase()).collect()};
        if allow.iter().any(|v|v=="commons"||v=="wikimedia"){out.extend(self.commons_search(&request,limit).await.unwrap_or_default());}
        if let Some(key)=&self.pixabay{
            if allow.iter().any(|v|v=="pixabay"){
                let mut found=self.pixabay_search(&request,key,limit).await.unwrap_or_default();
                if found.is_empty()&&request.kind!="photo"{let mut photos=request.clone();photos.kind="photo".into();found=self.pixabay_search(&photos,key,limit).await.unwrap_or_default();}
                out.extend(found);
            }
            if allow.iter().any(|v|v=="pixabay-photos"){
                let mut photos=request.clone();photos.kind="photo".into();
                out.extend(self.pixabay_search(&photos,key,limit).await.unwrap_or_default());
            }
        }
        if let Some(key)=&self.pexels{
            if allow.iter().any(|v|v=="pexels"){
                let mut found=self.pexels_search(&request,key,limit).await.unwrap_or_default();
                if found.is_empty()&&request.kind!="photo"{let mut photos=request.clone();photos.kind="photo".into();found=self.pexels_search(&photos,key,limit).await.unwrap_or_default();}
                out.extend(found);
            }
            if allow.iter().any(|v|v=="pexels-photos"){
                let mut photos=request.clone();photos.kind="photo".into();
                out.extend(self.pexels_search(&photos,key,limit).await.unwrap_or_default());
            }
        }
        // Expand only when the exact query produced no candidates; retain its subject nouns.
        if out.is_empty(){
            // Provider fallbacks retain the subject nouns. Commons additionally gets
            // domain-aware scientific/astronomy phrases instead of generic word truncation.
            let mut variants=query_variants(&request.query);
            if allow.iter().any(|v|v=="commons"||v=="wikimedia"){
                for candidate in commons_query_expansions(&request.query).into_iter().skip(1){
                    if !variants.iter().any(|v|v.eq_ignore_ascii_case(&candidate)){variants.push(candidate);}
                }
            }
            for variant in variants{
                let mut relaxed=request.clone();relaxed.query=variant;
                if allow.iter().any(|v|v=="commons"||v=="wikimedia"){out.extend(self.commons_search(&relaxed,limit).await.unwrap_or_default());}
                if let Some(key)=&self.pixabay{
                    if allow.iter().any(|v|v=="pixabay"){
                        let mut found=self.pixabay_search(&relaxed,key,limit).await.unwrap_or_default();
                        if found.is_empty()&&relaxed.kind!="photo"{let mut photos=relaxed.clone();photos.kind="photo".into();found=self.pixabay_search(&photos,key,limit).await.unwrap_or_default();}
                        out.extend(found);
                    }
                    if allow.iter().any(|v|v=="pixabay-photos"){let mut photos=relaxed.clone();photos.kind="photo".into();out.extend(self.pixabay_search(&photos,key,limit).await.unwrap_or_default());}
                }
                if let Some(key)=&self.pexels{
                    if allow.iter().any(|v|v=="pexels"){
                        let mut found=self.pexels_search(&relaxed,key,limit).await.unwrap_or_default();
                        if found.is_empty()&&relaxed.kind!="photo"{let mut photos=relaxed.clone();photos.kind="photo".into();found=self.pexels_search(&photos,key,limit).await.unwrap_or_default();}
                        out.extend(found);
                    }
                    if allow.iter().any(|v|v=="pexels-photos"){let mut photos=relaxed.clone();photos.kind="photo".into();out.extend(self.pexels_search(&photos,key,limit).await.unwrap_or_default());}
                }
                if !out.is_empty(){break;}
            }
        }
        // Relevance-first selection: a source preference must not outrank a better visual match.
        out.sort_by(|a,b|media_score(b,&request).total_cmp(&media_score(a,&request)));
        out.dedup_by(|a,b|a.url==b.url);
        out.truncate(limit);
        {
            let mut cache=self.cache.lock().await;
            cache.insert(cache_key,SearchCacheEntry{saved_at:now,items:out.clone()});
            cache.retain(|_,entry|now-entry.saved_at<86400||entry.items.is_empty()&&now-entry.saved_at<900);
            if cache.len()>500{
                let mut entries=cache.iter().map(|(k,v)|(k.clone(),v.saved_at)).collect::<Vec<_>>();
                entries.sort_by(|a,b|b.1.cmp(&a.1));
                let keep=entries.into_iter().take(500).map(|v|v.0).collect::<std::collections::HashSet<_>>();
                cache.retain(|k,_|keep.contains(k));
            }
            if let Some(parent)=self.cache_path.parent(){let _=fs::create_dir_all(parent).await;}
            if let Ok(encoded)=serde_json::to_vec(&*cache){
                let temp=self.cache_path.with_extension("tmp");
                if fs::write(&temp,encoded).await.is_ok(){let _=fs::rename(temp,&self.cache_path).await;}
            }
        }
        Ok(out)
    }
    async fn pexels_search(&self,r:&MediaSearch,key:&str,limit:usize)->Result<Vec<MediaAsset>>{
        let endpoint=if r.kind=="photo"{"https://api.pexels.com/v1/search"}else{"https://api.pexels.com/videos/search"};
        let per_page=limit.min(15).max(1).to_string();
        let body=self.send_with_retry(||self.http.get(endpoint).header("Authorization",key)
            .query(&[("query",r.query.as_str()),("orientation",r.orientation.as_str()),("per_page",per_page.as_str()),("size","medium")]),"Pexels search").await?.json::<Value>().await?;
        let mut out=Vec::new();
        for (rank,item) in body.get(if r.kind=="photo"{"photos"}else{"videos"}).and_then(Value::as_array).into_iter().flatten().enumerate(){
            let files=if r.kind=="photo"{vec![item.get("src").cloned().unwrap_or(Value::Null)]}else{item.get("video_files").and_then(Value::as_array).cloned().unwrap_or_default()};
            let selected=files.iter().filter_map(|f|{
                let url_value=if r.kind=="photo"{f.get("original").or_else(||f.get("large"))}else{f.get("link")};
                let url=url_value.and_then(Value::as_str)?;
                let width=f.get("width").and_then(Value::as_u64).unwrap_or(0) as u32;
                let height=f.get("height").and_then(Value::as_u64).unwrap_or(0) as u32;
                if width==0||height==0{return None;}
                if r.kind!="photo"&&f.get("file_type").and_then(Value::as_str).unwrap_or("video/mp4")!="video/mp4"{return None;}
                Some((url.to_owned(),width,height))
            }).max_by(|(_,aw,ah),(_,bw,bh)|{
                let a=(*aw).min(*ah);let b=(*bw).min(*bh);let cap=if r.prefer_4k{4096}else{2160};
                let ag=a>=1080&&a<=cap;let bg=b>=1080&&b<=cap;
                match (ag,bg){(true,false)=>std::cmp::Ordering::Greater,(false,true)=>std::cmp::Ordering::Less,
                    (true,true)=>if r.prefer_4k{a.cmp(&b)}else{b.cmp(&a)},_=>a.cmp(&b)}
            });
            if let Some((url,width,height))=selected{
                let url=if r.kind=="photo"{format!("{url}{}auto=compress&cs=tinysrgb&h=2400",if url.contains("?"){"&"}else{"?"})}else{url};
                let alt=item.get("alt").and_then(Value::as_str).unwrap_or("");
                let slug=item.get("url").and_then(Value::as_str).map(media_url_slug).unwrap_or_default();
                let tags=item.get("tags").and_then(Value::as_array).map(|v|v.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(" ")).unwrap_or_default();
                let searchable=format!("{slug} {alt} {tags}");
                out.push(MediaAsset{source:if r.kind=="photo"{"pexels-photo"}else{"pexels"}.into(),id:item.get("id").map(Value::to_string).unwrap_or_default(),
                    title:if alt.is_empty(){r.query.clone()}else{alt.into()},preview:item.pointer("/image").or_else(||item.pointer("/src/medium")).or_else(||item.pointer("/src/large")).and_then(Value::as_str).unwrap_or("").into(),
                    url,kind:r.kind.clone(),width,height,duration:item.get("duration").and_then(Value::as_f64),
                    attribution:format!("Pexels: {}",item.pointer("/photographer").and_then(Value::as_str).unwrap_or("creator")),rank,text:searchable,description:String::new(),categories:String::new()});
            }
        }
        Ok(out)
    }
    async fn pixabay_search(&self,r:&MediaSearch,key:&str,limit:usize)->Result<Vec<MediaAsset>>{
        let endpoint=if r.kind=="photo"{"https://pixabay.com/api/"}else{"https://pixabay.com/api/videos/"};
        let query=r.query.chars().take(100).collect::<String>();
        let body=if r.kind=="photo"{
            let orientation=match r.orientation.as_str(){"portrait"=>"vertical","landscape"=>"horizontal",_=>"all"};
            self.send_with_retry(||self.http.get(endpoint).query(&[("key",key),("q",query.as_str()),("image_type","photo"),("orientation",orientation),("per_page","20"),("safesearch","true")]),"Pixabay photo search").await?.json::<Value>().await?
        }else{
            self.send_with_retry(||self.http.get(endpoint).query(&[("key",key),("q",query.as_str()),("per_page","20"),("safesearch","true")]),"Pixabay video search").await?.json::<Value>().await?
        };
        let mut out=Vec::new();
        for (rank,item) in body.get("hits").and_then(Value::as_array).into_iter().flatten().enumerate(){
            let (url,width,height,preview)=if r.kind=="photo"{
                (item.pointer("/largeImageURL").and_then(Value::as_str),item.get("imageWidth").and_then(Value::as_u64),item.get("imageHeight").and_then(Value::as_u64),item.pointer("/previewURL").and_then(Value::as_str))
            }else{
                let v=if r.prefer_4k{item.pointer("/videos/large").or_else(||item.pointer("/videos/medium")).or_else(||item.pointer("/videos/small"))}else{item.pointer("/videos/medium").or_else(||item.pointer("/videos/large")).or_else(||item.pointer("/videos/small"))};
                (v.and_then(|x|x.get("url")).and_then(Value::as_str),v.and_then(|x|x.get("width")).and_then(Value::as_u64),v.and_then(|x|x.get("height")).and_then(Value::as_u64),v.and_then(|x|x.get("thumbnail")).and_then(Value::as_str))
            };
            if let Some(url)=url{
                out.push(MediaAsset{source:if r.kind=="photo"{"pixabay-photo"}else{"pixabay"}.into(),id:item.get("id").map(Value::to_string).unwrap_or_default(),
                    title:item.get("tags").and_then(Value::as_str).unwrap_or(&r.query).into(),url:url.into(),preview:preview.unwrap_or("").into(),
                    kind:r.kind.clone(),width:width.unwrap_or(0) as u32,height:height.unwrap_or(0) as u32,duration:item.get("duration").and_then(Value::as_f64),
                    attribution:format!("Pixabay: {}",item.get("user").and_then(Value::as_str).unwrap_or("creator")),rank,text:item.get("tags").and_then(Value::as_str).unwrap_or("").to_owned(),description:String::new(),categories:String::new()});
            }
        }
        Ok(out)
    }
    async fn commons_search(&self,r:&MediaSearch,limit:usize)->Result<Vec<MediaAsset>>{
        let body=self.send_with_retry(||self.http.get("https://commons.wikimedia.org/w/api.php")
            .query(&[("action","query"),("generator","search"),("gsrsearch",r.query.as_str()),("gsrnamespace","6"),("gsrlimit","25"),("prop","imageinfo|categories"),("cllimit","max"),("iiprop","url|size|mime|extmetadata"),("format","json")])
            .header("User-Agent","PurffleRustEngine/0.1 (media discovery)"),"Wikimedia Commons search").await?.json::<Value>().await?;
        let mut out=Vec::new();
        if let Some(pages)=body.pointer("/query/pages").and_then(Value::as_object){
            for (fallback_rank,(_id,item)) in pages.iter().enumerate(){
                let rank=item.get("index").and_then(Value::as_u64).map(|v|v as usize).unwrap_or(fallback_rank);
                let info=item.pointer("/imageinfo/0").unwrap_or(&Value::Null);
                let url=info.get("url").and_then(Value::as_str).unwrap_or("");
                if url.is_empty(){continue;}
                let meta=info.get("extmetadata").unwrap_or(&Value::Null);
                if !commons_license_allowed(meta){continue;}
                let mime=info.get("mime").and_then(Value::as_str).unwrap_or("").to_ascii_lowercase();
                if !["image/jpeg","image/png","video/webm","video/ogg","video/mp4"].contains(&mime.as_str()){continue;}
                let page_title=item.get("title").and_then(Value::as_str).unwrap_or(&r.query);
                let filename=page_title.strip_prefix("File:").unwrap_or(page_title).replace('_'," ");
                let categories=item.get("categories").and_then(Value::as_array).map(|a|a.iter().filter_map(|v|v.get("title").and_then(Value::as_str)).map(|v|v.strip_prefix("Category:").unwrap_or(v)).collect::<Vec<_>>().join(" ")).unwrap_or_default();
                let description=strip_metadata_html(meta.pointer("/ImageDescription/value").and_then(Value::as_str).unwrap_or(""));
                let attribution=strip_metadata_html(meta.pointer("/Artist/value").and_then(Value::as_str).or_else(||meta.pointer("/Credit/value").and_then(Value::as_str)).unwrap_or("Wikimedia Commons contributor"));
                let width=info.get("width").and_then(Value::as_u64).unwrap_or(0) as u32;
                let height=info.get("height").and_then(Value::as_u64).unwrap_or(0) as u32;
                if r.orientation=="portrait"&&width>0&&height>0&&width as u64>height as u64*2{continue;}
                let searchable=format!("{filename} {description} {categories}");
                let kind=if mime.starts_with("video/"){"video"}else{"photo"};
                out.push(MediaAsset{source:"commons".into(),id:filename.clone(),title:filename,
                    url:url.into(),preview:info.get("thumburl").and_then(Value::as_str).unwrap_or(url).into(),
                    kind:kind.into(),width,height,duration:info.get("duration").and_then(Value::as_f64),
                    attribution:attribution.chars().take(300).collect(),rank,text:searchable,description,categories});
            }
        }
        Ok(out)
    }
    pub async fn download(&self,url:&str,directory:&Path)->Result<PathBuf>{
        anyhow::ensure!(url.starts_with("https://"),"only HTTPS media URLs are accepted");
        fs::create_dir_all(directory).await?;
        let response=self.send_with_retry(||self.http.get(url),"stock media download").await?;
        let kind=response.headers().get(reqwest::header::CONTENT_TYPE).and_then(|v|v.to_str().ok()).unwrap_or("").to_ascii_lowercase();
        let ext=if kind.contains("video"){"mp4"}else if kind.contains("png"){"png"}else if kind.contains("webp"){"webp"}else if kind.contains("gif"){"gif"}else{"jpg"};
        let declared=response.content_length().unwrap_or(0);
        anyhow::ensure!(declared<=2*1024*1024*1024,"media download exceeds the 2 GiB safety limit");
        let digest=crate::cache::ContentCache::key(&[url.as_bytes()]);
        let path=directory.join(format!("{}.{}", &digest[..24],ext));
        if path.is_file(){return Ok(path);}
        let temp=path.with_extension(format!("{ext}.{}.part",std::process::id()));
        let mut file=fs::File::create(&temp).await?;
        let mut stream=response.bytes_stream();let mut written=0u64;
        while let Some(chunk)=stream.next().await{
            let chunk=chunk?;written=written.saturating_add(chunk.len() as u64);
            anyhow::ensure!(written<=2*1024*1024*1024,"media download exceeded the 2 GiB safety limit");
            file.write_all(&chunk).await?;
        }
        file.flush().await?;drop(file);
        anyhow::ensure!(written>0,"downloaded media was empty");
        fs::rename(&temp,&path).await?;
        Ok(path)
    }
}

#[cfg(test)]
mod tests{
 use super::*;
 use serde_json::json;
 #[test]fn media_slug_omits_numeric_provider_ids(){
  assert_eq!(media_url_slug("https://www.pexels.com/video/octopus-swimming-in-the-sea-2169880/"),"octopus swimming in the sea");
 }
 #[test]fn commons_accepts_attribution_and_public_domain_licences(){
  assert!(commons_license_allowed(&json!({"LicenseShortName":{"value":"CC BY-SA 4.0"}})));
  assert!(commons_license_allowed(&json!({"LicenseShortName":{"value":"Public domain"}})));
 }
 #[test]fn commons_requires_a_python_accepted_named_license(){
  assert!(!commons_license_allowed(&json!({"UsageTerms":{"value":"CC BY 4.0"}})));
  assert!(!commons_license_allowed(&json!({"LicenseShortName":{"value":"Creative Commons Sampling Plus"},"UsageTerms":{"value":"Creative Commons"}})));
 }
 #[test]fn commons_rejects_noncommercial_and_no_derivatives(){
  assert!(!commons_license_allowed(&json!({"LicenseShortName":{"value":"CC BY-NC 4.0"}})));
  assert!(!commons_license_allowed(&json!({"LicenseShortName":{"value":"CC BY-ND 4.0"}})));
 }
 #[test]fn adaptive_search_keeps_subject_words(){
  assert_eq!(query_variants("How the human brain processes visual information"),vec!["human brain processes visual information","human brain processes visual"]);
 }
 #[test]fn commons_expansion_covers_scientific_and_astronomy_queries(){
  let brain=commons_query_expansions("glowing brain anatomy visual");
  assert!(brain.iter().any(|q|q=="brain neural network illustration"));
  assert!(brain.iter().any(|q|q=="human brain sagittal section"));
  let astro=commons_query_expansions("astrocyte microscopy");
  assert!(astro.iter().any(|q|q=="astrocyte immunofluorescence"));
  let space=commons_query_expansions("black hole mystery");
  assert!(space.iter().any(|q|q=="black hole accretion disk"));
 }
 #[test]fn director_query_discards_mode_and_style_boilerplate(){
  assert_eq!(director_search_query("REAL-WORLD DOCUMENTARY FOOTAGE: Octopus swimming through kelp. Cinematic portrait framing, no text."),"Octopus swimming through kelp");
  assert_eq!(director_search_query("REUSABLE CHARACTER: The explorer. A close-up of a face."),"");
 }
 #[test]fn director_query_uses_python_word_boundaries_and_sentence_splitting(){
  assert_eq!(director_search_query("Unrealistic octopus footage. More details."),"Unrealistic octopus");
  assert_eq!(director_search_query("Octopus.Continues swimming"),"Octopus Continues swimming");
 }
 #[test]fn media_terms_match_inflections_like_python(){
  let terms=media_terms("Octopuses are swimming through cities");
  assert!(terms.contains("octopus"));assert!(terms.contains("swim"));assert!(terms.contains("city"));
  assert!(!media_terms("how to show the image").contains("show"));
 }
 #[test]fn photo_fallback_is_not_penalized_for_missing_duration(){
  let request=MediaSearch{query:"octopus".into(),kind:"video".into(),orientation:"portrait".into(),limit:10,need_seconds:20.0,prefer_4k:false,sources:vec![]};
  let item=MediaAsset{source:"pexels-photo".into(),id:"1".into(),title:"Octopus".into(),url:"https://example.com/a.jpg".into(),preview:String::new(),kind:"photo".into(),width:1080,height:1920,duration:None,attribution:String::new(),rank:0,text:"octopus".into(),description:String::new(),categories:String::new()};
  assert!(media_score(&item,&request)>8.0);
 }
 #[test]fn noncommons_relevance_uses_description_and_categories(){
  let mut item=MediaAsset{source:"pexels".into(),id:"1".into(),title:"".into(),url:"https://example.com/a.mp4".into(),preview:String::new(),kind:"video".into(),width:1080,height:1920,duration:Some(20.0),attribution:String::new(),rank:0,text:String::new(),description:"octopus underwater".into(),categories:String::new()};
  assert!(media_relevance(&item,"octopus underwater")>0.9);
  item.description.clear();item.categories.clear();assert_eq!(media_relevance(&item,"octopus underwater"),0.5);
 }
 #[test]fn media_score_uses_python_relevance_rank_shape_and_duration(){
  let request=MediaSearch{query:"octopus swimming".into(),kind:"video".into(),orientation:"portrait".into(),limit:10,need_seconds:10.0,prefer_4k:false,sources:vec![]};
  let make=|rank:usize,duration:f64|MediaAsset{source:"pexels".into(),id:rank.to_string(),title:"Octopus swimming".into(),url:"https://example.com/a.mp4".into(),preview:String::new(),kind:"video".into(),width:1080,height:1920,duration:Some(duration),attribution:String::new(),rank,text:"Octopus swimming underwater".into(),description:String::new(),categories:String::new()};
  assert!(media_score(&make(0,12.0),&request)>media_score(&make(4,2.0),&request));
 }
 #[test]fn commons_relevance_requires_filename_and_uses_category_evidence(){
  let base=MediaAsset{source:"commons".into(),id:"1".into(),title:"File:Octopus.jpg".into(),url:"https://example.com/a.jpg".into(),preview:String::new(),kind:"photo".into(),width:1600,height:900,duration:None,attribution:String::new(),rank:0,text:String::new(),description:"marine animal".into(),categories:"Octopus marine animal".into()};
  assert!(media_relevance(&base,"octopus marine animal")>0.0);
  let mut unrelated=base.clone();unrelated.title="File:Ocean.jpg".into();
  assert_eq!(media_relevance(&unrelated,"octopus marine animal"),0.0);
 }
 #[test]fn commons_does_not_double_count_filename_and_category_overlap(){
  let item=MediaAsset{source:"commons".into(),id:"1".into(),title:"File:Octopus.jpg".into(),url:"https://example.com/a.jpg".into(),preview:String::new(),kind:"photo".into(),width:1600,height:900,duration:None,attribution:String::new(),rank:0,text:String::new(),description:"marine animal".into(),categories:"Octopus".into()};
  // Python requires two distinct strong clues for a three-term subject.
  // "octopus" appearing in both filename and categories is still only one clue.
  assert_eq!(media_relevance(&item,"octopus marine animal"),0.0);
 }
}
