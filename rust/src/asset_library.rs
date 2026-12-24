//! Persistent, content-addressed visual asset library.
//! Mirrors the Python asset index contract while keeping files in the configured media tree.
use anyhow::{Context,Result};
use serde::{Deserialize,Serialize};
use sha2::{Digest,Sha256};
use std::{collections::BTreeMap,fs,path::{Path,PathBuf},sync::{Mutex,OnceLock}};
const MAX_ASSETS:usize=300;
const CANONICAL_CHARACTERS:&[&str]=&["purffle_narrator","purffle_detective","purffle_scientist","purffle_explorer","purffle_mystery"];

#[derive(Clone,Debug,Serialize,Deserialize)]
pub struct AssetRecord {
    #[serde(rename="id",alias="key")] pub key:String,
    pub query:String,
    pub prompt:String,
    pub width:u32,
    pub height:u32,
    #[serde(default)] pub variation:u32,
    #[serde(rename="file",alias="path",default)] pub path:String,
    pub created_at:String,
    #[serde(default)] pub character:String,
    #[serde(default)] pub style_key:String,
    #[serde(default)] pub visual_type:String,
    #[serde(default)] pub uses:u64,
    #[serde(default)] pub last_used_at:String,
    #[serde(default)] pub metadata:BTreeMap<String,String>,
}
fn lock()-> &'static Mutex<()> { static LOCK:OnceLock<Mutex<()>>=OnceLock::new();LOCK.get_or_init(||Mutex::new(())) }
fn index_path(root:&Path)->PathBuf{root.join("index.json")}
/// Resolve only files stored directly in the asset directory; an edited index must
/// never be able to make gallery or cleanup operations follow paths outside it.
fn safe_asset_file(root:&Path,relative:&str)->Option<PathBuf>{
 let rel=Path::new(relative);
 if relative.is_empty()||rel.is_absolute()||rel.components().count()!=1||rel.file_name()?.to_str()?!=relative{return None;}
 let base=fs::canonicalize(root).ok()?;let file=fs::canonicalize(root.join(rel)).ok()?;
 (file.is_file()&&file.parent()==Some(base.as_path())).then_some(file)
}
fn read_index(root:&Path)->Result<BTreeMap<String,AssetRecord>>{
 let p=index_path(root);if !p.exists(){return Ok(BTreeMap::new());}
 let raw=fs::read_to_string(&p).with_context(||format!("read asset index {}",p.display()))?;
 Ok(serde_json::from_str(&raw).unwrap_or_default())
}
fn write_index(root:&Path,index:&BTreeMap<String,AssetRecord>)->Result<()>{
 fs::create_dir_all(root)?;let path=index_path(root);let temp=root.join("index.json.tmp");
 fs::write(&temp,serde_json::to_vec_pretty(index)?)?;fs::rename(temp,path)?;Ok(())
}
/// Match Python asset_library.asset_key exactly so Rust and Python share one cache namespace.
/// Character assets intentionally ignore scene wording and variation.
pub fn asset_key_full(query:&str,prompt:&str,width:u32,height:u32,variation:u32,mode:&str,style_key:&str)->String{
 let parts=if mode=="character"{
  serde_json::json!(["character",style_key.trim().to_lowercase(),width,height])
 }else{
  serde_json::json!([query.trim().to_lowercase(),prompt.trim().to_lowercase(),width,height,variation,mode,style_key.trim().to_lowercase()])
 };
 let payload=serde_json::to_vec(&parts).unwrap_or_default();
 hex::encode(Sha256::digest(payload))[..24].to_owned()
}
/// Backwards-compatible key helper for existing callers that only supply a character key.
pub fn asset_key(query:&str,prompt:&str,width:u32,height:u32,variation:u32,character:&str)->String{
 asset_key_full(query,prompt,width,height,variation,if character.is_empty(){""}else{"character"},character)
}
/// Return a verified asset path only when its indexed filename is the expected content key.
pub fn asset_path(root:impl AsRef<Path>,key:&str)->Result<Option<PathBuf>>{
 if key.len()!=24||!key.bytes().all(|b|b.is_ascii_digit()||(b'a'..=b'f').contains(&b)){return Ok(None);}
 let root=root.as_ref();let _guard=lock().lock().unwrap_or_else(|e|e.into_inner());let index=read_index(root)?;
 let Some(record)=index.get(key) else{return Ok(None);};
 let expected=format!("{key}.png");
 if record.path!=expected{return Ok(None);}
 let path=root.join(expected);
 if !path.is_file(){return Ok(None);}
 let canonical_root=fs::canonicalize(root)?;let canonical_file=fs::canonicalize(&path)?;
 Ok((canonical_file.parent()==Some(canonical_root.as_path())).then_some(canonical_file))
}
pub fn get(root:impl AsRef<Path>,key:&str)->Result<Option<AssetRecord>>{
 let root=root.as_ref();let _guard=lock().lock().unwrap_or_else(|e|e.into_inner());let mut index=read_index(root)?;
 let Some(record)=index.get_mut(key)else{return Ok(None);};
 let Some(path)=safe_asset_file(root,&record.path)else{return Ok(None);};
 record.uses=record.uses.saturating_add(1);
 record.last_used_at=chrono::Utc::now().to_rfc3339();
 let mut result=record.clone();result.path=path.display().to_string();
 write_index(root,&index)?;
 Ok(Some(result))
}
pub fn register(root:impl AsRef<Path>,mut record:AssetRecord)->Result<AssetRecord>{
 let root=root.as_ref();let _guard=lock().lock().unwrap_or_else(|e|e.into_inner());fs::create_dir_all(root)?;
 let supplied=Path::new(&record.path);
 let absolute=if supplied.is_absolute(){supplied.to_path_buf()}else{root.join(supplied)};
 anyhow::ensure!(absolute.is_file(),"asset file does not exist: {}",absolute.display());
 let canonical_root=fs::canonicalize(root)?;
 let canonical_file=fs::canonicalize(&absolute)?;
 anyhow::ensure!(canonical_file.parent()==Some(canonical_root.as_path()),"asset file must be stored directly inside the asset library");
 record.path=canonical_file.file_name().and_then(|v|v.to_str()).unwrap_or("").to_owned();
 let mut index=read_index(root)?;index.insert(record.key.clone(),record.clone());
 // Keep the low-cost device library bounded like Python, but never evict canonical cast assets.
 if index.len()>MAX_ASSETS{
  let mut candidates=index.values().filter(|r|r.key!=record.key&&!CANONICAL_CHARACTERS.contains(&r.style_key.as_str()))
   .cloned().collect::<Vec<_>>();
  candidates.sort_by(|a,b|a.last_used_at.cmp(&b.last_used_at).then_with(||a.created_at.cmp(&b.created_at)));
  let remove_count=index.len()-MAX_ASSETS;
  for old in candidates.into_iter().take(remove_count){
   index.remove(&old.key);
   if !old.path.is_empty(){let p=root.join(&old.path);if p.parent()==Some(root)&&p.is_file(){let _=fs::remove_file(p);}}
  }
 }
 write_index(root,&index)?;Ok(record)
}
pub fn list(root:impl AsRef<Path>,limit:usize)->Result<Vec<AssetRecord>>{
 let root=root.as_ref();let _guard=lock().lock().unwrap_or_else(|e|e.into_inner());
 let mut rows=read_index(root)?.into_values().filter(|r|{
  safe_asset_file(root,&r.path).is_some()||r.metadata.get("state").is_some_and(|v|v=="pending_generation")
 }).map(|mut r|{if let Some(path)=safe_asset_file(root,&r.path){r.path=path.display().to_string();}r}).collect::<Vec<_>>();
 rows.sort_by(|a,b|b.last_used_at.cmp(&a.last_used_at).then_with(||b.created_at.cmp(&a.created_at)));
 rows.truncate(limit.clamp(1,300));Ok(rows)
}
pub fn remove(root:impl AsRef<Path>,key:&str,delete_file:bool)->Result<bool>{
 let root=root.as_ref();let _guard=lock().lock().unwrap_or_else(|e|e.into_inner());let mut index=read_index(root)?;
 let Some(record)=index.remove(key)else{return Ok(false);};write_index(root,&index)?;
 if delete_file&&!record.path.is_empty(){
  if let Some(p)=safe_asset_file(root,&record.path){let _=fs::remove_file(p);}
 }
 Ok(true)
}
pub fn ensure_character_collection(root:impl AsRef<Path>,width:u32,height:u32)->Result<Vec<AssetRecord>>{
 let root=root.as_ref();fs::create_dir_all(root)?;
 let characters=[
  ("purffle_narrator","Purffle hooded narrator","REUSABLE CHARACTER: purffle_narrator"),
  ("purffle_detective","Detective character","REUSABLE CHARACTER: purffle_detective"),
  ("purffle_scientist","Scientist character","REUSABLE CHARACTER: purffle_scientist"),
  ("purffle_explorer","Explorer character","REUSABLE CHARACTER: purffle_explorer"),
  ("purffle_mystery","Mysterious figure character","REUSABLE CHARACTER: purffle_mystery")];
 let mut out=Vec::new();for (name,query,prompt) in characters{
  let key=asset_key(query,prompt,width,height,0,name);
  if let Some(existing)=get(root,&key)?{out.push(existing);continue;}
  let spec=crate::visual_library::VisualSpec{query:query.into(),prompt:prompt.into(),style:"character".into(),mode:"character".into(),
   style_key:name.into(),variation:0,width,height,seed:0};
  let filename=format!("{key}.svg");
  let artwork=crate::visual_library::make_visual(&spec);
  fs::write(root.join(&filename),artwork).with_context(||format!("write native character artwork {filename}"))?;
  out.push(AssetRecord{key,query:query.into(),prompt:prompt.into(),width,height,variation:0,path:filename,
   created_at:chrono::Utc::now().to_rfc3339(),character:name.into(),style_key:name.into(),visual_type:"character".into(),
   uses:0,last_used_at:String::new(),metadata:BTreeMap::new()});
 }
 let _guard=lock().lock().unwrap_or_else(|e|e.into_inner());let mut index=read_index(root)?;
 for record in &out{index.insert(record.key.clone(),record.clone());}
 write_index(root,&index)?;Ok(out)
}
#[cfg(test)]mod tests{use super::*;
 #[test]fn keys_are_stable_and_dimension_sensitive(){assert_eq!(asset_key("cat","prompt",512,512,0,""),asset_key("cat","prompt",512,512,0,""));assert_ne!(asset_key("cat","prompt",512,512,0,""),asset_key("cat","prompt",768,512,0,""));}
 #[test]fn identical_visual_requests_reuse_the_same_cache_key_but_distinct_prompts_do_not(){
  let first=asset_key_full("brain","close-up anatomical prefrontal cortex",1080,1920,0,"diagram","hybrid");
  let same=asset_key_full("brain","close-up anatomical prefrontal cortex",1080,1920,0,"diagram","hybrid");
  let next_shot=asset_key_full("brain","wide laboratory establishing shot",1080,1920,0,"diagram","hybrid");
  assert_eq!(first,same);
  assert_ne!(first,next_shot);
 }
 #[test]fn full_key_separates_mode_and_style(){let a=asset_key_full("cat","prompt",512,512,0,"","hybrid");let b=asset_key_full("cat","prompt",512,512,0,"","character");let c=asset_key_full("cat","prompt",512,512,0,"","longform");assert_ne!(a,b);assert_ne!(a,c);assert_ne!(b,c);}
 #[test]fn asset_path_rejects_invalid_keys(){let root=std::env::temp_dir().join(format!("purffle-assets-path-{}",std::process::id()));let _=fs::remove_dir_all(&root);fs::create_dir_all(&root).unwrap();assert!(asset_path(&root,"../../etc/passwd").unwrap().is_none());assert!(asset_path(&root,"ABCDEF0123456789ABCDEF01").unwrap().is_none());let _=fs::remove_dir_all(root);}
 #[test]fn character_key_matches_python_asset_library(){assert_eq!(asset_key("Purffle hooded narrator","REUSABLE CHARACTER: purffle_narrator",1080,1920,0,"purffle_narrator"),"0a2d78ae144d9888d59a268b");}
 #[test]fn character_collection_writes_native_svg_artwork(){
  let root=std::env::temp_dir().join(format!("purffle-assets-native-{}",std::process::id()));
  let _=fs::remove_dir_all(&root);
  let rows=ensure_character_collection(&root,360,640).unwrap();
  assert_eq!(rows.len(),5);
  for row in &rows{
   let path=Path::new(&row.path);
   assert!(path.extension().is_some_and(|v|v=="svg"));
   let full=if path.is_absolute(){path.to_path_buf()}else{root.join(path)};
   let svg=fs::read_to_string(full).unwrap();
   assert!(svg.starts_with("<svg"));
   assert!(!row.metadata.contains_key("state"));
  }
  let _=fs::remove_dir_all(root);
 }
 #[test]fn asset_get_updates_python_lru_usage_metadata(){
  let root=std::env::temp_dir().join(format!("purffle-assets-touch-{}",std::process::id()));let _=fs::remove_dir_all(&root);fs::create_dir_all(&root).unwrap();
  fs::write(root.join("asset.png"),b"png").unwrap();
  register(&root,AssetRecord{key:"asset-key".into(),query:"brain".into(),prompt:"brain diagram".into(),width:512,height:512,variation:0,path:"asset.png".into(),created_at:"2026-01-01T00:00:00Z".into(),character:String::new(),style_key:"style".into(),visual_type:"diagram".into(),uses:2,last_used_at:String::new(),metadata:BTreeMap::new()}).unwrap();
  let row=get(&root,"asset-key").unwrap().unwrap();assert_eq!(row.uses,3);assert!(!row.last_used_at.is_empty());
  let _=fs::remove_dir_all(root);
 }
 #[test]fn python_asset_index_records_deserialize(){let raw=r#"{"abc":{"id":"abc","file":"abc.png","query":"brain","prompt":"diagram","visual_type":"diagram","character":"symbol","style_key":"hybrid","width":1080,"height":1920,"created_at":"2026-01-01T00:00:00+00:00","uses":2,"last_used_at":"2026-01-02T00:00:00+00:00"}} "#;
  let parsed: BTreeMap<String,AssetRecord>=serde_json::from_str(raw.trim()).unwrap();let row=&parsed["abc"];assert_eq!(row.key,"abc");assert_eq!(row.path,"abc.png");assert_eq!(row.uses,2);assert_eq!(row.variation,0);
 }
}
