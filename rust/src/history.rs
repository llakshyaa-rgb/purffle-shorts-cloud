//! SQLite history with the same durable records and queue operations as Purffle's
//! production history layer. A single connection is protected by a mutex; WAL
//! permits external read-only inspection while writes are serialized.
use anyhow::{Context, Result};
use chrono::Utc;
use rusqlite::{params, Connection, OptionalExtension, types::ValueRef};
use serde_json::{Map, Value, json};
use std::{collections::HashSet, path::Path, sync::{Arc, Mutex}};

#[derive(Clone)]
pub struct History { db: Arc<Mutex<Connection>> }

#[derive(Clone, Debug)]
pub struct Idea { pub id: i64, pub subject: String, pub style: String, pub notes: String }

const VIDEO_COLUMNS: &[&str] = &[
 "created_at","subject","source","topic","style","language","title","description","tags",
 "folder","video_path","duration","llm","voice","status","youtube_id","publish_at","uploaded_at",
 "error","score","parent_id","views","likes","comments","stats_at","approval_status",
 "mature_tone","approved_at","average_view_duration","average_view_percentage","estimated_minutes_watched","privacy","publish_to","publish_times"
];
const VIDEO_SCHEMA: &str = "CREATE TABLE IF NOT EXISTS videos(
 id INTEGER PRIMARY KEY AUTOINCREMENT,created_at TEXT NOT NULL,subject TEXT,source TEXT,topic TEXT,style TEXT,
 language TEXT,title TEXT,description TEXT,tags TEXT,folder TEXT,video_path TEXT,duration REAL,llm TEXT,voice TEXT,
 status TEXT NOT NULL,youtube_id TEXT,publish_at TEXT,uploaded_at TEXT,error TEXT,score INTEGER,parent_id INTEGER,
 views INTEGER,likes INTEGER,comments INTEGER,stats_at TEXT,approval_status TEXT NOT NULL DEFAULT 'pending',
 mature_tone INTEGER NOT NULL DEFAULT 0,approved_at TEXT,average_view_duration REAL,
 average_view_percentage REAL,estimated_minutes_watched REAL,privacy TEXT,publish_to TEXT,publish_times TEXT);
 CREATE TABLE IF NOT EXISTS media_used(key TEXT PRIMARY KEY,used_at TEXT NOT NULL);
 CREATE TABLE IF NOT EXISTS topics_used(key TEXT PRIMARY KEY,used_at TEXT NOT NULL);
 CREATE TABLE IF NOT EXISTS ideas(id INTEGER PRIMARY KEY AUTOINCREMENT,created_at TEXT NOT NULL,subject TEXT NOT NULL,
 style TEXT,notes TEXT,status TEXT NOT NULL DEFAULT 'pending',used_at TEXT,video_id INTEGER);
 CREATE TABLE IF NOT EXISTS meta(key TEXT PRIMARY KEY,value TEXT,updated_at TEXT NOT NULL);
 CREATE INDEX IF NOT EXISTS videos_status ON videos(status);
 CREATE INDEX IF NOT EXISTS videos_youtube_id ON videos(youtube_id);
 CREATE INDEX IF NOT EXISTS videos_uploaded_at ON videos(uploaded_at);
 CREATE INDEX IF NOT EXISTS ideas_status ON ideas(status,id);";

