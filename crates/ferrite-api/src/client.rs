//! RPC client with daemon auto-start and event subscription.

use std::path::{Path, PathBuf};
use std::process::{Command as StdCommand, Stdio};
use std::time::Duration;

use anyhow::{Context, Result, anyhow};
#[cfg(not(unix))]
use ferrite_proto::endpoint::{Endpoint, Hello};
use ferrite_proto::events::{Event, Subscription};
use ferrite_proto::framing::{read_frame, write_frame};
use ferrite_proto::paths::Paths;
use ferrite_proto::rpc::{Command, Reply, Request, Response};
use ferrite_proto::{ProcessRecord, StartOptions, VERSION};
#[cfg(not(unix))]
use tokio::net::TcpStream;
#[cfg(unix)]
use tokio::net::UnixStream;

#[cfg(unix)]
use std::os::unix::process::CommandExt;

/// Unix sockets on Unix; loopback TCP on Windows.
#[cfg(unix)]
type Conn = UnixStream;
#[cfg(not(unix))]
type Conn = TcpStream;

#[cfg(not(unix))]
const LOOPBACK: std::net::Ipv4Addr = std::net::Ipv4Addr::LOCALHOST;

pub struct Client {
    stream: Conn,
    next_id: u64,
    paths: Paths,
}

impl Client {
    /// Connect to a running daemon, spawning one when needed.
    pub async fn connect() -> Result<Self> {
        let mut client = Self::connect_unchecked().await?;
        client.check_version().await?;
        Ok(client)
    }

    /// Connect to a running daemon without the version check, spawning one
    /// when needed. `fe update` uses this to replace an older daemon.
    pub async fn connect_unchecked() -> Result<Self> {
        let paths = Paths::new();
        paths
            .ensure()
            .context("cannot create the Ferrite home directory")?;
        if open(&paths, false).await.is_err() {
            spawn_daemon(&paths)?;
            wait_for_daemon(&paths).await?;
        }
        Self::connect_existing_unchecked().await
    }

    /// Connect without auto-starting the daemon.
    pub async fn connect_existing() -> Result<Self> {
        let mut client = Self::connect_existing_unchecked().await?;
        client.check_version().await?;
        Ok(client)
    }

    /// Connect without auto-starting the daemon and without the version check.
    /// `fe update` uses this to save and stop a daemon from an older version.
    pub async fn connect_existing_unchecked() -> Result<Self> {
        let paths = Paths::new();
        let stream = open(&paths, false).await?;
        Ok(Client {
            stream,
            next_id: 0,
            paths,
        })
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
            return Err(anyhow!(
                response
                    .error
                    .unwrap_or_else(|| "the ferrite daemon reported an error".into())
            ));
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
        self.request(Command::Save { force: false })
            .await
            .map(|_| ())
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
        while probe_rpc(&self.paths).await {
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
        let mut stream = open(&self.paths, true)
            .await
            .context("cannot connect to the event socket")?;
        write_frame(&mut stream, &sub).await?;
        Ok(Bus {
            reader: tokio::io::BufReader::new(stream),
        })
    }

    pub fn disconnect(self) {
        drop(self);
    }
}

/// Event stream from the daemon.
pub struct Bus {
    reader: tokio::io::BufReader<Conn>,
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

fn daemon_binary_name() -> &'static str {
    if cfg!(windows) {
        "fe-daemon.exe"
    } else {
        "fe-daemon"
    }
}

fn daemon_binary() -> Result<PathBuf> {
    let name = daemon_binary_name();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let candidate = dir.join(name);
            if candidate.is_file() {
                return Ok(candidate);
            }
        }
    }
    if let Some(path) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path) {
            let candidate = dir.join(name);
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
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const DETACHED_PROCESS: u32 = 0x0000_0008;
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
        cmd.creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP);
    }
    #[cfg(windows)]
    let spawned = spawn_without_inheriting_stdio(&mut cmd);
    #[cfg(not(windows))]
    let spawned = cmd.spawn();
    spawned.with_context(|| format!("cannot start the ferrite daemon ({})", binary.display()))?;
    Ok(())
}

/// Start the daemon, but stop it from inheriting the caller's stdout and
/// stderr. A shell pipeline would otherwise wait for the daemon to exit.
#[cfg(windows)]
fn spawn_without_inheriting_stdio(cmd: &mut StdCommand) -> std::io::Result<std::process::Child> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Foundation::{
        GetHandleInformation, HANDLE_FLAG_INHERIT, SetHandleInformation,
    };

    let handles = [
        std::io::stdin().as_raw_handle(),
        std::io::stdout().as_raw_handle(),
        std::io::stderr().as_raw_handle(),
    ];
    let mut saved = Vec::new();
    for handle in handles {
        let mut flags = 0u32;
        if unsafe { GetHandleInformation(handle as _, &mut flags) } != 0 {
            unsafe { SetHandleInformation(handle as _, HANDLE_FLAG_INHERIT, 0) };
            saved.push((handle, flags));
        }
    }
    let spawned = cmd.spawn();
    for (handle, flags) in saved {
        unsafe {
            SetHandleInformation(
                handle as _,
                HANDLE_FLAG_INHERIT,
                flags & HANDLE_FLAG_INHERIT,
            )
        };
    }
    spawned
}

async fn wait_for_daemon(paths: &Paths) -> Result<()> {
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    while std::time::Instant::now() < deadline {
        if open(paths, false).await.is_ok() {
            return Ok(());
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    Err(anyhow!(
        "the ferrite daemon did not start; see {}",
        paths.daemon_log().display()
    ))
}

/// Open the command or event channel and complete the Windows handshake.
async fn open(paths: &Paths, events: bool) -> Result<Conn> {
    #[cfg(unix)]
    {
        let target = if events {
            paths.pub_socket()
        } else {
            paths.rpc_socket()
        };
        UnixStream::connect(&target)
            .await
            .with_context(|| format!("cannot connect to {}", target.display()))
    }
    #[cfg(not(unix))]
    {
        let endpoint =
            Endpoint::load(&paths.endpoint_file()).context("the ferrite daemon is not running")?;
        let port = if events {
            endpoint.pub_port
        } else {
            endpoint.rpc_port
        };
        let mut stream = TcpStream::connect((LOOPBACK, port))
            .await
            .with_context(|| format!("cannot connect to 127.0.0.1:{port}"))?;
        write_frame(
            &mut stream,
            &Hello {
                token: endpoint.token.clone(),
            },
        )
        .await?;
        let reply: Response = read_frame(&mut stream)
            .await?
            .ok_or_else(|| anyhow!("the ferrite daemon closed the connection"))?;
        if !reply.ok {
            return Err(anyhow!(reply.error.unwrap_or_else(|| {
                "the ferrite daemon refused the connection".into()
            })));
        }
        Ok(stream)
    }
}

/// Raw connection test, used while waiting for the daemon to close.
async fn probe_rpc(paths: &Paths) -> bool {
    #[cfg(unix)]
    {
        UnixStream::connect(paths.rpc_socket()).await.is_ok()
    }
    #[cfg(not(unix))]
    {
        match Endpoint::load(&paths.endpoint_file()) {
            Ok(endpoint) => TcpStream::connect((LOOPBACK, endpoint.rpc_port))
                .await
                .is_ok(),
            Err(_) => false,
        }
    }
}

/// True when the daemon socket answers.
pub async fn daemon_alive(paths: &Paths) -> bool {
    open(paths, false).await.is_ok()
}

pub fn _path_of(paths: &Paths) -> &Path {
    paths.home()
}
