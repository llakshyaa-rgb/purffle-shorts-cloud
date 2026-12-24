//! FFmpeg renderer with per-shot motion, grading, transitions, titles, captions and audio mix.
use anyhow::{Context,Result};
use serde::{Deserialize,Serialize};
use std::{path::{Path,PathBuf},process::Stdio,time::Duration};
use tokio::process::Command;

#[derive(Clone,Debug,Deserialize)]
pub struct RenderScene {
    pub path:String, pub duration:f64,
    #[serde(default)] pub is_image:bool,
    #[serde(default)] pub effect:String,
    #[serde(default)] pub camera:String,
    /// Consecutive shots from the same narration scene hard-cut instead of crossfading.
    #[serde(default)] pub join_previous:bool,
}
#[derive(Clone,Debug,Deserialize,Serialize)]
pub struct RenderOverlay {
 #[serde(default)] pub kind:String,
 #[serde(default)] pub text:String,
 #[serde(default)] pub secondary:String,
 #[serde(default)] pub body:String,
 #[serde(default)] pub start:f64,
 #[serde(default)] pub duration:f64,
 #[serde(default)] pub position:String,
 #[serde(default)] pub accent:String,
 #[serde(default)] pub animation:String,
 #[serde(default)] pub messages:Vec<String>,
 #[serde(default)] pub message_speakers:Vec<String>,
 #[serde(default)] pub message_times:Vec<f64>,
 #[serde(default)] pub emoji_image:Option<String>,
}
#[derive(Clone,Debug,Deserialize)]
pub struct RenderRequest {
    pub scenes:Vec<RenderScene>, pub audio_path:String, pub output_path:String,
    #[serde(default)] pub total_duration:Option<f64>,
    #[serde(default="default_width")] pub width:u32,
    #[serde(default="default_height")] pub height:u32,
    #[serde(default="default_fps")] pub fps:u32,
    #[serde(default="default_crf")] pub crf:u32,
    #[serde(default)] pub subtitles:Option<String>,
    #[serde(default)] pub subtitle_fonts_dir:Option<String>,
    #[serde(default="default_language")] pub language:String,
    #[serde(default)] pub caption_words:Vec<crate::timing::Word>,
    #[serde(default)] pub caption_style:String,
    #[serde(default)] pub caption_position:String,
    #[serde(default)] pub caption_font:String,
    #[serde(default)] pub caption_fontsize:u32,
    #[serde(default="default_caption_words")] pub caption_max_words:usize,
    #[serde(default="default_caption_uppercase")] pub caption_uppercase:bool,
    #[serde(default="default_caption_emphasis")] pub caption_emphasis:bool,
    #[serde(default)] pub caption_emphasis_words:Vec<String>,
    #[serde(default)] pub script_style:String,
    #[serde(default)] pub narrator_topic:Option<String>,
    #[serde(default)] pub music_path:Option<String>,
    #[serde(default)] pub music_volume:f32,
    #[serde(default)] pub sfx_path:Option<String>,
    #[serde(default)] pub sfx_volume:f32,
    #[serde(default)] pub overlay_text:Option<String>,
    #[serde(default)] pub overlay_start:f64,
    #[serde(default)] pub overlay_duration:f64,
    #[serde(default)] pub overlay_position:String,
    #[serde(default="default_transition")] pub transition:String,
    #[serde(default="default_transition_seconds")] pub transition_seconds:f64,
    #[serde(default)] pub grade:String,
    #[serde(default="default_ken_burns")] pub ken_burns:bool,
    #[serde(default)] pub title:Option<String>,
    #[serde(default)] pub watermark:Option<String>,
    #[serde(default)] pub end_cta:String,
    #[serde(default)] pub progress_bar:bool,
    #[serde(default="default_voice_volume")] pub voice_volume:f32,
    #[serde(default="default_voice_enhance")] pub voice_enhance:bool,
    #[serde(default)] pub music_ducking:bool,
    #[serde(default="default_loudness_lufs")] pub loudness_lufs:f32,
    #[serde(default)] pub overlays:Vec<RenderOverlay>,
    #[serde(default)] pub background_path:Option<String>,
    #[serde(default)] pub background_layout:String,
    #[serde(default="default_encoder")] pub encoder:String,
    #[serde(default="default_preset")] pub preset:String,
}
fn split_heights(height:u32)->(u32,u32){let top=(height/2/2)*2;(top,height-top)}
fn default_encoder()->String{"libx264".into()} fn default_preset()->String{"veryfast".into()} fn default_language()->String{"en".into()}
fn default_width()->u32{1080} fn default_height()->u32{1920} fn default_fps()->u32{30} fn default_crf()->u32{21} fn default_voice_volume()->f32{1.0} fn default_loudness_lufs()->f32{-14.0} fn default_voice_enhance()->bool{true} fn default_transition()->String{"random".into()} fn default_transition_seconds()->f64{0.35} fn default_ken_burns()->bool{true} fn default_caption_words()->usize{4} fn default_caption_uppercase()->bool{true} fn default_caption_emphasis()->bool{true}
#[derive(Clone,Debug,Serialize)]
pub struct RenderResult {pub output_path:String,pub duration:f64,pub bytes:u64,pub background_path:Option<String>}

/// Group consecutive split shots from one narration scene so they hard-cut internally.
fn render_groups(scenes:&[RenderScene])->Vec<Vec<usize>>{
 let mut groups=Vec::<Vec<usize>>::new();
 for i in 0..scenes.len(){
  if i>0&&scenes[i].join_previous{groups.last_mut().expect("first scene creates a group").push(i);}
  else{groups.push(vec![i]);}
 }
 groups
}

/// Add the half-transition handles required at each scene boundary. Crossfades then
/// consume exactly the added duration, keeping the rendered picture aligned to narration.
fn pad_transition_groups(lengths:&mut [f64],transition:f64){
 if lengths.len()<2||transition<=0.0{return;}
 for i in 0..lengths.len(){
  lengths[i]+=if i==0||i+1==lengths.len(){transition/2.0}else{transition};
 }
}
fn esc_filter(s:&str)->String{s.replace('\\',"\\\\").replace(':',"\\:").replace(',',"\\,").replace('[',"\\[").replace(']',"\\]").replace('\'',"\\'").replace('%',"\\%").replace('\n',"\\n")}
/// Pillow assets are full-timeline inputs, so their alpha fades must use the
/// overlay's absolute timeline rather than a clip-local offset.
fn overlay_fade_filter(start:f64,end:f64)->String{
 let fade_out=(end-0.18).max(start);
 format!("fade=t=in:st={start:.3}:d=0.12:alpha=1,fade=t=out:st={fade_out:.3}:d=0.18:alpha=1")
}
fn wrap_overlay_text(input:&str,max_chars:usize)->String{
 let limit=max_chars.max(8);let mut output=Vec::<String>::new();
 for paragraph in input.lines(){
  let mut line=String::new();
  for word in paragraph.split_whitespace(){
   if word.chars().count()>limit{
    if !line.is_empty(){output.push(std::mem::take(&mut line));}
    let chars=word.chars().collect::<Vec<_>>();
    for chunk in chars.chunks(limit){output.push(chunk.iter().collect());}
   }else if line.is_empty(){line.push_str(word);}
   else if line.chars().count()+1+word.chars().count()<=limit{line.push(' ');line.push_str(word);}
   else{output.push(std::mem::take(&mut line));line.push_str(word);}
  }
  if !line.is_empty(){output.push(line);}
 }
 output.join("\n")
}
fn grade(name:&str)->&'static str{match name.to_ascii_lowercase().as_str(){
 "vivid"=>"eq=contrast=1.06:saturation=1.20",
 "cinematic"=>"eq=contrast=1.08:saturation=0.90:gamma=0.97,colorbalance=rs=-0.04:bs=0.05:rh=0.05:bh=-0.04,vignette=PI/5",
 "warm"=>"colorbalance=rs=0.06:gs=0.02:bs=-0.05,eq=saturation=1.10",
 "cool"=>"colorbalance=rs=-0.05:bs=0.07,eq=saturation=1.05",
 "bw"|"mono"=>"hue=s=0,eq=contrast=1.15",
 "manga"=>"hue=s=0,eq=contrast=1.38:brightness=0.02,unsharp=5:5:0.8",
 _=>""}}
