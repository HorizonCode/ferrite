//! A PNG alert card, drawn on a small canvas with `tiny-skia` (the Skia
//! rasteriser ported to Rust). The daemon attaches it to a Discord message, and
//! the dashboard shows the same picture as the embed preview.
//!
//! The card follows the dashboard: one flat surface, an accent rail on the left
//! edge, a small lowercase kicker, the name as the heading, the message under
//! it, and a hairline rule above a footer with the meta line and the wordmark.

use font8x8::{BASIC_FONTS, UnicodeFonts};
use tiny_skia::{Color, FillRule, Paint, PathBuilder, Pixmap, Rect, Transform};

/// What the card says. Every string is plain text; the daemon fills the
/// placeholders before it builds the card.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Card {
    pub width: u32,
    pub height: u32,
    /// Card background colour, `0xRRGGBB`.
    pub background: u32,
    /// Rail and kicker colour, `0xRRGGBB`.
    pub accent: u32,
    /// Small word after `alert /`, for example `error`.
    pub label: String,
    /// The heading, usually the app name.
    pub title: String,
    /// The message under the heading.
    pub message: String,
    /// Bottom left line, usually the host and the time.
    pub meta: String,
    /// Bottom right mark.
    pub brand: String,
}

/// The default card size: wide enough for Discord and small enough to be fast.
pub const DEFAULT_WIDTH: u32 = 1200;
pub const DEFAULT_HEIGHT: u32 = 400;
/// The dark surface of the dashboard.
pub const DEFAULT_BACKGROUND: u32 = 0x19_19_1D;

const MIN_WIDTH: u32 = 320;
const MAX_WIDTH: u32 = 1600;
const MIN_HEIGHT: u32 = 100;
const MAX_HEIGHT: u32 = 800;

/// The text colours of one card. The dashboard has a light and a dark theme, so
/// a light card background takes the ink of the light theme.
struct Ink {
    ink: Color,
    soft: Color,
    muted: Color,
    line: Color,
}

impl Ink {
    fn for_background(background: u32) -> Ink {
        let red = ((background >> 16) & 0xFF) as f32;
        let green = ((background >> 8) & 0xFF) as f32;
        let blue = (background & 0xFF) as f32;
        if 0.299 * red + 0.587 * green + 0.114 * blue > 150.0 {
            Ink {
                ink: rgb(0x1B_1B_1F),
                soft: rgb(0x39_38_3D),
                muted: rgb(0x6B_67_6A),
                line: rgb(0xD7_D3_CA),
            }
        } else {
            Ink {
                ink: rgb(0xF1_ED_E5),
                soft: rgb(0xD5_D0_C7),
                muted: rgb(0xA7_A1_9B),
                line: rgb(0x31_31_38),
            }
        }
    }
}

/// Read a `1200x400` size setting. A wrong value gives the default, so one bad
/// setting cannot break an alert.
pub fn parse_size(text: &str) -> (u32, u32) {
    let lower = text.trim().to_ascii_lowercase();
    let (width, height) = match lower.split_once(['x', '*']) {
        Some((width, height)) => (width, height),
        None => return (DEFAULT_WIDTH, DEFAULT_HEIGHT),
    };
    match (width.trim().parse::<u32>(), height.trim().parse::<u32>()) {
        (Ok(width), Ok(height)) => (
            width.clamp(MIN_WIDTH, MAX_WIDTH),
            height.clamp(MIN_HEIGHT, MAX_HEIGHT),
        ),
        _ => (DEFAULT_WIDTH, DEFAULT_HEIGHT),
    }
}

