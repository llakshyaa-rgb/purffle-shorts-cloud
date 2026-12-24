//! Speech synthesis adapters and dialogue assembly.
//! Supports OpenAI, ElevenLabs, local espeak-ng, and silent timing tracks.
//! Audio is written atomically; optional local ffmpeg concatenates speaker lines.
use anyhow::{Context, Result};
use futures::StreamExt;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{path::{Path, PathBuf}, process::Stdio, time::Duration, sync::{Arc, atomic::{AtomicUsize,Ordering}}};
use sha2::{Digest,Sha256};
use tokio::{fs, io::{AsyncBufReadExt, AsyncWriteExt, BufReader}, process::{Child, ChildStdin, ChildStdout, Command}, sync::Mutex};
use crate::{config::EngineConfig, story::ScriptDocument, timing::{estimate_timings, tokenize, Word}};

static VOICE_CACHE_WRITES:AtomicUsize=AtomicUsize::new(0);

const LOCAL_TTS_WORKER: &str = r#"import sys,json,os,contextlib,traceback
protocol_out=os.fdopen(os.dup(1),"w",buffering=1)
os.dup2(2,1)
models={}
def synth(req):
    engine=req["engine"]; text=req["text"]; voice=req.get("voice") or ""; lang=req.get("language","en").split("-")[0].lower()
    rate=req.get("rate","+8%"); out=req["output"]; cache=req["cache"]; model=req.get("model","")
    speed=max(0.25, min(4.0, 1.0+float(rate.strip().rstrip("%"))/100.0))
    if engine=="kokoro":
        import numpy as np, wave
        from kokoro import KPipeline
        codes={"en":"a","es":"e","fr":"f","hi":"h","it":"i","pt":"p","ja":"j","zh":"z"}
        defaults={"en":"am_michael","es":"em_alex","fr":"ff_siwis","hi":"hm_omega","it":"im_nicola","pt":"pm_alex","ja":"jm_kumo","zh":"zm_yunxi"}
        key="kokoro:"+lang
        pipe=models.get(key)
        if pipe is None:
            pipe=KPipeline(lang_code=codes.get(lang,"a")); models[key]=pipe
        voice=voice or defaults.get(lang,"af_heart")
        parts=[np.asarray(audio,dtype=np.float32) for _,_,audio in pipe(text,voice=voice,speed=speed)]
        if not parts: raise RuntimeError("Kokoro returned no audio")
        pcm=(np.clip(np.concatenate(parts),-1,1)*32767).astype("<i2")
        with wave.open(out,"wb") as f:
            f.setnchannels(1); f.setsampwidth(2); f.setframerate(24000); f.writeframes(pcm.tobytes())
    elif engine=="edge":
        import asyncio, subprocess
        import edge_tts
        async def generate():
            last=None
            for attempt in range(2):
                try:
                    communicate=edge_tts.Communicate(text,voice or "en-US-AndrewNeural",rate=rate,boundary="WordBoundary")
                    with open(out+".edge.mp3","wb") as audio_file:
                        async for chunk in communicate.stream():
                            if chunk["type"]=="audio":
                                audio_file.write(chunk["data"])
                    if not os.path.isfile(out+".edge.mp3") or os.path.getsize(out+".edge.mp3")==0:
                        raise RuntimeError("edge-tts returned no audio")
                    return
                except Exception as exc:
                    last=exc
                    try: os.remove(out+".edge.mp3")
                    except OSError: pass
                    if attempt==0: await asyncio.sleep(2)
            raise RuntimeError("edge-tts failed after two attempts: "+str(last))
        asyncio.run(generate())
        converted=subprocess.run(["ffmpeg","-y","-i",out+".edge.mp3","-acodec","pcm_s16le","-ar","24000",out],
                                 stdout=subprocess.DEVNULL,stderr=subprocess.PIPE,text=True)
        try: os.remove(out+".edge.mp3")
        except OSError: pass
        if converted.returncode!=0: raise RuntimeError("could not convert Edge audio to WAV: "+converted.stderr[-1200:])
    elif engine=="coqui":
        from TTS.api import TTS
        model=model or "tts_models/en/ljspeech/vits"
        key="coqui:"+model
        tts=models.get(key)
        if tts is None:
            tts=TTS(model_name=model); models[key]=tts
        kwargs={"text":text,"file_path":out}
        # Honour TTS_VOICE for multi-speaker Coqui models, but never pass a
        # speaker argument to single-speaker models (which reject that option).
        speakers=getattr(tts,"speakers",None) or []
        if voice and speakers:
            if voice not in speakers:
                raise RuntimeError("TTS_VOICE is not a speaker in the selected Coqui model; available speakers: "+", ".join(speakers[:30]))
            kwargs["speaker"]=voice
        # Resolve language codes case-insensitively against the model's actual list.
        languages=getattr(tts,"languages",None) or []
        matched=next((item for item in languages if str(item).lower().split("-")[0]==lang),None)
        if matched is not None:
            kwargs["language"]=matched
        elif getattr(tts,"is_multi_lingual",False):
            raise RuntimeError("language '"+lang+"' is not supported by the selected Coqui model; available languages: "+", ".join(map(str,languages[:30])))
        else:
            # Do not silently synthesize English when a monolingual English model
            # was selected for another requested language.
            import re
            model_language=re.match(r"tts_models/([a-z]{2,3})/",model)
            if model_language and model_language.group(1)!=lang:
                raise RuntimeError("selected Coqui model is monolingual ("+model_language.group(1)+") and cannot synthesize requested language '"+lang+"'; configure a matching TTS_MODEL")
        tts.tts_to_file(**kwargs)
    else: raise RuntimeError("unsupported local engine: "+engine)
for raw in sys.stdin:
    try:
        req=json.loads(raw)
        with contextlib.redirect_stdout(sys.stderr):
            synth(req)
        protocol_out.write(json.dumps({"ok":True})+"\n");protocol_out.flush()
    except BaseException as exc:
        protocol_out.write(json.dumps({"ok":False,"error":str(exc),"trace":traceback.format_exc()[-2000:]})+"\n");protocol_out.flush()
"#;


#[derive(Clone, Debug, Deserialize)]
pub struct SpeechRequest {
    pub text: String,
    #[serde(default)] pub language: String,
    #[serde(default)] pub voice: String,
    #[serde(default)] pub engine: String,
    #[serde(default)] pub filename: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct SpeechResult {
    pub audio_path: String,
    pub engine: String,
    pub voice: String,
    pub duration: f64,
    pub words: Vec<Word>,
    pub timing: String,
}


/// Retry transient HTTP failures while preserving provider-specific handling of permanent responses.
async fn send_retry(request: reqwest::RequestBuilder, label: &str) -> Result<reqwest::Response> {
    let mut last = None;
    for attempt in 0..3u32 {
        let builder = request.try_clone().context("could not replay HTTP request")?;
        match builder.send().await {
            Ok(response) if response.status().is_success() => return Ok(response),
            Ok(response) if response.status().as_u16() != 429 && !response.status().is_server_error() => return Ok(response),
            Ok(response) => last = Some(anyhow::anyhow!("{label} returned HTTP {}", response.status())),
            Err(error) => last = Some(anyhow::anyhow!("{label} request failed: {error}")),
        }
        if attempt < 2 { tokio::time::sleep(Duration::from_secs(1u64 << attempt)).await; }
    }
    Err(last.unwrap_or_else(|| anyhow::anyhow!("{label} failed after retries")))
}

struct LocalTtsWorker {
    child: Child,
    input: ChildStdin,
    output: tokio::io::Lines<BufReader<ChildStdout>>,
}

#[derive(Clone)]
pub struct SpeechEngine {
    config: EngineConfig,
    client: Client,
    // A single resident worker serializes local inference and keeps Kokoro/Coqui
    // model objects alive across synthesis calls and cloned engine handles.
    local_tts_worker: Arc<Mutex<Option<LocalTtsWorker>>>,
    #[cfg(feature="native-kokoro")]
    native_kokoro: Arc<tokio::sync::OnceCell<kokoro_en::KokoroTts>>,
}

fn kokoro_samples_to_wav(samples:&[f32],sample_rate:u32)->Result<Vec<u8>>{
 let data_len=samples.len().checked_mul(2).and_then(|v|u32::try_from(v).ok())
  .context("native Kokoro audio is too large for a WAV file")?;
 let mut wav=Vec::with_capacity(44+data_len as usize);
 wav.extend_from_slice(b"RIFF");wav.extend_from_slice(&(36u32+data_len).to_le_bytes());wav.extend_from_slice(b"WAVE");
 wav.extend_from_slice(b"fmt ");wav.extend_from_slice(&16u32.to_le_bytes());wav.extend_from_slice(&1u16.to_le_bytes());
 wav.extend_from_slice(&1u16.to_le_bytes());wav.extend_from_slice(&sample_rate.to_le_bytes());
 wav.extend_from_slice(&(sample_rate*2).to_le_bytes());wav.extend_from_slice(&2u16.to_le_bytes());wav.extend_from_slice(&16u16.to_le_bytes());
 wav.extend_from_slice(b"data");wav.extend_from_slice(&data_len.to_le_bytes());
 for sample in samples{
  let sample=if sample.is_finite(){sample.clamp(-1.0,1.0)}else{0.0};
  wav.extend_from_slice(&((sample*32767.0).round() as i16).to_le_bytes());
 }
 Ok(wav)
}