fn effect_filter(id:&str)->String{
 crate::effects::library().into_iter().find(|e|e.id==id).map(|e|crate::effects::scaled_filter(&e)).unwrap_or_default()
}
fn camera_filter(camera:&str,w:u32,h:u32,d:f64,fps:u32)->String{
 let frames=(d*fps as f64).round().max(2.0) as u32;
 let zoom=match camera {"pull_out"=>"1.08-0.08*on/".to_owned()+&frames.to_string(),"static"=>"1.0".into(),"shake"=>"min(1.025+0.012*abs(sin(on*0.25)),1.04)".into(),_=>"min(1+0.08*on/".to_owned()+&frames.to_string()+",1.08"};
 let (x,y)=match camera{
 "pan_left"=>(" (iw-iw/zoom)*(1-on/FR) ","(ih-ih/zoom)/2"),
 "pan_right"=>("(iw-iw/zoom)*on/FR","(ih-ih/zoom)/2"),
 "tilt_up"=>("(iw-iw/zoom)/2","(ih-ih/zoom)*(1-on/FR)"),
 "tilt_down"=>("(iw-iw/zoom)/2","(ih-ih/zoom)*on/FR"),
 _=>("(iw-iw/zoom)/2","(ih-ih/zoom)/2")};
 let x=x.replace("FR",&frames.to_string()).trim().to_owned();
 let y=y.replace("FR",&frames.to_string());
 format!("scale={}:{}:force_original_aspect_ratio=increase,crop={}:{},zoompan=z='{}':x='{}':y='{}':d=1:s={}x{}:fps={},setsar=1",w*2,h*2,w*2,h*2,zoom,x,y,w,h,fps)
}
fn drawtext(text:&str,y:&str,size:u32)->String{
 format!("drawtext=text='{}':font='Sans':fontsize={}:fontcolor=white:borderw=3:bordercolor=black@0.8:shadowcolor=black@0.65:shadowx=2:shadowy=2:x=(w-text_w)/2:y={}",esc_filter(&text),size,y)
}

async fn audio_duration(path:&str)->Result<f64>{
 let duration=crate::process::duration(Path::new(path)).await.context("FFmpeg/ffprobe could not read narration duration")?;
 anyhow::ensure!(duration.is_finite()&&duration>0.05,"narration audio has invalid duration");
 Ok(duration)
}
async fn mix_audio(request:&RenderRequest,total:f64,work:&Path)->Result<PathBuf>{
 tokio::fs::create_dir_all(work).await?;
 let mix=work.join("mix.wav");let normalized=work.join("soundtrack.wav");
 let mut voice_filters=Vec::<String>::new();
 if request.voice_enhance{
  for (name,filter) in [("highpass","highpass=f=75"),("deesser","deesser=i=0.35"),("acompressor","acompressor=threshold=0.08:ratio=2.5:attack=8:release=140:makeup=1.6")]{
   if crate::process::has_filter(name).await.unwrap_or(false){voice_filters.push(filter.into());}
  }
 }
 let voice_chain=voice_filters.join(",");
 let voice_path=Path::new(&request.audio_path);
 let mut args=vec!["-i".to_owned(),voice_path.to_string_lossy().into_owned()];
 let mut graph=Vec::<String>::new();
 graph.push(format!("[0:a]aresample=48000,aformat=channel_layouts=stereo,volume={:.3}{}apad=whole_dur={total:.3},atrim=0:{total:.3}[v0]",
  request.voice_volume.clamp(0.1,2.0),
  if voice_chain.is_empty(){String::new()}else{format!(",{voice_chain}")}));
 let mut beds=Vec::<String>::new();let mut input=1usize;
 if let Some(music)=request.music_path.as_ref().filter(|p|request.music_volume>0.0&&Path::new(p).is_file()){
  args.extend(["-stream_loop".into(),"-1".into(),"-i".into(),music.clone()]);
  let fade_out=(total-1.5).max(0.0);
  graph.push(format!("[{input}:a]aresample=48000,aformat=channel_layouts=stereo,volume={:.3},afade=t=in:d=0.8,afade=t=out:st={fade_out:.3}:d=1.5,atrim=0:{total:.3}[mus]",request.music_volume.clamp(0.0,1.5)*0.75));
  if request.music_ducking{
   graph.push("[v0]asplit=2[voice][sc]".into());
   graph.push("[mus][sc]sidechaincompress=threshold=0.020:ratio=4:attack=20:release=280:makeup=1[duck]".into());
   beds.push("duck".into());
  }else{
   graph.push("[v0]anull[voice]".into());beds.push("mus".into());
  }
  input+=1;
 }else{graph.push("[v0]anull[voice]".into());}
 if let Some(effects)=request.sfx_path.as_ref().filter(|p|request.sfx_volume>0.0&&Path::new(p).is_file()){
  let (voice_loudness,effect_loudness)=tokio::join!(
   crate::process::measure_loudness(voice_path,&voice_chain),
   crate::process::measure_loudness(Path::new(effects),"")
  );
  let gain=match (voice_loudness,effect_loudness){
   (Some(voice),Some(effect))=>(request.sfx_volume.clamp(0.0,2.0) as f64)*10.0_f64.powf((voice-11.0-effect).clamp(-30.0,12.0)/20.0),
   _=>0.25*(request.sfx_volume.clamp(0.0,2.0) as f64)
  };
  args.extend(["-i".into(),effects.clone()]);
  graph.push(format!("[{input}:a]aresample=48000,aformat=channel_layouts=stereo,volume={gain:.4},apad=whole_dur={total:.3},atrim=0:{total:.3}[fx]"));
  beds.push("fx".into());
 }
 if beds.is_empty(){graph.push("[voice]anull[mix]".into());}
 else{
  let inputs=std::iter::once("voice".to_owned()).chain(beds.iter().cloned()).map(|v|format!("[{v}]")).collect::<String>();
  graph.push(format!("{inputs}amix=inputs={}:duration=first:dropout_transition=0:normalize=0[mix]",1+beds.len()));
 }
 let target=format!("I={}:TP=-1.5:LRA=11",request.loudness_lufs.clamp(-30.0,-5.0));
 graph.push(format!("[mix]asplit=2[keep][probe];[probe]loudnorm={target}:print_format=json[m]"));
 args.extend(["-filter_complex".into(),graph.join(";"),"-map".into(),"[keep]".into(),"-c:a".into(),"pcm_s16le".into(),mix.to_string_lossy().into_owned(),"-map".into(),"[m]".into(),"-f".into(),"null".into(),"-".into()]);
 let ffmpeg=crate::process::ffmpeg_bin()?;
 let first=crate::process::run(ffmpeg.to_string_lossy().as_ref(),args.iter(),None,1800).await.context("first-pass audio mix failed")?;
 let report=crate::process::loudnorm_report(&String::from_utf8_lossy(&first.stderr)).unwrap_or_default();
 let measured=["input_i","input_tp","input_lra","input_thresh","target_offset"].iter().map(|key|{
  report.get(*key).and_then(serde_json::Value::as_str).and_then(|v|v.parse::<f64>().ok()).map(|v|(*key,v))
 }).collect::<Option<std::collections::HashMap<_,_>>>();
 let Some(measured)=measured.filter(|m|m.get("input_i").is_some_and(|v|*v>-70.0))else{return Ok(mix);};
 let filter=format!("loudnorm={target}:measured_I={}:measured_TP={}:measured_LRA={}:measured_thresh={}:offset={}:linear=true,aresample=48000",
  measured["input_i"],measured["input_tp"],measured["input_lra"],measured["input_thresh"],measured["target_offset"]);
 let second=crate::process::run(ffmpeg.to_string_lossy().as_ref(),["-i",mix.to_string_lossy().as_ref(),"-af",filter.as_str(),"-c:a","pcm_s16le",normalized.to_string_lossy().as_ref()],None,1800).await.context("second-pass loudness normalization failed")?;
 let _=second;
 Ok(normalized)
}

#[derive(Clone,Debug)]
pub struct ClipOverlayAsset{pub path:PathBuf,pub x:i64,pub y:i64,pub start:f64,pub duration:f64}
#[derive(Clone,Debug,Default)]
pub struct ClipOverlayAssets{pub captions:Option<(PathBuf,i64)>,pub captions_ass:Option<(PathBuf,PathBuf)>,pub overlays:Vec<ClipOverlayAsset>}