/// Draw the card and encode it as a PNG. `None` means the canvas could not be
/// allocated; the alert still goes out without the picture.
pub fn render(card: &Card) -> Option<Vec<u8>> {
    let width = card.width.clamp(MIN_WIDTH, MAX_WIDTH);
    let height = card.height.clamp(MIN_HEIGHT, MAX_HEIGHT);
    let mut pixmap = Pixmap::new(width, height)?;
    let (w, h) = (width as f32, height as f32);
    // One design unit: every size below is written for a 400 pixel tall card.
    let unit = h / 400.0;
    let accent = rgb(card.accent);
    let ink = Ink::for_background(card.background);

    // A flat surface, as the dashboard panels use.
    let mut surface = Paint::default();
    surface.set_color(rgb(card.background));
    fill_rect(&mut pixmap, 0.0, 0.0, w, h, &surface);

    // The rail on the left edge carries the event colour, like the accent bar
    // of a selected row.
    let rail = (3.0 * unit).clamp(2.0, 6.0);
    let mut rail_paint = Paint::default();
    rail_paint.set_color(accent);
    fill_rect(&mut pixmap, 0.0, 0.0, rail, h, &rail_paint);

    let pad_x = (30.0 * unit).max(10.0);
    let pad_y = (26.0 * unit).max(8.0);
    let left = rail + pad_x;
    let available = (w - pad_x - left).max(16.0);

    let kicker_scale = glyph_scale(2.0, unit);
    let title_scale = glyph_scale(6.0, unit);
    let message_scale = glyph_scale(3.0, unit);
    let meta_scale = glyph_scale(2.0, unit);
    let gap = (26.0 * unit).max(6.0);

    // The footer sits on the bottom edge, a rule above it.
    let meta_y = (h - pad_y - line_height(meta_scale)).max(0.0);
    let rule_y = meta_y - (24.0 * unit).max(4.0);

    // The kicker: a small lowercase line in the accent colour, as the detail
    // page prints `process declaration / id 3`.
    let label = card.label.trim().to_lowercase();
    let kicker = if label.is_empty() {
        "alert".to_string()
    } else {
        format!("alert / {label}")
    };
    let kicker = fit(&kicker, available, kicker_scale);

    // The heading, with a status dot in front of it.
    let dot_radius = (3.5 * unit).max(1.0);
    let ring = (3.0 * unit).max(1.0);
    let text_left = if card.title.trim().is_empty() {
        left
    } else {
        left + dot_radius * 2.0 + (14.0 * unit).max(4.0)
    };
    let title_room = (w - pad_x - text_left).max(16.0);
    let title = fit(&card.title, title_room, title_scale);

    // The message under the heading, wrapped over at most two lines. It starts
    // at the left edge, as the script line under a name does in the dashboard.
    let lines = wrap(card.message.trim(), available, message_scale, 2);
    let line_gap = (6.0 * unit).max(2.0);

    // Centre the text block between the top edge and the rule, so the space
    // above and below stays even on a tall card.
    let mut block = line_height(kicker_scale);
    if !title.is_empty() {
        block += gap + line_height(title_scale);
    }
    if !lines.is_empty() {
        let count = lines.len() as f32;
        block += gap + count * line_height(message_scale) + (count - 1.0) * line_gap;
    }
    let room = (rule_y - pad_y - block).max(0.0);
    let mut y = pad_y + room / 2.0;

    draw_text(&mut pixmap, &kicker, left, y, kicker_scale, &accent);
    y += line_height(kicker_scale) + gap;

    if !title.is_empty() {
        let mid = y + line_height(title_scale) * 0.5;
        draw_dot(
            &mut pixmap,
            left + dot_radius,
            mid,
            dot_radius,
            ring,
            accent,
        );
        draw_text(&mut pixmap, &title, text_left, y, title_scale, &ink.ink);
        y += line_height(title_scale) + gap;
    }

    for line in &lines {
        draw_text(&mut pixmap, line, left, y, message_scale, &ink.soft);
        y += line_height(message_scale) + line_gap;
    }

    // A hairline rule above the footer.
    let mut rule = Paint::default();
    rule.set_color(ink.line);
    fill_rect(
        &mut pixmap,
        left,
        rule_y,
        (w - pad_x - left).max(1.0),
        (unit).max(1.0),
        &rule,
    );

    let brand: String = card.brand.trim().to_lowercase();
    let brand_width = if brand.is_empty() {
        0.0
    } else {
        text_width(&brand, meta_scale)
    };
    let brand_gap = if brand.is_empty() {
        0.0
    } else {
        (20.0 * unit).max(6.0)
    };
    if !card.meta.trim().is_empty() {
        let meta_room = (w - pad_x - left - brand_width - brand_gap).max(16.0);
        let meta = fit(&card.meta, meta_room, meta_scale);
        draw_text(&mut pixmap, &meta, left, meta_y, meta_scale, &ink.muted);
    }
    if !brand.is_empty() {
        let x = (w - pad_x - brand_width).max(left);
        draw_wordmark(
            &mut pixmap,
            &brand,
            x,
            meta_y,
            meta_scale,
            &accent,
            &ink.ink,
        );
    }

    pixmap.encode_png().ok()
}

