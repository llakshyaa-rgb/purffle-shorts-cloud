use anyhow::{Context, Result};
use reqwest::{Client, header::{AUTHORIZATION, CONTENT_TYPE}};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{collections::HashMap,sync::{Mutex,OnceLock},time::{Duration,Instant}};

#[derive(Clone)]
pub struct ProviderClient { client: Client }

#[derive(Debug, Clone, Serialize)]
pub struct ChatMessage { pub role: String, pub content: String }


#[derive(Clone, Debug)]
pub struct VisionImage { pub timestamp:f64, pub mime:String, pub base64:String }

#[derive(Debug, Deserialize)]
pub struct ChatResponse { pub choices: Vec<Choice> }
#[derive(Debug, Deserialize)]
pub struct Choice { pub message: ResponseMessage }
#[derive(Debug, Deserialize)]
pub struct ResponseMessage { pub content: Option<String> }

static PROVIDER_COOLDOWNS:OnceLock<Mutex<HashMap<String,Instant>>>=OnceLock::new();
fn cooling(key:&str)->bool{
 PROVIDER_COOLDOWNS.get_or_init(||Mutex::new(HashMap::new())).lock().ok()
  .and_then(|m|m.get(key).copied()).is_some_and(|until|until>Instant::now())
}
fn uncool(key:&str){if let Ok(mut map)=PROVIDER_COOLDOWNS.get_or_init(||Mutex::new(HashMap::new())).lock(){map.remove(key);}}
fn cool(key:&str){
 if let Ok(mut map)=PROVIDER_COOLDOWNS.get_or_init(||Mutex::new(HashMap::new())).lock(){
  map.insert(key.to_owned(),Instant::now()+Duration::from_secs(90));
 }
}
fn transient(error:&anyhow::Error)->bool{
 let s=error.to_string().to_ascii_lowercase();
 ["http 408","http 429","http 502","http 503","http 504","timed out","timeout","connection error","connection reset","temporarily unavailable","overloaded","high demand","server disconnected"].iter().any(|v|s.contains(v))
}
impl ProviderClient {
    pub fn new(timeout: Duration, max_idle_per_host: usize) -> Result<Self> {
        let client = Client::builder()
            .connect_timeout(Duration::from_secs(12))
            .timeout(timeout)
            .pool_max_idle_per_host(max_idle_per_host.max(2))
            .tcp_keepalive(Duration::from_secs(30))
            .build()?;
        Ok(Self { client })
    }

    /// Run the primary provider with bounded retries, then fail over to configured or
    /// auto-route providers. Transiently unhealthy endpoints enter a 90-second cooldown.
    pub async fn complete_with_fallback(&self,config:&crate::config::EngineConfig,primary:&ResolvedProvider,
        messages:&[ChatMessage],temperature:f32,max_tokens:u32)->Result<String>{
        let mut names=vec![primary.name.clone()];
        let requested=config.string("LLM_PROVIDER").unwrap_or("auto").to_ascii_lowercase();
        if requested=="auto"{
            if config.string("LLM_BASE_URL").unwrap_or("").trim().is_empty(){
                names.extend(AUTO_ORDER.iter().map(|v|v.to_string()));
            }
        }else{
            // Ignore stale/unsupported legacy fallbacks (notably OpenRouter).
            // Cloudflare Workers AI is the supported no-extra-provider fallback
            // when its account token is configured.
            names.extend(config.list("LLM_FALLBACKS").into_iter()
                .filter(|name| name != "openrouter"
                    && PRESETS.iter().any(|preset| preset.name == name)));
            if config.cloudflare_api_token.as_ref().is_some_and(|token| !token.trim().is_empty()) {
                names.extend(["cloudflare_gemma","cloudflare_glm","cloudflare_gpt_oss","cloudflare_llama"]
                    .into_iter().map(str::to_owned));
            }
        }
        let mut seen=std::collections::HashSet::new();
        let mut errors=Vec::new();
        for name in names{
            if !seen.insert(name.clone()){continue;}
            let mut candidate_config=config.clone();
            candidate_config.settings.insert("LLM_PROVIDER".into(),json!(name));
            if name!=primary.name{
                candidate_config.settings.remove("LLM_MODEL");
                candidate_config.settings.remove("LLM_API_KEY");
            }
            let candidate=match resolve_provider(&candidate_config){
                Ok(p)=>p,
                Err(e)=>{errors.push(format!("{name}: {e}"));continue;}
            };
            let key=format!("{}:{}",candidate.name,candidate.model);
            if cooling(&key){errors.push(format!("{key}: cooling down after a transient failure"));continue;}
            let mut last=None;
            for attempt in 0..2{
                match self.complete(&candidate,messages,temperature,max_tokens).await{
                    Ok(value)=>{uncool(&key);return Ok(value)},
                    Err(error)=>{
                        let retry=transient(&error);
                        if retry{cool(&key);}
                        last=Some(error);
                        if !retry||attempt==1{break;}
                        tokio::time::sleep(Duration::from_secs(2)).await;
                    }
                }
            }
            if let Some(error)=last{errors.push(format!("{key}: {error:#}"));}
        }
        anyhow::bail!("All LLM providers failed:\n  {}",errors.join("\n  "))
    }


