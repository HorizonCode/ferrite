//! Socket server and daemon lifecycle.
//!
//! On Unix the daemon binds two Unix domain sockets. On Windows it binds two
//! loopback TCP ports and records them, with an access token, in `daemon.json`.

use std::net::SocketAddr;
use std::sync::Arc;

use anyhow::{Context, Result};
use ferrite_proto::config::GlobalConfig;
use ferrite_proto::events::Subscription;
use ferrite_proto::framing::{read_frame, write_frame};
use ferrite_proto::lock::FileLock;
use ferrite_proto::paths::Paths;
#[cfg(not(unix))]
use ferrite_proto::rpc::Reply;
use ferrite_proto::rpc::{Request, Response};
use tokio::io::{AsyncRead, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpListener;
#[cfg(unix)]
use tokio::net::UnixListener;
use tokio::sync::broadcast;

use crate::daemon::{rotation_loop, sample_loop, Daemon};

#[cfg(unix)]
async fn bind_channels(paths: &Paths, daemon: &Arc<Daemon>) -> Result<()> {
    let rpc = UnixListener::bind(paths.rpc_socket())
        .with_context(|| format!("cannot bind {}", paths.rpc_socket().display()))?;
    let pubsub = UnixListener::bind(paths.pub_socket())
        .with_context(|| format!("cannot bind {}", paths.pub_socket().display()))?;

    let rpc_daemon = daemon.clone();
    tokio::spawn(async move {
        loop {
            match rpc.accept().await {
                Ok((stream, _)) => {
                    let same_user = stream
                        .peer_cred()
                        .map(|cred| cred.uid() == unsafe { libc::getuid() })
                        .unwrap_or(true);
                    if !same_user {
                        continue;
                    }
                    let daemon = rpc_daemon.clone();
                    tokio::spawn(async move { handle_rpc(stream, daemon).await });
                }
                Err(_) => tokio::time::sleep(std::time::Duration::from_millis(10)).await,
            }
        }
    });

    let pub_daemon = daemon.clone();
    tokio::spawn(async move {
        loop {
            match pubsub.accept().await {
                Ok((stream, _)) => {
                    let daemon = pub_daemon.clone();
                    tokio::spawn(async move { handle_pub(stream, daemon).await });
                }
                Err(_) => tokio::time::sleep(std::time::Duration::from_millis(10)).await,
            }
        }
    });
    Ok(())
}

#[cfg(not(unix))]
async fn bind_channels(paths: &Paths, daemon: &Arc<Daemon>) -> Result<()> {
    use ferrite_proto::endpoint::{new_token, Endpoint};
    use std::net::Ipv4Addr;

    let rpc = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
        .await
        .context("cannot bind the command port")?;
    let pubsub = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
        .await
        .context("cannot bind the event port")?;
    let endpoint = Endpoint {
        rpc_port: rpc.local_addr()?.port(),
        pub_port: pubsub.local_addr()?.port(),
        token: new_token(),
    };
    endpoint
        .save(&paths.endpoint_file())
        .with_context(|| format!("cannot write {}", paths.endpoint_file().display()))?;

    let rpc_token = endpoint.token.clone();
    let rpc_daemon = daemon.clone();
    tokio::spawn(async move {
        loop {
            match rpc.accept().await {
                Ok((stream, _)) => {
                    let daemon = rpc_daemon.clone();
                    let token = rpc_token.clone();
                    tokio::spawn(async move {
                        let mut stream = stream;
                        if !accept_token(&mut stream, &token).await {
                            return;
                        }
                        handle_rpc(stream, daemon).await;
                    });
                }
                Err(_) => tokio::time::sleep(std::time::Duration::from_millis(10)).await,
            }
        }
    });

    let pub_token = endpoint.token.clone();
    let pub_daemon = daemon.clone();
    tokio::spawn(async move {
        loop {
            match pubsub.accept().await {
                Ok((stream, _)) => {
                    let daemon = pub_daemon.clone();
                    let token = pub_token.clone();
                    tokio::spawn(async move {
                        let mut stream = stream;
                        if !accept_token(&mut stream, &token).await {
                            return;
                        }
                        handle_pub(stream, daemon).await;
                    });
                }
                Err(_) => tokio::time::sleep(std::time::Duration::from_millis(10)).await,
            }
        }
    });
    Ok(())
}

/// Check the first frame and answer it, so the client knows it may continue.
#[cfg(not(unix))]
async fn accept_token<S>(stream: &mut S, token: &str) -> bool
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let hello: ferrite_proto::endpoint::Hello = match read_frame(stream).await {
        Ok(Some(hello)) => hello,
        _ => return false,
    };
    if hello.token != token {
        let _ = write_frame(stream, &Response::err(0, "invalid daemon token")).await;
        return false;
    }
    write_frame(stream, &Response::ok(0, Reply::Ok))
        .await
        .is_ok()
}

