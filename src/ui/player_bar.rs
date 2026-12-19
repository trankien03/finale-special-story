use egui::{
    Align, CursorIcon, FontId, Frame, Label, Layout, Margin, Panel, Rect, RichText, Sense, Stroke, Ui,
    UiBuilder, pos2, vec2,
};

use super::widgets::{Icon, icon_button, play_button, seek_bar};
use crate::audio;
use crate::app::{FinaleApp, View};
use crate::art;
use crate::data::fmt_time;
use crate::player::Repeat;
use crate::theme::*;

impl FinaleApp {
    pub fn player_bar(&mut self, root: &mut Ui) {
        let mut open_album: Option<usize> = None;
        let mut open_artist: Option<String> = None;
        let mut open_settings = false;
        let mut toggle_queue = false;
        let mut toggle_np = false;
        let mut device: Option<Option<String>> = None;
        let mut like_toggle: Option<usize> = None;
        let mut seek_to: Option<f32> = None;
        let mut new_volume: Option<f32> = None;

        let cur = self.player.current();
        let dur = self.current_duration();

        Panel::bottom("player")
            .exact_size(96.0)
            .resizable(false)
            .frame(Frame::new().fill(panel(SIDEBAR())).inner_margin(Margin::symmetric(20, 0)))
            .show(root, |ui| {
                let area = ui.max_rect();
                ui.painter().hline(
                    (area.left() - 20.0)..=(area.right() + 20.0),
                    area.top(),
                    Stroke::new(1.0, LINE()),
                );

                let side_w = (area.width() * 0.30).max(280.0);
                let center_w = area.width() - side_w * 2.0;
                let left = Rect::from_min_size(area.min, vec2(side_w, area.height()));
                let mid = Rect::from_min_size(pos2(area.left() + side_w, area.top()), vec2(center_w, area.height()));
                let right = Rect::from_min_size(pos2(area.right() - side_w, area.top()), vec2(side_w, area.height()));

                // ---- Left: now playing -------------------------------------------------
                ui.scope_builder(
                    UiBuilder::new().max_rect(left).layout(Layout::left_to_right(Align::Center)),
                    |ui| {
                        if let Some(id) = cur {
                            let (title, artist, album) = {
                                let t = &self.lib.tracks[id];
                                (t.title.clone(), t.artist.clone(), t.album)
                            };
                            let cover_art = self.lib.track_cover(id);

                            let (cover, resp) = ui.allocate_exact_size(vec2(62.0, 62.0), Sense::click());
                            art::paint(ui.painter(), cover, cover_art);
                            if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                                open_album = Some(album);
                            }

                            let text_w = side_w - 62.0 - 12.0 - 32.0 - 14.0;
                            ui.allocate_ui_with_layout(
                                vec2(text_w, 44.0),
                                Layout::top_down(Align::LEFT),
                                |ui| {
                                    ui.set_width(text_w);
                                    ui.spacing_mut().item_spacing.y = 3.0;
                                    ui.add(Label::new(RichText::new(title).size(15.0).color(TEXT())).truncate());
                                    let a = ui
                                        .add(
                                            Label::new(RichText::new(artist.clone()).size(12.5).color(MUTED()))
                                                .truncate()
                                                .sense(Sense::click()),
                                        )
                                        .on_hover_cursor(CursorIcon::PointingHand);
                                    if a.clicked() {
                                        open_artist = Some(artist);
                                    }
                                },
                            );
                            let liked = self.liked.contains(&id);
                            let icon = if liked { Icon::HeartFilled } else { Icon::Heart };
                            if icon_button(ui, icon, 32.0, 17.0, false).clicked() {
                                like_toggle = Some(id);
                            }
                        } else {
                            ui.label(RichText::new("Nothing playing").color(MUTED()));
                        }
                    },
                );

                // ---- Center: transport + seek -----------------------------------------
                ui.scope_builder(
                    UiBuilder::new().max_rect(mid).layout(Layout::top_down(Align::LEFT)),
                    |ui| {
                        let controls_w = 32.0 + 36.0 + 48.0 + 36.0 + 32.0 + 4.0 * 14.0;
                        ui.spacing_mut().item_spacing.y = 0.0;
                        ui.add_space((area.height() - (48.0 + 6.0 + 18.0)) * 0.5);
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 14.0;
                            ui.add_space(((center_w - controls_w) * 0.5).max(0.0));
                            if icon_button(ui, Icon::Shuffle, 32.0, 17.0, self.player.shuffle).clicked() {
                                self.player.shuffle = !self.player.shuffle;
                            }
                            if icon_button(ui, Icon::Prev, 36.0, 19.0, false).clicked() {
                                self.player.prev();
                            }
                            if play_button(ui, self.player.playing, 48.0).clicked() {
                                self.player.toggle();
                            }
                            if icon_button(ui, Icon::Next, 36.0, 19.0, false).clicked() {
                                self.player.next();
                            }
                            let (ri, ron) = match self.player.repeat {
                                Repeat::Off => (Icon::Repeat, false),
                                Repeat::All => (Icon::Repeat, true),
                                Repeat::One => (Icon::RepeatOne, true),
                            };
                            if icon_button(ui, ri, 32.0, 17.0, ron).clicked() {
                                self.player.cycle_repeat();
                            }
                        });
                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 10.0;
                            let bar_w = (center_w - 2.0 * 44.0 - 2.0 * 10.0).clamp(120.0, 620.0);
                            let total = bar_w + 2.0 * 44.0 + 2.0 * 10.0;
                            ui.add_space(((center_w - total) * 0.5).max(0.0));
                            let small = |s: String| RichText::new(s).size(12.0).color(MUTED()).font(FontId::monospace(12.0));
                            ui.add_sized([44.0, 18.0], Label::new(small(fmt_time(self.player.elapsed))));
                            let frac = if dur > 0.0 { self.player.elapsed / dur } else { 0.0 };
                            seek_to = seek_bar(ui, frac, bar_w);
                            ui.add_sized([44.0, 18.0], Label::new(small(fmt_time(dur))));
                        });
                    },
                );

                // ---- Right: queue position + volume -----------------------------------
                ui.scope_builder(
                    UiBuilder::new().max_rect(right).layout(Layout::right_to_left(Align::Center)),
                    |ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        if let Some(v) = seek_bar(ui, self.player.effective_volume(), 112.0) {
                            new_volume = Some(v);
                        }
                        let vol_icon = if self.player.muted || self.player.volume <= 0.001 {
                            Icon::Mute
                        } else {
                            Icon::Volume
                        };
                        if icon_button(ui, vol_icon, 32.0, 18.0, false).clicked() {
                            self.player.muted = !self.player.muted;
                        }
                        // Sound output picker.
                        let dev_resp = icon_button(ui, Icon::Speaker, 32.0, 17.0, self.output_device.is_some())
                            .on_hover_text(match self.audio.device_name() {
                                Some(n) => format!("Playing on {n}"),
                                None => "Choose where sound plays".to_owned(),
                            });
                        if dev_resp.clicked() {
                            ui.ctx().data_mut(|d| d.insert_temp(egui::Id::unique("finale_devices"), audio::output_devices()));
                        }
                        egui::Popup::menu(&dev_resp).show(|ui| {
                            ui.set_min_width(260.0);
                            ui.label(RichText::new("Play sound on").size(12.0).color(MUTED()));
                            let names: Vec<String> = ui
                                .ctx()
                                .data(|d| d.get_temp(egui::Id::unique("finale_devices")))
                                .unwrap_or_default();
                            let default = audio::default_device_name().unwrap_or_else(|| "none".to_owned());
                            let following = self.output_device.is_none();
                            if ui.selectable_label(following, format!("System default ({default})")).clicked() {
                                device = Some(None);
                            }
                            ui.separator();
                            for n in names {
                                let on = self.output_device.as_deref() == Some(n.as_str());
                                if ui.selectable_label(on, &n).clicked() {
                                    device = Some(Some(n));
                                }
                            }
                        });

                        let np = icon_button(ui, Icon::Disc, 32.0, 17.0, self.np.open).on_hover_text("Now playing display (N)");
                        if np.clicked() {
                            toggle_np = true;
                        }

                        ui.add_space(8.0);
                        let in_queue = self.view == View::Queue;
                        let q = icon_button(ui, Icon::List, 32.0, 17.0, in_queue).on_hover_text("Queue (Q)");
                        if q.clicked() {
                            toggle_queue = true;
                        }
                        if !self.player.queue.is_empty() {
                            ui.label(
                                RichText::new(format!("{} / {}", self.player.pos + 1, self.player.queue.len()))
                                    .size(12.0)
                                    .color(MUTED()),
                            );
                        }
                        if let Some(s) = self.sleep {
                            let text = match s {
                                crate::app::Sleep::EndOfSong => "end of song".to_owned(),
                                crate::app::Sleep::At(t) => {
                                    let secs = t.saturating_duration_since(std::time::Instant::now()).as_secs();
                                    format!("{}:{:02}", secs / 60, secs % 60)
                                }
                            };
                            ui.label(RichText::new(text).size(12.0).color(GOLD()));
                            let (r, resp) = ui.allocate_exact_size(vec2(20.0, 24.0), Sense::click());
                            super::widgets::paint_icon(ui.painter(), Icon::Moon, r.center(), 15.0, GOLD());
                            if resp.on_hover_text("Sleep timer (Settings)").on_hover_cursor(CursorIcon::PointingHand).clicked() {
                                open_settings = true;
                            }
                        }
                    },
                );
            });

        if let Some(f) = seek_to {
            self.player.seek(f * dur);
        }
        if let Some(v) = new_volume {
            self.player.volume = v;
            self.player.muted = false;
        }
        if let Some(id) = like_toggle {
            self.toggle_like(id);
        }
        if let Some(a) = open_album {
            self.view = View::Album(a);
        }
        if let Some(a) = open_artist {
            self.open_artist(&a);
        }
        if toggle_np {
            self.toggle_now_playing();
        }
        if open_settings {
            self.view = View::Settings;
        }
        if toggle_queue {
            self.view = if self.view == View::Queue { View::Home } else { View::Queue };
        }
        if let Some(d) = device {
            self.set_output_device(d);
        }
    }
}
