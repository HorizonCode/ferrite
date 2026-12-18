//! Small parsing/formatting helpers shared across crates.

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// Parse a PM2 style memory string (`150M`, `1G`, `512kb`, `1024`).
pub fn parse_memory(s: &str) -> Option<u64> {
    let raw = s.trim().to_ascii_lowercase();
    if raw.is_empty() {
        return None;
    }
    let (number, mult) = if let Some(n) = raw.strip_suffix("tb") {
        (n, 1024u64 * 1024 * 1024 * 1024)
    } else if let Some(n) = raw.strip_suffix("gb") {
        (n, 1024 * 1024 * 1024)
    } else if let Some(n) = raw.strip_suffix("mb") {
        (n, 1024 * 1024)
    } else if let Some(n) = raw.strip_suffix("kb") {
        (n, 1024)
    } else if let Some(n) = raw.strip_suffix('t') {
        (n, 1024 * 1024 * 1024 * 1024)
    } else if let Some(n) = raw.strip_suffix('g') {
        (n, 1024 * 1024 * 1024)
    } else if let Some(n) = raw.strip_suffix('m') {
        (n, 1024 * 1024)
    } else if let Some(n) = raw.strip_suffix('k') {
        (n, 1024)
    } else if let Some(n) = raw.strip_suffix('b') {
        (n, 1)
    } else {
        (raw.as_str(), 1)
    };
    let value: f64 = number.trim().parse().ok()?;
    if value < 0.0 {
        return None;
    }
    Some((value * mult as f64).round() as u64)
}

/// Format bytes roughly like PM2 does (`45.2mb`).
pub fn format_bytes(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    let b = bytes as f64;
    if b >= KB * KB * KB {
        format!("{:.1}gb", b / (KB * KB * KB))
    } else if b >= KB * KB {
        format!("{:.1}mb", b / (KB * KB))
    } else if b >= KB {
        format!("{:.0}kb", b / KB)
    } else {
        format!("{bytes}b")
    }
}

/// Parse `500`, `500ms`, `2s`, `1m` into milliseconds.
pub fn parse_duration_ms(s: &str) -> Option<u64> {
    let raw = s.trim().to_ascii_lowercase();
    if raw.is_empty() {
        return None;
    }
    let (number, mult) = if let Some(n) = raw.strip_suffix("ms") {
        (n, 1)
    } else if let Some(n) = raw.strip_suffix('s') {
        (n, 1000)
    } else if let Some(n) = raw.strip_suffix('m') {
        (n, 60 * 1000)
    } else if let Some(n) = raw.strip_suffix('h') {
        (n, 60 * 60 * 1000)
    } else if let Some(n) = raw.strip_suffix('d') {
        (n, 24 * 60 * 60 * 1000)
    } else {
        (raw.as_str(), 1)
    };
    let value: f64 = number.trim().parse().ok()?;
    Some((value * mult as f64) as u64)
}

/// PM2-ish uptime rendering: `12s`, `3m`, `2h`, `5D`.
pub fn format_uptime(ms: u64) -> String {
    let secs = ms / 1000;
    if secs < 60 {
        format!("{secs}s")
    } else if secs < 3600 {
        format!("{}m", secs / 60)
    } else if secs < 86_400 {
        format!("{}h", secs / 3600)
    } else {
        format!("{}D", secs / 86_400)
    }
}

pub fn sanitize_name(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    for c in name.chars() {
        if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') {
            out.push(c);
        } else {
            out.push('-');
        }
    }
    if out.is_empty() {
        out.push_str("app");
    }
    out
}

/// Derive a PM2-style default app name from a script path or shell command.
pub fn default_log_name(script: &str) -> String {
    let first = script.split_whitespace().next().unwrap_or(script);
    let base = Path::new(first)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(first);
    let stem = base.rsplit_once('.').map(|(s, _)| s).unwrap_or(base);
    let name = if stem.is_empty() { base } else { stem };
    sanitize_name(name)
}

pub fn expand_tilde(path: &str) -> PathBuf {
    if let Some(rest) = path.strip_prefix("~/") {
        if let Some(home) = std::env::var_os("HOME") {
            return PathBuf::from(home).join(rest);
        }
    }
    if path == "~" {
        if let Some(home) = std::env::var_os("HOME") {
            return PathBuf::from(home);
        }
    }
    PathBuf::from(path)
}

/// Resolve a path relative to a base directory.
pub fn resolve_path(base: &Path, path: &str) -> PathBuf {
    let expanded = expand_tilde(path);
    if expanded.is_absolute() {
        expanded
    } else {
        base.join(expanded)
    }
}

