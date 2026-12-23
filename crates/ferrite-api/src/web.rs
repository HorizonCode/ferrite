//! Web UI + HTTP JSON API, served by the Ferrite daemon.
//!
//! Routes:
//!   GET  /                           embedded SPA
//!   GET  /api/processes              process list
//!   POST /api/processes              create a process or start an ecosystem
//!   GET  /api/processes/:id          one process
//!   POST /api/processes/:id/restart  restart
//!   POST /api/processes/:id/restart-env  restart with the daemon environment
//!   POST /api/processes/:id/stop     stop
//!   POST /api/processes/:id/start    start a stopped process
//!   POST /api/processes/:id/reload   reload
//!   POST /api/processes/:id/reload-env  reload with the daemon environment
//!   POST /api/processes/:id/input    write one line to stdin (JSON)
//!   POST /api/processes/:id/reset    reset restart counters
//!   POST /api/processes/:id/delete   delete
//!   POST /api/processes/:id/modules/:name/enable   switch a module on
//!   POST /api/processes/:id/modules/:name/disable  switch a module off
//!   GET  /api/setup                  first-run status and detection
//!   POST /api/setup                  preview, migrate, boot entry or skip
//!   POST /api/setup/cancel           stop the running setup command
//!   GET  /api/setup/progress         setup progress, warnings and output
//!   POST /api/session                set the HttpOnly cookie the streams use
//!   GET  /api/events                 SSE process list and event stream
//!   GET  /api/logs/:id               SSE log stream (last lines, then live)
//!   GET  /api/fs?path=...            list a server directory
//!   GET  /api/secrets                secret names (never values)
//!   POST /api/secrets                set one secret (JSON)
//!   POST /api/secrets/delete         remove one secret (JSON)
//!   GET  /api/config                 stored settings and the known keys
//!   POST /api/config                 set one setting (JSON)
//!   GET  /api/ports                  ports each app declares, with a probe
//!   GET  /api/doctor                 the checks of `fe doctor`
//!   GET  /api/logs/:id/search        search the log files of one app
//!   GET  /api/alert/card.png         the alert card, as the embed shows it
//!
//! `/processes...` and `/logs/:id` remain as aliases for older clients. Static
//! assets are embedded in the binary by `ferrite-assets`; requests without a
//! file extension fall back to `index.html`.

use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;

use anyhow::{Context, Result, anyhow};
use ferrite_proto::config::{GlobalConfig, SETTINGS};
use ferrite_proto::doctor::{Check, Level as CheckLevel};
use ferrite_proto::ecosystem::Ecosystem;
use ferrite_proto::events::{Event, Subscription};
use ferrite_proto::lock::FileLock;
use ferrite_proto::logsearch;
use ferrite_proto::paths::Paths;
use ferrite_proto::record::ProcStatus;
use ferrite_proto::rpc::{Command, Reply};
use ferrite_proto::secrets;
use ferrite_proto::setup;
use ferrite_proto::util::now_ms;
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};

use crate::client::{Bus, Client};

pub const DEFAULT_PORT: u16 = 9615;

/// The token the web listener accepts, and a counter that changes when the
/// token does. `fe web:rotate` replaces the token: the next request of every
/// open session fails, and every open event stream ends.
#[derive(Clone)]
pub struct TokenState {
    token: Arc<RwLock<Option<String>>>,
    generation: Arc<AtomicU64>,
}

impl TokenState {
    pub fn new(token: Option<String>) -> Self {
        TokenState {
            token: Arc::new(RwLock::new(token)),
            generation: Arc::new(AtomicU64::new(0)),
        }
    }

    pub fn current(&self) -> Option<String> {
        self.token.read().map(|token| token.clone()).unwrap_or(None)
    }

    /// Goes up by one each time the token is replaced.
    pub fn generation(&self) -> u64 {
        self.generation.load(Ordering::SeqCst)
    }

    pub fn replace(&self, token: String) {
        if let Ok(mut slot) = self.token.write() {
            *slot = Some(token);
            self.generation.fetch_add(1, Ordering::SeqCst);
        }
    }
}

pub async fn serve(addr: SocketAddr, token: Option<String>) -> Result<()> {
    let listener = TcpListener::bind(addr)
        .await
        .map_err(|e| anyhow!("cannot bind the web server to {addr}: {e}"))?;
    serve_listener(listener, TokenState::new(token)).await
}

/// Serve an already-bound listener. The daemon uses this so it can report the
/// actual address (including ephemeral ports) before accepting requests.
pub async fn serve_listener(listener: TcpListener, state: TokenState) -> Result<()> {
    let addr = listener.local_addr()?;
    println!("ferrite web UI listening on http://{addr}");
    loop {
        match listener.accept().await {
            Ok((stream, _)) => {
                let state = state.clone();
                tokio::spawn(async move {
                    let _ = handle(stream, state).await;
                });
            }
            Err(_) => tokio::time::sleep(std::time::Duration::from_millis(20)).await,
        }
    }
}

/// Load the daemon's web token, creating a private random token when absent.
pub fn load_or_create_token(path: &Path) -> Result<String> {
    if let Some(token) = read_token(path)? {
        return Ok(token);
    }
    let token = random_token().context("cannot generate a web access token")?;
    write_private(path, &token)
        .with_context(|| format!("cannot write the web token to {}", path.display()))?;
    Ok(token)
}

/// Write a new random token. The running listener takes it through
/// [`TokenState::replace`], which also signs out the open sessions.
pub fn rotate_token(path: &Path) -> Result<String> {
    let token = random_token().context("cannot generate a web access token")?;
    write_private(path, &token)
        .with_context(|| format!("cannot write the web token to {}", path.display()))?;
    Ok(token)
}

/// Read the web token if the file exists and contains a usable value.
pub fn read_token(path: &Path) -> Result<Option<String>> {
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => {
            return Err(error)
                .with_context(|| format!("cannot read the web token {}", path.display()));
        }
    };
    let token = text.trim();
    if token.len() < 32 {
        return Ok(None);
    }
    restrict_permissions(path);
    Ok(Some(token.to_string()))
}

fn random_token() -> io::Result<String> {
    Ok(ferrite_proto::endpoint::new_token())
}

fn write_private(path: &Path, token: &str) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension(format!("tmp.{}", std::process::id()));
    let _ = fs::remove_file(&tmp);
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(&tmp)?;
    file.write_all(token.as_bytes())?;
    file.write_all(b"\n")?;
    file.sync_all()?;
    fs::rename(&tmp, path)?;
    restrict_permissions(path);
    Ok(())
}

fn restrict_permissions(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o600));
    }
    #[cfg(not(unix))]
    let _ = path;
}

struct RequestInfo {
    method: String,
    path: String,
    query: String,
    bearer: Option<String>,
    cookie: Option<String>,
    body: Vec<u8>,
}

#[derive(Serialize)]
struct FsEntry {
    name: String,
    path: String,
    is_dir: bool,
}

#[derive(Serialize)]
struct FsListing {
    path: String,
    parent: Option<String>,
    home: String,
    entries: Vec<FsEntry>,
    truncated: bool,
}

#[derive(Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case")]
#[allow(clippy::large_enum_variant)]
enum CreateRequest {
    Custom {
        app: ferrite_proto::config::StartOptions,
        #[serde(default)]
        env: Option<String>,
        #[serde(default)]
        force: bool,
    },
    Ecosystem {
        path: String,
        #[serde(default)]
        env: Option<String>,
        #[serde(default)]
        only: Vec<String>,
        #[serde(default)]
        force: bool,
    },
}

async fn read_request(stream: &mut TcpStream) -> Option<RequestInfo> {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 2048];
    let header_end = loop {
        let n = stream.read(&mut chunk).await.ok()?;
        if n == 0 {
            return None;
        }
        buf.extend_from_slice(&chunk[..n]);
        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break pos + 4;
        }
        if buf.len() > 64 * 1024 {
            return None;
        }
    };
    let head = String::from_utf8_lossy(&buf[..header_end]).to_string();
    let mut lines = head.split("\r\n");
    let start = lines.next()?;
    let mut parts = start.split_whitespace();
    let method = parts.next()?.to_string();
    let target = parts.next()?;
    let (path, query) = match target.split_once('?') {
        Some((path, query)) => (path.to_string(), query.to_string()),
        None => (target.to_string(), String::new()),
    };
    let mut bearer = None;
    let mut cookie: Option<String> = None;
    let mut content_length = 0usize;
    for line in lines {
        if let Some((key, value)) = line.split_once(':') {
            if key.eq_ignore_ascii_case("authorization") {
                bearer = Some(value.trim().to_string());
            }
            if key.eq_ignore_ascii_case("x-ferrite-token") {
                bearer = Some(format!("Bearer {}", value.trim()));
            }
            if key.eq_ignore_ascii_case("cookie") {
                cookie = Some(match cookie {
                    Some(mut existing) => {
                        existing.push_str("; ");
                        existing.push_str(value.trim());
                        existing
                    }
                    None => value.trim().to_string(),
                });
            }
            if key.eq_ignore_ascii_case("content-length") {
                content_length = value.trim().parse().unwrap_or(0);
            }
        }
    }
    if content_length > 64 * 1024 {
        return None;
    }
    let mut body = buf[header_end..].to_vec();
    while body.len() < content_length {
        let n = stream.read(&mut chunk).await.ok()?;
        if n == 0 {
            break;
        }
        body.extend_from_slice(&chunk[..n]);
    }
    body.truncate(content_length);
    Some(RequestInfo {
        method,
        path,
        query,
        bearer,
        cookie,
        body,
    })
}

