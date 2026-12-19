//! The shared song table used by album, playlist, liked, artist, queue,
//! search and home views.
//!
//! Click a song to select it, Ctrl+click to add or remove one, Shift+click
//! for a range, Ctrl+A for all; double-click (or click its number) to play.
//! Right-click opens the menu for the song, or for all selected songs. In
//! the queue and your playlists, drag songs to reorder them.

use std::collections::BTreeSet;
use std::hash::{Hash, Hasher};

use egui::{Align2, CornerRadius, CursorIcon, FontId, Key, Modifiers, Rect, Sense, Stroke, Ui, pos2, vec2};

use super::widgets::{Icon, paint_icon, text_at};
use crate::app::{FinaleApp, TrackAction};
use crate::art;
use crate::data::{fmt_time, split_artists};
use crate::theme::*;

const ROW_H: f32 = 54.0;

/// Where a song list is shown; changes what clicks and the menu do.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub enum ListMode {
    Normal,
    /// One of your playlists: the menu can take songs out of it, and songs
    /// can be dragged into a new order.
    MyPlaylist(usize),
    /// The queue: row `n` is queue position `first + n`. Clicking jumps
    /// there, and songs can be dragged into a new order.
    Queue { first: usize },
}

impl ListMode {
    fn reorderable(self) -> bool {
        !matches!(self, ListMode::Normal)
    }
}

/// The songs selected in one song list, by row (the queue can hold the same
/// song twice). Selecting in another list starts afresh.
#[derive(Default)]
pub struct Selection {
    /// Which list: its kind and songs.
    list: u64,
    rows: BTreeSet<usize>,
    /// Where Shift+click ranges start.
    anchor: Option<usize>,
    /// Rows being dragged to a new place.
    dragging: Option<Vec<usize>>,
}

impl Selection {
    fn only(list: u64, n: usize) -> Self {
        Selection { list, rows: BTreeSet::from([n]), anchor: Some(n), dragging: None }
    }
}

fn list_key(ids: &[usize], mode: ListMode) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    ids.hash(&mut h);
    mode.hash(&mut h);
    h.finish()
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

/// What a menu asked for.
#[derive(Default)]
struct MenuOut {
    action: Option<TrackAction>,
    select_all: bool,
    clear: bool,
}

impl FinaleApp {
    /// `ids` must not borrow from `self` (callers pass an owned Vec).
    pub fn track_list(&mut self, ui: &mut Ui, ids: &[usize], show_album: bool, show_cover: bool) {
        self.track_list_in(ui, ids, show_album, show_cover, ListMode::Normal);
    }

    pub fn track_list_in(&mut self, ui: &mut Ui, ids: &[usize], show_album: bool, show_cover: bool, mode: ListMode) {
        let width = ui.available_width();
        let key = list_key(ids, mode);
        let active = self.selection.list == key;
        let selected: BTreeSet<usize> = if active { self.selection.rows.clone() } else { BTreeSet::new() };
        let dragging: Option<Vec<usize>> = if active { self.selection.dragging.clone() } else { None };

        // Column header (and how many songs are selected).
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
            if selected.len() > 1 {
                let hint = if mode.reorderable() {
                    format!("{} selected  \u{00B7}  right-click for options, drag to move, Esc to clear", selected.len())
                } else {
                    format!("{} selected  \u{00B7}  right-click for options, Esc to clear", selected.len())
                };
                p.text(pos2(hdr.left() + 120.0, hdr.center().y), Align2::LEFT_CENTER, hint, f.clone(), GOLD());
            }
            p.text(pos2(hdr.right() - 14.0, hdr.center().y), Align2::RIGHT_CENTER, "TIME", f, MUTED());
            p.hline(hdr.x_range(), hdr.bottom(), Stroke::new(1.0, LINE()));
        }

        let current = self.player.current();
        let playing = self.player.playing;
        let time = ui.input(|i| i.time) as f32;

        let mut play_at: Option<usize> = None;
        let mut like: Option<usize> = None;
        let mut menu = MenuOut::default();
        let mut click: Option<(usize, Modifiers)> = None;
        let mut right_click: Option<usize> = None;
        let mut drag_start: Option<usize> = None;
        let playlist_names: Vec<String> = self.playlists.iter().map(|p| p.name.clone()).collect();
        let queue_len = self.player.queue.len();
        // The selected songs (and their queue positions), for the menu.
        let sel_ids: Vec<usize> = selected.iter().filter_map(|&r| ids.get(r).copied()).collect();
        let sel_positions: Vec<usize> = match mode {
            ListMode::Queue { first } => selected.iter().map(|&r| first + r).collect(),
            _ => Vec::new(),
        };
        let all_liked = !sel_ids.is_empty() && sel_ids.iter().all(|id| self.liked.contains(id));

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
            let is_selected = selected.contains(&n);

