//! The shared song table used by album, playlist, liked, artist, queue,
//! search and home views. Right-clicking a song opens its menu.

use egui::{Align2, CornerRadius, CursorIcon, FontId, Rect, Sense, Stroke, Ui, pos2, vec2};

use super::widgets::{Icon, paint_icon, text_at};
use crate::app::{FinaleApp, TrackAction};
use crate::art;
use crate::data::fmt_time;
use crate::theme::*;

const ROW_H: f32 = 54.0;

/// Where a song list is shown; changes what clicks and the menu do.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ListMode {
    Normal,
    /// One of your playlists: the menu can take songs out of it.
    MyPlaylist(usize),
    /// The queue: row `n` is queue position `first + n`. Clicking jumps there.
    Queue { first: usize },
}

/// What the right-click menu needs to know about the row.
struct RowInfo {
    id: usize,
    n: usize,
    liked: bool,
    artist: String,
    album: usize,
    demo: bool,
}

impl FinaleApp {
    /// `ids` must not borrow from `self` (callers pass an owned Vec).
    pub fn track_list(&mut self, ui: &mut Ui, ids: &[usize], show_album: bool, show_cover: bool) {
        self.track_list_in(ui, ids, show_album, show_cover, ListMode::Normal);
    }

    pub fn track_list_in(&mut self, ui: &mut Ui, ids: &[usize], show_album: bool, show_cover: bool, mode: ListMode) {
        let width = ui.available_width();

        // Column header.
        let (hdr, _) = ui.allocate_exact_size(vec2(width, 30.0), egui::Sense::hover());
        {
            let p = ui.painter();
            let f = FontId::proportional(11.5);
            p.text(pos2(hdr.left() + 30.0, hdr.center().y), Align2::CENTER_CENTER, "#", f.clone(), MUTED());
            p.text(pos2(hdr.left() + 60.0, hdr.center().y), Align2::LEFT_CENTER, "TITLE", f.clone(), MUTED());
            if show_album {
                let ax = album_x(hdr);
                p.text(pos2(ax, hdr.center().y), Align2::LEFT_CENTER, "ALBUM", f.clone(), MUTED());
            }
            p.text(pos2(hdr.right() - 14.0, hdr.center().y), Align2::RIGHT_CENTER, "TIME", f, MUTED());
            p.hline(hdr.x_range(), hdr.bottom(), Stroke::new(1.0, LINE()));
        }

        let current = self.player.current();
        let playing = self.player.playing;
        let time = ui.input(|i| i.time) as f32;

        let mut play_at: Option<usize> = None;
        let mut like: Option<usize> = None;
        let mut action: Option<TrackAction> = None;
        let playlist_names: Vec<String> = self.playlists.iter().map(|p| p.name.clone()).collect();
        let queue_len = self.player.queue.len();

        // Only rows near the visible area are built, so a library with
        // thousands of songs scrolls as smoothly as a short album.
        let stride = ROW_H + ui.spacing().item_spacing.y;
        let top = ui.cursor().top();
        let clip = ui.clip_rect();
        let first = (((clip.top() - top) / stride).floor().max(0.0) as usize).min(ids.len());
        let last = (((clip.bottom() - top) / stride).ceil().max(0.0) as usize + 1).min(ids.len());
        if first > 0 {
            ui.add_space(first as f32 * stride);
        }

        for n in first..last {
            let id = ids[n];
            let (title, artist, album_i, secs) = {
                let t = &self.lib.tracks[id];
                (t.title.clone(), t.artist.clone(), t.album, t.secs)
            };
            let album_title = self.lib.albums[album_i].title.clone();
            let cover_art = self.lib.track_cover(id);
            let is_current = match mode {
                // In the queue the same song can appear twice: only the playing slot counts.
                ListMode::Queue { first } => first + n == self.player.pos,
                _ => current == Some(id),
            };
            let liked = self.liked.contains(&id);

            let (rect, resp) = ui.allocate_exact_size(vec2(width, ROW_H), Sense::click());
            let hovered = ui.rect_contains_pointer(rect);

            // Overlapping hit areas: created after the row so they win the pointer.
            let num_rect = Rect::from_min_size(rect.min, vec2(60.0, ROW_H));
            let heart_c = pos2(rect.right() - 14.0 - 52.0 - 10.0 - 14.0, rect.center().y);
            let heart_rect = Rect::from_center_size(heart_c, vec2(30.0, 30.0));
            let num_resp = ui
                .interact(num_rect, resp.id.with("num"), Sense::click())
                .on_hover_cursor(CursorIcon::PointingHand);
            let heart_resp = ui
                .interact(heart_rect, resp.id.with("heart"), Sense::click())
                .on_hover_cursor(CursorIcon::PointingHand);

            // Title/artist column; the artist name links to the artist's page.
            let x = rect.left() + 60.0 + if show_cover { 52.0 } else { 0.0 };
            let right_limit = if show_album { album_x(rect) - 16.0 } else { heart_rect.left() - 16.0 };
            let max_w = right_limit - x;
            let artist_w = ui
                .painter()
                .layout_no_wrap(artist.clone(), FontId::proportional(12.5), MUTED())
                .size()
                .x
                .min(max_w.max(0.0));
            let artist_rect = Rect::from_min_size(pos2(x, rect.center().y + 3.0), vec2(artist_w, 16.0));
            let artist_resp = ui
                .interact(artist_rect, resp.id.with("artist"), Sense::click())
                .on_hover_cursor(CursorIcon::PointingHand);
            if artist_resp.clicked() {
                action = Some(TrackAction::GoToArtist(artist.clone()));
            }

            if resp.double_clicked() || num_resp.clicked() {
                play_at = Some(n);
            }
            if heart_resp.clicked() {
                like = Some(id);
            }

            let info = RowInfo { id, n, liked, artist: artist.clone(), album: album_i, demo: self.lib.is_demo };
            for r in [&resp, &num_resp, &artist_resp, &heart_resp] {
                r.context_menu(|ui| {
                    if let Some(a) = row_menu(ui, &info, mode, &playlist_names, queue_len) {
                        action = Some(a);
                    }
                });
            }
            let menu_open = resp.context_menu_opened()
                || num_resp.context_menu_opened()
                || artist_resp.context_menu_opened()
                || heart_resp.context_menu_opened();

            let p = ui.painter();
            if hovered || menu_open {
                p.rect_filled(rect.shrink2(vec2(0.0, 1.0)), CornerRadius::same(8), SURFACE());
            }

            // Index / play indicator.
            let nc = pos2(rect.left() + 30.0, rect.center().y);
            if is_current && playing && !hovered {
                // Keep the bars moving only while they're on screen.
                if ui.is_rect_visible(rect) {
                    ui.ctx().request_repaint_after(std::time::Duration::from_millis(80));
                }
                for k in 0..3 {
                    let ph = time * (5.0 + k as f32 * 1.7) + k as f32 * 1.3;
                    let h = 4.0 + 10.0 * (0.5 + 0.5 * ph.sin());
                    let x = nc.x - 6.0 + k as f32 * 6.0;
                    p.rect_filled(
                        Rect::from_min_max(pos2(x - 1.5, nc.y + 7.0 - h), pos2(x + 1.5, nc.y + 7.0)),
                        CornerRadius::same(1),
                        ACCENT(),
                    );
                }
            } else if hovered {
                let icon = if is_current && playing { Icon::Pause } else { Icon::Play };
                paint_icon(p, icon, nc, 15.0, TEXT());
            } else {
                let color = if is_current { ACCENT() } else { MUTED() };
                p.text(nc, Align2::CENTER_CENTER, format!("{}", n + 1), FontId::proportional(14.0), color);
            }

            // Cover + title/artist.
            if show_cover {
                let cover = Rect::from_min_size(pos2(rect.left() + 60.0, rect.center().y - 20.0), vec2(40.0, 40.0));
                art::paint(p, cover, cover_art);
            }
            let title_color = if is_current { GOLD() } else { TEXT() };
            text_at(p, pos2(x, rect.center().y - 19.0), &title, FontId::proportional(15.0), title_color, max_w);
            let artist_color = if artist_resp.hovered() { TEXT() } else { MUTED() };
            text_at(p, pos2(x, rect.center().y + 3.0), &artist, FontId::proportional(12.5), artist_color, max_w);
            if artist_resp.hovered() {
                p.hline(artist_rect.x_range(), artist_rect.top() + 15.5, Stroke::new(1.0, TEXT()));
            }

            if show_album {
                let ax = album_x(rect);
                let aw = heart_rect.left() - 16.0 - ax;
                let col = if hovered { TEXT() } else { MUTED() };
                let g = super::widgets::truncated(p, &album_title, FontId::proportional(13.5), col, aw);
                p.galley(pos2(ax, rect.center().y - g.size().y * 0.5), g, col);
            }

            // Heart: always visible when liked, otherwise only on hover.
            if liked || hovered {
                let (icon, color) = if liked {
                    (Icon::HeartFilled, ACCENT())
                } else if heart_resp.hovered() {
                    (Icon::Heart, TEXT())
                } else {
                    (Icon::Heart, MUTED())
                };
                paint_icon(p, icon, heart_c, 16.0, color);
            }

            p.text(
                pos2(rect.right() - 14.0, rect.center().y),
                Align2::RIGHT_CENTER,
                fmt_time(secs as f32),
                FontId::proportional(13.5),
                if hovered { TEXT() } else { MUTED() },
            );
        }

        if last < ids.len() {
            ui.add_space((ids.len() - last) as f32 * stride);
        }

        if let Some(n) = play_at {
            match mode {
                ListMode::Queue { first } if first + n == self.player.pos => self.player.toggle(),
                ListMode::Queue { first } => self.player.jump_to(first + n),
                // Clicking the row that's already current toggles pause instead of restarting.
                _ if current == Some(ids[n]) => self.player.toggle(),
                _ => self.player.play_list(ids.to_vec(), n),
            }
        }
        if let Some(id) = like {
            self.toggle_like(id);
        }
        if let Some(a) = action {
            self.apply_action(a);
        }
    }
}