async fn detect_silences(path:&Path,_duration:f64)->Vec<(f64,f64)>{
 crate::process::silences(path,-38.0,0.12).await.unwrap_or_default()
}
fn default_edge_voice(language:&str)->&'static str{
 match language.split('-').next().unwrap_or("en"){
  "en"=>"en-US-AndrewMultilingualNeural","es"=>"es-MX-JorgeNeural","fr"=>"fr-FR-HenriNeural","de"=>"de-DE-ConradNeural",
  "it"=>"it-IT-DiegoNeural","pt"=>"pt-BR-AntonioNeural","hi"=>"hi-IN-MadhurNeural","ta"=>"ta-IN-ValluvarNeural",
  "te"=>"te-IN-MohanNeural","bn"=>"bn-IN-BashkarNeural","mr"=>"mr-IN-ManoharNeural","ur"=>"ur-PK-AsadNeural",
  "ar"=>"ar-SA-HamedNeural","ru"=>"ru-RU-DmitryNeural","ja"=>"ja-JP-KeitaNeural","ko"=>"ko-KR-InJoonNeural",
  "zh"=>"zh-CN-YunxiNeural","id"=>"id-ID-ArdiNeural","tr"=>"tr-TR-AhmetNeural","nl"=>"nl-NL-MaartenNeural",
  "pl"=>"pl-PL-MarekNeural","vi"=>"vi-VN-NamMinhNeural","th"=>"th-TH-NiwatNeural","fil"=>"fil-PH-AngeloNeural",
  "uk"=>"uk-UA-OstapNeural","sv"=>"sv-SE-MattiasNeural",_=>"en-US-AndrewMultilingualNeural"
 }
}
fn default_kokoro_voice(language:&str)->&'static str{
 match language.split('-').next().unwrap_or("en"){
  "en"=>"am_michael","es"=>"em_alex","fr"=>"ff_siwis","hi"=>"hm_omega","it"=>"im_nicola",
  "pt"=>"pm_alex","ja"=>"jm_kumo","zh"=>"zm_yunxi",_=>"af_heart"
 }
}
fn default_voice(engine:&str,language:&str)->&'static str{
 match engine{
  "edge"=>default_edge_voice(language),"openai"=>"onyx","elevenlabs"=>"pNInz6obpgDQGcFmaJgB",
  "kokoro"=>default_kokoro_voice(language),"system"=>"system","silent"=>"silent",_=>""
 }
}
fn pick_voice(configured:&str,default:&str)->String{
 let voices:Vec<&str>=configured.split(',').map(str::trim).filter(|v|!v.is_empty()).collect();
 if voices.is_empty(){return default.to_owned();}
 let index=std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)
  .map(|d|(d.subsec_nanos() as usize)%voices.len()).unwrap_or(0);
 voices[index].to_owned()
}
fn default_second_edge_voice(language:&str)->&'static str{
 match language.split('-').next().unwrap_or("en"){
  "en"=>"en-US-AvaMultilingualNeural","es"=>"es-MX-DaliaNeural","fr"=>"fr-FR-DeniseNeural","de"=>"de-DE-KatjaNeural",
  "it"=>"it-IT-ElsaNeural","pt"=>"pt-BR-FranciscaNeural","hi"=>"hi-IN-SwaraNeural","ta"=>"ta-IN-PallaviNeural",
  "te"=>"te-IN-ShrutiNeural","bn"=>"bn-IN-TanishaaNeural","mr"=>"mr-IN-AarohiNeural","ur"=>"ur-PK-UzmaNeural",
  "ar"=>"ar-SA-ZariyahNeural","ru"=>"ru-RU-SvetlanaNeural","ja"=>"ja-JP-NanamiNeural","ko"=>"ko-KR-SunHiNeural",
  "zh"=>"zh-CN-XiaoxiaoNeural","id"=>"id-ID-GadisNeural","tr"=>"tr-TR-EmelNeural","nl"=>"nl-NL-ColetteNeural",
  "pl"=>"pl-PL-ZofiaNeural","vi"=>"vi-VN-HoaiMyNeural","th"=>"th-TH-PremwadeeNeural","fil"=>"fil-PH-BlessicaNeural",
  "uk"=>"uk-UA-PolinaNeural","sv"=>"sv-SE-SofieNeural",_=>"en-US-AvaMultilingualNeural"
 }
}

fn xml_escape(input:&str)->String{
 input.replace('&',"&amp;").replace('<',"&lt;").replace('>',"&gt;").replace('"',"&quot;").replace('\'',"&apos;")
}
fn edge_timestamp()->String{
 chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis,true)
}
fn edge_sec_ms_gec()->String{
 const TOKEN:&str="6A5AA1D4EAFF4E9FB37E23D68491D6F4";
 let unix=chrono::Utc::now().timestamp().max(0) as i128;
 let ticks=((unix+11_644_473_600)/300*300)*10_000_000;
 hex::encode_upper(Sha256::digest(format!("{ticks}{TOKEN}").as_bytes()))
}
fn edge_words_from_metadata(body:&[u8])->Vec<Word>{
 let mut words=Vec::new();
 let Ok(value)=serde_json::from_slice::<serde_json::Value>(body) else{return words;};
 if let Some(items)=value.get("Metadata").and_then(serde_json::Value::as_array){
  for item in items{
   if item.get("Type").and_then(serde_json::Value::as_str)!=Some("WordBoundary"){continue;}
   let data=&item["Data"];
   let offset=data["Offset"].as_f64().unwrap_or(0.0)/10_000_000.0;
   let duration=data["Duration"].as_f64().unwrap_or(0.0)/10_000_000.0;
   let value=data["text"]["Text"].as_str().or_else(||data["Text"].as_str()).unwrap_or("").trim();
   if !value.is_empty()&&duration>0.0{words.push(Word::new(value,offset,offset+duration));}
  }
 }
 words
}
async fn edge_synthesize(text:&str,language:&str,voice:&str,rate:&str)->Result<(Vec<u8>,Vec<Word>)>{
 use futures::{SinkExt,StreamExt};
 use tokio_tungstenite::tungstenite::{client::IntoClientRequest,Message};
 static EDGE_REQUESTS:AtomicUsize=AtomicUsize::new(0);
 let stamp=chrono::Utc::now().timestamp_nanos_opt().unwrap_or_default().unsigned_abs() as u128;
 let connection=format!("{:032x}",stamp ^ ((std::process::id() as u128)<<64) ^ EDGE_REQUESTS.fetch_add(1,Ordering::Relaxed) as u128);
 let mut url=reqwest::Url::parse("wss://speech.platform.bing.com/consumer/speech/synthesize/readaloud/edge/v1")?;
 {
  let mut q=url.query_pairs_mut();
  q.append_pair("TrustedClientToken","6A5AA1D4EAFF4E9FB37E23D68491D6F4");
  q.append_pair("ConnectionId",&connection);
  q.append_pair("Sec-MS-GEC",&edge_sec_ms_gec());
  q.append_pair("Sec-MS-GEC-Version","1-130.0.2849.68");
  q.append_pair("isTrustedClient","true");
 }
 let mut request=url.as_str().into_client_request()?;
 request.headers_mut().insert("Origin","chrome-extension://jdiccldimpdaibmpdkjnbmckianbfold".parse()?);
 request.headers_mut().insert("User-Agent","Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 Chrome/130.0.0.0 Safari/537.36".parse()?);
 request.headers_mut().insert("Cache-Control","no-cache".parse()?);
 let (mut socket,_)=tokio::time::timeout(Duration::from_secs(15),tokio_tungstenite::connect_async(request)).await
  .context("Edge speech websocket connection timed out")?
  .context("could not connect to the Edge speech websocket")?;
 let config=r#"{"context":{"synthesis":{"audio":{"metadataoptions":{"sentenceBoundaryEnabled":false,"wordBoundaryEnabled":true},"outputFormat":"audio-24khz-48kbitrate-mono-mp3"}}}}"#;
 let config_message=format!("X-Timestamp:{}\r\nContent-Type:application/json; charset=utf-8\r\nPath:speech.config\r\n\r\n{config}",edge_timestamp());
 socket.send(Message::Text(config_message.into())).await?;
 let locale=if voice.len()>5&&voice.as_bytes().get(2)==Some(&b'-'){voice.split('-').take(2).collect::<Vec<_>>().join("-")}else{language.to_owned()};
 let request_id=format!("{:032x}",stamp.rotate_left(17)^EDGE_REQUESTS.fetch_add(1,Ordering::Relaxed) as u128);
 let ssml=format!("<speak version='1.0' xmlns='http://www.w3.org/2001/10/synthesis' xml:lang='{}'><voice name='{}'><prosody rate='{}'>{}</prosody></voice></speak>",
  xml_escape(&locale),xml_escape(voice),xml_escape(rate),xml_escape(text));
 let ssml_message=format!("X-RequestId:{request_id}\r\nContent-Type:application/ssml+xml\r\nX-Timestamp:{}Z\r\nPath:ssml\r\n\r\n{ssml}",edge_timestamp().trim_end_matches('Z'));
 socket.send(Message::Text(ssml_message.into())).await?;
 let mut audio=Vec::<u8>::new();
 let mut words=Vec::<Word>::new();
 let receive=async{
  loop{
   let message=socket.next().await.context("Edge speech websocket closed before turn.end")??;
   match message{
    Message::Binary(frame)=>{
     if frame.len()<2{continue;}
     let header_len=u16::from_be_bytes([frame[0],frame[1]]) as usize;
     if frame.len()<2+header_len{continue;}
     let header=String::from_utf8_lossy(&frame[2..2+header_len]);
     let body=&frame[2+header_len..];
     if header.to_ascii_lowercase().contains("path:audio.metadata"){
      words.extend(edge_words_from_metadata(body));
     }else if header.to_ascii_lowercase().contains("path:audio"){
      audio.extend_from_slice(body);
     }
    }
    Message::Text(message)=>{
     let text=message.as_str();
     if text.contains("Path:turn.end")||text.contains("Path:turn.end\r\n"){break;}
     if text.contains("Path:response")&&text.contains("403"){anyhow::bail!("Edge speech service rejected the request (HTTP 403)");}
    }
    Message::Close(frame)=>anyhow::bail!("Edge speech websocket closed: {}",frame.map(|v|v.reason.to_string()).unwrap_or_else(||"no close reason".into())),
    _=>{}
   }
  }
  anyhow::ensure!(!audio.is_empty(),"Edge speech completed without audio data");
  Ok::<(),anyhow::Error>(())
 };
 tokio::time::timeout(Duration::from_secs(55),receive).await
  .context("Edge speech synthesis timed out after 55 seconds")??;
 Ok((audio,words))
}