impl History {
 pub fn open(path:&Path)->Result<Self>{
  if let Some(parent)=path.parent(){std::fs::create_dir_all(parent)?;}
  let db=Connection::open(path).with_context(||format!("open history database {}",path.display()))?;
  db.busy_timeout(std::time::Duration::from_secs(30))?;
  db.execute_batch("PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL; PRAGMA foreign_keys=ON;")?;
  db.execute_batch(VIDEO_SCHEMA)?;
  // Upgrade databases created by earlier Rust builds without losing history.
  let mut stmt=db.prepare("PRAGMA table_info(videos)")?;
  let existing:HashSet<String>=stmt.query_map([],|r|r.get::<_,String>(1))?.collect::<rusqlite::Result<_>>()?;
  for (name,kind) in [
   ("score","INTEGER"),("parent_id","INTEGER"),("views","INTEGER"),("likes","INTEGER"),("comments","INTEGER"),
   ("stats_at","TEXT"),("approval_status","TEXT NOT NULL DEFAULT 'pending'"),("mature_tone","INTEGER NOT NULL DEFAULT 0"),
   ("approved_at","TEXT"),("average_view_duration","REAL"),("average_view_percentage","REAL"),("estimated_minutes_watched","REAL"),
   ("privacy","TEXT"),("publish_to","TEXT"),("publish_times","TEXT")
  ] { if !existing.contains(name){db.execute_batch(&format!("ALTER TABLE videos ADD COLUMN {name} {kind}"))?;} }
  Ok(Self{db:Arc::new(Mutex::new(db))})
 }
 fn lock(&self)->Result<std::sync::MutexGuard<'_,Connection>>{
  self.db.lock().map_err(|_|anyhow::anyhow!("history database lock poisoned"))
 }
 pub fn add_video(&self,fields:&Map<String,Value>)->Result<i64>{
  let mut cols=Vec::new();let mut vals=Vec::new();
  for (k,v) in fields {anyhow::ensure!(VIDEO_COLUMNS.contains(&k.as_str()),"unknown video field: {k}");cols.push(k.clone());vals.push(v.clone());}
  if !fields.contains_key("created_at"){cols.push("created_at".into());vals.push(json!(now_iso()));}
  let marks=vec!["?";cols.len()].join(",");
  let sql=format!("INSERT INTO videos({}) VALUES({marks})",cols.join(","));
  let db=self.lock()?;let mut q=db.prepare(&sql)?;
  let params:Vec<rusqlite::types::Value>=vals.iter().map(json_to_sql).collect();
  q.execute(rusqlite::params_from_iter(params))?;Ok(db.last_insert_rowid())
 }
 pub fn update_video(&self,id:i64,fields:&Map<String,Value>)->Result<()>{
  if fields.is_empty(){return Ok(());}
  let mut sets=Vec::new();let mut vals=Vec::new();
  for(k,v)in fields{anyhow::ensure!(VIDEO_COLUMNS.contains(&k.as_str()),"unknown video field: {k}");sets.push(format!("{k}=?"));vals.push(json_to_sql(v));}
  vals.push(rusqlite::types::Value::Integer(id));
  let db=self.lock()?;db.execute(&format!("UPDATE videos SET {} WHERE id=?",sets.join(",")),rusqlite::params_from_iter(vals))?;Ok(())
 }
 pub fn get_video(&self,id:i64)->Result<Option<Value>>{
  let db=self.lock()?;let mut q=db.prepare("SELECT * FROM videos WHERE id=?")?;
  let mut rows=q.query([id])?;Ok(rows.next()?.map(row_json).transpose()?)
 }
 pub fn recent(&self,limit:usize)->Result<Vec<Value>>{
  let db=self.lock()?;let mut q=db.prepare("SELECT * FROM videos ORDER BY id DESC LIMIT ?")?;
  let rows=q.query_map([limit as i64],row_json)?;Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
 }
 pub fn all_videos(&self)->Result<Vec<Value>>{
  let db=self.lock()?;let mut q=db.prepare("SELECT * FROM videos ORDER BY id DESC")?;
  let rows=q.query_map([],row_json)?;Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
 }
 pub fn performers(&self,n:usize,best:bool,min_age_hours:i64)->Result<Vec<Value>>{
  let cutoff=(chrono::Utc::now()-chrono::Duration::hours(min_age_hours)).to_rfc3339_opts(chrono::SecondsFormat::Secs,false);
  let order=if best{"DESC"}else{"ASC"};
  let sql=format!("SELECT id,title,style,views,likes,comments FROM videos WHERE views IS NOT NULL AND COALESCE(publish_at,uploaded_at) <= ? ORDER BY views {order} LIMIT ?");
  let db=self.lock()?;let mut q=db.prepare(&sql)?;
  let rows=q.query_map(params![cutoff,n.min(i64::MAX as usize) as i64],row_json)?;
  Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
 }
 pub fn results(&self,min_age_hours:i64)->Result<Vec<Value>>{
  let cutoff=(chrono::Utc::now()-chrono::Duration::hours(min_age_hours)).to_rfc3339_opts(chrono::SecondsFormat::Secs,false);
  let sql="SELECT id,title,subject,topic,style,score,views,likes,comments,publish_at,uploaded_at,average_view_duration,average_view_percentage,estimated_minutes_watched,folder,duration FROM videos WHERE views IS NOT NULL AND parent_id IS NULL AND COALESCE(publish_at,uploaded_at) <= ?";
  let db=self.lock()?;let mut q=db.prepare(sql)?;
  let rows=q.query_map([cutoff],row_json)?;
  Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
 }
 pub fn delete_video(&self,id:i64)->Result<()>{self.lock()?.execute("DELETE FROM videos WHERE id=?",[id])?;Ok(())}
 pub fn set_approval(&self,id:i64,approved:bool)->Result<()>{
  self.lock()?.execute("UPDATE videos SET approval_status=?1,approved_at=?2 WHERE id=?3",
   params![if approved{"approved"}else{"pending"},if approved{Some(now_iso())}else{None},id])?;Ok(())
 }
 pub fn set_publish_at(&self,id:i64,value:Option<&str>)->Result<()>{
  self.lock()?.execute("UPDATE videos SET publish_at=?1 WHERE id=?2",params![value,id])?;Ok(())
 }
 pub fn recent_titles(&self,limit:usize)->Result<Vec<String>>{
  let db=self.lock()?;let mut q=db.prepare("SELECT title FROM videos WHERE title IS NOT NULL ORDER BY id DESC LIMIT ?")?;
  Ok(q.query_map([limit as i64],|r|r.get(0))?.collect::<rusqlite::Result<_>>()?)
 }
 pub fn pending_uploads(&self,statuses:&[&str])->Result<Vec<Value>>{
  if statuses.is_empty(){return Ok(Vec::new());}
  let marks=vec!["?";statuses.len()].join(",");
  let sql=format!("SELECT * FROM videos WHERE status IN ({marks}) AND video_path IS NOT NULL ORDER BY id");
  let db=self.lock()?;let mut q=db.prepare(&sql)?;
  let rows=q.query_map(rusqlite::params_from_iter(statuses.iter()),row_json)?;
  Ok(rows.collect::<rusqlite::Result<_>>()?)
 }
 pub fn uploads_since(&self,since:&str)->Result<i64>{
  Ok(self.lock()?.query_row("SELECT COUNT(*) FROM videos WHERE uploaded_at>=?",[since],|r|r.get(0))?)
 }
 pub fn scheduled_times(&self)->Result<Vec<String>>{
  let db=self.lock()?;let mut q=db.prepare("SELECT publish_at FROM videos WHERE publish_at IS NOT NULL AND status IN ('rendered','queued','scheduled','failed')")?;
  Ok(q.query_map([],|r|r.get(0))?.collect::<rusqlite::Result<_>>()?)
 }
 pub fn stats(&self)->Result<Map<String,Value>>{
  let db=self.lock()?;let mut q=db.prepare("SELECT status,COUNT(*) FROM videos GROUP BY status")?;
  let mut out=Map::new();for row in q.query_map([],|r|Ok((r.get::<_,String>(0)?,r.get::<_,i64>(1)?)))?{let(k,v)=row?;out.insert(k,json!(v));}Ok(out)
 }
 pub fn live_video_ids(&self,limit:usize)->Result<Vec<String>>{
  let db=self.lock()?;let mut q=db.prepare("SELECT youtube_id FROM videos WHERE youtube_id IS NOT NULL ORDER BY id DESC LIMIT ?")?;
  Ok(q.query_map([limit as i64],|r|r.get(0))?.collect::<rusqlite::Result<_>>()?)
 }
 pub fn set_stats(&self,id:&str,views:i64,likes:i64,comments:i64)->Result<()>{
  self.lock()?.execute("UPDATE videos SET views=?1,likes=?2,comments=?3,stats_at=?4 WHERE youtube_id=?5",
   params![views,likes,comments,now_iso(),id])?;Ok(())
 }
 pub fn set_retention(&self,id:&str,duration:Option<f64>,percentage:Option<f64>,minutes:Option<f64>)->Result<()>{
  self.lock()?.execute("UPDATE videos SET average_view_duration=?1,average_view_percentage=?2,estimated_minutes_watched=?3 WHERE youtube_id=?4",
   params![duration,percentage,minutes,id])?;Ok(())
 }
 pub fn add_idea(&self,subject:&str,style:&str,notes:&str)->Result<i64>{
  let db=self.lock()?;db.execute("INSERT INTO ideas(created_at,subject,style,notes,status) VALUES(?1,?2,?3,?4,'pending')",
   params![now_iso(),subject.trim(),if style.is_empty(){None}else{Some(style)},if notes.is_empty(){None}else{Some(notes)}])?;
  Ok(db.last_insert_rowid())
 }
 pub fn ideas(&self,status:&str,limit:usize)->Result<Vec<Idea>>{
  let db=self.lock()?;let mut q=db.prepare("SELECT id,subject,COALESCE(style,''),COALESCE(notes,'') FROM ideas WHERE status=? ORDER BY id LIMIT ?")?;
  Ok(q.query_map(params![status,limit as i64],|r|Ok(Idea{id:r.get(0)?,subject:r.get(1)?,style:r.get(2)?,notes:r.get(3)?}))?.collect::<rusqlite::Result<_>>()?)
 }
 pub fn take_next_idea(&self)->Result<Option<Idea>>{
  let mut db=self.lock()?;let tx=db.transaction()?;
  let row=tx.query_row("SELECT id,subject,COALESCE(style,''),COALESCE(notes,'') FROM ideas WHERE status='pending' ORDER BY id LIMIT 1",[],
   |r|Ok(Idea{id:r.get(0)?,subject:r.get(1)?,style:r.get(2)?,notes:r.get(3)?})).optional()?;
  if let Some(ref i)=row{tx.execute("UPDATE ideas SET status='used',used_at=?1 WHERE id=?2",params![now_iso(),i.id])?;}
  tx.commit()?;Ok(row)
 }
 pub fn link_idea(&self,idea:i64,video:i64)->Result<()>{self.lock()?.execute("UPDATE ideas SET video_id=?1 WHERE id=?2",params![video,idea])?;Ok(())}
 pub fn release_idea(&self,idea:i64)->Result<()>{self.lock()?.execute("UPDATE ideas SET status='pending',used_at=NULL WHERE id=?1",[idea])?;Ok(())}
 pub fn delete_idea(&self,idea:i64)->Result<()>{self.lock()?.execute("DELETE FROM ideas WHERE id=?1",[idea])?;Ok(())}
 pub fn clear_pending_ideas(&self)->Result<usize>{Ok(self.lock()?.execute("DELETE FROM ideas WHERE status='pending'",[])?)}
 pub fn used_media(&self)->Result<HashSet<String>>{
  let db=self.lock()?;let mut q=db.prepare("SELECT key FROM media_used")?;
  Ok(q.query_map([],|r|r.get(0))?.collect::<rusqlite::Result<_>>()?)
 }
 pub fn mark_media_used(&self,key:&str)->Result<bool>{
  Ok(self.lock()?.execute("INSERT OR IGNORE INTO media_used(key,used_at) VALUES(?1,?2)",params![key,now_iso()])?==1)
 }
 pub fn mark_media(&self,keys:&[String])->Result<()>{
  let mut db=self.lock()?;let tx=db.transaction()?;let ts=now_iso();
  for key in keys{tx.execute("INSERT OR IGNORE INTO media_used(key,used_at) VALUES(?1,?2)",params![key,ts])?;}tx.commit()?;Ok(())
 }
 pub fn topic_used(&self,key:&str)->Result<bool>{
  Ok(self.lock()?.query_row("SELECT 1 FROM topics_used WHERE key=?1",[key.to_lowercase()],|r|r.get::<_,i32>(0)).optional()?.is_some())
 }
 pub fn mark_topic_used(&self,key:&str)->Result<bool>{
  Ok(self.lock()?.execute("INSERT OR IGNORE INTO topics_used(key,used_at) VALUES(?1,?2)",params![key.to_lowercase(),now_iso()])?==1)
 }
 pub fn get_meta(&self,key:&str)->Result<Option<String>>{
  Ok(self.lock()?.query_row("SELECT value FROM meta WHERE key=?1",[key],|r|r.get(0)).optional()?)
 }
 pub fn set_meta(&self,key:&str,value:Option<&str>)->Result<()>{
  let db=self.lock()?;if let Some(v)=value{db.execute("INSERT INTO meta(key,value,updated_at) VALUES(?1,?2,?3) ON CONFLICT(key) DO UPDATE SET value=excluded.value,updated_at=excluded.updated_at",params![key,v,now_iso()])?;}
  else{db.execute("DELETE FROM meta WHERE key=?1",[key])?;}Ok(())
 }
}
fn now_iso()->String{Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs,true)}
fn json_to_sql(v:&Value)->rusqlite::types::Value{
 use rusqlite::types::Value as S;
 match v{Value::Null=>S::Null,Value::Bool(b)=>S::Integer(i64::from(*b)),Value::Number(n)=>n.as_i64().map(S::Integer).or_else(||n.as_f64().map(S::Real)).unwrap_or(S::Null),Value::String(s)=>S::Text(s.clone()),_=>S::Text(v.to_string())}
}
fn row_json(row:&rusqlite::Row<'_>)->rusqlite::Result<Value>{
 let mut obj=Map::new();let st=row.as_ref();
 for i in 0..st.column_count(){
  let name=st.column_name(i)?.to_owned();
  let value=match row.get_ref(i)?{
   ValueRef::Null=>Value::Null,ValueRef::Integer(n)=>json!(n),ValueRef::Real(n)=>json!(n),
   ValueRef::Text(s)=>Value::String(String::from_utf8_lossy(s).into_owned()),ValueRef::Blob(b)=>Value::String(format!("[{} bytes]",b.len()))
  };obj.insert(name,value);
 }Ok(Value::Object(obj))
}

