//! Debounced, polling file watcher used by `watch`.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use ferrite_proto::glob;

use crate::supervisor::Internal;

const TICK: Duration = Duration::from_millis(200);
const MAX_FILES: usize = 20_000;

#[derive(Debug, Clone)]
pub struct WatchConfig {
    pub roots: Vec<PathBuf>,
    pub ignore: Vec<String>,
    pub delay: Duration,
}

impl WatchConfig {
    fn ignored(&self, path: &Path) -> bool {
        let text = path.to_string_lossy();
        if glob::any_matches(&self.ignore, &text) {
            return true;
        }
        if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
            if glob::any_matches(&self.ignore, name) {
                return true;
            }
            if name.starts_with('.') && name != "." {
                return true;
            }
        }
        false
    }
}

fn scan(roots: &[PathBuf], cfg: &WatchConfig) -> HashMap<PathBuf, (SystemTime, u64)> {
    let mut out = HashMap::new();
    let mut stack: Vec<PathBuf> = roots.to_vec();
    while let Some(dir) = stack.pop() {
        if out.len() > MAX_FILES {
            break;
        }
        let Ok(read) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in read.flatten() {
            let path = entry.path();
            if cfg.ignored(&path) {
                continue;
            }
            let Ok(meta) = entry.metadata() else { continue };
            if meta.is_dir() {
                stack.push(path);
            } else if meta.is_file() {
                let mtime = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
                out.insert(path, (mtime, meta.len()));
                if out.len() > MAX_FILES {
                    break;
                }
            }
        }
    }
    out
}

/// Runs until the supervisor's internal channel closes.
pub async fn run(cfg: WatchConfig, tx: tokio::sync::mpsc::Sender<Internal>) {
    let mut previous = scan(&cfg.roots, &cfg);
    let mut dirty_since: Option<Instant> = None;
    loop {
        tokio::time::sleep(TICK).await;
        let current = scan(&cfg.roots, &cfg);
        if current != previous {
            previous = current;
            dirty_since = Some(Instant::now());
        }
        if let Some(since) = dirty_since {
            if since.elapsed() >= cfg.delay {
                dirty_since = None;
                if tx.send(Internal::FileChanged).await.is_err() {
                    return;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn detects_changes_after_debounce() {
        let dir = std::env::temp_dir().join(format!(
            "ferrite-watch-{}-{}",
            std::process::id(),
            ferrite_proto::util::now_ms()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("a.txt");
        std::fs::write(&file, "one").unwrap();

        let (tx, mut rx) = tokio::sync::mpsc::channel(8);
        let cfg = WatchConfig {
            roots: vec![dir.clone()],
            ignore: vec!["node_modules".into(), ".git".into()],
            delay: Duration::from_millis(100),
        };
        tokio::spawn(run(cfg, tx));

        tokio::time::sleep(Duration::from_millis(500)).await;
        std::fs::write(&file, "two").unwrap();
        let got = tokio::time::timeout(Duration::from_secs(5), rx.recv()).await;
        assert!(matches!(got, Ok(Some(Internal::FileChanged))));

        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn ignore_matches_directories() {
        let cfg = WatchConfig {
            roots: vec![],
            ignore: vec!["node_modules".into()],
            delay: Duration::ZERO,
        };
        assert!(cfg.ignored(Path::new("/app/node_modules/x/y.js")));
        assert!(!cfg.ignored(Path::new("/app/src/y.js")));
    }
}
