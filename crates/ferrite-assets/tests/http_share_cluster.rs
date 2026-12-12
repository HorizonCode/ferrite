//! Runs a real Bun cluster HTTP app with the port-sharing preload and checks
//! that both workers answer. Skipped when `bun` is not on PATH.

use std::collections::BTreeSet;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

/// Cluster app: the primary forks two workers, each worker serves `node:http`.
/// Every answer names the worker pid and whether the preload's shim is on.
const APP: &str = r#"
const cluster = require('cluster');
const http = require('http');
const port = Number(process.env.PORT);

if (cluster.isPrimary) {
  cluster.setupPrimary({
    exec: __filename,
    args: [],
    execArgv: ['--preload', process.env.PRELOAD],
  });
  for (let i = 0; i < 2; i++) cluster.fork();
  const stop = () => {
    for (const id of Object.keys(cluster.workers || {})) {
      try {
        cluster.workers[id].process.kill('SIGKILL');
      } catch (_) {
        /* already gone */
      }
    }
    process.exit(0);
  };
  process.on('SIGTERM', stop);
  process.on('SIGINT', stop);
} else {
  process.on('disconnect', () => process.exit(0));
  const server = http.createServer((req, res) => {
    res.end(process.pid + ' ' + Boolean(server.listen.__ferriteSharedListen));
  });
  server.listen(port);
}
"#;

/// Kills the app and removes its temporary directory, even on a failed assert.
struct Harness {
    child: Option<Child>,
    dir: PathBuf,
}

impl Drop for Harness {
    fn drop(&mut self) {
        if let Some(child) = self.child.as_mut() {
            let _ = child.kill();
            let _ = child.wait();
        }
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn bun_available() -> bool {
    Command::new("bun")
        .arg("--version")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|status| status.success())
        .unwrap_or(false)
}

fn free_port() -> Option<u16> {
    TcpListener::bind("127.0.0.1:0")
        .ok()
        .and_then(|listener| listener.local_addr().ok())
        .map(|addr| addr.port())
}

/// One `GET /` on a fresh connection; returns the trimmed body.
fn get(port: u16) -> Option<String> {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).ok()?;
    stream.set_read_timeout(Some(Duration::from_secs(2))).ok()?;
    stream
        .set_write_timeout(Some(Duration::from_secs(2)))
        .ok()?;
    stream
        .write_all(b"GET / HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n")
        .ok()?;
    let mut response = String::new();
    stream.read_to_string(&mut response).ok()?;
    let (_, body) = response.split_once("\r\n\r\n")?;
    let body = body.trim();
    if body.is_empty() {
        None
    } else {
        Some(body.to_string())
    }
}

#[test]
fn bun_cluster_http_workers_share_one_port() {
    if !bun_available() {
        eprintln!("skipping: bun is not on PATH");
        return;
    }

    let dir = std::env::temp_dir().join(format!("ferrite-http-share-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    std::fs::write(dir.join("preload.js"), ferrite_assets::HTTP_SHARE).expect("write preload");
    std::fs::write(dir.join("app.js"), APP).expect("write app");

    let port = free_port().expect("a free port");
    let mut harness = Harness {
        child: None,
        dir: dir.clone(),
    };
    let log = std::fs::File::create(dir.join("bun.log")).expect("write log");
    let log_err = log.try_clone().expect("clone log");
    let child = Command::new("bun")
        .arg(dir.join("app.js"))
        .current_dir(&dir)
        .env("PORT", port.to_string())
        .env("PRELOAD", dir.join("preload.js"))
        .stdout(Stdio::from(log))
        .stderr(Stdio::from(log_err))
        .spawn()
        .expect("spawn bun");
    harness.child = Some(child);

    // Wait for the primary to accept connections.
    let deadline = Instant::now() + Duration::from_secs(15);
    let mut body = None;
    while Instant::now() < deadline && body.is_none() {
        body = get(port);
        if body.is_none() {
            std::thread::sleep(Duration::from_millis(100));
        }
    }
    let body = body.expect("the Bun cluster app did not answer");

    let mut pids: BTreeSet<String> = BTreeSet::new();
    let mut requests = 0;
    let record = |body: &str, pids: &mut BTreeSet<String>| {
        let (pid, shim) = body
            .split_once(' ')
            .unwrap_or_else(|| panic!("unexpected body {body:?}"));
        assert_eq!(
            shim, "true",
            "worker {pid} did not get the shared net shim from http_share.js"
        );
        pids.insert(pid.to_string());
    };
    record(&body, &mut pids);
    while requests < 40 && pids.len() < 2 {
        if let Some(body) = get(port) {
            record(&body, &mut pids);
        }
        requests += 1;
        std::thread::sleep(Duration::from_millis(20));
    }

    assert_eq!(
        pids.len(),
        2,
        "only one worker answered ({pids:?}); the shared net shim did not spread requests"
    );
}