/// A glyph scale for a design size, rounded so every pixel stays sharp.
fn glyph_scale(design: f32, unit: f32) -> f32 {
    (design * unit).round().max(1.0)
}

fn line_height(scale: f32) -> f32 {
    8.0 * scale
}

fn rgb(value: u32) -> Color {
    Color::from_rgba8(
        ((value >> 16) & 0xFF) as u8,
        ((value >> 8) & 0xFF) as u8,
        (value & 0xFF) as u8,
        0xFF,
    )
}

/// The same colour with a new opacity.
fn with_alpha(color: Color, alpha: f32) -> Color {
    Color::from_rgba(color.red(), color.green(), color.blue(), alpha).unwrap_or(color)
}

fn fill_rect(pixmap: &mut Pixmap, x: f32, y: f32, width: f32, height: f32, paint: &Paint) {
    let Some(rect) = Rect::from_xywh(x, y, width, height) else {
        return;
    };
    let mut builder = PathBuilder::new();
    builder.push_rect(rect);
    if let Some(path) = builder.finish() {
        pixmap.fill_path(&path, paint, FillRule::Winding, Transform::identity(), None);
    }
}

/// A filled dot with a soft ring, as the status dots of the dashboard show.
fn draw_dot(pixmap: &mut Pixmap, x: f32, y: f32, radius: f32, ring: f32, color: Color) {
    let mut halo = Paint::default();
    halo.set_color(with_alpha(color, 0.11));
    if let Some(path) = PathBuilder::from_circle(x, y, radius + ring) {
        pixmap.fill_path(&path, &halo, FillRule::Winding, Transform::identity(), None);
    }
    let mut dot = Paint::default();
    dot.set_color(color);
    if let Some(path) = PathBuilder::from_circle(x, y, radius) {
        pixmap.fill_path(&path, &dot, FillRule::Winding, Transform::identity(), None);
    }
}

/// A glyph cell is eight pixels wide and eight tall, so a scale of `s` gives a
/// block of `8s` pixels.
fn text_width(text: &str, scale: f32) -> f32 {
    text.chars().count() as f32 * 8.0 * scale
}

/// Cut the text until it fits, and mark the cut.
fn fit(text: &str, max_width: f32, scale: f32) -> String {
    let room = (max_width / (8.0 * scale)).floor().max(1.0) as usize;
    let chars: Vec<char> = text.chars().collect();
    if chars.len() <= room {
        return text.to_string();
    }
    let keep = room.saturating_sub(2);
    if keep == 0 {
        // No room for the mark: cut to the room that is left.
        return chars.into_iter().take(room).collect();
    }
    let mut out: String = chars.into_iter().take(keep).collect();
    out.push_str("..");
    out
}

