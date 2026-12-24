//! YouTube OAuth, resumable publishing and channel-stat synchronization.
//! OAuth client secrets and refresh tokens remain on the device; neither is returned by API handlers.
use anyhow::{Context,Result};
use chrono::Utc;
use reqwest::{Client,header::{AUTHORIZATION,CONTENT_RANGE,CONTENT_TYPE,HeaderValue}};
use serde::{Deserialize,Serialize};
use serde_json::{json,Value};
use std::{path::{Path,PathBuf},sync::atomic::{AtomicU64,Ordering}};
use tokio::{fs,io::{AsyncReadExt,AsyncSeekExt}};

const AUTH_URL:&str="https://accounts.google.com/o/oauth2/v2/auth";
const TOKEN_URL:&str="https://oauth2.googleapis.com/token";
const API:&str="https://www.googleapis.com/youtube/v3";
const SCOPES:&str="https://www.googleapis.com/auth/youtube.upload https://www.googleapis.com/auth/youtube.readonly https://www.googleapis.com/auth/yt-analytics.readonly https://www.googleapis.com/auth/youtube.force-ssl";
static NONCE:AtomicU64=AtomicU64::new(1);

#[derive(Clone,Debug,Deserialize)]
struct ClientFile { installed:Option<ClientDetails>, web:Option<ClientDetails> }
#[derive(Clone,Debug,Deserialize)]
struct ClientDetails { client_id:String,client_secret:String,auth_uri:Option<String>,token_uri:Option<String>,redirect_uris:Option<Vec<String>> }
#[derive(Clone,Debug,Serialize,Deserialize)]
pub struct Token { access_token:String,#[serde(default)] refresh_token:Option<String>,expires_at:i64,#[serde(default)] token_type:String,#[serde(default)] scope:String,
 #[serde(default,skip_serializing_if="Option::is_none")] client_id:Option<String>,#[serde(default,skip_serializing_if="Option::is_none")] client_secret:Option<String>,#[serde(default,skip_serializing_if="Option::is_none")] token_uri:Option<String> }
#[derive(Deserialize)]
struct TokenWire {access_token:String,#[serde(default)] refresh_token:Option<String>,#[serde(default)] expires_in:i64,#[serde(default)] token_type:String,#[serde(default)] scope:String}
#[derive(Clone,Debug,Serialize)]
pub struct AuthStatus { pub connected:bool,pub account_hint:Option<String>,pub expires_at:Option<i64>,pub needs_reauth:bool }

fn setting(config:&crate::config::EngineConfig,key:&str,default:&str)->String{
 config.string(key).unwrap_or(default).trim().to_owned()
}
fn paths(config:&crate::config::EngineConfig)->(PathBuf,PathBuf){
 (PathBuf::from(setting(config,"CLIENT_SECRETS","credentials.json")),PathBuf::from(setting(config,"TOKEN_FILE","token.json")))
}
fn client_details(config:&crate::config::EngineConfig)->Result<ClientDetails>{
 let (path,_)=paths(config);
 let raw=std::fs::read_to_string(&path).with_context(||format!("Google OAuth client file {} is missing",path.display()))?;
 let file:ClientFile=serde_json::from_str(&raw).context("Google OAuth client JSON is invalid")?;
 file.installed.or(file.web).context("OAuth JSON must contain an installed or web client")
}
fn encode(s:&str)->String{
 let mut out=String::new();for b in s.bytes(){if b.is_ascii_alphanumeric()||b"-_.~".contains(&b){out.push(b as char)}else{out.push_str(&format!("%{b:02X}"));}}out
}
fn redirect()->String{
 let host=std::env::var("PURFFLE_ENGINE_PUBLIC_URL").ok().filter(|v|!v.trim().is_empty())
  .unwrap_or_else(||format!("http://127.0.0.1:{}",std::env::var("PURFFLE_ENGINE_PORT").unwrap_or_else(|_|"8766".into())));
 format!("{}/oauth/youtube/callback",host.trim_end_matches('/'))
}
fn nonce()->String{
 let mut bytes=[0u8;32];
 if std::fs::File::open("/dev/urandom").and_then(|mut f|std::io::Read::read_exact(&mut f,&mut bytes)).is_err(){
  let seed=format!("{}:{}:{}",Utc::now().timestamp_nanos_opt().unwrap_or_default(),std::process::id(),NONCE.fetch_add(1,Ordering::Relaxed));
  bytes.copy_from_slice(&sha2::Sha256::digest(seed.as_bytes()));
 }
 hex::encode(bytes)
}
use sha2::Digest;


fn next_slot_in<Tz:chrono::TimeZone>(tz:Tz,slots:&[(u32,u32)],taken:&[String])->Option<String>
where Tz::Offset:std::fmt::Display {
 let now=Utc::now();
 let local_now=now.with_timezone(&tz);
 for offset in 0..60{
  let day=local_now.date_naive()+chrono::Duration::days(offset);
  for (hour,minute) in slots{
   let time=chrono::NaiveTime::from_hms_opt(*hour,*minute,0)?;
   let local=tz.from_local_datetime(&day.and_time(time)).earliest();
   let Some(local)=local else{continue;};
   let candidate=local.with_timezone(&Utc);
   if candidate<now+chrono::Duration::minutes(15){continue;}
   let occupied=taken.iter().filter(|v|!v.trim().is_empty()).any(|value|{
    chrono::DateTime::parse_from_rfc3339(value).ok().is_some_and(|dt|dt.with_timezone(&tz)==local)
   });
   if !occupied{return Some(candidate.to_rfc3339_opts(chrono::SecondsFormat::Secs,true));}
  }
 }
 None
}
pub fn next_publish_slot(config:&crate::config::EngineConfig,history:&crate::history::History)->Option<String>{
 let mut slots=config.list("PUBLISH_TIMES").into_iter().filter_map(|value|{
  let (h,m)=value.split_once(':')?;let hour=h.parse::<u32>().ok()?;let minute=m.parse::<u32>().ok()?;
  if hour<=23&&minute<=59{Some((hour,minute))}else{None}
 }).collect::<Vec<_>>();
 slots.sort();slots.dedup();if slots.is_empty(){return None;}
 let taken=history.recent(1000).unwrap_or_default().into_iter().filter_map(|row|row.get("publish_at").and_then(Value::as_str).map(str::to_owned)).collect::<Vec<_>>();
 if let Some(zone)=config.string("TIMEZONE").filter(|v|!v.trim().is_empty()).and_then(|v|v.parse::<chrono_tz::Tz>().ok()){
  next_slot_in(zone,&slots,&taken)
 }else{
  next_slot_in(chrono::Local,&slots,&taken)
 }
}
pub fn begin_auth(config:&crate::config::EngineConfig,history:&crate::history::History)->Result<String>{
 let client=client_details(config)?;let state=nonce();
 history.set_meta("youtube_oauth_state",Some(&state))?;
 let redirect_uri=redirect();
 let url=format!("{}?client_id={}&redirect_uri={}&response_type=code&scope={}&access_type=offline&prompt=consent&include_granted_scopes=true&state={}",
  client.auth_uri.as_deref().unwrap_or(AUTH_URL),encode(&client.client_id),encode(&redirect_uri),encode(SCOPES),encode(&state));
 Ok(url)
}
pub async fn finish_auth(config:&crate::config::EngineConfig,history:&crate::history::History,code:&str,state:&str)->Result<()>{
 let expected=history.get_meta("youtube_oauth_state")?.unwrap_or_default();
 anyhow::ensure!(!expected.is_empty()&&expected==state,"OAuth state did not match; restart YouTube connection");
 history.set_meta("youtube_oauth_state",None)?;
 let client=client_details(config)?;
 let redirect_uri=redirect();
 let response=Client::new().post(client.token_uri.as_deref().unwrap_or(TOKEN_URL))
  .form(&[("code",code),("client_id",client.client_id.as_str()),("client_secret",client.client_secret.as_str()),
   ("redirect_uri",redirect_uri.as_str()),("grant_type","authorization_code")]).send().await?;
 let status=response.status();let body=response.text().await?;
 anyhow::ensure!(status.is_success(),"Google token exchange failed (HTTP {status}): {}",body.chars().take(500).collect::<String>());
 let wire:TokenWire=serde_json::from_str(&body).context("Google returned an invalid token response")?;
 let token=Token{access_token:wire.access_token,refresh_token:wire.refresh_token,expires_at:Utc::now().timestamp()+wire.expires_in.max(0),token_type:wire.token_type,scope:wire.scope,
  client_id:Some(client.client_id.clone()),client_secret:Some(client.client_secret.clone()),token_uri:client.token_uri.clone()};
 save_token(config,&token).await?;
 Ok(())
}
async fn save_token(config:&crate::config::EngineConfig,token:&Token)->Result<()>{
 let (_,path)=paths(config);if let Some(p)=path.parent(){fs::create_dir_all(p).await?;}
 let temp=path.with_extension("json.tmp");fs::write(&temp,serde_json::to_vec(token)?).await?;fs::rename(&temp,&path).await?;
 #[cfg(unix)] {use std::os::unix::fs::PermissionsExt;let _=std::fs::set_permissions(&path,std::fs::Permissions::from_mode(0o600));}
 Ok(())
}
fn parse_saved_token(raw:&[u8])->Result<Token>{
 let value:Value=serde_json::from_slice(raw).context("Saved YouTube token is invalid JSON")?;
 // Python google-auth stores the access token as "token", expiry as an RFC3339
 // "expiry" string, and scopes as an array. Rust stores normalized fields.
 let refresh_token=value.get("refresh_token").and_then(Value::as_str).filter(|v|!v.trim().is_empty()).map(str::to_owned);
 let access_token=value.get("access_token").or_else(||value.get("token")).and_then(Value::as_str).unwrap_or("").to_owned();
 anyhow::ensure!(!access_token.is_empty()||refresh_token.is_some(),"Saved YouTube token has neither an access token nor a refresh token");
 let expires_at=value.get("expires_at").and_then(Value::as_i64).or_else(||value.get("expiry").and_then(Value::as_str)
  .and_then(|raw|chrono::DateTime::parse_from_rfc3339(raw).ok()).map(|dt|dt.timestamp())).unwrap_or(0);
 let scope=value.get("scope").and_then(Value::as_str).map(str::to_owned).or_else(||value.get("scopes").and_then(Value::as_array)
  .map(|items|items.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(" "))).unwrap_or_default();
 Ok(Token{access_token,refresh_token,expires_at,token_type:value.get("token_type").and_then(Value::as_str).unwrap_or("Bearer").to_owned(),scope,
  client_id:value.get("client_id").and_then(Value::as_str).map(str::to_owned),client_secret:value.get("client_secret").and_then(Value::as_str).map(str::to_owned),
  token_uri:value.get("token_uri").and_then(Value::as_str).map(str::to_owned)})
}
async fn load_token(config:&crate::config::EngineConfig)->Result<Token>{
 let (_,path)=paths(config);let raw=fs::read(&path).await.with_context(||format!("YouTube is not connected. Connect it in Studio (token file: {}).",path.display()))?;
 parse_saved_token(&raw).context("Saved YouTube token is invalid; reconnect YouTube")
}
async fn access_token(config:&crate::config::EngineConfig)->Result<String>{
 let mut token=load_token(config).await?;
 if token.expires_at>Utc::now().timestamp()+90{return Ok(token.access_token);}
 let refresh=token.refresh_token.clone().context("YouTube refresh token is missing; reconnect YouTube")?;
 let client=if let (Some(client_id),Some(client_secret))=(token.client_id.clone(),token.client_secret.clone()){
  // google-auth refreshes with the client credentials embedded in token.json;
  // prefer those over a possibly replaced credentials.json.
  ClientDetails{client_id,client_secret,auth_uri:None,token_uri:token.token_uri.clone(),redirect_uris:None}
 }else{client_details(config)?};
 let response=Client::new().post(client.token_uri.as_deref().unwrap_or(TOKEN_URL))
  .form(&[("client_id",client.client_id.as_str()),("client_secret",client.client_secret.as_str()),("refresh_token",refresh.as_str()),("grant_type","refresh_token")]).send().await?;
 let status=response.status();let body=response.text().await?;
 anyhow::ensure!(status.is_success(),"Google token refresh failed (HTTP {status}); reconnect YouTube");
 let v:Value=serde_json::from_str(&body)?;token.access_token=v["access_token"].as_str().context("refresh response omitted access_token")?.to_owned();
 token.expires_at=Utc::now().timestamp()+v["expires_in"].as_i64().unwrap_or(3600);
 if let Some(scope)=v["scope"].as_str(){token.scope=scope.into();}
 save_token(config,&token).await?;Ok(token.access_token)
}
pub async fn status(config:&crate::config::EngineConfig)->AuthStatus{
 match load_token(config).await{
  Ok(t)=>AuthStatus{connected:t.expires_at>Utc::now().timestamp()||t.refresh_token.is_some(),account_hint:None,expires_at:Some(t.expires_at),needs_reauth:t.refresh_token.is_none()},
  Err(_)=>AuthStatus{connected:false,account_hint:None,expires_at:None,needs_reauth:true}
 }
}
fn auth(value:&str)->HeaderValue{HeaderValue::from_str(&format!("Bearer {value}")).unwrap_or(HeaderValue::from_static("Bearer"))}
fn upload_localizations(script:Option<&Value>,language:&str)->Value{
 let mut out=serde_json::Map::new();
 if let Some(items)=script.and_then(|value|value.get("localizations")).and_then(Value::as_array){
  for item in items{
   let Some(lang)=item["language"].as_str()else{continue;};
   let Some(title)=item["title"].as_str().filter(|title|!title.is_empty())else{continue;};
   if lang==language{continue;}
   let description=item["description"].as_str().unwrap_or("");
   out.insert(lang.to_owned(),json!({"title":title.chars().take(100).collect::<String>(),"description":description.chars().take(4900).collect::<String>()}));
  }
 }
 Value::Object(out)
}
fn upload_body(row:&Value,config:&crate::config::EngineConfig,history:&crate::history::History)->Value{
 let tags=match row.get("tags"){
  Some(Value::Array(values))=>values.clone(),
  Some(Value::String(raw))=>serde_json::from_str::<Value>(raw).ok().and_then(|v|v.as_array().cloned()).unwrap_or_default(),
  _=>Vec::new()
 };
 let tags=tags.into_iter().filter_map(|v|v.as_str().map(str::to_owned)).collect::<Vec<_>>();
 let scheduled=row.get("publish_at").and_then(Value::as_str).filter(|s|!s.is_empty()).map(str::to_owned)
  .or_else(||next_publish_slot(config,history));
 let privacy=if scheduled.is_some(){"private"}else{row.get("privacy").and_then(Value::as_str).or_else(||config.string("PRIVACY")).or_else(||config.string("YT_PRIVACY")).unwrap_or("private")};
 let script_value=row.get("folder").and_then(Value::as_str).filter(|folder|!folder.trim().is_empty())
  .and_then(|folder|std::fs::read_to_string(Path::new(folder).join("script.json")).ok())
  .and_then(|raw|serde_json::from_str::<Value>(&raw).ok())
  .or_else(||row.get("id").and_then(Value::as_i64).and_then(|id|history.get_meta(&format!("video_{id}_script")).ok().flatten())
   .and_then(|raw|serde_json::from_str::<Value>(&raw).ok()));
 let made_for_kids=config.boolean("MADE_FOR_KIDS");
 let category=script_value.as_ref().and_then(|v|v.get("category_id").and_then(Value::as_str).map(str::to_owned)
  .or_else(||v.get("category_id").and_then(Value::as_i64).map(|id|id.to_string())))
  .unwrap_or_else(||match script_value.as_ref().and_then(|v|v["category"].as_str()).unwrap_or("education"){
   "science"=>"28","entertainment"=>"24","people"=>"22","howto"=>"26","news"=>"25","gaming"=>"20",
   "autos"=>"2","sports"=>"17","travel"=>"19","comedy"=>"23","film"=>"1","music"=>"10","pets"=>"15",_=>"27"
  }.to_owned());
 let mut status=json!({"privacyStatus":privacy,"selfDeclaredMadeForKids":made_for_kids,"embeddable":true});
 if config.boolean("SYNTHETIC_MEDIA"){status["containsSyntheticMedia"]=json!(true);}
 if let Some(at)=scheduled.as_deref(){status["publishAt"]=json!(at);}
 let language=row["language"].as_str().filter(|value|!value.trim().is_empty()).unwrap_or(config.string("LANGUAGE").unwrap_or("en"));
 let localizations=upload_localizations(script_value.as_ref(),language);
 let mut body=json!({"snippet":{"title":row["title"].as_str().unwrap_or("Purffle video").chars().take(100).collect::<String>(),
  "description":row["description"].as_str().unwrap_or("").chars().take(4900).collect::<String>(),
  "tags":tags,"categoryId":category,"defaultLanguage":language,"defaultAudioLanguage":language},"status":status});
 if localizations.as_object().is_some_and(|items|!items.is_empty()){body["localizations"]=localizations;}
 body
}
pub fn quota_day_start()->String{
 let now=Utc::now().with_timezone(&chrono_tz::America::Los_Angeles);
 now.date_naive().and_hms_opt(0,0,0).unwrap().and_local_timezone(chrono_tz::America::Los_Angeles)
  .earliest().unwrap().with_timezone(&Utc).to_rfc3339()
}
pub fn next_quota_reset()->String{
 let now=Utc::now().with_timezone(&chrono_tz::America::Los_Angeles);
 now.date_naive().succ_opt().unwrap_or(now.date_naive()).and_hms_opt(0,0,0).unwrap()
  .and_local_timezone(chrono_tz::America::Los_Angeles).earliest().unwrap().with_timezone(&Utc).to_rfc3339()
}
pub async fn upload(config:&crate::config::EngineConfig,row:&Value,history:&crate::history::History,mut progress:impl FnMut(u8,&str))->Result<String>{
 let daily_limit=config.number("YT_DAILY_LIMIT").unwrap_or(6.0) as i64;
 if daily_limit>0{
  let midnight=quota_day_start();
  let used=history.uploads_since(&midnight)?;
  anyhow::ensure!(used<daily_limit,"YouTube daily upload limit reached ({used}/{daily_limit}). Try again after the daily quota resets.");
 }
 let path=row.get("video_path").and_then(Value::as_str).context("video has no output file")?;
 let path=Path::new(path);anyhow::ensure!(path.is_file(),"video file does not exist: {}",path.display());
 let size=fs::metadata(path).await?.len();anyhow::ensure!(size>0,"video file is empty");
 let bearer=access_token(config).await?;let client=Client::builder().timeout(std::time::Duration::from_secs(180)).build()?;
 let body=upload_body(row,config,history);
 let parts=if body.get("localizations").and_then(Value::as_object).is_some_and(|items|!items.is_empty()){"snippet,status,localizations"}else{"snippet,status"};
 let start=client.post(format!("{API}/videos?uploadType=resumable&part={parts}"))
  .header(AUTHORIZATION,auth(&bearer)).header(CONTENT_TYPE,"application/json; charset=UTF-8")
  .header("X-Upload-Content-Type","video/mp4").header("X-Upload-Content-Length",size.to_string()).json(&body).send().await?;
 let status=start.status();let location=start.headers().get("location").and_then(|v|v.to_str().ok()).map(str::to_owned);
 if !status.is_success()||location.is_none(){
  let body=start.text().await.unwrap_or_default();
  if body.contains("quotaExceeded")||body.contains("uploadLimitExceeded"){anyhow::bail!("YOUTUBE_QUOTA_EXCEEDED: HTTP {status}: {}",body.chars().take(500).collect::<String>());}
  anyhow::bail!("YouTube upload session could not be created (HTTP {status}): {}",body.chars().take(500).collect::<String>());
 }
 let location=location.unwrap();let mut file=fs::File::open(path).await?;let chunk_size=8*1024*1024usize;let mut offset=0u64;let mut buffer=vec![0u8;chunk_size];let mut video_id=None;
 loop{
  let wanted=(size-offset).min(chunk_size as u64) as usize;let n=file.read(&mut buffer[..wanted]).await?;anyhow::ensure!(n>0,"video file ended before expected upload size");
  let end=offset+n as u64-1;let mut attempts=0u32;
  let response=loop{
   let sent=client.put(&location).header(AUTHORIZATION,auth(&bearer))
    .header(CONTENT_TYPE,"video/mp4").header(CONTENT_RANGE,format!("bytes {offset}-{end}/{size}"))
    .body(buffer[..n].to_vec()).send().await;
   match sent{
    Ok(response)if response.status().is_success()||response.status().as_u16()==308=>break response,
    Ok(response)if response.status().as_u16()==429||response.status().is_server_error()=>{
     attempts+=1;if attempts>8{anyhow::bail!("YouTube upload exceeded eight retries (HTTP {})",response.status());}
     tokio::time::sleep(std::time::Duration::from_secs(2u64.pow(attempts.min(6)))).await;
    },
    Ok(response)=>{let code=response.status();let text=response.text().await.unwrap_or_default();if text.contains("quotaExceeded")||text.contains("uploadLimitExceeded"){anyhow::bail!("YOUTUBE_QUOTA_EXCEEDED: HTTP {code}: {}",text.chars().take(700).collect::<String>());}anyhow::bail!("YouTube upload failed (HTTP {code}): {}",text.chars().take(700).collect::<String>());},
    Err(error)=>{attempts+=1;if attempts>8{return Err(error.into());}tokio::time::sleep(std::time::Duration::from_secs(2u64.pow(attempts.min(6)))).await;}
   }
  };
  if response.status().is_success(){
   let value:Value=response.json().await?;video_id=value["id"].as_str().map(str::to_owned);
   offset=end+1;break;
  }
  if response.status().as_u16()==308{
   // Google reports the last byte it has durably received. A missing Range means
   // the server accepted none of this chunk; never assume the whole chunk landed.
   let acknowledged=response.headers().get("range").and_then(|v|v.to_str().ok())
    .and_then(|value|value.rsplit('-').next()).and_then(|value|value.parse::<u64>().ok());
   offset=acknowledged.map(|last|last.saturating_add(1)).unwrap_or(0).min(size);
   file.seek(std::io::SeekFrom::Start(offset)).await?;
   progress(((offset as f64/size as f64)*95.0) as u8,"uploading");
   continue;
  }
 }
 let id=video_id.context("YouTube upload finished without returning a video ID")?;
 if config.boolean("UPLOAD_CAPTIONS"){
  if let Some(folder)=row.get("folder").and_then(Value::as_str){
   let srt=Path::new(folder).join("captions.srt");
   if srt.is_file(){if let Err(error)=upload_captions(&client,&bearer,&srt,&id,row["language"].as_str().unwrap_or("en")).await{tracing::warn!("YouTube caption upload skipped: {error:#}");}}
  }
 }
 if let Some(playlist)=config.string("PLAYLIST_ID").filter(|s|!s.trim().is_empty()){
  match client.post(format!("{API}/playlistItems?part=snippet")).header(AUTHORIZATION,auth(&bearer))
   .json(&json!({"snippet":{"playlistId":playlist,"resourceId":{"kind":"youtube#video","videoId":id}}})).send().await{
    Ok(response) if response.status().is_success()=>{},
    Ok(response)=>{let status=response.status();let body=response.text().await.unwrap_or_default();tracing::warn!("YouTube video {id} uploaded but playlist attachment failed (HTTP {status}): {}",body.chars().take(400).collect::<String>());},
    Err(error)=>tracing::warn!("YouTube video {id} uploaded but playlist attachment request failed: {error}")
   }
 }
 progress(100,"published");
 Ok(id)
}

async fn upload_captions(client:&Client,bearer:&str,path:&Path,language:&str,video_id:&str)->Result<()>{
 let media=fs::read(path).await?;
 if media.is_empty(){return Ok(());}
 let snippet=json!({"videoId":video_id,"language":language,"name":language,"isDraft":false}).to_string();
 let boundary=format!("purffle-{}",Utc::now().timestamp_nanos_opt().unwrap_or_default());
 let mut body=Vec::with_capacity(snippet.len()+media.len()+256);
 body.extend_from_slice(format!("--{boundary}\r\nContent-Type: application/json; charset=UTF-8\r\n\r\n{snippet}\r\n--{boundary}\r\nContent-Type: application/octet-stream\r\nContent-Transfer-Encoding: binary\r\n\r\n").as_bytes());
 body.extend_from_slice(&media);body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
 client.post("https://www.googleapis.com/upload/youtube/v3/captions?part=snippet&uploadType=multipart")
  .header(AUTHORIZATION,auth(bearer)).header(CONTENT_TYPE,format!("multipart/related; boundary={boundary}")).body(body).send().await?.error_for_status()?;
 Ok(())
}
pub async fn sync_stats(config:&crate::config::EngineConfig,history:&crate::history::History)->Result<usize>{
 let ids=history.live_video_ids(500)?;if ids.is_empty(){return Ok(0);}
 // Match Python: a configured public-data API key avoids requiring OAuth for video statistics.
 let api_key=config.string("YOUTUBE_API_KEY").filter(|value|!value.trim().is_empty()).map(str::to_owned);
 let bearer=if api_key.is_none(){Some(access_token(config).await?)}else{None};
 let client=Client::builder().timeout(std::time::Duration::from_secs(20)).build()?;let mut updated=0;
 for batch in ids.chunks(50){
  let mut request=client.get(format!("{API}/videos"))
   .query(&[("part","statistics"),("id",&batch.join(",")),("maxResults","50")]);
  if let Some(key)=api_key.as_deref(){request=request.query(&[("key",key)]);}
  else if let Some(token)=bearer.as_ref(){request=request.header(AUTHORIZATION,auth(token));}
  let response=match request.send().await{
   Ok(response)=>match response.error_for_status(){Ok(response)=>response,Err(error)=>{tracing::warn!("Could not read YouTube video statistics batch: {error}");break;}},
   Err(error)=>{tracing::warn!("Could not request YouTube video statistics batch: {error}");break;}
  };
  let body:Value=match response.json().await{Ok(body)=>body,Err(error)=>{tracing::warn!("Could not parse YouTube video statistics response: {error}");break;}};
  for item in body["items"].as_array().into_iter().flatten(){
   let id=item["id"].as_str().unwrap_or("");
   let num=|key:&str|item["statistics"][key].as_str().and_then(|s|s.parse::<i64>().ok()).unwrap_or(0);
   history.set_stats(id,num("viewCount"),num("likeCount"),num("commentCount"))?;updated+=1;
  }
 }
 Ok(updated)
}
fn retention_columns_complete(headers:&[String])->bool{
 ["video","averageViewDuration","averageViewPercentage","estimatedMinutesWatched"]
  .iter().all(|name|headers.iter().any(|header|header==name))
}
pub async fn sync_retention_detailed(config:&crate::config::EngineConfig,history:&crate::history::History)->Result<(usize,Vec<String>)>{
 let ids=history.live_video_ids(500)?;if ids.is_empty(){return Ok((0,Vec::new()));}
 let bearer=access_token(config).await?;let client=Client::new();
 let end=Utc::now().date_naive()-chrono::Days::new(2);
 let start=end-chrono::Days::new(365);
 let start_text=start.to_string();let end_text=end.to_string();
 let mut updated=0usize;let mut errors=Vec::new();
 for (batch_index,batch) in ids.chunks(50).enumerate(){
  let response=match client.get("https://youtubeanalytics.googleapis.com/v2/reports")
   .header(AUTHORIZATION,auth(&bearer))
   .query(&[("ids","channel==MINE"),("startDate",start_text.as_str()),("endDate",end_text.as_str()),
    ("metrics","averageViewDuration,averageViewPercentage,estimatedMinutesWatched"),("dimensions","video"),
    ("filters",&format!("video=={}",batch.join(","))),("maxResults","50")]).send().await{
      Ok(response)=>response,
      Err(error)=>{errors.push(format!("Retention batch {} request failed: {error}",batch_index+1));continue;}
   };
  if !response.status().is_success(){
   let status=response.status();let body=response.text().await.unwrap_or_default();
   errors.push(format!("Retention batch {} returned HTTP {}: {}",batch_index+1,status,body.chars().take(350).collect::<String>()));
   continue;
  }
  let report:Value=match response.json().await{
   Ok(report)=>report,
   Err(error)=>{errors.push(format!("Retention batch {} returned invalid JSON: {error}",batch_index+1));continue;}
  };
  let headers=report["columnHeaders"].as_array().cloned().unwrap_or_default().into_iter().map(|v|v["name"].as_str().unwrap_or("").to_owned()).collect::<Vec<_>>();
  if !retention_columns_complete(&headers){
   errors.push(format!("Retention batch {} response omitted required analytics columns",batch_index+1));
   continue;
  }
  for row in report["rows"].as_array().into_iter().flatten(){
   let values=row.as_array().cloned().unwrap_or_default();
   let get=|key:&str|headers.iter().position(|h|h==key).and_then(|i|values.get(i));
   let Some(id)=get("video").and_then(Value::as_str) else{continue;};
   let number=|key:&str|get(key).and_then(|v|v.as_f64().or_else(||v.as_i64().map(|n|n as f64)));
   let (Some(duration),Some(percentage),Some(minutes))=(number("averageViewDuration"),number("averageViewPercentage"),number("estimatedMinutesWatched"))else{continue;};
   history.set_retention(id,Some(duration),Some(percentage),Some(minutes))?;updated+=1;
  }
 }
 Ok((updated,errors))
}
pub async fn sync_retention(config:&crate::config::EngineConfig,history:&crate::history::History)->Result<usize>{
 let (updated,errors)=sync_retention_detailed(config,history).await?;
 if !errors.is_empty(){anyhow::bail!("{} retention analytics batch(es) failed; {} records updated; first error: {}",errors.len(),updated,errors[0]);}
 Ok(updated)
}


fn ypp_report_dates(today:chrono::NaiveDate)->(chrono::NaiveDate,chrono::NaiveDate,chrono::NaiveDate){
 let end=today-chrono::Days::new(2);
 (end-chrono::Days::new(364),end-chrono::Days::new(89),end)
}

fn python_round_decimal(value:f64,places:u32)->f64{
 let factor=10_f64.powi(places as i32);let scaled=value*factor;let floor=scaled.floor();let fraction=scaled-floor;
 let rounded=if fraction<0.5{floor}else if fraction>0.5{floor+1.0}else if (floor as i64)%2==0{floor}else{floor+1.0};
 rounded/factor
}
pub async fn channel_metrics(config:&crate::config::EngineConfig)->Result<Value>{
 let updated_at=Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs,false);
 let bearer=match access_token(config).await{
  Ok(token)=>token,
  Err(_)=>return Ok(json!({
   "subscribers":null,"total_views":null,"video_count":null,
   "longform_watch_hours_365d":null,"shorts_views_90d":null,
   "updated_at":updated_at,
   "errors":["subscriber_count_unavailable","analytics_metrics_unavailable"]
  }))
 };
 let client=Client::new();
 let mut errors=Vec::<String>::new();

