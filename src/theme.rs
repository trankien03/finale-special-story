//! Colors and global egui styling.
//!
//! A theme is four base colors (background, text, accent, highlight); every
//! other shade is mixed from them, so presets and your own custom theme stay
//! consistent and readable. The palette in use is global: UI code reads it
//! through the `BG()`, `TEXT()`, ... functions.

#![allow(non_snake_case)]

use std::sync::RwLock;

use egui::{Color32, CornerRadius, FontId, Stroke, TextStyle, Visuals, vec2};
use serde::{Deserialize, Serialize};

/// The four colors a theme is made from.
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub struct ThemeColors {
    pub background: [u8; 3],
    pub text: [u8; 3],
    pub accent: [u8; 3],
    pub highlight: [u8; 3],
}

impl ThemeColors {
    pub const fn new(background: [u8; 3], text: [u8; 3], accent: [u8; 3], highlight: [u8; 3]) -> Self {
        Self { background, text, accent, highlight }
    }
}

impl Default for ThemeColors {
    fn default() -> Self {
        PRESETS[0].1
    }
}

/// Built-in themes. The first is the original "stage at night" look.
pub const PRESETS: &[(&str, ThemeColors)] = &[
    ("Stage at Night", ThemeColors::new([13, 10, 17], [242, 236, 228], [232, 78, 72], [240, 198, 116])),
    ("Midnight Blue", ThemeColors::new([9, 13, 24], [228, 236, 248], [82, 140, 255], [120, 214, 255])),
    ("Forest", ThemeColors::new([10, 16, 12], [228, 240, 228], [76, 186, 110], [222, 206, 120])),
    ("Sakura", ThemeColors::new([22, 12, 18], [250, 234, 240], [255, 122, 168], [255, 196, 214])),
    ("Synthwave", ThemeColors::new([16, 8, 28], [240, 230, 255], [255, 64, 192], [64, 224, 255])),
    ("Ember", ThemeColors::new([18, 12, 8], [246, 236, 222], [255, 128, 40], [255, 206, 92])),
    ("Mono", ThemeColors::new([14, 14, 14], [236, 236, 236], [200, 200, 200], [255, 255, 255])),
    ("Daylight", ThemeColors::new([246, 243, 238], [30, 26, 34], [214, 64, 60], [176, 120, 20])),
];

#[derive(Clone, Copy)]
struct Palette {
    bg: Color32,
    sidebar: Color32,
    surface: Color32,
    raised: Color32,
    hover: Color32,
    line: Color32,
    text: Color32,
    muted: Color32,
    accent: Color32,
    accent_hover: Color32,
    gold: Color32,
    light: bool,
    /// How much of the background picture shows through the panels (0..1).
    backdrop: f32,
}

fn rgb(c: [u8; 3]) -> Color32 {
    Color32::from_rgb(c[0], c[1], c[2])
}

/// `a` moved toward `b` by `t` (0..1).
fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let l = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgb(l(a.r(), b.r()), l(a.g(), b.g()), l(a.b(), b.b()))
}

fn luminance(c: Color32) -> f32 {
    (0.2126 * c.r() as f32 + 0.7152 * c.g() as f32 + 0.0722 * c.b() as f32) / 255.0
}

impl Palette {
    const fn initial() -> Self {
        // Matches PRESETS[0] after `from_colors`; replaced at startup anyway.
        Palette {
            bg: Color32::from_rgb(13, 10, 17),
            sidebar: Color32::from_rgb(18, 14, 24),
            surface: Color32::from_rgb(25, 20, 33),
            raised: Color32::from_rgb(36, 29, 46),
            hover: Color32::from_rgb(46, 38, 59),
            line: Color32::from_rgb(44, 37, 55),
            text: Color32::from_rgb(242, 236, 228),
            muted: Color32::from_rgb(152, 143, 164),
            accent: Color32::from_rgb(232, 78, 72),
            accent_hover: Color32::from_rgb(244, 104, 96),
            gold: Color32::from_rgb(240, 198, 116),
            light: false,
            backdrop: 0.0,
        }
    }

    fn from_colors(c: &ThemeColors) -> Self {
        let bg = rgb(c.background);
        let text = rgb(c.text);
        let accent = rgb(c.accent);
        let light = luminance(bg) > 0.5;
        Palette {
            bg,
            sidebar: mix(bg, text, 0.025),
            surface: mix(bg, text, 0.055),
            raised: mix(bg, text, 0.10),
            hover: mix(bg, text, 0.15),
            line: mix(bg, text, 0.13),
            text,
            muted: mix(text, bg, 0.40),
            accent,
            accent_hover: if light { mix(accent, Color32::BLACK, 0.12) } else { mix(accent, Color32::WHITE, 0.15) },
            gold: rgb(c.highlight),
            light,
            backdrop: 0.0,
        }
    }
}

static PALETTE: RwLock<Palette> = RwLock::new(Palette::initial());

fn pal() -> Palette {
    *PALETTE.read().unwrap_or_else(|e| e.into_inner())
}

