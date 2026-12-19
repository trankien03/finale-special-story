use egui::{
    Align, Align2, CornerRadius, CursorIcon, FontId, Frame, Layout, Margin, Panel, Rect, Response,
    RichText, ScrollArea, Sense, Stroke, Ui, pos2, vec2,
};

use super::widgets::{Icon, paint_icon, text_at};
use crate::app::{FinaleApp, Modal, View};
use crate::art::{self, Cover, paint_cover};
use crate::theme::*;

enum Lead {
    Icon(Icon, egui::Color32),
    Cover(Cover),
}

fn nav_item(ui: &mut Ui, label: &str, selected: bool, lead: Lead) -> Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 42.0), Sense::click());
    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, selected, label));
    let p = ui.painter();
    if selected {
        p.rect_filled(rect, CornerRadius::same(10), RAISED());
        p.rect_filled(
            Rect::from_min_size(pos2(rect.left(), rect.top() + 11.0), vec2(3.0, rect.height() - 22.0)),
            CornerRadius::same(2),
            ACCENT(),
        );
    } else if resp.hovered() {
        p.rect_filled(rect, CornerRadius::same(10), SURFACE());
    }

    let lead_c = pos2(rect.left() + 28.0, rect.center().y);
    match lead {
        Lead::Icon(icon, base) => {
            let color = if selected || resp.hovered() { if base == MUTED() { TEXT() } else { base } } else { base };
            paint_icon(p, icon, lead_c, 19.0, color);
        }
        Lead::Cover(cover) => {
            art::paint(p, Rect::from_center_size(lead_c, vec2(28.0, 28.0)), cover);
        }
    }
    let color = if selected || resp.hovered() { TEXT() } else { MUTED() };
    p.text(
        pos2(rect.left() + 52.0, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        FontId::proportional(14.5),
        color,
    );
    resp
}

