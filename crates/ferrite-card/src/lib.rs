//! How an alert looks: the `alert:embed:*` settings and the PNG card that
//! `tiny-skia` draws for them. The daemon and the dashboard share this crate,
//! so the preview in the settings dialog is the picture Discord receives.

pub mod card;

use ferrite_proto::config::GlobalConfig;

/// What the embed shows when the settings are not set.
const DEFAULT_TITLE: &str = "{app} · {event}";
const DEFAULT_DESCRIPTION: &str = "{message}";
const DEFAULT_FOOTER: &str = "Ferrite";
const DEFAULT_FIELDS: &str = "app,event,code,host";
const DEFAULT_IMAGE: &str = "card";
const DEFAULT_ERROR_COLOR: u32 = 0xE5_48_4D;
const DEFAULT_RESTART_COLOR: u32 = 0xF5_A5_24;
const DEFAULT_OTHER_COLOR: u32 = 0x5B_8D_EF;

/// Where the picture in the embed comes from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EmbedImage {
    /// No picture.
    None,
    /// A PNG that the daemon draws for each alert and attaches to the message.
    Card,
    /// A picture the user hosts.
    Url(String),
}

/// One field of the embed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EmbedField {
    App,
    Event,
    Code,
    Host,
    /// A field the user wrote as `Label=value`.
    Custom {
        label: String,
        value: String,
    },
}

/// How the embed looks. Read from the `alert:embed:*` settings for each
/// alert, so a change in the dashboard applies at once.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EmbedStyle {
    /// Small line above the title. Empty hides it.
    pub author: String,
    pub author_icon: String,
    pub author_url: String,
    /// Title template. `{app}`, `{event}`, `{code}`, `{message}`, `{host}`,
    /// `{id}` and `{time}` are replaced. An unknown name stays as typed.
    pub title: String,
    /// Link that the title opens. Empty leaves the title plain.
    pub url: String,
    pub description: String,
    /// Fields to show, in this order.
    pub fields: Vec<EmbedField>,
    /// Small image at the top right; empty hides it.
    pub thumbnail: String,
    pub image: EmbedImage,
    pub footer: String,
    pub footer_icon: String,
    /// Show the time under the embed.
    pub timestamp: bool,
    pub error_color: u32,
    pub restart_color: u32,
    pub other_color: u32,
    /// Width and height of the drawn card.
    pub card_size: (u32, u32),
    pub card_background: u32,
    /// Rail and chip colour of the card; `None` uses the event colour.
    pub card_accent: Option<u32>,
}

impl Default for EmbedStyle {
    fn default() -> Self {
        EmbedStyle {
            author: String::new(),
            author_icon: String::new(),
            author_url: String::new(),
            title: DEFAULT_TITLE.to_string(),
            url: String::new(),
            description: DEFAULT_DESCRIPTION.to_string(),
            fields: field_list(DEFAULT_FIELDS),
            thumbnail: String::new(),
            image: EmbedImage::Card,
            footer: DEFAULT_FOOTER.to_string(),
            footer_icon: String::new(),
            timestamp: true,
            error_color: DEFAULT_ERROR_COLOR,
            restart_color: DEFAULT_RESTART_COLOR,
            other_color: DEFAULT_OTHER_COLOR,
            card_size: (card::DEFAULT_WIDTH, card::DEFAULT_HEIGHT),
            card_background: card::DEFAULT_BACKGROUND,
            card_accent: None,
        }
    }
}

