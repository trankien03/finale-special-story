//! The Lyrics page: time-synced lyrics scroll along with the song and the
//! line being sung fills in, karaoke style. Click a line to jump there.
//! Also the karaoke painting shared with the Now playing display.

use std::sync::Arc;
use std::time::{Duration, Instant};

use egui::{
    Align, Color32, FontId, Frame, Galley, Margin, Painter, Pos2, Rect, RichText, ScrollArea, Sense, Ui, pos2,
    text::LayoutJob, vec2,
};

use super::widgets::pill_button;
use crate::app::{FinaleApp, LyricsStatus};
use crate::theme::*;

/// After you scroll the lyrics yourself, they stop following the song for a while.
const FOLLOW_PAUSE: Duration = Duration::from_secs(5);

/// Lay out `text` centered, wrapped at `width`.
pub fn centered_galley(painter: &Painter, text: &str, size: f32, width: f32, color: Color32) -> Arc<Galley> {
    let mut job = LayoutJob::simple(text.to_owned(), FontId::proportional(size), color, width);
    job.halign = Align::Center;
    painter.layout_job(job)
}

/// Paint `galley` at `pos` in `base`, then the part already sung (`progress`
/// 0..1 of its letters) over it in `fill`: karaoke.
pub fn paint_karaoke(p: &Painter, galley: &Arc<Galley>, pos: Pos2, progress: f32, base: Color32, fill: Color32) {
    p.galley_with_override_text_color(pos, galley.clone(), base);
    let total: usize = galley.rows.iter().map(|r| r.row.glyphs.len()).sum();
    let mut left = total as f32 * progress.clamp(0.0, 1.0);
    for placed in &galley.rows {
        if left <= 0.0 {
            break;
        }
        let glyphs = &placed.row.glyphs;
        let row = placed.rect().translate(pos.to_vec2());
        let x_end = if left >= glyphs.len() as f32 {
            row.right() + 2.0
        } else {
            let k = left.floor() as usize;
            let g = &glyphs[k];
            pos.x + placed.pos.x + g.pos.x + g.advance_width * (left - k as f32)
        };
        let clip = Rect::from_min_max(pos2(row.left() - 4.0, row.top() - 3.0), pos2(x_end, row.bottom() + 3.0));
        p.with_clip_rect(clip.intersect(p.clip_rect())).galley_with_override_text_color(pos, galley.clone(), fill);
        left -= glyphs.len() as f32;
    }
}