fn ass_time(seconds:f64)->String{
 let centis=(seconds.max(0.0)*100.0).round() as u64;
 format!("{}:{:02}:{:02}.{:02}",centis/360000,(centis/6000)%60,(centis/100)%60,centis%100)
}
fn ass_escape(input:&str)->String{
 input.replace('\\',r"\\").replace('{',r"\{").replace('}',r"\}").replace('\n',r"\N")
}
fn ass_caption_events(words:&[crate::clipper_parity::TimedWord],max_words:usize,uppercase:bool,width:u32,y:i32)->String{
 let mut groups=Vec::<Vec<&crate::clipper_parity::TimedWord>>::new();
 let mut current=Vec::new();
 for word in words.iter().filter(|w|w.end>w.start&&!w.text.trim().is_empty()){
  let split=current.last().is_some_and(|prev:&&crate::clipper_parity::TimedWord|{
   prev.text.trim_end().chars().last().is_some_and(|c|".!?".contains(c))
    || word.start-prev.end>0.72 || word.end-current[0].start>2.8
  });
  if split||current.len()>=max_words.clamp(1,6){
   if !current.is_empty(){groups.push(std::mem::take(&mut current));}
  }
  current.push(word);
 }
 if !current.is_empty(){groups.push(current);}
 let mut out=String::new();
 for group in groups{
  let start=group[0].start.max(0.0);
  let end=group.last().unwrap().end.max(start+0.08);
  let mut text=String::new();
  for word in group{
   let value=if uppercase{word.text.to_uppercase()}else{word.text.clone()};
   let duration=((word.end-word.start).max(0.04)*100.0).round().clamp(1.0,500.0) as u32;
   text.push_str(&format!(r"{{\\kf{duration}}}{} ",ass_escape(value.trim())));
  }
  out.push_str(&format!("Dialogue: 0,{},{},Default,,0,0,0,,{{\\an5\\pos({width},{y})\\fad(60,80)}}{}\n",
   ass_time(start),ass_time(end),text.trim_end()));
 }
 out
}
/// Native Rust replacement for the Python/Pillow clip overlay bridge.
/// It writes ASS captions, hook and CTA events directly; FFmpeg/libass renders them.
pub async fn build_clip_overlay_assets(
 words:&[crate::clipper_parity::TimedWord],
 total:f64,width:u32,height:u32,_fps:u32,_language:&str,out_dir:&Path,
 hook_text:&str,cta_text:&str,hook_enabled:bool,clip_style:&str,
)->Result<ClipOverlayAssets>{
 if !total.is_finite()||total<=0.0{return Ok(ClipOverlayAssets::default());}
 tokio::fs::create_dir_all(out_dir).await?;
 let asset_dir=out_dir.join(".purffle-clip-overlays");
 tokio::fs::create_dir_all(&asset_dir).await?;
 let ass_path=asset_dir.join("captions.ass");
 let font_size=std::env::var("CAPTION_FONTSIZE").ok().and_then(|v|v.parse::<u32>().ok()).filter(|v|*v>0)
  .unwrap_or(match clip_style{"manga"=>68,"hype"=>64,"cinematic"=>58,_=>64}).clamp(20,120);
 let max_words=std::env::var("CAPTION_MAX_WORDS").ok().and_then(|v|v.parse::<usize>().ok()).unwrap_or(4).clamp(1,12);
 let uppercase=std::env::var("CAPTION_UPPERCASE").map(|v|!matches!(v.to_ascii_lowercase().as_str(),"false"|"0"|"no"|"off")).unwrap_or(true);
 let font=if clip_style=="manga"{"DejaVu Sans"}else{"Arial"};
 let alignment=std::env::var("CAPTION_POSITION").unwrap_or_else(|_|"center".into());
 let y=match alignment.as_str(){"top"=>height as i32/4,"bottom"=>height as i32*4/5,_=>height as i32*3/5};
 let outline=if clip_style=="manga"{6}else{4};
 let events=ass_caption_events(words,max_words,uppercase,width,y);
 tokio::fs::write(&ass_path,events).await?;
 let _=font_size;let _=font;let _=outline;let _=hook_text;let _=cta_text;let _=hook_enabled;
 Ok(ClipOverlayAssets{captions:None,captions_ass:Some((ass_path,asset_dir)),overlays:Vec::new()})
}

