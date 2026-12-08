//! Minimal glob matching used by the file watcher. Supports `*`, `**`, `?`
//! and simple `[abc]` character classes.

/// Returns true when `pattern` matches `path`. Patterns without a `/` are
/// matched against every path component, mirroring how PM2's `ignore_watch`
/// is usually written (`node_modules`, `.git`).
pub fn matches(pattern: &str, path: &str) -> bool {
    let pattern = pattern.trim();
    if pattern.is_empty() {
        return false;
    }
    let path = path.replace('\\', "/");
    if pattern.contains('/') {
        let pat = pattern.replace('\\', "/");
        let bytes = path.as_bytes();
        if glob_bytes(pat.as_bytes(), bytes) {
            return true;
        }
        if !pat.starts_with('/') {
            // Relative patterns (`dist/**`) also match inside a path.
            for (index, byte) in bytes.iter().enumerate() {
                if *byte == b'/' && glob_bytes(pat.as_bytes(), &bytes[index + 1..]) {
                    return true;
                }
            }
        }
        return false;
    }
    for component in path.split('/') {
        if glob_bytes(pattern.as_bytes(), component.as_bytes()) {
            return true;
        }
    }
    false
}

pub fn any_matches(patterns: &[String], path: &str) -> bool {
    patterns.iter().any(|p| matches(p, path))
}

fn glob_bytes(pat: &[u8], s: &[u8]) -> bool {
    if pat.is_empty() {
        return s.is_empty();
    }
    match pat[0] {
        b'*' => {
            if pat.len() > 1 && pat[1] == b'*' {
                // `**` matches across separators.
                let mut skip = 2;
                while skip < pat.len() && pat[skip] == b'*' {
                    skip += 1;
                }
                for i in 0..=s.len() {
                    if glob_bytes(&pat[skip..], &s[i..]) {
                        return true;
                    }
                }
                false
            } else {
                for i in 0..=s.len() {
                    if glob_bytes(&pat[1..], &s[i..]) {
                        return true;
                    }
                    if i < s.len() && s[i] == b'/' {
                        break;
                    }
                }
                false
            }
        }
        b'?' => !s.is_empty() && s[0] != b'/' && glob_bytes(&pat[1..], &s[1..]),
        b'[' => {
            let Some(end) = pat.iter().position(|c| *c == b']') else {
                return !s.is_empty() && s[0] == b'[' && glob_bytes(&pat[1..], &s[1..]);
            };
            if s.is_empty() {
                return false;
            }
            let class = &pat[1..end];
            let negated = class.first() == Some(&b'!') || class.first() == Some(&b'^');
            let class = if negated { &class[1..] } else { class };
            let mut matched = false;
            let mut i = 0;
            while i < class.len() {
                if i + 2 < class.len() && class[i + 1] == b'-' {
                    if s[0] >= class[i] && s[0] <= class[i + 2] {
                        matched = true;
                    }
                    i += 3;
                } else {
                    if s[0] == class[i] {
                        matched = true;
                    }
                    i += 1;
                }
            }
            if matched == negated {
                return false;
            }
            glob_bytes(&pat[end + 1..], &s[1..])
        }
        c => !s.is_empty() && s[0] == c && glob_bytes(&pat[1..], &s[1..]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bare_names_match_components() {
        assert!(matches("node_modules", "/app/node_modules/foo/index.js"));
        assert!(matches(".git", "/app/.git/HEAD"));
        assert!(!matches(".git", "/app/src/main.js"));
    }

    #[test]
    fn wildcards() {
        assert!(matches("*.log", "/var/log/app.log"));
        assert!(!matches("*.log", "/var/log/app.txt"));
        assert!(matches("dist/**", "/app/dist/a/b.js"));
        assert!(matches("src/*.js", "/app/src/main.js"));
        assert!(!matches("src/*.js", "/app/src/nested/main.js"));
    }

    #[test]
    fn character_classes() {
        assert!(matches("file[0-9].txt", "file7.txt"));
        assert!(!matches("file[0-9].txt", "filex.txt"));
    }
}