/// The cookie the dashboard gets from `POST /api/session` for its streams.
const SESSION_COOKIE: &str = "ferrite_web_token";

fn authorized(info: &RequestInfo, expected: Option<&str>) -> bool {
    let Some(expected) = expected else {
        return true;
    };
    let bearer = info
        .bearer
        .as_deref()
        .and_then(|value| value.strip_prefix("Bearer "))
        .unwrap_or("")
        .trim();
    if constant_time_eq(bearer.as_bytes(), expected.as_bytes()) {
        return true;
    }
    // `EventSource` cannot set headers, so the dashboard exchanges its Bearer
    // token for an HttpOnly cookie and the streams send that cookie. No route
    // takes the token in the query, so the token stays out of URLs and logs.
    info.cookie
        .as_deref()
        .and_then(|header| cookie_value(header, SESSION_COOKIE))
        .is_some_and(|candidate| constant_time_eq(candidate.as_bytes(), expected.as_bytes()))
}

fn cookie_value(header: &str, name: &str) -> Option<String> {
    header.split(';').find_map(|pair| {
        let (key, value) = pair.split_once('=')?;
        if key.trim() == name {
            Some(value.trim().to_string())
        } else {
            None
        }
    })
}

fn constant_time_eq(left: &[u8], right: &[u8]) -> bool {
    if left.len() != right.len() {
        return false;
    }
    let mut difference = 0u8;
    for (left, right) in left.iter().zip(right) {
        difference |= left ^ right;
    }
    difference == 0
}

fn query_param(query: &str, key: &str) -> Option<String> {
    query.split('&').find_map(|pair| {
        let (name, value) = pair.split_once('=')?;
        if name == key {
            Some(percent_decode(value))
        } else {
            None
        }
    })
}

fn percent_decode(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        match bytes[index] {
            b'%' if index + 2 < bytes.len() => {
                let hex = std::str::from_utf8(&bytes[index + 1..index + 3]).ok();
                if let Some(byte) = hex.and_then(|hex| u8::from_str_radix(hex, 16).ok()) {
                    out.push(byte);
                    index += 3;
                    continue;
                }
                out.push(b'%');
                index += 1;
            }
            b'+' => {
                out.push(b' ');
                index += 1;
            }
            byte => {
                out.push(byte);
                index += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).to_string()
}

/// Browsers cannot provide a shell environment, so web env actions refresh with
/// the environment the daemon itself was launched with.
fn daemon_env() -> BTreeMap<String, String> {
    std::env::vars().collect()
}

/// The running first-run migration, as reported to the dashboard.
#[derive(Clone, Serialize)]
struct SetupProgress {
    action: String,
    running: bool,
    done: bool,
    ok: bool,
    error: Option<String>,
    started_at: i64,
    last_line_at: i64,
    lines: Vec<String>,
    warnings: Vec<String>,
    apps_started: usize,
    preview: bool,
}

static SETUP_JOB: Mutex<Option<SetupProgress>> = Mutex::new(None);

/// Set by the cancel route; the running child is killed on the next tick.
static SETUP_CANCEL: AtomicBool = AtomicBool::new(false);

/// A migration that runs longer than this is stopped and reported as failed.
const SETUP_TIMEOUT: Duration = Duration::from_secs(300);

/// The timeout, with an environment override for tests.
fn setup_timeout() -> Duration {
    std::env::var("FERRITE_SETUP_TIMEOUT_SECS")
        .ok()
        .and_then(|value| value.parse::<u64>().ok())
        .filter(|secs| *secs > 0)
        .map(Duration::from_secs)
        .unwrap_or(SETUP_TIMEOUT)
}

fn duration_label(duration: Duration) -> String {
    let secs = duration.as_secs();
    if secs >= 60 {
        let minutes = secs / 60;
        if minutes == 1 {
            "1 minute".to_string()
        } else {
            format!("{minutes} minutes")
        }
    } else if secs == 1 {
        "1 second".to_string()
    } else {
        format!("{secs} seconds")
    }
}

fn setup_progress() -> Option<SetupProgress> {
    SETUP_JOB.lock().ok().and_then(|job| job.clone())
}

fn set_setup_progress(job: Option<SetupProgress>) {
    if let Ok(mut guard) = SETUP_JOB.lock() {
        *guard = job;
    }
}

/// Check and claim the job in one lock, so two requests cannot both start one.
fn begin_setup_job(action: &str, preview: bool) -> bool {
    let Ok(mut guard) = SETUP_JOB.lock() else {
        return false;
    };
    if guard.as_ref().is_some_and(|job| job.running) {
        return false;
    }
    let started = now_ms();
    SETUP_CANCEL.store(false, Ordering::Relaxed);
    *guard = Some(SetupProgress {
        action: action.to_string(),
        running: true,
        done: false,
        ok: false,
        error: None,
        started_at: started,
        last_line_at: started,
        lines: Vec::new(),
        warnings: Vec::new(),
        apps_started: 0,
        preview,
    });
    true
}

fn push_setup_line(line: &str) {
    let line = line.trim_end();
    if line.is_empty() {
        return;
    }
    if let Ok(mut guard) = SETUP_JOB.lock() {
        if let Some(job) = guard.as_mut() {
            let trimmed = line.trim();
            if trimmed.starts_with('!') || trimmed.to_ascii_lowercase().contains("warning") {
                job.warnings.push(trimmed.to_string());
                if job.warnings.len() > 100 {
                    job.warnings.drain(0..job.warnings.len() - 100);
                }
            }
            if trimmed.starts_with('●') {
                job.apps_started += 1;
            }
            job.lines.push(line.to_string());
            job.last_line_at = now_ms();
            if job.lines.len() > 500 {
                job.lines.drain(0..job.lines.len() - 500);
            }
        }
    }
}

fn split_only(values: &[String]) -> Vec<String> {
    values
        .iter()
        .flat_map(|value| value.split(','))
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
        .collect()
}

fn finish_setup_job_error(message: String) {
    if let Ok(mut guard) = SETUP_JOB.lock() {
        if let Some(job) = guard.as_mut() {
            job.running = false;
            job.done = true;
            job.ok = false;
            job.error = Some(message);
        }
    }
}

async fn run_setup_job(action: String, only: Vec<String>) {
    let paths = Paths::new();
    let _lock = match FileLock::try_acquire(&paths.setup_lock_file()) {
        Ok(Some(lock)) => lock,
        Ok(None) => {
            finish_setup_job_error("setup is already running in another process".to_string());
            return;
        }
        Err(error) => {
            finish_setup_job_error(format!("cannot lock setup: {error}"));
            return;
        }
    };
    let preview = action.ends_with("-preview");
    let timeout = setup_timeout();
    let result = match tokio::time::timeout(timeout, run_setup_action(&action, &only)).await {
        Ok(result) => result,
        Err(_) => Err(anyhow!(
            "setup timed out after {}; the command was stopped",
            duration_label(timeout)
        )),
    };
    let cancelled = SETUP_CANCEL.load(Ordering::Relaxed);
    SETUP_CANCEL.store(false, Ordering::Relaxed);
    if let Ok(mut guard) = SETUP_JOB.lock() {
        if let Some(job) = guard.as_mut() {
            job.running = false;
            job.done = true;
            match result {
                Ok(()) => {
                    job.ok = true;
                    if !preview && action != "boot" {
                        let _ = setup::mark_done(&paths);
                    }
                }
                Err(error) => {
                    job.ok = false;
                    job.error = Some(if cancelled {
                        "setup cancelled".to_string()
                    } else {
                        error.to_string()
                    });
                }
            }
        }
    }
}

async fn run_setup_action(action: &str, only: &[String]) -> Result<()> {
    match action {
        "pm2" => run_setup_pm2(only).await,
        "containers" => run_setup_cli(&["import-containers"], only).await,
        "pm2-preview" => run_setup_cli(&["import", "--dry-run"], only).await,
        "containers-preview" => run_setup_cli(&["import-containers", "--dry-run"], only).await,
        "boot" => run_setup_cli(&["startup", "--install"], &[]).await,
        _ => Ok(()),
    }
}

/// The `fe` binary next to `fe-daemon`, or the first one on PATH.
fn cli_binary() -> Option<PathBuf> {
    let name = if cfg!(windows) { "fe.exe" } else { "fe" };
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let candidate = dir.join(name);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    std::env::var_os("PATH").and_then(|path| {
        std::env::split_paths(&path)
            .map(|dir| dir.join(name))
            .find(|candidate| candidate.is_file())
    })
}

/// Kills the setup command and every child it started. The command runs in
/// its own process group, so a child that holds the output pipe cannot keep
/// the job alive after Cancel or a timeout.
struct SetupGroup(Option<u32>);

impl SetupGroup {
    fn disarm(&mut self) {
        self.0 = None;
    }
}

impl Drop for SetupGroup {
    fn drop(&mut self) {
        if let Some(pid) = self.0 {
            kill_setup_group(pid);
        }
    }
}

#[cfg(unix)]
fn kill_setup_group(pid: u32) {
    unsafe {
        libc::kill(-(pid as i32), libc::SIGKILL);
    }
}

#[cfg(not(unix))]
fn kill_setup_group(_pid: u32) {}

/// Run a normal `fe` migration command and stream each output line.
async fn run_setup_cli(args: &[&str], only: &[String]) -> Result<()> {
    let binary = cli_binary()
        .ok_or_else(|| anyhow!("cannot find the `fe` binary next to `fe-daemon` or on PATH"))?;
    let only = split_only(only);
    let mut command = tokio::process::Command::new(binary);
    command
        .args(args)
        .env("NO_COLOR", "1")
        .kill_on_drop(true)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for name in &only {
        command.arg("--only").arg(name);
    }
    #[cfg(unix)]
    command.process_group(0);
    #[cfg(windows)]
    {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let mut label = args.join(" ");
    if !only.is_empty() {
        label = format!("{label} --only {}", only.join(","));
    }
    push_setup_line(&format!("$ fe {label}"));
    let mut child = command
        .spawn()
        .with_context(|| format!("cannot run `fe {label}`"))?;
    let child_pid = child.id();
    let mut group = SetupGroup(child_pid);
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| anyhow!("cannot read the `fe` output"))?;
    let stderr = child
        .stderr
        .take()
        .ok_or_else(|| anyhow!("cannot read the `fe` output"))?;
    let mut out_lines = BufReader::new(stdout).lines();
    let mut err_lines = BufReader::new(stderr).lines();
    let mut out_done = false;
    let mut err_done = false;
    let mut last_out = String::new();
    let mut last_err = String::new();
    let mut cancel_tick = tokio::time::interval(Duration::from_millis(200));
    while !out_done || !err_done {
        tokio::select! {
            _ = cancel_tick.tick() => {
                if SETUP_CANCEL.load(Ordering::Relaxed) {
                    if let Some(pid) = child_pid {
                        kill_setup_group(pid);
                    } else {
                        let _ = child.start_kill();
                    }
                }
            }
            line = out_lines.next_line(), if !out_done => {
                match line {
                    Ok(Some(text)) => {
                        last_out = text.trim().to_string();
                        push_setup_line(&text);
                    }
                    _ => out_done = true,
                }
            }
            line = err_lines.next_line(), if !err_done => {
                match line {
                    Ok(Some(text)) => {
                        last_err = text.trim().to_string();
                        push_setup_line(&text);
                    }
                    _ => err_done = true,
                }
            }
        }
    }
    let status = child
        .wait()
        .await
        .context("cannot wait for the setup command")?;
    group.disarm();
    if SETUP_CANCEL.load(Ordering::Relaxed) {
        return Err(anyhow!("setup cancelled"));
    }
    if !status.success() {
        let detail = if !last_err.is_empty() {
            last_err
        } else {
            last_out
        };
        let detail = detail
            .trim_start_matches('✗')
            .trim_start_matches('!')
            .trim();
        if detail.is_empty() {
            return Err(anyhow!("`fe {}` exited with {status}", args.join(" ")));
        }
        return Err(anyhow!("`fe {}` failed: {detail}", args.join(" ")));
    }
    Ok(())
}

/// Take over a live PM2, or import its saved dump when PM2 is stopped.
async fn run_setup_pm2(only: &[String]) -> Result<()> {
    if !setup::pm2_live() {
        return run_setup_cli(&["import"], only).await;
    }
    match run_setup_cli(&["takeover"], only).await {
        Ok(()) => Ok(()),
        Err(first) => {
            if setup::pm2_live() {
                // PM2 still owns the apps, so an import would start copies.
                return Err(anyhow!(
                    "{first}\nPM2 is still running; stop it with `pm2 kill`, then try `fe import`"
                ));
            }
            push_setup_line(&format!("takeover failed: {first}"));
            push_setup_line("trying the saved PM2 dump");
            run_setup_cli(&["import"], only).await
        }
    }
}

fn home_directory() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_dir())
        .or_else(|| std::env::current_dir().ok())
}

