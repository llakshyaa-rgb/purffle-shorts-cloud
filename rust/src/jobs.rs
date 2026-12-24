//! Bounded, restart-aware background jobs with cancellation and live Studio events.
use crate::history::History;
use serde_json::{json,Value};
use std::{collections::BTreeMap,sync::{Arc,Mutex},sync::atomic::{AtomicU64,AtomicUsize,Ordering},time::Instant};
use tokio::sync::{broadcast,OwnedSemaphorePermit,Semaphore};
use tokio_util::sync::CancellationToken;

const JOBS_META_KEY:&str="rust_jobs";
const MAX_HISTORY:usize=250;

pub struct JobPermit{
 permit:Option<OwnedSemaphorePermit>,
 permits:Arc<Semaphore>,
 active:Arc<AtomicUsize>,
 limit:Arc<AtomicUsize>,
 limit_lock:Arc<Mutex<()>>,
}
impl Drop for JobPermit{
 fn drop(&mut self){
  drop(self.permit.take());
  self.active.fetch_sub(1,Ordering::Relaxed);
  let _guard=self.limit_lock.lock().ok();
  let desired=self.limit.load(Ordering::Relaxed).saturating_sub(self.active.load(Ordering::Relaxed));
  let available=self.permits.available_permits();
  if available>desired{self.permits.forget_permits(available-desired);}
 }
}
#[derive(Clone)]
pub struct JobRegistry{
 inner:Arc<Mutex<BTreeMap<u64,Value>>>,
 tokens:Arc<Mutex<BTreeMap<u64,CancellationToken>>>,
 next:Arc<AtomicU64>,
 events:broadcast::Sender<String>,
 permits:Arc<Semaphore>,
 limit:Arc<AtomicUsize>,
 active:Arc<AtomicUsize>,
 limit_lock:Arc<Mutex<()>>,
 history:Option<History>,
 stage_started:Arc<Mutex<BTreeMap<u64,(String,Instant)>>>,
}

