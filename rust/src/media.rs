//! Stock-media discovery and asset download adapters for Pexels, Pixabay and Wikimedia Commons.
use anyhow::{Context, Result};
use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{path::{Path,PathBuf},time::Duration};
use tokio::fs;

#[derive(Clone,Debug,Deserialize)]
pub struct MediaSearch { pub query:String, #[serde(default="default_kind")] pub kind:String, #[serde(default="default_orientation")] pub orientation:String, #[serde(default)] pub limit:usize, #[serde(default)] pub sources:Vec<String> }
fn default_kind()->String{"video".into()}
fn default_orientation()->String{"portrait".into()}

#[derive(Clone,Debug,Serialize)]
pub struct MediaAsset {
    pub source:String,pub id:String,pub title:String,pub url:String,pub preview:String,
    pub width:u32,pub height:u32,pub duration:Option<f64>,pub attribution:String,
}

#[derive(Clone)]
pub struct MediaClient { http:Client, pexels:Option<String>, pixabay:Option<String> }
impl MediaClient {
    pub fn new(timeout:Duration)->Result<Self>{
        Ok(Self{http:Client::builder().connect_timeout(Duration::from_secs(10)).timeout(timeout).pool_max_idle_per_host(8).build()?,
            pexels:std::env::var("PEXELS_API_KEY").ok().filter(|s|!s.trim().is_empty()),
            pixabay:std::env::var("PIXABAY_API_KEY").ok().filter(|s|!s.trim().is_empty())})
    }
    pub async fn search(&self,request:MediaSearch)->Result<Vec<MediaAsset>>{
        anyhow::ensure!(!request.query.trim().is_empty(),"media query cannot be empty");
        let limit=request.limit.clamp(1,30);
        let mut out=Vec::new();
        let allow=if request.sources.is_empty(){vec!["pexels".to_owned(),"pixabay".to_owned(),"commons".to_owned()]}else{request.sources.iter().map(|v|v.to_ascii_lowercase()).collect()};
        if allow.iter().any(|v|v=="pexels"){if let Some(key)=&self.pexels { out.extend(self.pexels_search(&request,key,limit).await.unwrap_or_default()); }}
        if allow.iter().any(|v|v=="pixabay"){if let Some(key)=&self.pixabay { out.extend(self.pixabay_search(&request,key,limit).await.unwrap_or_default()); }}
        if allow.iter().any(|v|v=="commons"||v=="wikimedia"){out.extend(self.commons_search(&request,limit).await.unwrap_or_default());}
        out.sort_by(|a,b| a.source.cmp(&b.source));
        out.truncate(limit);
        Ok(out)
    }
    async fn pexels_search(&self,r:&MediaSearch,key:&str,limit:usize)->Result<Vec<MediaAsset>>{
        let endpoint=if r.kind=="photo"{"https://api.pexels.com/v1/search"}else{"https://api.pexels.com/videos/search"};
        let body=self.http.get(endpoint).header("Authorization",key)
            .query(&[("query",r.query.as_str()),("orientation",r.orientation.as_str()),("per_page",&limit.to_string())])
            .send().await.context("Pexels search failed")?.error_for_status()?.json::<Value>().await?;
        let mut out=Vec::new();
        for item in body.get(if r.kind=="photo"{"photos"}else{"videos"}).and_then(Value::as_array).into_iter().flatten(){
            let files=if r.kind=="photo"{vec![item.get("src").cloned().unwrap_or(Value::Null)]}else{item.get("video_files").and_then(Value::as_array).cloned().unwrap_or_default()};
            let selected=files.iter().filter_map(|f|{
                let url=f.get("link").or_else(||f.get("large")).or_else(||f.get("original")).and_then(Value::as_str)?;
                let width=f.get("width").and_then(Value::as_u64).unwrap_or(0) as u32;
                let height=f.get("height").and_then(Value::as_u64).unwrap_or(0) as u32;
                Some((url.to_owned(),width,height))
            }).max_by_key(|(_,w,h)|w.saturating_mul(*h));
            if let Some((url,width,height))=selected{
                out.push(MediaAsset{source:"pexels".into(),id:item.get("id").map(Value::to_string).unwrap_or_default(),
                    title:item.get("alt").and_then(Value::as_str).unwrap_or(&r.query).into(),preview:item.pointer("/image").and_then(Value::as_str).unwrap_or("").into(),
                    url,width,height,duration:item.get("duration").and_then(Value::as_f64),
                    attribution:format!("Pexels: {}",item.pointer("/photographer").and_then(Value::as_str).unwrap_or("creator"))});
            }
        }
        Ok(out)
    }
    async fn pixabay_search(&self,r:&MediaSearch,key:&str,limit:usize)->Result<Vec<MediaAsset>>{
        let endpoint=if r.kind=="photo"{"https://pixabay.com/api/"}else{"https://pixabay.com/api/videos/"};
        let body=self.http.get(endpoint).query(&[("key",key),("q",r.query.as_str()),("orientation",if r.orientation=="portrait"{"vertical"}else{"horizontal"}),("per_page",&limit.to_string())])
            .send().await.context("Pixabay search failed")?.error_for_status()?.json::<Value>().await?;
        let mut out=Vec::new();
        for item in body.get("hits").and_then(Value::as_array).into_iter().flatten(){
            let (url,width,height,preview)=if r.kind=="photo"{
                (item.pointer("/largeImageURL").and_then(Value::as_str),item.get("imageWidth").and_then(Value::as_u64),item.get("imageHeight").and_then(Value::as_u64),item.pointer("/previewURL").and_then(Value::as_str))
            }else{
                let v=item.pointer("/videos/large").or_else(||item.pointer("/videos/medium")).or_else(||item.pointer("/videos/small"));
                (v.and_then(|x|x.get("url")).and_then(Value::as_str),v.and_then(|x|x.get("width")).and_then(Value::as_u64),v.and_then(|x|x.get("height")).and_then(Value::as_u64),v.and_then(|x|x.get("thumbnail")).and_then(Value::as_str))
            };
            if let Some(url)=url{
                out.push(MediaAsset{source:"pixabay".into(),id:item.get("id").map(Value::to_string).unwrap_or_default(),
                    title:item.get("tags").and_then(Value::as_str).unwrap_or(&r.query).into(),url:url.into(),preview:preview.unwrap_or("").into(),
                    width:width.unwrap_or(0) as u32,height:height.unwrap_or(0) as u32,duration:item.get("duration").and_then(Value::as_f64),
                    attribution:format!("Pixabay: {}",item.get("user").and_then(Value::as_str).unwrap_or("creator"))});
            }
        }
        Ok(out)
    }
    async fn commons_search(&self,r:&MediaSearch,limit:usize)->Result<Vec<MediaAsset>>{
        let mime=if r.kind=="photo"{"image"}else{"video"};
        let body=self.http.get("https://commons.wikimedia.org/w/api.php")
            .query(&[("action","query"),("generator","search"),("gsrsearch",&format!("{} filetype:{mime}",r.query)),("gsrnamespace","6"),("gsrlimit",&limit.to_string()),("prop","imageinfo"),("iiprop","url|extmetadata"),("iiurlwidth","900"),("format","json")])
            .header("User-Agent","PurffleRustEngine/0.1 (media discovery)")
            .send().await.context("Wikimedia Commons search failed")?.error_for_status()?.json::<Value>().await?;
        let mut out=Vec::new();
        if let Some(pages)=body.pointer("/query/pages").and_then(Value::as_object){
            for (id,item) in pages{
                let info=item.pointer("/imageinfo/0").unwrap_or(&Value::Null);
                let url=info.get("url").and_then(Value::as_str).unwrap_or("");
                if url.is_empty(){continue;}
                let meta=info.get("extmetadata").unwrap_or(&Value::Null);
                let attribution=meta.pointer("/Artist/value").and_then(Value::as_str).or_else(||meta.pointer("/Credit/value").and_then(Value::as_str)).unwrap_or("Wikimedia Commons contributor");
                out.push(MediaAsset{source:"commons".into(),id:id.clone(),title:item.get("title").and_then(Value::as_str).unwrap_or(&r.query).into(),
                    url:url.into(),preview:info.get("thumburl").and_then(Value::as_str).unwrap_or(url).into(),
                    width:info.get("width").and_then(Value::as_u64).unwrap_or(0) as u32,height:info.get("height").and_then(Value::as_u64).unwrap_or(0) as u32,
                    duration:None,attribution:attribution.chars().take(300).collect()});
            }
        }
        Ok(out)
    }
    pub async fn download(&self,url:&str,directory:&Path)->Result<PathBuf>{
        anyhow::ensure!(url.starts_with("https://"),"only HTTPS media URLs are accepted");
        fs::create_dir_all(directory).await?;
        let response=self.http.get(url).send().await?.error_for_status()?;
        let kind=response.headers().get(reqwest::header::CONTENT_TYPE).and_then(|v|v.to_str().ok()).unwrap_or("");
        let ext=if kind.contains("video"){"mp4"}else if kind.contains("png"){"png"}else if kind.contains("webp"){"webp"}else{"jpg"};
        let bytes=response.bytes().await?;
        anyhow::ensure!(!bytes.is_empty(),"downloaded media was empty");
        let digest=crate::cache::ContentCache::key(&[url.as_bytes()]);
        let path=directory.join(format!("{}.{}", &digest[..24],ext));
        let temp=path.with_extension(format!("{ext}.tmp"));
        fs::write(&temp,&bytes).await?;fs::rename(temp,&path).await?;
        Ok(path)
    }
}
