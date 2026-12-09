//! SQLite-backed persistent history, topic/media de-duplication and idea queue.
use anyhow::{Context, Result};
use rusqlite::{params, Connection, OptionalExtension};
use std::{path::Path, sync::{Arc, Mutex}};
use chrono::Utc;

#[derive(Clone)]
pub struct History { db: Arc<Mutex<Connection>> }
#[derive(Clone, Debug)]
pub struct Idea { pub id: i64, pub subject: String, pub style: String, pub notes: String }
impl History {
 pub fn open(path: &Path) -> Result<Self> {
  if let Some(parent)=path.parent(){std::fs::create_dir_all(parent)?;}
  let db=Connection::open(path).with_context(||format!("open history database {}",path.display()))?;
  db.busy_timeout(std::time::Duration::from_secs(10))?;
  db.execute_batch("PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL; PRAGMA foreign_keys=ON;")?;
  db.execute_batch("CREATE TABLE IF NOT EXISTS videos(id INTEGER PRIMARY KEY AUTOINCREMENT,created_at TEXT NOT NULL,subject TEXT,source TEXT,topic TEXT,style TEXT,language TEXT,title TEXT,description TEXT,tags TEXT,folder TEXT,video_path TEXT,duration REAL,llm TEXT,voice TEXT,status TEXT NOT NULL,youtube_id TEXT,publish_at TEXT,uploaded_at TEXT,error TEXT);
  CREATE TABLE IF NOT EXISTS media_used(key TEXT PRIMARY KEY,used_at TEXT NOT NULL);
  CREATE TABLE IF NOT EXISTS topics_used(key TEXT PRIMARY KEY,used_at TEXT NOT NULL);
  CREATE TABLE IF NOT EXISTS ideas(id INTEGER PRIMARY KEY AUTOINCREMENT,created_at TEXT NOT NULL,subject TEXT NOT NULL,style TEXT,notes TEXT,status TEXT NOT NULL DEFAULT 'pending',used_at TEXT,video_id INTEGER);
  CREATE INDEX IF NOT EXISTS ideas_pending_idx ON ideas(status,id);
  CREATE TABLE IF NOT EXISTS view_snapshots(id INTEGER PRIMARY KEY AUTOINCREMENT,video_id INTEGER NOT NULL,recorded_at TEXT NOT NULL,views INTEGER NOT NULL,likes INTEGER NOT NULL,comments INTEGER NOT NULL,average_view_duration REAL,average_view_percentage REAL);")?;
  Ok(Self{db:Arc::new(Mutex::new(db))})
 }
 pub fn add_idea(&self, subject:&str, style:&str, notes:&str)->Result<i64>{
  let db=self.db.lock().map_err(|_|anyhow::anyhow!("history lock poisoned"))?;
  db.execute("INSERT INTO ideas(created_at,subject,style,notes,status) VALUES(?1,?2,?3,?4,'pending')",
   params![Utc::now().to_rfc3339(),subject,style,notes])?; Ok(db.last_insert_rowid())
 }
 pub fn ideas(&self,status:&str,limit:usize)->Result<Vec<Idea>>{
  let db=self.db.lock().map_err(|_|anyhow::anyhow!("history lock poisoned"))?;
  let mut q=db.prepare("SELECT id,subject,COALESCE(style,''),COALESCE(notes,'') FROM ideas WHERE status=?1 ORDER BY id LIMIT ?2")?;
  let rows=q.query_map(params![status,limit as i64],|r|Ok(Idea{id:r.get(0)?,subject:r.get(1)?,style:r.get(2)?,notes:r.get(3)?}))?;
  Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
 }
 pub fn take_next_idea(&self)->Result<Option<Idea>>{
  let mut db=self.db.lock().map_err(|_|anyhow::anyhow!("history lock poisoned"))?;
  let tx=db.transaction()?;
  let row=tx.query_row("SELECT id,subject,COALESCE(style,''),COALESCE(notes,'') FROM ideas WHERE status='pending' ORDER BY id LIMIT 1",
   [],|r|Ok(Idea{id:r.get(0)?,subject:r.get(1)?,style:r.get(2)?,notes:r.get(3)?})).optional()?;
  if let Some(ref idea)=row {tx.execute("UPDATE ideas SET status='used',used_at=?1 WHERE id=?2",params![Utc::now().to_rfc3339(),idea.id])?;}
  tx.commit()?; Ok(row)
 }
 pub fn mark_topic_used(&self,key:&str)->Result<bool>{
  let db=self.db.lock().map_err(|_|anyhow::anyhow!("history lock poisoned"))?;
  Ok(db.execute("INSERT OR IGNORE INTO topics_used(key,used_at) VALUES(?1,?2)",params![key.to_lowercase(),Utc::now().to_rfc3339()])?==1)
 }
 pub fn topic_used(&self,key:&str)->Result<bool>{
  let db=self.db.lock().map_err(|_|anyhow::anyhow!("history lock poisoned"))?;
  Ok(db.query_row("SELECT 1 FROM topics_used WHERE key=?1",[key.to_lowercase()],|r|r.get::<_,i32>(0)).optional()?.is_some())
 }
 pub fn mark_media_used(&self,key:&str)->Result<bool>{
  let db=self.db.lock().map_err(|_|anyhow::anyhow!("history lock poisoned"))?;
  Ok(db.execute("INSERT OR IGNORE INTO media_used(key,used_at) VALUES(?1,?2)",params![key,Utc::now().to_rfc3339()])?==1)
 }
}
