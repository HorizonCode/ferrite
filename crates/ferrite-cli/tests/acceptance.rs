//! End-to-end acceptance tests driving the real `fe` / `fe-daemon` binaries.
//!
//! Each test gets an isolated `FERRITE_HOME`, so the daemons do not interfere.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::Once;
use std::time::{Duration, Instant};

fn fe_bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_fe"))
}

fn ensure_daemon_binary() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        // Cargo does not necessarily rebuild another package's binaries for
        // this test target, so build the daemon explicitly to avoid testing a
        // stale binary.
        let workspace = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let status = Command::new(env!("CARGO"))
            .args(["build", "-q", "-p", "ferrite-daemon", "--bin", "fe-daemon"])
            .current_dir(workspace)
            .status()
            .expect("cargo build fe-daemon");
        assert!(status.success(), "could not build fe-daemon");
        let name = if cfg!(windows) {
            "fe-daemon.exe"
        } else {
            "fe-daemon"
        };
        let daemon = fe_bin().parent().unwrap().join(name);
        assert!(daemon.exists(), "fe-daemon missing at {}", daemon.display());
    });
}

struct Sandbox {
    base: PathBuf,
    home: PathBuf,
    work: PathBuf,
}

impl Sandbox {
    fn new(tag: &str) -> Sandbox {
        ensure_daemon_binary();
        let base = std::env::temp_dir().join(format!(
            "ferrite-it-{}-{}-{}",
            std::process::id(),
            tag,
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_millis()
        ));
        let home = base.join("home");
        let work = base.join("work");
        std::fs::create_dir_all(&home).unwrap();
        std::fs::create_dir_all(&work).unwrap();
        Sandbox { base, home, work }
    }

    fn write_script(&self, name: &str, body: &str) -> PathBuf {
        let path = self.work.join(name);
        std::fs::write(&path, body).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mut perms = std::fs::metadata(&path).unwrap().permissions();
            perms.set_mode(0o755);
            std::fs::set_permissions(&path, perms).unwrap();
        }
        path
    }

    fn fe(&self, args: &[&str]) -> Output {
        Command::new(fe_bin())
            .args(args)
            .current_dir(&self.work)
            .env("FERRITE_HOME", &self.home)
            .env("NO_COLOR", "1")
            .env_remove("PM2_HOME")
            .output()
            .expect("run fe")
    }

    fn fe_ok(&self, args: &[&str]) -> String {
        let output = self.fe(args);
        assert!(
            output.status.success(),
            "fe {:?} failed\nstdout: {}\nstderr: {}",
            args,
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8_lossy(&output.stdout).to_string()
    }

    fn fe_with_env(&self, args: &[&str], env: &[(&str, &str)]) -> Output {
        let mut command = Command::new(fe_bin());
        command
            .args(args)
            .current_dir(&self.work)
            .env("FERRITE_HOME", &self.home)
            .env("NO_COLOR", "1")
            .env_remove("PM2_HOME");
        for (key, value) in env {
            command.env(key, value);
        }
        command.output().expect("run fe with env")
    }

    fn fe_with_env_ok(&self, args: &[&str], env: &[(&str, &str)]) -> String {
        let output = self.fe_with_env(args, env);
        assert!(
            output.status.success(),
            "fe {:?} failed\nstdout: {}\nstderr: {}",
            args,
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8_lossy(&output.stdout).to_string()
    }

    fn jlist(&self) -> Vec<serde_json::Value> {
        let output = self.fe(&["jlist"]);
        if !output.status.success() {
            return Vec::new();
        }
        serde_json::from_slice(&output.stdout).unwrap_or_default()
    }

    fn wait_for(
        &self,
        what: &str,
        mut predicate: impl FnMut(&[serde_json::Value]) -> bool,
    ) -> Vec<serde_json::Value> {
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            let records = self.jlist();
            if predicate(&records) {
                return records;
            }
            if Instant::now() >= deadline {
                panic!(
                    "timed out waiting for {what}; last state: {}",
                    serde_json::to_string_pretty(&records).unwrap_or_default()
                );
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = self.fe(&["kill"]);
        let _ = std::fs::remove_dir_all(&self.base);
    }
}

/// Tests that need the Unix Node wrapper, or a POSIX-only fake binary, skip
/// on Windows; COMPATIBILITY.md lists what Windows does not support.
fn skip_on_windows(test: &str) -> bool {
    if cfg!(windows) {
        eprintln!("skip {test}: not available on Windows");
        return true;
    }
    false
}

fn status_of(records: &[serde_json::Value], index: usize) -> String {
    records
        .get(index)
        .and_then(|r| r.get("status"))
        .and_then(|s| s.as_str())
        .unwrap_or("missing")
        .to_string()
}

fn node_available() -> bool {
    Command::new("node")
        .arg("--version")
        .output()
        .map(|output| output.status.success())
        .unwrap_or(false)
}

fn start_cluster(sandbox: &Sandbox, script: &str) {
    sandbox.fe_ok(&[
        "start",
        script,
        "--name",
        "api",
        "--exec-mode",
        "cluster",
        "-i",
        "2",
        "--wait-ready",
        "--listen-timeout",
        "5000",
    ]);
}

#[test]
fn start_crash_restart_stop_delete() {
    let sandbox = Sandbox::new("lifecycle");
    sandbox.write_script("app.sh", "#!/bin/bash\nwhile true; do sleep 1; done\n");
    sandbox.fe_ok(&["start", "app.sh"]);

    let records = sandbox.wait_for("app to be online", |r| {
        !r.is_empty() && status_of(r, 0) == "online"
    });
    let pid = records[0]["pid"].as_u64().expect("pid") as i32;
    assert_eq!(records[0]["name"], "app");
    assert_eq!(records[0]["id"], 0);

    // Kill it hard: the daemon must notice and restart it.
    #[cfg(unix)]
    unsafe {
        libc::kill(pid, libc::SIGKILL);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let mut command = Command::new("taskkill");
        command.args(["/F", "/T", "/PID", &pid.to_string()]);
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
        let status = command.status().expect("taskkill");
        assert!(status.success(), "taskkill {pid} failed");
    }

    let records = sandbox.wait_for("automatic restart", |r| {
        !r.is_empty()
            && r[0]["restart_count"].as_u64().unwrap_or(0) >= 1
            && status_of(r, 0) == "online"
            && r[0]["pid"].as_u64().unwrap_or(0) as i32 != pid
    });
    assert_eq!(records[0]["id"], 0, "id must stay stable across restarts");

    sandbox.fe_ok(&["stop", "0"]);
    sandbox.wait_for("stopped state", |r| {
        !r.is_empty() && status_of(r, 0) == "stopped"
    });

    sandbox.fe_ok(&["delete", "all"]);
    let records = sandbox.wait_for("empty list", |r| r.is_empty());
    assert!(records.is_empty());
}

#[test]
fn pre_start_tasks_run_every_command_before_each_start_and_restart() {
    let sandbox = Sandbox::new("pre-start");
    sandbox.write_script(
        "build.sh",
        "#!/bin/sh\nprintf 'built\\n' >> pre-start.txt\n",
    );
    sandbox.write_script("app.sh", "#!/bin/bash\nwhile true; do sleep 1; done\n");
    std::fs::write(
        sandbox.work.join("ecosystem.config.json"),
        r#"{ "apps": [{ "name": "built", "script": "app.sh", "pre_start_tasks": [
            { "name": "build", "commands": ["sh build.sh", "sh build.sh"] }
        ] }] }"#,
    )
    .unwrap();

    sandbox.fe_ok(&["start", "ecosystem.config.json"]);
    let records = sandbox.wait_for("app to be online", |r| {
        !r.is_empty() && status_of(r, 0) == "online"
    });
    assert_eq!(records[0]["pre_start_tasks"][0]["name"], "build");
    assert_eq!(
        records[0]["pre_start_tasks"][0]["commands"][1],
        "sh build.sh"
    );
    let first = std::fs::read_to_string(sandbox.work.join("pre-start.txt")).unwrap_or_default();
    assert_eq!(first.lines().count(), 2, "{first}");
    let err_log = records[0]["err_log_path"].as_str().unwrap_or_default();
    let log = std::fs::read_to_string(err_log).unwrap_or_default();
    assert!(log.contains("pre-start task build: sh build.sh"), "{log}");

    sandbox.fe_ok(&["restart", "built"]);
    sandbox.wait_for("restart to finish", |r| {
        !r.is_empty()
            && r[0]["restart_count"].as_u64().unwrap_or(0) >= 1
            && status_of(r, 0) == "online"
    });
    let second = std::fs::read_to_string(sandbox.work.join("pre-start.txt")).unwrap_or_default();
    assert_eq!(second.lines().count(), 4, "{second}");
}

