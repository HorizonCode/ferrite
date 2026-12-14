//! Spawning helpers: interpreter detection, environment injection, process
//! groups and signal delivery.

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

#[cfg(unix)]
use std::os::unix::process::CommandExt;

use ferrite_proto::config::{ExecMode, StartOptions};
use ferrite_proto::paths::Paths;
use ferrite_proto::util::{expand_tilde, resolve_path, script_uses_bun};

/// Suffixes tried on PATH. Windows tools installed by npm are `.cmd` shims,
/// and CreateProcess alone never finds them.
fn path_extensions() -> &'static [&'static str] {
    #[cfg(windows)]
    {
        &["", ".exe", ".cmd", ".bat", ".com"]
    }
    #[cfg(not(windows))]
    {
        &[""]
    }
}

/// Locate a program on PATH (or an explicit relative/absolute path).
pub fn which(program: &str) -> Option<PathBuf> {
    let p = Path::new(program);
    let has_separator = program.contains('/') || (cfg!(windows) && program.contains('\\'));
    if p.is_absolute() || has_separator {
        if p.is_file() {
            return Some(p.to_path_buf());
        }
        return None;
    }
    let path = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path) {
        for extension in path_extensions() {
            let candidate = dir.join(format!("{program}{extension}"));
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

/// A POSIX shell that can run a Windows-path script. `C:\Windows\System32\bash.exe`
/// is the WSL launcher and the WindowsApps `bash.exe` is a Store stub; both fail
/// on a local script, so skip them and look for Git for Windows.
#[cfg(windows)]
fn posix_shell() -> Option<String> {
    let git_bash = |root: &std::ffi::OsStr| Path::new(root).join("Git\\bin\\bash.exe");
    for key in ["ProgramFiles", "ProgramW6432"] {
        if let Some(root) = std::env::var_os(key) {
            let candidate = git_bash(&root);
            if candidate.is_file() {
                return Some(candidate.to_string_lossy().to_string());
            }
        }
    }
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        let candidate = Path::new(&local).join("Programs\\Git\\bin\\bash.exe");
        if candidate.is_file() {
            return Some(candidate.to_string_lossy().to_string());
        }
    }
    which("bash")
        .filter(|path| {
            let text = path.to_string_lossy().to_ascii_lowercase();
            !text.contains("\\windows\\system32\\") && !text.contains("\\windowsapps\\")
        })
        .map(|path| path.to_string_lossy().to_string())
}

/// The program string to run for an interpreter. On Windows a `.cmd` shim
/// needs its full path, because `CreateProcess` does not try `.cmd`.
fn interpreter_program(name: &str) -> String {
    #[cfg(windows)]
    {
        if let Some(path) = which(name) {
            let is_exe = path
                .extension()
                .map(|ext| ext.eq_ignore_ascii_case("exe"))
                .unwrap_or(false);
            if !is_exe {
                return path.to_string_lossy().to_string();
            }
        }
    }
    name.to_string()
}

/// Interpreter inferred from the script extension, unless the user set one.
pub fn detect_interpreter(opts: &StartOptions) -> Result<Option<String>, String> {
    if opts.shell {
        return Ok(Some(shell_program().to_string()));
    }
    if let Some(explicit) = &opts.interpreter {
        let trimmed = explicit.trim();
        if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("none") {
            return Ok(None);
        }
        if which(trimmed).is_none() {
            return Err(format!(
                "interpreter `{trimmed}` was not found on PATH; install it or pass `--interpreter none`"
            ));
        }
        return Ok(Some(interpreter_program(trimmed)));
    }
    let script = opts.script.trim();
    #[cfg(windows)]
    {
        let ext = Path::new(script)
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if ext == "sh" || ext == "bash" {
            return match posix_shell() {
                Some(bash) => Ok(Some(bash)),
                None => Err(format!(
                    "cannot run {script}: no usable bash found (install Git for Windows) or pass `--interpreter`"
                )),
            };
        }
    }
    // A script that asks for Bun in its shebang runs under Bun, whatever its
    // extension says.
    if script_uses_bun(&resolve_script(opts, &resolve_cwd(opts))) && which("bun").is_some() {
        return Ok(Some("bun".to_string()));
    }
    let ext = Path::new(script)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let candidate = match ext.as_str() {
        "js" | "mjs" | "cjs" => "node",
        "ts" | "mts" | "cts" => {
            if which("tsx").is_some() {
                "tsx"
            } else if which("ts-node").is_some() {
                "ts-node"
            } else {
                return Err(format!(
                    "cannot run {script}: install `tsx` or `ts-node`, or pass `--interpreter`"
                ));
            }
        }
        // The Windows Store installs a `python3.exe` stub that opens the
        // Store; prefer the real `python.exe` when it exists.
        "py" if cfg!(windows) && which("python").is_some() => "python",
        "py" => "python3",
        "sh" | "bash" => "bash",
        "rb" => "ruby",
        "php" => "php",
        "pl" | "pm" => "perl",
        _ => return Ok(None),
    };
    if which(candidate).is_none() {
        return Err(format!(
            "cannot run {script}: `{candidate}` was not found on PATH (set `--interpreter` to override)"
        ));
    }
    Ok(Some(interpreter_program(candidate)))
}

fn interpreter_name(interpreter: &str) -> Option<&str> {
    Path::new(interpreter).file_name().and_then(|n| n.to_str())
}

pub fn is_node_interpreter(interpreter: &str) -> bool {
    interpreter_name(interpreter)
        .map(|n| n.eq_ignore_ascii_case("node") || n.eq_ignore_ascii_case("nodejs"))
        .unwrap_or(false)
}

pub fn is_bun_interpreter(interpreter: &str) -> bool {
    interpreter_name(interpreter)
        .map(|n| n.eq_ignore_ascii_case("bun"))
        .unwrap_or(false)
}

/// True when the app's interpreter can run Ferrite's wrapper.
pub fn has_wrapper(interpreter: &str) -> bool {
    is_node_interpreter(interpreter) || is_bun_interpreter(interpreter)
}

/// How a process is launched.
#[derive(Debug, Clone)]
pub enum Launch {
    Direct {
        program: String,
        args: Vec<String>,
    },
    /// A shell line, run by `cmd /d /s /c` or `/bin/sh -c`.
    Shell {
        line: String,
    },
    Wrapper {
        interpreter: String,
        wrapper: PathBuf,
        script: String,
        args: Vec<String>,
        config: serde_json::Value,
    },
}

impl Launch {
    pub fn is_wrapper(&self) -> bool {
        matches!(self, Launch::Wrapper { .. })
    }
}

pub fn resolve_cwd(opts: &StartOptions) -> PathBuf {
    match &opts.cwd {
        Some(cwd) if !cwd.trim().is_empty() => expand_tilde(cwd),
        _ => std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")),
    }
}

pub fn resolve_script(opts: &StartOptions, cwd: &Path) -> PathBuf {
    resolve_path(cwd, &opts.script)
}

/// Quote one argument for `cmd /c`. Single quotes are literal there, and a
/// doubled `"` survives because `/s` keeps the outer pair.
#[cfg(windows)]
pub fn cmd_line(line: &str) -> String {
    // `/d` skips AutoRun commands, `/s` strips only the outer quotes.
    format!("/d /s /c \"{line}\"")
}

/// Build a shell command for one pre-start task line.
pub fn shell_command(line: &str) -> tokio::process::Command {
    #[cfg(windows)]
    {
        let mut command = tokio::process::Command::new("cmd");
        command.raw_arg(cmd_line(line));
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
        command
    }
    #[cfg(not(windows))]
    {
        let mut command = tokio::process::Command::new("/bin/sh");
        command.arg("-c").arg(line);
        command
    }
}

/// True when the app needs the embedded Node wrapper for IPC.
pub fn uses_ipc(opts: &StartOptions) -> bool {
    opts.exec_mode == ExecMode::Cluster || opts.wait_ready || opts.shutdown_with_message
}

/// Choose direct execution or the embedded Node wrapper.
pub fn plan_launch(
    opts: &StartOptions,
    interpreter: Option<&str>,
    wrapper: &Path,
    instances: usize,
) -> Launch {
    if opts.shell {
        let mut line = opts.script.clone();
        for arg in &opts.args {
            line.push(' ');
            line.push_str(&shell_quote(arg));
        }
        return shell_launch(line);
    }

    let needs_wrapper = uses_ipc(opts);

    if let Some(interp) = interpreter {
        // The wrapper runs on every platform Ferrite supports: Node's cluster
        // module and Bun's `Bun.spawn` work on Windows too. A stop on Windows
        // ends the wrapper with `taskkill /T`, which reaches the workers.
        if needs_wrapper && has_wrapper(interp) {
            let mut config = serde_json::json!({
                "mode": if opts.exec_mode.is_cluster() { "cluster" } else { "fork" },
                "instances": instances,
                "killTimeout": opts.kill_timeout,
                "listenTimeout": opts.listen_timeout,
                "shutdownWithMessage": opts.shutdown_with_message,
            });
            // Bun cluster workers get the HTTP port-sharing preload. It only
            // changes apps that listen with node:http.
            if is_bun_interpreter(interp) && opts.exec_mode.is_cluster() {
                let preload = wrapper
                    .parent()
                    .unwrap_or_else(|| Path::new("."))
                    .join("http_share.js");
                config["preload"] =
                    serde_json::Value::String(preload.to_string_lossy().to_string());
            }
            return Launch::Wrapper {
                interpreter: interp.to_string(),
                wrapper: wrapper.to_path_buf(),
                script: resolve_script(opts, &resolve_cwd(opts))
                    .to_string_lossy()
                    .to_string(),
                args: opts.args.clone(),
                config,
            };
        }
    }

    match interpreter {
        Some(interp) => {
            let mut args = opts.interpreter_args.clone();
            args.push(
                resolve_script(opts, &resolve_cwd(opts))
                    .to_string_lossy()
                    .to_string(),
            );
            args.extend(opts.args.iter().cloned());
            Launch::Direct {
                program: interp.to_string(),
                args,
            }
        }
        None => Launch::Direct {
            program: resolve_script(opts, &resolve_cwd(opts))
                .to_string_lossy()
                .to_string(),
            args: opts.args.clone(),
        },
    }
}

pub fn shell_quote(arg: &str) -> String {
    // cmd.exe has no single quotes and treats `\\"` literally, so Windows
    // needs double quotes and no inner escaping.
    if cfg!(windows) {
        if arg.is_empty() {
            return "\"\"".to_string();
        }
        let safe = arg
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_./:=@,+\\".contains(c));
        if safe {
            arg.to_string()
        } else {
            format!("\"{arg}\"")
        }
    } else if arg.is_empty() {
        "''".to_string()
    } else if arg
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || "-_./:=@,+".contains(c))
    {
        arg.to_string()
    } else {
        format!("'{}'", arg.replace('\'', "'\\''"))
    }
}