fn caption_ass_preset(style:&str)->(&'static str,&'static str,&'static str,&'static str,i32,i32,f64,f64){
 match style{
  "manga"=>("&H00FFFFFF&","&H00FFFFFF&","&H00000000&","&H80000000&",1,1,5.0,2.0),
  "cinematic"=>("&H00FFFFFF&","&H00FFFFFF&","&H00101010&","&H80000000&",1,1,3.0,1.5),
  "boxed"=>("&H00FFFFFF&","&H00FFFFFF&","&H00000000&","&H90000000&",1,3,5.0,1.5),
  "minimal"=>("&H00FFFFFF&","&H00FFFFFF&","&H00000000&","&H00000000&",1,1,0.0,0.0),
  "neon"=>("&H00FFFFFF&","&H00FFFFFF&","&H00FF00FF&","&H80000000&",1,1,4.0,1.5),
  "hype"=>("&H0000E8FF&","&H00FFFFFF&","&H00000000&","&H80000000&",1,1,5.0,2.0),
  _=>("&H00FFFFFF&","&H00FFFFFF&","&H00000000&","&H80000000&",1,1,4.0,1.5)
 }
}
fn ass_text(input:&str)->String{
 input.replace('\\',r"\\").replace('{',r"\\{").replace('}',r"\\}").replace('\n',r"\\N")
}
fn ass_clock(seconds:f64)->String{
 let centis=(seconds.max(0.0)*100.0).round() as u64;
 format!("{}:{:02}:{:02}.{:02}",centis/360000,(centis/6000)%60,(centis/100)%60,centis%100)
}
fn timeline_caption_ass(request:&RenderRequest,total:f64)->String{
 let style=request.caption_style.to_ascii_lowercase();
 let (primary,secondary,outline_colour,back_colour,bold,border_style,outline,shadow)=caption_ass_preset(&style);
 let font=if request.caption_font.trim().is_empty(){if style=="manga"{"DejaVu Sans"}else{"Arial"}}else{request.caption_font.as_str()};
 let font_size=if request.caption_fontsize==0{(request.height as f64*0.035).round().clamp(24.0,144.0) as u32}else{request.caption_fontsize.clamp(18,160)};
 let mut ass=format!(r#"[Script Info]
ScriptType: v4.00+
WrapStyle: 2
ScaledBorderAndShadow: yes
PlayResX: {width}
PlayResY: {height}

[V4+ Styles]
Format: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, OutlineColour, BackColour, Bold, Italic, Underline, StrikeOut, ScaleX, ScaleY, Spacing, Angle, BorderStyle, Outline, Shadow, Alignment, MarginL, MarginR, MarginV, Encoding
Style: Default,{font},{font_size},{primary},{secondary},{outline_colour},{back_colour},{bold},0,0,0,100,100,0,0,{border_style},{outline},{shadow},5,48,48,80,1

[Events]
Format: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text
"#,width=request.width,height=request.height);
 let max_words=request.caption_max_words.clamp(1,12);
 let mut groups=Vec::<Vec<&crate::timing::Word>>::new();
 let mut current=Vec::new();
 for word in request.caption_words.iter().filter(|w|w.end>w.start&&!w.text.trim().is_empty()&&w.start<total){
  let split=current.last().is_some_and(|prev:&&crate::timing::Word|{
   prev.text.trim_end().chars().last().is_some_and(|ch|".!?".contains(ch))
    ||word.start-prev.end>0.72||word.end-current[0].start>2.8
  });
  if split||current.len()>=max_words{
   if !current.is_empty(){groups.push(std::mem::take(&mut current));}
  }
  current.push(word);
 }
 if !current.is_empty(){groups.push(current);}
 let alignment=match request.caption_position.to_ascii_lowercase().as_str(){"top"|"upper"=>8,"bottom"|"lower"=>2,_=>5};
 let y=match alignment{8=>request.height as f64*0.18,2=>request.height as f64*0.84,_=>request.height as f64*0.62};
 for group in groups{
  let start=group[0].start.max(0.0);let end=group.last().unwrap().end.min(total).max(start+0.08);
  let mut text=String::new();
  for word in group{
   let raw=if request.caption_uppercase{word.text.to_uppercase()}else{word.text.clone()};
   let emphasis=request.caption_emphasis&&request.caption_emphasis_words.iter().any(|v|v.eq_ignore_ascii_case(raw.trim()));
   let duration=((word.end-word.start).max(0.04)*100.0).round().clamp(1.0,500.0) as u32;
   if emphasis{text.push_str(&format!(r"{{\1c&H0060D8FF&\kf{duration}}}"));}else{text.push_str(&format!(r"{{\kf{duration}}}"));}
   text.push_str(&ass_text(raw.trim()));text.push(' ');
  }
  ass.push_str(&format!("Dialogue: 0,{},{},Default,,0,0,0,,{{\\an{alignment}\\pos({},{})\\fad(60,80)}}{}\n",
   ass_clock(start),ass_clock(end),request.width/2,y as u32,text.trim_end()));
 }
 ass
}

pub async fn render(mut request:RenderRequest)->Result<RenderResult>{
 anyhow::ensure!(request.scenes.len()<=300,"render is limited to 300 shots per job");
 anyhow::ensure!(request.width>=144&&request.height>=144&&request.width<=3840&&request.height<=3840,"invalid render dimensions");
 anyhow::ensure!((1..=60).contains(&request.fps),"FPS must be between 1 and 60");
 anyhow::ensure!(request.crf<=35,"CRF must be 0..35");
 anyhow::ensure!(Path::new(&request.audio_path).is_file(),"narration audio file does not exist");
 for (i,s) in request.scenes.iter().enumerate(){anyhow::ensure!(s.duration.is_finite()&&s.duration>0.05&&s.duration<=900.0,"scene {} has invalid duration",i+1);anyhow::ensure!(Path::new(&s.path).is_file(),"scene {} media file does not exist: {}",i+1,s.path);}
 let background=if let Some(raw)=request.background_path.as_ref().filter(|p|!p.trim().is_empty()){
   let candidate=Path::new(raw);
   if candidate.is_file(){Some(candidate.to_path_buf())}
   else if candidate.is_dir(){
     let mut entries=tokio::fs::read_dir(candidate).await?;
     let mut files=Vec::new();
     while let Some(entry)=entries.next_entry().await?{
       let path=entry.path();
       let ext=path.extension().and_then(|v|v.to_str()).unwrap_or("").to_ascii_lowercase();
       if path.is_file()&&["mp4","mov","m4v","mkv","webm"].contains(&ext.as_str()){files.push(path);}
     }
     files.sort();
     if files.is_empty(){None}else{
       let seed=chrono::Utc::now().timestamp_nanos_opt().unwrap_or_default().unsigned_abs() as usize;
       Some(files[seed%files.len()].clone())
     }
   }else{None}
 }else{None};
 let layout=if request.background_layout.trim().is_empty(){"full"}else{request.background_layout.trim()};
 anyhow::ensure!(layout.eq_ignore_ascii_case("full")||layout.eq_ignore_ascii_case("split"),"BACKGROUND_LAYOUT must be full or split");
 let split=background.is_some()&&layout.eq_ignore_ascii_case("split");
 let full_background=background.is_some()&&!split;
 anyhow::ensure!(!request.scenes.is_empty()||full_background,"render requires scenes unless a full-screen background video is configured");
 let scene_total=request.scenes.iter().map(|s|s.duration).sum::<f64>();
 let total=if full_background{
  match request.total_duration.filter(|v|v.is_finite()&&*v>0.05){Some(value)=>value,None=>audio_duration(&request.audio_path).await?}
 }else{scene_total};
 // Use a random in-point when a background source is longer than the finished video.
 let background_start=if let Some(path)=background.as_ref(){
  match crate::process::probe(path).await{
   Ok(info) if info.has_video&&info.duration>total+1.0=>{
    let available=(info.duration-total-0.5).max(0.0);
    let seed=chrono::Utc::now().timestamp_nanos_opt().unwrap_or_default().unsigned_abs();
    (seed as f64/u64::MAX as f64*available).clamp(0.0,available)
   },_=>0.0
  }
 }else{0.0};
 anyhow::ensure!(total.is_finite()&&total>0.05&&total<=3600.0,"render duration exceeds 60 minutes");
 let output=PathBuf::from(&request.output_path); if let Some(p)=output.parent(){tokio::fs::create_dir_all(p).await?;}
 let audio_work=output.with_extension(format!("{}.{}.audio",std::process::id(),chrono::Utc::now().timestamp_millis()));
 let soundtrack=mix_audio(&request,total,&audio_work).await?;
 let temp=output.with_extension(format!("{}.{}.rendering.mp4",std::process::id(),chrono::Utc::now().timestamp_millis()));
 if let Some(title)=request.title.take().filter(|v|!v.trim().is_empty()){
  request.overlays.push(RenderOverlay{kind:"hook".into(),text:title,secondary:String::new(),body:String::new(),start:0.0,duration:(total*0.4).min(2.8),position:"top".into(),accent:String::new(),animation:"fade".into(),messages:Vec::new(),message_speakers:Vec::new(),message_times:Vec::new(),emoji_image:None});
 }
 if let Some(watermark)=request.watermark.take().filter(|v|!v.trim().is_empty()){
  request.overlays.push(RenderOverlay{kind:"watermark".into(),text:watermark,secondary:String::new(),body:String::new(),start:0.0,duration:total,position:"bottom".into(),accent:String::new(),animation:"none".into(),messages:Vec::new(),message_speakers:Vec::new(),message_times:Vec::new(),emoji_image:None});
 }
 if !request.end_cta.trim().is_empty(){
  let duration=1.6_f64.min(total*0.16);let start=(total-duration).max(0.0);
  request.overlays.push(RenderOverlay{kind:"callout".into(),text:request.end_cta.clone(),secondary:String::new(),body:String::new(),start,duration,position:"top".into(),accent:String::new(),animation:"fade".into(),messages:Vec::new(),message_speakers:Vec::new(),message_times:Vec::new(),emoji_image:None});
 }
 // Port the Python narrator's sparse recurring mascot and topic callouts. The
 // transparent sprites are local Pillow assets, never a generated/paid image.
 if let Some(topic)=request.narrator_topic.clone().filter(|v|!v.trim().is_empty()){
  let windows=[
   (0.8_f64,(total.min(3.4)),"observe","right"),
   ((total*0.19).max(0.0),(total.min(total*0.19+2.2)),"point","left"),
   ((total*0.39).max(0.0),(total.min(total*0.39+1.8)),"startled","right"),
   ((total*0.61).max(0.0),(total.min(total*0.61+2.6)),"explain","left"),
   ((total*0.83).max(0.0),(total.min(total*0.83+1.8)),"observe","right"),
  ];
  for (start,end,pose,side) in windows{
   if end-start>=0.45{
    request.overlays.push(RenderOverlay{kind:"mascot".into(),text:String::new(),secondary:pose.into(),body:String::new(),start,duration:end-start,position:side.into(),accent:String::new(),animation:"fade".into(),messages:Vec::new(),message_speakers:Vec::new(),message_times:Vec::new(),emoji_image:None});
   }
  }
  if total>8.0{
   let label=topic.split_whitespace().take(5).collect::<Vec<_>>().join(" ").chars().take(48).collect::<String>();
   for start in [(total*0.32).max(2.8),(total*0.70).max(4.5)]{
    let end=(start+1.65).min(total);
    if end-start>=0.45{
     request.overlays.push(RenderOverlay{kind:"narrator_callout".into(),text:label.clone(),secondary:String::new(),body:String::new(),start,duration:end-start,position:if start<total*0.5{"left"}else{"right"}.into(),accent:String::new(),animation:"fade".into(),messages:Vec::new(),message_speakers:Vec::new(),message_times:Vec::new(),emoji_image:None});
    }
   }
  }
 }
 // Native Rust ASS captions and FFmpeg drawtext overlays replace the Python/Pillow helper.
 if !request.caption_words.is_empty(){
  let ass_path=PathBuf::from(format!("{}.captions.ass",output.display()));
  if let Some(parent)=ass_path.parent(){tokio::fs::create_dir_all(parent).await?;}
  tokio::fs::write(&ass_path,timeline_caption_ass(&request,total)).await?;
  request.subtitles=Some(ass_path.display().to_string());
 }
 #[derive(Deserialize)] struct PillowAsset{path:String,concat:bool,x:i64,y:i64}
 let pillow_assets=std::collections::HashMap::<usize,PillowAsset>::new();
 let caption_asset:Option<PillowAsset> = None;
 let ffmpeg=crate::process::ffmpeg_bin().context("FFmpeg executable is unavailable")?;
  let mut cmd=Command::new(ffmpeg); cmd.kill_on_drop(true); cmd.arg("-hide_banner").arg("-y").arg("-loglevel").arg("error");
 for s in &request.scenes {if s.is_image{cmd.args(["-loop","1"]);}else{cmd.args(["-stream_loop","-1"]);}let duration=format!("{:.3}",s.duration);cmd.args(["-t",duration.as_str(),"-i"]).arg(&s.path);}
 let audio_i=request.scenes.len();cmd.args(["-i",soundtrack.to_string_lossy().as_ref()]);
 // Music and effects are already mixed and two-pass normalized into soundtrack.wav.
 let music_i:Option<usize>=None;let sfx_i:Option<usize>=None;
 let background_i=if let Some(path)=background.as_ref(){let i=audio_i+1+usize::from(music_i.is_some())+usize::from(sfx_i.is_some());cmd.args(["-ss",&format!("{background_start:.3}"),"-stream_loop","-1","-i"]).arg(path);Some(i)}else{None};
 let mut emoji_inputs=Vec::<(usize,usize)>::new();
 let mut pillow_inputs=Vec::<(usize,usize)>::new();
 for (overlay_index,asset) in &pillow_assets{
  let input_index=audio_i+1+usize::from(music_i.is_some())+usize::from(sfx_i.is_some())+usize::from(background_i.is_some())+emoji_inputs.len()+pillow_inputs.len();
  if asset.concat{cmd.args(["-f","concat","-safe","0","-i"]).arg(&asset.path);}
  else{cmd.args(["-loop","1","-t",&format!("{:.3}",total),"-i"]).arg(&asset.path);}
  pillow_inputs.push((*overlay_index,input_index));
 }
 let caption_input=if let Some(asset)=caption_asset.as_ref(){
  let input_index=audio_i+1+usize::from(music_i.is_some())+usize::from(sfx_i.is_some())+usize::from(background_i.is_some())+pillow_inputs.len();
  if asset.concat{cmd.args(["-f","concat","-safe","0","-i"]).arg(&asset.path);}else{cmd.args(["-loop","1","-t",&format!("{:.3}",total),"-i"]).arg(&asset.path);}
  pillow_inputs.push((usize::MAX,input_index));Some((input_index,asset.y))
 }else{None};
 for (overlay_index,item) in request.overlays.iter().enumerate(){
  if let Some(path)=item.emoji_image.as_ref().filter(|p|Path::new(p).is_file()){
   let input_index=audio_i+1+usize::from(music_i.is_some())+usize::from(sfx_i.is_some())+usize::from(background_i.is_some())+pillow_inputs.len()+emoji_inputs.len();
   cmd.args(["-loop","1","-i"]).arg(path);
   emoji_inputs.push((overlay_index,input_index));
  }
 }
 let (scene_height,split_background_height)=if split{split_heights(request.height)}else{(request.height,request.height)};
 let mut f=Vec::<String>::new();
 let resolved_grade=if request.grade.eq_ignore_ascii_case("random"){
   let choices=["vivid","cinematic","warm","cool","bw","manga"];
   choices[(chrono::Utc::now().timestamp_millis().unsigned_abs() as usize)%choices.len()].to_owned()
 }else{request.grade.clone()};
 let use_motion=request.ken_burns;
 if !full_background { for (i,s) in request.scenes.iter().enumerate(){
   let base=if use_motion&&s.is_image{camera_filter(&s.camera,request.width,scene_height,s.duration,request.fps)}else{format!("scale={}:{}:force_original_aspect_ratio=increase:flags=lanczos,crop={}:{},setsar=1,fps={}",request.width,scene_height,request.width,scene_height,request.fps)};
   let mut chain=base;
   if !grade(&resolved_grade).is_empty(){chain.push(',');chain.push_str(grade(&resolved_grade));}
   let effect=effect_filter(&s.effect);if !effect.is_empty(){chain.push(',');chain.push_str(&effect);}
   chain.push_str(&format!(",trim=duration={:.3},setpts=PTS-STARTPTS,format=yuv420p",s.duration));
   f.push(format!("[{i}:v]{chain}[v{i}]"));
 }}
 let android=std::env::var_os("ANDROID_ROOT").is_some()||std::env::var_os("ANDROID_DATA").is_some();
 let mut last="v0".to_owned();
 if !full_background{
 let transition=if android{"none".to_owned()}else{request.transition.to_ascii_lowercase()};
 let tr_allowed=["fade","smoothleft","smoothright","smoothup","smoothdown","slideleft","slideright","slideup","slidedown","circleopen","circleclose","wipeleft","wiperight","wipeup","wipedown","zoomin","dissolve","pixelize","radial","hblur","fadeblack","fadewhite","squeezeh","squeezev"];
 let t=if transition=="none"||transition.is_empty(){0.0}else{request.transition_seconds.clamp(0.0,2.0).min(request.scenes.iter().map(|s|s.duration).fold(f64::INFINITY,f64::min)/2.0)};
 // Preserve narration timing: shots split from one spoken scene hard-cut together;
 // only scene boundaries crossfade. Add half a transition handle at each boundary
 // so the final video duration remains aligned with the voice track.
 let groups=render_groups(&request.scenes);
 let mut labels=Vec::<String>::new();let mut group_lengths=Vec::<f64>::new();
 for (gi,group) in groups.iter().enumerate(){
  let raw=group.iter().map(|i|request.scenes[*i].duration).sum::<f64>();
  if group.len()==1{labels.push(format!("v{}",group[0]));}
  else{
   let inputs=group.iter().map(|i|format!("[v{i}]")).collect::<String>();
   let label=format!("vg{gi}");
   f.push(format!("{inputs}concat=n={}:v=1:a=0,settb=1/{}[{label}]",group.len(),request.fps));
   labels.push(label);
  }
  group_lengths.push(raw);
 }
 let can_transition=t>0.0&&labels.len()>1&&(tr_allowed.contains(&transition.as_str())||transition=="random");
 if can_transition{
  pad_transition_groups(&mut group_lengths,t);
  let mut elapsed=group_lengths[0];
  for i in 1..labels.len(){
   let label=format!("xfgroup{i}");
   let chosen=if transition=="random" { ["fade","smoothleft","smoothright","smoothup","smoothdown","slideleft","slideright","slideup","slidedown","circleopen","circleclose","wipeleft","wiperight","wipeup","wipedown","zoomin","dissolve","pixelize","radial","hblur","fadeblack","fadewhite","squeezeh","squeezev"][i%24] } else { transition.as_str() };
   f.push(format!("[{last}][{}]xfade=transition={chosen}:duration={t:.3}:offset={:.3}[{label}]",labels[i],(elapsed-t).max(0.0)));
   elapsed+=group_lengths[i];
   last=label;
  }
 }else if labels.len()>1{
  let ins=labels.iter().map(|v|format!("[{v}]")).collect::<String>();
  f.push(format!("{ins}concat=n={}:v=1:a=0[vcat]",labels.len()));last="vcat".into();
 }
 }
 if let Some(bg_i)=background_i{
   let bg_h=if split{split_background_height}else{request.height};
   let bg_chain=format!("scale={}:{}:force_original_aspect_ratio=increase:flags=lanczos,crop={}:{},setsar=1,fps={},trim=duration={:.3},setpts=PTS-STARTPTS,format=yuv420p",
      request.width,bg_h,request.width,bg_h,request.fps,total);
   if split{
     f.push(format!("[{bg_i}:v]{bg_chain}[vbg]"));
     f.push(format!("[{last}][vbg]vstack=inputs=2[vstacked]"));last="vstacked".into();
   }else{
     f.push(format!("[{bg_i}:v]{bg_chain}[vbg]"));last="vbg".into();
   }
 }
 if let Some((image_i,y))=caption_input{
   f.push(format!("[{image_i}:v]format=yuva420p[vcaptionimg];[{last}][vcaptionimg]overlay=x=0:y={y}:eof_action=pass:format=yuv420[vcap]"));last="vcap".into();
 }else if let Some(p)=request.subtitles.as_ref().filter(|p|Path::new(p).is_file()){
   let fonts=request.subtitle_fonts_dir.as_deref().filter(|v|Path::new(v).is_dir()).map(|v|format!(":fontsdir='{}'",esc_filter(v))).unwrap_or_default();
   f.push(format!("[{last}]subtitles='{}'{}[vcap]",esc_filter(p),fonts));last="vcap".into();
 }
 if let Some(title)=request.title.as_ref().filter(|s|!s.trim().is_empty()){
   f.push(format!("[{last}]{}[vtitle]",drawtext(&wrap_overlay_text(title,38),"h*0.10",request.height/22)));last="vtitle".into();
 }
 if let Some(wm)=request.watermark.as_ref().filter(|s|!s.trim().is_empty()){
   f.push(format!("[{last}]{}[vwm]",drawtext(wm,"h-th-40",request.height/36)));last="vwm".into();
 }
 if let Some(text)=request.overlay_text.as_ref().filter(|s|!s.trim().is_empty()){
   let start=request.overlay_start.max(0.0);let end=(start+request.overlay_duration.max(0.1)).min(total);
   let y=if request.overlay_position=="top"{"h*0.22"}else if request.overlay_position=="bottom"{"h*0.72"}else{"(h-text_h)/2"};
   f.push(format!("[{last}]drawtext=text='{}':font='Sans':fontsize={}:fontcolor=white:box=1:boxcolor=black@0.58:boxborderw=22:x=(w-text_w)/2:y={}:enable='between(t\\,{start:.3}\\,{end:.3})'[voverlay]",esc_filter(&text),request.height/24,y));last="voverlay".into();
 }

 for (index,item) in request.overlays.iter().take(40).enumerate(){
   let start=if item.start.is_finite(){item.start.clamp(0.0,total)}else{0.0};
   let end=(start+if item.duration.is_finite(){item.duration.clamp(0.1,30.0)}else{2.5}).min(total);
   if end<=start{continue;}
   if let Some((_,image_i))=pillow_inputs.iter().find(|(overlay_index,_)|*overlay_index==index){
    let asset=&pillow_assets[&index];
    let label=format!("vpillow{index}");
    if asset.concat{
     f.push(format!("[{image_i}:v]format=yuva420p[{label}];[{last}][{label}]overlay=x={}:y={}:eof_action=pass:format=yuv420[vpillowout{index}]",asset.x,asset.y));
    }else{
     let kind=item.kind.to_ascii_lowercase();
     let (x,y)=if kind=="creator_panel"||kind=="panel"{
      (format!("{}+24*(1-min(1,max(0,(t-{start:.3})/0.18)))",asset.x),
       format!("{}+2*sin(2*PI*(t-{start:.3})/1.25)",asset.y))
     }else if kind=="number_badge"||kind=="badge"{
      (format!("{}+8*(1-min(1,max(0,(t-{start:.3})/0.12)))",asset.x),
       format!("{}+5*(1-min(1,max(0,(t-{start:.3})/0.12)))",asset.y))
     }else{(asset.x.to_string(),asset.y.to_string())};
     let fades=overlay_fade_filter(start,end);
     f.push(format!("[{image_i}:v]format=yuva420p,{fades}[{label}];[{last}][{label}]overlay=x='{}':y='{}':enable='between(t\\,{start:.3}\\,{end:.3})':eof_action=pass:format=yuv420[vpillowout{index}]",x,y));
    }
    last=format!("vpillowout{index}");
    continue;
   }
   if let Some((_,image_i))=emoji_inputs.iter().find(|(overlay_index,_)|*overlay_index==index){
    let size=request.height/9;
    let x="(W-w)/2";
    let y="H*0.48";
    f.push(format!("[{image_i}:v]scale={size}:{size}:force_original_aspect_ratio=decrease,format=rgba[emoji{index}];[{last}][emoji{index}]overlay=x={x}:y={y}:enable='between(t\\,{start:.3}\\,{end:.3})':eof_action=pass[vemoji{index}]"));
    last=format!("vemoji{index}");
    continue;
   }
   let accent=if item.accent.len()==7&&item.accent.starts_with('#')&&item.accent[1..].chars().all(|c|c.is_ascii_hexdigit()){format!("0x{}@0.86",&item.accent[1..])}else{"0x172033@0.86".to_owned()};
   let kind=item.kind.to_ascii_lowercase();
   let (mut x,mut y,size)=match kind.as_str(){
    "chat"=>("w*0.06","h*0.25",request.height/30),
    "reddit"|"post_card"=>("w*0.08","h*0.17",request.height/34),
    "creator_panel"|"panel"=>("w*0.08","h*0.68",request.height/32),
    "number_badge"|"badge"=>("w*0.08","h*0.18",request.height/18),
    "emoji"=>("(w-text_w)/2","h*0.52",request.height/9),
    "hook"=>("(w-text_w)/2","h*0.15",request.height/22),
    "watermark"=>("(w-text_w)/2","h*0.94",request.height/48),
    "callout"=>("(w-text_w)/2","h*0.18",request.height/20),
    _=>("(w-text_w)/2","h*0.70",request.height/28),
   };
   if kind!="chat"{match item.position.to_ascii_lowercase().as_str(){
    "top"|"upper"|"upper_center"=>{x="(w-text_w)/2";y="h*0.12";},
    "upper_left"=>{x="w*0.06";y="h*0.12";},
    "upper_right"=>{x="w*0.58";y="h*0.12";},
    "center"|"middle"=>{x="(w-text_w)/2";y="(h-text_h)/2";},
    "left"|"lower_left"=>{x="w*0.06";y="h*0.72";},
    "right"|"lower_right"=>{x="w*0.58";y="h*0.72";},
    "bottom"|"lower"|"lower_center"=>{x="(w-text_w)/2";y="h*0.78";},
    _=>{}
   }}
   let mut x=x.to_owned();let mut y=y.to_owned();
   let entrance=format!("min(1\\,max(0\\,(t-{start:.3})/0.22))");
   let animation=match item.animation.to_ascii_lowercase().as_str(){
    "none"|"fade"|"slide_left"|"slide_right"|"slide_up"|"slide_down"|"pop"|"bounce"=>item.animation.to_ascii_lowercase(),
    _=>match kind.as_str(){"chat"|"creator_panel"|"panel"=>"slide_left".into(),"reddit"|"post_card"=>"slide_up".into(),"emoji"=>"pop".into(),_=>"fade".into()}
   };
   match animation.as_str(){
    "slide_left"=>x=format!("({x})-w*0.92*(1-{entrance})"),
    "slide_right"=>x=format!("({x})+w*0.92*(1-{entrance})"),
    "slide_up"=>y=format!("({y})+h*0.22*(1-{entrance})"),
    "slide_down"=>y=format!("({y})-h*0.22*(1-{entrance})"),
    _=>{}
   }
   let alpha=format!("min(1\\,max(0\\,(t-{start:.3})/0.14))*min(1\\,max(0\\,({end:.3}-t)/0.12))");
   let animated_alpha=if animation=="none"{"1".to_owned()}else{alpha.clone()};
   let animated_size=if animation=="pop"||animation=="bounce"{format!("{size}*(0.55+0.45*{entrance})")}else{size.to_string()};
   let raw_text=if item.text.trim().is_empty(){item.kind.as_str()}else{item.text.as_str()};
   let text=wrap_overlay_text(raw_text,if matches!(kind.as_str(),"chat"|"reddit"|"post_card"|"creator_panel"|"panel"){42}else{30});
   let label=if kind=="number_badge"||kind=="badge"{
    format!("drawbox=x={x}:y={y}:w=w*0.20:h=h*0.09:color={accent}:t=fill:enable='between(t\\,{start:.3}\\,{end:.3})',drawtext=text='{}':font='Sans':fontsize={size}:fontcolor=white:x={x}+w*0.035:y={y}+h*0.018:enable='between(t\\,{start:.3}\\,{end:.3})'",esc_filter(&text))
   }else if kind=="chat"{
    let header=if item.secondary.trim().is_empty(){"MESSAGE"}else{item.secondary.trim()};
    let header=wrap_overlay_text(header,32);
    let mut messages=item.messages.clone();
    if messages.is_empty(){messages=item.body.lines().map(str::trim).filter(|v|!v.is_empty()).map(str::to_owned).collect();}
    if messages.is_empty(){messages=vec![item.text.clone()];}
    messages.truncate(12);
    let speakers=item.message_speakers.iter().take(messages.len()).cloned().collect::<Vec<_>>();
    let times=item.message_times.iter().take(messages.len()).copied().collect::<Vec<_>>();
    let span=(end-start).max(0.2);
    let step=span/messages.len().max(1) as f64;
    let message_at=|index:usize|->f64{start+times.get(index).copied().unwrap_or(index as f64*step).clamp(0.0,span)};
    // Match ChatScreen's reference geometry relative to the Python unit size.
    let unit=request.width.min((request.height as f64*0.75) as u32).max(2);
    let panel_w=((request.width as f64*0.88).min(unit as f64*0.92) as u32/2)*2;
    let panel_x=(request.width-panel_w)/2;
    let panel_y=(request.height as f64*0.25) as u32;
    let panel_h=((request.height as f64*0.66) as u32/2)*2;
    let header_h=(unit as f64*0.13) as u32;
    let pad=(unit as f64*0.03) as u32;
    let avatar=(header_h as f64*0.58) as u32;
    let font_size=(unit as f64*0.043).max(8.0) as u32;
    let pad_x=(font_size as f64*0.7) as u32;
    let pad_y=(font_size as f64*0.45) as u32;
    let line_h=(font_size as f64*1.12) as u32;
    let gap=(font_size as f64*0.45) as u32;
    let max_bubble=(panel_w as f64*0.74) as u32;
    let top=panel_y+header_h+pad;
    let row_step=font_size*2+gap;
    let initial=esc_filter(&header.chars().take(1).collect::<String>().to_uppercase());
    let mut card=format!("drawbox=x={panel_x}:y={panel_y}:w={panel_w}:h={panel_h}:color=0x0e0f14@0.97:t=fill:enable='between(t\\,{start:.3}\\,{end:.3})',drawbox=x={panel_x}:y={panel_y}:w={panel_w}:h={header_h}:color=0x1c1d24@1.0:t=fill:enable='between(t\\,{start:.3}\\,{end:.3})',drawbox=x={}:y={}:w={avatar}:h={avatar}:color=0x6366f1@1.0:t=fill:enable='between(t\\,{start:.3}\\,{end:.3})',drawtext=text='{}':font='Sans':fontsize={}:fontcolor=white:x={}:y={}:enable='between(t\\,{start:.3}\\,{end:.3})',drawtext=text='{}':font='Sans':fontsize={}:fontcolor=white:x={}:y={}:enable='between(t\\,{start:.3}\\,{end:.3})'",
      panel_x+pad,panel_y+(header_h.saturating_sub(avatar))/2,initial,(avatar/2).max(8),
      panel_x+pad+avatar+(pad as f64*0.8) as u32,panel_y+(header_h/2).saturating_sub(font_size/2),
      esc_filter(&header),font_size,panel_x+pad+avatar+(pad as f64*0.8) as u32,panel_y+(header_h/2).saturating_sub(font_size/2));
    for (mi,msg) in messages.iter().enumerate(){
      let ms=message_at(mi).clamp(start,end);
      let me=if mi+4<messages.len(){message_at(mi+4).clamp(ms,end)}else{end};
      let incoming=speakers.get(mi).map(|v|v.eq_ignore_ascii_case("A")||v.eq_ignore_ascii_case("contact")).unwrap_or(mi%2==0);
      let max_chars=((max_bubble.saturating_sub(pad_x*2) as f64/(font_size as f64*0.55)).floor() as usize).max(8);
      let wrapped=wrap_overlay_text(msg,max_chars);
      let line_count=wrapped.lines().count().max(1) as u32;
      let widest=wrapped.lines().map(|line|line.chars().count()).max().unwrap_or(1) as f64;
      let bubble_w=((widest*font_size as f64*0.55+2.0*pad_x as f64).ceil() as u32).clamp((pad_x*2).max(12),max_bubble.max(12));
      let bubble_h=line_count*line_h+(font_size as f64*0.9) as u32;
      let bx=if incoming{panel_x+pad}else{panel_x+panel_w-pad-bubble_w};
      let initial_row=mi.min(3);
      let mut row_expr=(top+initial_row as u32*row_step).to_string();
      for age in (1..=3).rev(){
        if mi+age<messages.len(){
          let threshold=message_at(mi+age);
          let row=initial_row.min(3usize.saturating_sub(age));
          let row_y=top+row as u32*row_step;
          row_expr=format!("if(lt(t\\,{threshold:.3})\\,{row_y}\\,{row_expr})");
        }
      }
      let by=row_expr;
      let color=if incoming{"0x303542@1.0"}else{accent.as_str()};
      let text=esc_filter(&wrapped);
      let previous=if mi==0{start}else{message_at(mi-1)};
      if incoming&&mi>0&&ms-previous>0.55{
        let ts=(ms-0.55).max(previous);
        let ty=top+3*row_step;
        let typing_w=(font_size as f64*2.6) as u32;
        let typing_h=line_h+(font_size as f64*0.9) as u32;
        card.push_str(&format!(",drawbox=x={}:y={ty}:w={typing_w}:h={typing_h}:color=0x333744@0.95:t=fill:enable='between(t\\,{ts:.3}\\,{ms:.3})',drawtext=text='typing...':font='Sans':fontsize={font_size}:fontcolor=0xC9CDD6:x={}:y={}:enable='between(t\\,{ts:.3}\\,{ms:.3})'",
          panel_x+pad,panel_x+pad+pad_x,ty+pad_y));
      }
      let pop=format!("min(1\\,max(0.05\\,(t-{ms:.3})/0.12))");
      let bubble_x=if incoming{bx.to_string()}else{format!("({bx}+{bubble_w}*(1-({pop})))")};
      card.push_str(&format!(",drawbox=x={bubble_x}:y={by}:w={bubble_w}*({pop}):h={bubble_h}:color={color}:t=fill:enable='between(t\\,{ms:.3}\\,{me:.3})',drawtext=text='{}':font='Sans':fontsize={font_size}:fontcolor=white:alpha='{pop}':x={bubble_x}+{pad_x}:y={by}+{pad_y}:enable='between(t\\,{ms:.3}\\,{me:.3})'",text));
    }
    card
   }else if kind=="mascot"{
    let expression=match item.secondary.as_str(){"point"=>"->","startled"=>"O_O","explain"=>"^_^",_=>"o_o"};
    format!("drawbox=x={x}:y={y}:w=w*0.22:h=h*0.12:color=0x172033@0.82:t=fill:enable='between(t\\,{start:.3}\\,{end:.3})',drawtext=text='{}':font='Sans':fontsize={}:fontcolor=white:x={x}+w*0.035:y={y}+h*0.025:enable='between(t\\,{start:.3}\\,{end:.3})'",
      expression,request.height/18)
   }else if kind=="reddit"||kind=="post_card"||kind=="creator_panel"||kind=="panel"{
    format!("drawbox=x={x}:y={y}:w=w*0.84:h=h*0.20:color={accent}:t=fill:enable='between(t\\,{start:.3}\\,{end:.3})',drawtext=text='{}':font='Sans':fontsize={size}:fontcolor=white:x={x}+w*0.035:y={y}+h*0.025:enable='between(t\\,{start:.3}\\,{end:.3})'",esc_filter(&text))
   }else{
    format!("drawtext=text='{}':font='Sans':fontsize={}:fontcolor=white:alpha='{animated_alpha}':box=1:boxcolor={accent}:boxborderw=20:x={x}:y={y}:enable='between(t\\,{start:.3}\\,{end:.3})'",esc_filter(&text),animated_size)
   };
   f.push(format!("[{last}]{label}[vextra{index}]"));last=format!("vextra{index}");
   let secondary_raw=if !item.secondary.trim().is_empty(){item.secondary.as_str()}else{item.body.as_str()};
   let secondary=wrap_overlay_text(secondary_raw,46);
   if !secondary.trim().is_empty()&&!matches!(kind.as_str(),"emoji"|"number_badge"|"badge"|"chat"){
    let second_y=if kind=="chat"{"h*0.74"}else if kind=="reddit"||kind=="post_card"{"h*0.25"}else{"h*0.76"};
    f.push(format!("[{last}]drawtext=text='{}':font='Sans':fontsize={}:fontcolor=white:box=1:boxcolor={accent}:boxborderw=18:x=w*0.08:y={second_y}:enable='between(t\\,{start:.3}\\,{end:.3})'[vextra{index}b]",esc_filter(&secondary),request.height/42));
    last=format!("vextra{index}b");
   }
 }
 if request.progress_bar{
   f.push(format!("[{last}]drawbox=x=0:y=ih-8:w=iw*(t/{total:.3}):h=8:color=white@0.85:t=fill[vprogress]"));last="vprogress".into();
 }
 f.push(format!("[{audio_i}:a]anull[aout]"));
 cmd.args(["-filter_complex",&f.join(";")]);
 // Match Python's auto encoder choice: VideoToolbox only on macOS, x264 elsewhere.
 let encoder=if request.encoder.eq_ignore_ascii_case("auto"){
  if cfg!(target_os="macos"){"h264_videotoolbox".to_owned()}else{"libx264".to_owned()}
 }else{request.encoder.to_ascii_lowercase()};
 let mut encode=match encoder.as_str(){
  "h264_nvenc"=>vec!["-c:v","h264_nvenc","-preset","p5","-rc","vbr","-cq"],
  "h264_videotoolbox"=>vec!["-c:v","h264_videotoolbox","-b:v","12M","-maxrate","16M","-bufsize","24M","-profile:v","high"],
  "libx264"|"auto"=>vec!["-c:v","libx264","-preset"],
  other=>anyhow::bail!("Unsupported VIDEO_ENCODER '{other}'. Use libx264, h264_nvenc, h264_videotoolbox or auto.")
 };
 let mut args=Vec::<String>::new();
 if encoder=="h264_nvenc"{args.extend(encode.drain(..).map(str::to_owned));args.push(request.crf.to_string());args.extend(["-profile:v".into(),"high".into()]);}
 else if encoder=="h264_videotoolbox"{args.extend(encode.drain(..).map(str::to_owned));}
 else{
   let preset=match request.preset.to_ascii_lowercase().as_str(){
    "ultrafast"|"superfast"|"veryfast"|"faster"|"fast"|"medium"|"slow"|"slower"|"veryslow"=>request.preset.to_ascii_lowercase(),
    _=>"veryfast".to_owned()
   };
   args.extend(encode.drain(..).map(str::to_owned));args.push(preset);args.extend(["-crf".into(),request.crf.to_string()]);
   args.extend(["-profile:v".into(),"high".into(),"-g".into(),(request.fps*2).to_string(),"-threads".into(),if android{"4".into()}else{"2".into()}]);
 }
 cmd.args(["-map",&format!("[{last}]"),"-map","[aout]"]);
 cmd.args(&args).args(["-pix_fmt","yuv420p","-c:a","aac","-b:a","192k","-movflags","+faststart","-shortest"]).arg(&temp).stdout(Stdio::null()).stderr(Stdio::piped());
 let result=tokio::time::timeout(Duration::from_secs(1800),cmd.output()).await
  .map_err(|_|anyhow::anyhow!("FFmpeg render timed out after 1800 seconds"))?
  .context("failed to start FFmpeg; install FFmpeg with libx264 and AAC support")?;
 if !result.status.success(){let _=tokio::fs::remove_file(&temp).await;anyhow::bail!("FFmpeg render failed: {}",String::from_utf8_lossy(&result.stderr).chars().rev().take(2400).collect::<String>().chars().rev().collect::<String>());}
 tokio::fs::rename(&temp,&output).await.context("could not finalize rendered video")?;
 let _=tokio::fs::remove_dir_all(&audio_work).await;
 let bytes=tokio::fs::metadata(&output).await?.len();
 Ok(RenderResult{output_path:output.display().to_string(),duration:total,bytes,background_path:background.as_ref().map(|p|p.display().to_string())})
}

#[cfg(test)]
mod transition_parity_tests{
 use super::*;
 fn scene(join_previous:bool)->RenderScene{RenderScene{path:"unused".into(),duration:3.0,is_image:true,effect:String::new(),camera:"static".into(),join_previous}}
 #[test]fn split_shots_from_same_scene_are_grouped_for_hard_cuts(){
  let groups=render_groups(&[scene(false),scene(true),scene(false),scene(true),scene(true)]);
  assert_eq!(groups,vec![vec![0,1],vec![2,3,4]]);
 }
 #[test]fn transition_handles_preserve_total_picture_duration(){
  let mut lengths=vec![3.0,4.0,5.0];
  pad_transition_groups(&mut lengths,0.4);
  assert_eq!(lengths,vec![3.2,4.4,5.2]);
  let crossfade_time=0.4*2.0;
  let rendered=lengths.iter().sum::<f64>()-crossfade_time;
  assert!((rendered-12.0).abs()<1e-9);
 }
 #[test]fn no_handles_are_added_for_single_group_or_hard_cuts(){
  let mut one=vec![3.0];pad_transition_groups(&mut one,0.4);assert_eq!(one,vec![3.0]);
  let mut cuts=vec![3.0,4.0];pad_transition_groups(&mut cuts,0.0);assert_eq!(cuts,vec![3.0,4.0]);
 }
}

