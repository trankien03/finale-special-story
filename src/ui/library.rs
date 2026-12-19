use egui::{
    Align2, Color32, CornerRadius, CursorIcon, FontId, Frame, Margin, Rect, RichText, ScrollArea, Sense, TextEdit, Ui,
    pos2, vec2,
};

use super::cards::cover_card;
use super::home::section_title;
use super::widgets::{Icon, paint_icon, pill_button, text_at};
use crate::app::{FinaleApp, View};
use crate::art::{Cover, paint_cover};
use crate::theme::*;

pub fn chip(ui: &mut Ui, label: &str, on: bool) -> bool {
    let g = ui.painter().layout_no_wrap(label.to_owned(), FontId::proportional(14.0), if on { BG() } else { TEXT() });
    let size = g.size() + vec2(28.0, 14.0);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, ui.is_enabled(), on, label));
    let fill = if on {
        TEXT()
    } else if resp.hovered() {
        HOVER()
    } else {
        RAISED()
    };
    ui.painter().rect_filled(rect, CornerRadius::same(20), fill);
    let color = if on { BG() } else { TEXT() };
    ui.painter().galley(rect.center() - g.size() * 0.5, g, color);
    resp.clicked()
}

/// Library tabs, in order.
const TABS: [&str; 5] = ["All", "Albums", "Artists", "Songs", "Playlists"];

impl FinaleApp {
    /// Name, subtitle and cover for one of your playlists.
    pub fn my_playlist_card(&self, i: usize) -> (String, String, Cover) {
        let pl = &self.playlists[i];
        let cover = pl.ids.first().map(|&t| self.lib.track_cover(t)).unwrap_or(Cover::generated(pl.hue, pl.motif));
        let n = pl.ids.len();
        (pl.name.clone(), format!("Your playlist · {n} {}", if n == 1 { "song" } else { "songs" }), cover)
    }