/// Environment additions handed to the child (the daemon's own environment is
/// inherited and merged by the OS).
pub fn injected_env(
    paths: &Paths,
    opts: &StartOptions,
    id: i64,
    instance: usize,
    extra: &BTreeMap<String, String>,
    selected_env: Option<&str>,
) -> BTreeMap<String, String> {
    let mut env = opts.merge_env(selected_env);
    for (k, v) in extra {
        env.insert(k.clone(), v.clone());
    }
    let home = paths.home().display().to_string();
    let name = opts.app_name();
    env.insert("FERRITE_HOME".into(), home.clone());
    env.insert("PM2_HOME".into(), home);
    env.insert("FERRITE_ID".into(), id.to_string());
    env.insert("pm_id".into(), id.to_string());
    env.insert("FERRITE_NAME".into(), name.clone());
    env.insert("name".into(), name);
    env.insert("FERRITE_INSTANCE_ID".into(), instance.to_string());
    env.insert("PM2_USAGE".into(), "true".into());
    env.insert(opts.instance_var().to_string(), instance.to_string());
    if let Some(var) = &opts.increment_var {
        if let Some(current) = env.get(var).and_then(|v| v.trim().parse::<i64>().ok()) {
            env.insert(var.clone(), (current + instance as i64).to_string());
        }
    }
    if !opts.filter_env.is_empty() {
        let patterns = opts.filter_env.clone();
        env.retain(|k, _| !patterns.iter().any(|p| filter_matches(p, k)));
    }
    env
}