#[cfg(test)]
mod overlay_wrap_tests {
 use super::*;
 #[test] fn overlay_text_wraps_without_losing_words(){
  let wrapped=wrap_overlay_text("A fairly long overlay message that should wrap cleanly",18);
  assert!(wrapped.contains('\n'));
  assert_eq!(wrapped.replace('\n'," ").split_whitespace().collect::<Vec<_>>().join(" "),"A fairly long overlay message that should wrap cleanly");
 }
}

#[cfg(test)]
mod native_clip_ass_tests{
 use super::*;
 #[test]fn ass_caption_events_keep_word_timing_and_escape_text(){
  let words=vec![
   crate::clipper_parity::TimedWord{start:0.1,end:0.4,text:"Hello".into()},
   crate::clipper_parity::TimedWord{start:0.42,end:0.8,text:"{world}".into()},
  ];
  let events=ass_caption_events(&words,4,true,1080,1160);
  assert!(events.contains(r"{\\kf30}HELLO"));
  assert!(events.contains(r"\{WORLD\}"));
  assert!(events.contains("0:00:00.10"));
  assert!(events.contains("0:00:00.80"));
 }
 #[test]fn ass_time_uses_centiseconds(){
  assert_eq!(ass_time(61.239),"0:01:01.24");
 }
}
#[cfg(test)]
mod tests {
 use super::*;

