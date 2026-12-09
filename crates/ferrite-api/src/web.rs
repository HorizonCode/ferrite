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
//!   GET  /api/events                 SSE process-event stream
//!   GET  /api/logs/:id               SSE log stream
//!   GET  /api/fs?path=...            list a server directory
//!
//! `/processes...` and `/logs/:id` remain as aliases for older clients. Static
//! assets are embedded in the binary by `ferrite-assets`; requests without a
//! file extension fall back to `index.html`.

use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::{self, Read, Write};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};

use anyhow::{anyhow, Context, Result};
use ferrite_proto::ecosystem::Ecosystem;
use ferrite_proto::events::Subscription;
use ferrite_proto::rpc::Command;
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

use crate::client::{Bus, Client};

pub const DEFAULT_PORT: u16 = 9615;

pub async fn serve(addr: SocketAddr, token: Option<String>) -> Result<()> {
    let listener = TcpListener::bind(addr)
        .await
        .map_err(|e| anyhow!("cannot bind the web server to {addr}: {e}"))?;
    serve_listener(listener, token).await
}

/// Serve an already-bound listener. The daemon uses this so it can report the
/// actual address (including ephemeral ports) before accepting requests.
pub async fn serve_listener(listener: TcpListener, token: Option<String>) -> Result<()> {
    let addr = listener.local_addr()?;
    println!("ferrite web UI listening on http://{addr}");
    loop {
        match listener.accept().await {
            Ok((stream, _)) => {
                let token = token.clone();
                tokio::spawn(async move {
                    let _ = handle(stream, token).await;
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

/// Read the web token if the file exists and contains a usable value.
pub fn read_token(path: &Path) -> Result<Option<String>> {
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => {
            return Err(error)
                .with_context(|| format!("cannot read the web token {}", path.display()))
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
    let mut bytes = [0u8; 32];
    #[cfg(unix)]
    {
        let mut source = fs::File::open("/dev/urandom")?;
        source.read_exact(&mut bytes)?;
    }
    #[cfg(not(unix))]
    {
        return Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "web tokens require a Unix host",
        ));
    }
    Ok(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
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
    let mut content_length = 0usize;
    for line in lines {
        if let Some((key, value)) = line.split_once(':') {
            if key.eq_ignore_ascii_case("authorization") {
                bearer = Some(value.trim().to_string());
            }
            if key.eq_ignore_ascii_case("x-ferrite-token") {
                bearer = Some(format!("Bearer {}", value.trim()));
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
        body,
    })
}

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
    // `EventSource` cannot set headers, so the log stream accepts `?token=`.
    query_param(&info.query, "token")
        .as_deref()
        .map(str::trim)
        .is_some_and(|candidate| constant_time_eq(candidate.as_bytes(), expected.as_bytes()))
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

async fn handle(mut stream: TcpStream, token: Option<String>) -> Result<()> {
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

    if !authorized(&info, token.as_deref()) {
        return respond(
            &mut stream,
            401,
            "application/json",
            br#"{"error":"unauthorized"}"#.to_vec(),
            "no-store",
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
            .await
        }
    };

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
                .await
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
                        .await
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
                .await
            }
        };
        return stream_events(&mut stream, bus).await;
    }

    if let Some(rest) = api_path.strip_prefix("/logs/") {
        let id: i64 = rest.parse().unwrap_or(-1);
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
                .await
            }
        };
        return stream_events(&mut stream, bus).await;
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
                    .await
                }
            },
            ("POST", Some(action)) => {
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
                        .await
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
                        .await
                    }
                    Err(e) => {
                        return respond(
                            &mut stream,
                            400,
                            "application/json",
                            format!("{{\"error\":{:?}}}", e.to_string()).into_bytes(),
                            "no-store",
                        )
                        .await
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
                .await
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

async fn stream_events(stream: &mut TcpStream, mut bus: Bus) -> Result<()> {
    stream
        .write_all(
            b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-cache\r\nConnection: keep-alive\r\nX-Accel-Buffering: no\r\n\r\n",
        )
        .await?;
    // Flush an initial comment so EventSource connections through a proxy
    // report `onopen` before the first process event arrives.
    stream.write_all(b": connected\nretry: 3000\n\n").await?;
    stream.flush().await?;
    while let Some(event) = bus.next_event().await {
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

async fn respond(
    stream: &mut TcpStream,
    status: u16,
    content_type: &str,
    body: Vec<u8>,
    cache: &str,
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
        "HTTP/1.1 {status} {reason}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nCache-Control: {cache}\r\nX-Content-Type-Options: nosniff\r\nConnection: close\r\n\r\n",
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