impl SpeechEngine {
    pub fn new(config: EngineConfig) -> Result<Self> {
        let client = Client::builder().connect_timeout(Duration::from_secs(12))
            .timeout(config.http_timeout()).pool_max_idle_per_host(8).build()?;
        Ok(Self { config, client, local_tts_worker: Arc::new(Mutex::new(None)),
            #[cfg(feature="native-kokoro")]
            native_kokoro: Arc::new(tokio::sync::OnceCell::new()) })
    }

    pub async fn synthesize(&self, req: SpeechRequest, out_dir: &Path) -> Result<SpeechResult> {
        anyhow::ensure!(!req.text.trim().is_empty(), "speech text cannot be empty");
        fs::create_dir_all(out_dir).await?;
        let engine = if req.engine.trim().is_empty() { self.config.string("TTS_ENGINE").unwrap_or("edge").to_owned() } else { req.engine };
        let language = if req.language.trim().is_empty() { self.config.string("LANGUAGE").unwrap_or("en").to_owned() } else { req.language };
        let configured_voice=if req.voice.trim().is_empty(){self.config.string("TTS_VOICE").unwrap_or("")}else{req.voice.as_str()};
        let voice=pick_voice(configured_voice,default_voice(&engine,&language));
        // Python reports the selected Coqui model as its voice identifier.
        let reported_voice=if engine=="coqui"{self.config.string("TTS_MODEL").filter(|v|!v.trim().is_empty()).unwrap_or("tts_models/en/ljspeech/vits").to_owned()}else{voice.clone()};
        let stem = if req.filename.trim().is_empty() { format!("speech-{}", chrono::Utc::now().timestamp_millis()) } else { safe_stem(&req.filename) };
        let path = out_dir.join(format!("{stem}.mp3"));
        let cache_enabled=self.config.boolean("VOICE_CACHE") && ["edge","openai","elevenlabs","kokoro","coqui"].contains(&engine.as_str()) && !configured_voice.contains(',');
        let cache_instructions=if engine=="openai"{self.config.string("TTS_INSTRUCTIONS").unwrap_or("")}else{""};
        let cache_model=if engine=="kokoro"{
            let model=self.config.string("KOKORO_MODEL_PATH").filter(|v|!v.trim().is_empty()).map(PathBuf::from)
                .unwrap_or_else(||self.config.cache_dir.join("models/kokoro/model_quantized.onnx"));
            let voices=self.config.string("KOKORO_VOICES_DIR").filter(|v|!v.trim().is_empty()).map(PathBuf::from)
                .unwrap_or_else(||self.config.cache_dir.join("models/kokoro/voices"));
            format!("{}|{}",model.display(),voices.display())
        }else{self.config.string("TTS_MODEL").unwrap_or("").to_owned()};
        let cache_key=voice_cache_key(&req.text,&engine,&language,configured_voice,
            &cache_model,
            self.config.string("TTS_RATE").unwrap_or(""),
            cache_instructions,
            self.config.string("ALIGN").unwrap_or("auto"));
        let cache_dir=self.config.cache_dir.join("voice_cache");
        let cache_path=cache_dir.join(format!("{cache_key}.mp3"));
        let cache_words=cache_path.with_extension("words.json");
        let cache_timing=cache_path.with_extension("timing");
        let cache_access=cache_path.with_extension("access");
        let output_words=path.with_extension("words.json");
        let output_timing=path.with_extension("timing");
        if cache_enabled && fs::metadata(&cache_path).await.is_ok_and(|meta|meta.len()>0) {
            fs::copy(&cache_path,&path).await.context("could not restore cached narration")?;
            if let Ok(file)=fs::OpenOptions::new().write(true).open(&cache_path).await{if let Ok(meta)=file.metadata().await{let _=file.set_len(meta.len()).await;}}
            let duration=probe_duration(&path).await.unwrap_or_else(|_|estimate_duration(&req.text));
            let tokens=tokenize(&req.text,&language);
            let aligned=fs::read(&cache_words).await.ok().and_then(|raw|serde_json::from_slice::<Vec<Word>>(&raw).ok()).filter(|v|!v.is_empty());
            let words=aligned.map(|timed|crate::timing::transfer_timings(&tokens,&timed,duration))
                .unwrap_or_else(||estimate_timings(&tokens,duration,0.02,0.04));
            let timing=fs::read_to_string(&cache_timing).await.unwrap_or_else(|_|"estimated".into());
            let _=fs::write(&cache_access,chrono::Utc::now().timestamp().to_string()).await;
            let _=fs::write(&output_words,serde_json::to_vec(&words).unwrap_or_default()).await;
            let _=fs::write(&output_timing,timing.as_bytes()).await;
            return Ok(SpeechResult{audio_path:path.display().to_string(),engine,voice:reported_voice,duration,words,timing});
        }
        let aligned_words = match engine.as_str() {
            "openai" => { self.openai(&req.text, &voice, &path).await?; None },
            "elevenlabs" => self.elevenlabs(&req.text,&language,&voice,&path).await?,
            "system" => { self.system_tts(&req.text, &path).await?; None },
            "silent" => { self.silence(&req.text,&language,&path).await?; None },
            "edge" => { self.python_tts("edge",&req.text,&language,&voice,&path).await?; None },
            "kokoro" | "coqui" => { self.local_model_tts(&engine,&req.text,&language,&voice,&path).await?; None },
            other => anyhow::bail!("unsupported TTS_ENGINE '{other}'"),
        };
        if cache_enabled {
            fs::create_dir_all(&cache_dir).await?;
            let tmp=cache_path.with_extension("mp3.tmp");
            fs::copy(&path,&tmp).await?;
            fs::rename(&tmp,&cache_path).await?;
        }
        let duration = probe_duration(&path).await.unwrap_or_else(|_| estimate_duration(&req.text));
        let tokens = tokenize(&req.text, &language);
        // Prefer provider-native alignment, then an optional locally installed Whisper
        // aligner. It only uses a model file already present on disk; it never downloads
        // model weights or blocks synthesis when the optional dependency is absent.
        let provider_words = aligned_words.filter(|v|!v.is_empty());
        let local_words = if provider_words.is_none() && engine != "silent" {
            align_audio_words(&path, &language, &req.text, &self.config).await
        } else { None };
        let (words,timing)=if let Some(native)=provider_words{
            (crate::timing::transfer_timings(&tokens,&native,duration),"native".to_owned())
        }else if let Some(aligned)=local_words{
            (crate::timing::transfer_timings(&tokens,&aligned,duration),"aligned".to_owned())
        }else if engine=="silent"{
            (estimate_timings(&tokens,duration,0.02,0.04),"estimated".to_owned())
        }else{
            let silences=detect_silences(&path,duration).await;
            let (anchored,pinned)=crate::timing::anchored_timings(&tokens,duration,&silences);
            if pinned>0{(anchored,"anchored".to_owned())}
            else{(estimate_timings(&tokens,duration,0.02,0.04),"estimated".to_owned())}
        };
        if self.config.boolean("VOICE_CACHE") {
            if let Ok(encoded)=serde_json::to_vec(&words) {
                let tmp=output_words.with_extension("words.json.tmp");
                if fs::write(&tmp,encoded).await.is_ok(){let _=fs::rename(&tmp,&output_words).await;}
                let _=fs::write(&output_timing,&timing).await;
                if cache_enabled {
                    let cache_tmp=cache_words.with_extension("words.json.tmp");
                    if fs::write(&cache_tmp,serde_json::to_vec(&words).unwrap_or_default()).await.is_ok(){let _=fs::rename(&cache_tmp,&cache_words).await;}
                    let _=fs::write(&cache_timing,timing.as_bytes()).await;
                    let _=fs::write(&cache_access,chrono::Utc::now().timestamp().to_string()).await;
                }
            }
            if cache_enabled {
                let writes=VOICE_CACHE_WRITES.fetch_add(1,Ordering::Relaxed)+1;
                if writes%24==0{let max_mb=self.config.number("VOICE_CACHE_LIMIT_MB").unwrap_or(400.0).max(1.0) as u64;let _=prune_voice_cache(&cache_dir,max_mb).await;}
            }
        }
        Ok(SpeechResult { audio_path:path.display().to_string(), engine, voice:reported_voice, duration, words, timing })
    }


