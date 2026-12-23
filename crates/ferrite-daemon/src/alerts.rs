//! Alert delivery: run a shell command and/or post a Discord embed when an app
//! restarts, fails or misses a health check.

use std::collections::HashMap;
use std::process::Stdio;
use std::time::{Duration, Instant};

use ferrite_card::{EmbedField, EmbedImage, EmbedStyle, color_for, is_web_url, meta_line, picture};
use ferrite_proto::config::GlobalConfig;
use ferrite_proto::events::Event;
use ferrite_proto::paths::Paths;
use serde_json::{Value, json};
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

/// Discord rejects a field value over 1024 characters.
const MAX_FIELD: usize = 1024;

/// A field with a short value sits next to another one; a long value gets its
/// own line.
const INLINE_MAX: usize = 60;

/// The file name of the card in the request, as the embed refers to it.
const ATTACHMENT: &str = "attachment://alert.png";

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
pub fn embed(alert: &Alert, style: &EmbedStyle) -> Value {
    let time = jiff::Timestamp::now().to_string();
    let host = host_label();
    let host = host.as_deref();
    let fill = |text: &str| render(text, alert, host, &time);
    let title = clip(fill(&style.title).trim(), 256);
    let description = clip(fill(&style.description).trim(), MAX_TEXT);
    let footer = clip(fill(&style.footer).trim(), 2048);
    let author = clip(fill(&style.author).trim(), 256);
    let thumbnail = fill(&style.thumbnail).trim().to_string();
    let author_icon = fill(&style.author_icon).trim().to_string();
    let author_url = fill(&style.author_url).trim().to_string();
    let footer_icon = fill(&style.footer_icon).trim().to_string();
    let link = fill(&style.url).trim().to_string();

    let mut fields = Vec::new();
    for field in &style.fields {
        let (label, value) = match field {
            EmbedField::App => ("App".to_string(), alert.name.clone()),
            EmbedField::Event => ("Event".to_string(), alert.event.clone()),
            EmbedField::Code => match alert.code {
                Some(code) => ("Exit code".to_string(), code.to_string()),
                None => continue,
            },
            EmbedField::Host => match host {
                Some(host) => ("Host".to_string(), host.to_string()),
                None => continue,
            },
            EmbedField::Custom { label, value } => (
                clip(fill(label).trim(), 256),
                clip(fill(value).trim(), MAX_FIELD),
            ),
        };
        let value = value.trim().to_string();
        if value.is_empty() {
            continue;
        }
        // A long value gets its own line, as Discord would wrap it anyway.
        let inline = value.chars().count() <= INLINE_MAX;
        fields.push(json!({ "name": label, "value": value, "inline": inline }));
    }

    let mut embed = json!({
        "color": color_for(&alert.event, style),
        "fields": fields,
    });
    if style.timestamp {
        embed["timestamp"] = json!(time);
    }
    if !title.is_empty() {
        embed["title"] = json!(title);
    }
    if is_web_url(&link) {
        embed["url"] = json!(link);
    }
    if !description.is_empty() {
        embed["description"] = json!(description);
    }
    if !footer.is_empty() {
        let mut block = json!({ "text": footer });
        if is_web_url(&footer_icon) {
            block["icon_url"] = json!(footer_icon);
        }
        embed["footer"] = block;
    }
    if is_web_url(&thumbnail) {
        embed["thumbnail"] = json!({ "url": thumbnail });
    }
    match &style.image {
        EmbedImage::None => {}
        EmbedImage::Card => embed["image"] = json!({ "url": ATTACHMENT }),
        EmbedImage::Url(url) => embed["image"] = json!({ "url": url }),
    }
    if !author.is_empty() {
        let mut block = json!({ "name": author });
        if is_web_url(&author_url) {
            block["url"] = json!(author_url);
        }
        if is_web_url(&author_icon) {
            block["icon_url"] = json!(author_icon);
        }
        embed["author"] = block;
    }
    json!({ "embeds": [embed] })
}