fn fallback_stage_seconds(kind:&str,stage:&str)->f64{
 match (kind,stage){
  ("make","writing_script")=>22.0,("make","voice")=>28.0,("make","rendering")=>100.0,
  ("draft","writing_script")=>22.0,
  ("clip","source")=>8.0,("clip","probe")=>4.0,("clip","analyse_scenes")=>16.0,("clip","rendering")=>70.0,
  ("plan","research")=>35.0,
  ("translate","translating_script")=>12.0,("translate","voice")=>26.0,("translate","rendering")=>85.0,
  ("upload","authorizing")=>4.0,("upload","uploading")=>45.0,
  ("refresh","syncing_video_stats")=>20.0,("refresh","syncing_growth")=>8.0,("refresh","building_creator_report")=>4.0,
  _=>0.0
 }
}
impl JobRegistry{
 pub fn new()->Self{Self::with_limit(1)}
 pub fn with_limit(limit:usize)->Self{Self::build(limit,None)}
 pub fn with_history(limit:usize,history:History)->Self{Self::build(limit,Some(history))}
 fn build(limit:usize,history:Option<History>)->Self{
  let(events,_)=broadcast::channel(128);
  let mut map=BTreeMap::new();
  let mut next=1u64;
  if let Some(store)=&history{
   if let Ok(Some(raw))=store.get_meta(JOBS_META_KEY){
    if let Ok(rows)=serde_json::from_str::<Vec<Value>>(&raw){
     for mut job in rows{
      let id=job.get("id").and_then(Value::as_u64).unwrap_or(0);
      if id==0{continue;}
      next=next.max(id.saturating_add(1));
      if matches!(job.get("status").and_then(Value::as_str),Some("queued"|"running"|"cancelling")){
       job["status"]=json!("failed");
       job["stage"]=json!("interrupted");
       job["message"]=json!("The server restarted before this job finished. Retry it to run again.");
       job["result"]=json!({"error":"Interrupted by server restart"});
       job["finished"]=json!(chrono::Utc::now().timestamp());
       if let Some(log)=job["log"].as_array_mut(){log.push(json!("Interrupted by server restart"));}
      }
      map.insert(id,job);
     }
    }
   }
  }
  let registry=Self{inner:Arc::new(Mutex::new(map)),tokens:Arc::new(Mutex::new(BTreeMap::new())),
   next:Arc::new(AtomicU64::new(next)),events,permits:Arc::new(Semaphore::new(limit.max(1))),limit:Arc::new(AtomicUsize::new(limit.max(1))),active:Arc::new(AtomicUsize::new(0)),limit_lock:Arc::new(Mutex::new(())),history,stage_started:Arc::new(Mutex::new(BTreeMap::new()))};
  registry.persist();
  registry
 }
 pub fn set_limit(&self,limit:usize){
  let _guard=self.limit_lock.lock().ok();
  let target=limit.max(1);
  self.limit.store(target,Ordering::Relaxed);
  let desired=target.saturating_sub(self.active.load(Ordering::Relaxed));
  let available=self.permits.available_permits();
  if desired>available{self.permits.add_permits(desired-available);}
  else if available>desired{self.permits.forget_permits(available-desired);}
 }
 pub async fn acquire(&self)->Option<JobPermit>{
  let permit=self.permits.clone().acquire_owned().await.ok()?;
  let _guard=self.limit_lock.lock().ok();
  self.active.fetch_add(1,Ordering::Relaxed);
  let desired=self.limit.load(Ordering::Relaxed).saturating_sub(self.active.load(Ordering::Relaxed));
  let available=self.permits.available_permits();
  if available>desired{self.permits.forget_permits(available-desired);}
  Some(JobPermit{permit:Some(permit),permits:self.permits.clone(),active:self.active.clone(),limit:self.limit.clone(),limit_lock:self.limit_lock.clone()})
 }
 fn persist(&self){
  let Some(store)=&self.history else{return;};
  let snapshot=self.list();
  let _=store.set_meta(JOBS_META_KEY,Some(&serde_json::to_string(&snapshot).unwrap_or_else(|_|"[]".into())));
 }
 fn emit(&self){self.persist();let payload=serde_json::to_string(&self.list()).unwrap_or_else(|_|"[]".into());let _=self.events.send(payload);}
 fn record_stage_sample(&self,stage:&str,seconds:f64){
  if !seconds.is_finite()||seconds<0.05||seconds>1800.0||matches!(stage,"queued"|"cancelling"|"complete"|"failed"|"interrupted"){return;}
  let Some(store)=&self.history else{return;};
  let mut data=store.get_meta("stage_timing_v1").ok().flatten().and_then(|v|serde_json::from_str::<Value>(&v).ok()).unwrap_or_else(||json!({"stages":{}}));
  if !data["stages"].is_object(){data["stages"]=json!({});}
  let row=&mut data["stages"][stage];
  let samples=row["samples"].as_u64().unwrap_or(0);
  let average=row["average_seconds"].as_f64().unwrap_or(seconds);
  let next=samples.saturating_add(1);
  row["samples"]=json!(next);
  row["average_seconds"]=json!((average*samples as f64+seconds)/next as f64);
  row["last_seconds"]=json!(seconds);
  data["updated_at"]=json!(chrono::Utc::now().to_rfc3339());
  let _=store.set_meta("stage_timing_v1",Some(&data.to_string()));
 }
 fn close_stage(&self,id:u64){
  let previous=self.stage_started.lock().ok().and_then(|mut map|map.remove(&id));
  if let Some((stage,started))=previous{self.record_stage_sample(&stage,started.elapsed().as_secs_f64());}
 }
 fn estimate_eta(&self,kind:&str,stage:&str,progress:u8)->Option<u64>{
  let store=self.history.as_ref()?;
  let raw=store.get_meta("stage_timing_v1").ok().flatten();
  let data=raw.as_deref().and_then(|v|serde_json::from_str::<Value>(v).ok()).unwrap_or_else(||json!({"stages":{}}));
  let stages=data.get("stages").unwrap_or(&Value::Null);
  let sequence:&[&str]=match kind{
   "make"=>&["writing_script","voice","rendering"],
   "draft"=>&["writing_script"],
   "clip"=>&["source","probe","analyse_scenes","rendering"],
   "plan"=>&["research"],
   "translate"=>&["translating_script","voice","rendering"],
   "upload"=>&["authorizing","uploading"],
   "refresh"=>&["syncing_video_stats","syncing_growth","building_creator_report"],
   _=>return None
  };
  let index=sequence.iter().position(|v|*v==stage)?;
  let mut seconds=0.0;
  for (offset,name) in sequence.iter().enumerate().skip(index){
   let learned=stages.get(*name).and_then(|v|v.get("average_seconds")).and_then(Value::as_f64);
   let average=learned.filter(|v|v.is_finite()&&*v>0.0).unwrap_or_else(||fallback_stage_seconds(kind,name));
   if !average.is_finite()||average<=0.0{continue;}
   let factor=if offset==index{
    let (start,end)=match (kind,stage){
     ("make","writing_script")=>(5.0,42.0),("make","voice")=>(42.0,58.0),("make","rendering")=>(58.0,92.0),
     ("draft","writing_script")=>(5.0,90.0),
     ("clip","source")=>(5.0,15.0),("clip","probe")=>(15.0,18.0),("clip","analyse_scenes")=>(18.0,20.0),("clip","rendering")=>(20.0,92.0),
     ("plan","research")=>(10.0,90.0),
     ("translate","translating_script")=>(8.0,28.0),("translate","voice")=>(32.0,68.0),("translate","rendering")=>(68.0,95.0),
     ("upload","authorizing")=>(5.0,10.0),("upload","uploading")=>(10.0,95.0),
     ("refresh","syncing_video_stats")=>(12.0,55.0),("refresh","syncing_growth")=>(58.0,80.0),("refresh","building_creator_report")=>(82.0,98.0),
     _=>(0.0,100.0)
    };
    ((end-progress as f64)/(end-start).max(1.0)).clamp(0.0,1.0)
   }else{1.0};
   seconds+=average*factor;
  }
  if seconds.is_finite()&&seconds>0.0{Some(seconds.ceil().min(86400.0) as u64)}else{None}
 }

