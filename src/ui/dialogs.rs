//! Dialogs shown over the app: "Edit details" for a song, and creating,
//! renaming or deleting a playlist.

use egui::{Align, Color32, CornerRadius, FontId, Frame, Id, Key, Layout, Margin, RichText, Stroke, TextEdit, Ui, vec2};

use super::widgets::pill_button;
use crate::app::{FinaleApp, ImagePick, Modal};
use crate::art::{self, Cover};
use crate::theme::*;

enum Outcome {
    Open,
    Cancel,
    Confirm,
}

fn field(ui: &mut Ui, label: &str, text: &mut String, hint: &str) -> egui::Response {
    ui.label(RichText::new(label).size(12.5).color(MUTED()));
    let resp = ui.add(
        TextEdit::singleline(text)
            .hint_text(hint)
            .font(FontId::proportional(15.5))
            .margin(Margin::symmetric(10, 8))
            .desired_width(f32::INFINITY),
    );
    if ui.memory(|m| m.focused().is_none()) {
        resp.request_focus();
    }
    resp
}

/// "Cancel" and a filled confirm button, right-aligned.
fn buttons(ui: &mut Ui, confirm: &str, out: &mut Outcome) {
    ui.add_space(14.0);
    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
        ui.spacing_mut().item_spacing.x = 10.0;
        if pill_button(ui, confirm, true).clicked() {
            *out = Outcome::Confirm;
        }
        if pill_button(ui, "Cancel", false).clicked() {
            *out = Outcome::Cancel;
        }
    });
}