fn filter_matches(pattern: &str, key: &str) -> bool {
    match pattern.strip_suffix('*') {
        Some(prefix) => key.starts_with(prefix),
        None => pattern == key,
    }
}

/// Build the child command, in its own session so the whole tree can be
/// signalled.
pub fn build_command(
    opts: &StartOptions,
    cwd: &Path,
    env: &BTreeMap<String, String>,
    launch: &Launch,
) -> io::Result<Command> {
    let mut cmd = match launch {
        Launch::Direct { program, args } => {
            let mut c = Command::new(program);
            c.args(args);
            c
        }
        Launch::Shell { line } => {
            #[cfg(windows)]
            {
                use std::os::windows::process::CommandExt;
                let mut c = Command::new("cmd");
                c.raw_arg(cmd_line(line));
                c
            }
            #[cfg(not(windows))]
            {
                let mut c = Command::new("/bin/sh");
                c.arg("-c").arg(line);
                c
            }
        }
        Launch::Wrapper {
            interpreter,
            wrapper,
            script,
            args,
            config,
            ..
        } => {
            let mut c = Command::new(interpreter);
            // Node gets its own startup flags; Bun has no `--max-old-space-size`.
            c.arg(wrapper).arg(script).args(args);
            c.env(
                "FE_WRAPPER_CONFIG",
                serde_json::to_string(config).unwrap_or_else(|_| "{}".into()),
            );
            c
        }
    };
    cmd.current_dir(cwd);
    for (k, v) in env {
        cmd.env(k, v);
    }
    // The daemon has no console; without this flag every app gets its own
    // console window, and a restart loop fills the desktop.
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd.stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    #[cfg(unix)]
    unsafe {
        cmd.pre_exec(|| {
            if libc::setsid() == -1 {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        });
    }
    let _ = opts;
    Ok(cmd)
}

/// Build a container engine command (`docker run ...`) with the same stdio
/// and session setup as a local app.
pub fn build_engine_command(program: &str, args: &[String], cwd: &Path) -> io::Result<Command> {
    let mut cmd = Command::new(program);
    cmd.args(args);
    cmd.current_dir(cwd);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd.stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    #[cfg(unix)]
    unsafe {
        cmd.pre_exec(|| {
            if libc::setsid() == -1 {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        });
    }
    Ok(cmd)
}

/// Keep a child process from opening a console window on Windows.
pub fn hide_window(cmd: &mut std::process::Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(not(windows))]
    let _ = cmd;
}

/// The shell used for `--shell` apps.
pub fn shell_program() -> &'static str {
    if cfg!(windows) {
        "cmd"
    } else {
        "/bin/sh"
    }
}