            let sense = if mode.reorderable() { Sense::click_and_drag() } else { Sense::click() };
            let (rect, resp) = ui.allocate_exact_size(vec2(width, ROW_H), sense);
            let hovered = ui.rect_contains_pointer(rect) && dragging.is_none();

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
                // Several singers: their first; the menu lists each.
                let first_artist = split_artists(&artist).into_iter().next().unwrap_or_else(|| artist.clone());
                menu.action = Some(TrackAction::GoToArtist(first_artist));
            }

            if resp.double_clicked() || num_resp.clicked() {
                play_at = Some(n);
            } else if resp.clicked() {
                click = Some((n, ui.input(|i| i.modifiers)));
            }
            if heart_resp.clicked() {
                like = Some(id);
            }
            if resp.drag_started() {
                drag_start = Some(n);
            }
            if [&resp, &num_resp, &artist_resp, &heart_resp].iter().any(|r| r.secondary_clicked()) {
                right_click = Some(n);
            }

            // Right-click on one of several selected songs: the menu is for all of them.
            let multi = is_selected && selected.len() > 1;
            let info = RowInfo { id, n, liked, artist: artist.clone(), album: album_i, demo: self.lib.is_demo };
            for r in [&resp, &num_resp, &artist_resp, &heart_resp] {
                r.context_menu(|ui| {
                    let out = if multi {
                        multi_menu(ui, &sel_ids, &sel_positions, mode, &playlist_names, all_liked, self.lib.is_demo)
                    } else {
                        row_menu(ui, &info, mode, &playlist_names, queue_len)
                    };
                    if out.action.is_some() || out.select_all || out.clear {
                        menu = out;
                    }
                });
            }
            let menu_open = resp.context_menu_opened()
                || num_resp.context_menu_opened()
                || artist_resp.context_menu_opened()
                || heart_resp.context_menu_opened();

            let p = ui.painter();
            let being_dragged = dragging.as_ref().is_some_and(|d| d.contains(&n));
            if is_selected {
                p.rect_filled(rect.shrink2(vec2(0.0, 1.0)), CornerRadius::same(8), ACCENT().gamma_multiply(0.16));
                p.rect_filled(
                    Rect::from_min_size(pos2(rect.left(), rect.top() + 12.0), vec2(3.0, ROW_H - 24.0)),
                    CornerRadius::same(2),
                    ACCENT(),
                );
            } else if hovered || menu_open {
                p.rect_filled(rect.shrink2(vec2(0.0, 1.0)), CornerRadius::same(8), SURFACE());
            }
            let fade = if being_dragged { 0.45 } else { 1.0 };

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
                p.text(nc, Align2::CENTER_CENTER, format!("{}", n + 1), FontId::proportional(14.0), color.gamma_multiply(fade));
            }

            // Cover + title/artist.
            if show_cover {
                let cover = Rect::from_min_size(pos2(rect.left() + 60.0, rect.center().y - 20.0), vec2(40.0, 40.0));
                art::paint(p, cover, cover_art);
            }
            let title_color = if is_current { GOLD() } else { TEXT() };
            text_at(p, pos2(x, rect.center().y - 19.0), &title, FontId::proportional(15.0), title_color.gamma_multiply(fade), max_w);
            let artist_color = if artist_resp.hovered() { TEXT() } else { MUTED() };
            text_at(p, pos2(x, rect.center().y + 3.0), &artist, FontId::proportional(12.5), artist_color.gamma_multiply(fade), max_w);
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

        // ---- Dragging to a new place (queue, playlists) ----------------------------
        if let Some(n) = drag_start {
            if !(active && selected.contains(&n)) {
                self.selection = Selection::only(key, n);
            }
            self.selection.dragging = Some(self.selection.rows.iter().copied().collect());
        }
        if let Some(rows) = self.selection.dragging.clone().filter(|_| self.selection.list == key) {
            let (pointer, down) = ui.input(|i| (i.pointer.latest_pos(), i.pointer.primary_down()));
            if let Some(pos) = pointer {
                // The gap between rows nearest the pointer.
                let gap = (((pos.y - top) / stride) + 0.5).floor().clamp(0.0, ids.len() as f32) as usize;
                if down {
                    let y = top + gap as f32 * stride - ui.spacing().item_spacing.y * 0.5;
                    let p = ui.painter();
                    p.hline((clip.left() + 8.0)..=(clip.right() - 8.0), y, Stroke::new(2.5, ACCENT()));
                    p.circle_filled(pos2(clip.left() + 8.0, y), 4.0, ACCENT());
                    let label = if rows.len() == 1 { "Move here".to_owned() } else { format!("Move {} songs here", rows.len()) };
                    p.text(pos + vec2(16.0, -10.0), Align2::LEFT_BOTTOM, label, FontId::proportional(12.5), GOLD());
                    // Scroll when dragging near the top or bottom edge.
                    let edge = 48.0;
                    if pos.y < clip.top() + edge {
                        ui.scroll_with_delta(vec2(0.0, 10.0));
                    } else if pos.y > clip.bottom() - edge {
                        ui.scroll_with_delta(vec2(0.0, -10.0));
                    }
                    ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
                    ui.ctx().request_repaint();
                } else {
                    // Dropped.
                    self.selection.dragging = None;
                    menu.action = match mode {
                        ListMode::Queue { first } => Some(TrackAction::MoveQueueRows {
                            positions: rows.iter().map(|r| first + r).collect(),
                            gap: first + gap,
                        }),
                        ListMode::MyPlaylist(p) => Some(TrackAction::MovePlaylistRows { playlist: p, rows: rows.clone(), gap }),
                        ListMode::Normal => None,
                    };
                    // The moved songs stay selected in their new place.
                    let before = rows.iter().filter(|&&r| r < gap).count();
                    let at = gap - before;
                    self.selection.rows = (at..at + rows.len()).collect();
                    self.selection.anchor = Some(at);
                    // The list changes, so its key does too: keep it ours.
                    self.selection.list = u64::MAX;
                    self.selection_follow = Some(mode);
                }
            } else if !down {
                self.selection.dragging = None;
            }
        }

        // ---- Selecting ---------------------------------------------------------------
        if let Some((n, mods)) = click {
            let sel = &mut self.selection;
            if sel.list != key {
                *sel = Selection { list: key, ..Default::default() };
            }
            if mods.command {
                if !sel.rows.remove(&n) {
                    sel.rows.insert(n);
                }
                sel.anchor = Some(n);
            } else if mods.shift {
                let a = sel.anchor.unwrap_or(n);
                sel.rows = (a.min(n)..=a.max(n)).collect();
            } else {
                *sel = Selection::only(key, n);
            }
        }
        if let Some(n) = right_click {
            if !(self.selection.list == key && self.selection.rows.contains(&n)) {
                self.selection = Selection::only(key, n);
            }
        }
        if let Some(n) = play_at {
            self.selection = Selection::only(key, n);
        }
        // After a drag the list's songs change: the selection follows it.
        if self.selection.list == u64::MAX && self.selection_follow == Some(mode) && menu.action.is_none() {
            self.selection.list = key;
            self.selection_follow = None;
        }

        // Keys for the list you last clicked in (not while a dialog is open).
        let dialog = self.modal.is_some() || self.download_dialog.is_some();
        if self.selection.list == key && !dialog && !ui.ctx().egui_wants_keyboard_input() {
            let (all, esc, del) = ui.input_mut(|i| {
                (
                    i.consume_key(Modifiers::COMMAND, Key::A),
                    i.consume_key(Modifiers::NONE, Key::Escape),
                    i.consume_key(Modifiers::NONE, Key::Delete),
                )
            });
            if all {
                menu.select_all = true;
            }
            if esc {
                menu.clear = true;
            }
            if del && !self.selection.rows.is_empty() {
                let rows: Vec<usize> = self.selection.rows.iter().copied().filter(|&r| r < ids.len()).collect();
                menu.action = match mode {
                    ListMode::Queue { first } => Some(TrackAction::RemoveFromQueue(rows.iter().map(|r| first + r).collect())),
                    ListMode::MyPlaylist(p) => Some(TrackAction::RemoveFromPlaylist { playlist: p, ids: rows.iter().map(|&r| ids[r]).collect() }),
                    ListMode::Normal => None,
                };
                if menu.action.is_some() {
                    menu.clear = true;
                }
            }
        }
        if menu.select_all {
            self.selection = Selection { list: key, rows: (0..ids.len()).collect(), anchor: Some(0), dragging: None };
        }
        if menu.clear {
            self.selection = Selection::default();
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
        if let Some(a) = menu.action {
            let removes = matches!(a, TrackAction::RemoveFromLibrary(_) | TrackAction::RemoveFromPlaylist { .. } | TrackAction::RemoveFromQueue(_));
            self.apply_action(a);
            if removes {
                self.selection = Selection::default();
            }
        }
    }
}