    /// Match the Python production voice fallback chain without masking cancellation.
    pub async fn synthesize_with_fallback(&self,req:SpeechRequest,out_dir:&Path,alternate_voice:Option<&str>)->Result<SpeechResult>{
        let primary=if req.engine.trim().is_empty(){self.config.string("TTS_ENGINE").unwrap_or("edge").to_owned()}else{req.engine.clone()};
        let mut attempts=vec![req.clone()];
        if primary=="edge"{
            let alternate=alternate_voice.filter(|v|!v.trim().is_empty()).unwrap_or_else(||default_second_edge_voice(&req.language));
            if alternate!=req.voice.as_str(){
                let mut alternate_request=req.clone();alternate_request.engine="edge".into();alternate_request.voice=alternate.to_owned();attempts.push(alternate_request);
            }
        }else{
            let mut edge=req.clone();edge.engine="edge".into();edge.voice.clear();attempts.push(edge);
        }
        if self.config.boolean("OFFLINE"){
            let mut system=req.clone();system.engine="system".into();system.voice.clear();attempts.push(system);
            let mut silent=req.clone();silent.engine="silent".into();silent.voice.clear();attempts.push(silent);
        }
        let mut last_error=None;
        for (index,attempt) in attempts.into_iter().enumerate(){
            match self.synthesize(attempt.clone(),out_dir).await{
                Ok(result)=>return Ok(result),
                Err(error)=>{
                    tracing::warn!("Voice engine '{}' attempt {} failed: {error:#}",attempt.engine,index+1);
                    last_error=Some(error);
                }
            }
        }
        Err(last_error.unwrap_or_else(||anyhow::anyhow!("No speech engine was available")))
    }


    #[cfg(feature="native-kokoro")]
    async fn native_kokoro_tts(&self,text:&str,language:&str,voice:&str,path:&Path)->Result<()>{
        let model=self.config.string("KOKORO_MODEL_PATH").filter(|v|!v.trim().is_empty())
            .map(PathBuf::from).unwrap_or_else(||self.config.cache_dir.join("models/kokoro/model_quantized.onnx"));
        let voices=self.config.string("KOKORO_VOICES_DIR").filter(|v|!v.trim().is_empty())
            .map(PathBuf::from).unwrap_or_else(||self.config.cache_dir.join("models/kokoro/voices"));
        anyhow::ensure!(model.is_file(),"native Kokoro model file is missing: {}",model.display());
        anyhow::ensure!(voices.exists(),"native Kokoro voice directory is missing: {}",voices.display());
        let model_for_load=model.clone();let voices_for_load=voices.clone();
        let engine=self.native_kokoro.get_or_try_init(||async move{
            kokoro_en::KokoroTts::new(model_for_load,voices_for_load).await.map_err(anyhow::Error::from)
        }).await.context("could not initialize native Kokoro ONNX model")?;
        let rate=self.config.string("TTS_RATE").unwrap_or("+8%");
        let percent=rate.trim().trim_end_matches('%').parse::<f32>().unwrap_or(8.0);
        let speed=(1.0+percent/100.0).clamp(0.25,4.0);
        let voice=if voice.trim().is_empty(){default_kokoro_voice(language)}else{voice};
        let (samples,_elapsed)=engine.synth(text,kokoro_en::Voice::new(voice).with_speed(speed)).await
            .context("native Kokoro synthesis failed")?;
        anyhow::ensure!(!samples.is_empty(),"native Kokoro returned no audio samples");
        let wav=kokoro_samples_to_wav(&samples,24_000)?;
        let wav_path=path.with_extension("native-kokoro.wav");
        fs::write(&wav_path,wav).await.context("could not write native Kokoro WAV")?;
        let encoded=Command::new(crate::process::ffmpeg_bin()?)
            .kill_on_drop(true).args(["-y","-i"]).arg(&wav_path)
            .args(["-codec:a","libmp3lame","-q:a","3"]).arg(path)
            .output().await.context("FFmpeg is required to encode native Kokoro speech")?;
        let _=fs::remove_file(wav_path).await;
        anyhow::ensure!(encoded.status.success(),"native Kokoro audio could not be encoded to MP3: {}",
            String::from_utf8_lossy(&encoded.stderr));
        Ok(())
    }

    /// Prefer a configured local HTTP inference server, then use native Kokoro ONNX
    /// when its model/voice packs are present. Keep the resident Python worker only as
    /// a compatibility fallback for missing native assets and Coqui.
    async fn local_model_tts(&self, engine:&str, text:&str, language:&str, voice:&str, path:&Path)->Result<()> {
        let key=if engine=="kokoro"{"KOKORO_TTS_URL"}else{"COQUI_TTS_URL"};
        if let Some(endpoint)=self.config.string(key).filter(|v|!v.trim().is_empty()) {
            let rate=self.config.string("TTS_RATE").unwrap_or("+8%");
            let percent=rate.trim().trim_end_matches('%').parse::<f32>().unwrap_or(8.0);
            let speed=(1.0+percent/100.0).clamp(0.25,4.0);
            let request=if engine=="kokoro" {
                json!({"model":"kokoro","input":text,"voice":if voice.is_empty(){default_kokoro_voice(language)}else{voice},
                    "response_format":"wav","speed":speed})
            } else {
                json!({"text":text,"language":language.split('-').next().unwrap_or("en"),
                    "model":self.config.string("TTS_MODEL").unwrap_or("tts_models/en/ljspeech/vits")})
            };
            let response=self.client.post(endpoint).json(&request).send().await
                .with_context(||format!("{engine} local inference endpoint request failed"))?;
            let status=response.status();
            if !status.is_success() {
                let body=response.text().await.unwrap_or_default();
                anyhow::bail!("{engine} local inference endpoint returned {status}: {}",body.chars().take(500).collect::<String>());
            }
            let bytes=response.bytes().await.context("could not read local TTS audio response")?;
            anyhow::ensure!(!bytes.is_empty(),"{engine} local inference endpoint returned empty audio");
            let wav=path.with_extension("local.wav");
            fs::write(&wav,&bytes).await.context("could not save local TTS response")?;
            let encoded=Command::new(crate::process::ffmpeg_bin().unwrap_or_else(|_|PathBuf::from("ffmpeg")))
                .kill_on_drop(true).args(["-y","-i"]).arg(&wav)
                .args(["-codec:a","libmp3lame","-q:a","3"]).arg(path)
                .stdout(Stdio::null()).stderr(Stdio::piped()).status().await
                .context("ffmpeg is required to encode local model speech")?;
            let _=fs::remove_file(&wav).await;
            anyhow::ensure!(encoded.success(),"{engine} local response could not be encoded to MP3");
            return Ok(());
        }
        #[cfg(feature="native-kokoro")]
        if engine=="kokoro"{
            let model=self.config.string("KOKORO_MODEL_PATH").filter(|v|!v.trim().is_empty())
                .map(PathBuf::from).unwrap_or_else(||self.config.cache_dir.join("models/kokoro/model_quantized.onnx"));
            let voices=self.config.string("KOKORO_VOICES_DIR").filter(|v|!v.trim().is_empty())
                .map(PathBuf::from).unwrap_or_else(||self.config.cache_dir.join("models/kokoro/voices"));
            if model.is_file()&&voices.exists(){return self.native_kokoro_tts(text,language,voice,path).await;}
        }
        self.python_tts(engine,text,language,voice,path).await
    }

