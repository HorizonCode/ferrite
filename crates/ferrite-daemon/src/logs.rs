//! Log files: append with optional timestamps, rotation, truncation and
//! reopening.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};

use ferrite_proto::config::RotationSettings;
use ferrite_proto::util::format_date;
use tokio::io::AsyncWriteExt;

#[derive(Debug)]
pub struct LogSink {
    path: PathBuf,
    state: tokio::sync::Mutex<SinkState>,
    reopen_requested: AtomicBool,
}

#[derive(Debug, Default)]
struct SinkState {
    file: Option<tokio::fs::File>,
    size: u64,
}

impl LogSink {
    fn new(path: PathBuf) -> Self {
        LogSink {
            path,
            state: tokio::sync::Mutex::new(SinkState::default()),
            reopen_requested: AtomicBool::new(false),
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Ask the sink to reopen its file on the next write (external logrotate).
    pub fn request_reopen(&self) {
        self.reopen_requested.store(true, Ordering::Relaxed);
    }

    async fn open(&self) -> Option<tokio::fs::File> {
        if let Some(parent) = self.path.parent() {
            let _ = tokio::fs::create_dir_all(parent).await;
        }
        tokio::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)
            .await
            .ok()
    }

    pub async fn write(&self, data: &[u8], rot: &RotationSettings) {
        if data.is_empty() {
            // Used by the periodic check to rotate an oversized file.
            if rot.enabled {
                let oversized = self.state.lock().await.size > rot.max_size;
                if oversized {
                    self.rotate(rot).await;
                    let mut state = self.state.lock().await;
                    state.file = None;
                    state.size = 0;
                }
            }
            return;
        }
        let mut state = self.state.lock().await;
        if self.reopen_requested.swap(false, Ordering::Relaxed) {
            state.file = None;
        }
        if state.file.is_none() {
            match self.open().await {
                Some(file) => {
                    state.size = file.metadata().await.map(|m| m.len()).unwrap_or(0);
                    state.file = Some(file);
                }
                None => return,
            }
        }

        if rot.enabled && state.size > 0 && state.size + data.len() as u64 > rot.max_size {
            state.file = None;
            state.size = 0;
            drop(state);
            self.rotate(rot).await;
            let mut state = self.state.lock().await;
            if let Some(file) = self.open().await {
                state.size = file.metadata().await.map(|m| m.len()).unwrap_or(0);
                state.file = Some(file);
            }
            if let Some(file) = state.file.as_mut() {
                if file.write_all(data).await.is_ok() {
                    state.size += data.len() as u64;
                }
            }
            return;
        }

        if let Some(file) = state.file.as_mut() {
            if file.write_all(data).await.is_ok() {
                state.size += data.len() as u64;
            } else {
                state.file = None;
            }
        }
    }

    async fn rotate(&self, rot: &RotationSettings) {
        let stamp = match &rot.date_format {
            Some(fmt) => format_date(fmt, &jiff::ZonedDateTime::now()),
            None => jiff::ZonedDateTime::now()
                .strftime("%Y-%m-%d_%H-%M-%S")
                .to_string(),
        };
        let file_name = self
            .path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "log".into());
        let rotated = self.path.with_file_name(format!("{file_name}.{stamp}"));
        if tokio::fs::rename(&self.path, &rotated).await.is_err() {
            return;
        }
        // Windows has no gzip; rotated files stay as they are.
        if rot.compress && crate::proc::which("gzip").is_some() {
            let path = rotated.clone();
            tokio::spawn(async move {
                let mut cmd = tokio::process::Command::new("gzip");
                cmd.arg("-f").arg(&path);
                #[cfg(windows)]
                {
                    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
                    cmd.creation_flags(CREATE_NO_WINDOW);
                }
                let _ = cmd.status().await;
            });
        }
        self.prune(rot).await;
    }

    async fn prune(&self, rot: &RotationSettings) {
        let Some(dir) = self.path.parent().map(Path::to_path_buf) else {
            return;
        };
        let prefix = format!(
            "{}.",
            self.path
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_default()
        );
        let mut entries: Vec<(std::time::SystemTime, PathBuf)> = Vec::new();
        let mut rd = match tokio::fs::read_dir(&dir).await {
            Ok(rd) => rd,
            Err(_) => return,
        };
        while let Ok(Some(entry)) = rd.next_entry().await {
            let name = entry.file_name().to_string_lossy().to_string();
            if name.starts_with(&prefix) {
                if let Ok(meta) = entry.metadata().await {
                    if meta.is_file() {
                        entries.push((
                            meta.modified().unwrap_or(std::time::UNIX_EPOCH),
                            entry.path(),
                        ));
                    }
                }
            }
        }
        entries.sort_by_key(|entry| std::cmp::Reverse(entry.0));
        for (_, path) in entries.into_iter().skip(rot.retain) {
            let _ = tokio::fs::remove_file(path).await;
        }
    }