    /// Multimodal storyboard completion for providers exposing OpenAI-compatible
    /// image_url inputs or Anthropic's native image blocks. Unsupported models fail
    /// softly at the caller, which retains transcript/native-pixel selection.
    pub async fn complete_vision(&self,provider:&ResolvedProvider,system:&str,prompt:&str,
        images:&[VisionImage],temperature:f32,max_tokens:u32)->Result<String>{
        anyhow::ensure!(!images.is_empty(),"vision request has no storyboard frames");
        let content=if provider.kind==ProviderKind::Anthropic{
            let mut blocks=vec![json!({"type":"text","text":prompt})];
            for image in images{
                let mime=if image.mime=="image/png"{"image/png"}else{"image/jpeg"};
                blocks.push(json!({"type":"image","source":{"type":"base64","media_type":mime,"data":image.base64}}));
            }
            json!([{"role":"user","content":blocks}])
        }else{
            let mut blocks=vec![json!({"type":"text","text":prompt})];
            for image in images{
                let mime=if image.mime=="image/png"{"image/png"}else{"image/jpeg"};
                blocks.push(json!({"type":"image_url","image_url":{"url":format!("data:{mime};base64,{}",image.base64)}}));
            }
            json!([{"role":"user","content":blocks}])
        };
        let (url,payload)=if provider.kind==ProviderKind::Anthropic{
            (format!("{}/v1/messages",provider.base_url.trim_end_matches('/')),
             json!({"model":provider.model,"system":system,"messages":content,
                    "temperature":temperature,"max_tokens":max_tokens}))
        }else{
            (format!("{}/chat/completions",provider.base_url.trim_end_matches('/')),
             json!({"model":provider.model,"messages":[
                {"role":"system","content":system},
                {"role":"user","content":content[0]["content"]}
             ],"temperature":temperature,"max_tokens":max_tokens}))
        };
        let mut last_transport=None;
        let mut response=None;
        for attempt in 0..3u32 {
            let mut builder=self.client.post(&url).header(CONTENT_TYPE,"application/json");
            if provider.kind==ProviderKind::Anthropic {
                builder=builder.header("x-api-key",&provider.api_key).header("anthropic-version","2023-06-01");
            } else { builder=builder.header(AUTHORIZATION,format!("Bearer {}",provider.api_key)); }
            match builder.json(&payload).send().await {
                Ok(value) if value.status().as_u16()!=429 && !value.status().is_server_error()=>{response=Some(value);break;},
                Ok(value)=>{let status=value.status();let body=value.text().await.unwrap_or_default();last_transport=Some(anyhow::anyhow!("HTTP {status}: {}",body.chars().take(300).collect::<String>()));},
                Err(error)=>last_transport=Some(error.into())
            }
            if attempt<2 { tokio::time::sleep(Duration::from_secs(1u64 << attempt)).await; }
        }
        let response=match response {
            Some(value)=>value,
            None=>return Err(last_transport.unwrap_or_else(||anyhow::anyhow!("multimodal provider request failed after retries")))
        };
        let status=response.status();let raw=response.text().await.context("multimodal provider response unreadable")?;
        let body:Value=serde_json::from_str(&raw).unwrap_or_else(|_|json!({"message":raw}));
        if !status.is_success(){
            let message=body.pointer("/error/message").or_else(||body.get("message")).and_then(Value::as_str).unwrap_or("unknown vision provider error");
            anyhow::bail!("vision provider HTTP {status}: {message}");
        }
        if provider.kind==ProviderKind::Anthropic{
            let text=body.get("content").and_then(Value::as_array).into_iter().flatten()
                .filter(|v|v["type"]=="text").filter_map(|v|v["text"].as_str()).collect::<Vec<_>>().join("\n");
            anyhow::ensure!(!text.trim().is_empty(),"vision provider returned empty text");Ok(text)
        }else{
            body.pointer("/choices/0/message/content").and_then(Value::as_str).map(str::to_owned)
                .filter(|v|!v.trim().is_empty()).context("vision provider returned empty text")
        }
    }

