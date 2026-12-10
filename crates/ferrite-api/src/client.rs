//! RPC client with daemon auto-start and event subscription.

use std::path::{Path, PathBuf};
use std::process::{Command as StdCommand, Stdio};
use std::time::Duration;

use anyhow::{anyhow, Context, Result};
use ferrite_proto::events::{Event, Subscription};
use ferrite_proto::framing::{read_frame, write_frame};
use ferrite_proto::paths::Paths;
use ferrite_proto::rpc::{Command, Reply, Request, Response};
use ferrite_proto::{ProcessRecord, StartOptions, VERSION};
use tokio::net::UnixStream;

#[cfg(unix)]
use std::os::unix::process::CommandExt;

pub struct Client {
    stream: UnixStream,
    next_id: u64,
    paths: Paths,
}

impl Client {
    /// Connect to a running daemon, spawning one when needed.
    pub async fn connect() -> Result<Self> {
        let paths = Paths::new();
        paths
            .ensure()
            .context("cannot create the Ferrite home directory")?;
        if UnixStream::connect(paths.rpc_socket()).await.is_err() {
            spawn_daemon(&paths)?;
            wait_for_daemon(&paths).await?;
        }
        Self::connect_existing().await
    }

    /// Connect without auto-starting the daemon.
    pub async fn connect_existing() -> Result<Self> {
        let paths = Paths::new();
        let stream = UnixStream::connect(paths.rpc_socket())
            .await
            .with_context(|| format!("cannot connect to {}", paths.rpc_socket().display()))?;
        let mut client = Client {
            stream,
            next_id: 0,
            paths,
        };
        client.check_version().await?;
        Ok(client)
    }

    async fn check_version(&mut self) -> Result<()> {
        if let Ok((Reply::Pong { version, .. }, _)) = self.request(Command::Ping).await {
            let local = ferrite_proto::version_major_minor();
            let remote: String = {
                let mut parts = version.split('.');
                format!(
                    "{}.{}",
                    parts.next().unwrap_or("0"),
                    parts.next().unwrap_or("0")
                )
            };
            if local != remote {
                return Err(anyhow!(
                    "daemon version {version} does not match the CLI version {VERSION}; run `fe update`"
                ));
            }
        }
        Ok(())
    }

    pub fn paths(&self) -> &Paths {
        &self.paths
    }

    pub async fn request(&mut self, cmd: Command) -> Result<(Reply, Vec<String>)> {
        self.next_id += 1;
        let id = self.next_id;
        write_frame(&mut self.stream, &Request { id, cmd }).await?;
        let response: Response = read_frame(&mut self.stream)
            .await?
            .ok_or_else(|| anyhow!("the ferrite daemon closed the connection"))?;
        if !response.ok {
            return Err(anyhow!(response
                .error
                .unwrap_or_else(|| "the ferrite daemon reported an error".into())));
        }
        Ok((response.reply.unwrap_or(Reply::Ok), response.warnings))
    }

    async fn records(&mut self, cmd: Command) -> Result<Vec<ProcessRecord>> {
        match self.request(cmd).await? {
            (Reply::Records { records }, _) => Ok(records),
            (other, warnings) => Err(anyhow!("unexpected daemon reply: {other:?} {warnings:?}")),
        }
    }

    pub async fn list(&mut self) -> Result<Vec<ProcessRecord>> {
        self.list_with_modules(false).await
    }

    pub async fn list_with_modules(&mut self, include_modules: bool) -> Result<Vec<ProcessRecord>> {
        self.records(Command::List { include_modules }).await
    }

    pub async fn describe(&mut self, targets: Vec<String>) -> Result<Vec<ProcessRecord>> {
        self.records(Command::Describe { targets }).await
    }

    pub async fn start(
        &mut self,
        apps: Vec<StartOptions>,
        env: Option<String>,
        only: Vec<String>,
        force: bool,
    ) -> Result<Vec<ProcessRecord>> {
        self.records(Command::Start {
            apps,
            env,
            only,
            force,
        })
        .await
    }

    pub async fn stop(&mut self, targets: Vec<String>) -> Result<()> {
        self.request(Command::Stop { targets }).await.map(|_| ())
    }

    pub async fn restart(&mut self, targets: Vec<String>) -> Result<()> {
        self.request(Command::Restart { targets, env: None })
            .await
            .map(|_| ())
    }

    pub async fn reload(&mut self, targets: Vec<String>) -> Result<()> {
        self.request(Command::Reload {
            targets,
            graceful: false,
            env: None,
        })
        .await
        .map(|_| ())
    }

