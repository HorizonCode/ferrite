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

/// What the embed shows when the `alert:embed:*` settings are not set.
const DEFAULT_TITLE: &str = "{app} · {event}";
const DEFAULT_DESCRIPTION: &str = "{message}";
const DEFAULT_FOOTER: &str = "Ferrite";
const DEFAULT_FIELDS: &str = "app,event,code,host";
const DEFAULT_ERROR_COLOR: u32 = 0xE5_48_4D;
const DEFAULT_RESTART_COLOR: u32 = 0xF5_A5_24;
const DEFAULT_OTHER_COLOR: u32 = 0x5B_8D_EF;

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

/// How the embed looks. Read from the `alert:embed:*` settings for each
/// alert, so a change in the dashboard applies at once.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EmbedStyle {
    /// Title template. `{app}`, `{event}`, `{code}`, `{message}`, `{host}`,
    /// `{id}` and `{time}` are replaced. An unknown name stays as typed.
    pub title: String,
    pub description: String,
    pub footer: String,
    /// Fields to show, in this order: `app`, `event`, `code`, `host`.
    pub fields: Vec<String>,
    /// Image shown at the top right; empty hides it.
    pub thumbnail: String,
    pub error_color: u32,
    pub restart_color: u32,
    pub other_color: u32,
}

impl Default for EmbedStyle {
    fn default() -> Self {
        EmbedStyle {
            title: DEFAULT_TITLE.to_string(),
            description: DEFAULT_DESCRIPTION.to_string(),
            footer: DEFAULT_FOOTER.to_string(),
            fields: DEFAULT_FIELDS.split(',').map(str::to_string).collect(),
            thumbnail: String::new(),
            error_color: DEFAULT_ERROR_COLOR,
            restart_color: DEFAULT_RESTART_COLOR,
            other_color: DEFAULT_OTHER_COLOR,
        }
    }
}

impl EmbedStyle {
    pub fn from_config(config: &GlobalConfig) -> Self {
        let defaults = EmbedStyle::default();
        EmbedStyle {
            title: template(config, "alert:embed:title", &defaults.title),
            description: template(config, "alert:embed:description", &defaults.description),
            footer: template(config, "alert:embed:footer", &defaults.footer),
            fields: field_list(config),
            thumbnail: template(config, "alert:embed:thumbnail", ""),
            error_color: color(config, "alert:embed:color:error", defaults.error_color),
            restart_color: color(config, "alert:embed:color:restart", defaults.restart_color),
            other_color: color(config, "alert:embed:color:other", defaults.other_color),
        }
    }
}

/// A template setting. An empty value hides that part of the embed, so only a
/// missing key takes the default.
fn template(config: &GlobalConfig, key: &str, default: &str) -> String {
    match config.lookup(key) {
        Some(value) => value.trim().to_string(),
        None => default.to_string(),
    }
}

/// The fields to show: known names only, in the order typed, without repeats.
fn field_list(config: &GlobalConfig) -> Vec<String> {
    let text = config
        .lookup("alert:embed:fields")
        .unwrap_or_else(|| DEFAULT_FIELDS.to_string());
    let mut out: Vec<String> = Vec::new();
    for item in text.split([',', ' ']) {
        let name = match item.trim().to_ascii_lowercase().as_str() {
            "exit" | "exit-code" | "exit_code" | "code" => "code".to_string(),
            "name" | "app" => "app".to_string(),
            other => other.to_string(),
        };
        if matches!(name.as_str(), "app" | "event" | "code" | "host") && !out.contains(&name) {
            out.push(name);
        }
    }
    out
}

fn color(config: &GlobalConfig, key: &str, fallback: u32) -> u32 {
    config
        .lookup(key)
        .map(|value| parse_color(&value, fallback))
        .unwrap_or(fallback)
}

/// `#e5484d`, `e5484d` and `0xe5484d` all work. Anything else keeps the
/// default, so one bad setting cannot break the alert.
fn parse_color(text: &str, fallback: u32) -> u32 {
    let hex = text
        .trim()
        .trim_start_matches('#')
        .trim_start_matches("0x")
        .trim_start_matches("0X");
    if hex.len() == 6 && hex.chars().all(|c| c.is_ascii_hexdigit()) {
        u32::from_str_radix(hex, 16).unwrap_or(fallback)
    } else {
        fallback
    }
}