pub async fn run() -> Result<()> {
    let paths = Paths::new();
    paths
        .ensure()
        .context("cannot create the Ferrite home directory")?;

    let lock_path = paths.lock_file();
    let Some(_lock) = FileLock::try_acquire(&lock_path)
        .with_context(|| format!("cannot lock {}", lock_path.display()))?
    else {
        eprintln!(
            "ferrite daemon already running (pid file {})",
            paths.pid_file().display()
        );
        return Ok(());
    };

    let _ = std::fs::remove_file(paths.web_url_file());
    #[cfg(unix)]
    {
        let _ = std::fs::remove_file(paths.rpc_socket());
        let _ = std::fs::remove_file(paths.pub_socket());
    }
    #[cfg(not(unix))]
    ferrite_proto::endpoint::Endpoint::remove(&paths.endpoint_file());
    std::fs::write(paths.pid_file(), std::process::id().to_string())
        .context("cannot write the daemon pid file")?;

    let daemon = Daemon::new(paths.clone());
    bind_channels(&paths, &daemon).await?;

    start_web(&paths, &daemon).await;

    tokio::spawn(sample_loop(daemon.clone()));
    tokio::spawn(rotation_loop(daemon.clone()));

    let _ = daemon.events.send(ferrite_proto::Event::Daemon {
        event: "online".into(),
        message: format!("ferrite daemon {} ready", ferrite_proto::VERSION),
    });

    if resurrect_requested() {
        restore_dump(&paths, &daemon).await;
    }

    wait_for_shutdown(&daemon).await;

    daemon.shutdown_all().await;
    #[cfg(unix)]
    {
        let _ = std::fs::remove_file(paths.rpc_socket());
        let _ = std::fs::remove_file(paths.pub_socket());
    }
    #[cfg(not(unix))]
    ferrite_proto::endpoint::Endpoint::remove(&paths.endpoint_file());
    let _ = std::fs::remove_file(paths.web_url_file());
    let _ = std::fs::remove_file(paths.pid_file());
    Ok(())
}

/// True when the boot task asked for the saved dump to be restored.
///
/// Task Scheduler runs the actions of one task one after the other and waits
/// for each action to exit. The daemon never exits, so the Windows startup
/// task sets this variable and the daemon restores the dump itself.
fn resurrect_requested() -> bool {
    match std::env::var("FERRITE_RESURRECT") {
        Ok(value) => !value.is_empty() && value != "0" && !value.eq_ignore_ascii_case("false"),
        Err(_) => false,
    }
}

/// Restore the apps saved with `fe save`, like `fe resurrect`.
async fn restore_dump(paths: &Paths, daemon: &Arc<Daemon>) {
    if !paths.dump_file().exists() {
        println!("no saved dump to restore");
        return;
    }
    match daemon.resurrect(false).await {
        Ok((records, warnings)) => {
            println!(
                "restored {count} process{plural} from {path}",
                count = records.len(),
                plural = if records.len() == 1 { "" } else { "es" },
                path = paths.dump_file().display()
            );
            for warning in warnings {
                eprintln!("ferrite daemon: {warning}");
            }
        }
        Err(error) => eprintln!("ferrite daemon: cannot restore the dump: {error}"),
    }
}