fn expand_server_path(value: &str) -> PathBuf {
    let value = value.trim();
    if value.is_empty() || value == "~" {
        return home_directory().unwrap_or_else(|| PathBuf::from("/"));
    }
    if let Some(rest) = value.strip_prefix("~/") {
        if let Some(home) = home_directory() {
            return home.join(rest);
        }
    }
    PathBuf::from(value)
}

fn fs_listing(requested: Option<String>) -> Result<FsListing> {
    let home = home_directory().unwrap_or_else(|| PathBuf::from("/"));
    let requested = requested
        .filter(|path| !path.trim().is_empty())
        .map(|path| expand_server_path(&path))
        .unwrap_or_else(|| home.clone());
    let path = fs::canonicalize(&requested)
        .with_context(|| format!("cannot open {}", requested.display()))?;
    if !path.is_dir() {
        return Err(anyhow!("{} is not a directory", path.display()));
    }

    let mut entries = Vec::new();
    let mut truncated = false;
    for entry in fs::read_dir(&path)?.flatten() {
        if entries.len() >= 1_000 {
            truncated = true;
            break;
        }
        let entry_path = entry.path();
        let is_dir = entry.file_type().map(|kind| kind.is_dir()).unwrap_or(false)
            || fs::metadata(&entry_path)
                .map(|metadata| metadata.is_dir())
                .unwrap_or(false);
        entries.push(FsEntry {
            name: entry.file_name().to_string_lossy().to_string(),
            path: entry_path.to_string_lossy().to_string(),
            is_dir,
        });
    }
    entries.sort_by(|left, right| {
        right
            .is_dir
            .cmp(&left.is_dir)
            .then_with(|| left.name.to_lowercase().cmp(&right.name.to_lowercase()))
    });

    let parent = path
        .parent()
        .map(|parent| parent.to_string_lossy().to_string());
    Ok(FsListing {
        path: path.to_string_lossy().to_string(),
        parent,
        home: home.to_string_lossy().to_string(),
        entries,
        truncated,
    })
}