 // Python keeps subscriber lookup independent from the Analytics reports: a
 // missing channel-statistics scope must not suppress otherwise available YPP data.
 let channel=client.get(format!("{API}/channels")).header(AUTHORIZATION,auth(&bearer))
  .query(&[("part","statistics"),("mine","true")]).send().await;
 let (subscribers,total_views,video_count)=match channel{
  Ok(response) if response.status().is_success()=>{
   match response.json::<Value>().await{
    Ok(body)=>{
     let stats=body["items"].as_array().and_then(|items|items.first()).map(|v|&v["statistics"]);
     let number=|key:&str|stats.and_then(|v|v.get(key)).and_then(|v|{
      v.as_i64().or_else(||v.as_str().and_then(|s|s.parse::<i64>().ok()))
     });
     let subscribers=stats.map(|_|number("subscriberCount").unwrap_or(0));
     (subscribers,number("viewCount"),number("videoCount"))
    },
    Err(_)=>{errors.push("subscriber_count_unavailable".into());(None,None,None)}
   }
  },
  _=>{errors.push("subscriber_count_unavailable".into());(None,None,None)}
 };

 // YouTube Analytics reports are delayed by two days. The inclusive windows
 // are 365 and 90 days, matching analytics.sync_growth_metrics in Python.
 let (start_365,start_90,end)=ypp_report_dates(chrono::Local::now().date_naive());
 let start_365_text=start_365.to_string();
 let start_90_text=start_90.to_string();
 let end_text=end.to_string();