/// True when a script's shebang line asks for Bun (`#!/usr/bin/env bun`).
pub fn script_uses_bun(script: &Path) -> bool {
    use std::io::Read;
    let mut file = match std::fs::File::open(script) {
        Ok(file) => file,
        Err(_) => return false,
    };
    let mut buf = [0u8; 256];
    let read = match file.read(&mut buf) {
        Ok(read) => read,
        Err(_) => return false,
    };
    let head = &buf[..read];
    if !head.starts_with(b"#!") {
        return false;
    }
    let line = head.split(|byte| *byte == b'\n').next().unwrap_or(head);
    let line = String::from_utf8_lossy(line);
    // `#!/usr/bin/env bun`, `#!/usr/bin/env -S bun run`, `#!/home/me/.bun/bin/bun`
    line.split_whitespace().any(|token| {
        Path::new(token.trim_start_matches("#!"))
            .file_name()
            .and_then(|name| name.to_str())
            .map(|name| name.eq_ignore_ascii_case("bun"))
            .unwrap_or(false)
    })
}

pub fn available_cpus() -> usize {
    std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(1)
}

/// Split a shell-ish argument string, honouring single and double quotes.
pub fn shell_split(input: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut has_token = false;
    let mut quote: Option<char> = None;
    let mut chars = input.chars().peekable();
    while let Some(c) = chars.next() {
        match quote {
            Some(q) => {
                if c == q {
                    quote = None;
                } else if c == '\\' && q == '"' {
                    if let Some(next) = chars.next() {
                        cur.push(next);
                    }
                } else {
                    cur.push(c);
                }
            }
            None => {
                if c == '\\' {
                    if let Some(next) = chars.next() {
                        cur.push(next);
                        has_token = true;
                    }
                } else if c == '\'' || c == '"' {
                    quote = Some(c);
                    has_token = true;
                } else if c.is_whitespace() {
                    if has_token {
                        out.push(std::mem::take(&mut cur));
                        has_token = false;
                    }
                } else {
                    cur.push(c);
                    has_token = true;
                }
            }
        }
    }
    if has_token {
        out.push(cur);
    }
    out
}

#[cfg(unix)]
pub fn signal_name(sig: i32) -> String {
    match sig {
        libc::SIGHUP => "SIGHUP".into(),
        libc::SIGINT => "SIGINT".into(),
        libc::SIGQUIT => "SIGQUIT".into(),
        libc::SIGKILL => "SIGKILL".into(),
        libc::SIGTERM => "SIGTERM".into(),
        libc::SIGUSR1 => "SIGUSR1".into(),
        libc::SIGUSR2 => "SIGUSR2".into(),
        libc::SIGSTOP => "SIGSTOP".into(),
        libc::SIGCONT => "SIGCONT".into(),
        libc::SIGPIPE => "SIGPIPE".into(),
        other => format!("SIG{other}"),
    }
}

#[cfg(not(unix))]
pub fn signal_name(sig: i32) -> String {
    format!("SIG{sig}")
}

/// Parse `SIGTERM`, `TERM`, `15` into a signal number.
#[cfg(unix)]
pub fn signal_from_str(input: &str) -> Option<i32> {
    let raw = input.trim();
    if let Ok(n) = raw.parse::<i32>() {
        return Some(n);
    }
    let upper = raw.to_ascii_uppercase();
    let name = upper.strip_prefix("SIG").unwrap_or(&upper);
    let sig = match name {
        "HUP" => libc::SIGHUP,
        "INT" => libc::SIGINT,
        "QUIT" => libc::SIGQUIT,
        "ILL" => libc::SIGILL,
        "TRAP" => libc::SIGTRAP,
        "ABRT" => libc::SIGABRT,
        "BUS" => libc::SIGBUS,
        "FPE" => libc::SIGFPE,
        "KILL" => libc::SIGKILL,
        "USR1" => libc::SIGUSR1,
        "SEGV" => libc::SIGSEGV,
        "USR2" => libc::SIGUSR2,
        "PIPE" => libc::SIGPIPE,
        "ALRM" => libc::SIGALRM,
        "TERM" => libc::SIGTERM,
        "CHLD" => libc::SIGCHLD,
        "CONT" => libc::SIGCONT,
        "STOP" => libc::SIGSTOP,
        "TSTP" => libc::SIGTSTP,
        "TTIN" => libc::SIGTTIN,
        "TTOU" => libc::SIGTTOU,
        _ => return None,
    };
    Some(sig)
}