async fn handle(mut stream: TcpStream, state: TokenState) -> Result<()> {
    let Some(info) = read_request(&mut stream).await else {
        return Ok(());
    };

    let api_path = info
        .path
        .strip_prefix("/api")
        .filter(|rest| rest.is_empty() || rest.starts_with('/'))
        .unwrap_or(info.path.as_str())
        .to_string();
    let is_api = info.path.starts_with("/api")
        || api_path.starts_with("/processes")
        || api_path.starts_with("/logs");

    if !is_api {
        return serve_static(&mut stream, &info.path).await;
    }

    // Read the token now, not when the connection arrived, so a replaced token
    // takes effect at once.
    if !authorized(&info, state.current().as_deref()) {
        return respond(
            &mut stream,
            401,
            "application/json",
            br#"{"error":"unauthorized"}"#.to_vec(),
            "no-store",
        )
        .await;
    }

    if api_path == "/session" && info.method == "POST" {
        // `EventSource` cannot send an Authorization header. The dashboard
        // trades its Bearer token for this HttpOnly cookie, which the streams
        // then carry. SameSite=Strict keeps it off cross-site requests.
        let extra = match state.current() {
            Some(token) => format!(
                "Set-Cookie: {SESSION_COOKIE}={token}; HttpOnly; SameSite=Strict; Path=/api\r\n"
            ),
            None => String::new(),
        };
        let body =
            serde_json::to_vec_pretty(&serde_json::json!({ "ok": true })).unwrap_or_default();
        return respond_with_headers(
            &mut stream,
            200,
            "application/json",
            body,
            "no-store",
            &extra,
        )
        .await;
    }

    if api_path == "/alert/card.png" && info.method == "GET" {
        // The dashboard shows the picture Discord receives. Sample data stands
        // in for an app, so the card looks like a real alert.
        let event = query_param(&info.query, "event")
            .filter(|event| !event.trim().is_empty())
            .unwrap_or_else(|| "error".to_string());
        let name = query_param(&info.query, "name")
            .filter(|name| !name.trim().is_empty())
            .unwrap_or_else(|| "api".to_string());
        let message = query_param(&info.query, "message").unwrap_or_default();
        // The editor sends the values it is editing, so the picture follows a
        // colour or a size before the design is saved.
        let size = query_param(&info.query, "size");
        let background = query_param(&info.query, "bg");
        let accent = query_param(&info.query, "accent");
        let png = tokio::task::spawn_blocking(move || {
            let paths = Paths::new();
            let config = GlobalConfig::load(&paths.config_file());
            let mut style = ferrite_card::EmbedStyle::from_config(&config);
            if let Some(size) = size {
                style.card_size = ferrite_card::card::parse_size(&size);
            }
            if let Some(background) = background {
                style.card_background =
                    ferrite_card::parse_color(&background, style.card_background);
            }
            if let Some(accent) = accent {
                // An empty or wrong value follows the event colour, never black.
                style.card_accent = ferrite_card::parse_color_value(&accent);
            }
            let seconds = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|elapsed| elapsed.as_secs() % 86_400)
                .unwrap_or(0);
            let clock = format!("{:02}:{:02}", seconds / 3600, (seconds % 3600) / 60);
            ferrite_card::picture(
                &style,
                &event,
                &name,
                &message,
                &format!("web-01 / {clock} UTC"),
            )
        })
        .await
        .ok()
        .flatten();
        return match png {
            Some(png) => respond(&mut stream, 200, "image/png", png, "no-store").await,
            None => respond_error(&mut stream, 503, "cannot draw the card".to_string()).await,
        };
    }

    if api_path == "/setup" && info.method == "GET" {
        let status = tokio::task::spawn_blocking(|| setup::status(&Paths::new()))
            .await
            .unwrap_or_default();
        let body = serde_json::to_vec_pretty(&status).unwrap_or_default();
        return respond(&mut stream, 200, "application/json", body, "no-store").await;
    }

    if api_path == "/setup/progress" && info.method == "GET" {
        let body = serde_json::to_vec(&setup_progress()).unwrap_or_default();
        return respond(&mut stream, 200, "application/json", body, "no-store").await;
    }

    if api_path == "/setup/cancel" && info.method == "POST" {
        if setup_progress().is_some_and(|job| job.running) {
            SETUP_CANCEL.store(true, Ordering::Relaxed);
            let body = serde_json::json!({ "cancelling": true });
            return respond(
                &mut stream,
                200,
                "application/json",
                serde_json::to_vec_pretty(&body).unwrap_or_default(),
                "no-store",
            )
            .await;
        }
        let body = serde_json::json!({ "error": "no setup is running" });
        return respond(
            &mut stream,
            409,
            "application/json",
            serde_json::to_vec_pretty(&body).unwrap_or_default(),
            "no-store",
        )
        .await;
    }

    if api_path == "/setup" && info.method == "POST" {
        #[derive(Deserialize)]
        struct SetupRequest {
            action: String,
            #[serde(default)]
            only: Vec<String>,
        }
        let request: SetupRequest = match serde_json::from_slice(&info.body) {
            Ok(request) => request,
            Err(error) => {
                return respond(
                    &mut stream,
                    400,
                    "application/json",
                    format!("{{\"error\":{:?}}}", format!("invalid request: {error}")).into_bytes(),
                    "no-store",
                )
                .await;
            }
        };
        let action = request.action.as_str();
        if setup_progress().is_some_and(|job| job.running) {
            let body = serde_json::json!({ "error": "setup is already running" });
            return respond(
                &mut stream,
                409,
                "application/json",
                serde_json::to_vec_pretty(&body).unwrap_or_default(),
                "no-store",
            )
            .await;
        }
        if action == "skip" {
            let _ = setup::mark_done(&Paths::new());
            set_setup_progress(None);
            let body = serde_json::json!({ "started": false, "done": true });
            return respond(
                &mut stream,
                200,
                "application/json",
                serde_json::to_vec_pretty(&body).unwrap_or_default(),
                "no-store",
            )
            .await;
        }
        let preview = action.ends_with("-preview");
        if !matches!(
            action,
            "pm2" | "containers" | "pm2-preview" | "containers-preview" | "boot"
        ) {
            let body = serde_json::json!({ "error": format!("unknown setup action `{action}`") });
            return respond(
                &mut stream,
                400,
                "application/json",
                serde_json::to_vec_pretty(&body).unwrap_or_default(),
                "no-store",
            )
            .await;
        }
        let action = action.to_string();
        let only = split_only(&request.only);
        if !begin_setup_job(&action, preview) {
            let body = serde_json::json!({ "error": "setup is already running" });
            return respond(
                &mut stream,
                409,
                "application/json",
                serde_json::to_vec_pretty(&body).unwrap_or_default(),
                "no-store",
            )
            .await;
        }
        tokio::spawn(async move { run_setup_job(action, only).await });
        let body = serde_json::json!({ "started": true });
        return respond(
            &mut stream,
            202,
            "application/json",
            serde_json::to_vec_pretty(&body).unwrap_or_default(),
            "no-store",
        )
        .await;
    }

    if api_path == "/secrets" && info.method == "GET" {
        let names = tokio::task::spawn_blocking(|| {
            let paths = Paths::new();
            secrets::load(&paths).into_keys().collect::<Vec<String>>()
        })
        .await
        .unwrap_or_default();
        return respond_json(&mut stream, 200, serde_json::json!({ "names": names })).await;
    }

    if api_path == "/secrets" && info.method == "POST" {
        #[derive(Deserialize)]
        struct SecretRequest {
            name: String,
            value: String,
        }
        let request: SecretRequest = match serde_json::from_slice(&info.body) {
            Ok(request) => request,
            Err(error) => {
                return respond_error(&mut stream, 400, format!("invalid request: {error}")).await;
            }
        };
        let name = request.name.trim().to_string();
        if !secrets::valid_name(&name) {
            return respond_error(
                &mut stream,
                400,
                "a secret name starts with a letter or _ and uses letters, digits and _"
                    .to_string(),
            )
            .await;
        }
        if request.value.is_empty() {
            return respond_error(&mut stream, 400, "a secret value is required".to_string()).await;
        }
        let value = request.value;
        let result = tokio::task::spawn_blocking(move || {
            let paths = Paths::new();
            let mut values = secrets::load(&paths);
            values.insert(name, value);
            secrets::save(&paths, &values)
        })
        .await;
        return match result {
            Ok(Ok(())) => respond_json(&mut stream, 200, serde_json::json!({ "ok": true })).await,
            Ok(Err(error)) => {
                respond_error(
                    &mut stream,
                    400,
                    format!("cannot write the secrets file: {error}"),
                )
                .await
            }
            Err(_) => {
                respond_error(
                    &mut stream,
                    400,
                    "the secrets file is not writable".to_string(),
                )
                .await
            }
        };
    }

    if api_path == "/secrets/delete" && info.method == "POST" {
        #[derive(Deserialize)]
        struct SecretRequest {
            name: String,
        }
        let request: SecretRequest = match serde_json::from_slice(&info.body) {
            Ok(request) => request,
            Err(error) => {
                return respond_error(&mut stream, 400, format!("invalid request: {error}")).await;
            }
        };
        let name = request.name.trim().to_string();
        let result = tokio::task::spawn_blocking(move || {
            let paths = Paths::new();
            let mut values = secrets::load(&paths);
            if values.remove(&name).is_none() {
                return Ok(false);
            }
            secrets::save(&paths, &values).map(|()| true)
        })
        .await;
        return match result {
            Ok(Ok(true)) => respond_json(&mut stream, 200, serde_json::json!({ "ok": true })).await,
            Ok(Ok(false)) => respond_error(&mut stream, 404, "unknown secret".to_string()).await,
            Ok(Err(error)) => {
                respond_error(
                    &mut stream,
                    400,
                    format!("cannot write the secrets file: {error}"),
                )
                .await
            }
            Err(_) => {
                respond_error(
                    &mut stream,
                    400,
                    "the secrets file is not writable".to_string(),
                )
                .await
            }
        };
    }

    if api_path == "/config" && info.method == "GET" {
        let paths = Paths::new();
        let config = GlobalConfig::load(&paths.config_file());
        let values: BTreeMap<String, String> = config
            .values
            .iter()
            .map(|(key, value)| {
                let text = match value {
                    serde_json::Value::String(text) => text.clone(),
                    other => other.to_string(),
                };
                (key.clone(), text)
            })
            .collect();
        let settings: Vec<serde_json::Value> = SETTINGS
            .iter()
            .map(|setting| {
                serde_json::json!({
                    "key": setting.key,
                    "default": setting.default,
                    "description": setting.description,
                })
            })
            .collect();
        return respond_json(
            &mut stream,
            200,
            serde_json::json!({ "values": values, "settings": settings }),
        )
        .await;
    }

    if api_path == "/config" && info.method == "POST" {
        #[derive(Deserialize)]
        struct ConfigRequest {
            key: String,
            value: String,
        }
        let request: ConfigRequest = match serde_json::from_slice(&info.body) {
            Ok(request) => request,
            Err(error) => {
                return respond_error(&mut stream, 400, format!("invalid request: {error}")).await;
            }
        };
        let key = request.key.trim().to_string();
        if !SETTINGS.iter().any(|setting| setting.key == key) {
            return respond_error(&mut stream, 400, format!("unknown setting `{key}`")).await;
        }
        let paths = Paths::new();
        let file = paths.config_file();
        let lock_path = paths.home().join("config.lock");
        let value = request.value;
        let edit_key = key.clone();
        // The CLI takes the same lock: two writers must not lose a setting.
        let saved = tokio::task::spawn_blocking(move || -> Result<(), String> {
            let _lock = FileLock::try_acquire(&lock_path)
                .map_err(|error| format!("cannot lock {}: {error}", lock_path.display()))?
                .ok_or_else(|| "another Ferrite process is changing the settings".to_string())?;
            let mut config = GlobalConfig::load(&file);
            // Store the value as typed, as `fe set` does. An empty value turns
            // the feature off; `fe unset` is what removes a key. Unsetting on
            // empty would bring back the default of an empty embed title.
            config.set(&edit_key, serde_json::Value::String(value));
            config
                .save(&file)
                .map_err(|error| format!("cannot write {}: {error}", file.display()))
        })
        .await;
        match saved {
            Ok(Ok(())) => {}
            Ok(Err(error)) => return respond_error(&mut stream, 400, error).await,
            Err(_) => {
                return respond_error(
                    &mut stream,
                    400,
                    "the settings file is not writable".to_string(),
                )
                .await;
            }
        }
        // The log settings are read when the daemon starts: tell it to reread
        // them, as `fe set` does.
        if let Ok(mut client) = Client::connect_existing().await {
            let _ = client.request(Command::ReloadLogs).await;
        }
        let restart_required = matches!(key.as_str(), "web:host" | "web:port" | "web:enabled");
        return respond_json(
            &mut stream,
            200,
            serde_json::json!({ "ok": true, "restart_required": restart_required }),
        )
        .await;
    }

    let mut client = match Client::connect_existing().await {
        Ok(client) => client,
        Err(e) => {
            return respond(
                &mut stream,
                503,
                "application/json",
                format!("{{\"error\":{:?}}}", e.to_string()).into_bytes(),
                "no-store",
            )
            .await;
        }
    };

    if api_path == "/ports" && info.method == "GET" {
        let records = client.list_with_modules(true).await.unwrap_or_default();
        let mut rows = Vec::new();
        for record in &records {
            let running = matches!(
                record.status,
                ProcStatus::Online | ProcStatus::Launching | ProcStatus::Building
            );
            for port in ferrite_proto::ports::declared(record) {
                rows.push((port, running));
            }
        }
        let mut wanted: Vec<u16> = rows
            .iter()
            .filter(|(_, running)| *running)
            .map(|(port, _)| port.host)
            .collect();
        wanted.sort_unstable();
        wanted.dedup();
        let mut tasks = Vec::with_capacity(wanted.len());
        for port in wanted {
            tasks.push(tokio::spawn(async move { (port, port_open(port).await) }));
        }
        let mut listening = std::collections::HashSet::new();
        for task in tasks {
            if let Ok((port, true)) = task.await {
                listening.insert(port);
            }
        }
        rows.sort_by(|left, right| {
            left.0
                .id
                .cmp(&right.0.id)
                .then(left.0.host.cmp(&right.0.host))
        });
        let ports: Vec<serde_json::Value> = rows
            .iter()
            .map(|(port, running)| {
                let state = if !*running {
                    "stopped"
                } else if listening.contains(&port.host) {
                    "listening"
                } else {
                    "closed"
                };
                serde_json::json!({
                    "id": port.id,
                    "name": port.name,
                    "host": port.host,
                    "container": port.container,
                    "source": port.source.as_str(),
                    "state": state,
                })
            })
            .collect();
        return respond_json(&mut stream, 200, serde_json::json!({ "ports": ports })).await;
    }

    if api_path == "/doctor" && info.method == "GET" {
        let paths = Paths::new();
        let mut checks = ferrite_proto::doctor::run(&paths).await;
        if let Some(token) = ferrite_proto::doctor::token_check(&paths) {
            checks.push(token);
        }
        let daemon = match client.request(Command::Info).await {
            Ok((Reply::Json { value }, _)) => Check::new(
                CheckLevel::Ok,
                "daemon",
                format!(
                    "running, pid {}, {}, {} app{}",
                    value["pid"],
                    value["version"].as_str().unwrap_or("unknown version"),
                    value["apps"],
                    if value["apps"].as_u64() == Some(1) {
                        ""
                    } else {
                        "s"
                    }
                ),
            ),
            _ => Check::new(CheckLevel::Warn, "daemon", "the daemon did not answer"),
        };
        checks.push(daemon);
        return respond_json(&mut stream, 200, serde_json::json!({ "checks": checks })).await;
    }

    if api_path == "/processes" && info.method == "GET" {
        let records = client.list_with_modules(true).await.unwrap_or_default();
        let body = serde_json::to_vec_pretty(&records).unwrap_or_default();
        return respond(&mut stream, 200, "application/json", body, "no-store").await;
    }

    if api_path == "/fs" && info.method == "GET" {
        let requested = query_param(&info.query, "path");
        return match fs_listing(requested) {
            Ok(listing) => {
                let body = serde_json::to_vec_pretty(&listing).unwrap_or_default();
                respond(&mut stream, 200, "application/json", body, "no-store").await
            }
            Err(error) => {
                respond(
                    &mut stream,
                    400,
                    "application/json",
                    format!("{{\"error\":{:?}}}", error.to_string()).into_bytes(),
                    "no-store",
                )
                .await
            }
        };
    }

    if api_path == "/processes" && info.method == "POST" {
        let request: CreateRequest = match serde_json::from_slice(&info.body) {
            Ok(request) => request,
            Err(error) => {
                return respond(
                    &mut stream,
                    400,
                    "application/json",
                    format!("{{\"error\":{:?}}}", format!("invalid request: {error}")).into_bytes(),
                    "no-store",
                )
                .await;
            }
        };
        let (apps, env, only, force) = match request {
            CreateRequest::Custom { app, env, force } => {
                if app.script.trim().is_empty()
                    && app.containers.is_empty()
                    && app.compose.is_none()
                {
                    return respond(
                        &mut stream,
                        400,
                        "application/json",
                        br#"{"error":"script is required"}"#.to_vec(),
                        "no-store",
                    )
                    .await;
                }
                (vec![app], env, Vec::new(), force)
            }
            CreateRequest::Ecosystem {
                path,
                env,
                only,
                force,
            } => {
                let path = expand_server_path(&path);
                if !path.is_file() {
                    return respond(
                        &mut stream,
                        400,
                        "application/json",
                        format!(
                            "{{\"error\":{:?}}}",
                            format!("ecosystem file not found: {}", path.display())
                        )
                        .into_bytes(),
                        "no-store",
                    )
                    .await;
                }
                let ecosystem = match Ecosystem::load(&path) {
                    Ok(ecosystem) => ecosystem,
                    Err(error) => {
                        return respond(
                            &mut stream,
                            400,
                            "application/json",
                            format!("{{\"error\":{:?}}}", error.to_string()).into_bytes(),
                            "no-store",
                        )
                        .await;
                    }
                };
                let apps = ecosystem.select(&only);
                if apps.is_empty() {
                    return respond(
                        &mut stream,
                        400,
                        "application/json",
                        br#"{"error":"no apps matched the ecosystem selection"}"#.to_vec(),
                        "no-store",
                    )
                    .await;
                }
                (apps, env, only, force)
            }
        };
        return match client.start(apps, env, only, force).await {
            Ok(records) => {
                let body = serde_json::to_vec_pretty(&records).unwrap_or_default();
                respond(&mut stream, 200, "application/json", body, "no-store").await
            }
            Err(error) => {
                respond(
                    &mut stream,
                    400,
                    "application/json",
                    format!("{{\"error\":{:?}}}", error.to_string()).into_bytes(),
                    "no-store",
                )
                .await
            }
        };
    }

    if api_path == "/events" && info.method == "GET" {
        // The dashboard only needs lifecycle changes here; log streams are
        // subscribed separately for the selected process.
        let sub = Subscription {
            out: false,
            err: false,
            msg: false,
            ..Subscription::default()
        };
        let bus = match client.subscribe(sub).await {
            Ok(bus) => bus,
            Err(e) => {
                return respond(
                    &mut stream,
                    503,
                    "application/json",
                    format!("{{\"error\":{:?}}}", e.to_string()).into_bytes(),
                    "no-store",
                )
                .await;
            }
        };
        return stream_processes(&mut stream, bus, client, state.clone(), state.generation()).await;
    }

    if let Some(rest) = api_path.strip_prefix("/logs/") {
        if let Some(id_part) = rest.strip_suffix("/search") {
            let id: i64 = id_part.parse().unwrap_or(-1);
            let limit = query_param(&info.query, "lines")
                .and_then(|value| value.trim().parse::<usize>().ok())
                .unwrap_or(200)
                .clamp(1, 5000);
            let errors_only = query_param(&info.query, "errors")
                .map(|value| matches!(value.trim(), "1" | "true" | "yes"))
                .unwrap_or(false);
            let grep = query_param(&info.query, "grep").filter(|text| !text.trim().is_empty());
            let record = client
                .describe(vec![id.to_string()])
                .await
                .unwrap_or_default()
                .into_iter()
                .next();
            let Some(record) = record else {
                return respond_json(
                    &mut stream,
                    200,
                    serde_json::json!({ "lines": [], "total": 0 }),
                )
                .await;
            };
            let files: Vec<(String, bool)> = if errors_only {
                vec![(record.err_log_path.clone(), true)]
            } else {
                vec![
                    (record.out_log_path.clone(), false),
                    (record.err_log_path.clone(), true),
                ]
            };
            let entries = tokio::task::spawn_blocking(move || {
                let mut entries: Vec<(bool, String)> = Vec::new();
                for (path, is_err) in files {
                    let lines = logsearch::read_tail(Path::new(&path));
                    for line in logsearch::filter(lines, grep.as_deref(), Some(limit)) {
                        entries.push((is_err, line));
                    }
                }
                entries
            })
            .await
            .unwrap_or_default();
            let lines: Vec<serde_json::Value> = entries
                .iter()
                .map(|(is_err, line)| serde_json::json!({ "err": is_err, "line": line }))
                .collect();
            let total = lines.len();
            return respond_json(
                &mut stream,
                200,
                serde_json::json!({ "lines": lines, "total": total }),
            )
            .await;
        }
        let id: i64 = rest.parse().unwrap_or(-1);
        let history_lines = query_param(&info.query, "lines")
            .and_then(|value| value.trim().parse::<usize>().ok())
            .unwrap_or(200)
            .clamp(1, 5000);
        let sub = Subscription::for_targets(vec![id], vec![]);
        let bus = match client.subscribe(sub).await {
            Ok(bus) => bus,
            Err(e) => {
                return respond(
                    &mut stream,
                    503,
                    "application/json",
                    format!("{{\"error\":{:?}}}", e.to_string()).into_bytes(),
                    "no-store",
                )
                .await;
            }
        };
        // Subscribe first so no new line is lost, then send the tail of the
        // log files so the dashboard opens with history instead of an empty pane.
        let history = log_history(&mut client, id, history_lines).await;
        return stream_events(&mut stream, bus, history, state.clone(), state.generation()).await;
    }

    if let Some(rest) = api_path.strip_prefix("/processes/") {
        let (id_part, action) = match rest.split_once('/') {
            Some((id, action)) => (id, Some(action)),
            None => (rest, None),
        };
        let target = id_part.to_string();
        match (info.method.as_str(), action) {
            ("GET", None) => match client.describe(vec![target]).await {
                Ok(records) => {
                    let body = serde_json::to_vec_pretty(&records).unwrap_or_default();
                    return respond(&mut stream, 200, "application/json", body, "no-store").await;
                }
                Err(e) => {
                    return respond(
                        &mut stream,
                        404,
                        "application/json",
                        format!("{{\"error\":{:?}}}", e.to_string()).into_bytes(),
                        "no-store",
                    )
                    .await;
                }
            },
            ("POST", Some(action)) => {
                // `POST /processes/:id/modules` replaces the whole module list.
                if action == "modules" {
                    let modules = match serde_json::from_slice::<serde_json::Value>(&info.body)
                        .ok()
                        .and_then(|value| value.get("modules").cloned())
                        .map(serde_json::from_value::<Vec<ferrite_proto::config::ProcessModule>>)
                    {
                        Some(Ok(modules)) => modules,
                        Some(Err(e)) => {
                            return respond(
                                &mut stream,
                                400,
                                "application/json",
                                format!("{{\"error\":{:?}}}", format!("modules: {e}")).into_bytes(),
                                "no-store",
                            )
                            .await;
                        }
                        None => {
                            return respond(
                                &mut stream,
                                400,
                                "application/json",
                                br#"{"error":"modules is required"}"#.to_vec(),
                                "no-store",
                            )
                            .await;
                        }
                    };
                    let command = Command::SetModules {
                        target: target.clone(),
                        modules,
                    };
                    return match client.request(command).await {
                        Ok(_) => {
                            respond(
                                &mut stream,
                                200,
                                "application/json",
                                br#"{"ok":true}"#.to_vec(),
                                "no-store",
                            )
                            .await
                        }
                        Err(e) => {
                            respond(
                                &mut stream,
                                400,
                                "application/json",
                                format!("{{\"error\":{:?}}}", e.to_string()).into_bytes(),
                                "no-store",
                            )
                            .await
                        }
                    };
                }
                // `/processes/:id/modules/:name/enable` and `.../disable`
                if let Some(rest) = action.strip_prefix("modules/") {
                    let (module, verb) = rest.split_once('/').unwrap_or((rest, ""));
                    let enabled = match verb {
                        "enable" => true,
                        "disable" => false,
                        other => {
                            return respond(
                                &mut stream,
                                404,
                                "application/json",
                                format!("{{\"error\":\"unknown action {other}\"}}").into_bytes(),
                                "no-store",
                            )
                            .await;
                        }
                    };
                    // The browser encodes the name, and a module name may
                    // hold spaces or other characters that need decoding.
                    let command = Command::SetModule {
                        target: target.clone(),
                        module: percent_decode(module),
                        enabled,
                    };
                    return match client.request(command).await {
                        Ok(_) => {
                            respond(
                                &mut stream,
                                200,
                                "application/json",
                                br#"{"ok":true}"#.to_vec(),
                                "no-store",
                            )
                            .await
                        }
                        Err(e) => {
                            respond(
                                &mut stream,
                                400,
                                "application/json",
                                format!("{{\"error\":{:?}}}", e.to_string()).into_bytes(),
                                "no-store",
                            )
                            .await
                        }
                    };
                }
                let command = match action {
                    "restart" => Command::Restart {
                        targets: vec![target],
                        env: None,
                    },
                    "restart-env" => Command::Restart {
                        targets: vec![target],
                        env: Some(daemon_env()),
                    },
                    "start" => Command::Restart {
                        targets: vec![target],
                        env: None,
                    },
                    "stop" => Command::Stop {
                        targets: vec![target],
                    },
                    "reload" => Command::Reload {
                        targets: vec![target],
                        graceful: false,
                        env: None,
                    },
                    "reload-env" => Command::Reload {
                        targets: vec![target],
                        graceful: false,
                        env: Some(daemon_env()),
                    },
                    "input" => {
                        let message = serde_json::from_slice::<serde_json::Value>(&info.body)
                            .ok()
                            .and_then(|value| {
                                value
                                    .get("line")
                                    .and_then(|line| line.as_str())
                                    .map(str::to_string)
                            })
                            .filter(|line| !line.trim().is_empty());
                        let Some(message) = message else {
                            return respond(
                                &mut stream,
                                400,
                                "application/json",
                                br#"{"error":"line is required"}"#.to_vec(),
                                "no-store",
                            )
                            .await;
                        };
                        Command::Send {
                            targets: vec![target],
                            message,
                        }
                    }
                    "reset" => Command::Reset {
                        targets: vec![target],
                    },
                    "delete" => Command::Delete {
                        targets: vec![target],
                        containers: false,
                        volumes: false,
                    },
                    other => {
                        return respond(
                            &mut stream,
                            404,
                            "application/json",
                            format!("{{\"error\":\"unknown action {other}\"}}").into_bytes(),
                            "no-store",
                        )
                        .await;
                    }
                };
                match client.request(command).await {
                    Ok(_) => {
                        return respond(
                            &mut stream,
                            200,
                            "application/json",
                            br#"{"ok":true}"#.to_vec(),
                            "no-store",
                        )
                        .await;
                    }
                    Err(e) => {
                        return respond(
                            &mut stream,
                            400,
                            "application/json",
                            format!("{{\"error\":{:?}}}", e.to_string()).into_bytes(),
                            "no-store",
                        )
                        .await;
                    }
                }
            }
            _ => {
                return respond(
                    &mut stream,
                    405,
                    "application/json",
                    br#"{"error":"method not allowed"}"#.to_vec(),
                    "no-store",
                )
                .await;
            }
        }
    }

    respond(
        &mut stream,
        404,
        "application/json",
        br#"{"error":"not found"}"#.to_vec(),
        "no-store",
    )
    .await
}