#[test]
fn a_named_pre_start_task_shows_in_the_status() {
    let sandbox = Sandbox::new("pre-start-status");
    sandbox.write_script("app.sh", "#!/bin/bash\nwhile true; do sleep 1; done\n");
    std::fs::write(
        sandbox.work.join("ecosystem.config.json"),
        r#"{ "apps": [{ "name": "slow", "script": "app.sh", "pre_start_tasks": [
            { "name": "build", "commands": ["sleep 5"] }
        ] }] }"#,
    )
    .unwrap();

    sandbox.fe_ok(&["start", "ecosystem.config.json"]);
    let records = sandbox.wait_for("the task in the status", |r| {
        !r.is_empty() && r[0]["current_task"] == "build"
    });
    assert_eq!(status_of(&records, 0), "launching");
    sandbox.wait_for("app to be online", |r| {
        !r.is_empty() && status_of(r, 0) == "online"
    });
    let records = sandbox.jlist();
    assert_eq!(records[0]["current_task"], serde_json::Value::Null);
}

#[test]
fn post_start_tasks_run_after_the_app_starts() {
    let sandbox = Sandbox::new("post-start");
    sandbox.write_script(
        "app.sh",
        "#!/bin/bash\necho started >> order.txt\nwhile true; do sleep 1; done\n",
    );
    std::fs::write(
        sandbox.work.join("ecosystem.config.json"),
        r#"{ "apps": [{ "name": "after", "script": "app.sh", "post_tasks": [
            { "name": "notify", "commands": ["echo post >> order.txt"] }
        ] }] }"#,
    )
    .unwrap();

    sandbox.fe_ok(&["start", "ecosystem.config.json"]);
    sandbox.wait_for("the post task to finish", |_| {
        std::fs::read_to_string(sandbox.work.join("order.txt"))
            .map(|text| text.lines().count() >= 2)
            .unwrap_or(false)
    });
    let order = std::fs::read_to_string(sandbox.work.join("order.txt")).unwrap_or_default();
    // `cmd` echoes the space before `>>`, so trim line ends.
    let lines: Vec<&str> = order.lines().map(str::trim_end).collect();
    if cfg!(windows) {
        // Git bash takes a moment to start, so the post task can win the race
        // with the app's first line; both lines must still be present once.
        let mut sorted = lines.clone();
        sorted.sort();
        assert_eq!(sorted, vec!["post", "started"], "{order}");
    } else {
        assert_eq!(lines, vec!["started", "post"], "{order}");
    }
    let records = sandbox.jlist();
    assert_eq!(status_of(&records, 0), "online");
    let err_log = records[0]["err_log_path"].as_str().unwrap_or_default();
    let log = std::fs::read_to_string(err_log).unwrap_or_default();
    assert!(log.contains("post-start task notify:"), "{log}");
}

#[test]
fn a_slow_post_start_task_does_not_delay_a_stop() {
    let sandbox = Sandbox::new("post-start-slow");
    sandbox.write_script("app.sh", "#!/bin/bash\nwhile true; do sleep 1; done\n");
    std::fs::write(
        sandbox.work.join("ecosystem.config.json"),
        r#"{ "apps": [{ "name": "slowpost", "script": "app.sh", "post_tasks": [
            { "name": "slow", "commands": ["sleep 60"] }
        ] }] }"#,
    )
    .unwrap();

    sandbox.fe_ok(&["start", "ecosystem.config.json"]);
    sandbox.wait_for("app to be online", |r| {
        !r.is_empty() && status_of(r, 0) == "online"
    });

    let started = Instant::now();
    sandbox.fe_ok(&["stop", "slowpost"]);
    assert!(
        started.elapsed() < Duration::from_secs(10),
        "stop waited for the post task: {:?}",
        started.elapsed()
    );
    sandbox.wait_for("app to be stopped", |r| {
        !r.is_empty() && status_of(r, 0) == "stopped"
    });
}

#[test]
fn a_failed_post_start_task_keeps_the_app_running() {
    let sandbox = Sandbox::new("post-start-fail");
    sandbox.write_script("app.sh", "#!/bin/bash\nwhile true; do sleep 1; done\n");
    std::fs::write(
        sandbox.work.join("ecosystem.config.json"),
        r#"{ "apps": [{ "name": "kept", "script": "app.sh", "post_tasks": [
            { "name": "notify", "commands": ["exit 3"] }
        ] }] }"#,
    )
    .unwrap();

    sandbox.fe_ok(&["start", "ecosystem.config.json"]);
    let records = sandbox.wait_for("the failed post task in the log", |r| {
        if r.is_empty() {
            return false;
        }
        let err_log = r[0]["err_log_path"].as_str().unwrap_or_default();
        std::fs::read_to_string(err_log)
            .map(|log| log.contains("post-start task exited with code 3"))
            .unwrap_or(false)
    });
    assert_eq!(status_of(&records, 0), "online");
}

#[test]
fn a_failed_pre_start_task_keeps_the_app_errored() {
    let sandbox = Sandbox::new("pre-start-fail");
    sandbox.write_script(
        "app.sh",
        "#!/bin/bash\nprintf 'ran\\n' > app-ran.txt\nwhile true; do sleep 1; done\n",
    );

    sandbox.fe_ok(&[
        "start",
        "app.sh",
        "--name",
        "broken",
        "--pre-start-task",
        "exit 7",
    ]);
    let records = sandbox.wait_for("errored state", |r| {
        !r.is_empty() && status_of(r, 0) == "errored"
    });
    assert!(
        !sandbox.work.join("app-ran.txt").exists(),
        "the app ran after a failed pre-start"
    );
    let err_log = records[0]["err_log_path"].as_str().unwrap_or_default();
    let log = std::fs::read_to_string(err_log).unwrap_or_default();
    assert!(log.contains("pre-start task exited with code 7"), "{log}");
}

