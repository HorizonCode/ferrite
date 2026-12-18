//! Debounced file watcher used by `watch`.
//!
//! On Linux and the BSDs the kernel reports which directories changed
//! (inotify, kqueue), so the watcher only scans when something happens. A slow
//! safety scan still runs, because an in-place write does not change a
//! directory on every platform. Windows has no backend yet and falls back to
//! the old timed scan.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use ferrite_proto::glob;

use crate::supervisor::Internal;
use crate::watch_native;

const TICK: Duration = Duration::from_millis(200);
const MAX_FILES: usize = 20_000;
/// A full scan even without a native event. inotify reports a write to a file
/// inside a watched directory, so Linux rarely needs it; kqueue only reports
/// changes to the directory entries, so an in-place write would wait for this
/// scan on macOS.
#[cfg(target_os = "macos")]
const SAFETY_SCAN: Duration = Duration::from_secs(1);
#[cfg(not(target_os = "macos"))]
const SAFETY_SCAN: Duration = Duration::from_secs(30);
/// How long one `wait` blocks before the loop looks at the debounce timer.
const WAIT_SLICE: Duration = Duration::from_millis(500);

#[derive(Debug, Clone)]
pub struct WatchConfig {
    pub roots: Vec<PathBuf>,
    pub ignore: Vec<String>,
    pub delay: Duration,
    /// Extensions to watch (`js`, `.ts`). Empty watches every file.
    pub extensions: Vec<String>,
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