impl EmbedStyle {
    pub fn from_config(config: &GlobalConfig) -> Self {
        let defaults = EmbedStyle::default();
        let image = template(config, "alert:embed:image", DEFAULT_IMAGE);
        EmbedStyle {
            author: template(config, "alert:embed:author", ""),
            author_icon: template(config, "alert:embed:author:icon", ""),
            author_url: template(config, "alert:embed:author:url", ""),
            title: template(config, "alert:embed:title", &defaults.title),
            url: template(config, "alert:embed:url", ""),
            description: template(config, "alert:embed:description", &defaults.description),
            fields: field_list(
                &config
                    .lookup("alert:embed:fields")
                    .unwrap_or_else(|| DEFAULT_FIELDS.to_string()),
            ),
            thumbnail: template(config, "alert:embed:thumbnail", ""),
            image: match image.trim().to_ascii_lowercase().as_str() {
                "" | "off" | "none" | "no" => EmbedImage::None,
                "card" | "canvas" | "banner" => EmbedImage::Card,
                _ if is_web_url(&image) => EmbedImage::Url(image.trim().to_string()),
                _ => EmbedImage::None,
            },
            footer: template(config, "alert:embed:footer", &defaults.footer),
            footer_icon: template(config, "alert:embed:footer:icon", ""),
            timestamp: flag(config, "alert:embed:timestamp", true),
            error_color: color(config, "alert:embed:color:error", defaults.error_color),
            restart_color: color(config, "alert:embed:color:restart", defaults.restart_color),
            other_color: color(config, "alert:embed:color:other", defaults.other_color),
            card_size: card::parse_size(
                &config.lookup("alert:embed:card:size").unwrap_or_default(),
            ),
            card_background: color(
                config,
                "alert:embed:card:background",
                card::DEFAULT_BACKGROUND,
            ),
            card_accent: config
                .lookup("alert:embed:card:accent")
                .and_then(|value| parse_color_value(&value)),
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

/// An on/off setting. Only a missing key takes the default.
fn flag(config: &GlobalConfig, key: &str, default: bool) -> bool {
    match config.lookup(key) {
        Some(value) => !matches!(
            value.trim().to_ascii_lowercase().as_str(),
            "false" | "0" | "no" | "off" | ""
        ),
        None => default,
    }
}

/// The fields to show. Built-in names go in a comma list; a field of your own
/// is `Label=value`, and the entries are separated by `;` or a new line.
fn field_list(text: &str) -> Vec<EmbedField> {
    let mut out: Vec<EmbedField> = Vec::new();
    let mut seen: Vec<&str> = Vec::new();
    for part in text.split([';', '\n']) {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        if let Some((label, value)) = part.split_once('=') {
            let label = label.trim();
            let value = value.trim();
            if !label.is_empty() && !value.is_empty() {
                out.push(EmbedField::Custom {
                    label: label.to_string(),
                    value: value.to_string(),
                });
            }
            continue;
        }
        for item in part.split(',') {
            let name = match item.trim().to_ascii_lowercase().as_str() {
                "exit" | "exit-code" | "exit_code" | "code" => "code",
                "name" | "app" => "app",
                "event" => "event",
                "host" => "host",
                _ => continue,
            };
            if seen.contains(&name) {
                continue;
            }
            seen.push(name);
            out.push(match name {
                "app" => EmbedField::App,
                "event" => EmbedField::Event,
                "code" => EmbedField::Code,
                _ => EmbedField::Host,
            });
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
pub fn parse_color(text: &str, fallback: u32) -> u32 {
    parse_color_value(text).unwrap_or(fallback)
}

/// The colour of a valid value, and `None` for anything else. An empty or wrong
/// accent then follows the event colour instead of turning black.
pub fn parse_color_value(text: &str) -> Option<u32> {
    let hex = text
        .trim()
        .trim_start_matches('#')
        .trim_start_matches("0x")
        .trim_start_matches("0X");
    if hex.len() == 6 && hex.chars().all(|c| c.is_ascii_hexdigit()) {
        u32::from_str_radix(hex, 16).ok()
    } else {
        None
    }
}

/// A URL that Discord accepts. It rejects the whole message over a bad one.
pub fn is_web_url(text: &str) -> bool {
    let lower = text.trim().to_ascii_lowercase();
    lower.starts_with("https://") || lower.starts_with("http://")
}

/// The error colour for a failure, the restart colour for a restart and the
/// other colour for anything else.
pub fn color_for(event: &str, style: &EmbedStyle) -> u32 {
    match event {
        "error" | "health-failed" => style.error_color,
        "restart" | "memory-restart" => style.restart_color,
        _ => style.other_color,
    }
}

/// The bottom line of the card: the host, then the time. A part with no value
/// is left out, so the line never holds a stray separator.
pub fn meta_line(host: Option<&str>, time: &str) -> String {
    // `2026-12-13T12:04:22Z` holds the clock between these two positions.
    let clock = time.get(11..16).unwrap_or_default().trim();
    let stamp = if clock.is_empty() {
        String::new()
    } else {
        format!("{clock} UTC")
    };
    let host = host.map(str::trim).filter(|host| !host.is_empty());
    match (host, stamp.is_empty()) {
        (Some(host), true) => host.to_string(),
        (Some(host), false) => format!("{host} / {stamp}"),
        (None, _) => stamp,
    }
}

/// Draw the card for one alert. `None` when the design wants no card, or when
/// the canvas cannot be allocated; the alert still goes out.
pub fn picture(
    style: &EmbedStyle,
    event: &str,
    title: &str,
    message: &str,
    meta: &str,
) -> Option<Vec<u8>> {
    if style.image != EmbedImage::Card {
        return None;
    }
    card::render(&card::Card {
        width: style.card_size.0,
        height: style.card_size.1,
        background: style.card_background,
        accent: style.card_accent.unwrap_or_else(|| color_for(event, style)),
        label: event.to_string(),
        title: title.to_string(),
        message: message.to_string(),
        meta: meta.to_string(),
        brand: "ferrite".to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config(text: &str) -> GlobalConfig {
        serde_json::from_str(text).unwrap()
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
        assert_eq!(style.fields, vec![EmbedField::App, EmbedField::Code]);
        assert_eq!(style.error_color, 0x00_FF_00);
        assert_eq!(style.restart_color, DEFAULT_RESTART_COLOR);
        assert_eq!(style.thumbnail, "https://example.test/a.png");
    }

    #[test]
    fn a_field_of_your_own_takes_a_label_and_a_template() {
        let fields = field_list("app, event; Message={message}; Exit = {code}");
        assert_eq!(
            fields,
            vec![
                EmbedField::App,
                EmbedField::Event,
                EmbedField::Custom {
                    label: "Message".into(),
                    value: "{message}".into()
                },
                EmbedField::Custom {
                    label: "Exit".into(),
                    value: "{code}".into()
                },
            ]
        );
        // A field without a label or a value is dropped, and repeats go away.
        assert_eq!(
            field_list("host; =x; Label=; app, app"),
            vec![EmbedField::Host, EmbedField::App]
        );
    }

    #[test]
    fn the_image_mode_is_off_card_or_a_url() {
        let style = EmbedStyle::from_config(&config("{}"));
        assert_eq!(style.image, EmbedImage::Card);

        for off in ["off", "none", "", "  "] {
            let text = serde_json::json!({ "alert:embed:image": off }).to_string();
            assert_eq!(
                EmbedStyle::from_config(&config(&text)).image,
                EmbedImage::None
            );
        }

        let set = config(r#"{"alert:embed:image": "https://example.test/a.png"}"#);
        assert_eq!(
            EmbedStyle::from_config(&set).image,
            EmbedImage::Url("https://example.test/a.png".into())
        );

        // A word that is neither a mode nor a URL turns the picture off.
        assert_eq!(
            EmbedStyle::from_config(&config(r#"{"alert:embed:image": "nonsense"}"#)).image,
            EmbedImage::None
        );
    }

    #[test]
    fn the_card_style_comes_from_the_settings() {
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

        let plain = EmbedStyle::from_config(&config("{}"));
        assert!(plain.timestamp);
        assert_eq!(plain.card_size, (card::DEFAULT_WIDTH, card::DEFAULT_HEIGHT));
        assert_eq!(plain.card_accent, None);

        // An empty or wrong accent follows the event colour, never black.
        for wrong in ["", "  ", "nonsense", "#12345"] {
            let text = serde_json::json!({ "alert:embed:card:accent": wrong }).to_string();
            assert_eq!(EmbedStyle::from_config(&config(&text)).card_accent, None);
        }
    }

    #[test]
    fn colour_text_takes_a_hash_and_falls_back() {
        assert_eq!(parse_color("#112233", 0), 0x11_22_33);
        assert_eq!(parse_color("112233", 0), 0x11_22_33);
        assert_eq!(parse_color("0x112233", 0), 0x11_22_33);
        assert_eq!(parse_color("nope", 5), 5);
        assert_eq!(parse_color("#12345", 5), 5);
    }

    #[test]
    fn the_meta_line_holds_the_host_and_the_clock() {
        assert_eq!(
            meta_line(Some("web-01"), "2026-12-13T12:04:22Z"),
            "web-01 / 12:04 UTC"
        );
        assert_eq!(meta_line(None, "2026-12-13T12:04:22Z"), "12:04 UTC");
        // A part with no value is left out, without a stray separator.
        assert_eq!(meta_line(Some("web-01"), "nonsense"), "web-01");
        assert_eq!(meta_line(Some("web-01"), ""), "web-01");
        assert_eq!(meta_line(Some("  "), "nonsense"), "");
        assert_eq!(meta_line(None, "nonsense"), "");
    }

    #[test]
    fn a_card_picture_needs_the_card_mode() {
        let style = EmbedStyle::default();
        let png = picture(&style, "error", "api", "boom", "web-01 / 12:04 UTC").expect("png");
        assert_eq!(&png[1..4], b"PNG");
        assert!(
            picture(
                &EmbedStyle {
                    image: EmbedImage::None,
                    ..EmbedStyle::default()
                },
                "error",
                "api",
                "boom",
                ""
            )
            .is_none()
        );
    }
}