 pub fn heartbeat(&self){
  let now=chrono::Utc::now().timestamp();let mut changed=false;
  if let Ok(mut jobs)=self.inner.lock(){
   for job in jobs.values_mut(){
    if job.get("status").and_then(Value::as_str)!=Some("running"){continue;}
    let last=job["last_activity"].as_i64().or_else(||job["started"].as_i64()).unwrap_or(now);
    let previous=job["last_heartbeat"].as_i64().unwrap_or(0);
    if now-previous<15{continue;}
    let stage=job["stage"].as_str().unwrap_or("initializing").to_owned();
    let pct=job["pct"].as_u64().unwrap_or(0);
    let silent=now.saturating_sub(last).max(0);
    if let Some(log)=job["log"].as_array_mut(){
     log.push(json!(format!("HEARTBEAT stage={stage} pct={pct} no_progress_for={silent}s")));
     if log.len()>200{log.remove(0);}
    }
    job["last_heartbeat"]=json!(now);changed=true;
   }
  }
  if changed{self.emit();}
 }
 pub fn subscribe(&self)->broadcast::Receiver<String>{self.events.subscribe()}
 pub fn create(&self,kind:&str,label:&str)->(u64,CancellationToken){self.create_with_input(kind,label,Value::Null)}
 pub fn create_with_input(&self,kind:&str,label:&str,input:Value)->(u64,CancellationToken){
  let id=self.next.fetch_add(1,Ordering::Relaxed);let token=CancellationToken::new();
  if let Ok(mut m)=self.tokens.lock(){m.insert(id,token.clone());}
  if let Ok(mut m)=self.inner.lock(){
   m.insert(id,json!({"id":id,"kind":kind,"label":label,"input":input,"status":"queued","progress":0,"pct":0,"stage":"queued","created":chrono::Utc::now().timestamp(),"started":null,"finished":null,"log":["Job queued"],"result":null,"message":"","eta_seconds":null,"eta":null,"eta_updated_at":null,"last_activity":chrono::Utc::now().timestamp(),"last_heartbeat":null}));
   while m.len()>MAX_HISTORY{
    let remove=m.iter().find(|(_,v)|!matches!(v.get("status").and_then(Value::as_str),Some("queued"|"running"|"cancelling"))).map(|(k,_)|*k);
    if let Some(key)=remove{m.remove(&key);}else{break;}
   }
  }
  self.emit();(id,token)
 }
 pub fn update(&self,id:u64,status:&str,progress:u8,stage:&str,message:&str){
  let changed=self.stage_started.lock().ok().and_then(|mut map|{
   let prior=map.get(&id).map(|(old,instant)|(old.clone(),instant.elapsed().as_secs_f64()));
   match prior{
    Some((old,_seconds)) if old==stage=>None,
    Some((old,seconds))=>{map.insert(id,(stage.to_owned(),Instant::now()));Some((old,seconds))},
    None=>{map.insert(id,(stage.to_owned(),Instant::now()));None}
   }
  });
  if let Some((old,seconds))=changed{self.record_stage_sample(&old,seconds);}
  if let Ok(mut m)=self.inner.lock(){if let Some(j)=m.get_mut(&id){
   j["status"]=json!(status);j["progress"]=json!(progress.min(100));j["pct"]=json!(progress.min(100));
   j["stage"]=json!(stage);j["message"]=json!(message);j["last_activity"]=json!(chrono::Utc::now().timestamp());
   if status=="running"{
    let kind=j["kind"].as_str().unwrap_or("").to_owned();
    if let Some(eta)=self.estimate_eta(&kind,stage,progress.min(100)){j["eta_seconds"]=json!(eta);j["eta"]=json!(eta);j["eta_updated_at"]=json!(chrono::Utc::now().timestamp());}
    else{j["eta_seconds"]=Value::Null;j["eta"]=Value::Null;}
   }else{j["eta_seconds"]=Value::Null;}
   if j["started"].is_null()&&status=="running"{j["started"]=json!(chrono::Utc::now().timestamp());}
   if let Some(log)=j["log"].as_array_mut(){log.push(json!(format!("[{progress}%] {stage}: {message}")));if log.len()>200{log.remove(0);}}
  }}
  self.emit();
 }
 pub fn finish(&self,id:u64,result:Value){
  self.close_stage(id);
  if let Ok(mut m)=self.inner.lock(){if let Some(j)=m.get_mut(&id){
   j["status"]=json!("done");j["progress"]=json!(100);j["pct"]=json!(100);j["stage"]=json!("complete");
   j["result"]=result;j["finished"]=json!(chrono::Utc::now().timestamp());
   if let Some(log)=j["log"].as_array_mut(){log.push(json!("Job completed"));}
  }}
  if let Ok(mut m)=self.tokens.lock(){m.remove(&id);}self.emit();
 }
 pub fn fail(&self,id:u64,error:String){
  self.close_stage(id);
  if let Ok(mut m)=self.inner.lock(){if let Some(j)=m.get_mut(&id){
   j["status"]=json!("failed");j["stage"]=json!("failed");j["message"]=json!(error.clone());
   j["result"]=json!({"error":error});j["finished"]=json!(chrono::Utc::now().timestamp());
   if let Some(log)=j["log"].as_array_mut(){log.push(json!(format!("Failed: {error}")));}
  }}
  if let Ok(mut m)=self.tokens.lock(){m.remove(&id);}self.emit();
 }
 pub fn cancel(&self,id:u64)->bool{
  let token=self.tokens.lock().ok().and_then(|m|m.get(&id).cloned());
  if let Some(t)=token{t.cancel();self.update(id,"cancelling",0,"cancelling","Cancellation requested");true}else{false}
 }
 pub fn get(&self,id:u64)->Option<Value>{self.inner.lock().ok()?.get(&id).cloned()}
 pub fn list(&self)->Vec<Value>{self.inner.lock().map(|m|m.values().rev().cloned().collect()).unwrap_or_default()}
}
impl Default for JobRegistry{fn default()->Self{Self::new()}}