async fn wait_for_shutdown(daemon: &Arc<Daemon>) {
    let mut shutdown_rx = daemon.shutdown.subscribe();
    #[cfg(unix)]
    {
        let Ok(mut sigterm) =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        else {
            return;
        };
        let Ok(mut sigint) =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::interrupt())
        else {
            return;
        };
        tokio::select! {
            _ = shutdown_rx.recv() => {}
            _ = sigterm.recv() => {}
            _ = sigint.recv() => {}
        }
    }
    #[cfg(not(unix))]
    {
        tokio::select! {
            _ = shutdown_rx.recv() => {}
            _ = tokio::signal::ctrl_c() => {}
        }
    }
}

async fn start_web(paths: &Paths, daemon: &Arc<Daemon>) {
    let config = daemon.config.read().await.clone();
    if !config.web_enabled() {
        let _ = std::fs::remove_file(paths.web_url_file());
        println!("ferrite web UI disabled (web:enabled=false)");
        return;
    }
    let addr = match web_address(&config) {
        Ok(addr) => addr,
        Err(error) => {
            eprintln!("ferrite daemon: web UI disabled: {error:#}");
            return;
        }
    };
    let token = match ferrite_api::web::load_or_create_token(&paths.web_token_file()) {
        Ok(token) => token,
        Err(error) => {
            eprintln!("ferrite daemon: web UI disabled: {error:#}");
            return;
        }
    };
    // The token stays in this state, so `fe web:rotate` can replace it while the
    // listener runs.
    daemon.web_token.replace(token);
    let listener = match TcpListener::bind(addr).await {
        Ok(listener) => listener,
        Err(error) => {
            eprintln!("ferrite daemon: web UI unavailable at {addr}: {error}");
            return;
        }
    };
    let local = match listener.local_addr() {
        Ok(local) => local,
        Err(error) => {
            eprintln!("ferrite daemon: web UI unavailable: {error}");
            return;
        }
    };
    if let Err(error) = std::fs::write(paths.web_url_file(), format!("http://{local}/\n")) {
        eprintln!("ferrite daemon: cannot record the web UI address: {error}");
    }
    let web_token = daemon.web_token.clone();
    tokio::spawn(async move {
        if let Err(error) = ferrite_api::web::serve_listener(listener, web_token).await {
            eprintln!("ferrite daemon: web UI stopped: {error:#}");
        }
    });
}

fn web_address(config: &GlobalConfig) -> Result<SocketAddr> {
    let host = config
        .lookup("web:host")
        .unwrap_or_else(|| "127.0.0.1".to_string());
    let port = config
        .lookup("web:port")
        .map(|value| value.trim().parse::<u16>())
        .transpose()
        .context("invalid web:port (expected 1-65535)")?
        .unwrap_or(ferrite_api::web::DEFAULT_PORT);
    let host = host.trim();
    let target = if host.contains(':') && !host.starts_with('[') {
        format!("[{host}]:{port}")
    } else {
        format!("{host}:{port}")
    };
    target
        .parse()
        .with_context(|| format!("invalid web address `{host}:{port}`"))
}

async fn handle_rpc<S>(mut stream: S, daemon: Arc<Daemon>)
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    loop {
        let request: Request = match read_frame(&mut stream).await {
            Ok(Some(request)) => request,
            Ok(None) => break,
            Err(_) => break,
        };
        let id = request.id;
        let response = match daemon.dispatch(request.cmd).await {
            Ok((reply, warnings)) => Response::ok(id, reply).with_warnings(warnings),
            Err(error) => Response::err(id, error),
        };
        if write_frame(&mut stream, &response).await.is_err() {
            break;
        }
    }
}

async fn handle_pub<S>(mut stream: S, daemon: Arc<Daemon>)
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let subscription: Subscription = match read_frame(&mut stream).await {
        Ok(Some(sub)) => sub,
        _ => return,
    };
    let mut rx = daemon.events.subscribe();
    let sub = subscription;
    loop {
        match rx.recv().await {
            Ok(event) => {
                if !sub.matches(&event) {
                    continue;
                }
                let Ok(mut line) = serde_json::to_vec(&event) else {
                    continue;
                };
                line.push(b'\n');
                if stream.write_all(&line).await.is_err() {
                    return;
                }
                if stream.flush().await.is_err() {
                    return;
                }
            }
            Err(broadcast::error::RecvError::Lagged(_)) => continue,
            Err(broadcast::error::RecvError::Closed) => return,
        }
    }
}
