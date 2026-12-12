//! Alert delivery: run a shell command and/or post a Discord embed when an app
//! restarts, fails or misses a health check.

use std::collections::HashMap;
use std::process::Stdio;
use std::time::{Duration, Instant};

use ferrite_proto::config::GlobalConfig;
use ferrite_proto::events::Event;
use ferrite_proto::paths::Paths;
use serde_json::{json, Value};
use tokio::io::AsyncWriteExt;
use tokio::sync::broadcast;

/// Events that alert when `alert:events` is not set.
const DEFAULT_EVENTS: &str = "error,restart,memory-restart,health-failed";

const ALERT_TIMEOUT: Duration = Duration::from_secs(30);

/// At most one alert per app and event in this window. A crash loop would
/// otherwise send a request every restart.
const ALERT_GAP: Duration = Duration::from_secs(10);

/// How long the webhook request may take before it is dropped.
const WEBHOOK_TIMEOUT: Duration = Duration::from_secs(10);

/// Discord rejects an embed description over 4096 characters. Keep a margin and
/// leave room for any multibyte character.
const MAX_TEXT: usize = 3500;

/// Start the alert worker. It ends with the daemon.
pub fn spawn(events: broadcast::Receiver<Event>, paths: Paths) {
    tokio::spawn(run(events, paths));
}

/// One alert, ready for either channel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Alert {
    pub id: i64,
    pub name: String,
    pub event: String,
    pub code: Option<i32>,
    pub message: String,
}

/// The body of `POST` to a Discord webhook: one rich embed.
pub fn embed(alert: &Alert) -> Value {
    let mut fields = vec![
        json!({ "name": "App", "value": clip(&alert.name, 256), "inline": true }),
        json!({ "name": "Event", "value": clip(&alert.event, 256), "inline": true }),
    ];
    if let Some(code) = alert.code {
        fields.push(json!({ "name": "Exit code", "value": code.to_string(), "inline": true }));
    }
    if let Some(host) = host_label() {
        fields.push(json!({ "name": "Host", "value": clip(&host, 256), "inline": true }));
    }
    let mut embed = json!({
        "title": clip(&format!("{} · {}", alert.name, alert.event), 256),
        "color": color_for(&alert.event),
        "fields": fields,
        "footer": { "text": "Ferrite" },
        "timestamp": jiff::Timestamp::now().to_string(),
    });
    let message = alert.message.trim();
    if !message.is_empty() {
        embed["description"] = json!(clip(message, MAX_TEXT));
    }
    json!({ "embeds": [embed] })
}

/// Red for a failure, amber for a restart, blue for anything else.
fn color_for(event: &str) -> u32 {
    match event {
        "error" | "health-failed" => 0xE5_48_4D,
        "restart" | "memory-restart" => 0xF5_A5_24,
        _ => 0x5B_8D_EF,
    }
}

/// The machine name, so an alert says which host sent it.
#[cfg(unix)]
fn host_label() -> Option<String> {
    for key in ["FERRITE_HOST", "HOSTNAME"] {
        if let Some(value) = named_env(key) {
            return Some(value);
        }
    }
    let mut buffer = [0u8; 256];
    // SAFETY: the buffer and its length are valid for the call.
    let result = unsafe { libc::gethostname(buffer.as_mut_ptr().cast(), buffer.len()) };
    if result != 0 {
        return None;
    }
    let end = buffer
        .iter()
        .position(|byte| *byte == 0)
        .unwrap_or(buffer.len());
    let name = String::from_utf8_lossy(&buffer[..end]).trim().to_string();
    if name.is_empty() {
        None
    } else {
        Some(name)
    }
}

/// The machine name, so an alert says which host sent it.
#[cfg(windows)]
fn host_label() -> Option<String> {
    for key in ["FERRITE_HOST", "COMPUTERNAME"] {
        if let Some(value) = named_env(key) {
            return Some(value);
        }
    }
    None
}

fn named_env(key: &str) -> Option<String> {
    let value = std::env::var(key).ok()?;
    let value = value.trim().to_string();
    if value.is_empty() {
        None
    } else {
        Some(value)
    }
}

/// Cut `text` to `max` characters and mark the cut.
fn clip(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    let mut out: String = text.chars().take(max.saturating_sub(1)).collect();
    out.push('…');
    out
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
        // The settings are read per event so `fe set alert:discord …` works
        // without a daemon restart.
        let config = GlobalConfig::load(&paths.config_file());
        let command = setting(&config, "alert:command");
        let webhook = setting(&config, "alert:discord");
        if command.is_none() && webhook.is_none() {
            continue;
        }
        if !wanted(&config, &event) {
            continue;
        }
        if !throttle.allow(&name, &event, Instant::now()) {
            continue;
        }
        let alert = Alert {
            id,
            name,
            event,
            code,
            message: message.unwrap_or_default(),
        };
        match (command, webhook) {
            (Some(command), Some(webhook)) => {
                // Both channels run together: a slow command must not delay
                // the webhook.
                tokio::join!(
                    run_command(&command, &alert),
                    send_discord(&webhook, &alert)
                );
            }
            (Some(command), None) => run_command(&command, &alert).await,
            (None, Some(webhook)) => send_discord(&webhook, &alert).await,
            (None, None) => {}
        }
    }
}

/// A setting that is set and not empty.
fn setting(config: &GlobalConfig, key: &str) -> Option<String> {
    config
        .lookup(key)
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
}

