//! A PNG alert card, drawn on a small canvas with `tiny-skia` (the Skia
//! rasteriser ported to Rust). The daemon attaches it to a Discord message, and
//! the dashboard shows the same picture as the embed preview.

use font8x8::{UnicodeFonts, BASIC_FONTS};
use tiny_skia::{
    Color, FillRule, GradientStop, LinearGradient, Paint, PathBuilder, Pixmap, Rect, SpreadMode,
    Stroke, Transform,
};

/// What the card says. Every string is plain text; the daemon fills the
/// placeholders before it builds the card.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Card {
    pub width: u32,
    pub height: u32,
    /// Card background colour, `0xRRGGBB`.
    pub background: u32,
    /// Rail, chip and text accents, `0xRRGGBB`.
    pub accent: u32,
    /// Small label in the chip, for example `ERROR`.
    pub label: String,
    /// The big word, usually the app name.
    pub title: String,
    /// One line under the title, usually the message.
    pub message: String,
    /// Bottom left line, usually the host and the time.
    pub meta: String,
    /// Bottom right mark.
    pub brand: String,
}

/// The default card size: wide enough for Discord and small enough to be fast.
pub const DEFAULT_WIDTH: u32 = 1200;
pub const DEFAULT_HEIGHT: u32 = 400;
pub const DEFAULT_BACKGROUND: u32 = 0x17_1A_21;

const MIN_WIDTH: u32 = 320;
const MAX_WIDTH: u32 = 1600;
const MIN_HEIGHT: u32 = 100;
const MAX_HEIGHT: u32 = 800;