    async fn python_tts(&self, engine:&str, text:&str, language:&str, voice:&str, path:&Path)->Result<()> {
        let wav=path.with_extension("wav");
        let model=self.config.string("TTS_MODEL").unwrap_or("");
        let rate=self.config.string("TTS_RATE").unwrap_or("+8%");
        let model_cache=self.config.cache_dir.join("models");
        fs::create_dir_all(&model_cache).await?;
        let request=json!({"engine":engine,"text":text,"voice":voice,"language":language,
            "rate":rate,"model":model,"output":wav.display().to_string(),"cache":model_cache.display().to_string()});
        let encoded=serde_json::to_string(&request)?;
        let mut worker=self.local_tts_worker.lock().await;
        let mut last_error=String::new();
        for attempt in 0..2 {
            let needs_spawn=match worker.as_mut(){
                None=>true,
                Some(existing)=>match existing.child.try_wait(){
                    Ok(Some(status))=>{last_error=format!("local TTS worker exited ({status})");true},
                    Ok(None)=>false,
                    Err(error)=>{last_error=format!("could not inspect local TTS worker: {error}");true}
                }
            };
            if needs_spawn {
                *worker=None;
                let script=LOCAL_TTS_WORKER;
                let mut spawned=None;
                for executable in ["python3","python"] {
                    match Command::new(executable).arg("-u").arg("-c").arg(script)
                        .env("HF_HOME",model_cache.join("huggingface"))
                        .env("TORCH_HOME",model_cache.join("torch"))
                        .env("TTS_HOME",model_cache.join("coqui"))
                        .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null())
                        .kill_on_drop(true).spawn() {
                        Ok(mut child)=>{
                            let input=child.stdin.take().context("local TTS worker stdin unavailable")?;
                            let output=child.stdout.take().context("local TTS worker stdout unavailable")?;
                            spawned=Some(LocalTtsWorker{child,input,output:BufReader::new(output).lines()});
                            break;
                        },
                        Err(error)=>last_error=format!("{executable}: {error}")
                    }
                }
                *worker=spawned;
            }
            let Some(active)=worker.as_mut() else{break;};
            let operation=async {
                active.input.write_all(encoded.as_bytes()).await?;
                active.input.write_all(b"\n").await?;
                active.input.flush().await?;
                let line=tokio::time::timeout(Duration::from_secs(600),active.output.next_line())
                    .await.context("local TTS worker timed out after 10 minutes")??
                    .context("local TTS worker closed its response stream")?;
                let response:serde_json::Value=serde_json::from_str(&line).context("local TTS worker returned invalid JSON")?;
                anyhow::ensure!(response["ok"].as_bool()==Some(true),"{}",response["error"].as_str().unwrap_or("local TTS synthesis failed"));
                Ok::<(),anyhow::Error>(())
            }.await;
            match operation {
                Ok(())=>{last_error.clear();break;},
                Err(error)=>{
                    last_error=format!("{error:#}");
                    if let Some(active)=worker.as_mut(){let _=active.child.kill().await;}
                    *worker=None;
                    if attempt==1{return Err(anyhow::anyhow!("persistent {engine} worker failed: {last_error}"));}
                }
            }
        }
        let worker_succeeded=last_error.is_empty();
        drop(worker);
        anyhow::ensure!(worker_succeeded && fs::metadata(&wav).await.is_ok_and(|m|m.len()>0),
            "Could not synthesize with persistent {engine} worker. Install its Python package/model runtime. Details: {last_error}");
        let status=Command::new(crate::process::ffmpeg_bin().unwrap_or_else(|_|PathBuf::from("ffmpeg"))).kill_on_drop(true).args(["-y","-i"]).arg(&wav).args(["-codec:a","libmp3lame","-q:a","3"]).arg(path)
            .stdout(Stdio::null()).stderr(Stdio::piped()).status().await.context("ffmpeg is required to encode local model speech")?;
        let _=fs::remove_file(wav).await;
        anyhow::ensure!(status.success(),"{engine} audio could not be encoded to MP3");
        Ok(())
    }

    async fn edge_tts(&self,text:&str,language:&str,voice:&str,path:&Path)->Result<Option<Vec<Word>>>{
        let voice=if voice.is_empty(){default_edge_voice(language)}else{voice};
        let rate=self.config.string("TTS_RATE").unwrap_or("+8%");
        let mut last_error=None;
        let mut result=None;
        for attempt in 0..2{
            match edge_synthesize(text,language,voice,rate).await{
                Ok(value) if !value.0.is_empty()=>{result=Some(value);break;},
                Ok(_)=>last_error=Some(anyhow::anyhow!("Edge speech service returned no audio")),
                Err(error)=>last_error=Some(error),
            }
            if attempt==0{tokio::time::sleep(Duration::from_secs(2)).await;}
        }
        let (audio,words)=result.ok_or_else(||last_error.unwrap_or_else(||anyhow::anyhow!("Edge speech synthesis failed")))?;
        let tmp=path.with_extension("mp3.tmp");
        fs::write(&tmp,&audio).await?;
        fs::rename(&tmp,path).await?;
        Ok((!words.is_empty()).then_some(words))
    }

    async fn openai(&self, text: &str, voice: &str, path: &Path) -> Result<()> {
        let key = std::env::var("OPENAI_API_KEY").ok().or_else(||self.config.string("OPENAI_API_KEY").map(str::to_owned))
            .context("OPENAI_API_KEY is required for OpenAI TTS")?;
        let model = self.config.string("TTS_MODEL").filter(|v|!v.is_empty()).unwrap_or("gpt-4o-mini-tts");
        let voice = if voice.is_empty() {"onyx"} else {voice};
        let mut body = json!({"model":model,"voice":voice,"input":text,"response_format":"mp3"});
        if model.starts_with("gpt-4o") {
            body["instructions"] = json!(self.config.string("TTS_INSTRUCTIONS").unwrap_or("Energetic, curious storyteller voice for a YouTube Short. Natural pacing."));
        } else {
            let rate = self.config.string("TTS_RATE").unwrap_or("+8%").trim_end_matches('%').parse::<f64>().unwrap_or(8.0);
            body["speed"] = json!((1.0 + rate / 100.0).clamp(0.25, 4.0));
        }
        let request = self.client.post("https://api.openai.com/v1/audio/speech")
            .timeout(Duration::from_secs(180)).bearer_auth(key).json(&body);
        let response = send_retry(request, "OpenAI TTS").await?;
        save_response(response, path).await
    }

    async fn elevenlabs(&self,text:&str,language:&str,voice:&str,path:&Path)->Result<Option<Vec<Word>>>{
        let key=std::env::var("ELEVENLABS_API_KEY").or_else(|_|std::env::var("XI_API_KEY"))
            .context("ELEVENLABS_API_KEY or XI_API_KEY is required")?;
        let voice=if voice.is_empty(){"21m00Tcm4TlvDq8ikWAM"}else{voice};
        let model=self.config.string("TTS_MODEL").filter(|v|!v.is_empty()).unwrap_or("eleven_multilingual_v2");
        let body=json!({"text":text,"model_id":model,"voice_settings":{"stability":0.45,"similarity_boost":0.8,"style":0.3}});
        let url=format!("https://api.elevenlabs.io/v1/text-to-speech/{voice}/with-timestamps?output_format=mp3_44100_128");
        let request=self.client.post(url).timeout(Duration::from_secs(180)).header("xi-api-key",&key).json(&body);
        let response=send_retry(request,"ElevenLabs timestamp TTS").await?;
        let status=response.status();
        if status.is_success(){
            let value:serde_json::Value=response.json().await.context("ElevenLabs timestamp response was invalid JSON")?;
            let encoded=value.get("audio_base64").and_then(serde_json::Value::as_str).context("ElevenLabs timestamp response omitted audio_base64")?;
            use base64::Engine as _;
            let bytes=base64::engine::general_purpose::STANDARD.decode(encoded).context("ElevenLabs audio_base64 was invalid")?;
            anyhow::ensure!(!bytes.is_empty(),"ElevenLabs returned empty audio");
            fs::write(path,bytes).await?;
            let alignment=value.get("alignment").or_else(||value.get("normalized_alignment"));
            let words=alignment.and_then(|v|{
                let chars=v.get("characters")?.as_array()?;
                let starts=v.get("character_start_times_seconds")?.as_array()?;
                let ends=v.get("character_end_times_seconds")?.as_array()?;
                let mut out=Vec::new();let mut current=String::new();let mut start=0.0;let mut end=0.0;
                let no_space=crate::timing::NO_SPACE_LANGS.contains(&language.split('-').next().unwrap_or("en"));
                for (index,ch) in chars.iter().enumerate(){
                    let token=ch.as_str().unwrap_or("");
                    let from=starts.get(index).and_then(serde_json::Value::as_f64).unwrap_or(0.0);
                    let to=ends.get(index).and_then(serde_json::Value::as_f64).unwrap_or(from);
                    if no_space{
                        if !token.chars().all(char::is_whitespace){out.push(Word{text:token.to_owned(),start:from,end:to,speaker:"A".into()});}
                    }else if token.chars().all(char::is_whitespace){
                        if !current.is_empty(){out.push(Word{text:std::mem::take(&mut current),start,end,speaker:"A".into()});}
                    }else{
                        if current.is_empty(){start=from;}
                        current.push_str(token);end=to;
                    }
                }
                if !current.is_empty(){out.push(Word{text:current,start,end,speaker:"A".into()});}
                if out.is_empty(){None}else{Some(out)}
            });
            return Ok(words);
        }
        anyhow::ensure!(status!=reqwest::StatusCode::UNAUTHORIZED&&status!=reqwest::StatusCode::FORBIDDEN,
            "ElevenLabs returned HTTP {status}; check ELEVENLABS_API_KEY and voice access");
        let fallback_url=format!("https://api.elevenlabs.io/v1/text-to-speech/{voice}?output_format=mp3_44100_128");
        let fallback_request=self.client.post(fallback_url).header("xi-api-key",&key).json(&body);
        let fallback=send_retry(fallback_request,"ElevenLabs fallback TTS").await?;
        let bytes=fallback.bytes().await?;anyhow::ensure!(!bytes.is_empty(),"ElevenLabs returned empty audio");
        fs::write(path,bytes).await?;Ok(None)
    }

    async fn system_tts(&self, text: &str, path: &Path) -> Result<()> {
        let wav = path.with_extension("wav");
        let status = Command::new("espeak-ng").arg("-w").arg(&wav).arg(text)
            .stdout(Stdio::null()).stderr(Stdio::piped()).status().await
            .context("espeak-ng is not installed; install espeak-ng or select a network TTS engine")?;
        anyhow::ensure!(status.success(),"espeak-ng exited with {status}");
        let status = Command::new(crate::process::ffmpeg_bin().unwrap_or_else(|_|PathBuf::from("ffmpeg"))).kill_on_drop(true).args(["-y","-i"]).arg(&wav).args(["-codec:a","libmp3lame","-q:a","4"])
            .arg(path).stdout(Stdio::null()).stderr(Stdio::piped()).status().await
            .context("ffmpeg is required to encode local speech")?;
        anyhow::ensure!(status.success(),"ffmpeg could not encode system TTS audio");
        let _ = fs::remove_file(wav).await;
        Ok(())
    }

    async fn silence(&self,text:&str,language:&str,path:&Path)->Result<()> {
        let duration=(tokenize(text,language).len() as f64/2.6).max(5.0);
        let status = Command::new(crate::process::ffmpeg_bin().unwrap_or_else(|_|PathBuf::from("ffmpeg"))).kill_on_drop(true).args(["-y","-f","lavfi","-i"])
            .arg(format!("anullsrc=r=44100:cl=stereo:d={duration:.3}"))
            .args(["-codec:a","libmp3lame","-q:a","9"]).arg(path)
            .stdout(Stdio::null()).stderr(Stdio::piped()).status().await.context("ffmpeg is required for silent audio")?;
        anyhow::ensure!(status.success(),"ffmpeg could not create silent audio");
        Ok(())
    }

    pub async fn synthesize_script(&self,script:&ScriptDocument,out_dir:&Path)->Result<SpeechResult>{
        self.synthesize_script_with_options(script,out_dir,None,None,None).await
    }

    pub async fn synthesize_script_with_options(&self,script:&ScriptDocument,out_dir:&Path,engine_override:Option<&str>,voice_a_override:Option<&str>,voice_b_override:Option<&str>)->Result<SpeechResult>{
        fs::create_dir_all(out_dir).await?;
        let mut paths=Vec::<PathBuf>::new();
        let mut words=Vec::<Word>::new();
        let mut timing_labels=Vec::<String>::new();
        let mut voice_labels=Vec::<String>::new();
        let mut cursor=0.0f64;
        let engine=engine_override.unwrap_or_else(||self.config.string("TTS_ENGINE").unwrap_or("edge")).to_owned();
        let configured_voice_a=voice_a_override.unwrap_or_else(||self.config.string("TTS_VOICE").unwrap_or(""));
        let lang=script.language.split('-').next().unwrap_or("en");
        let voice_a=if configured_voice_a.trim().is_empty(){default_voice(&engine,lang).to_owned()}else{configured_voice_a.to_owned()};
        let mut actual_engine=engine.clone();
        let configured_b=voice_b_override.unwrap_or_else(||self.config.string("TTS_VOICE_B").unwrap_or(""));
        let default_b=match engine.as_str(){
            "edge"=>default_second_edge_voice(lang),
            "openai"=>"nova","elevenlabs"=>"21m00Tcm4TlvDq8ikWAM","kokoro"=>"af_heart",_=>""
        };
        let voice_b=if configured_b.trim().is_empty(){default_b.to_owned()}else{configured_b.to_owned()};
        let language=script.language.clone();
        let mut line_inputs=Vec::<(String,String,String,String)>::new();
        for scene in &script.scenes{
            let dialogue_speaker=match scene.speaker.trim().to_ascii_uppercase().as_str(){"B"|"C"|"D"|"E"|"F"=>scene.speaker.trim().to_ascii_uppercase(),_=>"A".into()};
            if !scene.narration.trim().is_empty(){
                line_inputs.push((scene.narration.trim().to_owned(),"A".into(),voice_a.clone(),voice_b.clone()));
            }
            if !scene.dialogue.trim().is_empty(){
                let speaker=dialogue_speaker;
                let voice=if speaker=="B"&&!voice_b.is_empty(){voice_b.clone()}else{voice_a.clone()};
                let alternate=if speaker=="A"{voice_b.clone()}else if speaker=="B"{voice_a.clone()}else{String::new()};
                line_inputs.push((scene.dialogue.trim().to_owned(),speaker,voice,alternate));
            }
        }
        let total_lines=line_inputs.len();
        anyhow::ensure!(total_lines>0,"script contains no narration or dialogue");
        // Python serializes Edge streams on Android, but synthesizes OpenAI/ElevenLabs
        // lines with four workers. Keep the same bounded policy and preserve source order.
        let workers=if matches!(engine.as_str(),"openai"|"elevenlabs"){4}else{1};
        let permits=std::sync::Arc::new(tokio::sync::Semaphore::new(workers));
        let mut tasks=futures::stream::FuturesUnordered::new();
        for (index,(text,speaker,voice,alternate)) in line_inputs.into_iter().enumerate(){
            let speech=(*self).clone();let output_dir=out_dir.to_path_buf();let engine_name=engine.clone();let line_language=language.clone();let gate=permits.clone();
            tasks.push(async move{
                let _permit=gate.acquire_owned().await.context("speech worker semaphore closed")?;
                let part=speech.synthesize_with_fallback(SpeechRequest{
                    text,language:line_language,voice,engine:engine_name,filename:format!("line-{index:04}")
                },&output_dir,if alternate.trim().is_empty(){None}else{Some(&alternate)}).await?;
                Ok::<_,anyhow::Error>((index,speaker,part))
            });
        }
        let mut completed=std::iter::repeat_with(||None).take(total_lines).collect::<Vec<Option<(String,SpeechResult)>>>();
        while let Some(result)=tasks.next().await{
            let (index,speaker,part)=result?;
            completed[index]=Some((speaker,part));
        }
        let gap=out_dir.join("dialogue-gap.wav");
        let gap_status=Command::new(crate::process::ffmpeg_bin().unwrap_or_else(|_|PathBuf::from("ffmpeg"))).kill_on_drop(true).args(["-y","-f","lavfi","-i","anullsrc=r=48000:cl=mono","-t","0.180","-c:a","pcm_s16le"])
            .arg(&gap).stdout(Stdio::null()).stderr(Stdio::piped()).status().await
            .context("ffmpeg could not create the dialogue line gap")?;
        anyhow::ensure!(gap_status.success(),"ffmpeg could not create the dialogue line gap");
        for (line_index,item) in completed.into_iter().enumerate(){
            let (speaker,part)=item.context("speech worker did not return a line")?;
            if line_index==0{actual_engine=part.engine.clone();}
            if !voice_labels.contains(&part.voice){voice_labels.push(part.voice.clone());}
            timing_labels.push(part.timing.clone());
            let cut0=part.words.first().map(|w|(w.start-0.05).max(0.0)).unwrap_or(0.0);
            let cut1=part.words.last().map(|w|(w.end+0.15).min(part.duration)).unwrap_or(part.duration);
            let retained=(cut1-cut0).max(0.05);
            let wav=out_dir.join(format!("line-{line_index:04}.wav"));
            let mut filter=format!("atrim=start={cut0:.3}:end={cut1:.3},asetpts=PTS-STARTPTS");
            if script.style=="fantasy"&&matches!(speaker.as_str(),"B"|"C"|"D"|"E"|"F"){
                let (pitch,volume)=match speaker.as_str(){
                    "B"=>(0.97,0.96),"C"=>(0.99,0.98),"D"=>(0.95,0.94),"E"=>(1.02,0.97),"F"=>(0.98,0.95),_=>(0.97,0.96)
                };
                filter.push_str(&format!(",asetrate=48000*{pitch},aresample=48000,atempo={:.5},volume={volume}",1.0/pitch));
            }
            let status=Command::new(crate::process::ffmpeg_bin().unwrap_or_else(|_|PathBuf::from("ffmpeg"))).kill_on_drop(true).args(["-y","-i"]).arg(&part.audio_path).arg("-af").arg(&filter)
                .args(["-ar","48000","-ac","1","-c:a","pcm_s16le"]).arg(&wav)
                .stdout(Stdio::null()).stderr(Stdio::piped()).status().await
                .context("ffmpeg could not trim and normalize a dialogue line")?;
            anyhow::ensure!(status.success()&&fs::metadata(&wav).await.is_ok_and(|m|m.len()>0),
                "ffmpeg could not normalize dialogue line {}",line_index+1);
            for mut word in part.words.iter().cloned(){
                word.start=(word.start-cut0+cursor).max(cursor);
                word.end=(word.end-cut0+cursor).max(word.start);
                word.speaker=speaker.clone();
                words.push(word);
            }
            paths.push(wav);
            cursor+=retained;
            if line_index+1<total_lines{paths.push(gap.clone());cursor+=0.18;}
        }
        let output=out_dir.join("narration.mp3");
        concat_audio(&paths,&output).await?;
        let duration=probe_duration(&output).await.unwrap_or(cursor);
        let timing=(if timing_labels.iter().any(|v|v=="estimated"){"estimated"}
            else if timing_labels.iter().any(|v|v=="anchored"){"anchored"}
            else if timing_labels.iter().any(|v|v=="aligned"){"aligned"}else{"native"}).to_owned();
        let _=fs::write(output.with_extension("words.json"),serde_json::to_vec(&words).unwrap_or_default()).await;
        let _=fs::write(output.with_extension("timing"),timing.as_bytes()).await;
        let mut result=SpeechResult{audio_path:output.display().to_string(),engine:actual_engine,
            voice:voice_labels.join(" / "),duration,words,timing};
        trim_trailing_voice_silence(&mut result,out_dir).await;
        Ok(result)
    }
}




