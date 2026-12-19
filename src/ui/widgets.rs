//! Small custom-drawn widgets. Icons are painted with shapes (not font
//! glyphs) so they look identical on every OS and never render as "tofu".

use std::sync::Arc;

use egui::{
    Align2, Color32, CornerRadius, CursorIcon, FontId, Galley, Painter, Pos2, Rect, Response,
    Sense, Shape, Stroke, Ui, pos2, text::LayoutJob, vec2,
};

use crate::theme::*;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    Play,
    Pause,
    Prev,
    Next,
    Shuffle,
    Repeat,
    RepeatOne,
    Volume,
    Mute,
    List,
    Home,
    Search,
    Library,
    Heart,
    HeartFilled,
    Plus,
    Folder,
    Note,
    /// A loudspeaker box (sound output picker).
    Speaker,
    /// A cog (settings).
    Gear,
    /// A record (the "Now playing" display).
    Disc,
    /// A crescent moon (sleep timer).
    Moon,
    /// An arrow into a tray (downloads).
    Download,
    /// A microphone (lyrics).
    Lyrics,
}

fn line(p: &Painter, pts: &[(f32, f32)], c: Pos2, u: f32, stroke: Stroke) {
    let v: Vec<Pos2> = pts.iter().map(|&(x, y)| pos2(c.x + x * u, c.y + y * u)).collect();
    p.add(Shape::line(v, stroke));
}

fn tri(p: &Painter, pts: [(f32, f32); 3], c: Pos2, u: f32, color: Color32) {
    let v: Vec<Pos2> = pts.iter().map(|&(x, y)| pos2(c.x + x * u, c.y + y * u)).collect();
    p.add(Shape::convex_polygon(v, color, Stroke::NONE));
}