    /// Reuses a pooled HTTP client; callers should share this across jobs.
    pub async fn chat(&self,base_url:&str,api_key:&str,model:&str,messages:&[ChatMessage],temperature:f32,max_tokens:u32)->Result<String>{
        self.chat_extra(base_url,api_key,model,messages,temperature,max_tokens,None).await
    }
    async fn chat_extra(&self,base_url:&str,api_key:&str,model:&str,messages:&[ChatMessage],
        temperature:f32,max_tokens:u32,extra:Option<Value>)->Result<String>{
        let url=format!("{}/chat/completions",base_url.trim_end_matches('/'));
        let mut payload=json!({"model":model,"messages":messages,"temperature":temperature,"max_tokens":max_tokens});
        if let (Some(extra),Some(object))=(extra,payload.as_object_mut()){
            if let Some(values)=extra.as_object(){for (key,value) in values{object.insert(key.clone(),value.clone());}}
        }
        let response=self.client.post(url).header(AUTHORIZATION,format!("Bearer {api_key}"))
            .header(CONTENT_TYPE,"application/json").json(&payload).send().await.context("provider request failed")?;
        let status=response.status();
        let raw=response.text().await.context("provider response body could not be read")?;
        let body:Value=serde_json::from_str(&raw).unwrap_or_else(|_|json!({"message":raw}));
        if !status.is_success(){
            let message=body.get("error").and_then(|e|e.get("message")).and_then(Value::as_str)
                .or_else(||body.get("message").and_then(Value::as_str)).unwrap_or("unknown provider error");
            anyhow::bail!("provider HTTP {status}: {message}");
        }
        let parsed:ChatResponse=serde_json::from_value(body).context("unexpected chat completion schema")?;
        parsed.choices.into_iter().next().and_then(|v|v.message.content)
            .filter(|v|!v.trim().is_empty()).context("provider returned an empty completion")
    }

}


#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ProviderKind { OpenAiCompatible, Anthropic, Cloudflare }

#[derive(Clone, Copy, Debug)]
pub struct ProviderPreset {
    pub name: &'static str,
    pub label: &'static str,
    pub base_url: &'static str,
    pub key_envs: &'static [&'static str],
    pub default_model: &'static str,
    pub kind: ProviderKind,
    pub local: bool,
}