impl FinaleApp {
    pub fn sidebar(&mut self, root: &mut Ui) {
        let mut go: Option<View> = None;
        let mut add_folder = false;
        let mut add_files = false;
        let mut download = false;
        let mut new_playlist = false;
        let mut modal: Option<Modal> = None;
        let mut play: Option<Vec<usize>> = None;

        Panel::left("sidebar")
            .exact_size(248.0)
            .resizable(false)
            .frame(Frame::new().fill(panel(SIDEBAR())).inner_margin(Margin::symmetric(12, 18)))
            .show(root, |ui| {
                ui.spacing_mut().item_spacing.y = 4.0;

                // Brand.
                let (brand, _) = ui.allocate_exact_size(vec2(ui.available_width(), 50.0), Sense::hover());
                let logo = Rect::from_min_size(brand.min + vec2(8.0, 4.0), vec2(40.0, 40.0));
                paint_cover(ui.painter(), logo, 0.985, 3);
                ui.painter().rect_stroke(
                    logo,
                    CornerRadius::ZERO,
                    Stroke::new(1.0, GOLD().gamma_multiply(0.6)),
                    egui::StrokeKind::Outside,
                );
                ui.painter().text(
                    pos2(logo.right() + 12.0, logo.top() + 1.0),
                    Align2::LEFT_TOP,
                    "FINALE",
                    FontId::proportional(22.0),
                    TEXT(),
                );
                ui.painter().text(
                    pos2(logo.right() + 13.0, logo.bottom() + 1.0),
                    Align2::LEFT_BOTTOM,
                    "SPECIAL STORY",
                    FontId::proportional(11.0),
                    GOLD(),
                );
                ui.add_space(14.0);

                // Keep the "add music" buttons and status pinned to the bottom;
                // the navigation scrolls if the window is short.
                let footer_h = 196.0;
                let list_h = (ui.available_height() - footer_h).max(80.0);

                let v = self.view;
                ScrollArea::vertical().id_salt("sidebar_list").max_height(list_h).auto_shrink([false, false]).show(
                    ui,
                    |ui| {
                        ui.spacing_mut().item_spacing.y = 4.0;
                        if nav_item(ui, "Home", v == View::Home, Lead::Icon(Icon::Home, MUTED())).clicked() {
                            go = Some(View::Home);
                        }
                        if nav_item(ui, "Search", v == View::Search, Lead::Icon(Icon::Search, MUTED())).clicked() {
                            go = Some(View::Search);
                        }
                        if nav_item(ui, "Your Library", v == View::Library, Lead::Icon(Icon::Library, MUTED()))
                            .clicked()
                        {
                            go = Some(View::Library);
                        }
                        let queue_label = match self.player.queue.len() {
                            0 => "Queue".to_owned(),
                            n => format!("Queue  ·  {n}"),
                        };
                        if nav_item(ui, &queue_label, v == View::Queue, Lead::Icon(Icon::List, MUTED())).clicked() {
                            go = Some(View::Queue);
                        }
                        let active = self.downloads.iter().filter(|j| j.active()).count();
                        let downloads_label = match active {
                            0 => "Downloads".to_owned(),
                            n => format!("Downloads  \u{00B7}  {n}"),
                        };
                        let lead = Lead::Icon(Icon::Download, if active > 0 { GOLD() } else { MUTED() });
                        if nav_item(ui, &downloads_label, v == View::Downloads, lead).clicked() {
                            go = Some(View::Downloads);
                        }
                        if nav_item(ui, "Settings", v == View::Settings, Lead::Icon(Icon::Gear, MUTED())).clicked() {
                            go = Some(View::Settings);
                        }

                        ui.add_space(18.0);
                        ui.label(RichText::new("   YOUR COLLECTION").size(11.0).color(MUTED()));
                        ui.add_space(4.0);

                        let liked_label = format!("Liked Songs  ·  {}", self.liked.len());
                        if nav_item(ui, &liked_label, v == View::Liked, Lead::Icon(Icon::HeartFilled, ACCENT()))
                            .clicked()
                        {
                            go = Some(View::Liked);
                        }
                        for (i, pl) in self.lib.playlists.iter().enumerate() {
                            let sel = v == View::Playlist(i);
                            let lead = Lead::Cover(Cover::generated(pl.hue, pl.motif));
                            if nav_item(ui, &pl.name, sel, lead).clicked() {
                                go = Some(View::Playlist(i));
                            }
                        }
                        for i in 0..self.playlists.len() {
                            let (name, cover) = {
                                let pl = &self.playlists[i];
                                let cover = pl
                                    .ids
                                    .first()
                                    .map(|&t| self.lib.track_cover(t))
                                    .unwrap_or(Cover::generated(pl.hue, pl.motif));
                                (pl.name.clone(), cover)
                            };
                            let resp = nav_item(ui, &name, v == View::MyPlaylist(i), Lead::Cover(cover));
                            if resp.clicked() {
                                go = Some(View::MyPlaylist(i));
                            }
                            resp.context_menu(|ui| {
                                ui.set_min_width(160.0);
                                if ui.button("Play").clicked() {
                                    play = Some(self.playlists[i].ids.clone());
                                }
                                if ui.button("Rename\u{2026}").clicked() {
                                    modal = Some(Modal::RenamePlaylist { index: i, name: name.clone() });
                                }
                                if ui.button("Delete\u{2026}").clicked() {
                                    modal = Some(Modal::DeletePlaylist { index: i });
                                }
                            });
                        }
                        if nav_item(ui, "New playlist", false, Lead::Icon(Icon::Plus, MUTED())).clicked() {
                            new_playlist = true;
                        }
                    },
                );

                // Footer pinned to the bottom (built bottom-up).
                ui.with_layout(Layout::bottom_up(Align::LEFT), |ui| {
                    ui.spacing_mut().item_spacing.y = 4.0;
                    ui.add_space(2.0);

                    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 16.0), Sense::hover());
                    match &self.scan {
                        Some(job) => {
                            let text = if job.total > 0 {
                                format!("Scanning  ·  {} / {}", job.done, job.total)
                            } else {
                                "Looking for music…".to_owned()
                            };
                            text_at(ui.painter(), r.min + vec2(8.0, 0.0), &text, FontId::proportional(11.5), GOLD(), r.width());
                            // Thin progress bar above the text.
                            let bar = Rect::from_min_size(r.min + vec2(8.0, -3.0), vec2(r.width() - 16.0, 2.0));
                            ui.painter().rect_filled(bar, CornerRadius::same(1), LINE());
                            if job.total > 0 {
                                let frac = (job.done as f32 / job.total as f32).clamp(0.0, 1.0);
                                let fill = Rect::from_min_size(bar.min, vec2(bar.width() * frac, 2.0));
                                ui.painter().rect_filled(fill, CornerRadius::same(1), GOLD());
                            }
                        }
                        None => {
                            let status = if self.lib.is_demo {
                                format!("Demo library  ·  v{}", env!("CARGO_PKG_VERSION"))
                            } else {
                                format!("{} songs  ·  v{}", self.lib.tracks.len(), env!("CARGO_PKG_VERSION"))
                            };
                            text_at(
                                ui.painter(),
                                r.min + vec2(8.0, 0.0),
                                &status,
                                FontId::proportional(11.5),
                                MUTED().gamma_multiply(0.75),
                                r.width(),
                            );
                        }
                    }

                    if nav_item(ui, "Add files", false, Lead::Icon(Icon::Plus, MUTED())).clicked() {
                        add_files = true;
                    }
                    if nav_item(ui, "Add folder", false, Lead::Icon(Icon::Folder, MUTED())).clicked() {
                        add_folder = true;
                    }
                    if nav_item(ui, "Download from link", false, Lead::Icon(Icon::Download, MUTED())).clicked() {
                        download = true;
                    }
                    ui.add_space(6.0);
                    ui.label(RichText::new("   ADD MUSIC").size(11.0).color(MUTED()));
                });
            });

        if add_folder {
            self.add_folders_dialog();
        }
        if add_files {
            self.add_files_dialog();
        }
        if download {
            self.open_download_dialog(None);
        }
        if new_playlist {
            self.new_playlist_dialog();
        }
        if modal.is_some() {
            self.modal = modal;
        }
        if let Some(ids) = play.filter(|ids| !ids.is_empty()) {
            self.player.play_list(ids, 0);
        }
        if let Some(v) = go {
            self.view = v;
        }
    }
}