/// Break the text into lines that fit, and mark a cut. A word that is longer
/// than one line is cut over two.
fn wrap(text: &str, max_width: f32, scale: f32, max_lines: usize) -> Vec<String> {
    let room = (max_width / (8.0 * scale)).floor().max(1.0) as usize;
    let words: Vec<&str> = text.split_whitespace().collect();
    let mut lines: Vec<String> = Vec::new();
    let mut line = String::new();
    let mut index = 0;
    while index < words.len() && lines.len() < max_lines {
        let word = words[index];
        let fits = if line.is_empty() {
            word.chars().count() <= room
        } else {
            line.chars().count() + 1 + word.chars().count() <= room
        };
        if fits {
            if !line.is_empty() {
                line.push(' ');
            }
            line.push_str(word);
            index += 1;
            continue;
        }
        if !line.is_empty() {
            lines.push(std::mem::take(&mut line));
            continue;
        }
        // One word is longer than a line: cut it over the lines it needs, so
        // no line is wider than the room.
        let mut rest: Vec<char> = word.chars().collect();
        while rest.len() > room && lines.len() < max_lines {
            lines.push(rest.drain(..room).collect());
        }
        line = rest.into_iter().collect();
        index += 1;
    }
    if lines.len() < max_lines && !line.is_empty() {
        lines.push(line);
    }
    // Show that text was cut.
    let shown: usize = lines.iter().map(|line| line.chars().count()).sum();
    let total: usize = words.iter().map(|word| word.chars().count()).sum();
    if total > shown {
        if let Some(last) = lines.last_mut() {
            let mut chars: Vec<char> = last.chars().collect();
            if room < 3 {
                // No room for the mark: cut to the room that is left.
                chars.truncate(room);
            } else {
                chars.truncate(room - 2);
                while chars.last() == Some(&' ') {
                    chars.pop();
                }
                chars.push('.');
                chars.push('.');
            }
            *last = chars.into_iter().collect();
        }
    }
    lines
}

/// Draw the wordmark: the first two letters in the accent colour, as the
/// masthead logo does.
fn draw_wordmark(
    pixmap: &mut Pixmap,
    text: &str,
    x: f32,
    y: f32,
    scale: f32,
    accent: &Color,
    ink: &Color,
) {
    let chars: Vec<char> = text.chars().collect();
    let split = 2.min(chars.len());
    let head: String = chars[..split].iter().collect();
    let tail: String = chars[split..].iter().collect();
    draw_text(pixmap, &head, x, y, scale, accent);
    draw_text(pixmap, &tail, x + 8.0 * scale * split as f32, y, scale, ink);
}