/// Reuse the configured local/OpenAI aligner to transcribe source clips into word timings.
/// The clipper never downloads model weights as a side effect.
pub async fn transcribe_words_for_clipper(path:&Path,language:&str,config:&EngineConfig)->Option<Vec<Word>>{
    // Python's clipper explicitly runs faster-whisper even when Studio voice alignment
    // is set to auto (the latter intentionally skips expensive CPU Whisper for narration).
    // Keep those policies separate: clipping must still attempt its local transcript model.
    let mut local=config.clone();
    // Prefer native whisper.cpp regardless of the Studio narration-alignment setting;
    // OpenAI transcription is attempted by the caller only when the local model is absent.
    local.settings.insert("ALIGN".into(),serde_json::json!("faster-whisper"));
    if let Some(words)=align_audio_words(path,language,"",&local).await{return Some(words);}
    // OpenAI is the remote transcription fallback when no local whisper.cpp model is usable.
    if config.string("OPENAI_API_KEY").is_some_and(|v|!v.trim().is_empty()){
        let mut fallback=config.clone();
        fallback.settings.insert("ALIGN".into(),serde_json::json!("openai"));
        return align_audio_words(path,language,"",&fallback).await;
    }
    None
}


fn whisper_timestamp(value:&serde_json::Value)->Option<f64>{
 if let Some(number)=value.as_f64(){return Some(number);}
 let raw=value.as_str()?;
 let mut parts=raw.split(':');
 let h=parts.next()?.parse::<f64>().ok()?;
 let m=parts.next()?.parse::<f64>().ok()?;
 let s=parts.next()?.parse::<f64>().ok()?;
 Some(h*3600.0+m*60.0+s)
}
fn parse_whisper_cpp_words(raw:&str)->Option<Vec<Word>>{
 let value:serde_json::Value=serde_json::from_str(raw).ok()?;
 let segments=value.get("transcription")?.as_array()?;
 let mut pieces=Vec::<(String,f64,f64)>::new();
 for segment in segments{
  let Some(tokens)=segment.get("tokens").and_then(serde_json::Value::as_array)else{continue;};
  for token in tokens{
   let text=token.get("text").and_then(serde_json::Value::as_str).unwrap_or("");
   let stamps=&token["timestamps"];
   let start=whisper_timestamp(&stamps["from"])?;
   let end=whisper_timestamp(&stamps["to"])?;
   if !text.trim().is_empty()&&end>start{pieces.push((text.to_owned(),start,end));}
  }
 }
 if pieces.is_empty(){return None;}
 let mut words=Vec::<Word>::new();
 let mut current=String::new();let mut start=0.0;let mut end=0.0;
 for (piece,a,b) in pieces{
  let begins_word=piece.chars().next().is_some_and(|ch|ch.is_whitespace());
  if begins_word&&!current.trim().is_empty(){
   words.push(Word::new(current.trim().to_owned(),start,end));
   current.clear();
  }
  if current.is_empty(){start=a;}
  current.push_str(&piece);end=b;
 }
 if !current.trim().is_empty(){words.push(Word::new(current.trim().to_owned(),start,end));}
 (!words.is_empty()).then_some(words)
}
async fn align_with_whisper_cpp(audio:&Path,language:&str,configured_model:&str,explicit_model:&str)->Option<Vec<Word>>{
 let mut candidates=Vec::<PathBuf>::new();
 if !explicit_model.trim().is_empty(){candidates.push(PathBuf::from(explicit_model));}
 if !configured_model.trim().is_empty()&&configured_model!="auto"{candidates.push(PathBuf::from(configured_model));}
 if let Ok(path)=std::env::var("WHISPER_MODEL_PATH"){candidates.push(PathBuf::from(path));}
 if let Ok(path)=std::env::var("WHISPER_CPP_MODEL"){candidates.push(PathBuf::from(path));}
 candidates.extend(["models/ggml-base.en.bin","models/ggml-base.bin","models/ggml-small.bin"]
  .into_iter().map(PathBuf::from));
 let model=candidates.into_iter().find(|p|p.is_file())?;
 let binary=std::env::var("WHISPER_CPP_BINARY").unwrap_or_else(|_|"whisper-cli".into());
 let prefix=audio.with_extension(format!("whisper-{}",std::process::id()));
 let output=tokio::process::Command::new(binary).args(["-m"]).arg(&model).arg("-f").arg(audio)
  .args(["-l",language.split('-').next().unwrap_or(language),"-ojf","-of"]).arg(&prefix)
  .args(["-np","-ng"]).kill_on_drop(true).output().await.ok()?;
 if !output.status.success(){return None;}
 let json_path=prefix.with_extension("json");
 let raw=tokio::fs::read_to_string(&json_path).await.ok()?;
 let _=tokio::fs::remove_file(json_path).await;
 let words=parse_whisper_cpp_words(&raw)?;
 Some(words)
}

