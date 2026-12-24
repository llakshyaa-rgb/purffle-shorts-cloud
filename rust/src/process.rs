//! FFmpeg/process compatibility layer. Mirrors the Python ffmpeg helpers while
//! keeping subprocess I/O asynchronous and cancellation/timeout aware.
use anyhow::{anyhow, bail, Context, Result};
use serde_json::Value;
use std::{
    collections::HashSet,
    ffi::OsStr,
    path::{Path, PathBuf},
    process::Stdio,
    sync::{Mutex, OnceLock},
    time::Duration,
};
use tokio::{io::{AsyncBufReadExt, BufReader}, process::{Child, Command}, time::timeout};

#[derive(Debug, Clone)]
pub struct ProcessOutput { pub code: Option<i32>, pub stdout: Vec<u8>, pub stderr: Vec<u8> }

static ACTIVE: OnceLock<Mutex<HashSet<u32>>> = OnceLock::new();
fn active() -> &'static Mutex<HashSet<u32>> { ACTIVE.get_or_init(|| Mutex::new(HashSet::new())) }

fn register(child: &Child) { if let Some(pid)=child.id(){active().lock().unwrap_or_else(|e|e.into_inner()).insert(pid);} }
fn unregister(pid: Option<u32>) { if let Some(pid)=pid {active().lock().unwrap_or_else(|e|e.into_inner()).remove(&pid);} }

fn resolve_binary(env_key:&str, fallback:&str)->Result<PathBuf>{
    if let Some(value)=std::env::var_os(env_key).filter(|v|!v.is_empty()){
        let path=PathBuf::from(value);
        if path.is_file(){return Ok(path);}
        bail!("{env_key} points to a missing file: {}",path.display());
    }
    if let Some(path)=find_on_path(fallback){return Ok(path);}
    bail!("{fallback} was not found on PATH; install FFmpeg or configure {env_key}")
}
fn find_on_path(name:&str)->Option<PathBuf>{
    let path=std::env::var_os("PATH")?;
    #[cfg(windows)] let names=vec![name.to_owned(),format!("{name}.exe")];
    #[cfg(not(windows))] let names=vec![name.to_owned()];
    for dir in std::env::split_paths(&path){for candidate in &names{let p=dir.join(candidate);if p.is_file(){return Some(p);}}}
    None
}
pub fn ffmpeg_bin()->Result<PathBuf>{resolve_binary("FFMPEG_BINARY","ffmpeg")}
pub fn ffprobe_bin()->Result<Option<PathBuf>>{
    if let Some(path)=find_on_path("ffprobe"){return Ok(Some(path));}
    let ff=ffmpeg_bin()?;
    let name=ff.file_name().and_then(OsStr::to_str).unwrap_or("ffmpeg");
    let probe=ff.with_file_name(name.replacen("ffmpeg","ffprobe",1));
    Ok(probe.is_file().then_some(probe))
}
pub async fn version()->Result<String>{
    let out=run(ffmpeg_bin()?.to_string_lossy().as_ref(),["-hide_banner","-version"],None,20).await?;
    let text=String::from_utf8_lossy(&out.stdout);
    Ok(text.lines().next().and_then(|line|line.split_whitespace().nth(2)).unwrap_or("unknown").to_owned())
}
async fn listing(kind:&str)->Result<String>{
    let arg=format!("-{kind}");
    let out=run(ffmpeg_bin()?.to_string_lossy().as_ref(),["-hide_banner",arg.as_str()],None,60).await?;
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}
pub async fn has_filter(name:&str)->Result<bool>{
    let text=listing("filters").await?;
    Ok(text.lines().any(|line|listing_name(line,name)))
}
pub async fn has_encoder(name:&str)->Result<bool>{
    let text=listing("encoders").await?;
    Ok(text.lines().any(|line|listing_name(line,name)))
}
fn listing_name(line:&str,name:&str)->bool{
    let mut fields=line.split_whitespace();
    let _flags=fields.next();
    fields.next()==Some(name)
}

/// Stop all currently tracked child processes. FFmpeg invocations use their own
/// process group on Unix, so descendants are terminated together.
pub async fn kill_all()->usize{
    let ids:Vec<u32>=active().lock().unwrap_or_else(|e|e.into_inner()).iter().copied().collect();
    for pid in &ids { terminate_pid(*pid).await; }
    ids.len()
}
async fn terminate_pid(pid:u32){
    #[cfg(unix)] {
        let _=tokio::process::Command::new("kill").args(["-TERM","--",&format!("-{pid}")]).status().await;
        tokio::time::sleep(Duration::from_millis(350)).await;
        let _=tokio::process::Command::new("kill").args(["-KILL","--",&format!("-{pid}")]).status().await;
    }
    #[cfg(not(unix))] {
        let _=tokio::process::Command::new("taskkill").args(["/PID",&pid.to_string(),"/T","/F"]).status().await;
    }
}