    pub async fn truncate(&self) {
        let mut state = self.state.lock().await;
        state.file = None;
        state.size = 0;
        let _ = tokio::fs::OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .open(&self.path)
            .await;
        if let Some(file) = self.open().await {
            state.size = file.metadata().await.map(|m| m.len()).unwrap_or(0);
            state.file = Some(file);
        }
    }

    pub async fn size(&self) -> u64 {
        self.state.lock().await.size
    }
}

/// Owns every log sink in the daemon.
pub struct LogRegistry {
    sinks: Mutex<HashMap<PathBuf, Arc<LogSink>>>,
    rotation: RwLock<RotationSettings>,
}

impl LogRegistry {
    pub fn new(rotation: RotationSettings) -> Self {
        LogRegistry {
            sinks: Mutex::new(HashMap::new()),
            rotation: RwLock::new(rotation),
        }
    }

    pub fn rotation(&self) -> RotationSettings {
        self.rotation.read().map(|r| r.clone()).unwrap_or_default()
    }

    pub fn set_rotation(&self, rotation: RotationSettings) {
        if let Ok(mut guard) = self.rotation.write() {
            *guard = rotation;
        }
    }

    pub fn sink(&self, path: &Path) -> Arc<LogSink> {
        let mut sinks = self.sinks.lock().unwrap_or_else(|e| e.into_inner());
        sinks
            .entry(path.to_path_buf())
            .or_insert_with(|| Arc::new(LogSink::new(path.to_path_buf())))
            .clone()
    }

    pub async fn write(&self, path: &Path, data: &[u8]) {
        let sink = self.sink(path);
        let rot = self.rotation();
        sink.write(data, &rot).await;
    }

    pub fn reopen_all(&self) {
        let sinks = self.sinks.lock().unwrap_or_else(|e| e.into_inner());
        for sink in sinks.values() {
            sink.request_reopen();
        }
    }

    pub async fn truncate(&self, path: &Path) {
        let sink = self.sink(path);
        sink.truncate().await;
    }

    /// Periodic size rotation (independent of external logrotate).
    pub async fn rotate_all(&self) {
        let rot = self.rotation();
        if !rot.enabled {
            return;
        }
        let sinks: Vec<Arc<LogSink>> = {
            let guard = self.sinks.lock().unwrap_or_else(|e| e.into_inner());
            guard.values().cloned().collect()
        };
        for sink in sinks {
            sink.write(b"", &rot).await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "ferrite-logs-{}-{}-{}",
            std::process::id(),
            tag,
            ferrite_proto::util::now_ms()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[tokio::test]
    async fn appends_lines() {
        let dir = temp_dir("append");
        let path = dir.join("out.log");
        let reg = LogRegistry::new(RotationSettings::default());
        reg.write(&path, b"one\n").await;
        reg.write(&path, b"two\n").await;
        let text = tokio::fs::read_to_string(&path).await.unwrap();
        assert_eq!(text, "one\ntwo\n");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[tokio::test]
    async fn rotates_at_size_and_retains() {
        let dir = temp_dir("rotate");
        let path = dir.join("out.log");
        let rot = RotationSettings {
            enabled: true,
            max_size: 8,
            retain: 2,
            compress: false,
            date_format: None,
            rotate_interval: None,
            worker_interval_ms: 1000,
        };
        let reg = LogRegistry::new(rot.clone());
        for i in 0..8 {
            reg.write(&path, format!("line-{i}\n").as_bytes()).await;
        }
        let mut rotated = 0;
        for entry in std::fs::read_dir(&dir).unwrap() {
            let name = entry.unwrap().file_name().to_string_lossy().to_string();
            if name.starts_with("out.log.") {
                rotated += 1;
            }
        }
        assert!(rotated > 0, "expected at least one rotated file");
        assert!(rotated <= rot.retain + 1, "retain not applied: {rotated}");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[tokio::test]
    async fn truncate_empties_file() {
        let dir = temp_dir("truncate");
        let path = dir.join("err.log");
        let reg = LogRegistry::new(RotationSettings::default());
        reg.write(&path, b"data\n").await;
        reg.truncate(&path).await;
        let text = tokio::fs::read_to_string(&path).await.unwrap();
        assert!(text.is_empty());
        std::fs::remove_dir_all(&dir).ok();
    }
}
