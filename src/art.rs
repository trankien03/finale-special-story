//! Procedural cover art. Every album/playlist gets a gradient plus one of a
//! few motifs, drawn with plain shapes so the prototype needs no image files.

use egui::{
    Color32, CornerRadius, Mesh, Painter, Pos2, Rect, Shape, Stroke, StrokeKind, ecolor::Hsva,
    epaint::Vertex, pos2, vec2,
};

use crate::theme::{BG, panel};

/// What to draw for a cover: the generated art, or the album's own picture
/// when it has one.
#[derive(Clone, Copy, PartialEq)]
pub struct Cover {
    pub hue: f32,
    pub motif: u8,
    pub tex: Option<egui::TextureId>,
}

impl Cover {
    pub const fn generated(hue: f32, motif: u8) -> Self {
        Self { hue, motif, tex: None }
    }
}

/// Draw a cover into `rect` (a real picture if there is one, else the
/// generated art).
pub fn paint(painter: &Painter, rect: Rect, cover: Cover) {
    match cover.tex {
        Some(tex) => {
            let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
            painter.image(tex, rect, uv, Color32::WHITE);
        }
        None => paint_cover(painter, rect, cover.hue, cover.motif),
    }
}

fn hsv(h: f32, s: f32, v: f32) -> Color32 {
    Color32::from(Hsva::new(h.rem_euclid(1.0), s, v, 1.0))
}

fn quad(painter: &Painter, rect: Rect, tl: Color32, tr: Color32, br: Color32, bl: Color32) {
    let mut m = Mesh::default();
    let uv = egui::epaint::WHITE_UV;
    for (p, c) in [
        (rect.left_top(), tl),
        (rect.right_top(), tr),
        (rect.right_bottom(), br),
        (rect.left_bottom(), bl),
    ] {
        m.vertices.push(Vertex { pos: p, uv, color: c });
    }
    m.add_triangle(0, 1, 2);
    m.add_triangle(0, 2, 3);
    painter.add(Shape::mesh(m));
}

/// Fade the lower part of `rect` into the page background (for hero banners).
pub fn fade_to_bg(painter: &Painter, rect: Rect, frac: f32) {
    let h = rect.height() * frac;
    let r = Rect::from_min_max(pos2(rect.left(), rect.bottom() - h), rect.right_bottom());
    let clear = Color32::from_rgba_unmultiplied(BG().r(), BG().g(), BG().b(), 0);
    quad(painter, r, clear, clear, panel(BG()), panel(BG()));
}

/// Dark gradient over the left part of a banner so overlaid text stays legible.
pub fn scrim_left(painter: &Painter, rect: Rect, frac: f32, alpha: u8) {
    let r = Rect::from_min_size(rect.min, vec2(rect.width() * frac, rect.height()));
    let a = Color32::from_rgba_unmultiplied(BG().r(), BG().g(), BG().b(), alpha);
    let clear = Color32::from_rgba_unmultiplied(BG().r(), BG().g(), BG().b(), 0);
    quad(painter, r, a, clear, clear, a);
}

/// Soft tinted wash used behind album/playlist headers.
pub fn header_wash(painter: &Painter, rect: Rect, hue: f32) {
    let top = hsv(hue, 0.68, 0.50);
    let top2 = hsv(hue + 0.05, 0.70, 0.34);
    quad(painter, rect, panel(top), panel(top2), panel(BG()), panel(BG()));
}