impl FinaleApp {
    pub fn lyrics_view(&mut self, ui: &mut Ui) {
        let mut seek: Option<f32> = None;
        let mut search_again = false;

        Frame::new().inner_margin(Margin { left: 32, right: 32, top: 28, bottom: 8 }).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("Lyrics").size(34.0).color(TEXT()));
                if let Some(id) = self.player.current() {
                    let t = &self.lib.tracks[id];
                    ui.add_space(14.0);
                    ui.vertical(|ui| {
                        ui.add_space(6.0);
                        ui.label(RichText::new(&t.title).size(16.0).color(TEXT()));
                        ui.label(RichText::new(&t.artist).size(13.0).color(MUTED()));
                    });
                }
                ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                    if self.player.current().is_some() && pill_button(ui, "Search again", false).clicked() {
                        search_again = true;
                    }
                    if let LyricsStatus::Found(l) = &self.lyrics {
                        let mut note = format!("Lyrics {}", l.source.label());
                        if !l.synced {
                            note.push_str("  \u{00B7}  not time-synced");
                        }
                        ui.label(RichText::new(note).size(12.0).color(MUTED()));
                    }
                });
            });
        });

        if self.player.current().is_none() {
            message(ui, "Play a song to see its lyrics.", "");
            return;
        }
        match self.lyrics.clone() {
            LyricsStatus::Idle | LyricsStatus::Loading => {
                ui.vertical_centered(|ui| {
                    ui.add_space(60.0);
                    ui.add(egui::Spinner::new().size(24.0));
                    ui.label(RichText::new("Looking for lyrics\u{2026}").size(15.0).color(MUTED()));
                });
            }
            LyricsStatus::None => {
                let tip = if self.lyrics_settings.online {
                    "Tip: put a .lrc file with the same name next to the song to use your own lyrics."
                } else {
                    "Looking online is off (Settings \u{203A} Lyrics). A .lrc file with the same name next to the song works too."
                };
                message(ui, "No lyrics found for this song.", tip);
            }
            LyricsStatus::Failed(e) => message(ui, "Couldn't look for lyrics.", &e),
            LyricsStatus::Found(l) if !l.synced => {
                ScrollArea::vertical().id_salt("plain_lyrics").auto_shrink([false, false]).show(ui, |ui| {
                    ui.vertical_centered(|ui| {
                        ui.add_space(12.0);
                        for line in &l.lines {
                            ui.label(RichText::new(&line.text).size(19.0).color(TEXT()));
                            ui.add_space(4.0);
                        }
                        ui.add_space(40.0);
                    });
                });
            }
            LyricsStatus::Found(l) => {
                let t = self.player.elapsed;
                let current = l.current(t);
                let width = (ui.available_width() - 80.0).clamp(200.0, 900.0);
                let viewport_h = ui.available_height();
                // Scrolling by hand pauses following the song.
                if ui.rect_contains_pointer(ui.max_rect()) && ui.input(|i| i.smooth_scroll_delta.y != 0.0) {
                    self.lyrics_follow_paused = Some(Instant::now());
                }
                let following = self.lyrics_follow_paused.is_none_or(|p| p.elapsed() > FOLLOW_PAUSE);
                let line_changed = self.lyrics_line != current;
                ScrollArea::vertical().id_salt("synced_lyrics").auto_shrink([false, false]).show(ui, |ui| {
                    ui.vertical_centered(|ui| {
                        // Room so the first and last lines can sit in the middle.
                        ui.add_space(viewport_h * 0.35);
                        for (i, line) in l.lines.iter().enumerate() {
                            let is_current = Some(i) == current;
                            let past = current.is_some_and(|c| i < c);
                            let size = if is_current { 30.0 } else { 22.0 };
                            let text = if line.text.is_empty() { "\u{266A}" } else { line.text.as_str() };
                            let painter = ui.painter().clone();
                            let g = centered_galley(&painter, text, size, width, MUTED());
                            let (rect, resp) = ui.allocate_exact_size(vec2(width, g.size().y + 14.0), Sense::click());
                            let pos = pos2(rect.center().x, rect.top() + 7.0);
                            if is_current {
                                let progress = l.progress(i, t);
                                paint_karaoke(&painter, &g, pos, progress, TEXT().gamma_multiply(0.55), GOLD());
                                if line_changed && following {
                                    ui.scroll_to_rect(rect, Some(Align::Center));
                                }
                            } else {
                                let color = if past { MUTED().gamma_multiply(0.55) } else { MUTED() };
                                let color = if resp.hovered() { TEXT() } else { color };
                                painter.galley_with_override_text_color(pos, g, color);
                            }
                            if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                                seek = Some(line.time);
                            }
                        }
                        ui.add_space(viewport_h * 0.5);
                    });
                });
                if following {
                    self.lyrics_line = current;
                }
            }
        }

        if let Some(s) = seek {
            self.player.seek(s.min(self.current_duration()));
            self.lyrics_follow_paused = None;
            self.lyrics_line = None;
        }
        if search_again {
            self.reload_lyrics();
        }
    }
}

fn message(ui: &mut Ui, title: &str, detail: &str) {
    ui.vertical_centered(|ui| {
        ui.add_space(60.0);
        ui.label(RichText::new(title).size(20.0).color(TEXT()));
        if !detail.is_empty() {
            ui.add_space(4.0);
            ui.label(RichText::new(detail).size(13.5).color(MUTED()));
        }
    });
}
