//! The player bar: one row, everything lined up on its middle. From the
//! left: the song (cover, title, artists, heart), the playback buttons, the
//! seek bar with times, then queue, lyrics, Now playing, sound output and
//! volume. In a narrow window the seek bar becomes a thin line along the
//! bar's top edge so the row still fits.

use egui::{
    Align, Align2, CornerRadius, CursorIcon, FontId, Frame, Label, Layout, Margin, Panel, Rect, RichText, Sense,
    Stroke, Ui, UiBuilder, pos2, vec2,
};

use super::widgets::{Icon, icon_button, play_button, seek_bar};
use crate::app::{FinaleApp, View};
use crate::art;
use crate::audio;
use crate::data::{fmt_time, split_artists};
use crate::player::Repeat;
use crate::theme::*;

/// Height of the bar.
const BAR_H: f32 = 76.0;
/// Space between the bar's groups.
const GAP: f32 = 14.0;
/// The playback buttons: shuffle, previous, play, next, repeat.
const CONTROLS_W: f32 = 32.0 + 34.0 + 44.0 + 34.0 + 32.0 + 4.0 * 10.0;
/// Narrower than this, the seek bar moves to the top edge.
const MIN_SEEK_W: f32 = 150.0;

impl FinaleApp {
    pub fn player_bar(&mut self, root: &mut Ui) {
        let mut open_album: Option<usize> = None;
        let mut open_artist: Option<String> = None;
        let mut open_settings = false;
        let mut toggle_queue = false;
        let mut toggle_lyrics = false;
        let mut toggle_np = false;
        let mut device: Option<Option<String>> = None;
        let mut like_toggle: Option<usize> = None;
        let mut seek_to: Option<f32> = None;
        let mut new_volume: Option<f32> = None;

        let cur = self.player.current();
        let dur = self.current_duration();
        let frac = if dur > 0.0 { self.player.elapsed / dur } else { 0.0 };

        Panel::bottom("player")
            .exact_size(BAR_H)
            .resizable(false)
            .frame(Frame::new().fill(panel(SIDEBAR())).inner_margin(Margin::symmetric(20, 0)))
            .show(root, |ui| {
                let area = ui.max_rect();
                ui.painter().hline(
                    (area.left() - 20.0)..=(area.right() + 20.0),
                    area.top(),
                    Stroke::new(1.0, LINE()),
                );

                // ---- Widths: song | buttons | seek | the rest ----------------------
                let w = area.width();
                let roomy = w > 900.0;
                let slider_w = if roomy { 100.0 } else { 64.0 };
                let show_count = roomy && !self.player.queue.is_empty();
                let sleep_w = if self.sleep.is_some() { 76.0 } else { 0.0 };
                let right_w = 5.0 * 32.0 + 5.0 * 6.0 + slider_w + if show_count { 46.0 } else { 0.0 } + sleep_w;
                let left_w = (w * 0.22).clamp(160.0, 300.0);
                let seek_w = w - left_w - CONTROLS_W - right_w - 3.0 * GAP;
                let inline_seek = seek_w >= MIN_SEEK_W;

                let mut x = area.left();
                let mut next_rect = |width: f32| {
                    let r = Rect::from_min_size(pos2(x, area.top()), vec2(width.max(0.0), area.height()));
                    x += width + GAP;
                    r
                };
                let left = next_rect(left_w);
                let mid = next_rect(CONTROLS_W);
                let seek = next_rect(seek_w);
                let right = Rect::from_min_max(pos2(area.right() - right_w, area.top()), area.max);
                let row = |r: Rect| UiBuilder::new().max_rect(r).layout(Layout::left_to_right(Align::Center));

                // ---- The song ----------------------------------------------------------
                ui.scope_builder(row(left), |ui| {
                    ui.spacing_mut().item_spacing.x = 10.0;
                    let Some(id) = cur else {
                        ui.label(RichText::new("Nothing playing").color(MUTED()));
                        return;
                    };
                    let (title, artist, album) = {
                        let t = &self.lib.tracks[id];
                        (t.title.clone(), t.artist.clone(), t.album)
                    };
                    let (cover, resp) = ui.allocate_exact_size(vec2(50.0, 50.0), Sense::click());
                    art::paint(ui.painter(), cover, self.lib.track_cover(id));
                    if resp.on_hover_cursor(CursorIcon::PointingHand).on_hover_text("Go to album").clicked() {
                        open_album = Some(album);
                    }
                    let text_w = (left_w - 50.0 - 32.0 - 2.0 * 10.0).max(40.0);
                    ui.allocate_ui_with_layout(vec2(text_w, 40.0), Layout::top_down(Align::LEFT), |ui| {
                        ui.set_width(text_w);
                        ui.spacing_mut().item_spacing.y = 2.0;
                        ui.add(Label::new(RichText::new(title).size(15.0).color(TEXT())).truncate());
                        // Each singer links to their page.
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 0.0;
                            let names = split_artists(&artist);
                            let count = names.len();
                            for (k, name) in names.into_iter().enumerate() {
                                let link = ui
                                    .add(
                                        Label::new(RichText::new(&name).size(12.5).color(MUTED()))
                                            .truncate()
                                            .sense(Sense::click()),
                                    )
                                    .on_hover_cursor(CursorIcon::PointingHand);
                                if link.hovered() {
                                    let r = link.rect;
                                    ui.painter().hline(r.x_range(), r.bottom() - 1.0, Stroke::new(1.0, MUTED()));
                                }
                                if link.clicked() {
                                    open_artist = Some(name);
                                }
                                if k + 1 < count {
                                    ui.label(RichText::new(", ").size(12.5).color(MUTED()));
                                }
                            }
                        });
                    });
                    let liked = self.liked.contains(&id);
                    let icon = if liked { Icon::HeartFilled } else { Icon::Heart };
                    if icon_button(ui, icon, 32.0, 17.0, false).on_hover_text("Like (L)").clicked() {
                        like_toggle = Some(id);
                    }
                });

                // ---- Playback buttons ------------------------------------------------
                ui.scope_builder(row(mid), |ui| {
                    ui.spacing_mut().item_spacing.x = 10.0;
                    if icon_button(ui, Icon::Shuffle, 32.0, 17.0, self.player.shuffle).on_hover_text("Shuffle (S)").clicked() {
                        self.player.shuffle = !self.player.shuffle;
                    }
                    if icon_button(ui, Icon::Prev, 34.0, 18.0, false).clicked() {
                        self.player.prev();
                    }
                    if play_button(ui, self.player.playing, 44.0).clicked() {
                        self.player.toggle();
                    }
                    if icon_button(ui, Icon::Next, 34.0, 18.0, false).clicked() {
                        self.player.next();
                    }
                    let (ri, ron) = match self.player.repeat {
                        Repeat::Off => (Icon::Repeat, false),
                        Repeat::All => (Icon::Repeat, true),
                        Repeat::One => (Icon::RepeatOne, true),
                    };
                    if icon_button(ui, ri, 32.0, 17.0, ron).on_hover_text("Repeat (R)").clicked() {
                        self.player.cycle_repeat();
                    }
                });

                // ---- Seek bar --------------------------------------------------------
                let small = |s: String| RichText::new(s).size(12.0).color(MUTED()).font(FontId::monospace(12.0));
                if inline_seek {
                    ui.scope_builder(row(seek), |ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        ui.add_sized([42.0, 18.0], Label::new(small(fmt_time(self.player.elapsed))));
                        seek_to = seek_bar(ui, frac, (seek.width() - 2.0 * 42.0 - 2.0 * 8.0).max(60.0));
                        ui.add_sized([42.0, 18.0], Label::new(small(fmt_time(dur))));
                    });
                } else {
                    // Narrow: the time in the row, the seek bar along the top edge.
                    if seek.width() >= 90.0 {
                        ui.scope_builder(row(seek), |ui| {
                            ui.label(small(format!("{} / {}", fmt_time(self.player.elapsed), fmt_time(dur))));
                        });
                    }
                    let line = Rect::from_min_max(
                        pos2(area.left() - 20.0, area.top() - 4.0),
                        pos2(area.right() + 20.0, area.top() + 6.0),
                    );
                    let resp = ui
                        .interact(line, ui.scope_id().with("top_seek"), Sense::click_and_drag())
                        .on_hover_cursor(CursorIcon::PointingHand);
                    let active = resp.hovered() || resp.dragged();
                    let h = if active { 4.0 } else { 2.0 };
                    let track = Rect::from_min_size(pos2(line.left(), area.top()), vec2(line.width(), h));
                    let p = ui.painter();
                    p.rect_filled(track, CornerRadius::ZERO, RAISED().gamma_multiply(1.5));
                    let fx = track.left() + track.width() * frac.clamp(0.0, 1.0);
                    p.rect_filled(Rect::from_min_max(track.min, pos2(fx, track.bottom())), CornerRadius::ZERO, ACCENT());
                    if active {
                        p.circle_filled(pos2(fx, track.center().y), 5.0, TEXT());
                    }
                    if (resp.clicked() || resp.dragged())
                        && let Some(pos) = resp.interact_pointer_pos()
                    {
                        seek_to = Some(((pos.x - track.left()) / track.width()).clamp(0.0, 1.0));
                    }
                }