#[cfg(test)]
mod tests{
 use super::*;
 #[test]fn persists_per_video_privacy_destinations_and_publish_slots(){
  let p=std::env::temp_dir().join(format!("purffle-publish-fields-{}.db",std::process::id()));
  let history=History::open(&p).unwrap();
  let mut fields=Map::new();
  fields.insert("status".into(),json!("rendered"));
  fields.insert("privacy".into(),json!("unlisted"));
  fields.insert("publish_to".into(),json!(["youtube","instagram"]));
  fields.insert("publish_times".into(),json!(["09:00","18:30"]));
  let id=history.add_video(&fields).unwrap();
  let row=history.get_video(id).unwrap().unwrap();
  assert_eq!(row["privacy"],"unlisted");
  assert_eq!(row["publish_to"],r#"["youtube","instagram"]"#);
  assert_eq!(row["publish_times"],r#"["09:00","18:30"]"#);
  drop(history);let _=std::fs::remove_file(&p);let _=std::fs::remove_file(p.with_extension("db-wal"));let _=std::fs::remove_file(p.with_extension("db-shm"));
 }
 #[test]fn mature_performers_and_original_results_match_python_queries(){
  let p=std::env::temp_dir().join(format!("purffle-mature-results-{}.db",std::process::id()));
  let history=History::open(&p).unwrap();
  let mature=(Utc::now()-chrono::Duration::hours(72)).to_rfc3339_opts(chrono::SecondsFormat::Secs,true);
  let recent=now_iso();
  let mut low=Map::new();low.insert("title".into(),json!("Low views"));low.insert("style".into(),json!("story"));low.insert("views".into(),json!(10));low.insert("uploaded_at".into(),json!(mature));low.insert("youtube_id".into(),json!("low"));
  let low_id=history.add_video(&low).unwrap();
  let mut high=Map::new();high.insert("title".into(),json!("High views"));high.insert("style".into(),json!("facts"));high.insert("views".into(),json!(100));high.insert("uploaded_at".into(),json!(recent.clone()));high.insert("publish_at".into(),json!(mature));high.insert("youtube_id".into(),json!("high"));
  let high_id=history.add_video(&high).unwrap();
  let mut child=Map::new();child.insert("title".into(),json!("Translated copy"));child.insert("views".into(),json!(1000));child.insert("uploaded_at".into(),json!(mature));child.insert("parent_id".into(),json!(high_id));child.insert("youtube_id".into(),json!("translated"));
  let child_id=history.add_video(&child).unwrap();
  assert_eq!(history.performers(1,true,48).unwrap()[0]["id"],child_id);
  assert_eq!(history.performers(1,false,48).unwrap()[0]["id"],low_id);
  let results=history.results(48).unwrap();assert_eq!(results.len(),2);
  assert!(results.iter().all(|row|row["parent_id"].is_null()));
  drop(history);let _=std::fs::remove_file(&p);let _=std::fs::remove_file(p.with_extension("db-wal"));let _=std::fs::remove_file(p.with_extension("db-shm"));
 }
 #[test]fn opens_and_persists_full_history_schema(){
  let p=std::env::temp_dir().join(format!("purffle-history-{}.db",std::process::id()));
  let h=History::open(&p).unwrap();let id=h.add_idea("test idea","story","notes").unwrap();
  assert_eq!(h.ideas("pending",10).unwrap()[0].id,id);
  let idea=h.take_next_idea().unwrap().unwrap();assert_eq!(idea.subject,"test idea");
  assert!(h.topic_used("not-yet").is_ok());
  drop(h);let _=std::fs::remove_file(&p);let _=std::fs::remove_file(p.with_extension("db-wal"));let _=std::fs::remove_file(p.with_extension("db-shm"));
 }
}
