use anyhow::{Context, Result, bail};
use std::{ffi::OsStr, path::Path};
use tokio::{process::Command, time::timeout};

#[derive(Debug)]
pub struct ProcessOutput { pub code: Option<i32>, pub stdout: Vec<u8>, pub stderr: Vec<u8> }

/// Async child-process adapter for FFmpeg and other installed tools. It does not reimplement them.
pub async fn run<I, S>(program: &str, args: I, working_dir: Option<&Path>, timeout_secs: u64) -> Result<ProcessOutput>
where I: IntoIterator<Item = S>, S: AsRef<OsStr> {
    let mut cmd = Command::new(program);
    cmd.args(args).kill_on_drop(true);
    if let Some(dir) = working_dir { cmd.current_dir(dir); }
    let output = timeout(std::time::Duration::from_secs(timeout_secs), cmd.output())
        .await.context("external process timed out")??
        ;
    let result = ProcessOutput { code: output.status.code(), stdout: output.stdout, stderr: output.stderr };
    if !output.status.success() {
        let tail = String::from_utf8_lossy(&result.stderr);
        bail!("{program} exited {:?}: {}", result.code, tail.chars().rev().take(1800).collect::<String>().chars().rev().collect::<String>());
    }
    Ok(result)
}