                // ---- Queue, lyrics, display, sound output, volume -----------------
                ui.scope_builder(
                    UiBuilder::new().max_rect(right).layout(Layout::right_to_left(Align::Center)),
                    |ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        if let Some(v) = seek_bar(ui, self.player.effective_volume(), slider_w) {
                            new_volume = Some(v);
                        }
                        let vol_icon = if self.player.muted || self.player.volume <= 0.001 { Icon::Mute } else { Icon::Volume };
                        if icon_button(ui, vol_icon, 32.0, 18.0, false).on_hover_text("Mute (M)").clicked() {
                            self.player.muted = !self.player.muted;
                        }
                        // Sound output picker (also in Settings).
                        let dev_resp = icon_button(ui, Icon::Speaker, 32.0, 17.0, self.output_device.is_some())
                            .on_hover_text(match self.audio.device_name() {
                                Some(n) => format!("Playing on {n}"),
                                None => "Choose where sound plays".to_owned(),
                            });
                        if dev_resp.clicked() {
                            self.refresh_devices();
                        }
                        let names = self.devices.clone();
                        egui::Popup::menu(&dev_resp).show(|ui| {
                            ui.set_min_width(260.0);
                            ui.label(RichText::new("Play sound on").size(12.0).color(MUTED()));
                            let default = audio::default_device_name().unwrap_or_else(|| "none".to_owned());
                            if ui.selectable_label(self.output_device.is_none(), format!("System default ({default})")).clicked() {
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
                        if icon_button(ui, Icon::Disc, 32.0, 17.0, self.np.open).on_hover_text("Now playing display (N)").clicked() {
                            toggle_np = true;
                        }
                        let in_lyrics = self.view == View::Lyrics;
                        if icon_button(ui, Icon::Lyrics, 32.0, 17.0, in_lyrics).on_hover_text("Lyrics (Y)").clicked() {
                            toggle_lyrics = true;
                        }
                        let in_queue = self.view == View::Queue;
                        if icon_button(ui, Icon::List, 32.0, 17.0, in_queue).on_hover_text("Queue (Q)").clicked() {
                            toggle_queue = true;
                        }
                        if show_count {
                            ui.label(
                                RichText::new(format!("{} / {}", self.player.pos + 1, self.player.queue.len()))
                                    .size(12.0)
                                    .color(MUTED()),
                            );
                        }
                        if let Some(s) = self.sleep {
                            let text = match s {
                                crate::app::Sleep::EndOfSong => "end".to_owned(),
                                crate::app::Sleep::At(t) => {
                                    let secs = t.saturating_duration_since(std::time::Instant::now()).as_secs();
                                    format!("{}:{:02}", secs / 60, secs % 60)
                                }
                            };
                            let (r, resp) = ui.allocate_exact_size(vec2(64.0, 24.0), Sense::click());
                            let p = ui.painter();
                            super::widgets::paint_icon(p, Icon::Moon, pos2(r.left() + 10.0, r.center().y), 15.0, GOLD());
                            p.text(pos2(r.left() + 22.0, r.center().y), Align2::LEFT_CENTER, text, FontId::proportional(12.0), GOLD());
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
        if toggle_lyrics {
            self.view = if self.view == View::Lyrics { View::Home } else { View::Lyrics };
        }
        if let Some(d) = device {
            self.set_output_device(d);
        }
    }
}