pub async fn run<I,S>(program:&str,args:I,working_dir:Option<&Path>,timeout_secs:u64)->Result<ProcessOutput>
where I:IntoIterator<Item=S>,S:AsRef<OsStr>{
    run_with_progress(program,args,working_dir,timeout_secs,None,0.0,"external process").await
}
pub async fn run_with_progress<I,S>(
    program:&str,args:I,working_dir:Option<&Path>,timeout_secs:u64,
    mut progress:Option<&mut (dyn FnMut(f64) + Send)>,duration:f64,label:&str
)->Result<ProcessOutput>
where I:IntoIterator<Item=S>,S:AsRef<OsStr>{
    let watch=progress.is_some()&&duration>0.0;
    let mut cmd=Command::new(program);
    cmd.kill_on_drop(true).stdin(Stdio::null())
        .stdout(Stdio::piped()).stderr(Stdio::piped());
    let is_ffmpeg=Path::new(program).file_name().and_then(OsStr::to_str).is_some_and(|v|v.to_ascii_lowercase().contains("ffmpeg"));
    if is_ffmpeg{
        cmd.arg("-nostdin");
        if watch{cmd.args(["-nostats","-progress","pipe:1"]);}
    }
    cmd.args(args);
    #[cfg(unix)] cmd.process_group(0);
    if let Some(dir)=working_dir{cmd.current_dir(dir);}
    let mut child=cmd.spawn().with_context(||format!("could not start {program}"))?;
    let pid=child.id();register(&child);
    let result=timeout(Duration::from_secs(timeout_secs.max(1)),async{
        let stdout=child.stdout.take().context("child stdout unavailable")?;
        let stderr=child.stderr.take().context("child stderr unavailable")?;
        if watch {
            let mut lines=BufReader::new(stdout).lines();
            let mut captured=Vec::new();
            let stderr_reader=tokio::spawn(async move{
                let mut reader=BufReader::new(stderr);let mut bytes=Vec::new();
                let _=tokio::io::AsyncReadExt::read_to_end(&mut reader,&mut bytes).await;bytes
            });
            while let Some(line)=lines.next_line().await?{
                if let Some((key,value))=line.split_once('='){
                    if matches!(key,"out_time_us"|"out_time_ms"){
                        if let Ok(micros)=value.trim().parse::<f64>(){
                            if let Some(callback)=progress.as_deref_mut(){callback((micros/1_000_000.0/duration).clamp(0.0,1.0));}
                        }
                    }
                    captured.extend_from_slice(line.as_bytes());captured.push(b'\n');
                }
            }
            let status=child.wait().await?;
            let stderr=stderr_reader.await.unwrap_or_default();
            Ok::<_,anyhow::Error>((status,captured,stderr))
        }else{
            let mut stdout_reader=BufReader::new(stdout);let mut out=Vec::new();
            let mut stderr_reader=BufReader::new(stderr);let mut err=Vec::new();
            let (read_out,read_err,wait)=tokio::join!(
                tokio::io::AsyncReadExt::read_to_end(&mut stdout_reader,&mut out),
                tokio::io::AsyncReadExt::read_to_end(&mut stderr_reader,&mut err),
                child.wait()
            );
            read_out?;read_err?;
            Ok::<_,anyhow::Error>((wait?,out,err))
        }
    }).await;
    unregister(pid);
    let (status,stdout,stderr)=match result{
        Ok(Ok(v))=>v,
        Ok(Err(e))=>{let _=child.kill().await;return Err(e);},
        Err(_)=>{let _=child.kill().await;return Err(anyhow!("{label} timed out after {timeout_secs}s"));}
    };
    let output=ProcessOutput{code:status.code(),stdout,stderr};
    if !status.success(){
        let err=String::from_utf8_lossy(&output.stderr);
        let tail=err.lines().rev().take(12).collect::<Vec<_>>().into_iter().rev().collect::<Vec<_>>().join("\n");
        bail!("{label} failed (exit {:?}):\n{tail}",output.code);
    }
    Ok(output)
}

