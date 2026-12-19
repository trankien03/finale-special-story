use egui::{Align2, Color32, CornerRadius, FontId, Frame, Margin, Rect, RichText, ScrollArea, Ui, UiBuilder, pos2, vec2};

use super::cards::cover_card;
use super::widgets::{pill_button, text_at};
use crate::app::{FinaleApp, View};
use crate::art::{self, Cover, fade_to_bg, paint_cover, scrim_left};
use crate::data::fmt_minutes;
use crate::theme::*;

pub fn section_title(ui: &mut Ui, text: &str) {
    ui.add_space(8.0);
    ui.label(RichText::new(text).size(22.0).color(TEXT()));
}

impl FinaleApp {
    pub fn home_view(&mut self, ui: &mut Ui) {
        let mut open: Option<View> = None;
        let mut play: Option<(Vec<usize>, usize)> = None;
        let mut add_folder = false;
        let mut add_files = false;

        ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;

            // ---- Hero: the featured album, full-bleed ---------------------------------
            // The demo features its hand-made first album; a real library features
            // whatever was added last.
            let Some(&featured) = self.lib.album_order(true).first() else { return };
            let (title, meta_by, hue, motif, cover_art, ids) = {
                let a = &self.lib.albums[featured];
                (a.title.clone(), a.byline("  ·  "), a.hue, a.motif, a.cover(), a.tracks.clone())
            };
            let total = self.lib.total_secs(&ids);

            let (_, hero) = ui.allocate_space(vec2(ui.available_width(), 320.0));
            let p = ui.painter();
            paint_cover(p, hero, hue, motif);
            scrim_left(p, hero, 0.72, 190);
            fade_to_bg(p, hero, 0.35);

            // A real cover picture sits on the right of the banner.
            if cover_art.tex.is_some() && hero.width() > 760.0 {
                let side = 224.0;
                let r = Rect::from_min_size(pos2(hero.right() - 48.0 - side, hero.top() + 40.0), vec2(side, side));
                for i in 0..6 {
                    p.rect_filled(
                        r.translate(vec2(0.0, 6.0 + i as f32 * 3.0)).expand(i as f32 * 1.5),
                        CornerRadius::same(3),
                        Color32::from_black_alpha(22),
                    );
                }
                art::paint(p, r, cover_art);
            }

            let x = hero.left() + 44.0;
            let base = hero.bottom() - 40.0;
            let kicker = if self.lib.is_demo { "NEW ALBUM  ·  SPECIAL STORY" } else { "RECENTLY ADDED" };
            let text_w = if cover_art.tex.is_some() { (hero.width() - 380.0).max(300.0) } else { 700.0 };
            p.text(pos2(x, base - 188.0), Align2::LEFT_TOP, kicker, FontId::proportional(12.5), GOLD());
            text_at(p, pos2(x - 2.0, base - 164.0), &title, FontId::proportional(54.0), TEXT(), text_w);
            let meta = format!("{meta_by}  ·  {} songs  ·  {}", ids.len(), fmt_minutes(total));
            text_at(p, pos2(x, base - 92.0), &meta, FontId::proportional(14.5), Color32::from_gray(215), text_w);

            ui.scope_builder(
                UiBuilder::new()
                    .max_rect(Rect::from_min_size(pos2(x, base - 56.0), vec2(420.0, 44.0)))
                    .layout(egui::Layout::left_to_right(egui::Align::Center)),
                |ui| {
                    if pill_button(ui, "Play album", true).clicked() {
                        play = Some((ids.clone(), 0));
                    }
                    if pill_button(ui, "View album", false).clicked() {
                        open = Some(View::Album(featured));
                    }
                },
            );

            // ---- Rows below the hero ----------------------------------------------------
            Frame::new().inner_margin(Margin { left: 32, right: 32, top: 22, bottom: 8 }).show(ui, |ui| {
                ui.spacing_mut().item_spacing = vec2(8.0, 8.0);

                if self.lib.is_demo {
                    // Tell first-time users this is sample content, and how to get their own.
                    Frame::new()
                        .fill(SURFACE())
                        .stroke(egui::Stroke::new(1.0, LINE()))
                        .corner_radius(CornerRadius::same(12))
                        .inner_margin(Margin::symmetric(20, 16))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.label(RichText::new("This is a demo library of made-up songs").size(17.0).color(TEXT()));
                            ui.label(
                                RichText::new("Add your own music to start listening. You can also drop files or folders onto this window.")
                                    .size(13.5)
                                    .color(MUTED()),
                            );
                            ui.add_space(6.0);
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 12.0;
                                if pill_button(ui, "Add folder", true).clicked() {
                                    add_folder = true;
                                }
                                if pill_button(ui, "Add files", false).clicked() {
                                    add_files = true;
                                }
                            });
                        });
                    ui.add_space(8.0);
                }

                section_title(ui, if self.lib.is_demo { "Jump back in" } else { "Recently added" });
                ui.add_space(6.0);
                ScrollArea::horizontal().id_salt("albums_row").auto_shrink([false, true]).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        for i in self.lib.album_order(true) {
                            let (t, sub, cover) = {
                                let al = &self.lib.albums[i];
                                (al.title.clone(), al.byline(" · "), al.cover())
                            };
                            let r = cover_card(ui, 168.0, &t, &sub, cover);
                            if r.open {
                                open = Some(View::Album(i));
                            }
                            if r.play {
                                play = Some((self.lib.albums[i].tracks.clone(), 0));
                            }
                        }
                    });
                    ui.add_space(8.0);
                });

                if !self.lib.playlists.is_empty() {
                    ui.add_space(14.0);
                    section_title(ui, "Made for tonight");
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        for i in 0..self.lib.playlists.len() {
                            let (n, b, cover) = {
                                let pl = &self.lib.playlists[i];
                                (pl.name.clone(), pl.blurb.clone(), Cover::generated(pl.hue, pl.motif))
                            };
                            let r = cover_card(ui, 168.0, &n, &b, cover);
                            if r.open {
                                open = Some(View::Playlist(i));
                            }
                            if r.play {
                                play = Some((self.lib.playlists[i].tracks.clone(), 0));
                            }
                        }
                    });
                }

                if !self.playlists.is_empty() {
                    ui.add_space(14.0);
                    section_title(ui, "Your playlists");
                    ui.add_space(6.0);
                    ScrollArea::horizontal().id_salt("my_playlists_row").auto_shrink([false, true]).show(ui, |ui| {
                        ui.horizontal(|ui| {
                            for i in 0..self.playlists.len() {
                                let (n, sub, cover) = self.my_playlist_card(i);
                                let r = cover_card(ui, 168.0, &n, &sub, cover);
                                if r.open {
                                    open = Some(View::MyPlaylist(i));
                                }
                                if r.play {
                                    play = Some((self.playlists[i].ids.clone(), 0));
                                }
                            }
                        });
                        ui.add_space(8.0);
                    });
                }

                if !self.recent.is_empty() {
                    ui.add_space(14.0);
                    section_title(ui, "Recently played");
                    ui.add_space(6.0);
                    let recent: Vec<usize> = self.recent.iter().copied().take(5).collect();
                    self.track_list(ui, &recent, true, true);
                }
                ui.add_space(24.0);
            });
        });

        if add_folder {
            self.add_folders_dialog();
        }
        if add_files {
            self.add_files_dialog();
        }
        if let Some((ids, start)) = play {
            self.player.play_list(ids, start);
        }
        if let Some(v) = open {
            self.view = v;
        }
    }
}
