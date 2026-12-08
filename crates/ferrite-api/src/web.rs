//! Web UI + HTTP JSON API (`fe web`).
//!
//! Routes:
//!   GET  /                           embedded SPA
//!   GET  /api/processes              process list
//!   GET  /api/processes/:id          one process
//!   POST /api/processes/:id/restart  restart
//!   POST /api/processes/:id/stop     stop
//!   POST /api/processes/:id/reload   reload
//!   POST /api/processes/:id/delete   delete
//!   GET  /api/logs/:id               SSE log stream
//!
//! `/processes...` and `/logs/:id` remain as aliases for older clients. Static
//! assets are embedded in the binary by `ferrite-assets`; requests without a
//! file extension fall back to `index.html`.

use std::net::SocketAddr;

use anyhow::{anyhow, Result};
use ferrite_proto::events::Subscription;
use ferrite_proto::rpc::Command;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

use crate::client::Client;

pub async fn serve(addr: SocketAddr, token: Option<String>) -> Result<()> {
    let listener = TcpListener::bind(addr)
        .await
        .map_err(|e| anyhow!("cannot bind the web server to {addr}: {e}"))?;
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

struct RequestInfo {
    method: String,
    path: String,
    query: String,
    bearer: Option<String>,
}

async fn read_request(stream: &mut TcpStream) -> Option<RequestInfo> {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 2048];
    loop {
        let n = stream.read(&mut chunk).await.ok()?;
        if n == 0 {
            return None;
        }
        buf.extend_from_slice(&chunk[..n]);
        if buf.windows(4).any(|w| w == b"\r\n\r\n") || buf.len() > 64 * 1024 {
            break;
        }
    }
    let text = String::from_utf8_lossy(&buf).to_string();
    let mut lines = text.split("\r\n");
    let start = lines.next()?;
    let mut parts = start.split_whitespace();
    let method = parts.next()?.to_string();
    let target = parts.next()?;
    let (path, query) = match target.split_once('?') {
        Some((path, query)) => (path.to_string(), query.to_string()),
        None => (target.to_string(), String::new()),
    };
    let mut bearer = None;
    for line in lines {
        if let Some((key, value)) = line.split_once(':') {
            if key.eq_ignore_ascii_case("authorization") {
                bearer = Some(value.trim().to_string());
            }
            if key.eq_ignore_ascii_case("x-ferrite-token") {
                bearer = Some(format!("Bearer {}", value.trim()));
            }
        }
    }
    Some(RequestInfo {
        method,
        path,
        query,
        bearer,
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
    if bearer == expected {
        return true;
    }
    // `EventSource` cannot set headers, so the log stream accepts `?token=`.
    query_param(&info.query, "token").as_deref().map(str::trim) == Some(expected)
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

    let mut client = match Client::connect().await {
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

    if let Some(rest) = api_path.strip_prefix("/logs/") {
        let id: i64 = rest.parse().unwrap_or(-1);
        let sub = Subscription::for_targets(vec![id], vec![]);
        let mut bus = match client.subscribe(sub).await {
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
        stream
            .write_all(
                b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-cache\r\nConnection: keep-alive\r\n\r\n",
            )
            .await?;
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
        return Ok(());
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
                    "stop" => Command::Stop {
                        targets: vec![target],
                    },
                    "reload" => Command::Reload {
                        targets: vec![target],
                        graceful: false,
                    },
                    "delete" => Command::Delete {
                        targets: vec![target],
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
