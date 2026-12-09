//! Durable-in-process background job registry shared by Studio polling and SSE.
use serde_json::{json,Value};
use std::{collections::BTreeMap,sync::{Arc,Mutex},sync::atomic::{AtomicU64,Ordering}};
use tokio::sync::{broadcast,Semaphore,OwnedSemaphorePermit};
use tokio_util::sync::CancellationToken;

#[derive(Clone)]
pub struct JobRegistry {
    inner:Arc<Mutex<BTreeMap<u64,Value>>>,
    tokens:Arc<Mutex<BTreeMap<u64,CancellationToken>>>,
    next:Arc<AtomicU64>,
    events:broadcast::Sender<String>,\n    permits:Arc<Semaphore>,
}
impl JobRegistry {
    pub fn new()->Self {
        let (events,_)=broadcast::channel(128);
        Self{inner:Arc::new(Mutex::new(BTreeMap::new())),tokens:Arc::new(Mutex::new(BTreeMap::new())),next:Arc::new(AtomicU64::new(1)),events}
    }
    fn emit(&self) {
        let payload=serde_json::to_string(&self.list()).unwrap_or_else(|_|"[]".into());
        let _=self.events.send(payload);
    }
    pub fn subscribe(&self)->broadcast::Receiver<String>{self.events.subscribe()}
    pub fn create(&self,kind:&str,label:&str)->(u64,CancellationToken) {
        let id=self.next.fetch_add(1,Ordering::Relaxed);
        let token=CancellationToken::new();
        if let Ok(mut map)=self.tokens.lock(){map.insert(id,token.clone());}
        if let Ok(mut map)=self.inner.lock(){map.insert(id,json!({"id":id,"kind":kind,"label":label,"status":"queued","progress":0,"stage":"queued","created":chrono::Utc::now().timestamp(),"result":null,"message":""}));}
        self.emit();(id,token)
    }
    pub fn update(&self,id:u64,status:&str,progress:u8,stage:&str,message:&str) {
        if let Ok(mut map)=self.inner.lock(){if let Some(j)=map.get_mut(&id){j["status"]=json!(status);j["progress"]=json!(progress.min(100));j["stage"]=json!(stage);j["message"]=json!(message);}}
        self.emit();
    }
    pub fn finish(&self,id:u64,result:Value) {
        if let Ok(mut map)=self.inner.lock(){if let Some(j)=map.get_mut(&id){j["status"]=json!("done");j["progress"]=json!(100);j["stage"]=json!("complete");j["result"]=result;j["finished"]=json!(chrono::Utc::now().timestamp());}}
        if let Ok(mut map)=self.tokens.lock(){map.remove(&id);}
        self.emit();
    }
    pub fn fail(&self,id:u64,error:String) {
        if let Ok(mut map)=self.inner.lock(){if let Some(j)=map.get_mut(&id){j["status"]=json!("failed");j["stage"]=json!("failed");j["message"]=json!(error);j["result"]=json!({"error":j["message"]});j["finished"]=json!(chrono::Utc::now().timestamp());}}
        if let Ok(mut map)=self.tokens.lock(){map.remove(&id);}
        self.emit();
    }
    pub fn cancel(&self,id:u64)->bool {
        let token=self.tokens.lock().ok().and_then(|m|m.get(&id).cloned());
        if let Some(t)=token {t.cancel();self.update(id,"cancelling",0,"cancelling","Cancellation requested");true}else{false}
    }
    pub fn cancelled(&self,id:u64)->bool {
        self.tokens.lock().ok().and_then(|m|m.get(&id).map(CancellationToken::is_cancelled)).unwrap_or(false)
    }
    pub fn get(&self,id:u64)->Option<Value>{self.inner.lock().ok()?.get(&id).cloned()}
    pub fn list(&self)->Vec<Value>{self.inner.lock().map(|m|m.values().rev().cloned().collect()).unwrap_or_default()}
}
impl Default for JobRegistry {fn default()->Self{Self::new()}}