fn shell_launch(line: String) -> Launch {
    Launch::Shell { line }
}

/// Ask an app and its children to stop cleanly.
pub fn interrupt(pid: u32) {
    #[cfg(unix)]
    {
        if !signal_group(pid as i32, libc::SIGINT) {
            signal_pid(pid as i32, libc::SIGINT);
        }
    }
    #[cfg(not(unix))]
    {
        let mut cmd = std::process::Command::new("taskkill");
        cmd.args(["/PID", &pid.to_string(), "/T"]);
        hide_window(&mut cmd);
        let _ = cmd.status();
    }
}

/// Send a signal number to an app. Windows has no signals, so the app and its
/// children stop at once.
pub fn signal(pid: u32, sig: i32) -> bool {
    #[cfg(unix)]
    {
        signal_group(pid as i32, sig) || signal_pid(pid as i32, sig)
    }
    #[cfg(not(unix))]
    {
        let _ = sig;
        terminate(pid);
        true
    }
}

/// Force an app and its children to stop.
pub fn terminate(pid: u32) {
    #[cfg(unix)]
    {
        if !signal_group(pid as i32, libc::SIGKILL) {
            signal_pid(pid as i32, libc::SIGKILL);
        }
    }
    #[cfg(not(unix))]
    {
        let mut cmd = std::process::Command::new("taskkill");
        cmd.args(["/PID", &pid.to_string(), "/T", "/F"]);
        hide_window(&mut cmd);
        let _ = cmd.status();
    }
}