/// Paint `icon` centered at `c`, fitting a square of side `s`.
pub fn paint_icon(p: &Painter, icon: Icon, c: Pos2, s: f32, color: Color32) {
    let u = s * 0.5;
    let st = Stroke::new((s * 0.095).max(1.4), color);
    match icon {
        Icon::Play => tri(p, [(-0.35, -0.85), (-0.35, 0.85), (0.9, 0.0)], c, u, color),
        Icon::Pause => {
            for x in [-0.78, 0.28] {
                p.rect_filled(
                    Rect::from_min_size(pos2(c.x + x * u, c.y - 0.8 * u), vec2(0.5 * u, 1.6 * u)),
                    CornerRadius::same(1),
                    color,
                );
            }
        }
        Icon::Prev => {
            p.rect_filled(
                Rect::from_min_size(pos2(c.x - 0.9 * u, c.y - 0.8 * u), vec2(0.3 * u, 1.6 * u)),
                0,
                color,
            );
            tri(p, [(0.9, -0.8), (0.9, 0.8), (-0.45, 0.0)], c, u, color);
        }
        Icon::Next => {
            p.rect_filled(
                Rect::from_min_size(pos2(c.x + 0.6 * u, c.y - 0.8 * u), vec2(0.3 * u, 1.6 * u)),
                0,
                color,
            );
            tri(p, [(-0.9, -0.8), (-0.9, 0.8), (0.45, 0.0)], c, u, color);
        }
        Icon::Shuffle => {
            line(p, &[(-1.0, -0.55), (-0.3, -0.55), (0.3, 0.55), (0.8, 0.55)], c, u, st);
            line(p, &[(-1.0, 0.55), (-0.3, 0.55), (0.3, -0.55), (0.8, -0.55)], c, u, st);
            tri(p, [(0.72, 0.2), (0.72, 0.9), (1.12, 0.55)], c, u, color);
            tri(p, [(0.72, -0.9), (0.72, -0.2), (1.12, -0.55)], c, u, color);
        }
        Icon::Repeat | Icon::RepeatOne => {
            line(p, &[(-0.95, 0.05), (-0.95, -0.55), (0.65, -0.55)], c, u, st);
            tri(p, [(0.5, -0.92), (0.5, -0.18), (1.0, -0.55)], c, u, color);
            line(p, &[(0.95, -0.05), (0.95, 0.55), (-0.65, 0.55)], c, u, st);
            tri(p, [(-0.5, 0.92), (-0.5, 0.18), (-1.0, 0.55)], c, u, color);
            if icon == Icon::RepeatOne {
                p.text(c, Align2::CENTER_CENTER, "1", FontId::proportional(s * 0.5), color);
            }
        }
        Icon::Volume | Icon::Mute => {
            let body: Vec<Pos2> = [(-1.0, -0.35), (-0.55, -0.35), (-0.05, -0.85), (-0.05, 0.85), (-0.55, 0.35), (-1.0, 0.35)]
                .iter()
                .map(|&(x, y)| pos2(c.x + x * u, c.y + y * u))
                .collect();
            p.add(Shape::convex_polygon(body, color, Stroke::NONE));
            if icon == Icon::Mute {
                line(p, &[(0.3, -0.45), (0.95, 0.45)], c, u, st);
                line(p, &[(0.3, 0.45), (0.95, -0.45)], c, u, st);
            } else {
                for r in [0.5_f32, 0.92] {
                    let arc: Vec<(f32, f32)> = (0..=8)
                        .map(|i| {
                            let a = (-45.0 + 90.0 * i as f32 / 8.0).to_radians();
                            (0.05 + a.cos() * r, a.sin() * r)
                        })
                        .collect();
                    line(p, &arc, c, u, st);
                }
            }
        }
        Icon::List => {
            line(p, &[(-0.9, -0.6), (0.9, -0.6)], c, u, st);
            line(p, &[(-0.9, 0.0), (0.9, 0.0)], c, u, st);
            line(p, &[(-0.9, 0.6), (0.2, 0.6)], c, u, st);
            tri(p, [(0.45, 0.35), (0.45, 0.85), (0.95, 0.6)], c, u, color);
        }
        Icon::Home => {
            line(p, &[(-0.95, 0.0), (0.0, -0.85), (0.95, 0.0)], c, u, st);
            line(p, &[(-0.65, -0.2), (-0.65, 0.85), (0.65, 0.85), (0.65, -0.2)], c, u, st);
        }
        Icon::Search => {
            p.circle_stroke(pos2(c.x - 0.15 * u, c.y - 0.15 * u), 0.62 * u, st);
            line(p, &[(0.3, 0.3), (0.92, 0.92)], c, u, st);
        }
        Icon::Library => {
            for x in [-0.9_f32, -0.35] {
                p.rect_stroke(
                    Rect::from_min_size(pos2(c.x + x * u, c.y - 0.85 * u), vec2(0.4 * u, 1.7 * u)),
                    CornerRadius::same(1),
                    st,
                    egui::StrokeKind::Inside,
                );
            }
            line(p, &[(0.35, -0.8), (0.9, 0.75)], c, u, st);
        }
        Icon::Plus => {
            line(p, &[(-0.8, 0.0), (0.8, 0.0)], c, u, st);
            line(p, &[(0.0, -0.8), (0.0, 0.8)], c, u, st);
        }
        Icon::Folder => {
            line(
                p,
                &[(-0.95, -0.6), (-0.3, -0.6), (-0.05, -0.3), (0.95, -0.3), (0.95, 0.75), (-0.95, 0.75), (-0.95, -0.6)],
                c,
                u,
                st,
            );
        }
        Icon::Speaker => {
            p.rect_stroke(
                Rect::from_center_size(c, vec2(1.25 * u, 1.8 * u)),
                CornerRadius::same(2),
                st,
                egui::StrokeKind::Inside,
            );
            p.circle_stroke(pos2(c.x, c.y + 0.28 * u), 0.32 * u, st);
            p.circle_filled(pos2(c.x, c.y - 0.5 * u), 0.12 * u, color);
        }
        Icon::Gear => {
            for k in 0..8 {
                let a = k as f32 / 8.0 * std::f32::consts::TAU;
                let (sn, cs) = a.sin_cos();
                line(p, &[(cs * 0.55, sn * 0.55), (cs * 0.92, sn * 0.92)], c, u, Stroke::new(st.width * 1.6, color));
            }
            p.circle_stroke(c, 0.58 * u, st);
            p.circle_stroke(c, 0.22 * u, st);
        }
        Icon::Disc => {
            p.circle_stroke(c, 0.92 * u, st);
            p.circle_stroke(c, 0.55 * u, Stroke::new(st.width * 0.7, color.gamma_multiply(0.6)));
            p.circle_filled(c, 0.22 * u, color);
        }
        Icon::Moon => {
            let pts: Vec<Pos2> = (0..=24)
                .map(|i| {
                    let a = (40.0 + 280.0 * i as f32 / 24.0).to_radians();
                    pos2(c.x + a.cos() * 0.85 * u, c.y + a.sin() * 0.85 * u)
                })
                .chain((0..=24).map(|i| {
                    let a = (320.0 - 280.0 * i as f32 / 24.0).to_radians();
                    pos2(c.x + 0.35 * u + a.cos() * 0.62 * u, c.y - 0.15 * u + a.sin() * 0.62 * u)
                }))
                .collect();
            p.add(Shape::line(pts, st));
        }
        Icon::Lyrics => {
            // A microphone: rounded head, cradle, stand.
            let head = Rect::from_center_size(pos2(c.x, c.y - 0.32 * u), vec2(0.62 * u, 1.0 * u));
            p.rect_stroke(head, CornerRadius::same((0.31 * u) as u8), st, egui::StrokeKind::Middle);
            line(p, &[(-0.55, -0.15), (-0.55, 0.05), (-0.3, 0.38), (0.0, 0.45), (0.3, 0.38), (0.55, 0.05), (0.55, -0.15)], c, u, st);
            line(p, &[(0.0, 0.45), (0.0, 0.85)], c, u, st);
            line(p, &[(-0.35, 0.85), (0.35, 0.85)], c, u, st);
        }
        Icon::Download => {
            line(p, &[(0.0, -0.9), (0.0, 0.3)], c, u, st);
            line(p, &[(-0.42, -0.1), (0.0, 0.32), (0.42, -0.1)], c, u, st);
            line(p, &[(-0.85, 0.3), (-0.85, 0.8), (0.85, 0.8), (0.85, 0.3)], c, u, st);
        }
        Icon::Note => {
            p.circle_filled(pos2(c.x - 0.4 * u, c.y + 0.55 * u), 0.4 * u, color);
            line(p, &[(-0.02, 0.5), (-0.02, -0.85), (0.75, -0.55), (0.75, -0.2)], c, u, st);
        }
        Icon::Heart | Icon::HeartFilled => {
            let pts: Vec<Pos2> = (0..48)
                .map(|i| {
                    let t = i as f32 / 48.0 * std::f32::consts::TAU;
                    let x = 16.0 * t.sin().powi(3);
                    let y = 13.0 * t.cos() - 5.0 * (2.0 * t).cos() - 2.0 * (3.0 * t).cos() - (4.0 * t).cos();
                    pos2(c.x + x / 17.0 * u * 1.02, c.y - y / 17.0 * u + 0.05 * u)
                })
                .collect();
            if icon == Icon::HeartFilled {
                // Not strictly convex, so fill via a triangle fan from the center.
                let mut mesh = egui::Mesh::default();
                let uv = egui::epaint::WHITE_UV;
                mesh.vertices.push(egui::epaint::Vertex { pos: c, uv, color });
                for p0 in &pts {
                    mesh.vertices.push(egui::epaint::Vertex { pos: *p0, uv, color });
                }
                let n = pts.len() as u32;
                for i in 0..n {
                    mesh.add_triangle(0, 1 + i, 1 + (i + 1) % n);
                }
                p.add(Shape::mesh(mesh));
            } else {
                let mut closed = pts.clone();
                closed.push(pts[0]);
                p.add(Shape::line(closed, st));
            }
        }
    }
}