/// Stream the dashboard process list over one SSE connection. The list goes
/// out at once, on each lifecycle event, and once a second for CPU, memory and
/// uptime. Lifecycle events are also forwarded for older dashboard clients.
async fn stream_processes(
    stream: &mut TcpStream,
    mut bus: Bus,
    mut client: Client,
    state: TokenState,
    generation: u64,
) -> Result<()> {
    stream
        .write_all(
            b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-cache\r\nConnection: keep-alive\r\nX-Accel-Buffering: no\r\n\r\n",
        )
        .await?;
    stream.write_all(b": connected\nretry: 3000\n\n").await?;
    stream.flush().await?;
    let mut tick = tokio::time::interval(Duration::from_secs(1));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    tick.tick().await;
    loop {
        // A new token ends the stream, so a signed-out dashboard stops getting
        // the process list at once.
        if state.generation() != generation {
            break;
        }
        let records = match client.list_with_modules(true).await {
            Ok(records) => records,
            Err(_) => break,
        };
        let snapshot = serde_json::json!({ "channel": "processes", "records": records });
        if !write_sse(stream, &snapshot).await {
            break;
        }
        tokio::select! {
            _ = tick.tick() => {}
            event = bus.next_event() => match event {
                Some(event) => {
                    if !write_sse(stream, &event).await {
                        break;
                    }
                }
                None => break,
            },
        }
    }
    Ok(())
}