    pub async fn delete(
        &mut self,
        targets: Vec<String>,
        containers: bool,
        volumes: bool,
    ) -> Result<()> {
        self.request(Command::Delete {
            targets,
            containers,
            volumes,
        })
        .await
        .map(|_| ())
    }

    pub async fn send_signal(&mut self, signal: &str, targets: Vec<String>) -> Result<()> {
        self.request(Command::SendSignal {
            signal: signal.to_string(),
            targets,
        })
        .await
        .map(|_| ())
    }

    pub async fn save(&mut self) -> Result<()> {
        self.request(Command::Save).await.map(|_| ())
    }

    pub async fn resurrect(&mut self) -> Result<()> {
        self.request(Command::Resurrect { force: false })
            .await
            .map(|_| ())
    }

    /// Stop every app and the daemon itself.
    pub async fn kill_daemon(&mut self) -> Result<()> {
        self.request(Command::Kill).await.map(|_| ())
    }

    /// Wait until the daemon socket refuses connections, so the next command
    /// starts a fresh daemon instead of talking to one that is shutting down.
    pub async fn wait_for_shutdown(&self, timeout: std::time::Duration) -> Result<()> {
        let deadline = tokio::time::Instant::now() + timeout;
        while UnixStream::connect(self.paths.rpc_socket()).await.is_ok() {
            if tokio::time::Instant::now() >= deadline {
                return Err(anyhow!(
                    "the daemon did not shut down within {}s",
                    timeout.as_secs()
                ));
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        Ok(())
    }

    pub async fn subscribe(&self, sub: Subscription) -> Result<Bus> {
        let mut stream = UnixStream::connect(self.paths.pub_socket())
            .await
            .with_context(|| {
                format!(
                    "cannot connect to the event socket {}",
                    self.paths.pub_socket().display()
                )
            })?;
        write_frame(&mut stream, &sub).await?;
        Ok(Bus {
            reader: tokio::io::BufReader::new(stream),
        })
    }

    pub fn disconnect(self) {
        drop(self);
    }
}

/// Event stream from `pub.sock`.
pub struct Bus {
    reader: tokio::io::BufReader<UnixStream>,
}

impl Bus {
    pub async fn next_event(&mut self) -> Option<Event> {
        use tokio::io::AsyncBufReadExt;
        loop {
            let mut line = String::new();
            match self.reader.read_line(&mut line).await {
                Ok(0) => return None,
                Ok(_) => {}
                Err(_) => return None,
            }
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            if let Ok(event) = serde_json::from_str::<Event>(trimmed) {
                return Some(event);
            }
        }
    }
}

fn daemon_binary() -> Result<PathBuf> {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let candidate = dir.join("fe-daemon");
            if candidate.is_file() {
                return Ok(candidate);
            }
        }
    }
    if let Some(path) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path) {
            let candidate = dir.join("fe-daemon");
            if candidate.is_file() {
                return Ok(candidate);
            }
        }
    }
    Err(anyhow!(
        "cannot find the `fe-daemon` binary next to `fe` or on PATH; reinstall Ferrite"
    ))
}

fn spawn_daemon(paths: &Paths) -> Result<()> {
    let binary = daemon_binary()?;
    paths.ensure()?;
    let log = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(paths.daemon_log())
        .with_context(|| format!("cannot open {}", paths.daemon_log().display()))?;
    let mut cmd = StdCommand::new(&binary);
    cmd.stdin(Stdio::null())
        .stdout(Stdio::from(log.try_clone()?))
        .stderr(Stdio::from(log));
    #[cfg(unix)]
    unsafe {
        cmd.pre_exec(|| {
            if libc::setsid() == -1 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }
    cmd.spawn()
        .with_context(|| format!("cannot start the ferrite daemon ({})", binary.display()))?;
    Ok(())
}

async fn wait_for_daemon(paths: &Paths) -> Result<()> {
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    while std::time::Instant::now() < deadline {
        if UnixStream::connect(paths.rpc_socket()).await.is_ok() {
            return Ok(());
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    Err(anyhow!(
        "the ferrite daemon did not start; see {}",
        paths.daemon_log().display()
    ))
}

/// True when the daemon socket answers.
pub async fn daemon_alive(paths: &Paths) -> bool {
    if UnixStream::connect(paths.rpc_socket()).await.is_err() {
        return false;
    }
    true
}

pub fn _path_of(paths: &Paths) -> &Path {
    paths.home()
}
