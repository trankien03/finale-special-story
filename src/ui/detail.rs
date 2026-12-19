//! Album, playlist, artist and "Liked Songs" pages share one layout.

use egui::{
    Align, Align2, Color32, CornerRadius, FontId, Frame, Layout, Margin, Rect, ScrollArea, Sense, Ui, UiBuilder, pos2,
    vec2,
};

use super::widgets::{Icon, paint_icon, pill_button, text_at};
use super::tracklist::ListMode;
use crate::app::{FinaleApp, Modal, View};
use crate::art::{self, Cover, header_wash};
use crate::data::fmt_minutes;
use crate::theme::*;

struct Page {
    kind: &'static str,
    title: String,
    meta: String,
    hue: f32,
    cover: Cover,
    ids: Vec<usize>,
    heart_cover: bool,
    is_album: bool,
    /// Index into `FinaleApp::playlists` for your own playlists.
    mine: Option<usize>,
    empty: &'static str,
}

impl FinaleApp {
    fn page(&self) -> Page {
        match self.view {
            View::Album(i) => {
                let a = &self.lib.albums[i];
                Page {
                    kind: "ALBUM",
                    title: a.title.clone(),
                    meta: format!(
                        "{}  ·  {} songs, {}",
                        a.byline("  ·  "),
                        a.tracks.len(),
                        fmt_minutes(self.lib.total_secs(&a.tracks))
                    ),
                    hue: a.hue,
                    cover: a.cover(),
                    ids: a.tracks.clone(),
                    heart_cover: false,
                    is_album: true,
                    mine: None,
                    empty: "Every song of this album was removed from your library.",
                }
            }
            View::MyPlaylist(i) if i < self.playlists.len() => {
                let p = &self.playlists[i];
                // A playlist shows the cover of its first song once it has one.
                let cover = p.ids.first().map(|&t| self.lib.track_cover(t)).unwrap_or(Cover::generated(p.hue, p.motif));
                Page {
                    kind: "PLAYLIST",
                    title: p.name.clone(),
                    meta: format!("Your playlist  ·  {} songs, {}", p.ids.len(), fmt_minutes(self.lib.total_secs(&p.ids))),
                    hue: p.hue,
                    cover,
                    ids: p.ids.clone(),
                    heart_cover: false,
                    is_album: false,
                    mine: Some(i),
                    empty: "Empty for now. Right-click any song and choose \u{201C}Add to playlist\u{201D}.",
                }
            }
            View::Artist => {
                let ids = self.lib.artist_tracks(&self.artist);
                let mut albums: Vec<usize> = ids.iter().map(|&t| self.lib.tracks[t].album).collect();
                albums.dedup();
                let first_album = albums.first().copied();
                let (hue, cover) = match first_album {
                    Some(a) => (self.lib.albums[a].hue, self.lib.albums[a].cover()),
                    None => (0.08, Cover::generated(0.08, 2)),
                };
                let n_albums = albums.len();
                Page {
                    kind: "ARTIST",
                    title: self.artist.clone(),
                    meta: format!(
                        "{} songs  ·  {} {}, {}",
                        ids.len(),
                        n_albums,
                        if n_albums == 1 { "album" } else { "albums" },
                        fmt_minutes(self.lib.total_secs(&ids))
                    ),
                    hue,
                    cover,
                    ids,
                    heart_cover: false,
                    is_album: false,
                    mine: None,
                    empty: "No songs by this artist in your library.",
                }
            }
            View::Playlist(i) => {
                let p = &self.lib.playlists[i];
                Page {
                    kind: "PLAYLIST",
                    title: p.name.clone(),
                    meta: format!(
                        "{}  ·  {} songs, {}",
                        p.blurb,
                        p.tracks.len(),
                        fmt_minutes(self.lib.total_secs(&p.tracks))
                    ),
                    hue: p.hue,
                    cover: Cover::generated(p.hue, p.motif),
                    ids: p.tracks.clone(),
                    heart_cover: false,
                    is_album: false,
                    mine: None,
                    empty: "Nothing here yet.",
                }
            }
            _ => {
                let ids = self.liked_ids();
                Page {
                    kind: "PLAYLIST",
                    title: "Liked Songs".to_owned(),
                    meta: format!("{} songs, {}", ids.len(), fmt_minutes(self.lib.total_secs(&ids))),
                    hue: 0.95,
                    cover: Cover::generated(0.95, 0),
                    ids,
                    heart_cover: true,
                    is_album: false,
                    mine: None,
                    empty: "Nothing here yet. Tap the heart on any song to add it.",
                }
            }
        }
    }