async fn write_sse<T: Serialize>(stream: &mut TcpStream, value: &T) -> bool {
    let payload = serde_json::to_string(value).unwrap_or_default();
    if stream
        .write_all(format!("data: {payload}\n\n").as_bytes())
        .await
        .is_err()
    {
        return false;
    }
    stream.flush().await.is_ok()
}

/// The last lines of an app's log files, oldest first, shaped like live log
/// events. `limit` caps the total number of lines.
async fn log_history(client: &mut Client, id: i64, limit: usize) -> Vec<Event> {
    let record = client
        .describe(vec![id.to_string()])
        .await
        .unwrap_or_default()
        .into_iter()
        .next();
    let Some(record) = record else {
        return Vec::new();
    };
    let name = record.name.clone();
    let files = vec![
        (PathBuf::from(&record.out_log_path), false),
        (PathBuf::from(&record.err_log_path), true),
    ];
    let entries = tokio::task::spawn_blocking(move || {
        let mut entries: Vec<(bool, String)> = Vec::new();
        for (path, is_err) in files {
            let lines = logsearch::read_tail(&path);
            for line in logsearch::filter(lines, None, Some(limit)) {
                entries.push((is_err, line));
            }
        }
        // Out and err files are separate; keep the newest `limit` in total.
        if entries.len() > limit {
            entries.drain(0..entries.len() - limit);
        }
        entries
    })
    .await
    .unwrap_or_default();
    entries
        .into_iter()
        .map(|(is_err, line)| {
            if is_err {
                Event::LogErr {
                    id,
                    name: name.clone(),
                    line,
                }
            } else {
                Event::LogOut {
                    id,
                    name: name.clone(),
                    line,
                }
            }
        })
        .collect()
}

