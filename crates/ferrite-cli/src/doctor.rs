//! `fe doctor` — check the local Ferrite setup.
//!
//! The platform checks live in `ferrite_proto::doctor` so the dashboard can
//! report the same facts; this module prints them and adds the checks that
//! need a live daemon.

use anyhow::{bail, Result};
use ferrite_api::client::daemon_alive;
use ferrite_api::Client;
use ferrite_proto::doctor::{self, Check, Level};
use ferrite_proto::paths::Paths;
use ferrite_proto::rpc::{Command, Reply};
use ferrite_proto::VERSION;

use crate::render;
use crate::Global;

/// Print one aligned line and report whether it failed.
fn print(check: &Check, color: bool) -> bool {
    let text = format!("{:<12} {}", check.name, check.text);
    match check.level {
        Level::Ok => render::done(text, color),
        Level::Warn => render::warn(text, color),
        Level::Fail => render::fail(text, color),
    }
    check.level == Level::Fail
}

fn line(level: Level, name: &str, detail: impl Into<String>, color: bool) -> bool {
    print(&Check::new(level, name, detail), color)
}

pub async fn run(global: &Global) -> Result<()> {
    let color = global.color();
    let paths = Paths::new();
    let mut failed = 0usize;

    render::note(format!("Ferrite {VERSION} doctor"), color);

    let checks = doctor::run(&paths).await;
    // Home and logs come first; the daemon and its token sit in the middle;
    // the rest follows, as before.
    for check in checks
        .iter()
        .filter(|check| check.name == "home" || check.name == "logs")
    {
        failed += print(check, color) as usize;
    }

    let running = daemon_check(&paths, global).await;
    if running {
        if let Some(check) = doctor::token_check(&paths) {
            failed += print(&check, color) as usize;
        }
    }

    for check in checks
        .iter()
        .filter(|check| check.name != "home" && check.name != "logs")
    {
        failed += print(check, color) as usize;
    }

    if failed > 0 {
        bail!(
            "{failed} check{} failed",
            if failed == 1 { "" } else { "s" }
        );
    }
    Ok(())
}

/// Report the daemon; returns true when one answered.
async fn daemon_check(paths: &Paths, global: &Global) -> bool {
    let color = global.color();
    if !daemon_alive(paths).await {
        line(
            Level::Warn,
            "daemon",
            "not running; the next `fe` command starts it",
            color,
        );
        return false;
    }
    let mut client = match Client::connect_existing().await {
        Ok(client) => client,
        Err(error) => {
            let text = error.to_string();
            if text.contains("does not match") {
                line(Level::Fail, "daemon", text.clone(), color);
            } else {
                line(
                    Level::Warn,
                    "daemon",
                    format!("not answering: {text}"),
                    color,
                );
            }
            return false;
        }
    };
    match client.request(Command::Info).await {
        Ok((Reply::Json { value }, _)) => {
            line(
                Level::Ok,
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
                color,
            );
            true
        }
        Ok((other, _)) => {
            line(
                Level::Warn,
                "daemon",
                format!("unexpected reply {other:?}"),
                color,
            );
            true
        }
        Err(error) => {
            line(
                Level::Warn,
                "daemon",
                format!("not answering: {error}"),
                color,
            );
            false
        }
    }
}