/// Draw `text` with the built-in 8x8 font. Each set pixel becomes a square, so
/// the result stays crisp at any scale and needs no font file.
fn draw_text(pixmap: &mut Pixmap, text: &str, x: f32, y: f32, scale: f32, color: &Color) {
    let mut paint = Paint {
        anti_alias: false,
        ..Paint::default()
    };
    paint.set_color(*color);
    let mut builder = PathBuilder::new();
    let mut cursor = x.round();
    let top = y.round();
    for ch in text.chars() {
        if let Some(glyph) = BASIC_FONTS.get(ch) {
            for (row, bits) in glyph.iter().enumerate() {
                for column in 0..8 {
                    if bits & (1 << column) == 0 {
                        continue;
                    }
                    let px = cursor + column as f32 * scale;
                    let py = top + row as f32 * scale;
                    if let Some(rect) = Rect::from_xywh(px, py, scale, scale) {
                        builder.push_rect(rect);
                    }
                }
            }
        }
        // Every glyph is the same width, so a missing one keeps the spacing.
        cursor += 8.0 * scale;
    }
    if let Some(path) = builder.finish() {
        pixmap.fill_path(
            &path,
            &paint,
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn card() -> Card {
        Card {
            width: 1200,
            height: 400,
            background: DEFAULT_BACKGROUND,
            accent: 0xE5_48_4D,
            label: "error".into(),
            title: "api".into(),
            message: "Gave up after 16 restarts".into(),
            meta: "web-01 · 12:04".into(),
            brand: "ferrite".into(),
        }
    }

    fn size_of(png: &[u8]) -> (u32, u32) {
        let width = u32::from_be_bytes([png[16], png[17], png[18], png[19]]);
        let height = u32::from_be_bytes([png[20], png[21], png[22], png[23]]);
        (width, height)
    }

    #[test]
    fn a_card_is_a_png_of_the_asked_size() {
        let png = render(&card()).expect("png");
        assert_eq!(&png[1..4], b"PNG");
        assert_eq!(size_of(&png), (1200, 400));
        assert!(png.len() > 2000, "{} bytes", png.len());

        let small = render(&Card {
            width: 600,
            height: 200,
            ..card()
        })
        .expect("png");
        assert_eq!(size_of(&small), (600, 200));
    }

    #[test]
    fn the_accent_changes_the_picture() {
        let error = render(&card()).expect("png");
        let restart = render(&Card {
            accent: 0xF5_A5_24,
            label: "restart".into(),
            ..card()
        })
        .expect("png");
        assert_ne!(error, restart);
    }

    #[test]
    fn a_size_setting_is_read_and_clamped() {
        assert_eq!(parse_size("1200x400"), (1200, 400));
        assert_eq!(parse_size(" 800*300 "), (800, 300));
        assert_eq!(parse_size("10x10"), (MIN_WIDTH, MIN_HEIGHT));
        assert_eq!(parse_size("9999x9999"), (MAX_WIDTH, MAX_HEIGHT));
        assert_eq!(parse_size("nonsense"), (DEFAULT_WIDTH, DEFAULT_HEIGHT));
    }

    #[test]
    fn long_text_is_cut_to_fit() {
        assert_eq!(fit("api", 800.0, 6.0), "api");
        let long = fit(&"x".repeat(200), 800.0, 6.0);
        assert!(text_width(&long, 6.0) <= 800.0, "{long}");
        assert!(long.ends_with(".."));
    }

    #[test]
    fn a_message_wraps_over_two_lines_and_marks_a_cut() {
        let lines = wrap(
            "Gave up after 16 restarts in a row and the last one exited with code 1",
            400.0,
            2.0,
            2,
        );
        assert_eq!(lines.len(), 2);
        for line in &lines {
            assert!(text_width(line, 2.0) <= 400.0, "{line}");
        }
        assert!(lines[1].ends_with(".."), "{:?}", lines);

        // Text that fits takes no mark.
        let fits = wrap("Gave up after 16 restarts", 400.0, 2.0, 2);
        assert_eq!(fits, vec!["Gave up after 16 restarts".to_string()]);

        let short = wrap("boom", 400.0, 2.0, 2);
        assert_eq!(short, vec!["boom".to_string()]);

        // One long word is cut over the lines it needs.
        let cut = wrap(&"y".repeat(60), 8.0 * 2.0 * 4.0, 2.0, 2);
        assert!(cut.len() <= 2, "{cut:?}");
    }

    #[test]
    fn a_tiny_room_is_cut_without_a_mark() {
        // One glyph of room: the mark would not fit, so the text is cut.
        assert!(text_width(&fit("abcdef", 8.0, 1.0), 1.0) <= 8.0);
        let lines = wrap("abcdef ghij", 8.0, 1.0, 2);
        assert!(lines.len() <= 2, "{lines:?}");
        for line in &lines {
            assert!(text_width(line, 1.0) <= 8.0, "{line}");
        }
        // A long word is cut over the lines it needs.
        let word = wrap(&"y".repeat(20), 8.0 * 4.0, 1.0, 2);
        for line in &word {
            assert!(text_width(line, 1.0) <= 32.0, "{line}");
        }
    }

    #[test]
    fn the_smallest_card_still_renders() {
        let png = render(&Card {
            width: MIN_WIDTH,
            height: MIN_HEIGHT,
            message: "a message that is much longer than a small card can hold in two lines".into(),
            ..card()
        })
        .expect("png");
        assert_eq!(size_of(&png), (MIN_WIDTH, MIN_HEIGHT));
    }

    #[test]
    fn a_light_background_takes_dark_ink() {
        let dark = Ink::for_background(DEFAULT_BACKGROUND);
        assert_eq!(dark.ink, rgb(0xF1_ED_E5));
        let light = Ink::for_background(0xFB_FA_F7);
        assert_eq!(light.ink, rgb(0x1B_1B_1F));
    }

    #[test]
    fn a_long_title_still_renders() {
        let png = render(&Card {
            title: "a-very-long-app-name-that-does-not-fit-in-the-card-at-all".into(),
            message: "y".repeat(400),
            ..card()
        })
        .expect("png");
        assert_eq!(size_of(&png), (1200, 400));
    }

    #[test]
    fn an_empty_card_still_renders() {
        let png = render(&Card {
            label: String::new(),
            title: String::new(),
            message: String::new(),
            meta: String::new(),
            brand: String::new(),
            ..card()
        })
        .expect("png");
        assert_eq!(&png[1..4], b"PNG");
    }
}
