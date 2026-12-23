//! Periodic health checks: an HTTP, TCP or command probe per app.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

use ferrite_proto::config::{HealthCheck, HealthKind};
use ferrite_proto::record::ProcStatus;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::{RwLock, mpsc};

use crate::supervisor::{Internal, Snapshot};

/// Start the probe loop of one app. It ends when the supervisor's channel
/// closes, so it never outlives the app.
pub fn spawn(
    check: HealthCheck,
    cwd: PathBuf,
    snap: Arc<RwLock<Snapshot>>,
    tx: mpsc::Sender<Internal>,
) {
    tokio::spawn(run(check, cwd, snap, tx));
}

async fn run(
    check: HealthCheck,
    cwd: PathBuf,
    snap: Arc<RwLock<Snapshot>>,
    tx: mpsc::Sender<Internal>,
) {
    // A very short interval would only load the machine; one check per second
    // is the floor.
    let interval = Duration::from_millis(check.interval.max(1000));
    // The first probe runs soon after the app is online, so `fe describe`
    // shows a result without waiting for a full interval.
    let mut wait = interval.min(Duration::from_secs(1));
    loop {
        tokio::time::sleep(wait).await;
        wait = interval;
        if tx.is_closed() {
            return;
        }
        let online = {
            let snap = snap.read().await;
            snap.status == ProcStatus::Online
        };
        if !online {
            continue;
        }
        let message = match probe(&check, &cwd).await {
            Ok(()) => Internal::HealthProbe {
                ok: true,
                detail: None,
            },
            Err(error) => Internal::HealthProbe {
                ok: false,
                detail: Some(error),
            },
        };
        if tx.send(message).await.is_err() {
            return;
        }
    }
}

/// Run one probe. `Ok` means the app answers.
pub async fn probe(check: &HealthCheck, cwd: &Path) -> Result<(), String> {
    match check.kind {
        HealthKind::Tcp => tcp_probe(check.port, check.timeout).await,
        HealthKind::Http => http_probe(&check.url, check.timeout).await,
        HealthKind::Command => command_probe(&check.command, cwd, check.timeout).await,
    }
}

async fn tcp_probe(port: u16, timeout: u64) -> Result<(), String> {
    let ms = timeout.max(100);
    let addr = format!("127.0.0.1:{port}");
    match tokio::time::timeout(Duration::from_millis(ms), TcpStream::connect(&addr)).await {
        Ok(Ok(_)) => Ok(()),
        Ok(Err(error)) => Err(format!("cannot connect to {addr}: {error}")),
        Err(_) => Err(format!("{addr} did not answer in {ms}ms")),
    }
}

/// Split `http://host:port/path` into its parts. Only plain HTTP is supported:
/// Ferrite has no TLS client.
pub fn parse_http_url(url: &str) -> Result<(String, u16, String), String> {
    let text = url.trim();
    if text.starts_with("https://") {
        return Err("https health checks are not supported; use http or tcp".into());
    }
    let rest = text
        .strip_prefix("http://")
        .ok_or_else(|| format!("`{text}` must start with http://"))?;
    let (authority, path) = match rest.find('/') {
        Some(index) => (&rest[..index], &rest[index..]),
        None => (rest, "/"),
    };
    if authority.is_empty() {
        return Err(format!("`{text}` has no host"));
    }
    let (host, port) = match authority.rsplit_once(':') {
        Some((host, port)) => match port.parse::<u16>() {
            Ok(port) => (host, port),
            Err(_) => (authority, 80),
        },
        None => (authority, 80),
    };
    if host.is_empty() {
        return Err(format!("`{text}` has no host"));
    }
    Ok((host.to_string(), port, path.to_string()))
}

async fn http_probe(url: &str, timeout: u64) -> Result<(), String> {
    let (host, port, path) = parse_http_url(url)?;
    let ms = timeout.max(100);
    let addr = format!("{host}:{port}");
    let connect = tokio::time::timeout(Duration::from_millis(ms), TcpStream::connect(&addr));
    let mut stream = match connect.await {
        Ok(Ok(stream)) => stream,
        Ok(Err(error)) => return Err(format!("cannot connect to {addr}: {error}")),
        Err(_) => return Err(format!("{addr} did not answer in {ms}ms")),
    };
    let request = format!(
        "GET {path} HTTP/1.1\r\nHost: {host}\r\nUser-Agent: ferrite\r\nConnection: close\r\n\r\n"
    );
    if let Err(error) = stream.write_all(request.as_bytes()).await {
        return Err(format!("cannot send the request to {addr}: {error}"));
    }
    let mut buffer = [0u8; 256];
    let read = tokio::time::timeout(Duration::from_millis(ms), stream.read(&mut buffer)).await;
    let size = match read {
        Ok(Ok(size)) => size,
        Ok(Err(error)) => return Err(format!("cannot read the reply from {addr}: {error}")),
        Err(_) => return Err(format!("{addr} did not answer in {ms}ms")),
    };
    let head = String::from_utf8_lossy(&buffer[..size]);
    let line = head.lines().next().unwrap_or_default();
    let code = line
        .split_whitespace()
        .nth(1)
        .and_then(|code| code.parse::<u16>().ok());
    match code {
        Some(code) if (200..400).contains(&code) => Ok(()),
        Some(code) => Err(format!("{url} answered {code}")),
        None => Err(format!("{url} sent no HTTP status")),
    }
}