/// The right-click menu of one song.
fn row_menu(ui: &mut Ui, r: &RowInfo, mode: ListMode, playlists: &[String], queue_len: usize) -> MenuOut {
    let mut out = MenuOut::default();
    let mut item = |ui: &mut Ui, label: &str, a: TrackAction| {
        if ui.button(label).clicked() {
            out.action = Some(a);
            ui.close();
        }
    };
    ui.set_min_width(210.0);

    if let ListMode::Queue { first } = mode {
        let pos = first + r.n;
        item(ui, "Remove from queue", TrackAction::RemoveFromQueue(vec![pos]));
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
        item(ui, "Remove from this playlist", TrackAction::RemoveFromPlaylist { playlist: p, ids: vec![r.id] });
    }
    let like = if r.liked { "Remove from Liked Songs" } else { "Add to Liked Songs" };
    item(ui, like, TrackAction::ToggleLike(r.id));
    ui.separator();
    // Several singers: go to any of them.
    let singers = split_artists(&r.artist);
    if singers.len() > 1 {
        ui.menu_button("Go to artist", |ui| {
            for s in singers {
                item(ui, &s, TrackAction::GoToArtist(s.clone()));
            }
        });
    } else {
        item(ui, "Go to artist", TrackAction::GoToArtist(r.artist.clone()));
    }
    item(ui, "Go to album", TrackAction::GoToAlbum(r.album));
    ui.separator();
    item(ui, "Edit details\u{2026}", TrackAction::Edit(r.id));
    let remove = if r.demo { "Remove from library" } else { "Remove from library (keeps the file)" };
    item(ui, remove, TrackAction::RemoveFromLibrary(vec![r.id]));
    ui.separator();
    if ui.button("Select all  (Ctrl+A)").clicked() {
        out.select_all = true;
        ui.close();
    }
    out
}