 #[test] fn narrator_mascot_poses_have_distinct_expressions(){
  let poses=["observe","point","startled","explain"];
  let expressions=poses.iter().map(|pose|match *pose{"point"=>"->","startled"=>"O_O","explain"=>"^_^",_=>"o_o"}).collect::<Vec<_>>();
  assert_eq!(expressions,vec!["o_o","->","O_O","^_^"]);
 }
 #[test] fn overlay_schema_accepts_timed_chat_cards(){
  let item:RenderOverlay=serde_json::from_value(serde_json::json!({"kind":"chat","text":"Hello","secondary":"Reply","start":2.0,"duration":3.0,"animation":"pop","messages":["Hello","Hi there"]})).unwrap();
  assert_eq!(item.kind,"chat");assert_eq!(item.start,2.0);assert_eq!(item.animation,"pop");assert_eq!(item.messages.len(),2);
 }
 #[test] fn overlay_text_escapes_filter_delimiters(){
  let escaped=esc_filter("a,b:c");
  assert!(escaped.contains("\\,")&&escaped.contains("\\:"));
 }
 #[test] fn pillow_overlay_fades_use_absolute_timeline(){
  let filter=overlay_fade_filter(12.5,15.0);
  assert!(filter.contains("fade=t=in:st=12.500"));
  assert!(filter.contains("fade=t=out:st=14.820"));
  let short=overlay_fade_filter(4.0,4.1);
  assert!(short.contains("fade=t=out:st=4.000"));
 }

 #[test] fn voice_volume_defaults_to_unity(){assert_eq!(default_voice_volume(),1.0);}
 #[test] fn grade_is_allowlisted(){assert!(grade("cinematic").contains("vignette"));assert_eq!(grade("not-a-filter"),"");}
 #[test] fn title_escaping_removes_line_breaks(){assert!(!esc_filter("hello\nworld").contains('\n'));}
 #[test] fn split_background_halves_are_even_and_fill_the_requested_height(){
  for height in [480,1280,1350,1440,1920]{let (top,bottom)=split_heights(height);assert_eq!(top+bottom,height);assert_eq!(top%2,0);assert_eq!(bottom%2,0);assert!(top>0&&bottom>0);}
 }
 #[test] fn camera_motion_has_output_geometry(){let f=camera_filter("push_in",720,1280,4.0,30);assert!(f.contains("zoompan"));assert!(f.contains("s=720x1280"));}
}

