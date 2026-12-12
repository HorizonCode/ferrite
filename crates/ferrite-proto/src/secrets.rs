//! App secrets: values kept in `~/.ferrite/secrets.json` instead of the
//! ecosystem file, and injected into an app at start.

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};

use crate::paths::Paths;

/// The secrets file of this Ferrite home.
pub fn file(paths: &Paths) -> PathBuf {
    paths.home().join("secrets.json")
}

pub fn load(paths: &Paths) -> BTreeMap<String, String> {
    load_file(&file(paths))
}

pub fn load_file(path: &Path) -> BTreeMap<String, String> {
    match std::fs::read_to_string(path) {
        Ok(text) => serde_json::from_str(&text).unwrap_or_default(),
        Err(_) => BTreeMap::new(),
    }
}

pub fn save(paths: &Paths, values: &BTreeMap<String, String>) -> io::Result<()> {
    save_file(&file(paths), values)
}

pub fn save_file(path: &Path, values: &BTreeMap<String, String>) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let text = serde_json::to_string_pretty(values).map_err(io::Error::other)?;
    std::fs::write(path, text)?;
    restrict(path)
}

/// Only the owner may read the file.
#[cfg(unix)]
fn restrict(path: &Path) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))
}

#[cfg(not(unix))]
fn restrict(_path: &Path) -> io::Result<()> {
    Ok(())
}

/// The values an app asks for. `all` or `*` takes every secret.
pub fn load_selected(paths: &Paths, names: &[String]) -> BTreeMap<String, String> {
    let all = load(paths);
    if names.iter().any(|name| is_all(name)) {
        return all;
    }
    all.into_iter()
        .filter(|(key, _)| names.iter().any(|name| name == key))
        .collect()
}

pub fn is_all(name: &str) -> bool {
    name == "*" || name.eq_ignore_ascii_case("all")
}

/// A name that works as an environment variable.
pub fn valid_name(name: &str) -> bool {
    let mut chars = name.chars();
    match chars.next() {
        Some(first) if first.is_ascii_alphabetic() || first == '_' => {}
        _ => return false,
    }
    chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_file() -> PathBuf {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        std::env::temp_dir()
            .join(format!(
                "ferrite-secrets-{}-{}-{}",
                std::process::id(),
                crate::util::now_ms(),
                n
            ))
            .join("secrets.json")
    }

    #[test]
    fn round_trips_and_restricts_the_file() {
        let path = temp_file();
        let values = BTreeMap::from([
            ("DATABASE_URL".to_string(), "postgres://x".to_string()),
            ("TOKEN".to_string(), "abc".to_string()),
        ]);
        save_file(&path, &values).unwrap();
        assert_eq!(load_file(&path), values);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }
        std::fs::remove_dir_all(path.parent().unwrap()).ok();
    }

    #[test]
    fn a_missing_or_broken_file_reads_as_empty() {
        assert!(load_file(Path::new("/nonexistent/secrets.json")).is_empty());
        let path = temp_file();
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, "not json").unwrap();
        assert!(load_file(&path).is_empty());
        std::fs::remove_dir_all(path.parent().unwrap()).ok();
    }

    #[test]
    fn names_must_work_as_variables() {
        assert!(valid_name("DATABASE_URL"));
        assert!(valid_name("_x1"));
        assert!(!valid_name("1X"));
        assert!(!valid_name(""));
        assert!(!valid_name("A-B"));
        assert!(!valid_name("A B"));
    }

    #[test]
    fn all_is_recognised() {
        assert!(is_all("all"));
        assert!(is_all("ALL"));
        assert!(is_all("*"));
        assert!(!is_all("TOKEN"));
    }
}