pub fn paint_cover(painter: &Painter, rect: Rect, hue: f32, motif: u8) {
    let p = painter.with_clip_rect(rect);
    let (w, h) = (rect.width(), rect.height());
    let c = rect.center();

    // Base gradient.
    quad(
        &p,
        rect,
        hsv(hue, 0.70, 0.92),
        hsv(hue + 0.05, 0.75, 0.78),
        hsv(hue + 0.09, 0.85, 0.40),
        hsv(hue - 0.04, 0.90, 0.22),
    );

    let white = |a: u8| Color32::from_white_alpha(a);
    let dark = |a: u8| Color32::from_black_alpha(a);

    match motif {
        // Retro sun over a horizon.
        0 => {
            let sun_c = pos2(c.x, rect.top() + h * 0.55);
            let r = (w.min(h * 1.6)) * 0.27;
            p.circle_filled(sun_c, r, hsv(hue + 0.06, 0.25, 1.0));
            for k in 0..4 {
                let y = sun_c.y + r * (0.15 + 0.2 * k as f32);
                let band = Rect::from_min_max(
                    pos2(sun_c.x - r, y),
                    pos2(sun_c.x + r, y + r * (0.03 + 0.03 * k as f32)),
                );
                p.rect_filled(band, 0, hsv(hue + 0.08, 0.85, 0.35));
            }
            let ground = Rect::from_min_max(pos2(rect.left(), rect.top() + h * 0.72), rect.right_bottom());
            p.rect_filled(ground, 0, dark(110));
        }
        // Concentric rings (a record).
        1 => {
            let m = w.min(h);
            for i in 1..=5 {
                p.circle_stroke(c, m * (0.10 + 0.08 * i as f32), Stroke::new(1.3, white(70)));
            }
            p.circle_filled(c, m * 0.09, hsv(hue + 0.1, 0.3, 1.0));
            p.circle_filled(c, m * 0.02, dark(160));
        }
        // Nested arches (a doorway / stage).
        2 => {
            for i in 0..4 {
                let k = 1.0 - 0.2 * i as f32;
                let aw = (w.min(h * 1.3)) * 0.62 * k;
                let ah = h * 0.78 * k;
                let r = Rect::from_min_max(
                    pos2(c.x - aw * 0.5, rect.bottom() - ah),
                    pos2(c.x + aw * 0.5, rect.bottom() + 4.0),
                );
                let cr = (aw * 0.5).min(255.0) as u8;
                let rounding = CornerRadius { nw: cr, ne: cr, sw: 0, se: 0 };
                p.rect_stroke(r, rounding, Stroke::new(1.6, white(95)), StrokeKind::Inside);
            }
        }
        // Stage: curtains and a spotlight.
        _ => {
            p.rect_filled(rect, 0, dark(120));
            let curtain = hsv(hue, 0.90, 0.68);
            let cw = w * 0.26;
            for side in [0.0_f32, 1.0] {
                for k in 0..5 {
                    let sw = cw / 5.0;
                    let x0 = if side == 0.0 {
                        rect.left() + sw * k as f32
                    } else {
                        rect.right() - sw * (k + 1) as f32
                    };
                    let shade = if k % 2 == 0 { 1.0 } else { 0.62 };
                    let col = Color32::from_rgb(
                        (curtain.r() as f32 * shade) as u8,
                        (curtain.g() as f32 * shade) as u8,
                        (curtain.b() as f32 * shade) as u8,
                    );
                    p.rect_filled(
                        Rect::from_min_size(pos2(x0, rect.top()), vec2(sw + 0.5, h * 0.94)),
                        0,
                        col,
                    );
                }
            }
            // Spotlight cone + pool of light on the floor.
            let s = w.min(h * 1.5);
            let floor_y = rect.bottom() - h * 0.14;
            p.add(Shape::convex_polygon(
                vec![
                    pos2(c.x - s * 0.02, rect.top()),
                    pos2(c.x + s * 0.02, rect.top()),
                    pos2(c.x + s * 0.30, floor_y),
                    pos2(c.x - s * 0.30, floor_y),
                ],
                white(34),
                Stroke::NONE,
            ));
            let pool: Vec<Pos2> = (0..40)
                .map(|i| {
                    let a = i as f32 / 40.0 * std::f32::consts::TAU;
                    pos2(c.x + a.cos() * s * 0.30, floor_y + a.sin() * s * 0.055)
                })
                .collect();
            p.add(Shape::convex_polygon(pool, hsv(hue + 0.1, 0.25, 1.0).gamma_multiply(0.85), Stroke::NONE));
            // Stage floor.
            p.rect_filled(
                Rect::from_min_max(pos2(rect.left(), rect.bottom() - h * 0.06), rect.right_bottom()),
                0,
                dark(170),
            );
        }
    }
}