/// The body of `POST` to a Discord webhook: one rich embed.
pub fn embed(alert: &Alert, style: &EmbedStyle) -> Value {
    let time = jiff::Timestamp::now().to_string();
    let host = host_label();
    let host = host.as_deref();
    let title = clip(render(&style.title, alert, host, &time).trim(), 256);
    let description = clip(
        render(&style.description, alert, host, &time).trim(),
        MAX_TEXT,
    );
    let footer = clip(render(&style.footer, alert, host, &time).trim(), 2048);
    let thumbnail = render(&style.thumbnail, alert, host, &time)
        .trim()
        .to_string();

    let mut fields = Vec::new();
    for name in &style.fields {
        let field = match name.as_str() {
            "app" => Some(("App", alert.name.clone())),
            "event" => Some(("Event", alert.event.clone())),
            "code" => alert.code.map(|code| ("Exit code", code.to_string())),
            "host" => host.map(|host| ("Host", host.to_string())),
            _ => None,
        };
        if let Some((label, value)) = field {
            fields.push(json!({ "name": label, "value": clip(value.trim(), 256), "inline": true }));
        }
    }

    let mut embed = json!({
        "color": color_for(&alert.event, style),
        "fields": fields,
        "timestamp": time,
    });
    if !title.is_empty() {
        embed["title"] = json!(title);
    }
    if !description.is_empty() {
        embed["description"] = json!(description);
    }
    if !footer.is_empty() {
        embed["footer"] = json!({ "text": footer });
    }
    if is_web_url(&thumbnail) {
        embed["thumbnail"] = json!({ "url": thumbnail });
    }
    json!({ "embeds": [embed] })
}

/// A thumbnail must be a URL. Discord rejects the whole message otherwise, so
/// a wrong value drops the image and keeps the alert.
fn is_web_url(text: &str) -> bool {
    let lower = text.trim().to_ascii_lowercase();
    lower.starts_with("https://") || lower.starts_with("http://")
}

/// Fill `{name}` with the alert value. An unknown name stays as typed. A known
/// name with no value becomes empty, so a title never keeps its braces.
fn render(template: &str, alert: &Alert, host: Option<&str>, time: &str) -> String {
    fn value(name: &str, alert: &Alert, host: Option<&str>, time: &str) -> Option<String> {
        match name {
            "app" | "name" => Some(alert.name.clone()),
            "event" => Some(alert.event.clone()),
            "code" => Some(alert.code.map(|code| code.to_string()).unwrap_or_default()),
            "message" => Some(alert.message.clone()),
            "host" => Some(host.unwrap_or_default().to_string()),
            "id" => Some(alert.id.to_string()),
            "time" | "timestamp" => Some(time.to_string()),
            _ => None,
        }
    }
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(start) = rest.find('{') {
        out.push_str(&rest[..start]);
        let tail = &rest[start..];
        match tail.find('}') {
            Some(end) => {
                match value(&tail[1..end], alert, host, time) {
                    Some(found) => out.push_str(&found),
                    None => out.push_str(&tail[..=end]),
                }
                rest = &tail[end + 1..];
            }
            None => {
                out.push_str(tail);
                rest = "";
            }
        }
    }
    out.push_str(rest);
    out
}