/// The card picture of this alert, when the design asks for one.
pub fn card_png(alert: &Alert, style: &EmbedStyle) -> Option<Vec<u8>> {
    let time = jiff::Timestamp::now().to_string();
    let host = host_label();
    picture(
        style,
        &alert.event,
        &alert.name,
        &alert.message,
        &meta_line(host.as_deref(), &time),
    )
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
    if name.is_empty() { None } else { Some(name) }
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
    if value.is_empty() { None } else { Some(value) }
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

/// Post the embed to a Discord webhook, with the card picture when the design
/// asks for one.
async fn send_discord(webhook: &str, alert: &Alert, style: &EmbedStyle) {
    let body = embed(alert, style).to_string();
    let card = card_png(alert, style);
    if let Err(error) = post_webhook(webhook, body, card).await {
        // The URL is a secret: name the app and event, not the webhook.
        eprintln!(
            "ferrite: discord alert for {} ({}) failed: {error}",
            alert.name, alert.event
        );
    }
}

/// Send one JSON body to a webhook URL, and the picture with it when there is
/// one. Ferrite has no TLS client, so `curl` makes the request, as `fe update`
/// does for downloads.
async fn post_webhook(url: &str, body: String, picture: Option<Vec<u8>>) -> Result<(), String> {
    if !(url.starts_with("https://") || url.starts_with("http://")) {
        return Err("the Discord webhook must start with https://".to_string());
    }
    // A picture goes as a form upload; without one the body is plain JSON.
    let mut args: Vec<String> = vec![
        "--fail".to_string(),
        "--silent".to_string(),
        "--show-error".to_string(),
        "--max-time".to_string(),
        "10".to_string(),
    ];
    let mut upload = None;
    let mut stdin_body = Some(body);
    match picture {
        Some(png) => {
            let path = temp_png_path();
            write_private(&path, &png)
                .map_err(|error| format!("cannot write the card picture: {error}"))?;
            let body = stdin_body.take().unwrap_or_default();
            // `--form-string` sends the JSON as typed: a `;` or a `,` in an app
            // name must not become part of the form.
            args.push("--form-string".to_string());
            args.push(format!("payload_json={body}"));
            args.push("--form".to_string());
            // The name must match the `attachment://` link in the embed.
            args.push(format!(
                "files[0]=@{};filename=alert.png;type=image/png",
                path.display()
            ));
            upload = Some(path);
        }
        None => {
            args.extend([
                "--header".to_string(),
                "Content-Type: application/json".to_string(),
                "--data-binary".to_string(),
                "@-".to_string(),
            ]);
        }
    }
    args.push(url.to_string());
    let result = run_curl(&args, stdin_body.as_deref()).await;
    if let Some(path) = upload {
        let _ = std::fs::remove_file(path);
    }
    result
}

/// Write the picture where other users cannot read it. The card holds app
/// names, so the file stays private until the request ends.
fn write_private(path: &std::path::Path, png: &[u8]) -> std::io::Result<()> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(path)?;
    std::io::Write::write_all(&mut file, png)
}

/// A private file for the card, removed after the request.
fn temp_png_path() -> std::path::PathBuf {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNT: AtomicU64 = AtomicU64::new(0);
    let stamp = jiff::Timestamp::now().as_nanosecond();
    let count = COUNT.fetch_add(1, Ordering::Relaxed);
    std::env::temp_dir().join(format!(
        "ferrite-alert-{}-{stamp}-{count}.png",
        std::process::id()
    ))
}