    pub fn library_view(&mut self, ui: &mut Ui) {
        let mut open: Option<View> = None;
        let mut open_artist: Option<String> = None;
        let mut play: Option<Vec<usize>> = None;
        let mut add_folder = false;
        let mut add_files = false;
        let mut clear = false;
        let mut new_playlist = false;

        self.library_tab = self.library_tab.min(TABS.len() - 1);
        let tab = self.library_tab;

        ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            Frame::new().inner_margin(Margin::symmetric(32, 28)).show(ui, |ui| {
                ui.label(RichText::new("Your Library").size(34.0).color(TEXT()));
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    for (i, name) in TABS.iter().enumerate() {
                        if chip(ui, name, self.library_tab == i) {
                            self.library_tab = i;
                        }
                    }
                    ui.add_space(16.0);
                    ui.spacing_mut().item_spacing.x = 10.0;
                    if pill_button(ui, "Add folder", false).clicked() {
                        add_folder = true;
                    }
                    if pill_button(ui, "Add files", false).clicked() {
                        add_files = true;
                    }
                    if pill_button(ui, "New playlist", false).clicked() {
                        new_playlist = true;
                    }
                    if !self.lib.is_demo
                        && pill_button(ui, "Clear library", false)
                            .on_hover_text("Forgets your added music. The files themselves are not touched.")
                            .clicked()
                    {
                        clear = true;
                    }
                });
                ui.add_space(12.0);

                if tab == 3 {
                    if self.lib.by_title.is_empty() {
                        ui.label(RichText::new("No songs yet.").color(MUTED()));
                    } else {
                        let ids = self.lib.by_title.clone();
                        self.track_list(ui, &ids, true, true);
                    }
                    return;
                }

                ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                ui.horizontal_wrapped(|ui| {
                    if tab == 0 || tab == 1 {
                        for i in self.lib.album_order(false) {
                            let (t, sub, cover) = {
                                let al = &self.lib.albums[i];
                                (al.title.clone(), format!("Album · {}", al.byline(" · ")), al.cover())
                            };
                            let r = cover_card(ui, 176.0, &t, &sub, cover);
                            if r.open {
                                open = Some(View::Album(i));
                            }
                            if r.play {
                                play = Some(self.lib.albums[i].tracks.clone());
                            }
                        }
                    }
                    if tab == 2 {
                        for a in self.lib.artists() {
                            let cover = a.albums.first().map(|&i| self.lib.albums[i].cover()).unwrap_or(Cover::generated(0.1, 1));
                            let n = a.tracks.len();
                            let sub = format!("Artist · {n} {}", if n == 1 { "song" } else { "songs" });
                            let r = cover_card(ui, 176.0, &a.name, &sub, cover);
                            if r.open {
                                open_artist = Some(a.name.clone());
                            }
                            if r.play {
                                play = Some(self.lib.artist_tracks(&a.name));
                            }
                        }
                    }
                    if tab == 0 || tab == 4 {
                        for i in 0..self.playlists.len() {
                            let (n, sub, cover) = self.my_playlist_card(i);
                            let r = cover_card(ui, 176.0, &n, &sub, cover);
                            if r.open {
                                open = Some(View::MyPlaylist(i));
                            }
                            if r.play {
                                play = Some(self.playlists[i].ids.clone());
                            }
                        }
                        for i in 0..self.lib.playlists.len() {
                            let (n, cover, c) = {
                                let pl = &self.lib.playlists[i];
                                (pl.name.clone(), Cover::generated(pl.hue, pl.motif), pl.tracks.len())
                            };
                            let r = cover_card(ui, 176.0, &n, &format!("Playlist · {c} songs"), cover);
                            if r.open {
                                open = Some(View::Playlist(i));
                            }
                            if r.play {
                                play = Some(self.lib.playlists[i].tracks.clone());
                            }
                        }
                    }
                });
                if tab == 4 && self.playlists.is_empty() && self.lib.playlists.is_empty() {
                    ui.label(
                        RichText::new("No playlists yet. Click \u{201C}New playlist\u{201D}, or right-click any song.")
                            .color(MUTED()),
                    );
                }
            });
        });

        if add_folder {
            self.add_folders_dialog();
        }
        if add_files {
            self.add_files_dialog();
        }
        if new_playlist {
            self.new_playlist_dialog();
        }
        if clear {
            self.forget_music();
            return;
        }
        if let Some(ids) = play.filter(|ids| !ids.is_empty()) {
            self.player.play_list(ids, 0);
        }
        if let Some(v) = open {
            self.view = v;
        }
        if let Some(a) = open_artist {
            self.open_artist(&a);
        }
    }

    pub fn search_view(&mut self, ui: &mut Ui) {
        let mut open: Option<View> = None;

        ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            Frame::new().inner_margin(Margin::symmetric(32, 28)).show(ui, |ui| {
                ui.label(RichText::new("Search").size(34.0).color(TEXT()));
                ui.add_space(8.0);

                // Search field with a drawn magnifier.
                let w = ui.available_width().min(560.0);
                let (field, _) = ui.allocate_exact_size(vec2(w, 46.0), Sense::hover());
                ui.painter().rect_filled(field, CornerRadius::same(23), RAISED());
                paint_icon(ui.painter(), Icon::Search, pos2(field.left() + 26.0, field.center().y), 18.0, MUTED());
                let edit_rect = Rect::from_min_max(pos2(field.left() + 50.0, field.top()), field.right_bottom());
                let search_resp = ui.put(
                    edit_rect,
                    TextEdit::singleline(&mut self.search)
                        .hint_text("Songs, artists or albums")
                        .font(FontId::proportional(16.0))
                        .frame(Frame::NONE)
                        .align(Align2::LEFT_CENTER)
                        .min_size(edit_rect.size())
                        .desired_width(edit_rect.width()),
                );
                if std::mem::take(&mut self.focus_search) {
                    search_resp.request_focus();
                }
                ui.add_space(14.0);

                let q = self.search.trim().to_lowercase();
                if q.is_empty() {
                    section_title(ui, if self.lib.is_demo { "Browse by mood" } else { "Browse your albums" });
                    ui.add_space(6.0);
                    // The demo has hand-made mood tiles; a real library browses its albums.
                    let tiles: Vec<(String, View, f32, u8)> = if self.lib.is_demo {
                        vec![
                            ("Late night".into(), View::Playlist(0), 0.72, 1),
                            ("Rainy day".into(), View::Playlist(1), 0.58, 2),
                            ("Encore".into(), View::Playlist(2), 0.04, 0),
                            ("Special story".into(), View::Album(0), 0.985, 3),
                            ("Golden hour".into(), View::Album(1), 0.075, 0),
                            ("Open road".into(), View::Album(5), 0.13, 2),
                        ]
                    } else {
                        self.lib
                            .album_order(true)
                            .into_iter()
                            .take(6)
                            .map(|i| {
                                let a = &self.lib.albums[i];
                                (a.title.clone(), View::Album(i), a.hue, a.motif)
                            })
                            .collect()
                    };
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = vec2(14.0, 14.0);
                        for (label, view, hue, motif) in tiles {
                            let (rect, resp) = ui.allocate_exact_size(vec2(236.0, 118.0), Sense::click());
                            let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
                            paint_cover(ui.painter(), rect, hue, motif);
                            let shade = if resp.hovered() { 40 } else { 90 };
                            ui.painter().rect_filled(rect, 0, Color32::from_black_alpha(shade));
                            // Truncated so long album titles stay inside the tile.
                            let g = super::widgets::truncated(
                                ui.painter(),
                                &label,
                                FontId::proportional(21.0),
                                Color32::WHITE,
                                rect.width() - 32.0,
                            );
                            let pos = rect.left_bottom() + vec2(16.0, -16.0 - g.size().y);
                            ui.painter().galley(pos, g, Color32::WHITE);
                            if resp.clicked() {
                                open = Some(view);
                            }
                        }
                    });
                } else {
                    let ids: Vec<usize> = self
                        .lib
                        .visible_ids()
                        .filter(|&i| {
                            let t = &self.lib.tracks[i];
                            t.title.to_lowercase().contains(&q)
                                || t.artist.to_lowercase().contains(&q)
                                || self.lib.albums[t.album].title.to_lowercase().contains(&q)
                        })
                        .collect();
                    section_title(ui, &format!("Songs  ·  {}", ids.len()));
                    ui.add_space(6.0);
                    if ids.is_empty() {
                        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 80.0), Sense::hover());
                        text_at(
                            ui.painter(),
                            r.min + vec2(0.0, 20.0),
                            &format!("No results for \u{201C}{}\u{201D}", self.search.trim()),
                            FontId::proportional(16.0),
                            MUTED(),
                            r.width(),
                        );
                    } else {
                        self.track_list(ui, &ids, true, true);
                    }
                }
            });
        });

        if let Some(v) = open {
            self.view = v;
        }
    }
}