async fn stream_events(
    stream: &mut TcpStream,
    mut bus: Bus,
    history: Vec<Event>,
    state: TokenState,
    generation: u64,
) -> Result<()> {
    stream
        .write_all(
            b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-cache\r\nConnection: keep-alive\r\nX-Accel-Buffering: no\r\n\r\n",
        )
        .await?;
    // Flush an initial comment so EventSource connections through a proxy
    // report `onopen` before the first process event arrives.
    stream.write_all(b": connected\nretry: 3000\n\n").await?;
    for event in history {
        let payload = serde_json::to_string(&event).unwrap_or_default();
        stream
            .write_all(format!("data: {payload}\n\n").as_bytes())
            .await?;
    }
    stream.flush().await?;
    loop {
        // A new token ends the stream, so a signed-out dashboard stops getting
        // events at once instead of at its next poll.
        if state.generation() != generation {
            break;
        }
        match tokio::time::timeout(Duration::from_secs(1), bus.next_event()).await {
            Ok(Some(event)) => {
                let payload = serde_json::to_string(&event).unwrap_or_default();
                if stream
                    .write_all(format!("data: {payload}\n\n").as_bytes())
                    .await
                    .is_err()
                {
                    break;
                }
                if stream.flush().await.is_err() {
                    break;
                }
            }
            Ok(None) => break,
            Err(_) => {
                // A comment keeps the stream open through proxies, and gives
                // the loop a second to notice a rotated token.
                if stream.write_all(b": ping\n\n").await.is_err() {
                    break;
                }
                if stream.flush().await.is_err() {
                    break;
                }
            }
        }
    }
    Ok(())
}

async fn serve_static(stream: &mut TcpStream, path: &str) -> Result<()> {
    if path != "/" && !path.starts_with('/') {
        return respond(
            stream,
            400,
            "text/plain; charset=utf-8",
            b"bad request".to_vec(),
            "no-store",
        )
        .await;
    }

    let relative = path.trim_start_matches('/');
    if let Some((body, mime)) = ferrite_assets::web_asset(relative) {
        let cache = if relative.starts_with("assets/") {
            "public, max-age=31536000, immutable"
        } else {
            "no-cache"
        };
        return respond(stream, 200, mime, body.to_vec(), cache).await;
    }

    // SPA fallback for client-side routes; missing files still 404.
    if !relative.contains('.') {
        if let Some(index) = ferrite_assets::web_index() {
            return respond(
                stream,
                200,
                "text/html; charset=utf-8",
                index.to_vec(),
                "no-cache",
            )
            .await;
        }
        return respond(
            stream,
            503,
            "text/plain; charset=utf-8",
            b"the web UI has not been built; run `npm --prefix web install && npm --prefix web run build`"
                .to_vec(),
            "no-store",
        )
        .await;
    }

    respond(
        stream,
        404,
        "text/plain; charset=utf-8",
        b"not found".to_vec(),
        "no-store",
    )
    .await
}

async fn respond_json(stream: &mut TcpStream, status: u16, value: serde_json::Value) -> Result<()> {
    let body = serde_json::to_vec_pretty(&value).unwrap_or_default();
    respond(stream, status, "application/json", body, "no-store").await
}

async fn respond_error(stream: &mut TcpStream, status: u16, message: String) -> Result<()> {
    respond_json(stream, status, serde_json::json!({ "error": message })).await
}

/// A short TCP connect: a listening port answers, a closed one does not.
async fn port_open(port: u16) -> bool {
    matches!(
        tokio::time::timeout(
            Duration::from_millis(300),
            TcpStream::connect((std::net::Ipv4Addr::LOCALHOST, port))
        )
        .await,
        Ok(Ok(_))
    )
}

async fn respond(
    stream: &mut TcpStream,
    status: u16,
    content_type: &str,
    body: Vec<u8>,
    cache: &str,
) -> Result<()> {
    respond_with_headers(stream, status, content_type, body, cache, "").await
}