/// Run `alert:command` with the alert in its environment.
async fn run_command(command: &str, alert: &Alert) {
    let code = alert.code.map(|code| code.to_string()).unwrap_or_default();
    let result = tokio::time::timeout(
        ALERT_TIMEOUT,
        shell(command)
            .env("FERRITE_EVENT", &alert.event)
            .env("FERRITE_ID", alert.id.to_string())
            .env("FERRITE_NAME", &alert.name)
            .env("FERRITE_CODE", &code)
            .env("FERRITE_MESSAGE", &alert.message)
            .status(),
    )
    .await;
    match result {
        Ok(Ok(status)) if status.success() => {}
        Ok(Ok(status)) => eprintln!(
            "ferrite: alert command `{command}` failed ({}): {} {}",
            status, alert.event, alert.name
        ),
        Ok(Err(error)) => eprintln!("ferrite: alert command `{command}`: {error}"),
        Err(_) => eprintln!(
            "ferrite: alert command `{command}` timed out after {}s",
            ALERT_TIMEOUT.as_secs()
        ),
    }
}

/// Post the embed to a Discord webhook.
async fn send_discord(webhook: &str, alert: &Alert) {
    if let Err(error) = post_webhook(webhook, embed(alert).to_string()).await {
        // The URL is a secret: name the app and event, not the webhook.
        eprintln!(
            "ferrite: discord alert for {} ({}) failed: {error}",
            alert.name, alert.event
        );
    }
}

/// Send one JSON body to a webhook URL. Ferrite has no TLS client, so `curl`
/// makes the request, as `fe update` does for downloads.
async fn post_webhook(url: &str, body: String) -> Result<(), String> {
    if !(url.starts_with("https://") || url.starts_with("http://")) {
        return Err("the Discord webhook must start with https://".to_string());
    }
    let mut child = tokio::process::Command::new("curl")
        .args([
            "--fail",
            "--silent",
            "--show-error",
            "--max-time",
            "10",
            "--header",
            "Content-Type: application/json",
            "--data-binary",
            "@-",
            url,
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .map_err(|error| format!("`curl` is needed to send it: {error}"))?;
    if let Some(mut stdin) = child.stdin.take() {
        // Closing stdin tells curl the body is complete.
        if let Err(error) = stdin.write_all(body.as_bytes()).await {
            return Err(format!("cannot write the request body: {error}"));
        }
        drop(stdin);
    }
    match tokio::time::timeout(WEBHOOK_TIMEOUT, child.wait_with_output()).await {
        Ok(Ok(output)) if output.status.success() => Ok(()),
        Ok(Ok(output)) => {
            let stderr = String::from_utf8_lossy(&output.stderr);
            let last = stderr.trim().lines().last().unwrap_or_default();
            let code = output
                .status
                .code()
                .map(|code| code.to_string())
                .unwrap_or_else(|| "a signal".to_string());
            if last.is_empty() {
                Err(format!("curl exited {code}"))
            } else {
                Err(format!("curl exited {code}: {last}"))
            }
        }
        Ok(Err(error)) => Err(format!("cannot run curl: {error}")),
        Err(_) => Err(format!(
            "the webhook did not answer in {}s",
            WEBHOOK_TIMEOUT.as_secs()
        )),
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
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::inherit())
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

    fn alert(event: &str) -> Alert {
        Alert {
            id: 3,
            name: "api".into(),
            event: event.into(),
            code: Some(1),
            message: String::new(),
        }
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

    #[test]
    fn a_names_discord_webhook_is_read_from_the_settings() {
        let set = config(r#"{"alert:discord": " https://discord.com/api/webhooks/1/a "}"#);
        assert_eq!(
            setting(&set, "alert:discord").as_deref(),
            Some("https://discord.com/api/webhooks/1/a")
        );
        assert_eq!(setting(&set, "alert:command"), None);
        assert_eq!(
            setting(&config(r#"{"alert:discord": "  "}"#), "alert:discord"),
            None
        );
    }

    #[test]
    fn the_embed_holds_the_app_event_and_code() {
        let body = embed(&alert("error"));
        let embed = &body["embeds"][0];
        assert_eq!(embed["title"], "api · error");
        assert_eq!(embed["color"], color_for("error"));
        let fields = embed["fields"].as_array().unwrap();
        assert!(fields
            .iter()
            .any(|field| field["name"] == "App" && field["value"] == "api"));
        assert!(fields
            .iter()
            .any(|field| field["name"] == "Event" && field["value"] == "error"));
        assert!(fields
            .iter()
            .any(|field| field["name"] == "Exit code" && field["value"] == "1"));
        // No message, no empty description.
        assert!(embed.get("description").is_none());
    }

    #[test]
    fn the_description_is_clipped() {
        let mut long = alert("health-failed");
        long.message = "x".repeat(MAX_TEXT + 50);
        let body = embed(&long);
        let text = body["embeds"][0]["description"].as_str().unwrap();
        assert_eq!(text.chars().count(), MAX_TEXT);
        assert!(text.ends_with('…'));
    }

    #[test]
    fn a_restart_has_its_own_colour() {
        assert_ne!(color_for("error"), color_for("restart"));
        assert_eq!(color_for("restart"), color_for("memory-restart"));
    }

    #[tokio::test]
    async fn a_webhook_without_a_scheme_is_refused() {
        let error = post_webhook("discord.com/api/webhooks/1/a", "{}".into())
            .await
            .unwrap_err();
        assert!(error.contains("https://"), "{error}");
    }
}
