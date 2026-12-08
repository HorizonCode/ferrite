//! Socket server and daemon lifecycle.

use std::sync::Arc;

use anyhow::{Context, Result};
use ferrite_proto::events::Subscription;
use ferrite_proto::framing::{read_frame, write_frame};
use ferrite_proto::lock::FileLock;
use ferrite_proto::paths::Paths;
use ferrite_proto::rpc::{Request, Response};
use tokio::io::AsyncWriteExt;
use tokio::net::{UnixListener, UnixStream};
use tokio::sync::broadcast;

use crate::daemon::{rotation_loop, sample_loop, Daemon};

pub async fn run() -> Result<()> {
    #[cfg(not(unix))]
    {
        anyhow::bail!(
            "the Ferrite daemon requires Unix domain sockets; Windows is not supported yet"
        );
    }
    #[cfg(unix)]
    run_unix().await
}

#[cfg(unix)]
async fn run_unix() -> Result<()> {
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

    let _ = std::fs::remove_file(paths.rpc_socket());
    let _ = std::fs::remove_file(paths.pub_socket());
    std::fs::write(paths.pid_file(), std::process::id().to_string())
        .context("cannot write the daemon pid file")?;

    let daemon = Daemon::new(paths.clone());

    let rpc = UnixListener::bind(paths.rpc_socket())
        .with_context(|| format!("cannot bind {}", paths.rpc_socket().display()))?;
    let pubsub = UnixListener::bind(paths.pub_socket())
        .with_context(|| format!("cannot bind {}", paths.pub_socket().display()))?;

    let rpc_daemon = daemon.clone();
    tokio::spawn(async move {
        loop {
            match rpc.accept().await {
                Ok((stream, _)) => {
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

    tokio::spawn(sample_loop(daemon.clone()));
    tokio::spawn(rotation_loop(daemon.clone()));

    let _ = daemon.events.send(ferrite_proto::Event::Daemon {
        event: "online".into(),
        message: format!("ferrite daemon {} ready", ferrite_proto::VERSION),
    });

    let mut sigterm = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())?;
    let mut sigint = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::interrupt())?;
    let mut shutdown_rx = daemon.shutdown.subscribe();

    tokio::select! {
        _ = shutdown_rx.recv() => {}
        _ = sigterm.recv() => {}
        _ = sigint.recv() => {}
    }

    daemon.shutdown_all().await;
    let _ = std::fs::remove_file(paths.rpc_socket());
    let _ = std::fs::remove_file(paths.pub_socket());
    let _ = std::fs::remove_file(paths.pid_file());
    Ok(())
}

async fn handle_rpc(mut stream: UnixStream, daemon: Arc<Daemon>) {
    #[cfg(unix)]
    {
        let same_user = stream
            .peer_cred()
            .map(|cred| cred.uid() == unsafe { libc::getuid() })
            .unwrap_or(true);
        if !same_user {
            return;
        }
    }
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

async fn handle_pub(mut stream: UnixStream, daemon: Arc<Daemon>) {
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