async fn respond_with_headers(
    stream: &mut TcpStream,
    status: u16,
    content_type: &str,
    body: Vec<u8>,
    cache: &str,
    extra_headers: &str,
) -> Result<()> {
    let reason = match status {
        200 => "OK",
        400 => "Bad Request",
        401 => "Unauthorized",
        404 => "Not Found",
        405 => "Method Not Allowed",
        503 => "Service Unavailable",
        _ => "OK",
    };
    let head = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nCache-Control: {cache}\r\nX-Content-Type-Options: nosniff\r\n{extra_headers}Connection: close\r\n\r\n",
        body.len()
    );
    stream.write_all(head.as_bytes()).await?;
    stream.write_all(&body).await?;
    stream.flush().await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpStream;

    /// The setup job is process-global, so these tests must not overlap.
    static SETUP_TEST_LOCK: Mutex<()> = Mutex::new(());

    async fn http_get(addr: SocketAddr, path: &str, token: Option<&str>) -> String {
        let mut stream = TcpStream::connect(addr).await.expect("connect");
        let auth = token
            .map(|token| format!("Authorization: Bearer {token}\r\n"))
            .unwrap_or_default();
        let request =
            format!("GET {path} HTTP/1.1\r\nHost: localhost\r\n{auth}Connection: close\r\n\r\n");
        stream.write_all(request.as_bytes()).await.expect("write");
        let mut body = Vec::new();
        stream.read_to_end(&mut body).await.expect("read");
        String::from_utf8_lossy(&body).to_string()
    }

    #[tokio::test]
    async fn the_alert_card_route_serves_a_png() {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().expect("addr");
        tokio::spawn(async move {
            let _ = serve_listener(listener, TokenState::new(Some("test-token".to_string()))).await;
        });

        let denied = http_get(addr, "/api/alert/card.png", None).await;
        assert!(denied.starts_with("HTTP/1.1 401"), "{denied}");

        // The preview fetches the picture with a header. The query form is for
        // the streams only, so a token in the query must not open this route.
        let leaked = http_get(addr, "/api/alert/card.png?token=test-token", None).await;
        assert!(leaked.starts_with("HTTP/1.1 401"), "{leaked}");

        let mut stream = TcpStream::connect(addr).await.expect("connect");
        let request = "GET /api/alert/card.png?event=restart HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer test-token\r\nConnection: close\r\n\r\n";
        stream.write_all(request.as_bytes()).await.expect("write");
        let mut body = Vec::new();
        stream.read_to_end(&mut body).await.expect("read");
        let head_end = body
            .windows(4)
            .position(|window| window == b"\r\n\r\n")
            .expect("headers");
        let head = String::from_utf8_lossy(&body[..head_end]).to_string();
        assert!(head.starts_with("HTTP/1.1 200"), "{head}");
        assert!(head.contains("image/png"), "{head}");
        assert_eq!(&body[head_end + 4..head_end + 8], b"\x89PNG");
    }

    #[tokio::test]
    async fn streams_use_an_httponly_cookie_instead_of_a_query_token() {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().expect("addr");
        tokio::spawn(async move {
            let _ = serve_listener(listener, TokenState::new(Some("test-token".to_string()))).await;
        });

        async fn send(addr: SocketAddr, request: String) -> String {
            let mut stream = TcpStream::connect(addr).await.expect("connect");
            stream.write_all(request.as_bytes()).await.expect("write");
            let mut body = Vec::new();
            stream.read_to_end(&mut body).await.expect("read");
            String::from_utf8_lossy(&body).to_string()
        }

        // Login trades the Bearer token for an HttpOnly cookie.
        let opened = send(
            addr,
            "POST /api/session HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer test-token\r\nConnection: close\r\n\r\n".to_string(),
        )
        .await;
        assert!(opened.starts_with("HTTP/1.1 200"), "{opened}");
        assert!(
            opened.contains(
                "Set-Cookie: ferrite_web_token=test-token; HttpOnly; SameSite=Strict; Path=/api"
            ),
            "{opened}"
        );

        // A token in the query opens nothing now, streams included.
        let query = http_get(addr, "/api/config?token=test-token", None).await;
        assert!(query.starts_with("HTTP/1.1 401"), "{query}");
        let stream_query = http_get(addr, "/api/events?token=test-token", None).await;
        assert!(stream_query.starts_with("HTTP/1.1 401"), "{stream_query}");

        // The cookie authenticates, and a wrong cookie does not.
        let cookie = send(
            addr,
            "GET /api/config HTTP/1.1\r\nHost: localhost\r\nCookie: other=1; ferrite_web_token=test-token\r\nConnection: close\r\n\r\n".to_string(),
        )
        .await;
        assert!(cookie.starts_with("HTTP/1.1 200"), "{cookie}");
        let wrong = send(
            addr,
            "GET /api/config HTTP/1.1\r\nHost: localhost\r\nCookie: ferrite_web_token=wrong\r\nConnection: close\r\n\r\n".to_string(),
        )
        .await;
        assert!(wrong.starts_with("HTTP/1.1 401"), "{wrong}");
    }

    #[tokio::test]
    async fn setup_route_requires_the_token() {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().expect("addr");
        tokio::spawn(async move {
            let _ = serve_listener(listener, TokenState::new(Some("test-token".to_string()))).await;
        });

        let denied = http_get(addr, "/api/setup", None).await;
        assert!(denied.starts_with("HTTP/1.1 401"), "{denied}");

        let allowed = http_get(addr, "/api/setup", Some("test-token")).await;
        assert!(allowed.starts_with("HTTP/1.1 200"), "{allowed}");
        assert!(allowed.contains("\"first_run\""), "{allowed}");
    }

    #[tokio::test]
    async fn a_rotated_token_signs_out_the_open_sessions() {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().expect("addr");
        let state = TokenState::new(Some("test-token".to_string()));
        let server = state.clone();
        tokio::spawn(async move {
            let _ = serve_listener(listener, server).await;
        });

        let allowed = http_get(addr, "/api/config", Some("test-token")).await;
        assert!(allowed.starts_with("HTTP/1.1 200"), "{allowed}");

        state.replace("test-token-2".to_string());

        let old = http_get(addr, "/api/config", Some("test-token")).await;
        assert!(old.starts_with("HTTP/1.1 401"), "{old}");
        let new = http_get(addr, "/api/config", Some("test-token-2")).await;
        assert!(new.starts_with("HTTP/1.1 200"), "{new}");
    }

    #[test]
    fn rotate_replaces_the_token_file() {
        let dir = std::env::temp_dir().join(format!("ferrite-web-rotate-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("web.token");
        let first = load_or_create_token(&path).expect("create token");
        let second = rotate_token(&path).expect("rotate token");
        assert_ne!(first, second);
        assert_eq!(second.len(), 64);
        assert_eq!(read_token(&path).expect("read token"), Some(second));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn timeout_labels_use_seconds_or_minutes() {
        assert_eq!(duration_label(Duration::from_secs(1)), "1 second");
        assert_eq!(duration_label(Duration::from_secs(5)), "5 seconds");
        assert_eq!(duration_label(Duration::from_secs(60)), "1 minute");
        assert_eq!(duration_label(Duration::from_secs(300)), "5 minutes");
    }

    #[test]
    fn setup_job_cannot_start_twice() {
        let _guard = SETUP_TEST_LOCK.lock().expect("lock");
        set_setup_progress(None);
        assert!(begin_setup_job("pm2", false));
        assert!(!begin_setup_job("containers", false));
        set_setup_progress(None);
    }

    #[test]
    fn setup_lines_are_capped_and_warnings_are_collected() {
        let _guard = SETUP_TEST_LOCK.lock().expect("lock");
        set_setup_progress(None);
        assert!(begin_setup_job("pm2", false));
        for index in 0..600 {
            push_setup_line(&format!("line {index}"));
        }
        push_setup_line("! port 3000 is in use");
        push_setup_line("● api");
        let job = setup_progress().expect("job");
        assert_eq!(job.lines.len(), 500);
        assert_eq!(job.warnings.len(), 1);
        assert_eq!(job.apps_started, 1);
        set_setup_progress(None);
    }

    #[test]
    fn setup_progress_serializes_the_new_fields() {
        let _guard = SETUP_TEST_LOCK.lock().expect("lock");
        set_setup_progress(None);
        assert!(begin_setup_job("pm2-preview", true));
        let json = serde_json::to_string(&setup_progress()).expect("json");
        assert!(json.contains("\"warnings\""));
        assert!(json.contains("\"apps_started\""));
        assert!(json.contains("\"preview\":true"));
        set_setup_progress(None);
    }

    #[test]
    fn generated_token_is_persisted_with_private_permissions() {
        let dir = std::env::temp_dir().join(format!(
            "ferrite-web-token-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let path = dir.join("web.token");
        let token = load_or_create_token(&path).expect("create token");
        assert_eq!(token.len(), 64);
        assert_eq!(read_token(&path).expect("read token"), Some(token.clone()));
        assert_eq!(
            load_or_create_token(&path).expect("reuse token"),
            token,
            "an existing token must be reused"
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&path)
                .expect("token metadata")
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn token_comparison_rejects_different_lengths_and_values() {
        assert!(constant_time_eq(b"secret", b"secret"));
        assert!(!constant_time_eq(b"secret", b"secre"));
        assert!(!constant_time_eq(b"secret", b"secret2"));
        assert!(!constant_time_eq(b"secret", b"secreu"));
    }
}