#[cfg(test)]
mod tests{
 use super::*;
 #[test]fn persists_completed_jobs_and_marks_active_jobs_interrupted(){
  let path=std::env::temp_dir().join(format!("purffle-jobs-{}.db",std::process::id()));
  let history=History::open(&path).unwrap();
  let registry=JobRegistry::with_history(2,history.clone());
  let(id,_)=registry.create("make","persistent test");
  registry.finish(id,json!({"ok":true}));
  let(active,_)=registry.create("clip","interrupted test");
  let restored=JobRegistry::with_history(2,history.clone());
  assert_eq!(restored.get(id).unwrap()["status"],"done");
  assert_eq!(restored.get(active).unwrap()["status"],"failed");
  assert!(restored.get(active).unwrap()["message"].as_str().unwrap().contains("restarted"));
  drop(restored);drop(registry);drop(history);
  let _=std::fs::remove_file(&path);let _=std::fs::remove_file(path.with_extension("db-wal"));let _=std::fs::remove_file(path.with_extension("db-shm"));
 }
 #[test]fn learned_stage_samples_produce_a_job_eta(){
  let path=std::env::temp_dir().join(format!("purffle-eta-{}.db",std::process::id()));
  let history=History::open(&path).unwrap();
  history.set_meta("stage_timing_v1",Some(r#"{"stages":{"writing_script":{"samples":3,"average_seconds":12.0},"voice":{"samples":4,"average_seconds":20.0},"rendering":{"samples":5,"average_seconds":90.0}}}"#)).unwrap();
  let registry=JobRegistry::with_history(1,history.clone());
  let eta=registry.estimate_eta("make","writing_script",5).unwrap();
  assert!(eta>0&&eta<=122);
  let(id,_)=registry.create("make","eta test");
  registry.update(id,"running",5,"writing_script","writing");
  let job=registry.get(id).unwrap();
  assert!(job["eta"].as_u64().unwrap_or(0)>0);
  drop(registry);drop(history);
  let _=std::fs::remove_file(&path);let _=std::fs::remove_file(path.with_extension("db-wal"));let _=std::fs::remove_file(path.with_extension("db-shm"));
 }
 #[test]fn records_stage_runtime_samples_in_persistent_history(){
  let path=std::env::temp_dir().join(format!("purffle-stage-timing-{}.db",std::process::id()));
  let history=History::open(&path).unwrap();
  let registry=JobRegistry::with_history(1,history.clone());
  let(id,_)=registry.create("make","stage timing");
  registry.update(id,"running",5,"writing_script","writing");
  std::thread::sleep(std::time::Duration::from_millis(70));
  registry.update(id,"running",45,"rendering","rendering");
  std::thread::sleep(std::time::Duration::from_millis(70));
  registry.finish(id,json!({"ok":true}));
  let report=history.get_meta("stage_timing_v1").unwrap().unwrap();
  let value:Value=serde_json::from_str(&report).unwrap();
  assert!(value["stages"]["writing_script"]["samples"].as_u64().unwrap_or(0)>=1);
  assert!(value["stages"]["rendering"]["average_seconds"].as_f64().unwrap_or(0.0)>=0.05);
  drop(registry);drop(history);
  let _=std::fs::remove_file(&path);let _=std::fs::remove_file(path.with_extension("db-wal"));let _=std::fs::remove_file(path.with_extension("db-shm"));
 }


 #[test]fn cold_start_jobs_get_a_fallback_eta_before_any_stage_samples_exist(){
  let path=std::env::temp_dir().join(format!("purffle-eta-cold-{}.db",std::process::id()));
  let history=History::open(&path).unwrap();
  let registry=JobRegistry::with_history(1,history.clone());
  let(id,_)=registry.create("make","cold start");
  registry.update(id,"running",5,"writing_script","writing");
  let job=registry.get(id).unwrap();
  assert!(job["eta"].as_u64().unwrap_or(0)>0);
  drop(registry);drop(history);
  let _=std::fs::remove_file(&path);let _=std::fs::remove_file(path.with_extension("db-wal"));let _=std::fs::remove_file(path.with_extension("db-shm"));
 }
}