async fn command_probe(command: &str, cwd: &Path, timeout: u64) -> Result<(), String> {
    let ms = timeout.max(100);
    let mut cmd = if cfg!(windows) {
        let mut cmd = tokio::process::Command::new("cmd");
        cmd.args(["/d", "/s", "/c", command]);
        cmd
    } else {
        let mut cmd = tokio::process::Command::new("sh");
        cmd.args(["-c", command]);
        cmd
    };
    cmd.current_dir(cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    let child = cmd
        .spawn()
        .map_err(|error| format!("cannot run `{command}`: {error}"))?;
    match tokio::time::timeout(Duration::from_millis(ms), child.wait_with_output()).await {
        Ok(Ok(output)) if output.status.success() => Ok(()),
        Ok(Ok(output)) => {
            let code = output
                .status
                .code()
                .map(|code| code.to_string())
                .unwrap_or_else(|| "a signal".to_string());
            let stderr = String::from_utf8_lossy(&output.stderr);
            let last = stderr.trim().lines().last().unwrap_or_default();
            if last.is_empty() {
                Err(format!("`{command}` exited {code}"))
            } else {
                Err(format!("`{command}` exited {code}: {last}"))
            }
        }
        Ok(Err(error)) => Err(format!("cannot wait for `{command}`: {error}")),
        Err(_) => Err(format!("`{command}` did not finish in {ms}ms")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ferrite_proto::config::HealthCheck;

    #[test]
    fn reads_http_urls() {
        assert_eq!(
            parse_http_url("http://127.0.0.1:3000/health").unwrap(),
            ("127.0.0.1".to_string(), 3000, "/health".to_string())
        );
        assert_eq!(
            parse_http_url("http://localhost").unwrap(),
            ("localhost".to_string(), 80, "/".to_string())
        );
        assert!(
            parse_http_url("https://example.com/x")
                .unwrap_err()
                .contains("not supported")
        );
        assert!(parse_http_url("127.0.0.1:3000").is_err());
    }

    #[tokio::test]
    async fn tcp_probe_sees_a_listener() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        // Keep the listener alive for the probe.
        let accept = tokio::spawn(async move {
            let _ = listener.accept().await;
        });
        let check = HealthCheck {
            kind: HealthKind::Tcp,
            port,
            ..Default::default()
        };
        probe(&check, Path::new(".")).await.unwrap();
        accept.abort();
    }

    #[tokio::test]
    async fn tcp_probe_reports_a_closed_port() {
        // Port 0 gives a free port, but a test that runs at the same time can
        // take the port again after the listener closes. Try a few ports so the
        // test does not fail by chance.
        let mut answered = Vec::new();
        for _ in 0..8 {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let port = listener.local_addr().unwrap().port();
            drop(listener);
            let check = HealthCheck {
                kind: HealthKind::Tcp,
                port,
                ..Default::default()
            };
            match probe(&check, Path::new(".")).await {
                Err(error) => {
                    assert!(error.contains(&port.to_string()), "{error}");
                    return;
                }
                Ok(()) => answered.push(port),
            }
        }
        panic!("every closed port answered: {answered:?}");
    }

    #[tokio::test]
    async fn http_probe_reads_a_status_code() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            if let Ok((mut socket, _)) = listener.accept().await {
                let mut buffer = [0u8; 128];
                let _ = socket.read(&mut buffer).await;
                let _ = socket
                    .write_all(b"HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n")
                    .await;
            }
        });
        let check = HealthCheck {
            kind: HealthKind::Http,
            url: format!("http://127.0.0.1:{port}/health"),
            ..Default::default()
        };
        probe(&check, Path::new(".")).await.unwrap();
    }

    #[tokio::test]
    async fn command_probe_uses_the_exit_code() {
        let ok = HealthCheck {
            kind: HealthKind::Command,
            command: "exit 0".into(),
            ..Default::default()
        };
        probe(&ok, Path::new(".")).await.unwrap();

        // The probe runs the command through the platform shell, so the test
        // needs that shell's syntax.
        let bad_command = if cfg!(windows) {
            "echo broken 1>&2 & exit /b 3"
        } else {
            "echo broken >&2; exit 3"
        };
        let bad = HealthCheck {
            kind: HealthKind::Command,
            command: bad_command.into(),
            ..Default::default()
        };
        let error = probe(&bad, Path::new(".")).await.unwrap_err();
        assert!(error.contains("exited 3"), "{error}");
        assert!(error.contains("broken"), "{error}");
    }
}