pub fn loudnorm_report(stderr:&str)->Option<Value>{
    let end=stderr.rfind('}')?;let start=stderr[..end].rfind('{')?;
    serde_json::from_str(&stderr[start..=end]).ok()
}
pub async fn measure_loudness(path:&Path,filters:&str)->Option<f64>{
    let ff=ffmpeg_bin().ok()?;
    let chain=if filters.trim().is_empty(){ "aformat=channel_layouts=stereo,loudnorm=print_format=json".to_owned() }
        else{format!("aformat=channel_layouts=stereo,{},loudnorm=print_format=json",filters.trim().trim_matches(','))};
    let out=run(ff.to_string_lossy().as_ref(),["-hide_banner","-loglevel","info","-i",path.to_string_lossy().as_ref(),"-vn","-af",chain.as_str(),"-f","null","-"],None,1800).await.ok()?;
    let report=loudnorm_report(&String::from_utf8_lossy(&out.stderr))?;
    let value=report.get("input_i")?.as_str()?.parse::<f64>().ok()?;
    (value>-70.0).then_some(value)
}
pub async fn loudness(path:&Path)->Option<f64>{measure_loudness(path,"").await}
#[derive(Debug,Clone,Default,PartialEq)]
pub struct MediaProbe{pub duration:f64,pub width:u32,pub height:u32,pub has_audio:bool,pub has_video:bool}
pub async fn probe(path:&Path)->Result<MediaProbe>{
    if let Some(fp)=ffprobe_bin()?{
        let out=run(fp.to_string_lossy().as_ref(),["-v","error","-show_entries","format=duration:stream=codec_type,width,height,duration","-of","json",path.to_string_lossy().as_ref()],None,90).await;
        if let Ok(out)=out{
            if let Ok(data)=serde_json::from_slice::<Value>(&out.stdout){
                let streams=data.get("streams").and_then(Value::as_array).cloned().unwrap_or_default();
                let video=streams.iter().find(|s|s.get("codec_type").and_then(Value::as_str)==Some("video"));
                let duration=data.pointer("/format/duration").and_then(Value::as_str).and_then(|v|v.parse().ok())
                    .or_else(||video.and_then(|v|v.get("duration")).and_then(Value::as_str).and_then(|v|v.parse().ok())).unwrap_or(0.0);
                return Ok(MediaProbe{duration,width:video.and_then(|v|v.get("width")).and_then(Value::as_u64).unwrap_or(0) as u32,
                    height:video.and_then(|v|v.get("height")).and_then(Value::as_u64).unwrap_or(0) as u32,
                    has_audio:streams.iter().any(|s|s.get("codec_type").and_then(Value::as_str)==Some("audio")),has_video:video.is_some()});
            }
        }
    }
    let ff=ffmpeg_bin()?;
    let output=tokio::process::Command::new(ff).args(["-hide_banner","-i"]).arg(path).output().await.context("could not inspect media with FFmpeg")?;
    let err=String::from_utf8_lossy(&output.stderr);
    let duration=parse_duration(&err).unwrap_or(0.0);
    let (width,height)=parse_dimensions(&err).unwrap_or((0,0));
    Ok(MediaProbe{duration,width,height,has_audio:err.contains("Audio:"),has_video:width>0&&height>0})
}
fn parse_duration(text:&str)->Option<f64>{
    let rest=text.split("Duration:").nth(1)?;let raw=rest.split(',').next()?.trim();
    let mut parts=raw.split(':');let h=parts.next()?.parse::<f64>().ok()?;let m=parts.next()?.parse::<f64>().ok()?;let s=parts.next()?.parse::<f64>().ok()?;
    Some(h*3600.0+m*60.0+s)
}
fn parse_dimensions(text:&str)->Option<(u32,u32)>{
    let video=text.split("Video:").nth(1)?;
    for token in video.split_whitespace(){if let Some((w,h))=token.split_once('x'){
        let width=w.trim_matches(|c:char|!c.is_ascii_digit()).parse().ok()?;
        let height=h.trim_matches(|c:char|!c.is_ascii_digit()).parse().ok()?;
        if width>0&&height>0{return Some((width,height));}
    }}None
}
pub async fn silences(path:&Path,noise_db:f64,min_seconds:f64)->Result<Vec<(f64,f64)>>{
    let ff=ffmpeg_bin()?;
    let filter=format!("silencedetect=noise={noise_db}dB:d={min_seconds}");
    let output=run_with_progress(ff.to_string_lossy().as_ref(),["-hide_banner","-loglevel","info","-i",path.to_string_lossy().as_ref(),"-vn","-af",filter.as_str(),"-f","null","-"],None,600,None,0.0,"find pauses").await?;
    let stderr=String::from_utf8_lossy(&output.stderr);let mut start=None;let mut pauses=Vec::new();
    for line in stderr.lines(){
        if let Some(raw)=line.split("silence_start:").nth(1){if let Ok(value)=raw.split_whitespace().next().unwrap_or("").parse::<f64>(){start=Some(value.max(0.0));}}
        if let Some(raw)=line.split("silence_end:").nth(1){if let Ok(value)=raw.split_whitespace().next().unwrap_or("").parse::<f64>(){if let Some(begin)=start.take(){if value>begin{pauses.push((begin,value));}}}}
    }
    if let Some(begin)=start{let end=probe(path).await?.duration;if end>begin{pauses.push((begin,end));}}
    Ok(pauses)
}
pub async fn duration(path:&Path)->Result<f64>{Ok(probe(path).await?.duration)}

#[cfg(test)]
mod tests{
 use super::*;
 #[test]fn parses_ffmpeg_duration(){assert!((parse_duration("Duration: 00:01:02.500, start: 0") .unwrap()-62.5).abs()<0.001);}
 #[test]fn parses_ffmpeg_dimensions(){assert_eq!(parse_dimensions("Stream #0:0: Video: h264, yuv420p, 1080x1920"),Some((1080,1920)));}
 #[test]fn parses_loudnorm_json(){assert_eq!(loudnorm_report("noise {\"input_i\":\"-14.2\"}").unwrap()["input_i"],"-14.2");}
 #[test]fn ignores_invalid_loudnorm_json(){assert!(loudnorm_report("no json here").is_none());}
 #[test]fn probe_defaults_are_empty(){assert_eq!(MediaProbe::default(),MediaProbe{duration:0.0,width:0,height:0,has_audio:false,has_video:false});}
}