/// What an icon button does, for screen readers and accessibility tools.
fn icon_label(icon: Icon) -> &'static str {
    match icon {
        Icon::Play => "Play",
        Icon::Pause => "Pause",
        Icon::Prev => "Previous",
        Icon::Next => "Next",
        Icon::Shuffle => "Shuffle",
        Icon::Repeat | Icon::RepeatOne => "Repeat",
        Icon::Volume | Icon::Mute => "Mute",
        Icon::List => "Queue",
        Icon::Home => "Home",
        Icon::Search => "Search",
        Icon::Library => "Library",
        Icon::Heart | Icon::HeartFilled => "Like",
        Icon::Plus => "Add",
        Icon::Folder => "Folder",
        Icon::Note => "Song",
        Icon::Speaker => "Sound output",
        Icon::Gear => "Settings",
        Icon::Disc => "Now playing",
        Icon::Moon => "Sleep timer",
        Icon::Download => "Download",
        Icon::Lyrics => "Lyrics",
    }
}

/// Round-ish icon button. `active` tints it gold (toggles like shuffle).
pub fn icon_button(ui: &mut Ui, icon: Icon, box_size: f32, icon_size: f32, active: bool) -> Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(box_size, box_size), Sense::click());
    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, ui.is_enabled(), active, icon_label(icon)));
    let color = if icon == Icon::HeartFilled {
        ACCENT()
    } else if active {
        GOLD()
    } else if resp.hovered() {
        TEXT()
    } else {
        MUTED()
    };
    paint_icon(ui.painter(), icon, rect.center(), icon_size, color);
    resp
}

