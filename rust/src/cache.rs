use anyhow::{Context, Result};
use sha2::{Digest, Sha256};
use std::{path::{Path, PathBuf}, time::{SystemTime, UNIX_EPOCH}};
use tokio::{fs, io::AsyncWriteExt};

#[derive(Clone, Debug)]
pub struct ContentCache { root: PathBuf }

impl ContentCache {
    pub fn new(root: impl Into<PathBuf>) -> Self { Self { root: root.into() } }

    pub fn key(parts: &[&[u8]]) -> String {
        let mut hasher = Sha256::new();
        for part in parts {
            hasher.update((part.len() as u64).to_le_bytes());
            hasher.update(part);
        }
        hex::encode(hasher.finalize())
    }

    pub async fn get(&self, key: &str, extension: &str) -> Result<Option<PathBuf>> {
        let path = self.path(key, extension);
        match fs::metadata(&path).await {
            Ok(meta) if meta.is_file() && meta.len() > 0 => Ok(Some(path)),
            Ok(_) => { let _ = fs::remove_file(&path).await; Ok(None) },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    /// Atomic rename means readers never observe a partially written asset.
    pub async fn put_bytes(&self, key: &str, extension: &str, bytes: &[u8]) -> Result<PathBuf> {
        fs::create_dir_all(&self.root).await?;
        let target = self.path(key, extension);
        if let Some(existing) = self.get(key, extension).await? { return Ok(existing); }
        let nonce = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
        let temp = self.root.join(format!(".{key}.{nonce}.tmp"));
        let mut file = fs::File::create(&temp).await?;
        file.write_all(bytes).await?;
        file.sync_all().await?;
        drop(file);
        match fs::rename(&temp, &target).await {
            Ok(()) => Ok(target),
            Err(_e) if target.exists() => { let _ = fs::remove_file(&temp).await; Ok(target) },
            Err(e) => { let _ = fs::remove_file(&temp).await; Err(e).context("atomic cache write failed") },
        }
    }

    fn path(&self, key: &str, extension: &str) -> PathBuf {
        let ext = extension.trim_start_matches('.').chars().filter(|c| c.is_ascii_alphanumeric()).collect::<String>();
        self.root.join(format!("{key}.{ext}"))
    }

    pub fn root(&self) -> &Path { &self.root }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn cache_key_is_stable_and_delimited() {
        assert_eq!(ContentCache::key(&[b"ab", b"c"]), ContentCache::key(&[b"ab", b"c"]));
        assert_ne!(ContentCache::key(&[b"a", b"bc"]), ContentCache::key(&[b"ab", b"c"]));
    }
}
