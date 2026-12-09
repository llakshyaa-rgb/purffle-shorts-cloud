//! Bounded in-process background jobs with cancellation and live Studio events.
use serde_json::{json,Value};
use std::{collections::BTreeMap,sync::{Arc,Mutex},sync::atomic::{AtomicU64,Ordering}};
use tokio::sync::{broadcast,OwnedSemaphorePermit,Semaphore};
use tokio_util::sync::CancellationToken;

#[derive(Clone)]
pub struct JobRegistry {
 inner:Arc<Mutex<BTreeMap<u64,Value>>>,
 tokens:Arc<Mutex<BTreeMap<u64,CancellationToken>>>,
 next:Arc<AtomicU64>,
 events:broadcast::Sender<String>,
 permits:Arc<Semaphore>,
}
impl JobRegistry {
 pub fn new()->Self{Self::with_limit(1)}
 pub fn with_limit(limit:usize)->Self{
  let(events,_)=broadcast::channel(128);
  Self{inner:Arc::new(Mutex::new(BTreeMap::new())),tokens:Arc::new(Mutex::new(BTreeMap::new())),
   next:Arc::new(AtomicU64::new(1)),events,permits:Arc::new(Semaphore::new(limit.max(1)))}
 }
 pub async fn acquire(&self)->Option<OwnedSemaphorePermit>{self.permits.clone().acquire_owned().await.ok()}
 fn emit(&self){let payload=serde_json::to_string(&self.list()).unwrap_or_else(|_|"[]".into());let _=self.events.send(payload);}
 pub fn subscribe(&self)->broadcast::Receiver<String>{self.events.subscribe()}
 pub fn create(&self,kind:&str,label:&str)->(u64,CancellationToken){self.create_with_input(kind,label,Value::Null)}
 pub fn create_with_input(&self,kind:&str,label:&str,input:Value)->(u64,CancellationToken){
  let id=self.next.fetch_add(1,Ordering::Relaxed);let token=CancellationToken::new();
  if let Ok(mut m)=self.tokens.lock(){m.insert(id,token.clone());}
  if let Ok(mut m)=self.inner.lock(){m.insert(id,json!({"id":id,"kind":kind,"label":label,"input":input,"status":"queued","progress":0,"pct":0,"stage":"queued","created":chrono::Utc::now().timestamp(),"started":null,"finished":null,"log":["Job queued"],"result":null,"message":""}));}
  self.emit();(id,token)
 }
 pub fn update(&self,id:u64,status:&str,progress:u8,stage:&str,message:&str){
  if let Ok(mut m)=self.inner.lock(){if let Some(j)=m.get_mut(&id){j["status"]=json!(status);j["progress"]=json!(progress.min(100));j["pct"]=json!(progress.min(100));j["stage"]=json!(stage);j["message"]=json!(message);if j["started"].is_null()&&status=="running"{j["started"]=json!(chrono::Utc::now().timestamp());}if let Some(log)=j["log"].as_array_mut(){log.push(json!(format!("[{progress}%] {stage}: {message}")));if log.len()>200{log.remove(0);}}}}
  self.emit();
 }
 pub fn finish(&self,id:u64,result:Value){
  if let Ok(mut m)=self.inner.lock(){if let Some(j)=m.get_mut(&id){j["status"]=json!("done");j["progress"]=json!(100);j["pct"]=json!(100);j["stage"]=json!("complete");j["result"]=result;j["finished"]=json!(chrono::Utc::now().timestamp());if let Some(log)=j["log"].as_array_mut(){log.push(json!("Job completed"));}}}
  if let Ok(mut m)=self.tokens.lock(){m.remove(&id);}self.emit();
 }
 pub fn fail(&self,id:u64,error:String){
  if let Ok(mut m)=self.inner.lock(){if let Some(j)=m.get_mut(&id){j["status"]=json!("failed");j["stage"]=json!("failed");j["message"]=json!(error);j["result"]=json!({"error":j["message"]});j["finished"]=json!(chrono::Utc::now().timestamp());if let Some(log)=j["log"].as_array_mut(){log.push(json!(format!("Failed: {}",j["message"].as_str().unwrap_or("unknown error"))));}}}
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