/// Read a `1200x400` size setting. A wrong value gives the default, so one bad
/// setting cannot break an alert.
pub fn parse_size(text: &str) -> (u32, u32) {
    let lower = text.trim().to_ascii_lowercase();
    let (width, height) = match lower.split_once(['x', '*']) {
        Some((width, height)) => (width, height),
        None => return (DEFAULT_WIDTH, DEFAULT_HEIGHT),
    };
    match (
        width.trim().parse::<u32>(),
        height.trim().parse::<u32>(),
    ) {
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
    let background = rgb(card.background);
    let accent = rgb(card.accent);

    // A soft gradient, tinted with the event colour.
    let top = mix(background, accent, 0.16);
    let gradient = LinearGradient::new(
        tiny_skia::Point::from_xy(0.0, 0.0),
        tiny_skia::Point::from_xy(w, h),
        vec![
            GradientStop::new(0.0, top),
            GradientStop::new(1.0, background),
        ],
        SpreadMode::Pad,
        Transform::identity(),
    );
    let mut paint = Paint {
        anti_alias: true,
        ..Paint::default()
    };
    match gradient {
        Some(shader) => paint.shader = shader,
        None => paint.set_color(background),
    }
    fill_rect(&mut pixmap, 0.0, 0.0, w, h, &paint);

    // A glow in the top right corner.
    let mut glow = Paint::default();
    glow.set_color(with_alpha(accent, 0.13));
    let glow_path = PathBuilder::from_circle(w * 0.84, -h * 0.1, h * 0.72)?;
    pixmap.fill_path(&glow_path, &glow, FillRule::Winding, Transform::identity(), None);

    // Rings in the glow, so the picture has depth without an image asset.
    let mut ring = Paint::default();
    ring.set_color(with_alpha(accent, 0.22));
    let stroke = Stroke {
        width: (h * 0.006).max(1.0),
        ..Stroke::default()
    };
    for step in 0..3 {
        let radius = h * (0.34 + 0.13 * step as f32);
        if let Some(path) = PathBuilder::from_circle(w * 0.84, -h * 0.1, radius) {
            pixmap.stroke_path(&path, &ring, &stroke, Transform::identity(), None);
        }
    }

    // The rail on the left edge.
    let rail = (h * 0.035).max(6.0);
    let mut rail_paint = Paint::default();
    rail_paint.set_color(accent);
    fill_rect(&mut pixmap, 0.0, 0.0, rail, h, &rail_paint);

    // Text sizes grow with the canvas, so a small card keeps its layout.
    let unit = (h / 200.0).max(1.0);
    let small = unit;
    let medium = (unit * 1.5).floor().max(small);
    let big = (unit * 3.0).floor().max(medium);
    let pad = (h * 0.09).max(small * 8.0);
    let left = rail + pad;
    // Keep the right quarter free for the rings.
    let available = (w - left - pad - w * 0.2).max(small * 24.0);

    let ink = rgb(0xF2_F3_F5);
    let soft = rgb(0xB5_BA_C1);
    let quiet = rgb(0x8B_8F_98);

    // The chip: the event label on a rounded accent shape.
    let label = card.label.to_uppercase();
    let chip_scale = small;
    let text = fit(&label, available, chip_scale);
    let chip_y = pad - small * 6.0;
    let chip_w = text_width(&text, chip_scale) + small * 22.0;
    let chip_h = chip_scale * 8.0 + small * 14.0;
    let mut chip = Paint::default();
    chip.set_color(accent);
    let mut builder = PathBuilder::new();
    round_rect(
        &mut builder,
        left,
        chip_y,
        chip_w,
        chip_h,
        chip_h / 2.0,
    );
    if let Some(path) = builder.finish() {
        pixmap.fill_path(&path, &chip, FillRule::Winding, Transform::identity(), None);
    }
    draw_text(
        &mut pixmap,
        &text,
        left + small * 11.0,
        chip_y + small * 7.0,
        chip_scale,
        &Color::from_rgba8(0xFF, 0xFF, 0xFF, 0xFF),
    );

    // The big line, then the message under it.
    let title_y = chip_y + chip_h + pad * 0.7;
    let title_scale = (big, available);
    let title = fit(&card.title, title_scale.1, title_scale.0);
    draw_text(&mut pixmap, &title, left, title_y, title_scale.0, &ink);

    let message_y = title_y + title_scale.0 * 8.0 + pad * 0.55;
    if !card.message.trim().is_empty() {
        let text = fit(&card.message, available, medium);
        draw_text(&mut pixmap, &text, left, message_y, medium, &soft);
    }

    // The bottom line: host and time on the left, the mark on the right.
    let meta_y = h - pad * 0.5 - small * 8.0;
    if !card.meta.trim().is_empty() {
        let text = fit(&card.meta, available, small);
        draw_text(&mut pixmap, &text, left, meta_y, small, &quiet);
    }
    if !card.brand.trim().is_empty() {
        let text = fit(&card.brand, w * 0.3, small);
        let x = w - pad * 0.6 - text_width(&text, small);
        draw_text(&mut pixmap, &text, x.max(left), meta_y, small, &quiet);
    }

    pixmap.encode_png().ok()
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

/// Add a rectangle with rounded corners.
fn round_rect(builder: &mut PathBuilder, x: f32, y: f32, width: f32, height: f32, radius: f32) {
    let r = radius.min(width / 2.0).min(height / 2.0).max(0.0);
    builder.move_to(x + r, y);
    builder.line_to(x + width - r, y);
    builder.quad_to(x + width, y, x + width, y + r);
    builder.line_to(x + width, y + height - r);
    builder.quad_to(x + width, y + height, x + width - r, y + height);
    builder.line_to(x + r, y + height);
    builder.quad_to(x, y + height, x, y + height - r);
    builder.line_to(x, y + r);
    builder.quad_to(x, y, x + r, y);
    builder.close();
}
fn mix(base: Color, color: Color, amount: f32) -> Color {
    let amount = amount.clamp(0.0, 1.0);
    let blend = |a: f32, b: f32| a + (b - a) * amount;
    Color::from_rgba8(
        (blend(base.red(), color.red()) * 255.0).round() as u8,
        (blend(base.green(), color.green()) * 255.0).round() as u8,
        (blend(base.blue(), color.blue()) * 255.0).round() as u8,
        255,
    )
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
    let mut out: String = chars.into_iter().take(keep).collect();
    out.push_str("..");
    out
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
        pixmap.fill_path(&path, &paint, FillRule::Winding, Transform::identity(), None);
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
            brand: "Ferrite".into(),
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