    fn extension_ok(&self, path: &Path) -> bool {
        if self.extensions.is_empty() {
            return true;
        }
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        self.extensions
            .iter()
            .flat_map(|value| value.split([',', ' ']))
            .map(|item| item.trim().trim_start_matches('.').to_ascii_lowercase())
            .filter(|item| !item.is_empty())
            .any(|item| item == "*" || item == ext)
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
                if !cfg.extension_ok(&path) {
                    continue;
                }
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

/// Register every directory under the roots. `add` skips a known directory, so
/// this is safe to call after each scan and catches new folders.
fn register(watcher: &mut watch_native::NativeWatcher, cfg: &WatchConfig) {
    let mut stack = cfg.roots.clone();
    while let Some(dir) = stack.pop() {
        let _ = watcher.add(&dir);
        let Ok(read) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in read.flatten() {
            let path = entry.path();
            if cfg.ignored(&path) {
                continue;
            }
            if entry.file_type().map(|kind| kind.is_dir()).unwrap_or(false) {
                stack.push(path);
            }
        }
    }
}

/// Runs until the supervisor's internal channel closes.
pub async fn run(cfg: WatchConfig, tx: tokio::sync::mpsc::Sender<Internal>) {
    if !watch_native::supported() {
        run_polling(cfg, tx).await;
        return;
    }
    // `wait` blocks on the kernel, so the native loop runs on its own thread.
    let _ = tokio::task::spawn_blocking(move || run_native(cfg, tx)).await;
}

fn run_native(cfg: WatchConfig, tx: tokio::sync::mpsc::Sender<Internal>) {
    let Ok(mut watcher) = watch_native::NativeWatcher::new() else {
        return;
    };
    register(&mut watcher, &cfg);
    let mut previous = scan(&cfg.roots, &cfg);
    let mut dirty_since: Option<Instant> = None;
    let mut last_scan = Instant::now();
    loop {
        if tx.is_closed() {
            return;
        }
        if let Some(since) = dirty_since {
            if since.elapsed() >= cfg.delay {
                dirty_since = None;
                if tx.blocking_send(Internal::FileChanged).is_err() {
                    return;
                }
                continue;
            }
            // Still inside the debounce window; do not block on the kernel.
            std::thread::sleep(Duration::from_millis(50));
            continue;
        }
        let events = watcher.wait(WAIT_SLICE).unwrap_or_default();
        let stale = last_scan.elapsed() >= SAFETY_SCAN;
        if events.is_empty() && !stale {
            continue;
        }
        last_scan = Instant::now();
        let current = scan(&cfg.roots, &cfg);
        if current != previous {
            previous = current;
            dirty_since = Some(Instant::now());
        }
        // New directories need a watch of their own.
        register(&mut watcher, &cfg);
    }
}

async fn run_polling(cfg: WatchConfig, tx: tokio::sync::mpsc::Sender<Internal>) {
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

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "ferrite-watch-{tag}-{}-{}",
            std::process::id(),
            ferrite_proto::util::now_ms()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[tokio::test]
    async fn detects_changes_after_debounce() {
        let dir = temp_dir("debounce");
        let file = dir.join("a.txt");
        std::fs::write(&file, "one").unwrap();

        let (tx, mut rx) = tokio::sync::mpsc::channel(8);
        let cfg = WatchConfig {
            roots: vec![dir.clone()],
            ignore: vec!["node_modules".into(), ".git".into()],
            delay: Duration::from_millis(100),
            extensions: Vec::new(),
        };
        tokio::spawn(run(cfg, tx));

        tokio::time::sleep(Duration::from_millis(500)).await;
        std::fs::write(&file, "two").unwrap();
        let got = tokio::time::timeout(Duration::from_secs(10), rx.recv()).await;
        assert!(matches!(got, Ok(Some(Internal::FileChanged))));

        std::fs::remove_dir_all(&dir).ok();
    }

    #[tokio::test]
    async fn sees_a_file_in_a_new_directory() {
        let dir = temp_dir("newdir");
        let (tx, mut rx) = tokio::sync::mpsc::channel(8);
        let cfg = WatchConfig {
            roots: vec![dir.clone()],
            ignore: vec!["node_modules".into()],
            delay: Duration::from_millis(100),
            extensions: Vec::new(),
        };
        tokio::spawn(run(cfg, tx));
        tokio::time::sleep(Duration::from_millis(300)).await;

        let nested = dir.join("src");
        std::fs::create_dir_all(&nested).unwrap();
        std::fs::write(nested.join("app.js"), "x").unwrap();
        let got = tokio::time::timeout(Duration::from_secs(10), rx.recv()).await;
        assert!(matches!(got, Ok(Some(Internal::FileChanged))));

        std::fs::remove_dir_all(&dir).ok();
    }

    #[tokio::test]
    async fn detects_a_second_edit_to_the_same_file() {
        let dir = temp_dir("second-edit");
        let (tx, mut rx) = tokio::sync::mpsc::channel(8);
        let cfg = WatchConfig {
            roots: vec![dir.clone()],
            ignore: vec!["node_modules".into()],
            delay: Duration::from_millis(100),
            extensions: Vec::new(),
        };
        tokio::spawn(run(cfg, tx));
        tokio::time::sleep(Duration::from_millis(300)).await;

        let file = dir.join("app.js");
        std::fs::write(&file, "one").unwrap();
        let first = tokio::time::timeout(Duration::from_secs(10), rx.recv()).await;
        assert!(matches!(first, Ok(Some(Internal::FileChanged))));

        tokio::time::sleep(Duration::from_millis(300)).await;
        std::fs::write(&file, "two-two-two").unwrap();
        let second = tokio::time::timeout(Duration::from_secs(10), rx.recv()).await;
        assert!(matches!(second, Ok(Some(Internal::FileChanged))));

        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn ignore_matches_directories() {
        let cfg = WatchConfig {
            roots: vec![],
            ignore: vec!["node_modules".into()],
            delay: Duration::ZERO,
            extensions: Vec::new(),
        };
        assert!(cfg.ignored(Path::new("/app/node_modules/x/y.js")));
        assert!(!cfg.ignored(Path::new("/app/src/y.js")));
    }

    #[test]
    fn ext_filters_by_extension() {
        let cfg = WatchConfig {
            roots: vec![],
            ignore: vec![],
            delay: Duration::ZERO,
            extensions: vec!["js,png".into(), ".TS".into()],
        };
        assert!(cfg.extension_ok(Path::new("/app/src/y.js")));
        assert!(cfg.extension_ok(Path::new("/app/img/y.png")));
        assert!(cfg.extension_ok(Path::new("/app/src/y.ts")));
        assert!(!cfg.extension_ok(Path::new("/app/src/y.css")));
        assert!(!cfg.extension_ok(Path::new("/app/README")));
    }
}