/// The right-click menu of one song.
fn row_menu(ui: &mut Ui, r: &RowInfo, mode: ListMode, playlists: &[String], queue_len: usize) -> Option<TrackAction> {
    let mut out = None;
    let mut item = |ui: &mut Ui, label: &str, a: TrackAction| {
        if ui.button(label).clicked() {
            out = Some(a);
            ui.close();
        }
    };
    ui.set_min_width(210.0);

    if let ListMode::Queue { first } = mode {
        let pos = first + r.n;
        item(ui, "Remove from queue", TrackAction::RemoveFromQueue(pos));
        if pos > first {
            item(ui, "Move up", TrackAction::MoveInQueue { from: pos, to: pos - 1 });
        }
        if pos + 1 < queue_len {
            item(ui, "Move down", TrackAction::MoveInQueue { from: pos, to: pos + 1 });
        }
    } else {
        item(ui, "Play next", TrackAction::PlayNext(vec![r.id]));
        item(ui, "Add to queue", TrackAction::AddToQueue(vec![r.id]));
    }
    ui.separator();

    ui.menu_button("Add to playlist", |ui| {
        ui.set_min_width(180.0);
        item(ui, "New playlist\u{2026}", TrackAction::NewPlaylistWith(vec![r.id]));
        if !playlists.is_empty() {
            ui.separator();
        }
        for (i, name) in playlists.iter().enumerate() {
            item(ui, name, TrackAction::AddToPlaylist(i, vec![r.id]));
        }
    });
    if let ListMode::MyPlaylist(p) = mode {
        item(ui, "Remove from this playlist", TrackAction::RemoveFromPlaylist { playlist: p, id: r.id });
    }
    let like = if r.liked { "Remove from Liked Songs" } else { "Add to Liked Songs" };
    item(ui, like, TrackAction::ToggleLike(r.id));
    ui.separator();
    item(ui, "Go to artist", TrackAction::GoToArtist(r.artist.clone()));
    item(ui, "Go to album", TrackAction::GoToAlbum(r.album));
    ui.separator();
    item(ui, "Edit details\u{2026}", TrackAction::Edit(r.id));
    let remove = if r.demo { "Remove from library" } else { "Remove from library (keeps the file)" };
    item(ui, remove, TrackAction::RemoveFromLibrary(r.id));
    out
}

/// Left edge of the album column, derived from the row width.
fn album_x(rect: Rect) -> f32 {
    let aw = (rect.width() * 0.26).clamp(140.0, 280.0);
    rect.right() - 14.0 - 52.0 - 10.0 - 30.0 - 16.0 - aw
}
