//! The one source of the CLI palette. Values come from the Ferrite dashboard
//! dark theme (`web/src/app.css`). ANSI strings, clap styles and the `fe monit`
//! colors are all derived from these RGB values.

/// An 8-bit RGB color, as shown by a 24-bit terminal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rgb(pub u8, pub u8, pub u8);

/// Define a palette entry with its RGB value and ANSI foreground code.
macro_rules! palette {
    ($name:ident, $fg:ident = ($r:literal, $g:literal, $b:literal)) => {
        pub const $name: Rgb = Rgb($r, $g, $b);
        pub const $fg: &str = concat!(
            "38;2;",
            stringify!($r),
            ";",
            stringify!($g),
            ";",
            stringify!($b)
        );
    };
    ($name:ident, $fg:ident, $bold:ident = ($r:literal, $g:literal, $b:literal)) => {
        palette!($name, $fg = ($r, $g, $b));
        pub const $bold: &str = concat!(
            "1;38;2;",
            stringify!($r),
            ";",
            stringify!($g),
            ";",
            stringify!($b)
        );
    };
}

palette!(ACCENT, ACCENT_FG, ACCENT_BOLD = (224, 118, 74)); // #e0764a
palette!(MUTED, MUTED_FG, MUTED_BOLD = (167, 161, 155)); // #a7a19b
palette!(FAINT, FAINT_FG = (142, 137, 133)); // #8e8985
palette!(LINE, LINE_FG = (74, 73, 81)); // #4a4951
palette!(GREEN, GREEN_FG, GREEN_BOLD = (117, 194, 156)); // #75c29c
palette!(AMBER, AMBER_FG = (216, 173, 112)); // #d8ad70
palette!(RED, RED_FG = (239, 150, 133)); // #ef9685
palette!(BLUE, BLUE_FG = (142, 194, 210)); // #8ec2d2

impl Rgb {
    /// The color for `fe monit` (ratatui).
    pub const fn ratatui(self) -> ratatui::style::Color {
        ratatui::style::Color::Rgb(self.0, self.1, self.2)
    }

    /// The style for clap help and usage errors.
    pub fn clap(self) -> clap::builder::styling::Style {
        use clap::builder::styling::{Color, RgbColor, Style};
        Style::new().fg_color(Some(Color::Rgb(RgbColor(self.0, self.1, self.2))))
    }
}