    pub fn detail_view(&mut self, ui: &mut Ui) {
        let page = self.page();
        let mut play: Option<(Vec<usize>, bool)> = None;
        let mut queue = false;
        let mut modal: Option<Modal> = None;

        ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;

            // Header with a tinted wash.
            let (_, hdr) = ui.allocate_space(vec2(ui.available_width(), 300.0));
            let p = ui.painter();
            header_wash(p, hdr, page.hue);

            let cover = Rect::from_min_size(pos2(hdr.left() + 36.0, hdr.top() + 48.0), vec2(210.0, 210.0));
            for i in 0..6 {
                p.rect_filled(
                    cover.translate(vec2(0.0, 6.0 + i as f32 * 3.0)).expand(i as f32 * 1.5),
                    CornerRadius::same(3),
                    Color32::from_black_alpha(22),
                );
            }
            art::paint(p, cover, page.cover);
            if page.heart_cover {
                paint_icon(p, Icon::HeartFilled, cover.center(), 84.0, Color32::from_white_alpha(235));
            }

            let x = cover.right() + 30.0;
            let max_w = hdr.right() - x - 36.0;
            p.text(pos2(x, cover.top() + 8.0), Align2::LEFT_TOP, page.kind, FontId::proportional(12.5), GOLD());
            let size = if page.title.chars().count() > 20 { 40.0 } else { 56.0 };
            text_at(p, pos2(x - 2.0, cover.top() + 30.0), &page.title, FontId::proportional(size), TEXT(), max_w);
            text_at(
                p,
                pos2(x, cover.top() + 108.0),
                &page.meta,
                FontId::proportional(14.5),
                Color32::from_gray(205),
                max_w,
            );

            ui.scope_builder(
                UiBuilder::new()
                    .max_rect(Rect::from_min_size(pos2(x, cover.bottom() - 46.0), vec2(max_w.max(200.0), 46.0)))
                    .layout(Layout::left_to_right(Align::Center)),
                |ui| {
                    ui.spacing_mut().item_spacing.x = 12.0;
                    if pill_button(ui, "Play", true).clicked() {
                        play = Some((page.ids.clone(), false));
                    }
                    if pill_button(ui, "Shuffle", false).clicked() {
                        play = Some((page.ids.clone(), true));
                    }
                    if !page.ids.is_empty() && pill_button(ui, "Add to queue", false).clicked() {
                        queue = true;
                    }
                    if let Some(i) = page.mine {
                        if pill_button(ui, "Rename", false).clicked() {
                            modal = Some(Modal::RenamePlaylist { index: i, name: page.title.clone() });
                        }
                        if pill_button(ui, "Delete", false).clicked() {
                            modal = Some(Modal::DeletePlaylist { index: i });
                        }
                    }
                },
            );

            Frame::new().inner_margin(Margin::symmetric(32, 0)).show(ui, |ui| {
                if page.ids.is_empty() {
                    ui.add_space(40.0);
                    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 60.0), Sense::hover());
                    ui.painter().text(
                        r.center(),
                        Align2::CENTER_CENTER,
                        page.empty,
                        FontId::proportional(15.0),
                        MUTED(),
                    );
                } else {
                    ui.add_space(8.0);
                    let mode = page.mine.map_or(ListMode::Normal, ListMode::MyPlaylist);
                    self.track_list_in(ui, &page.ids, !page.is_album, !page.is_album, mode);
                }
                ui.add_space(30.0);
            });
        });

        if let Some((ids, shuffle)) = play {
            if !ids.is_empty() {
                self.player.shuffle = shuffle;
                self.player.play_list(ids, 0);
                if shuffle {
                    self.player.next();
                }
            }
        }
        if queue {
            self.apply_action(crate::app::TrackAction::AddToQueue(page.ids.clone()));
        }
        if modal.is_some() {
            self.modal = modal;
        }
    }
}