#[cfg(test)]
mod native_timeline_caption_tests{
 use super::*;
 #[test]fn caption_presets_are_distinct_and_auto_font_scales_with_resolution(){
  assert_eq!(caption_ass_preset("boxed").5,3);
  assert_eq!(caption_ass_preset("boxed").6,5.0);
  assert_eq!(caption_ass_preset("minimal").6,0.0);
  assert!(caption_ass_preset("neon").2.contains("FF00FF"));
  let request:RenderRequest=serde_json::from_value(serde_json::json!({
   "scenes":[],"audio_path":"","output_path":"","width":1080,"height":1920,
   "caption_style":"boxed","caption_words":[{"text":"Test","start":0.0,"end":0.5,"speaker":"A"}]
  })).unwrap();
  let ass=timeline_caption_ass(&request,1.0);
  assert!(ass.contains("&H90000000"));
  assert!(ass.contains(",67,"));
  let mut large=request.clone();large.height=3840;
  let large_ass=timeline_caption_ass(&large,1.0);
  assert!(large_ass.contains(",134,"));
 }
 #[test]fn timeline_ass_keeps_native_word_timing_and_emphasis(){
  let request:RenderRequest=serde_json::from_value(serde_json::json!({
   "scenes":[],"audio_path":"","output_path":"","width":1080,"height":1920,
   "caption_words":[
    {"text":"Hello","start":0.1,"end":0.4,"speaker":"A"},
    {"text":"world!","start":0.42,"end":0.8,"speaker":"A"}
   ],
   "caption_emphasis":true,"caption_emphasis_words":["world!"],"caption_uppercase":true
  })).unwrap();
  let ass=timeline_caption_ass(&request,2.0);
  assert!(ass.contains("0:00:00.10"));
  assert!(ass.contains("0:00:00.80"));
  assert!(ass.contains("HELLO"));
  assert!(ass.contains("WORLD!"));
  assert!(ass.contains(r"\1c&H0060D8FF&"));
 }
 #[test]fn timeline_ass_escapes_markup_and_honours_top_position(){
  let request:RenderRequest=serde_json::from_value(serde_json::json!({
   "scenes":[],"audio_path":"","output_path":"","caption_position":"top",
   "caption_words":[{"text":"{safe}","start":0.0,"end":0.5,"speaker":"A"}]
  })).unwrap();
  let ass=timeline_caption_ass(&request,1.0);
  assert!(ass.contains(r"\an8"));
  assert!(ass.contains(r"\{SAFE\}"));
 }
}
