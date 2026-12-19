use egui::{Color32, CornerRadius, CursorIcon, FontId, Rect, Sense, Ui, pos2, vec2};

use super::widgets::{Icon, paint_icon, text_at};
use crate::art::{self, Cover};
use crate::theme::*;

pub struct CardClicks {
    pub open: bool,
    pub play: bool,
}

/// A square cover with title/subtitle underneath. Hovering reveals a play button.
pub fn cover_card(ui: &mut Ui, size: f32, title: &str, subtitle: &str, cover_art: Cover) -> CardClicks {
    let pad = 12.0;
    let (rect, resp) = ui.allocate_exact_size(vec2(size + pad * 2.0, size + pad * 2.0 + 50.0), Sense::click());
    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    let hovered = ui.rect_contains_pointer(rect);

    let cover = Rect::from_min_size(rect.min + vec2(pad, pad), vec2(size, size));
    let play_c = pos2(cover.right() - 28.0, cover.bottom() - 28.0);
    let play_rect = Rect::from_center_size(play_c, vec2(44.0, 44.0));
    let play_resp = ui
        .interact(play_rect, resp.id.with("play"), Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand);

    let p = ui.painter();
    if hovered {
        p.rect_filled(rect, CornerRadius::same(12), SURFACE());
    }
    // Drop shadow under the cover.
    for i in 0..4 {
        p.rect_filled(
            cover.translate(vec2(0.0, 3.0 + i as f32 * 2.0)).expand(i as f32),
            CornerRadius::same(2),
            Color32::from_black_alpha(26),
        );
    }
    art::paint(p, cover, cover_art);

    let tx = cover.left();
    let max_w = size;
    text_at(p, pos2(tx, cover.bottom() + 11.0), title, FontId::proportional(14.5), TEXT(), max_w);
    text_at(p, pos2(tx, cover.bottom() + 31.0), subtitle, FontId::proportional(12.5), MUTED(), max_w);

    if hovered {
        let r = if play_resp.hovered() { 23.0 } else { 21.0 };
        p.circle_filled(play_c, r, ACCENT());
        paint_icon(p, Icon::Play, play_c + vec2(1.0, 0.0), 18.0, ON_ACCENT());
    }

    CardClicks { open: resp.clicked() && !play_resp.hovered(), play: play_resp.clicked() }
}
