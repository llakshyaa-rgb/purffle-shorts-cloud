//! Persistent, content-addressed visual asset library.
//! Mirrors the Python asset index contract while keeping files in the configured media tree.
use anyhow::{Context,Result};
use serde::{Deserialize,Serialize};
use sha2::{Digest,Sha256};
use std::{collections::BTreeMap,fs,path::{Path,PathBuf},sync::{Mutex,OnceLock}};

#[derive(Clone,Debug,Serialize,Deserialize)]
pub struct AssetRecord {
    pub key:String,
    pub query:String,
    pub prompt:String,
    pub width:u32,
    pub height:u32,
    pub variation:u32,
    pub path:String,
    pub created_at:String,
    #[serde(default)] pub character:String,
    #[serde(default)] pub metadata:BTreeMap<String,String>,
}
fn lock()-> &'static Mutex<()> { static LOCK:OnceLock<Mutex<()>>=OnceLock::new();LOCK.get_or_init(||Mutex::new(())) }
fn index_path(root:&Path)->PathBuf{root.join("index.json")}
fn read_index(root:&Path)->Result<BTreeMap<String,AssetRecord>>{
 let p=index_path(root);if !p.exists(){return Ok(BTreeMap::new());}
 let raw=fs::read_to_string(&p).with_context(||format!("read asset index {}",p.display()))?;
 Ok(serde_json::from_str(&raw).unwrap_or_default())
}
fn write_index(root:&Path,index:&BTreeMap<String,AssetRecord>)->Result<()>{
 fs::create_dir_all(root)?;let path=index_path(root);let temp=root.join("index.json.tmp");
 fs::write(&temp,serde_json::to_vec_pretty(index)?)?;fs::rename(temp,path)?;Ok(())
}
pub fn asset_key(query:&str,prompt:&str,width:u32,height:u32,variation:u32,character:&str)->String{
 let mut h=Sha256::new();for part in [query.trim().to_lowercase(),prompt.trim().to_owned(),width.to_string(),height.to_string(),variation.to_string(),character.trim().to_lowercase()]{
  h.update((part.len() as u64).to_be_bytes());h.update(part.as_bytes());
 }hex::encode(h.finalize())
}
pub fn get(root:impl AsRef<Path>,key:&str)->Result<Option<AssetRecord>>{
 let _guard=lock().lock().unwrap_or_else(|e|e.into_inner());let index=read_index(root.as_ref())?;
 Ok(index.get(key).filter(|r|Path::new(&r.path).is_file()).cloned())
}
pub fn register(root:impl AsRef<Path>,record:AssetRecord)->Result<AssetRecord>{
 let root=root.as_ref();let _guard=lock().lock().unwrap_or_else(|e|e.into_inner());
 anyhow::ensure!(Path::new(&record.path).is_file(),"asset file does not exist: {}",record.path);
 let mut index=read_index(root)?;index.insert(record.key.clone(),record.clone());write_index(root,&index)?;Ok(record)
}
pub fn list(root:impl AsRef<Path>,limit:usize)->Result<Vec<AssetRecord>>{
 let _guard=lock().lock().unwrap_or_else(|e|e.into_inner());let mut rows=read_index(root.as_ref())?.into_values().filter(|r|Path::new(&r.path).is_file()||r.metadata.get("state").is_some_and(|v|v=="pending_generation")).collect::<Vec<_>>();
 rows.sort_by(|a,b|b.created_at.cmp(&a.created_at));rows.truncate(limit.clamp(1,1000));Ok(rows)
}
pub fn remove(root:impl AsRef<Path>,key:&str,delete_file:bool)->Result<bool>{
 let root=root.as_ref();let _guard=lock().lock().unwrap_or_else(|e|e.into_inner());let mut index=read_index(root)?;
 let Some(record)=index.remove(key)else{return Ok(false);};write_index(root,&index)?;
 if delete_file{let p=Path::new(&record.path);if p.is_file(){let _=fs::remove_file(p);}}
 Ok(true)
}
pub fn ensure_character_collection(root:impl AsRef<Path>,width:u32,height:u32)->Result<Vec<AssetRecord>>{
 let root=root.as_ref();fs::create_dir_all(root)?;
 let characters=[("purffle_detective","detective character reference"),("purffle_scientist","scientist character reference"),("purffle_explorer","explorer character reference"),("purffle_mystery","mysterious narrator character reference"),("purffle_narrator","friendly narrator character reference")];
 let mut out=Vec::new();for (name,query) in characters{
  let key=asset_key(query,query,width,height,0,name);
  if let Some(existing)=get(root,&key)?{out.push(existing);continue;}
  // Collection entries are stable identities; image generation is deliberately delegated to the configured visual provider.
  out.push(AssetRecord{key,query:query.into(),prompt:format!("Create a consistent full-body character reference for {name}; neutral pose, clear silhouette, plain background."),width,height,variation:0,path:String::new(),created_at:chrono::Utc::now().to_rfc3339(),character:name.into(),metadata:BTreeMap::from([("state".into(),"pending_generation".into())])});
 }
 let _guard=lock().lock().unwrap_or_else(|e|e.into_inner());let mut index=read_index(root)?;
 for record in &out{index.entry(record.key.clone()).or_insert_with(||record.clone());}
 write_index(root,&index)?;Ok(out)
}
#[cfg(test)]mod tests{use super::*;#[test]fn keys_are_stable_and_dimension_sensitive(){assert_eq!(asset_key("cat","prompt",512,512,0,""),asset_key("cat","prompt",512,512,0,""));assert_ne!(asset_key("cat","prompt",512,512,0,""),asset_key("cat","prompt",768,512,0,""));}}