 let long_response=client.get("https://youtubeanalytics.googleapis.com/v2/reports")
  .header(AUTHORIZATION,auth(&bearer))
  .query(&[
   ("ids","channel==MINE"),("startDate",start_365_text.as_str()),("endDate",end_text.as_str()),
   ("metrics","estimatedMinutesWatched"),("dimensions","creatorContentType"),
   ("filters","creatorContentType==VIDEO"),("maxResults","10")
  ]).send().await;
 let longform=match long_response{
  Ok(response) if response.status().is_success()=>{
   match response.json::<Value>().await{
    Ok(body)=>body["rows"].as_array().and_then(|rows|rows.first())
     .and_then(|row|row.as_array().and_then(|values|values.last()))
     .and_then(|v|v.as_f64().or_else(||v.as_i64().map(|n|n as f64))
      .or_else(||v.as_str().and_then(|s|s.parse::<f64>().ok())))
     .map(|minutes|python_round_decimal(minutes/60.0,1)),
    Err(_)=>{errors.push("analytics_metrics_unavailable".into());None}
   }
  },
  _=>{errors.push("analytics_metrics_unavailable".into());None}
 };

 let shorts_response=client.get("https://youtubeanalytics.googleapis.com/v2/reports")
  .header(AUTHORIZATION,auth(&bearer))
  .query(&[
   ("ids","channel==MINE"),("startDate",start_90_text.as_str()),("endDate",end_text.as_str()),
   ("metrics","views"),("dimensions","creatorContentType"),
   ("filters","creatorContentType==SHORTS"),("maxResults","10")
  ]).send().await;
 let shorts=match shorts_response{
  Ok(response) if response.status().is_success()=>{
   match response.json::<Value>().await{
    Ok(body)=>body["rows"].as_array().and_then(|rows|rows.first())
     .and_then(|row|row.as_array().and_then(|values|values.last()))
     .and_then(|v|v.as_i64().or_else(||v.as_f64().map(|n|n as i64))
      .or_else(||v.as_str().and_then(|s|s.parse::<i64>().ok()))),
    Err(_)=>{if !errors.iter().any(|e|e=="analytics_metrics_unavailable"){errors.push("analytics_metrics_unavailable".into());}None}
   }
  },
  _=>{if !errors.iter().any(|e|e=="analytics_metrics_unavailable"){errors.push("analytics_metrics_unavailable".into());}None}
 };