/// Optional true audio-to-text forced alignment for providers that do not return
/// word timestamps. Requires whisper_timestamped plus an existing local model file.
async fn align_audio_words(path:&Path, language:&str, text:&str, config:&EngineConfig)->Option<Vec<Word>> {
    let mode=config.string("ALIGN").unwrap_or("auto").to_ascii_lowercase();
    if matches!(mode.as_str(),"none"|"off"|"false"|"0"){return None;}
    if mode=="openai" {
        let key=config.string("OPENAI_API_KEY").filter(|v|!v.trim().is_empty())?;
        let bytes=fs::read(path).await.ok()?;
        if bytes.len()>24*1024*1024{return None;}
        let (filename,mime)=match path.extension().and_then(|v|v.to_str()).unwrap_or("").to_ascii_lowercase().as_str(){
            "wav"=>("audio.wav","audio/wav"),"m4a"=>("audio.m4a","audio/mp4"),"mp4"=>("audio.mp4","video/mp4"),
            "webm"=>("audio.webm","audio/webm"),_=>("audio.mp3","audio/mpeg")
        };
        let part=reqwest::multipart::Part::bytes(bytes).file_name(filename).mime_str(mime).ok()?;
        let form=reqwest::multipart::Form::new().text("model","whisper-1")
            .text("response_format","verbose_json")
            .text("language",language.split('-').next().unwrap_or(language).to_owned())
            .text("timestamp_granularities[]","word").part("file",part);
        let client=Client::builder().timeout(Duration::from_secs(180)).build().ok()?;
        let response=client.post("https://api.openai.com/v1/audio/transcriptions")
            .bearer_auth(key).multipart(form).send().await.ok()?;
        if !response.status().is_success(){return None;}
        let value=response.json::<serde_json::Value>().await.ok()?;
        let words=value.get("words")?.as_array()?.iter().filter_map(|item|{
            let word=item.get("word")?.as_str()?.trim();
            let start=item.get("start")?.as_f64()?;
            let end=item.get("end")?.as_f64()?;
            if word.is_empty()||end<=start{None}else{Some(Word::new(word,start,end))}
        }).collect::<Vec<_>>();
        return if words.is_empty(){None}else{Some(words)};
    }
    let configured=config.string("WHISPER_MODEL").unwrap_or("auto");
    let local_model=config.string("ALIGNMENT_MODEL_PATH").filter(|v|!v.trim().is_empty()).unwrap_or("");
    // Alignment is optional: never download multi-GB Whisper weights as a side effect
    // of rendering. An explicit path must exist; named models must already be cached.
    let model=configured;
    if let Some(words)=align_with_whisper_cpp(path,language,configured,local_model).await{return Some(words);}
    // The Rust engine deliberately does not spawn Python for transcription.
    // Native whisper.cpp is the local path; OpenAI is the explicit remote path above.
    // Missing local models are treated as an unavailable optional aligner, never
    // as a reason to install packages or download multi-GB weights during rendering.
    let _ = text;
    None
}

/// Remove only a confirmed trailing silence, preserving a short natural breath after speech.
pub async fn trim_trailing_voice_silence(speech:&mut SpeechResult,work:&Path){
 if speech.engine=="silent"||speech.words.is_empty()||speech.duration<=0.0{return;}
 let pauses=crate::process::silences(Path::new(&speech.audio_path),-42.0,0.35).await.unwrap_or_default();
 let Some((start,end))=pauses.into_iter().max_by(|a,b|a.1.total_cmp(&b.1))else{return;};
 if end<speech.duration-0.12||speech.duration-start<0.35{return;}
 let cut=(start+0.10).clamp(0.0,speech.duration);
 if cut>=speech.duration-0.20{return;}
 if fs::create_dir_all(work).await.is_err(){return;}
 let output=work.join("voice-trimmed.wav");
 let Ok(ffmpeg)=crate::process::ffmpeg_bin()else{return;};
 let result=Command::new(ffmpeg).args(["-y","-i",&speech.audio_path,"-af",&format!("atrim=end={cut:.3},asetpts=PTS-STARTPTS"),"-c:a","pcm_s16le"]).arg(&output)
  .stdout(Stdio::null()).stderr(Stdio::piped()).status().await;
 if !result.is_ok_and(|s|s.success())||!fs::metadata(&output).await.is_ok_and(|m|m.len()>0){return;}
 if let Ok(duration)=probe_duration(&output).await{
  tracing::info!("Removed {:.2}s of trailing narration silence",speech.duration-duration);
  speech.audio_path=output.display().to_string();speech.duration=duration;
 }
}