impl FinaleApp {
    pub fn dialogs(&mut self, ui: &mut Ui) {
        let Some(mut modal) = self.modal.take() else { return };
        let ctx = ui.ctx().clone();
        let mut out = Outcome::Open;
        let mut choose_image = false;

        // Things the edit dialog shows that live in the library.
        let edit_info = match &modal {
            Modal::EditTrack { id, .. } => {
                let t = &self.lib.tracks[*id];
                let album = &self.lib.albums[t.album];
                Some((
                    t.orig_title.clone(),
                    t.orig_artist.clone(),
                    album.title.clone(),
                    self.lib.track_cover(*id),
                    album.cover(),
                    t.art.is_some(),
                    album.tracks.len(),
                ))
            }
            _ => None,
        };
        let playlist_name = |i: usize| self.playlists.get(i).map(|p| p.name.clone()).unwrap_or_default();

        let frame = Frame::new()
            .fill(SURFACE())
            .stroke(Stroke::new(1.0, LINE()))
            .corner_radius(CornerRadius::same(14))
            .inner_margin(Margin::same(24));
        let resp = egui::Modal::new(Id::unique("finale_dialog"))
            .frame(frame)
            .backdrop_color(Color32::from_black_alpha(170))
            .show(&ctx, |ui| {
                ui.spacing_mut().item_spacing.y = 6.0;
                match &mut modal {
                    Modal::EditTrack { title, artist, image, whole_album, .. } => {
                        let (orig_title, orig_artist, album_title, current, album_cover, has_art, album_len) =
                            edit_info.clone().unwrap_or_else(|| {
                                (String::new(), String::new(), String::new(), Cover::generated(0.0, 0), Cover::generated(0.0, 0), false, 0)
                            });
                        ui.set_width(560.0);
                        ui.label(RichText::new("Edit details").size(24.0).color(TEXT()));
                        ui.label(RichText::new(format!("From the album \u{201C}{album_title}\u{201D}")).size(13.0).color(MUTED()));
                        ui.add_space(10.0);
                        ui.horizontal_top(|ui| {
                            ui.spacing_mut().item_spacing.x = 20.0;
                            // Picture and its buttons.
                            ui.vertical(|ui| {
                                ui.set_width(170.0);
                                let (r, _) = ui.allocate_exact_size(vec2(170.0, 170.0), egui::Sense::hover());
                                let shown = match image {
                                    ImagePick::Keep => current,
                                    ImagePick::Reset => album_cover,
                                    ImagePick::New { preview, .. } => {
                                        Cover { tex: Some(preview.id()), ..album_cover }
                                    }
                                };
                                art::paint(ui.painter(), r, shown);
                                ui.add_space(6.0);
                                if ui.button("Choose picture\u{2026}").clicked() {
                                    choose_image = true;
                                }
                                let custom = match image {
                                    ImagePick::Keep => has_art,
                                    ImagePick::Reset => false,
                                    ImagePick::New { .. } => true,
                                };
                                if custom && ui.button("Use album cover").clicked() {
                                    *image = ImagePick::Reset;
                                }
                            });
                            // Text fields.
                            ui.vertical(|ui| {
                                let t = field(ui, "Title", title, &orig_title);
                                if title.trim() != orig_title && ui.small_button(format!("Reset to \u{201C}{orig_title}\u{201D}")).clicked() {
                                    *title = orig_title.clone();
                                }
                                ui.add_space(6.0);
                                let a = field(ui, "Artist", artist, &orig_artist);
                                if artist.trim() != orig_artist && ui.small_button(format!("Reset to \u{201C}{orig_artist}\u{201D}")).clicked() {
                                    *artist = orig_artist.clone();
                                }
                                if (t.lost_focus() || a.lost_focus()) && ui.input(|i| i.key_pressed(Key::Enter)) {
                                    out = Outcome::Confirm;
                                }
                                ui.add_space(8.0);
                                if !matches!(image, ImagePick::Keep) && album_len > 1 {
                                    ui.checkbox(whole_album, format!("Use this picture for all {album_len} songs of the album"));
                                }
                            });
                        });
                        ui.add_space(10.0);
                        ui.label(
                            RichText::new("Changes are kept in Finale. Your music file is not changed.")
                                .size(12.5)
                                .color(MUTED()),
                        );
                        buttons(ui, "Save", &mut out);
                    }
                    Modal::NewPlaylist { name, add } => {
                        ui.set_width(420.0);
                        ui.label(RichText::new("New playlist").size(24.0).color(TEXT()));
                        if !add.is_empty() {
                            let what = if add.len() == 1 { "1 song".to_owned() } else { format!("{} songs", add.len()) };
                            ui.label(RichText::new(format!("{what} will be added to it.")).size(13.0).color(MUTED()));
                        }
                        ui.add_space(10.0);
                        let r = field(ui, "Name", name, "My Playlist");
                        if r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                            out = Outcome::Confirm;
                        }
                        buttons(ui, "Create", &mut out);
                    }
                    Modal::RenamePlaylist { name, .. } => {
                        ui.set_width(420.0);
                        ui.label(RichText::new("Rename playlist").size(24.0).color(TEXT()));
                        ui.add_space(10.0);
                        let r = field(ui, "Name", name, "Playlist name");
                        if r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                            out = Outcome::Confirm;
                        }
                        buttons(ui, "Save", &mut out);
                    }
                    Modal::DeletePlaylist { index } => {
                        ui.set_width(420.0);
                        let name = playlist_name(*index);
                        ui.label(RichText::new(format!("Delete \u{201C}{name}\u{201D}?")).size(24.0).color(TEXT()));
                        ui.label(
                            RichText::new("The playlist goes away. Its songs stay in your library.")
                                .size(13.5)
                                .color(MUTED()),
                        );
                        buttons(ui, "Delete", &mut out);
                    }
                }
            });
        if resp.should_close() && matches!(out, Outcome::Open) {
            out = Outcome::Cancel;
        }

        if choose_image {
            self.choose_image();
        }
        match out {
            Outcome::Open => self.modal = Some(modal),
            Outcome::Cancel => {}
            Outcome::Confirm => match modal {
                Modal::EditTrack { id, title, artist, image, whole_album } => {
                    self.save_edit(id, title, artist, image, whole_album);
                }
                Modal::NewPlaylist { name, add } => self.create_playlist(name, add),
                Modal::RenamePlaylist { index, name } => self.rename_playlist(index, name),
                Modal::DeletePlaylist { index } => self.delete_playlist(index),
            },
        }
    }
}