/// Run `curl` with these arguments, writing `body` to its stdin when there is
/// one.
async fn run_curl(args: &[String], body: Option<&str>) -> Result<(), String> {
    let mut child = tokio::process::Command::new("curl")
        .args(args)
        .stdin(if body.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .map_err(|error| format!("`curl` is needed to send it: {error}"))?;
    if let (Some(text), Some(mut stdin)) = (body, child.stdin.take()) {
        // Closing stdin tells curl the body is complete.
        if let Err(error) = stdin.write_all(text.as_bytes()).await {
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
        assert!(
            fields
                .iter()
                .any(|field| field["name"] == "App" && field["value"] == "api")
        );
        assert!(
            fields
                .iter()
                .any(|field| field["name"] == "Event" && field["value"] == "error")
        );
        assert!(
            fields
                .iter()
                .any(|field| field["name"] == "Exit code" && field["value"] == "1")
        );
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
            fields: vec![EmbedField::App],
            thumbnail: String::new(),
            image: EmbedImage::None,
            ..EmbedStyle::default()
        };
        let body = embed(&alert("error"), &style);
        let embed = &body["embeds"][0];
        assert_eq!(embed["title"], "api failed");
        assert_eq!(embed["fields"].as_array().unwrap().len(), 1);
        assert!(embed.get("description").is_none());
        assert!(embed.get("footer").is_none());
        assert!(embed.get("thumbnail").is_none());
        assert!(embed.get("image").is_none());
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
    fn the_header_and_the_links_come_from_the_settings() {
        let set = config(
            r#"{
                "alert:embed:author": "Ferrite on {host}",
                "alert:embed:author:icon": "https://example.test/i.png",
                "alert:embed:author:url": "https://example.test/apps/{app}",
                "alert:embed:url": "https://example.test/apps/{app}",
                "alert:embed:footer:icon": "https://example.test/f.png"
            }"#,
        );
        let style = EmbedStyle::from_config(&set);
        let body = embed(&alert("error"), &style);
        let embed = &body["embeds"][0];
        let author = embed["author"]["name"].as_str().unwrap();
        assert!(author.starts_with("Ferrite on "), "{author}");
        assert!(!author.contains('{'), "the placeholder is filled: {author}");
        assert_eq!(embed["author"]["icon_url"], "https://example.test/i.png");
        assert_eq!(
            embed["author"]["url"], "https://example.test/apps/api",
            "placeholders work in a link"
        );
        assert_eq!(embed["url"], "https://example.test/apps/api");
        assert_eq!(embed["footer"]["icon_url"], "https://example.test/f.png");
        assert_eq!(embed["footer"]["text"], "Ferrite");
    }

    #[test]
    fn a_field_of_your_own_takes_a_label_and_a_template() {
        let set =
            config(r#"{"alert:embed:fields": "app, event; Message={message}; Exit = {code}"}"#);
        let style = EmbedStyle::from_config(&set);
        let mut sample = alert("error");
        sample.message =
            "Gave up after 16 restarts, so the app stays down until you start it".into();
        let body = embed(&sample, &style);
        let listed = body["embeds"][0]["fields"].as_array().unwrap();
        assert_eq!(listed.len(), 4);
        assert_eq!(listed[2]["name"], "Message");
        assert_eq!(listed[2]["value"], sample.message);
        assert_eq!(listed[3]["value"], "1");
        // A short value sits inline, a long one gets its own line.
        assert_eq!(listed[3]["inline"], true);
        assert_eq!(listed[2]["inline"], false);
    }

    #[test]
    fn the_image_mode_is_off_card_or_a_url() {
        let style = EmbedStyle::default();
        let body = embed(&alert("error"), &style);
        assert_eq!(body["embeds"][0]["image"]["url"], ATTACHMENT);

        let set = config(r#"{"alert:embed:image": "https://example.test/a.png"}"#);
        let body = embed(&alert("error"), &EmbedStyle::from_config(&set));
        assert_eq!(
            body["embeds"][0]["image"]["url"],
            "https://example.test/a.png"
        );
    }

    #[test]
    fn the_time_and_the_card_style_come_from_the_settings() {
        let set = config(
            r##"{
                "alert:embed:timestamp": "false",
                "alert:embed:card:size": "800x300",
                "alert:embed:card:background": "#101014",
                "alert:embed:card:accent": "0x22cc88"
            }"##,
        );
        let style = EmbedStyle::from_config(&set);
        assert!(!style.timestamp);
        assert_eq!(style.card_size, (800, 300));
        assert_eq!(style.card_background, 0x10_10_14);
        assert_eq!(style.card_accent, Some(0x22_CC_88));
        assert!(
            embed(&alert("error"), &style)["embeds"][0]
                .get("timestamp")
                .is_none()
        );
    }

    #[test]
    fn the_card_is_a_png_and_only_for_the_card_mode() {
        let style = EmbedStyle::default();
        let png = card_png(&alert("restart"), &style).expect("png");
        assert_eq!(&png[1..4], b"PNG");
        assert!(
            card_png(
                &alert("restart"),
                &EmbedStyle {
                    image: EmbedImage::None,
                    ..EmbedStyle::default()
                }
            )
            .is_none()
        );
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
    fn a_card_file_name_matches_the_attachment_link() {
        let path = temp_png_path();
        let name = path.file_name().unwrap().to_string_lossy();
        assert!(name.starts_with("ferrite-alert-"), "{name}");
        assert!(name.ends_with(".png"), "{name}");
        assert_ne!(temp_png_path(), temp_png_path());
    }

    /// The card file holds app names, so only the daemon user may read it.
    #[cfg(unix)]
    #[test]
    fn the_card_file_is_private() {
        use std::os::unix::fs::PermissionsExt;
        let path = temp_png_path();
        write_private(&path, b"png").expect("write");
        let mode = std::fs::metadata(&path).expect("meta").permissions().mode();
        let _ = std::fs::remove_file(&path);
        assert_eq!(mode & 0o777, 0o600, "mode {mode:o}");
    }

    /// A card goes as a form upload, and the JSON must arrive as typed: a `;`
    /// or a `,` in an app name may not become part of the form.
    #[tokio::test]
    async fn a_card_goes_as_a_form_with_the_json_whole() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        // The test needs `curl`, as the real request does.
        if tokio::process::Command::new("curl")
            .arg("--version")
            .output()
            .await
            .is_err()
        {
            return;
        }
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let addr = listener.local_addr().expect("addr");
        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.expect("accept");
            let mut request = Vec::new();
            let mut chunk = [0u8; 4096];
            // Read while data keeps coming, then answer the way Discord does.
            while let Ok(Ok(read)) =
                tokio::time::timeout(Duration::from_millis(300), socket.read(&mut chunk)).await
            {
                if read == 0 {
                    break;
                }
                request.extend_from_slice(&chunk[..read]);
            }
            let _ = socket
                .write_all(b"HTTP/1.1 204 No Content\r\nContent-Length: 0\r\n\r\n")
                .await;
            request
        });
        let payload = r#"{"embeds":[{"title":"api; worker, one"}]}"#.to_string();
        post_webhook(
            &format!("http://{addr}/hook"),
            payload,
            Some(b"png".to_vec()),
        )
        .await
        .expect("post");
        let request = String::from_utf8_lossy(&server.await.expect("server")).to_string();
        assert!(request.contains("multipart/form-data"), "{request}");
        assert!(request.contains("name=\"payload_json\""), "{request}");
        assert!(request.contains("api; worker, one"), "{request}");
        assert!(request.contains("name=\"files[0]\""), "{request}");
        assert!(request.contains("filename=\"alert.png\""), "{request}");
        assert!(request.contains("image/png"), "{request}");
    }

    #[tokio::test]
    async fn a_webhook_without_a_scheme_is_refused() {
        let error = post_webhook("discord.com/api/webhooks/1/a", "{}".into(), None)
            .await
            .unwrap_err();
        assert!(error.contains("https://"), "{error}");
    }
}
