//! Reading and filtering log files for `fe logs --grep` and the dashboard
//! log search.

use std::path::Path;

/// Never read more than the last 8 MiB of a file; a search must stay fast.
const MAX_READ_BYTES: u64 = 8 * 1024 * 1024;

#[derive(Clone, Debug, Default)]
pub struct LogFilter {
    pub grep: Option<String>,
    pub lines: Option<usize>,
    pub errors: bool,
}

impl LogFilter {
    /// True when the user asked for a search instead of a live stream.
    pub fn is_active(&self) -> bool {
        self.grep.is_some() || self.lines.is_some() || self.errors
    }
}

/// The last lines of a log file, oldest first.
pub fn read_tail(path: &Path) -> Vec<String> {
    read_tail_bytes(path, MAX_READ_BYTES)
}

pub fn read_tail_bytes(path: &Path, max_bytes: u64) -> Vec<String> {
    use std::io::{Read, Seek, SeekFrom};
    let Ok(mut file) = std::fs::File::open(path) else {
        return Vec::new();
    };
    let len = file.metadata().map(|meta| meta.len()).unwrap_or(0);
    if len > max_bytes {
        let _ = file.seek(SeekFrom::Start(len - max_bytes));
    }
    let mut buffer = Vec::new();
    if file.read_to_end(&mut buffer).is_err() {
        return Vec::new();
    }
    let text = String::from_utf8_lossy(&buffer);
    let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
    // The first line of a cut file is usually half a line.
    if len > max_bytes && !lines.is_empty() {
        lines.remove(0);
    }
    lines
}

/// Keep the lines that contain `grep` (case-insensitive), then the last
/// `limit` of them.
pub fn filter(lines: Vec<String>, grep: Option<&str>, limit: Option<usize>) -> Vec<String> {
    let needle = grep.map(str::to_lowercase).filter(|g| !g.is_empty());
    let mut out: Vec<String> = match needle {
        Some(needle) => lines
            .into_iter()
            .filter(|line| line.to_lowercase().contains(&needle))
            .collect(),
        None => lines,
    };
    if let Some(limit) = limit {
        if out.len() > limit {
            out.drain(0..out.len() - limit);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn filters_by_text_and_keeps_the_tail() {
        let lines = vec![
            "ready".to_string(),
            "Timeout talking to db".to_string(),
            "ready".to_string(),
        ];
        assert_eq!(filter(lines.clone(), Some("timeout"), None).len(), 1);
        assert_eq!(filter(lines.clone(), Some("TIMEOUT"), None).len(), 1);
        assert_eq!(filter(lines.clone(), Some("nothing"), None).len(), 0);
        assert_eq!(filter(lines.clone(), None, Some(2)).len(), 2);
        // The limit keeps the newest lines.
        assert_eq!(filter(lines, None, Some(1))[0], "ready");
    }

    #[test]
    fn an_empty_grep_matches_everything() {
        let lines = vec!["a".to_string(), "b".to_string()];
        assert_eq!(filter(lines, Some(""), None).len(), 2);
    }

    #[test]
    fn reads_the_tail_of_a_file() {
        let dir = std::env::temp_dir().join(format!(
            "ferrite-logsearch-{}-{}",
            std::process::id(),
            crate::util::now_ms()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("app-out.log");
        let mut file = std::fs::File::create(&path).unwrap();
        for index in 0..100 {
            writeln!(file, "line {index}").unwrap();
        }
        drop(file);

        let all = read_tail(&path);
        assert_eq!(all.len(), 100);
        assert_eq!(all[99], "line 99");

        // A small budget keeps only the end of the file.
        let tail = read_tail_bytes(&path, 40);
        assert!(tail.len() < 100);
        assert!(tail.last().unwrap().starts_with("line"));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_missing_file_reads_as_empty() {
        assert!(read_tail(Path::new("/nonexistent/ferrite.log")).is_empty());
    }

    #[test]
    fn a_filter_is_active_only_with_a_flag() {
        assert!(!LogFilter::default().is_active());
        assert!(
            LogFilter {
                grep: Some("x".into()),
                ..Default::default()
            }
            .is_active()
        );
        assert!(
            LogFilter {
                errors: true,
                ..Default::default()
            }
            .is_active()
        );
    }
}