/// Windows has no POSIX signals. Names still parse to their usual numbers,
/// so `fe sendSignal SIGKILL app` keeps working; the daemon stops the app.
#[cfg(not(unix))]
pub fn signal_from_str(input: &str) -> Option<i32> {
    let raw = input.trim();
    if let Ok(n) = raw.parse::<i32>() {
        return Some(n);
    }
    let upper = raw.to_ascii_uppercase();
    let name = upper.strip_prefix("SIG").unwrap_or(&upper);
    match name {
        "HUP" => Some(1),
        "INT" => Some(2),
        "QUIT" => Some(3),
        "ILL" => Some(4),
        "TRAP" => Some(5),
        "ABRT" => Some(6),
        "BUS" => Some(7),
        "FPE" => Some(8),
        "KILL" => Some(9),
        "USR1" => Some(10),
        "SEGV" => Some(11),
        "USR2" => Some(12),
        "PIPE" => Some(13),
        "ALRM" => Some(14),
        "TERM" => Some(15),
        "CHLD" => Some(17),
        "CONT" => Some(18),
        "STOP" => Some(19),
        "TSTP" => Some(20),
        "TTIN" => Some(21),
        "TTOU" => Some(22),
        _ => None,
    }
}

/// `git describe`-style metadata for a directory.
pub fn git_info(dir: &Path) -> Option<crate::record::VcsInfo> {
    fn git(dir: &Path, args: &[&str]) -> Option<String> {
        let out = std::process::Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(args)
            .output()
            .ok()?;
        if !out.status.success() {
            return None;
        }
        let text = String::from_utf8_lossy(&out.stdout).trim().to_string();
        if text.is_empty() {
            None
        } else {
            Some(text)
        }
    }
    let revision = git(dir, &["rev-parse", "HEAD"])?;
    let branch = git(dir, &["rev-parse", "--abbrev-ref", "HEAD"]);
    let remote = git(dir, &["config", "--get", "remote.origin.url"]);
    let last_commit = git(dir, &["log", "-1", "--pretty=%s"]);
    let dirty = git(dir, &["status", "--porcelain"]).is_some();
    Some(crate::record::VcsInfo {
        branch,
        revision: Some(revision),
        remote,
        dirty,
        last_commit,
    })
}

/// Read `version` from the nearest package.json above the script.
pub fn package_version(script: &Path, cwd: &Path) -> Option<String> {
    let start = script.parent().unwrap_or(cwd).to_path_buf();
    let mut dir = Some(start.as_path());
    let mut hops = 0;
    while let Some(d) = dir {
        let candidate = d.join("package.json");
        if let Ok(text) = std::fs::read_to_string(&candidate) {
            if let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) {
                if let Some(version) = v.get("version").and_then(|x| x.as_str()) {
                    return Some(version.to_string());
                }
            }
        }
        hops += 1;
        if hops > 4 {
            break;
        }
        dir = d.parent();
    }
    None
}

/// Local clock time for an epoch-millisecond instant, e.g. `12:03:45`.
pub fn format_clock(ms: i64) -> String {
    match jiff::Timestamp::from_millisecond(ms) {
        Ok(timestamp) => format_date(
            "HH:mm:ss",
            &timestamp.to_zoned_datetime(jiff::tz::TimeZone::system()),
        ),
        Err(_) => String::new(),
    }
}

/// Format a date using PM2's `log_date_format` tokens.
///
/// The PM2 tokens are translated to `strftime` directives, so a format that
/// already uses `%` directives also works.
pub fn format_date(fmt: &str, dt: &jiff::ZonedDateTime) -> String {
    dt.strftime(&to_strftime(fmt)).to_string()
}

/// Format the current local time with PM2 date tokens or strftime directives.
pub fn now_stamp(fmt: &str) -> String {
    format_date(fmt, &jiff::ZonedDateTime::now())
}

/// Translate PM2/chrono date tokens to `strftime` directives.
fn to_strftime(fmt: &str) -> String {
    const TOKENS: [(&str, &str); 10] = [
        ("YYYY", "%Y"),
        ("YY", "%y"),
        ("SSS", "%3f"),
        ("MM", "%m"),
        ("DD", "%d"),
        ("HH", "%H"),
        ("mm", "%M"),
        ("ss", "%S"),
        ("ZZ", "%Z"),
        ("Z", "%z"),
    ];
    let mut out = String::with_capacity(fmt.len() + 8);
    let mut rest = fmt;
    while let Some(ch) = rest.chars().next() {
        if ch == '%' {
            // Keep an existing strftime directive as it is.
            let mut chars = rest.chars();
            chars.next();
            out.push('%');
            if let Some(next) = chars.next() {
                out.push(next);
                rest = &rest[1 + next.len_utf8()..];
            } else {
                rest = "";
            }
            continue;
        }
        let mut matched = false;
        for (token, directive) in TOKENS {
            if rest.starts_with(token) {
                out.push_str(directive);
                rest = &rest[token.len()..];
                matched = true;
                break;
            }
        }
        if !matched {
            out.push(ch);
            rest = &rest[ch.len_utf8()..];
        }
    }
    out
}

