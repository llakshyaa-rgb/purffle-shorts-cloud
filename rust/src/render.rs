//! FFmpeg-based native video assembly. Scene media is normalized before concatenation,
//! narration is mapped as the primary audio track, and output is written atomically.
use anyhow::{Context,Result};
use serde::{Deserialize,Serialize};
use std::{path::{Path,PathBuf},process::Stdio};
use tokio::process::Command;

#[derive(Clone,Debug,Deserialize)]
pub struct RenderScene { pub path:String, pub duration:f64, #[serde(default)] pub is_image:bool }
#[derive(Clone,Debug,Deserialize)]
pub struct RenderRequest {
    pub scenes:Vec<RenderScene>,pub audio_path:String,pub output_path:String,
    #[serde(default="default_width")]pub width:u32,#[serde(default="default_height")]pub height:u32,
    #[serde(default="default_fps")]pub fps:u32,#[serde(default="default_crf")]pub crf:u32,
    #[serde(default)]pub subtitles:Option<String>,#[serde(default)]pub music_path:Option<String>,
    #[serde(default)]pub music_volume:f32,
}
fn default_width()->u32{1080} fn default_height()->u32{1920} fn default_fps()->u32{30} fn default_crf()->u32{21}
#[derive(Clone,Debug,Serialize)]
pub struct RenderResult { pub output_path:String,pub duration:f64,pub bytes:u64 }

pub async fn render(request:RenderRequest)->Result<RenderResult>{
    anyhow::ensure!(!request.scenes.is_empty(),"render requires at least one scene");
    anyhow::ensure!(request.width>=144&&request.height>=144,"render dimensions are too small");
    anyhow::ensure!((1..=60).contains(&request.fps),"FPS must be between 1 and 60");
    anyhow::ensure!(Path::new(&request.audio_path).is_file(),"narration audio file does not exist");
    for (i,s) in request.scenes.iter().enumerate(){
        anyhow::ensure!(s.duration.is_finite()&&s.duration>0.05,"scene {} has invalid duration",i+1);
        anyhow::ensure!(Path::new(&s.path).is_file(),"scene {} media file does not exist: {}",i+1,s.path);
    }
    let output=PathBuf::from(&request.output_path);
    if let Some(parent)=output.parent(){tokio::fs::create_dir_all(parent).await?;}
    let temp=output.with_extension(format!("{}.rendering.mp4",std::process::id()));
    let mut cmd=Command::new("ffmpeg");
    cmd.arg("-y");
    for scene in &request.scenes{
        if scene.is_image{cmd.args(["-loop","1"]);}
        else{cmd.args(["-stream_loop","-1"]);}
        cmd.args(["-t",&format!("{:.3}",scene.duration),"-i"]).arg(&scene.path);
    }
    let audio_index=request.scenes.len();
    cmd.args(["-i",&request.audio_path]);
    let music_index=if let Some(music)=request.music_path.as_ref().filter(|p|Path::new(p).is_file()){
        let index=audio_index+1;cmd.args(["-stream_loop","-1","-i",music]);Some(index)
    }else{None};
    let mut filters=Vec::new();
    for (i,scene) in request.scenes.iter().enumerate(){
        filters.push(format!("[{i}:v]scale={}:{}:force_original_aspect_ratio=increase,crop={}:{},setsar=1,fps={},trim=duration={:.3},setpts=PTS-STARTPTS[v{i}]",
            request.width,request.height,request.width,request.height,request.fps,scene.duration));
    }
    let inputs=(0..request.scenes.len()).map(|i|format!("[v{i}]")).collect::<String>();
    filters.push(format!("{inputs}concat=n={}:v=1:a=0[vout]",request.scenes.len()));
    if let Some(subs)=request.subtitles.as_ref().filter(|p|Path::new(p).is_file()){
        filters.push(format!("[vout]subtitles='{}'[vfinal]",subs.replace("'","\\'")));
    }
    if let Some(index)=music_index{
        filters.push(format!("[{index}:a]volume={:.3},aloop=loop=-1:size=2e+09[music]",request.music_volume.clamp(0.0,2.0)));
        filters.push(format!("[{audio_index}:a][music]amix=inputs=2:duration=first:dropout_transition=2[aout]"));
    }
    cmd.args(["-filter_complex",&filters.join(";")]);
    cmd.args(["-map",if request.subtitles.as_ref().is_some_and(|p|Path::new(p).is_file()){"[vfinal]"}else{"[vout]"}]);
    let audio_map=if music_index.is_some(){"[aout]".to_owned()}else{format!("{audio_index}:a:0")};
    cmd.args(["-map",audio_map.as_str()]);
    cmd.args(["-c:v","libx264","-preset","veryfast","-crf",&request.crf.min(35).to_string(),"-pix_fmt","yuv420p","-c:a","aac","-b:a","192k","-movflags","+faststart","-shortest"])
        .arg(&temp).stdout(Stdio::null()).stderr(Stdio::piped());
    let output_result=cmd.output().await.context("failed to start FFmpeg; install FFmpeg with libx264 and AAC support")?;
    if !output_result.status.success() {
        let _=tokio::fs::remove_file(&temp).await;
        anyhow::bail!("FFmpeg render failed: {}",String::from_utf8_lossy(&output_result.stderr).chars().rev().take(1800).collect::<String>().chars().rev().collect::<String>());
    }
    tokio::fs::rename(&temp,&output).await.context("could not finalize rendered video")?;
    let metadata=tokio::fs::metadata(&output).await?;
    let duration=request.scenes.iter().map(|s|s.duration).sum();
    Ok(RenderResult{output_path:output.display().to_string(),duration,bytes:metadata.len()})
}