pub const PRESETS: &[ProviderPreset] = &[
    ProviderPreset{name:"openai",label:"OpenAI (GPT)",base_url:"https://api.openai.com/v1",key_envs:&["OPENAI_API_KEY"],default_model:"gpt-4o-mini",kind:ProviderKind::OpenAiCompatible,local:false},
    ProviderPreset{name:"anthropic",label:"Anthropic (Claude)",base_url:"https://api.anthropic.com",key_envs:&["ANTHROPIC_API_KEY","ANTHROPIC_AUTH_TOKEN"],default_model:"claude-opus-5-5",kind:ProviderKind::Anthropic,local:false},
    ProviderPreset{name:"gemini",label:"Google Gemini",base_url:"https://generativelanguage.googleapis.com/v1beta/openai",key_envs:&["GEMINI_API_KEY","GOOGLE_API_KEY"],default_model:"gemini-2.5-flash",kind:ProviderKind::OpenAiCompatible,local:false},
    ProviderPreset{name:"cloudflare_gemma",label:"Cloudflare Workers AI (Gemma)",base_url:"",key_envs:&["CLOUDFLARE_API_TOKEN"],default_model:"@cf/google/gemma-4-26b-a4b-it",kind:ProviderKind::Cloudflare,local:false},
    ProviderPreset{name:"cloudflare_glm",label:"Cloudflare Workers AI (GLM)",base_url:"",key_envs:&["CLOUDFLARE_API_TOKEN"],default_model:"@cf/zai-org/glm-4.7-flash",kind:ProviderKind::Cloudflare,local:false},
    ProviderPreset{name:"cloudflare_gpt_oss",label:"Cloudflare Workers AI (GPT-OSS)",base_url:"",key_envs:&["CLOUDFLARE_API_TOKEN"],default_model:"@cf/openai/gpt-oss-20b",kind:ProviderKind::Cloudflare,local:false},
    ProviderPreset{name:"cloudflare_llama",label:"Cloudflare Workers AI (Llama)",base_url:"",key_envs:&["CLOUDFLARE_API_TOKEN"],default_model:"@cf/meta/llama-4-scout-17b-16e-instruct",kind:ProviderKind::Cloudflare,local:false},
    ProviderPreset{name:"groq",label:"Groq",base_url:"https://api.groq.com/openai/v1",key_envs:&["GROQ_API_KEY"],default_model:"llama-3.3-70b-versatile",kind:ProviderKind::OpenAiCompatible,local:false},
    ProviderPreset{name:"apinex",label:"APInex",base_url:"https://api.apinex.bond/v1",key_envs:&["APINEX_API_KEY"],default_model:"free/deepseek-v4.1-flash",kind:ProviderKind::OpenAiCompatible,local:false},
    ProviderPreset{name:"deepseek",label:"DeepSeek",base_url:"https://api.deepseek.com/v1",key_envs:&["DEEPSEEK_API_KEY"],default_model:"deepseek-chat",kind:ProviderKind::OpenAiCompatible,local:false},
    ProviderPreset{name:"mistral",label:"Mistral",base_url:"https://api.mistral.ai/v1",key_envs:&["MISTRAL_API_KEY"],default_model:"mistral-small-latest",kind:ProviderKind::OpenAiCompatible,local:false},
    ProviderPreset{name:"together",label:"Together AI",base_url:"https://api.together.xyz/v1",key_envs:&["TOGETHER_API_KEY"],default_model:"meta-llama/Llama-3.3-70B-Instruct-Turbo",kind:ProviderKind::OpenAiCompatible,local:false},
    ProviderPreset{name:"xai",label:"xAI (Grok)",base_url:"https://api.x.ai/v1",key_envs:&["XAI_API_KEY"],default_model:"grok-3-mini",kind:ProviderKind::OpenAiCompatible,local:false},
    ProviderPreset{name:"ollama",label:"Ollama (local)",base_url:"http://localhost:11434/v1",key_envs:&[],default_model:"llama3.1",kind:ProviderKind::OpenAiCompatible,local:true},
    ProviderPreset{name:"lmstudio",label:"LM Studio (local)",base_url:"http://localhost:1234/v1",key_envs:&[],default_model:"local-model",kind:ProviderKind::OpenAiCompatible,local:true},
    ProviderPreset{name:"custom",label:"Custom OpenAI-compatible endpoint",base_url:"",key_envs:&["LLM_API_KEY"],default_model:"",kind:ProviderKind::OpenAiCompatible,local:false},
];

pub const AUTO_ORDER: &[&str] = &["cloudflare_gemma","cloudflare_glm","cloudflare_gpt_oss","cloudflare_llama","openai","anthropic","gemini","groq","apinex","deepseek","mistral","together","xai"];

#[derive(Clone, Debug)]
pub struct ResolvedProvider {
    pub name: String,
    pub model: String,
    pub base_url: String,
    pub api_key: String,
    pub kind: ProviderKind,
}