 Ok(json!({
  "subscribers":subscribers,"total_views":total_views,"video_count":video_count,
  "longform_watch_hours_365d":longform,"shorts_views_90d":shorts,
  "updated_at":updated_at,"errors":errors
 }))
}

pub async fn revoke(config:&crate::config::EngineConfig)->Result<()>{
 let (_,path)=paths(config);if path.exists(){let t=load_token(config).await?;let _=Client::new().post("https://oauth2.googleapis.com/revoke").form(&[("token",t.refresh_token.unwrap_or(t.access_token))]).send().await;fs::remove_file(path).await?;}Ok(())
}

#[cfg(test)]
mod schedule_tests{
 use super::*;
 #[test]fn upload_localizations_exclude_default_language_and_empty_titles(){
  let script=json!({"localizations":[{"language":"en","title":"Default title","description":"Default description"},{"language":"fr","title":"French title"},{"language":"de","title":"Deutscher Titel","description":"German description"},{"language":"es","title":"","description":"Skip me"}]});
  let result=upload_localizations(Some(&script),"en");
  assert!(result.get("en").is_none());assert!(result.get("es").is_none());
  assert_eq!(result["fr"]["title"],"French title");assert_eq!(result["fr"]["description"],"");
  assert_eq!(result["de"]["title"],"Deutscher Titel");
 }
 #[test]fn loads_python_google_auth_token_json_and_rust_token_json(){
  let raw=br#"{"token":"python-access","refresh_token":"python-refresh","expiry":"2026-12-24T12:00:00Z","scopes":["scope.one","scope.two"],"token_type":"Bearer","client_id":"python-client","client_secret":"python-secret","token_uri":"https://oauth2.googleapis.com/token"}"#;
  let token=parse_saved_token(raw).unwrap();
  assert_eq!(token.access_token,"python-access");assert_eq!(token.refresh_token.as_deref(),Some("python-refresh"));
  assert_eq!(token.expires_at,chrono::DateTime::parse_from_rfc3339("2026-12-24T12:00:00Z").unwrap().timestamp());
  assert_eq!(token.scope,"scope.one scope.two");assert_eq!(token.client_id.as_deref(),Some("python-client"));assert_eq!(token.client_secret.as_deref(),Some("python-secret"));assert_eq!(token.token_uri.as_deref(),Some("https://oauth2.googleapis.com/token"));
  let rust_json=serde_json::to_vec(&token).unwrap();let round_trip=parse_saved_token(&rust_json).unwrap();
  assert_eq!(round_trip.access_token,"python-access");assert_eq!(round_trip.scope,"scope.one scope.two");
  let refresh_only=parse_saved_token(br#"{"refresh_token":"python-refresh","expiry":"2026-12-24T12:00:00Z"}"#).unwrap();
  assert!(refresh_only.access_token.is_empty());assert_eq!(refresh_only.refresh_token.as_deref(),Some("python-refresh"));
 }
 #[test]fn schedule_slots_are_future_rfc3339_and_skip_taken_slots(){
  let first=next_slot_in(chrono_tz::UTC,&[(23,59)],&[]).unwrap();
  let parsed=chrono::DateTime::parse_from_rfc3339(&first).unwrap();
  assert!(parsed.with_timezone(&Utc)>=Utc::now()+chrono::Duration::minutes(14));
  let second=next_slot_in(chrono_tz::UTC,&[(23,59)],&[first.clone()]).unwrap();
  assert_ne!(first,second);
 }
}

#[cfg(test)]
mod retention_report_tests {
 use super::*;
 #[test]
 fn retention_report_requires_all_metrics_and_video_dimension(){
  let complete=vec!["video","averageViewDuration","averageViewPercentage","estimatedMinutesWatched"].into_iter().map(str::to_owned).collect::<Vec<_>>();
  assert!(retention_columns_complete(&complete));
  assert!(!retention_columns_complete(&complete[..3]));
  let mut wrong=complete.clone();wrong[1]="views".into();
  assert!(!retention_columns_complete(&wrong));
 }
}

#[cfg(test)]
mod ypp_window_tests{
 use super::*;
 #[test]
 fn ypp_rounding_uses_python_ties_to_even(){assert_eq!(python_round_decimal(2.25,1),2.2);assert_eq!(python_round_decimal(2.75,1),2.8);}
 #[test]
 fn ypp_windows_match_python_inclusive_365_and_90_day_ranges(){
  let today=chrono::NaiveDate::from_ymd_opt(2026,12,23).unwrap();
  let (long_start,short_start,end)=ypp_report_dates(today);
  assert_eq!((end-long_start).num_days(),364);
  assert_eq!((end-short_start).num_days(),89);
  assert_eq!((today-end).num_days(),2);
 }
}