/// The right-click menu for several selected songs.
fn multi_menu(
    ui: &mut Ui,
    ids: &[usize],
    positions: &[usize],
    mode: ListMode,
    playlists: &[String],
    all_liked: bool,
    demo: bool,
) -> MenuOut {
    let mut out = MenuOut::default();
    let mut item = |ui: &mut Ui, label: &str, a: TrackAction| {
        if ui.button(label).clicked() {
            out.action = Some(a);
            ui.close();
        }
    };
    ui.set_min_width(220.0);
    ui.label(egui::RichText::new(format!("{} songs selected", ids.len())).size(12.0).color(GOLD()));
    ui.separator();
    if let ListMode::Queue { .. } = mode {
        item(ui, "Remove from queue", TrackAction::RemoveFromQueue(positions.to_vec()));
    } else {
        item(ui, "Play next", TrackAction::PlayNext(ids.to_vec()));
        item(ui, "Add to queue", TrackAction::AddToQueue(ids.to_vec()));
    }
    ui.separator();
    ui.menu_button("Add to playlist", |ui| {
        ui.set_min_width(180.0);
        item(ui, "New playlist\u{2026}", TrackAction::NewPlaylistWith(ids.to_vec()));
        if !playlists.is_empty() {
            ui.separator();
        }
        for (i, name) in playlists.iter().enumerate() {
            item(ui, name, TrackAction::AddToPlaylist(i, ids.to_vec()));
        }
    });
    if let ListMode::MyPlaylist(p) = mode {
        item(ui, "Remove from this playlist", TrackAction::RemoveFromPlaylist { playlist: p, ids: ids.to_vec() });
    }
    if all_liked {
        item(ui, "Remove from Liked Songs", TrackAction::SetLiked(ids.to_vec(), false));
    } else {
        item(ui, "Add to Liked Songs", TrackAction::SetLiked(ids.to_vec(), true));
    }
    ui.separator();
    let remove = if demo { "Remove from library".to_owned() } else { format!("Remove {} from library (keeps the files)", ids.len()) };
    item(ui, &remove, TrackAction::RemoveFromLibrary(ids.to_vec()));
    ui.separator();
    if ui.button("Clear selection  (Esc)").clicked() {
        out.clear = true;
        ui.close();
    }
    out
}

/// Left edge of the album column, derived from the row width.
fn album_x(rect: Rect) -> f32 {
    let aw = (rect.width() * 0.26).clamp(140.0, 280.0);
    rect.right() - 14.0 - 52.0 - 10.0 - 30.0 - 16.0 - aw
}