#[test]
fn reload_env_refreshes_environment_on_reload_and_restart() {
    let sandbox = Sandbox::new("reload-env");
    sandbox.write_script(
        "env.sh",
        "#!/bin/bash\necho \"RELOAD_ENV=$RELOAD_ENV\"\nsleep 30\n",
    );
    sandbox.fe_with_env_ok(
        &["start", "env.sh", "--name", "envapp"],
        &[("RELOAD_ENV", "before")],
    );
    sandbox.wait_for("env app online", |records| {
        !records.is_empty() && status_of(records, 0) == "online"
    });

    let log = sandbox.home.join("logs").join("envapp-out.log");
    let wait_for_env = |value: &str| {
        let expected = format!("RELOAD_ENV={value}");
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            let contents = std::fs::read_to_string(&log).unwrap_or_default();
            if contents.contains(&expected) {
                return contents;
            }
            assert!(
                Instant::now() < deadline,
                "timed out waiting for {expected}; log:\n{contents}"
            );
            std::thread::sleep(Duration::from_millis(100));
        }
    };
    wait_for_env("before");

    sandbox.fe_with_env_ok(
        &["reload", "envapp", "--reload-env"],
        &[("RELOAD_ENV", "after-reload")],
    );
    wait_for_env("after-reload");

    sandbox.fe_with_env_ok(
        &["restart", "envapp", "--reload-env"],
        &[("RELOAD_ENV", "after-restart")],
    );
    wait_for_env("after-restart");
}

#[test]
fn crash_loop_ends_errored() {
    let sandbox = Sandbox::new("crashloop");
    sandbox.write_script("crash.sh", "#!/bin/bash\nexit 3\n");
    sandbox.fe_ok(&[
        "start",
        "crash.sh",
        "--max-restarts",
        "2",
        "--min-uptime",
        "5s",
        "--restart-delay",
        "10",
    ]);
    let records = sandbox.wait_for("errored state", |r| {
        !r.is_empty() && status_of(r, 0) == "errored"
    });
    assert!(records[0]["unstable_restarts"].as_u64().unwrap_or(0) >= 3);
}

#[test]
fn describe_shows_the_next_restart_time() {
    let sandbox = Sandbox::new("next-restart");
    sandbox.write_script("crash.sh", "#!/bin/bash\nexit 3\n");
    sandbox.fe_ok(&[
        "start",
        "crash.sh",
        "--max-restarts",
        "100",
        "--min-uptime",
        "5s",
    ]);

    // The default delay is one second, so a pending restart is easy to catch.
    let deadline = Instant::now() + Duration::from_secs(20);
    let mut output = String::new();
    while Instant::now() < deadline {
        output = sandbox.fe_ok(&["describe", "crash"]);
        if output.contains("next restart") {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    assert!(output.contains("next restart"), "{output}");
    assert!(output.contains("in "), "{output}");
}

#[test]
fn save_and_resurrect_across_daemon_restart() {
    let sandbox = Sandbox::new("resurrect");
    sandbox.write_script("worker.sh", "#!/bin/bash\nwhile true; do sleep 1; done\n");
    sandbox.fe_ok(&["start", "worker.sh", "-n", "worker"]);
    sandbox.wait_for("worker online", |r| {
        !r.is_empty() && status_of(r, 0) == "online"
    });

    sandbox.fe_ok(&["save"]);
    sandbox.fe_ok(&["kill"]);
    // The daemon is gone; `resurrect` must start a new one and restore the app.
    sandbox.fe_ok(&["resurrect"]);
    let records = sandbox.wait_for("resurrected app", |r| {
        !r.is_empty() && r[0]["name"] == "worker" && status_of(r, 0) == "online"
    });
    assert_eq!(records[0]["name"], "worker");
}

#[test]
fn save_stores_full_paths_so_resurrect_works_from_another_folder() {
    let sandbox = Sandbox::new("resurrect-away");
    let script = sandbox.write_script("worker.sh", "#!/bin/bash\nwhile true; do sleep 1; done\n");
    sandbox.fe_ok(&["start", "worker.sh", "-n", "worker"]);
    sandbox.wait_for("worker online", |r| {
        !r.is_empty() && status_of(r, 0) == "online"
    });

    sandbox.fe_ok(&["save"]);
    // The dump keeps the folder and the full script path.
    let dump: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(sandbox.home.join("dump.ferrite")).unwrap())
            .unwrap();
    let app = &dump["apps"][0]["opts"];
    let stored_script = app["script"].as_str().unwrap();
    let stored_cwd = app["cwd"].as_str().unwrap();
    assert_eq!(
        std::fs::canonicalize(stored_script).unwrap(),
        std::fs::canonicalize(&script).unwrap()
    );
    assert_eq!(
        std::fs::canonicalize(stored_cwd).unwrap(),
        std::fs::canonicalize(&sandbox.work).unwrap()
    );

    sandbox.fe_ok(&["kill"]);
    // Start the next daemon in another folder, like the logon task does.
    let output = Command::new(fe_bin())
        .args(["resurrect"])
        .current_dir(std::env::temp_dir())
        .env("FERRITE_HOME", &sandbox.home)
        .env("NO_COLOR", "1")
        .env_remove("PM2_HOME")
        .output()
        .expect("run fe");
    assert!(
        output.status.success(),
        "resurrect from another folder failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    sandbox.wait_for("resurrected app from another folder", |r| {
        !r.is_empty() && r[0]["name"] == "worker" && status_of(r, 0) == "online"
    });
}

#[test]
fn cluster_scale_trigger_and_save() {
    if !node_available() || skip_on_windows("cluster mode") {
        eprintln!("skipping cluster test: node is not installed");
        return;
    }
    let sandbox = Sandbox::new("cluster");
    sandbox.write_script(
        "server.js",
        "const http = require('http');\n\
         http.createServer((req, res) => res.end('ok')).listen(0, () => {\n\
           if (process.send) process.send({ type: 'ready' });\n\
         });\n\
         process.on('message', (msg) => {\n\
           if (msg && msg.type === 'trigger') {\n\
             process.send({ type: 'trigger:reply', replyId: msg.replyId, data: { ok: true } });\n\
           }\n\
         });\n",
    );
    start_cluster(&sandbox, "server.js");
    sandbox.wait_for("cluster app online", |records| {
        !records.is_empty() && status_of(records, 0) == "online" && records[0]["instances"] == 2
    });

    let reply = sandbox.fe_ok(&["trigger", "api", "ping"]);
    assert!(reply.contains("\"ok\":true"), "trigger reply: {reply}");

    let send = sandbox.fe(&["send", "api", "hello"]);
    assert!(
        !send.status.success(),
        "cluster send should fail explicitly"
    );
    assert!(
        String::from_utf8_lossy(&send.stderr).contains("cluster"),
        "unexpected error: {}",
        String::from_utf8_lossy(&send.stderr)
    );

    let scaled = sandbox.fe_ok(&["scale", "api", "3"]);
    assert!(scaled.contains("scaled `api` to 3 instances"), "{scaled}");
    sandbox.wait_for("scaled instance count", |records| {
        !records.is_empty() && records[0]["instances"] == 3
    });

    // The scaled count must survive save/resurrect too.
    sandbox.fe_ok(&["save"]);
    sandbox.fe_ok(&["kill"]);
    sandbox.fe_ok(&["resurrect"]);
    sandbox.wait_for("resurrected instance count", |records| {
        !records.is_empty() && status_of(records, 0) == "online" && records[0]["instances"] == 3
    });
}