/// The big circular play/pause button.
pub fn play_button(ui: &mut Ui, playing: bool, d: f32) -> Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(d, d), Sense::click());
    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), if playing { "Pause" } else { "Play" }));
    let r = d * 0.5 * if resp.hovered() { 1.07 } else { 1.0 };
    ui.painter().circle_filled(rect.center(), r, TEXT());
    let icon = if playing { Icon::Pause } else { Icon::Play };
    let nudge = if playing { 0.0 } else { d * 0.03 };
    paint_icon(ui.painter(), icon, rect.center() + vec2(nudge, 0.0), d * 0.40, BG());
    resp
}

/// Pill button with a text label. Returns its response.
pub fn pill_button(ui: &mut Ui, label: &str, filled: bool) -> Response {
    let font = FontId::proportional(15.0);
    let color = if filled { ON_ACCENT() } else { TEXT() };
    let galley = ui.painter().layout_no_wrap(label.to_owned(), font, color);
    let size = galley.size() + vec2(36.0, 18.0);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    // Name it for screen readers and accessibility tools.
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), label));
    let round = CornerRadius::same((size.y * 0.5) as u8);
    if filled {
        let bg = if resp.hovered() { ACCENT_HOVER() } else { ACCENT() };
        ui.painter().rect_filled(rect, round, bg);
    } else {
        let stroke = Stroke::new(1.3, if resp.hovered() { TEXT() } else { MUTED() });
        ui.painter().rect_stroke(rect, round, stroke, egui::StrokeKind::Inside);
    }
    ui.painter().galley(rect.center() - galley.size() * 0.5, galley, color);
    resp
}

/// Thin seek/volume bar. Returns the new 0..1 value while the user interacts.
pub fn seek_bar(ui: &mut Ui, frac: f32, width: f32) -> Option<f32> {
    let (rect, resp) = ui.allocate_exact_size(vec2(width, 18.0), Sense::click_and_drag());
    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    let active = resp.hovered() || resp.dragged();

    let track = Rect::from_center_size(rect.center(), vec2(rect.width(), 4.0));
    ui.painter().rect_filled(track, CornerRadius::same(2), RAISED().gamma_multiply(1.5));
    let fill_x = track.left() + track.width() * frac.clamp(0.0, 1.0);
    let filled = Rect::from_min_max(track.left_top(), pos2(fill_x, track.bottom()));
    ui.painter().rect_filled(filled, CornerRadius::same(2), if active { ACCENT() } else { TEXT() });
    if active {
        ui.painter().circle_filled(pos2(fill_x, track.center().y), 6.0, TEXT());
    }

    if resp.clicked() || resp.dragged() {
        let pos = resp.interact_pointer_pos()?;
        return Some(((pos.x - track.left()) / track.width()).clamp(0.0, 1.0));
    }
    None
}

/// Lay out single-line text, truncating with an ellipsis at `max_w`.
pub fn truncated(painter: &Painter, text: &str, font: FontId, color: Color32, max_w: f32) -> Arc<Galley> {
    let mut job = LayoutJob::simple(text.to_owned(), font, color, max_w.max(8.0));
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    painter.layout_job(job)
}

/// Paint truncated text with its top-left at `pos`; returns the galley's height.
pub fn text_at(painter: &Painter, pos: Pos2, text: &str, font: FontId, color: Color32, max_w: f32) -> f32 {
    let g = truncated(painter, text, font, color, max_w);
    let h = g.size().y;
    painter.galley(pos, g, color);
    h
}
