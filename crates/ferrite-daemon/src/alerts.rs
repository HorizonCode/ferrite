//! Alert commands: run a shell command when an app restarts, fails or misses a
//! health check.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use ferrite_proto::config::GlobalConfig;
use ferrite_proto::events::Event;
use ferrite_proto::paths::Paths;
use tokio::sync::broadcast;

/// Events that run `alert:command` when `alert:events` is not set.
const DEFAULT_EVENTS: &str = "error,restart,memory-restart,health-failed";

const ALERT_TIMEOUT: Duration = Duration::from_secs(30);

/// At most one alert per app and event in this window. A crash loop would
/// otherwise send a request every restart.
const ALERT_GAP: Duration = Duration::from_secs(10);

/// Start the alert worker. It ends with the daemon.
pub fn spawn(events: broadcast::Receiver<Event>, paths: Paths) {
    tokio::spawn(run(events, paths));
}

/// Remembers when each app and event last alerted.
#[derive(Default)]
struct Throttle {
    last: HashMap<(String, String), Instant>,
}

impl Throttle {
    fn allow(&mut self, name: &str, event: &str, now: Instant) -> bool {
        let key = (name.to_string(), event.to_string());
        match self.last.get(&key) {
            Some(at) if now.duration_since(*at) < ALERT_GAP => false,
            _ => {
                self.last.insert(key, now);
                // Forget old entries so a long run cannot grow for ever.
                if self.last.len() > 1024 {
                    self.last
                        .retain(|_, at| now.duration_since(*at) < ALERT_GAP);
                }
                true
            }
        }
    }
}

async fn run(mut events: broadcast::Receiver<Event>, paths: Paths) {
    let mut throttle = Throttle::default();
    loop {
        let event = match events.recv().await {
            Ok(event) => event,
            Err(broadcast::error::RecvError::Lagged(_)) => continue,
            Err(broadcast::error::RecvError::Closed) => return,
        };
        let Event::Process {
            id,
            name,
            event,
            code,
            message,
            ..
        } = event
        else {
            continue;
        };
        // The command is read per event so `fe set alert:command …` works
        // without a daemon restart.
        let config = GlobalConfig::load(&paths.config_file());
        let Some(command) = config
            .lookup("alert:command")
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty())
        else {
            continue;
        };
        if !wanted(&config, &event) {
            continue;
        }
        if !throttle.allow(&name, &event, Instant::now()) {
            continue;
        }
        let code = code.map(|code| code.to_string()).unwrap_or_default();
        let message = message.unwrap_or_default();
        let result = tokio::time::timeout(
            ALERT_TIMEOUT,
            shell(&command)
                .env("FERRITE_EVENT", &event)
                .env("FERRITE_ID", id.to_string())
                .env("FERRITE_NAME", &name)
                .env("FERRITE_CODE", &code)
                .env("FERRITE_MESSAGE", &message)
                .status(),
        )
        .await;
        match result {
            Ok(Ok(status)) if status.success() => {}
            Ok(Ok(status)) => eprintln!(
                "ferrite: alert command `{command}` failed ({}): {event} {name}",
                status
            ),
            Ok(Err(error)) => eprintln!("ferrite: alert command `{command}`: {error}"),
            Err(_) => eprintln!(
                "ferrite: alert command `{command}` timed out after {}s",
                ALERT_TIMEOUT.as_secs()
            ),
        }
    }
}

/// A shell that works on every platform Ferrite runs on.
fn shell(command: &str) -> tokio::process::Command {
    #[cfg(windows)]
    let mut cmd = {
        let mut cmd = tokio::process::Command::new("cmd");
        cmd.args(["/d", "/s", "/c", command]);
        cmd
    };
    #[cfg(not(windows))]
    let mut cmd = {
        let mut cmd = tokio::process::Command::new("sh");
        cmd.args(["-c", command]);
        cmd
    };
    cmd.stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::inherit())
        .kill_on_drop(true);
    cmd
}

/// Does `alert:events` name this event?
fn wanted(config: &GlobalConfig, event: &str) -> bool {
    let list = config
        .lookup("alert:events")
        .unwrap_or_else(|| DEFAULT_EVENTS.to_string());
    list.split([',', ' '])
        .map(str::trim)
        .filter(|item| !item.is_empty())
        .any(|item| item.eq_ignore_ascii_case(event))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config(text: &str) -> GlobalConfig {
        serde_json::from_str(text).unwrap()
    }

    #[test]
    fn default_events_are_the_failure_ones() {
        let empty = config("{}");
        assert!(wanted(&empty, "error"));
        assert!(wanted(&empty, "restart"));
        assert!(wanted(&empty, "memory-restart"));
        assert!(wanted(&empty, "health-failed"));
        assert!(!wanted(&empty, "online"));
        assert!(!wanted(&empty, "stop"));
    }

    #[test]
    fn a_custom_list_replaces_the_default() {
        let custom = config(r#"{"alert:events": "error, Stop"}"#);
        assert!(wanted(&custom, "error"));
        assert!(wanted(&custom, "stop"));
        assert!(!wanted(&custom, "restart"));
    }

    #[test]
    fn a_crash_loop_alerts_once_per_window() {
        let mut throttle = Throttle::default();
        let start = Instant::now();
        assert!(throttle.allow("api", "restart", start));
        assert!(!throttle.allow("api", "restart", start + Duration::from_secs(1)));
        assert!(throttle.allow("api", "restart", start + ALERT_GAP));
        // A different app or event keeps its own window.
        assert!(throttle.allow("worker", "restart", start + Duration::from_secs(2)));
        assert!(throttle.allow("api", "error", start + Duration::from_secs(2)));
    }

    #[test]
    fn an_empty_list_turns_alerts_off() {
        let none = config(r#"{"alert:events": ""}"#);
        assert!(!wanted(&none, "error"));
    }
}