#[test]
fn attach_broadcasts_input_to_cluster_workers() {
    if !node_available() || skip_on_windows("cluster attach") {
        eprintln!("skipping cluster attach test: node is not installed");
        return;
    }
    let sandbox = Sandbox::new("attach-cluster");
    sandbox.write_script(
        "server.js",
        "const http = require('http');\n\
         process.on('message', (msg) => {\n\
           if (typeof msg === 'string') console.log('GOT ' + msg + ' pid=' + process.pid);\n\
         });\n\
         http.createServer((req, res) => res.end('ok')).listen(0, () => {\n\
           if (process.send) process.send({ type: 'ready' });\n\
         });\n",
    );
    start_cluster(&sandbox, "server.js");
    sandbox.wait_for("cluster workers online", |records| {
        !records.is_empty() && status_of(records, 0) == "online" && records[0]["instances"] == 2
    });

    let mut attach = Command::new(fe_bin())
        .args(["attach", "api"])
        .current_dir(&sandbox.work)
        .env("FERRITE_HOME", &sandbox.home)
        .env("NO_COLOR", "1")
        .env_remove("PM2_HOME")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("spawn fe attach");
    {
        let stdin = attach.stdin.as_mut().expect("attach stdin");
        writeln!(stdin, "attach-broadcast").expect("write attach stdin");
        stdin.flush().expect("flush attach stdin");
    }

    let log = sandbox.home.join("logs").join("api-out.log");
    let deadline = Instant::now() + Duration::from_secs(15);
    let mut delivered = 0;
    let mut contents = String::new();
    while Instant::now() < deadline {
        contents = std::fs::read_to_string(&log).unwrap_or_default();
        delivered = contents
            .lines()
            .filter(|line| line.contains("GOT attach-broadcast"))
            .count();
        if delivered >= 2 {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    let _ = attach.kill();
    let _ = attach.wait();

    assert!(
        delivered >= 2,
        "attach input reached {delivered} cluster workers; log:\n{contents}"
    );
}

#[test]
fn graceful_reload_uses_shutdown_message_protocol() {
    if !node_available() || skip_on_windows("graceful reload") {
        eprintln!("skipping graceful reload test: node is not installed");
        return;
    }
    let sandbox = Sandbox::new("graceful-reload");
    sandbox.write_script(
        "server.js",
        "const fs = require('fs');\n\
         const http = require('http');\n\
         process.on('message', (msg) => {\n\
           if (msg && msg.type === 'shutdown') {\n\
             fs.appendFileSync('graceful-shutdown.log', process.pid + '\\n');\n\
             process.exit(0);\n\
           }\n\
         });\n\
         http.createServer((req, res) => res.end('ok')).listen(0, () => {\n\
           if (process.send) process.send({ type: 'ready' });\n\
         });\n",
    );
    sandbox.fe_ok(&[
        "start",
        "server.js",
        "--name",
        "graceful",
        "--exec-mode",
        "cluster",
        "-i",
        "2",
        "--wait-ready",
        "--listen-timeout",
        "2000",
    ]);
    sandbox.wait_for("cluster app online", |records| {
        !records.is_empty() && status_of(records, 0) == "online" && records[0]["instances"] == 2
    });

    sandbox.fe_ok(&["gracefulReload", "graceful"]);

    let marker = sandbox.work.join("graceful-shutdown.log");
    let deadline = Instant::now() + Duration::from_secs(20);
    let mut stopped = 0;
    while Instant::now() < deadline {
        stopped = std::fs::read_to_string(&marker)
            .unwrap_or_default()
            .lines()
            .count();
        if stopped >= 2 {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    assert_eq!(
        stopped, 2,
        "gracefulReload stopped {stopped} workers with the shutdown message"
    );
    sandbox.wait_for("graceful app online", |records| {
        !records.is_empty() && status_of(records, 0) == "online" && records[0]["instances"] == 2
    });
}

#[test]
fn graceful_reload_uses_shutdown_message_protocol_in_fork_mode() {
    if !node_available() || skip_on_windows("graceful reload in fork mode") {
        eprintln!("skipping graceful reload test: node is not installed");
        return;
    }
    let sandbox = Sandbox::new("graceful-reload-fork");
    sandbox.write_script(
        "server.js",
        "const fs = require('fs');\n\
         const http = require('http');\n\
         process.on('message', (msg) => {\n\
           if (msg && msg.type === 'shutdown') {\n\
             fs.appendFileSync('graceful-shutdown.log', process.pid + '\\n');\n\
             process.exit(0);\n\
           }\n\
         });\n\
         http.createServer((req, res) => res.end('ok')).listen(0, () => {\n\
           if (process.send) process.send({ type: 'ready' });\n\
         });\n",
    );
    sandbox.fe_ok(&[
        "start",
        "server.js",
        "--name",
        "graceful-fork",
        "--wait-ready",
        "--listen-timeout",
        "2000",
    ]);
    sandbox.wait_for("fork app online", |records| {
        !records.is_empty() && status_of(records, 0) == "online"
    });

    sandbox.fe_ok(&["gracefulReload", "graceful-fork"]);

    let marker = sandbox.work.join("graceful-shutdown.log");
    let deadline = Instant::now() + Duration::from_secs(20);
    let mut stopped = 0;
    while Instant::now() < deadline {
        stopped = std::fs::read_to_string(&marker)
            .unwrap_or_default()
            .lines()
            .count();
        if stopped >= 1 {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    assert_eq!(
        stopped, 1,
        "gracefulReload stopped {stopped} fork apps with the shutdown message"
    );
    sandbox.wait_for("graceful fork app online", |records| {
        !records.is_empty() && status_of(records, 0) == "online"
    });
}

#[test]
fn imports_a_pm2_home_with_logs() {
    let sandbox = Sandbox::new("pm2-import");
    // A directly executed `.sh` needs a POSIX kernel; Windows uses node.
    let (script_name, script_body, interpreter) = if cfg!(windows) {
        ("saved.js", "setInterval(() => {}, 1000);\n", "node")
    } else {
        (
            "saved.sh",
            "#!/bin/bash\nwhile true; do sleep 1; done\n",
            "none",
        )
    };
    let script = sandbox.write_script(script_name, script_body);
    let pm2_home = sandbox.work.join("pm2");
    let logs = pm2_home.join("logs");
    std::fs::create_dir_all(&logs).unwrap();
    std::fs::write(logs.join("saved-out.log"), "historical out\n").unwrap();
    std::fs::write(logs.join("saved-error.log"), "historical err\n").unwrap();
    std::fs::write(logs.join("unrelated-out.log"), "nope\n").unwrap();
    let dump = serde_json::json!([{
        "name": "saved",
        "pm_exec_path": script.to_string_lossy(),
        "pm_cwd": sandbox.work.to_string_lossy(),
        "exec_interpreter": interpreter,
        "exec_mode": "fork",
        "instances": 1,
        "env": {"FROM_PM2": "yes", "pm_id": 0, "PM2_HOME": "/tmp/pm2"},
        "out_file": "/tmp/pm2/saved-out.log"
    }]);
    std::fs::write(
        pm2_home.join("dump.pm2"),
        serde_json::to_vec(&dump).unwrap(),
    )
    .unwrap();
    let pm2_arg = pm2_home.to_str().unwrap();

    let output = sandbox.fe_ok(&["import", pm2_arg]);
    assert!(output.contains("imported 1 process"), "{output}");

    let records = sandbox.wait_for("imported app online", |records| {
        !records.is_empty() && records[0]["name"] == "saved" && status_of(records, 0) == "online"
    });
    assert_eq!(records[0]["env"]["FROM_PM2"], "yes");
    // PM2's own home is filtered; Ferrite injects its own.
    assert_eq!(
        records[0]["env"]["PM2_HOME"],
        sandbox.home.to_string_lossy().as_ref()
    );
    let out_path = records[0]["out_log_path"].as_str().unwrap().to_string();
    let err_path = records[0]["err_log_path"].as_str().unwrap().to_string();
    let out = std::fs::read_to_string(&out_path).unwrap();
    assert!(out.contains("historical out"), "{out}");
    assert!(!out.contains("nope"), "unrelated logs must not be copied");
    assert!(
        std::fs::read_to_string(&err_path)
            .unwrap()
            .contains("historical err")
    );

    // A second import skips the managed process and does not duplicate history.
    let output = sandbox.fe_ok(&["import", pm2_arg]);
    assert!(output.contains("imported 0 process"), "{output}");
    assert_eq!(sandbox.jlist().len(), 1);
    let out = std::fs::read_to_string(&out_path).unwrap();
    assert_eq!(out.matches("historical out").count(), 1, "{out}");
}

#[test]
fn pm2_import_dry_run_reports_without_starting() {
    let sandbox = Sandbox::new("pm2-dry-run");
    let script = sandbox.write_script("dry.sh", "#!/bin/bash\nwhile true; do sleep 1; done\n");
    let pm2_home = sandbox.work.join("pm2");
    let logs = pm2_home.join("logs");
    std::fs::create_dir_all(&logs).unwrap();
    std::fs::write(logs.join("dry-out.log"), "historical dry out\n").unwrap();
    let dump = serde_json::json!([
        {
            "name": "pm2-logrotate",
            "pm_id": 0,
            "pm_exec_path": "/usr/local/lib/node_modules/pm2-logrotate/app.js",
            "exec_interpreter": "node",
            "exec_mode": "fork_mode",
            "version": "3.0.0",
            "pmx_module": true,
            "env": {}
        },
        {
            "name": "dry",
            "pm_id": 1,
            "pm_exec_path": script.to_string_lossy(),
            "pm_cwd": sandbox.work.to_string_lossy(),
            "exec_interpreter": "none",
            "exec_mode": "fork_mode",
            "instances": 1,
            "env": {"FROM_PM2": "yes"},
            "pm_out_log_path": logs.join("dry-out.log").to_string_lossy(),
            "pm_err_log_path": logs.join("dry-error.log").to_string_lossy()
        }
    ]);
    std::fs::write(
        pm2_home.join("dump.pm2"),
        serde_json::to_vec(&dump).unwrap(),
    )
    .unwrap();
    let pm2_arg = pm2_home.to_str().unwrap();

    let output = sandbox.fe(&["import", "--dry-run", pm2_arg]);
    assert!(
        output.status.success(),
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stdout.contains("dry run"), "{stdout}");
    assert!(stdout.contains("dry - fork, 1 instance(s)"), "{stdout}");
    assert!(stdout.contains("would import"), "{stdout}");
    assert!(stdout.contains("dry-out.log"), "{stdout}");
    assert!(
        stdout.contains("1 process(es) would be imported"),
        "{stdout}"
    );
    assert!(
        stdout.contains("pm2-logrotate - PM2 module, would skip"),
        "{stdout}"
    );
    assert!(stderr.contains("pm2-logrotate"), "{stderr}");
    assert!(stderr.contains("fe install ferrite-logrotate"), "{stderr}");

    assert!(
        !sandbox.home.join("logs").join("dry-out.log").exists(),
        "dry run must not copy PM2 logs"
    );
    assert!(
        sandbox.jlist().is_empty(),
        "dry run must not start imported processes"
    );
}

#[test]
fn pm2_import_maps_cluster_logs_per_instance() {
    if skip_on_windows("PM2 cluster log import") {
        return;
    }
    let sandbox = Sandbox::new("pm2-cluster");
    let script = sandbox.write_script("cluster.sh", "#!/bin/bash\nwhile true; do sleep 1; done\n");
    let pm2_home = sandbox.work.join("pm2");
    let logs = sandbox.work.join("pm2-logs");
    std::fs::create_dir_all(&logs).unwrap();
    std::fs::create_dir_all(&pm2_home).unwrap();
    std::fs::write(logs.join("cluster-out-0.log"), "history zero\n").unwrap();
    std::fs::write(logs.join("cluster-out-1.log"), "history one\n").unwrap();
    std::fs::write(logs.join("cluster-error-0.log"), "error zero\n").unwrap();
    std::fs::write(logs.join("cluster-error-1.log"), "error one\n").unwrap();

    let entry = |instance: usize| {
        serde_json::json!({
            "name": "cluster",
            "pm_id": instance,
            "pm_exec_path": script.to_string_lossy(),
            "pm_cwd": sandbox.work.to_string_lossy(),
            "exec_interpreter": "none",
            "exec_mode": "cluster_mode",
            "env": {
                "pm_id": instance,
                "NODE_APP_INSTANCE": instance
            },
            "pm_out_log_path": logs.join(format!("cluster-out-{instance}.log")).to_string_lossy(),
            "pm_err_log_path": logs.join(format!("cluster-error-{instance}.log")).to_string_lossy()
        })
    };
    let dump = serde_json::json!([entry(0), entry(1)]);
    std::fs::write(
        pm2_home.join("dump.pm2"),
        serde_json::to_vec(&dump).unwrap(),
    )
    .unwrap();

    let output = sandbox.fe_ok(&["import", pm2_home.to_str().unwrap()]);
    assert!(output.contains("imported 1 process"), "{output}");

    let log_dir = sandbox.home.join("logs");
    let out0 = std::fs::read_to_string(log_dir.join("cluster-0-out.log")).unwrap();
    let out1 = std::fs::read_to_string(log_dir.join("cluster-1-out.log")).unwrap();
    assert!(out0.contains("history zero"), "{out0}");
    assert!(!out0.contains("history one"), "{out0}");
    assert!(out1.contains("history one"), "{out1}");
    assert!(!out1.contains("history zero"), "{out1}");
    assert!(
        std::fs::read_to_string(log_dir.join("cluster-0-error.log"))
            .unwrap()
            .contains("error zero")
    );
    assert!(
        std::fs::read_to_string(log_dir.join("cluster-1-error.log"))
            .unwrap()
            .contains("error one")
    );
    assert!(
        !log_dir.join("cluster-out.log").exists(),
        "direct cluster apps must not merge instance logs"
    );

    let records = sandbox.wait_for("cluster app online", |records| {
        records.len() == 1 && status_of(records, 0) == "online"
    });
    assert_eq!(records[0]["instances"], 2);
}

#[test]
fn modules_are_configured_from_the_cli() {
    let sandbox = Sandbox::new("module-cli");
    sandbox.write_script("app.sh", "#!/bin/bash\nwhile true; do sleep 1; done\n");
    sandbox.write_script("watch.sh", "#!/bin/bash\nwhile true; do sleep 1; done\n");
    sandbox.fe_ok(&["start", "./app.sh", "--name", "api"]);
    sandbox.wait_for("app online", |records| {
        records
            .iter()
            .any(|record| record["name"] == "api" && record["status"] == "online")
    });

    sandbox.fe_ok(&[
        "module",
        "api",
        "add",
        "watchdog",
        "./watch.sh",
        "--env",
        "CHECK_URL=http://127.0.0.1:1",
        "--arg",
        "--once",
    ]);
    let records = sandbox.wait_for("module online", |records| {
        records
            .iter()
            .any(|record| record["name"] == "api-watchdog" && record["status"] == "online")
    });
    let module = records
        .iter()
        .find(|record| record["name"] == "api")
        .and_then(|record| record["modules"].as_array())
        .and_then(|modules| modules.iter().find(|module| module["name"] == "watchdog"))
        .cloned()
        .expect("watchdog in the app record");
    assert_eq!(module["env"]["CHECK_URL"], "http://127.0.0.1:1");
    assert_eq!(module["args"][0], "--once");

    sandbox.fe_ok(&["module", "api", "disable", "watchdog"]);
    sandbox.wait_for("module stopped", |records| {
        records
            .iter()
            .all(|record| record["name"] != "api-watchdog")
    });

    sandbox.fe_ok(&["module", "api", "enable", "watchdog"]);
    sandbox.wait_for("module back online", |records| {
        records
            .iter()
            .any(|record| record["name"] == "api-watchdog" && record["status"] == "online")
    });

    sandbox.fe_ok(&["module", "api", "remove", "watchdog"]);
    sandbox.wait_for("module removed", |records| {
        records
            .iter()
            .all(|record| record["name"] != "api-watchdog")
    });
}

#[test]
fn ecosystem_file_starts_all_apps() {
    let sandbox = Sandbox::new("ecosystem");
    sandbox.write_script("one.sh", "#!/bin/bash\nwhile true; do sleep 1; done\n");
    sandbox.write_script("two.sh", "#!/bin/bash\nwhile true; do sleep 1; done\n");
    let config = r#"{
        "apps": [
            {"name": "one", "script": "./one.sh"},
            {"name": "two", "script": "./two.sh"}
        ]
    }"#;
    std::fs::write(sandbox.work.join("ecosystem.config.json"), config).unwrap();

    sandbox.fe_ok(&["start", "ecosystem.config.json"]);
    let records = sandbox.wait_for("both apps online", |r| {
        r.len() == 2 && r.iter().all(|app| app["status"] == "online")
    });
    assert_eq!(records.len(), 2);

    // --only starts a single app; both are already tracked, so stop one.
    sandbox.fe_ok(&["stop", "two"]);
    sandbox.wait_for("two stopped", |r| {
        r.iter()
            .any(|app| app["name"] == "two" && app["status"] == "stopped")
    });
}

#[test]
fn logs_are_written_and_flushed() {
    let sandbox = Sandbox::new("logs");
    sandbox.write_script(
        "chatty.sh",
        "#!/bin/bash\nfor i in $(seq 1 5); do echo \"line-$i\"; done\nsleep 30\n",
    );
    sandbox.fe_ok(&["start", "chatty.sh"]);
    sandbox.wait_for("app online", |r| !r.is_empty());

    let log = sandbox.home.join("logs").join("chatty-out.log");
    let deadline = Instant::now() + Duration::from_secs(20);
    let mut content = String::new();
    while Instant::now() < deadline {
        content = std::fs::read_to_string(&log).unwrap_or_default();
        if content.contains("line-5") {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    assert!(content.contains("line-1"), "log content: {content:?}");
    assert!(content.contains("line-5"), "log content: {content:?}");

    sandbox.fe_ok(&["flush", "0"]);
    let content = std::fs::read_to_string(&log).unwrap_or_default();
    assert!(content.is_empty(), "flush left: {content:?}");
}

#[test]
fn list_json_and_jlist_include_spec_fields() {
    let sandbox = Sandbox::new("json");
    sandbox.write_script("idle.sh", "#!/bin/bash\nsleep 30\n");
    sandbox.fe_ok(&["start", "idle.sh", "-n", "idle"]);
    let records = sandbox.wait_for("online", |r| !r.is_empty() && status_of(r, 0) == "online");
    let record = &records[0];
    for field in [
        "id",
        "name",
        "namespace",
        "pid",
        "status",
        "restart_count",
        "unstable_restarts",
        "created_at",
        "uptime",
        "cpu",
        "memory",
        "exec_mode",
        "script",
        "args",
        "cwd",
        "interpreter",
        "interpreter_args",
        "env",
        "out_log_path",
        "err_log_path",
        "pid_path",
        "version",
        "vcs",
        "watching",
    ] {
        assert!(
            record.get(field).is_some(),
            "jlist record missing `{field}`: {record}"
        );
    }
    let plain = sandbox.fe(&["list", "--json"]);
    assert!(plain.status.success());
    let parsed: serde_json::Value = serde_json::from_slice(&plain.stdout).unwrap();
    assert_eq!(parsed.as_array().unwrap().len(), 1);
}

#[test]
fn import_containers_dry_run_reads_the_engine() {
    if skip_on_windows("fake container engine") {
        return;
    }
    let sandbox = Sandbox::new("import-containers");
    let inspect = sandbox.work.join("inspect.json");
    std::fs::write(
        &inspect,
        serde_json::json!([{
            "Id": "abc123",
            "Name": "/legacy-web",
            "State": { "Running": true },
            "Config": {
                "Image": "nginx:1.27",
                "Cmd": ["nginx", "-g", "daemon off;"],
                "Env": ["TZ=UTC"],
                "Labels": {}
            },
            "HostConfig": { "PortBindings": {} },
            "Mounts": []
        }])
        .to_string(),
    )
    .unwrap();
    let log = sandbox.work.join("docker.log");
    sandbox.write_script(
        "docker",
        "#!/bin/sh\nprintf '%s\\n' \"$*\" >> \"$DOCKER_LOG\"\nif [ \"$1\" = ps ]; then printf 'abc123\\n'; exit 0; fi\nif [ \"$1\" = inspect ]; then cat \"$DOCKER_INSPECT\"; exit 0; fi\nexit 0\n",
    );
    let path = format!(
        "{}:{}",
        sandbox.work.display(),
        std::env::var("PATH").unwrap_or_default()
    );
    let output = sandbox.fe_with_env(
        &["import-containers", "--engine", "docker", "--dry-run"],
        &[
            ("PATH", &path),
            ("DOCKER_LOG", log.to_str().unwrap()),
            ("DOCKER_INSPECT", inspect.to_str().unwrap()),
        ],
    );
    assert!(
        output.status.success(),
        "import-containers failed\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("legacy-web"), "stdout: {stdout}");
    assert!(stdout.contains("would be imported"), "stdout: {stdout}");
    let calls = std::fs::read_to_string(&log).unwrap_or_default();
    assert!(calls.contains("ps -q --no-trunc"), "calls: {calls}");
    assert!(calls.contains("inspect abc123"), "calls: {calls}");
    assert!(!calls.contains("rm "), "dry run removed: {calls}");
}

#[test]
fn setup_no_input_writes_the_marker() {
    let sandbox = Sandbox::new("setup-marker");
    let empty = sandbox.work.join("empty-bin");
    std::fs::create_dir_all(&empty).unwrap();
    let home = sandbox.home.to_string_lossy().to_string();
    let path = empty.to_string_lossy().to_string();
    let env = [("HOME", home.as_str()), ("PATH", path.as_str())];

    let output = sandbox.fe_with_env_ok(&["setup", "--no-input"], &env);
    assert!(output.contains("Welcome to Ferrite"), "{output}");
    assert!(
        sandbox.home.join("setup.done").is_file(),
        "setup did not write its marker"
    );

    let output = sandbox.fe_with_env_ok(&["setup"], &env);
    assert!(output.contains("setup is already done"), "{output}");
}

#[test]
fn unknown_script_is_rejected() {
    let sandbox = Sandbox::new("missing");
    let output = sandbox.fe(&["start", "does-not-exist.js"]);
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("not found") || stderr.contains("was not found"),
        "unexpected error: {stderr}"
    );
}

#[test]
fn config_store_round_trip() {
    let sandbox = Sandbox::new("config");
    sandbox.fe_ok(&["set", "ferrite:sample_interval", "500"]);
    let value = sandbox.fe_ok(&["get", "ferrite:sample_interval"]);
    assert_eq!(value.trim(), "500");
    sandbox.fe_ok(&["unset", "ferrite:sample_interval"]);
    assert!(
        !sandbox
            .fe(&["get", "ferrite:sample_interval"])
            .status
            .success()
    );
}

struct TakeoverFixture {
    log: PathBuf,
    pm2_home: PathBuf,
    pm2_autostart: Option<PathBuf>,
}

/// Fake `pm2` and `sudo` that log every call. With `with_autostart`, returns
/// `None` on init systems where the test cannot create a user-level PM2
/// autostart file (no root).
fn takeover_fixture(sandbox: &Sandbox, with_autostart: bool) -> Option<TakeoverFixture> {
    sandbox.write_script(
        "pm2",
        "#!/bin/sh\nprintf 'pm2 %s\\n' \"$*\" >> \"$PM2_LOG\"\nif [ \"$1\" = jlist ]; then printf '%s\\n' '[{\"name\":\"saved\"}]'; fi\nif [ \"$1\" = unstartup ]; then exit \"${UNSTARTUP_EXIT:-0}\"; fi\nexit 0\n",
    );
    sandbox.write_script(
        "sudo",
        "#!/bin/sh\nprintf 'sudo %s\\n' \"$*\" >> \"$PM2_LOG\"\nexit \"${SUDO_EXIT:-0}\"\n",
    );

    let pm2_autostart = if with_autostart {
        let path = match ferrite_startup::detect() {
            ferrite_startup::InitSystem::Launchd => {
                sandbox.home.join("Library/LaunchAgents/pm2.fe-test.plist")
            }
            ferrite_startup::InitSystem::Systemd => sandbox
                .home
                .join(".config/systemd/user/pm2-fe-test.service"),
            other => {
                eprintln!("skip takeover test: no user-level PM2 autostart path for {other}");
                return None;
            }
        };
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, "").unwrap();
        Some(path)
    } else {
        None
    };

    let app = sandbox.write_script(
        "takeover-app.sh",
        "#!/bin/bash\nwhile true; do sleep 1; done\n",
    );
    // Not under `work`: `work/pm2` is the fake binary, not a directory.
    let pm2_home = sandbox.base.join("pm2home");
    std::fs::create_dir_all(&pm2_home).unwrap();
    let dump = serde_json::json!([{
        "name": "saved",
        "pm_exec_path": app.to_string_lossy(),
        "pm_cwd": sandbox.work.to_string_lossy(),
        "exec_mode": "fork",
        "instances": 1,
        "env": {}
    }]);
    std::fs::write(
        pm2_home.join("dump.pm2"),
        serde_json::to_vec(&dump).unwrap(),
    )
    .unwrap();

    Some(TakeoverFixture {
        log: sandbox.work.join("pm2.log"),
        pm2_home,
        pm2_autostart,
    })
}

#[test]
fn takeover_installs_ferrite_autostart_before_pm2_unstartup() {
    let sandbox = Sandbox::new("takeover-order");
    let Some(fixture) = takeover_fixture(&sandbox, true) else {
        return;
    };
    let path = format!(
        "{}:{}",
        sandbox.work.display(),
        std::env::var("PATH").unwrap_or_default()
    );
    let pm2_home = fixture.pm2_home.to_string_lossy().to_string();
    let home = sandbox.home.to_string_lossy().to_string();
    let log = fixture.log.to_string_lossy().to_string();
    let env: Vec<(&str, &str)> = vec![
        ("PATH", path.as_str()),
        ("PM2_HOME", pm2_home.as_str()),
        ("PM2_LOG", log.as_str()),
        ("SUDO_EXIT", "0"),
        ("USER", "fe-test"),
        ("HOME", home.as_str()),
    ];

    let output = sandbox.fe_with_env_ok(&["takeover"], &env);
    assert!(output.contains("Ferrite autostart installed"), "{output}");
    assert!(output.contains("PM2 removed from autostart"), "{output}");

    let log = std::fs::read_to_string(&fixture.log).unwrap();
    let install = log
        .find("install -m 644")
        .unwrap_or_else(|| panic!("no unit install in calls:\n{log}"));
    let unstartup = log
        .find("pm2 unstartup")
        .unwrap_or_else(|| panic!("no pm2 unstartup in calls:\n{log}"));
    assert!(
        install < unstartup,
        "Ferrite unit must be installed before `pm2 unstartup`:\n{log}"
    );
    assert!(
        log.find("pm2 kill").unwrap_or(usize::MAX) < install,
        "PM2 must stop before the Ferrite unit is installed:\n{log}"
    );
}

#[test]
fn takeover_failed_autostart_install_keeps_pm2_entry() {
    let sandbox = Sandbox::new("takeover-failed");
    let Some(fixture) = takeover_fixture(&sandbox, true) else {
        return;
    };
    let path = format!(
        "{}:{}",
        sandbox.work.display(),
        std::env::var("PATH").unwrap_or_default()
    );
    let pm2_home = fixture.pm2_home.to_string_lossy().to_string();
    let home = sandbox.home.to_string_lossy().to_string();
    let log = fixture.log.to_string_lossy().to_string();
    let env: Vec<(&str, &str)> = vec![
        ("PATH", path.as_str()),
        ("PM2_HOME", pm2_home.as_str()),
        ("PM2_LOG", log.as_str()),
        ("SUDO_EXIT", "1"),
        ("USER", "fe-test"),
        ("HOME", home.as_str()),
    ];

    let output = sandbox.fe_with_env(&["takeover"], &env);
    assert!(
        output.status.success(),
        "a failed autostart install must not fail the takeover\nstderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("could not install Ferrite autostart"),
        "{stderr}"
    );
    assert!(stderr.contains("PM2 autostart was kept"), "{stderr}");

    let log = std::fs::read_to_string(&fixture.log).unwrap();
    assert!(
        !log.contains("pm2 unstartup"),
        "PM2 entry must be kept when the Ferrite install fails:\n{log}"
    );
    let pm2_autostart = fixture.pm2_autostart.as_ref().expect("autostart path");
    assert!(
        pm2_autostart.exists(),
        "PM2 autostart file was removed: {}",
        pm2_autostart.display()
    );
}

#[test]
fn takeover_without_pm2_autostart_skips_unstartup() {
    if skip_on_windows("fake pm2 shim") {
        return;
    }
    let sandbox = Sandbox::new("takeover-no-boot");
    let Some(fixture) = takeover_fixture(&sandbox, false) else {
        return;
    };
    let path = format!(
        "{}:{}",
        sandbox.work.display(),
        std::env::var("PATH").unwrap_or_default()
    );
    let pm2_home = fixture.pm2_home.to_string_lossy().to_string();
    let home = sandbox.home.to_string_lossy().to_string();
    let log = fixture.log.to_string_lossy().to_string();
    let env: Vec<(&str, &str)> = vec![
        ("PATH", path.as_str()),
        ("PM2_HOME", pm2_home.as_str()),
        ("PM2_LOG", log.as_str()),
        ("SUDO_EXIT", "0"),
        ("USER", "fe-test"),
        ("HOME", home.as_str()),
    ];

    let output = sandbox.fe_with_env_ok(&["takeover"], &env);
    assert!(output.contains("PM2 had no autostart entry"), "{output}");

    let log = std::fs::read_to_string(&fixture.log).unwrap();
    assert!(log.contains("pm2 kill"), "PM2 should still stop:\n{log}");
    assert!(
        !log.contains("pm2 unstartup"),
        "nothing was installed, so PM2's entry must not be removed:\n{log}"
    );
    assert!(
        !log.contains("install -m 644"),
        "no Ferrite unit should be installed without a PM2 boot entry:\n{log}"
    );
}

#[test]
fn upgrade_check_and_dry_run_name_the_source() {
    let sandbox = Sandbox::new("upgrade");

    let output = sandbox.fe_ok(&["upgrade", "--check"]);
    assert!(
        output.contains(&format!("fe {}", env!("CARGO_PKG_VERSION"))),
        "{output}"
    );
    assert!(
        output.contains("https://github.com/HorizonCode/ferrite/releases/latest"),
        "{output}"
    );
    let output = sandbox.fe_ok(&["upgrade", "--check", "--ref", "main"]);
    assert!(
        output.contains("https://github.com/HorizonCode/ferrite/tree/main"),
        "{output}"
    );

    if cfg!(windows) {
        // Windows installs from install.ps1, so `fe upgrade` points there.
        let output = sandbox.fe(&["upgrade", "--dry-run"]);
        assert!(!output.status.success());
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(stderr.contains("install.ps1"), "{stderr}");
        return;
    }
    let output = sandbox.fe_ok(&[
        "upgrade",
        "--dry-run",
        "--prefix",
        "/tmp/ferrite-upgrade-test",
    ]);
    assert!(
        output.contains("raw.githubusercontent.com/HorizonCode/ferrite/refs/heads/main/install.sh"),
        "{output}"
    );
    assert!(
        output.contains("--prefix /tmp/ferrite-upgrade-test"),
        "{output}"
    );
    let output = sandbox.fe_ok(&[
        "upgrade",
        "--dry-run",
        "--ref",
        "0.4.0",
        "--prefix",
        "/tmp/ferrite-upgrade-test",
    ]);
    assert!(output.contains("--tag 0.4.0"), "{output}");

    // A tag that is not newer than the running build does nothing.
    let output = sandbox.fe_ok(&[
        "upgrade",
        "--dry-run",
        "--ref",
        env!("CARGO_PKG_VERSION"),
        "--prefix",
        "/tmp/ferrite-upgrade-test",
    ]);
    assert!(output.contains("already at tag"), "{output}");
    assert!(!output.contains("would download"), "{output}");
    let output = sandbox.fe_ok(&[
        "upgrade",
        "--dry-run",
        "--ref",
        "0.0.1",
        "--prefix",
        "/tmp/ferrite-upgrade-test",
    ]);
    assert!(output.contains("newer than tag 0.0.1"), "{output}");
    assert!(!output.contains("would download"), "{output}");

    // main is the development branch: warn on stderr, but keep going.
    let output = sandbox.fe(&[
        "upgrade",
        "--dry-run",
        "--ref",
        "main",
        "--prefix",
        "/tmp/ferrite-upgrade-test",
    ]);
    assert!(output.status.success(), "fe upgrade --ref main failed");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stdout.contains("sh install.sh --main --yes"), "{stdout}");
    assert!(stderr.contains("development branch"), "{stderr}");
}

#[test]
fn startup_prints_the_unit_only_when_asked() {
    let sandbox = Sandbox::new("startup-print");
    let output = sandbox.fe_ok(&["startup", "systemd", "--print"]);
    assert!(output.contains("[Unit]"), "{output}");
    assert!(output.contains("ExecStart="), "{output}");
    assert!(
        output.contains("# detected init system: systemd"),
        "{output}"
    );
    assert!(output.contains("systemctl enable"), "{output}");
}

#[test]
fn web_rotate_gives_a_new_token() {
    let sandbox = Sandbox::new("web-rotate");
    let path = sandbox.home.join("web.token");
    let first = sandbox.fe_ok(&["web:rotate"]);
    let token1 = std::fs::read_to_string(&path).unwrap().trim().to_string();
    assert_eq!(token1.len(), 64, "{first}");
    assert!(first.contains(&token1), "{first}");

    let second = sandbox.fe_ok(&["web:rotate"]);
    let token2 = std::fs::read_to_string(&path).unwrap().trim().to_string();
    assert_ne!(token1, token2, "the token must change");
    assert!(second.contains(&token2), "{second}");
    assert!(!second.contains(&token1), "{second}");
}