pub fn BG() -> Color32 {
    pal().bg
}
pub fn SIDEBAR() -> Color32 {
    pal().sidebar
}
pub fn SURFACE() -> Color32 {
    pal().surface
}
pub fn RAISED() -> Color32 {
    pal().raised
}
pub fn HOVER() -> Color32 {
    pal().hover
}
pub fn LINE() -> Color32 {
    pal().line
}
pub fn TEXT() -> Color32 {
    pal().text
}
pub fn MUTED() -> Color32 {
    pal().muted
}
pub fn ACCENT() -> Color32 {
    pal().accent
}
pub fn ACCENT_HOVER() -> Color32 {
    pal().accent_hover
}
pub fn GOLD() -> Color32 {
    pal().gold
}

/// Color for text and icons drawn on top of the accent color.
pub fn ON_ACCENT() -> Color32 {
    if luminance(pal().accent) > 0.62 { Color32::from_gray(20) } else { Color32::WHITE }
}

/// A panel's fill: see-through when a background picture is shown, so the
/// picture shows with the chosen strength.
pub fn panel(c: Color32) -> Color32 {
    let b = pal().backdrop;
    if b <= 0.0 { c } else { c.gamma_multiply(1.0 - b) }
}

/// How much of the background picture shows (0 = none).
pub fn backdrop() -> f32 {
    pal().backdrop
}

pub fn set_backdrop(strength: f32) {
    if let Ok(mut p) = PALETTE.write() {
        p.backdrop = strength.clamp(0.0, 0.95);
    }
}

/// Switch to `colors` and restyle egui to match.
pub fn apply(ctx: &egui::Context, colors: &ThemeColors) {
    let backdrop = backdrop();
    let p = Palette { backdrop, ..Palette::from_colors(colors) };
    if let Ok(mut w) = PALETTE.write() {
        *w = p;
    }

    let mut v = if p.light { Visuals::light() } else { Visuals::dark() };
    v.panel_fill = p.bg;
    v.window_fill = p.surface;
    v.extreme_bg_color = p.raised; // text-edit background
    v.faint_bg_color = p.surface;
    v.hyperlink_color = p.gold;
    v.selection.bg_fill = p.accent.gamma_multiply(0.45);
    v.selection.stroke = Stroke::new(1.0, p.gold);
    v.override_text_color = Some(p.text);

    let radius = CornerRadius::same(8);
    v.widgets.noninteractive.bg_fill = p.surface;
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, p.line);
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0, p.text);
    for w in [&mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active] {
        w.corner_radius = radius;
    }
    v.widgets.inactive.bg_fill = p.raised;
    v.widgets.inactive.weak_bg_fill = p.raised;
    v.widgets.inactive.bg_stroke = Stroke::NONE;
    v.widgets.inactive.fg_stroke = Stroke::new(1.0, p.text);
    v.widgets.hovered.bg_fill = p.hover;
    v.widgets.hovered.weak_bg_fill = p.hover;
    v.widgets.hovered.bg_stroke = Stroke::new(1.0, p.gold.gamma_multiply(0.5));
    v.widgets.hovered.fg_stroke = Stroke::new(1.0, p.text);
    v.widgets.active.bg_fill = p.hover;
    v.widgets.active.weak_bg_fill = p.hover;
    v.widgets.active.fg_stroke = Stroke::new(1.0, p.gold);
    // One look whatever the OS theme is.
    ctx.set_theme(egui::ThemePreference::Dark);
    ctx.set_visuals_of(egui::Theme::Dark, v);

    ctx.all_styles_mut(|s| {
        s.spacing.item_spacing = vec2(10.0, 10.0);
        s.spacing.button_padding = vec2(14.0, 8.0);
        s.interaction.selectable_labels = false;
        s.text_styles = [
            (TextStyle::Heading, FontId::proportional(30.0)),
            (TextStyle::Body, FontId::proportional(14.5)),
            (TextStyle::Button, FontId::proportional(14.0)),
            (TextStyle::Small, FontId::proportional(12.0)),
            (TextStyle::Monospace, FontId::monospace(13.0)),
        ]
        .into();
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presets_keep_text_readable() {
        for (name, c) in PRESETS {
            let p = Palette::from_colors(c);
            let contrast = (luminance(p.text) - luminance(p.bg)).abs();
            assert!(contrast > 0.6, "{name}: text must stand out from the background");
            let muted = (luminance(p.muted) - luminance(p.bg)).abs();
            assert!(muted > 0.3, "{name}: secondary text must still be readable");
        }
    }

    #[test]
    fn first_preset_matches_the_original_look() {
        let p = Palette::from_colors(&PRESETS[0].1);
        let i = Palette::initial();
        assert_eq!(p.bg, i.bg);
        assert_eq!(p.text, i.text);
        assert_eq!(p.accent, i.accent);
        assert_eq!(p.gold, i.gold);
        assert!(!p.light);
        assert!(Palette::from_colors(&PRESETS.last().unwrap().1).light, "Daylight is a light theme");
    }
}