pub fn resolve_provider(config: &crate::config::EngineConfig) -> anyhow::Result<ResolvedProvider> {
    let requested = config.string("LLM_PROVIDER").unwrap_or("auto").to_ascii_lowercase();
    let custom_url = config.string("LLM_BASE_URL").unwrap_or("").trim();
    let candidates: Vec<&str> = if requested == "auto" {
        if !custom_url.is_empty() { vec!["custom"] }
        else { AUTO_ORDER.to_vec() }
    } else { vec![requested.as_str()] };
    for name in candidates {
        let preset = PRESETS.iter().find(|p| p.name == name)
            .ok_or_else(|| anyhow::anyhow!("Unknown LLM_PROVIDER '{name}'. Choose one of: {}", PRESETS.iter().map(|p|p.name).collect::<Vec<_>>().join(", ")))?;
        let key = if preset.kind == ProviderKind::Cloudflare {
            config.cloudflare_api_token.clone().unwrap_or_default()
        } else if preset.local {
            String::new()
        } else {
            preset.key_envs.iter().find_map(|k| std::env::var(k).ok().filter(|v|!v.trim().is_empty()))
                .or_else(|| if config.string("LLM_PROVIDER") == Some(name) { config.string("LLM_API_KEY").map(str::to_owned) } else { None })
                .unwrap_or_default()
        };
        if !preset.local && key.trim().is_empty() { continue; }
        let base_url = match preset.kind {
            ProviderKind::Cloudflare => {
                let account=config.cloudflare_account_id.as_deref().ok_or_else(||anyhow::anyhow!("CLOUDFLARE_ACCOUNT_ID is missing"))?;
                format!("https://api.cloudflare.com/client/v4/accounts/{account}/ai/v1")
            }
            _ if name=="custom" => custom_url.to_owned(),
            _ if name=="ollama" => std::env::var("OLLAMA_HOST").ok().filter(|v|!v.is_empty()).map(|v| {
                let v=if v.starts_with("http"){v}else{format!("http://{v}")};
                if v.ends_with("/v1"){v}else{format!("{v}/v1")}
            }).unwrap_or_else(||preset.base_url.into()),
            _ => preset.base_url.into(),
        };
        let model = config.string("LLM_MODEL").filter(|v|!v.trim().is_empty()).unwrap_or(preset.default_model).to_owned();
        return Ok(ResolvedProvider{name:name.into(),model,base_url,api_key:key,kind:preset.kind});
    }
    anyhow::bail!("No LLM is configured. Set a provider API key, configure LLM_BASE_URL, run Ollama locally, or use the offline demo.")
}

pub fn available_provider_names() -> Vec<&'static str> {
    AUTO_ORDER.iter().copied().filter(|name| {
        let p=PRESETS.iter().find(|p|p.name==*name).expect("preset order must be valid");
        p.key_envs.iter().any(|k|std::env::var(k).ok().is_some_and(|v|!v.trim().is_empty()))
    }).collect()
}

#[cfg(test)]
mod registry_tests {
    use super::*;
    #[test] fn provider_registry_contains_python_provider_surface() {
        for name in ["openai","anthropic","gemini","cloudflare_gemma","cloudflare_glm","cloudflare_gpt_oss","cloudflare_llama","groq","apinex","deepseek","mistral","together","xai","ollama","lmstudio","custom"] {
            assert!(PRESETS.iter().any(|p|p.name==name), "missing {name}");
        }
    }
    #[test] fn auto_order_contains_cloudflare_task_pool_first() {
        assert_eq!(&AUTO_ORDER[..4], &["cloudflare_gemma","cloudflare_glm","cloudflare_gpt_oss","cloudflare_llama"]);
    }
}