/// The error colour for a failure, the restart colour for a restart and the
/// other colour for anything else.
fn color_for(event: &str, style: &EmbedStyle) -> u32 {
    match event {
        "error" | "health-failed" => style.error_color,
        "restart" | "memory-restart" => style.restart_color,
        _ => style.other_color,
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
        let style = EmbedStyle::from_config(&config);
        match (command, webhook) {
            (Some(command), Some(webhook)) => {
                // Both channels run together: a slow command must not delay
                // the webhook.
                tokio::join!(
                    run_command(&command, &alert),
                    send_discord(&webhook, &alert, &style)
                );
            }
            (Some(command), None) => run_command(&command, &alert).await,
            (None, Some(webhook)) => send_discord(&webhook, &alert, &style).await,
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
async fn send_discord(webhook: &str, alert: &Alert, style: &EmbedStyle) {
    if let Err(error) = post_webhook(webhook, embed(alert, style).to_string()).await {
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
        let body = embed(&alert("error"), &EmbedStyle::default());
        let embed = &body["embeds"][0];
        assert_eq!(embed["title"], "api · error");
        assert_eq!(embed["color"], color_for("error", &EmbedStyle::default()));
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
        let body = embed(&long, &EmbedStyle::default());
        let text = body["embeds"][0]["description"].as_str().unwrap();
        assert_eq!(text.chars().count(), MAX_TEXT);
        assert!(text.ends_with('…'));
    }

    #[test]
    fn a_restart_has_its_own_colour() {
        let style = EmbedStyle::default();
        assert_ne!(color_for("error", &style), color_for("restart", &style));
        assert_eq!(
            color_for("restart", &style),
            color_for("memory-restart", &style)
        );
        assert_eq!(color_for("stop", &style), style.other_color);
    }

    #[test]
    fn the_style_comes_from_the_settings() {
        let set = config(
            r##"{
                "alert:embed:title": "🚨 {app} {event}",
                "alert:embed:footer": "",
                "alert:embed:fields": "app, code",
                "alert:embed:color:error": "#00ff00",
                "alert:embed:thumbnail": " https://example.test/a.png "
            }"##,
        );
        let style = EmbedStyle::from_config(&set);
        assert_eq!(style.title, "🚨 {app} {event}");
        assert_eq!(style.footer, "");
        assert_eq!(style.fields, vec!["app", "code"]);
        assert_eq!(style.error_color, 0x00_FF_00);
        assert_eq!(style.restart_color, DEFAULT_RESTART_COLOR);
        assert_eq!(style.thumbnail, "https://example.test/a.png");
    }

    #[test]
    fn placeholders_are_filled_and_unknown_ones_stay() {
        let mut sample = alert("error");
        sample.code = Some(7);
        assert_eq!(
            render(
                "🚨 {app} {event} {code} {nope}",
                &sample,
                Some("web-01"),
                "now"
            ),
            "🚨 api error 7 {nope}"
        );
        sample.code = None;
        assert_eq!(render("{code} {host}", &sample, None, "now"), " ");
        assert_eq!(render("a {day", &sample, None, "now"), "a {day");
    }

    #[test]
    fn a_custom_title_and_hidden_parts() {
        let style = EmbedStyle {
            title: "{app} failed".into(),
            description: String::new(),
            footer: String::new(),
            fields: vec!["app".into()],
            thumbnail: String::new(),
            ..EmbedStyle::default()
        };
        let body = embed(&alert("error"), &style);
        let embed = &body["embeds"][0];
        assert_eq!(embed["title"], "api failed");
        assert_eq!(embed["fields"].as_array().unwrap().len(), 1);
        assert!(embed.get("description").is_none());
        assert!(embed.get("footer").is_none());
        assert!(embed.get("thumbnail").is_none());
    }

    #[test]
    fn a_custom_colour_reaches_the_embed() {
        let style = EmbedStyle {
            error_color: 0x12_34_56,
            ..EmbedStyle::default()
        };
        let body = embed(&alert("error"), &style);
        assert_eq!(body["embeds"][0]["color"], 0x12_34_56);
    }

    #[test]
    fn a_thumbnail_needs_a_web_url() {
        let style = EmbedStyle {
            thumbnail: "example.test/logo.png".into(),
            ..EmbedStyle::default()
        };
        let body = embed(&alert("error"), &style);
        assert!(body["embeds"][0].get("thumbnail").is_none());

        let style = EmbedStyle {
            thumbnail: "https://example.test/logo.png".into(),
            ..EmbedStyle::default()
        };
        let body = embed(&alert("error"), &style);
        assert_eq!(
            body["embeds"][0]["thumbnail"]["url"],
            "https://example.test/logo.png"
        );
    }

    #[test]
    fn colour_text_takes_a_hash_and_falls_back() {
        assert_eq!(parse_color("#112233", 0), 0x11_22_33);
        assert_eq!(parse_color("112233", 0), 0x11_22_33);
        assert_eq!(parse_color("0x112233", 0), 0x11_22_33);
        assert_eq!(parse_color("nope", 5), 5);
        assert_eq!(parse_color("#12345", 5), 5);
    }

    #[tokio::test]
    async fn a_webhook_without_a_scheme_is_refused() {
        let error = post_webhook("discord.com/api/webhooks/1/a", "{}".into())
            .await
            .unwrap_err();
        assert!(error.contains("https://"), "{error}");
    }
}