/// Send a signal to a whole process group. Returns false when the group is
/// already gone.
#[cfg(unix)]
pub fn signal_group(pgid: i32, sig: i32) -> bool {
    if pgid <= 1 {
        return false;
    }
    unsafe { libc::killpg(pgid, sig) == 0 }
}

#[cfg(unix)]
pub fn signal_pid(pid: i32, sig: i32) -> bool {
    if pid <= 1 {
        return false;
    }
    unsafe { libc::kill(pid, sig) == 0 }
}

/// Dump the daemon's own environment (used for `--reload-env`).
pub fn current_env() -> BTreeMap<String, String> {
    std::env::vars().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn shell_quoting() {
        assert_eq!(shell_quote("plain"), "plain");
        assert_eq!(shell_quote("a b"), "'a b'");
        assert_eq!(shell_quote("it's"), "'it'\\''s'");
    }

    #[cfg(windows)]
    #[test]
    fn shell_quoting() {
        assert_eq!(shell_quote("plain"), "plain");
        assert_eq!(shell_quote("a b"), "\"a b\"");
        assert_eq!(
            shell_quote("C:\\Program Files\\node.exe"),
            "\"C:\\Program Files\\node.exe\""
        );
    }

    #[test]
    fn detected_interpreter_for_known_extensions() {
        let opts = StartOptions::new("app.py");
        match detect_interpreter(&opts) {
            Ok(Some(i)) => {
                #[cfg(unix)]
                assert_eq!(i, "python3");
                #[cfg(windows)]
                {
                    // Windows prefers `python` over the Store `python3` stub.
                    let name = Path::new(&i)
                        .file_stem()
                        .and_then(|stem| stem.to_str())
                        .unwrap_or_default()
                        .to_ascii_lowercase();
                    assert!(name == "python" || name == "python3", "got {i}");
                }
            }
            Ok(None) => panic!("expected a Python interpreter"),
            Err(_) => panic!("a Python interpreter should be present on this machine"),
        }
        let opts = StartOptions::new("run");
        assert_eq!(detect_interpreter(&opts).unwrap(), None);
        let mut opts = StartOptions::new("app.js");
        opts.interpreter = Some("none".into());
        assert_eq!(detect_interpreter(&opts).unwrap(), None);
    }

    #[test]
    fn env_injection_includes_aliases() {
        let paths = Paths::at("/tmp/ferrite-env-test");
        let mut opts = StartOptions::new("api.js");
        opts.name = Some("api".into());
        opts.env.insert("PORT".into(), "3000".into());
        opts.increment_var = Some("PORT".into());
        let env = injected_env(&paths, &opts, 4, 2, &BTreeMap::new(), None);
        assert_eq!(env.get("pm_id").unwrap(), "4");
        assert_eq!(env.get("FERRITE_ID").unwrap(), "4");
        assert_eq!(env.get("PM2_HOME").unwrap(), paths.home().to_str().unwrap());
        assert_eq!(env.get("PORT").unwrap(), "3002");
        assert_eq!(env.get("NODE_APP_INSTANCE").unwrap(), "2");
    }

    #[test]
    fn filter_env_strips_prefixes() {
        let paths = Paths::at("/tmp/ferrite-env-test2");
        let mut opts = StartOptions::new("a.js");
        opts.env.insert("SECRET_TOKEN".into(), "x".into());
        opts.env.insert("PUBLIC".into(), "y".into());
        opts.filter_env = vec!["SECRET_*".into()];
        let env = injected_env(&paths, &opts, 1, 0, &BTreeMap::new(), None);
        assert!(!env.contains_key("SECRET_TOKEN"));
        assert!(env.contains_key("PUBLIC"));
    }

    #[test]
    fn ipc_wrapper_detection() {
        let mut opts = StartOptions::new("a.js");
        assert!(!uses_ipc(&opts));
        opts.wait_ready = true;
        assert!(uses_ipc(&opts));
        opts.wait_ready = false;
        opts.shutdown_with_message = true;
        assert!(uses_ipc(&opts));
        opts.shutdown_with_message = false;
        opts.exec_mode = ExecMode::Cluster;
        assert!(uses_ipc(&opts));
    }

    #[cfg(unix)]
    #[test]
    fn cluster_node_uses_wrapper() {
        let mut opts = StartOptions::new("server.js");
        opts.exec_mode = ExecMode::Cluster;
        let launch = plan_launch(&opts, Some("node"), Path::new("/tmp/wrapper.js"), 2);
        match launch {
            Launch::Wrapper {
                interpreter,
                wrapper,
                config,
                ..
            } => {
                assert_eq!(interpreter, "node");
                assert!(wrapper.ends_with("wrapper.js"));
                assert_eq!(config["mode"], "cluster");
                assert_eq!(config["instances"], 2);
                assert!(
                    config.get("preload").is_none(),
                    "the HTTP port-sharing preload is Bun only"
                );
            }
            other => panic!("expected the wrapper, got {other:?}"),
        }
    }

    #[test]
    fn cluster_bun_uses_the_same_wrapper() {
        let mut opts = StartOptions::new("server.ts");
        opts.exec_mode = ExecMode::Cluster;
        // A temp path works on every platform; `/tmp` only exists on Unix.
        let wrapper_path = std::env::temp_dir().join("wrapper.js");
        let launch = plan_launch(&opts, Some("bun"), &wrapper_path, 3);
        match launch {
            Launch::Wrapper {
                interpreter,
                wrapper,
                config,
                ..
            } => {
                assert_eq!(interpreter, "bun");
                assert!(wrapper.ends_with("wrapper.js"));
                assert_eq!(config["instances"], 3);
                let preload = config["preload"]
                    .as_str()
                    .expect("bun cluster sets a preload");
                let expected = wrapper_path.parent().unwrap().join("http_share.js");
                assert_eq!(
                    Path::new(preload),
                    expected.as_path(),
                    "the preload sits beside the wrapper"
                );
            }
            other => panic!("expected the wrapper, got {other:?}"),
        }
    }

    #[test]
    fn bun_fork_has_no_http_preload() {
        let mut opts = StartOptions::new("app.ts");
        opts.wait_ready = true;
        let launch = plan_launch(&opts, Some("bun"), Path::new("/tmp/wrapper.js"), 1);
        match launch {
            Launch::Wrapper { config, .. } => {
                assert_eq!(config["mode"], "fork");
                assert!(config.get("preload").is_none());
            }
            other => panic!("expected the wrapper, got {other:?}"),
        }
    }

    #[test]
    fn fork_node_runs_directly() {
        let opts = StartOptions::new("server.js");
        let launch = plan_launch(&opts, Some("node"), Path::new("/tmp/wrapper.js"), 1);
        match launch {
            Launch::Direct { program, args } => {
                assert_eq!(program, "node");
                assert!(args[0].ends_with("server.js"));
            }
            other => panic!("expected direct, got {other:?}"),
        }
    }
}