impl ProviderClient {
    /// Executes a completion against the selected provider. Anthropic uses its
    /// native Messages API; all other registered providers use OpenAI-compatible
    /// chat completions (including Cloudflare Workers AI).
    pub async fn complete(&self, provider: &ResolvedProvider, messages: &[ChatMessage],
                          temperature: f32, max_tokens: u32) -> Result<String> {
        if provider.kind == ProviderKind::Anthropic {
            let system = messages.iter().filter(|m|m.role=="system").map(|m|m.content.as_str()).collect::<Vec<_>>().join("\n\n");
            let turns: Vec<Value> = messages.iter().filter(|m|m.role!="system")
                .map(|m|json!({"role":if m.role=="assistant"{"assistant"}else{"user"},"content":m.content})).collect();
            let url = format!("{}/v1/messages",provider.base_url.trim_end_matches('/'));
            let response = self.client.post(url)
                .header("x-api-key",&provider.api_key)
                .header("anthropic-version","2023-06-01")
                .header(CONTENT_TYPE,"application/json")
                .json(&json!({"model":provider.model,"system":system,"messages":turns,
                    "temperature":temperature,"max_tokens":max_tokens}))
                .send().await.context("Anthropic request failed")?;
            let status=response.status();
            let raw=response.text().await.context("Anthropic response body could not be read")?;
            let body:Value=serde_json::from_str(&raw).unwrap_or_else(|_|json!({"message":raw}));
            if !status.is_success() {
                let message=body.pointer("/error/message").and_then(Value::as_str).unwrap_or("unknown Anthropic error");
                anyhow::bail!("Anthropic HTTP {status}: {message}");
            }
            let text=body.get("content").and_then(Value::as_array).into_iter().flatten()
                .filter(|v|v.get("type").and_then(Value::as_str)==Some("text"))
                .filter_map(|v|v.get("text").and_then(Value::as_str)).collect::<Vec<_>>().join("");
            anyhow::ensure!(!text.trim().is_empty(),"Anthropic returned an empty completion");
            return Ok(text);
        }
        if provider.name=="cloudflare_gpt_oss"{
            let url=format!("{}/responses",provider.base_url.trim_end_matches('/'));
            let input=messages.iter().map(|m|json!({"role":m.role,"content":m.content})).collect::<Vec<_>>();
            let response=self.client.post(url).header(AUTHORIZATION,format!("Bearer {}",provider.api_key))
                .header(CONTENT_TYPE,"application/json")
                .json(&json!({"model":provider.model,"input":input,"reasoning":{"effort":"low"},
                    "max_output_tokens":max_tokens.max(512),"store":false}))
                .send().await.context("Cloudflare GPT-OSS Responses request failed")?;
            let status=response.status();let raw=response.text().await.context("Cloudflare GPT-OSS response body could not be read")?;
            let body:Value=serde_json::from_str(&raw).unwrap_or_else(|_|json!({"message":raw}));
            if !status.is_success(){
                let message=body.pointer("/error/message").and_then(Value::as_str).unwrap_or("unknown Cloudflare Responses error");
                anyhow::bail!("Cloudflare GPT-OSS HTTP {status}: {message}");
            }
            if body["status"].as_str()==Some("incomplete")||body.get("incomplete_details").is_some(){
                anyhow::bail!("Cloudflare GPT-OSS output was incomplete: {}",body.get("incomplete_details").unwrap_or(&Value::Null));
            }
            let text=body.get("output_text").and_then(Value::as_str).map(str::to_owned).unwrap_or_else(||{
                body.get("output").and_then(Value::as_array).into_iter().flatten()
                    .flat_map(|item|item.get("content").and_then(Value::as_array).into_iter().flatten())
                    .filter(|part|matches!(part.get("type").and_then(Value::as_str),Some("output_text"|"text")))
                    .filter_map(|part|part.get("text").and_then(Value::as_str)).collect::<String>()
            });
            anyhow::ensure!(!text.trim().is_empty(),"Cloudflare GPT-OSS returned an empty completion");
            return Ok(text);
        }
        if matches!(provider.name.as_str(),"cloudflare_gemma"|"cloudflare_glm"){
            return self.chat_extra(&provider.base_url,&provider.api_key,&provider.model,messages,temperature,max_tokens,
                Some(json!({"chat_template_kwargs":{"enable_thinking":false}}))).await;
        }
        self.chat(&provider.base_url,&provider.api_key,&provider.model,messages,temperature,max_tokens).await
    }
}