/// Timestamp used for the default `time` log prefix.
pub fn log_timestamp() -> String {
    jiff::ZonedDateTime::now()
        .strftime("%Y-%m-%dT%H:%M:%S%.3f")
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_suffixes() {
        assert_eq!(parse_memory("150M"), Some(150 * 1024 * 1024));
        assert_eq!(parse_memory("1G"), Some(1024 * 1024 * 1024));
        assert_eq!(parse_memory("512kb"), Some(512 * 1024));
        assert_eq!(parse_memory("1024"), Some(1024));
        assert_eq!(parse_memory("1.5M"), Some(1024 * 1024 + 512 * 1024));
        assert_eq!(parse_memory("nope"), None);
    }

    #[test]
    fn duration_suffixes() {
        assert_eq!(parse_duration_ms("1s"), Some(1000));
        assert_eq!(parse_duration_ms("250"), Some(250));
        assert_eq!(parse_duration_ms("2m"), Some(120_000));
        assert_eq!(parse_duration_ms("1h"), Some(3_600_000));
    }

    #[test]
    fn uptime_rendering() {
        assert_eq!(format_uptime(500), "0s");
        assert_eq!(format_uptime(65_000), "1m");
        assert_eq!(format_uptime(3_700_000), "1h");
        assert_eq!(format_uptime(90_000_000), "1D");
    }

    #[test]
    fn bun_shebang_detection() {
        let dir = std::env::temp_dir().join(format!("ferrite-shebang-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let bun_env = dir.join("bun-env.ts");
        std::fs::write(&bun_env, "#!/usr/bin/env bun\nconsole.log(1)\n").unwrap();
        assert!(script_uses_bun(&bun_env));
        let bun_path = dir.join("bun-path.js");
        std::fs::write(&bun_path, "#!/home/me/.bun/bin/bun\nconsole.log(1)\n").unwrap();
        assert!(script_uses_bun(&bun_path));
        let node = dir.join("node.js");
        std::fs::write(&node, "#!/usr/bin/env node\nconsole.log(1)\n").unwrap();
        assert!(!script_uses_bun(&node));
        let plain = dir.join("plain.js");
        std::fs::write(&plain, "console.log(1)\n").unwrap();
        assert!(!script_uses_bun(&plain));
        assert!(!script_uses_bun(&dir.join("missing.ts")));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn default_names() {
        assert_eq!(default_log_name("./server.js"), "server");
        assert_eq!(default_log_name("worker.py"), "worker");
        assert_eq!(default_log_name("python3 -m http.server"), "python3");
        assert_eq!(default_log_name("/opt/bin/run"), "run");
    }

    #[test]
    fn signal_parsing() {
        assert_eq!(signal_from_str("SIGTERM"), Some(libc::SIGTERM));
        assert_eq!(signal_from_str("int"), Some(libc::SIGINT));
        assert_eq!(signal_from_str("9"), Some(9));
        assert_eq!(signal_from_str("NOPE"), None);
    }

    #[test]
    fn shell_splitting() {
        assert_eq!(shell_split("a b  c"), vec!["a", "b", "c"]);
        assert_eq!(shell_split("'--x=1 2' 3"), vec!["--x=1 2", "3"]);
        assert_eq!(shell_split("\"a b\" c"), vec!["a b", "c"]);
        assert!(shell_split("   ").is_empty());
    }

    #[test]
    fn date_format_tokens() {
        let dt = jiff::tz::TimeZone::UTC
            .to_zoned_datetime(jiff::civil::date(2024, 3, 9).at(7, 5, 4, 0))
            .unwrap();
        assert_eq!(
            format_date("YYYY-MM-DD HH:mm:ss", &dt),
            "2024-03-09 07:05:04"
        );
        assert_eq!(format_date("DD/MM", &dt), "09/03");
        assert_eq!(format_date("%Y-%m-%d", &dt), "2024-03-09");
        assert_eq!(format_date("HH:mm:ss.SSS", &dt), "07:05:04.000");
    }
}