async fn prune_voice_cache(directory:&Path,limit_mb:u64)->Result<()>{
 let mut entries=fs::read_dir(directory).await?;
 let mut files=Vec::<(std::time::SystemTime,u64,PathBuf)>::new();
 while let Some(entry)=entries.next_entry().await?{
  let path=entry.path();if path.extension().and_then(|v|v.to_str())!=Some("mp3"){continue;}
  let meta=entry.metadata().await?;let fallback=meta.modified().unwrap_or(std::time::UNIX_EPOCH);
  let access=path.with_extension("access");
  let modified=fs::metadata(&access).await.ok().and_then(|m|m.modified().ok()).unwrap_or(fallback);
  let mut size=meta.len();
  for ext in ["words.json","timing","access"]{if let Ok(m)=fs::metadata(path.with_extension(ext)).await{size=size.saturating_add(m.len());}}
  files.push((modified,size,path));
 }
 let mut total=files.iter().map(|v|v.1).sum::<u64>();let limit=limit_mb.saturating_mul(1024*1024);
 if total>limit{files.sort_by_key(|v|v.0);for(_,size,path)in files{if total<=limit{break;}
  for ext in ["mp3","words.json","timing","access"]{let _=fs::remove_file(path.with_extension(ext)).await;}
  total=total.saturating_sub(size);
 }}
 Ok(())
}

fn voice_cache_key(text:&str,engine:&str,language:&str,voice:&str,model:&str,rate:&str,instructions:&str,align:&str)->String{
 let identity=[engine,voice,language,rate,model,instructions,align,text].join("\x1f");
 let digest=hex::encode(Sha256::digest(identity.as_bytes()));
 digest[..32].to_owned()
}

async fn save_response(response: reqwest::Response, path: &Path) -> Result<()> {
    let status=response.status();
    let bytes=response.bytes().await?;
    anyhow::ensure!(status.is_success(),"TTS provider HTTP {status}: {}",String::from_utf8_lossy(&bytes).chars().take(400).collect::<String>());
    anyhow::ensure!(!bytes.is_empty(),"TTS provider returned empty audio");
    let tmp=path.with_extension("mp3.tmp");
    fs::write(&tmp,&bytes).await?;
    fs::rename(tmp,path).await?;
    Ok(())
}

async fn concat_audio(paths: &[PathBuf], output: &Path) -> Result<()> {
    let list=output.with_extension("concat.txt");
    let body=paths.iter().map(|p|format!("file '{}'",p.display().to_string().replace('\'',"\\'"))).collect::<Vec<_>>().join("\n");
    fs::write(&list,body).await?;
    let status=Command::new(crate::process::ffmpeg_bin().unwrap_or_else(|_|PathBuf::from("ffmpeg"))).kill_on_drop(true).args(["-y","-f","concat","-safe","0","-i"])
        .arg(&list).args(["-c:a","libmp3lame","-q:a","3"]).arg(output)
        .stdout(Stdio::null()).stderr(Stdio::piped()).status().await.context("ffmpeg concat failed")?;
    let _=fs::remove_file(list).await;
    anyhow::ensure!(status.success(),"ffmpeg could not join narration segments");
    Ok(())
}

async fn probe_duration(path: &Path) -> Result<f64> {
    crate::process::duration(path).await.context("FFmpeg/ffprobe is required to inspect generated audio")
}
fn estimate_duration(text:&str)->f64 { (text.split_whitespace().count() as f64/2.5).max(0.4) }
fn safe_stem(name:&str)->String {
    let stem=Path::new(name).file_stem().and_then(|v|v.to_str()).unwrap_or("speech");
    let clean:String=stem.chars().map(|c|if c.is_ascii_alphanumeric()||c=='-'||c=='_' {c}else{'_'}).take(64).collect();
    if clean.is_empty() {"speech".into()} else {clean}
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn estimate_speech_duration_has_floor(){assert!(estimate_duration("")>=0.4);}
    #[test] fn filenames_are_sanitized(){assert_eq!(safe_stem("../../my voice!.mp3"),"my_voice_");}
    #[test] fn voice_cache_separates_voice_and_language(){assert_ne!(voice_cache_key("hello","edge","en","aria","","+8%","","auto"),voice_cache_key("hello","edge","hi","swara","","+8%","","auto"));}
    #[test] fn voice_cache_key_matches_python_identity_width(){assert_eq!(voice_cache_key("hello","edge","en","aria","","+8%","","auto").len(),32);}
    #[test] fn voice_picker_uses_default_for_empty_list(){assert_eq!(pick_voice(" , ","fallback"),"fallback");}
    #[test] fn voice_picker_never_returns_comma_joined_value(){assert!(["a","b"].contains(&pick_voice("a,b","fallback").as_str()));}
    #[test] fn edge_voice_defaults_cover_reference_languages(){
        let expected = [("en","en-US-AndrewMultilingualNeural"),("es","es-MX-JorgeNeural"),("fr","fr-FR-HenriNeural"),("de","de-DE-ConradNeural"),("hi","hi-IN-MadhurNeural"),("ja","ja-JP-KeitaNeural"),("zh","zh-CN-YunxiNeural"),("ta","ta-IN-ValluvarNeural")];
        for (language, voice) in expected { assert_eq!(default_edge_voice(language), voice, "language={language}"); }
    }
    #[test] fn second_edge_voice_defaults_are_distinct(){
        for language in ["en","es","fr","de","hi","ja","zh"] { assert_ne!(default_edge_voice(language), default_second_edge_voice(language), "language={language}"); }
    }
    #[test] fn cloud_and_local_engine_defaults_match_python(){
        assert_eq!(default_voice("openai","en"), "onyx");
        assert_eq!(default_voice("elevenlabs","en"), "pNInz6obpgDQGcFmaJgB");
        assert_eq!(default_voice("kokoro","en"), "am_michael");
        assert_eq!(default_voice("coqui","en"), "");
        assert_eq!(default_voice("silent","en"), "silent");
    }
    #[test] fn language_region_suffix_uses_base_voice(){
        assert_eq!(default_edge_voice("en-US"), default_edge_voice("en"));
        assert_eq!(default_second_edge_voice("hi-IN"), default_second_edge_voice("hi"));
    }
}

#[cfg(test)]
mod edge_native_tests{
 use super::*;
 #[test]fn edge_metadata_preserves_word_offsets(){
  let body=br#"{"Metadata":[{"Type":"WordBoundary","Data":{"Offset":10000000,"Duration":2500000,"text":{"Text":"hello"}}},{"Type":"SentenceBoundary","Data":{"Offset":0,"Duration":1,"text":{"Text":"ignore"}}},{"Type":"WordBoundary","Data":{"Offset":15000000,"Duration":0,"text":{"Text":"zero"}}}]}"#;
  let words=edge_words_from_metadata(body);
  assert_eq!(words.len(),1);
  assert_eq!(words[0].text,"hello");
  assert!((words[0].start-1.0).abs()<0.0001);
  assert!((words[0].end-1.25).abs()<0.0001);
 }
 #[test]fn edge_sec_ms_gec_has_sha256_hex_shape(){
  let value=edge_sec_ms_gec();
  assert_eq!(value.len(),64);
  assert!(value.chars().all(|c|c.is_ascii_hexdigit()&&!c.is_ascii_lowercase()));
 }
 #[test]fn edge_ssml_escapes_user_text(){
  assert_eq!(xml_escape("<hello & 'world'>"),"&lt;hello &amp; &apos;world&apos;&gt;");
 }
}

#[cfg(test)]
mod whisper_cpp_native_tests{
 use super::*;
 #[test]fn whisper_cpp_token_timestamps_are_grouped_into_words(){
  let raw=r#"{"transcription":[{"tokens":[
   {"text":" Hello","timestamps":{"from":"00:00:00.100","to":"00:00:00.300"}},
   {"text":" there","timestamps":{"from":"00:00:00.310","to":"00:00:00.500"}},
   {"text":"!","timestamps":{"from":"00:00:00.500","to":"00:00:00.560"}}
  ]}]}"#;
  let words=parse_whisper_cpp_words(raw).unwrap();
  assert_eq!(words.len(),2);
  assert_eq!(words[0].text,"Hello");
  assert_eq!(words[1].text,"there!");
  assert!((words[1].end-0.56).abs()<0.001);
 }
 #[test]fn whisper_cpp_parser_rejects_json_without_word_tokens(){
  assert!(parse_whisper_cpp_words(r#"{"transcription":[{"text":"hello"}]}"#).is_none());
 }
}

#[cfg(test)]
mod native_kokoro_wav_tests{
 use super::*;
 #[test]fn native_kokoro_samples_are_written_as_24khz_mono_pcm16_wav(){
  let wav=kokoro_samples_to_wav(&[0.0,0.5,-0.5],24_000).unwrap();
  assert_eq!(&wav[..4],b"RIFF");
  assert_eq!(&wav[8..12],b"WAVE");
  assert_eq!(u32::from_le_bytes(wav[24..28].try_into().unwrap()),24_000);
  assert_eq!(u16::from_le_bytes(wav[22..24].try_into().unwrap()),1);
  assert_eq!(u16::from_le_bytes(wav[34..36].try_into().unwrap()),16);
  assert_eq!(u32::from_le_bytes(wav[40..44].try_into().unwrap()),6);
  assert_eq!(wav.len(),50);
 }
 #[test]fn native_kokoro_sanitizes_non_finite_samples(){
  let wav=kokoro_samples_to_wav(&[f32::NAN,f32::INFINITY],24_000).unwrap();
  assert_eq!(&wav[44..48],&[0,0,0,0]);
 }
}
