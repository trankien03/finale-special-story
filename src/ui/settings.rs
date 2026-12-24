//! The Settings page: color theme, background picture, "Now playing"
//! display, interface size, sleep timer and startup.

use std::time::{Duration, Instant};

use egui::{
    Align2, Color32, CornerRadius, CursorIcon, FontId, Frame, Margin, Rect, RichText, ScrollArea, Sense, Slider,
    Stroke, Ui, color_picker::Alpha, pos2, vec2,
};

use super::library::chip;
use super::widgets::pill_button;
use crate::app::{FinaleApp, Sleep};
use crate::state::{Animation, Effects, StartPage};
use crate::theme::{self, ThemeColors, *};

fn c32(c: [u8; 3]) -> Color32 {
    Color32::from_rgb(c[0], c[1], c[2])
}

/// A titled card that holds one group of settings.
fn card(ui: &mut Ui, title: &str, subtitle: &str, add: impl FnOnce(&mut Ui)) {
    Frame::new()
        .fill(panel(SURFACE()))
        .stroke(Stroke::new(1.0, LINE()))
        .corner_radius(CornerRadius::same(14))
        .inner_margin(Margin::same(20))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 8.0;
            ui.label(RichText::new(title).size(20.0).color(TEXT()));
            if !subtitle.is_empty() {
                ui.label(RichText::new(subtitle).size(13.0).color(MUTED()));
            }
            ui.add_space(4.0);
            add(ui);
        });
    ui.add_space(14.0);
}

/// A theme swatch: background, accent and highlight, with the name in the
/// theme's own text color. Returns true when clicked.
fn swatch(ui: &mut Ui, name: &str, c: &ThemeColors, selected: bool) -> bool {
    let (rect, resp) = ui.allocate_exact_size(vec2(150.0, 86.0), Sense::click());
    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(10), c32(c.background));
    let stroke = if selected {
        Stroke::new(2.5, GOLD())
    } else if resp.hovered() {
        Stroke::new(1.5, TEXT())
    } else {
        Stroke::new(1.0, LINE())
    };
    p.rect_stroke(rect, CornerRadius::same(10), stroke, egui::StrokeKind::Inside);
    p.circle_filled(pos2(rect.left() + 22.0, rect.top() + 24.0), 10.0, c32(c.accent));
    p.circle_filled(pos2(rect.left() + 46.0, rect.top() + 24.0), 10.0, c32(c.highlight));
    let bar = Rect::from_min_size(pos2(rect.left() + 64.0, rect.top() + 20.0), vec2(70.0, 8.0));
    p.rect_filled(bar, CornerRadius::same(4), c32(c.text).gamma_multiply(0.35));
    p.text(
        pos2(rect.left() + 14.0, rect.bottom() - 14.0),
        Align2::LEFT_BOTTOM,
        name,
        FontId::proportional(14.0),
        c32(c.text),
    );
    resp.clicked()
}

/// What a see-through card shows behind it, on the app and on the desktop.
fn card_note(see_through: bool, after_restart: bool, popout: bool) -> &'static str {
    match (see_through, after_restart, popout) {
        (true, ..) => "At 0% only the animation, the song and the controls float, on the app or on your desktop.",
        (false, true, true) => {
            "At 0% only the animation, the song and the controls float. Restart Finale to let the pop-out window show your desktop behind it."
        }
        (false, true, false) => {
            "At 0% only the animation, the song and the controls float. To see your desktop behind it too, pop it out and restart Finale."
        }
        (false, false, _) => {
            "At 0% only the animation, the song and the controls float. (With this graphics mode the pop-out window can't show the desktop behind it.)"
        }
    }
}

pub fn pct(v: f64, _: std::ops::RangeInclusive<usize>) -> String {
    format!("{:.0}%", v * 100.0)
}

impl FinaleApp {
    pub fn settings_view(&mut self, ui: &mut Ui) {
        let mut restyle = false;
        let mut choose_bg = false;
        let mut remove_bg = false;
        let mut choose_gif = false;
        let mut sleep: Option<Option<Sleep>> = None;
        let mut device: Option<Option<String>> = None;
        let mut refresh_devices = false;

        ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            Frame::new().inner_margin(Margin::symmetric(32, 28)).show(ui, |ui| {
                ui.label(RichText::new("Settings").size(34.0).color(TEXT()));
                ui.add_space(10.0);

                // ---- Color theme ------------------------------------------------------
                card(ui, "Color theme", "Pick a preset, or make your own from four colors.", |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = vec2(10.0, 10.0);
                        for (i, (name, colors)) in theme::PRESETS.iter().enumerate() {
                            if swatch(ui, name, colors, self.appearance.preset == Some(i)) {
                                self.appearance.preset = Some(i);
                                self.appearance.custom = *colors;
                                restyle = true;
                            }
                        }
                        let custom = self.appearance.custom;
                        if swatch(ui, "Custom", &custom, self.appearance.preset.is_none()) {
                            self.appearance.preset = None;
                            restyle = true;
                        }
                    });
                    ui.add_space(6.0);
                    ui.label(RichText::new("Your colors").size(14.0).color(TEXT()));
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        let mut colors = self.appearance.colors();
                        let mut edited = false;
                        for (label, field) in [
                            ("Background", &mut colors.background),
                            ("Text", &mut colors.text),
                            ("Accent", &mut colors.accent),
                            ("Highlight", &mut colors.highlight),
                        ] {
                            let mut c = c32(*field);
                            if egui::color_picker::color_edit_button_srgba(ui, &mut c, Alpha::Opaque).changed() {
                                *field = [c.r(), c.g(), c.b()];
                                edited = true;
                            }
                            ui.label(RichText::new(label).color(MUTED()));
                            ui.add_space(14.0);
                        }
                        if edited {
                            // Editing any color switches to your own theme.
                            self.appearance.custom = colors;
                            self.appearance.preset = None;
                            restyle = true;
                        }
                    });
                });

                // ---- Background picture ----------------------------------------------
                card(ui, "Background picture", "A picture behind the whole app. Lower strength keeps text easier to read.", |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 16.0;
                        let (thumb, _) = ui.allocate_exact_size(vec2(192.0, 108.0), Sense::hover());
                        let p = ui.painter();
                        match &self.background {
                            Some((tex, aspect)) => {
                                let ta = thumb.aspect_ratio();
                                let uv = if *aspect > ta {
                                    let w = ta / aspect;
                                    Rect::from_min_max(pos2(0.5 - w / 2.0, 0.0), pos2(0.5 + w / 2.0, 1.0))
                                } else {
                                    let h = aspect / ta;
                                    Rect::from_min_max(pos2(0.0, 0.5 - h / 2.0), pos2(1.0, 0.5 + h / 2.0))
                                };
                                p.image(tex.id(), thumb, uv, Color32::WHITE);
                            }
                            None => {
                                p.rect_filled(thumb, CornerRadius::same(8), RAISED());
                                let msg = if self.appearance.background.is_some() { "Loading\u{2026}" } else { "No picture" };
                                p.text(thumb.center(), Align2::CENTER_CENTER, msg, FontId::proportional(13.0), MUTED());
                            }
                        }
                        p.rect_stroke(thumb, CornerRadius::same(8), Stroke::new(1.0, LINE()), egui::StrokeKind::Inside);
                        ui.vertical(|ui| {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 10.0;
                                if pill_button(ui, "Choose picture\u{2026}", true).clicked() {
                                    choose_bg = true;
                                }
                                if self.appearance.background.is_some() && pill_button(ui, "Remove", false).clicked() {
                                    remove_bg = true;
                                }
                            });
                            ui.add_space(6.0);
                            ui.label(RichText::new("Picture strength").color(MUTED()));
                            let r = ui.add(
                                Slider::new(&mut self.appearance.background_strength, 0.0..=0.9)
                                    .custom_formatter(pct)
                                    .step_by(0.01),
                            );
                            if r.changed() {
                                restyle = true;
                            }
                            ui.label(RichText::new("PNG, JPEG, WebP or GIF (the first frame).").size(12.0).color(MUTED()));
                        });
                    });
                });

                // ---- Now playing display ----------------------------------------------
                card(
                    ui,
                    "Now playing display",
                    "An anime-style card with an animation and the playing song. No window bar: drag it anywhere to move it, drag its edges to resize, right-click it for quick options. Shortcut: N.",
                    |ui| {
                        let mut changed = false;
                        changed |= ui.checkbox(&mut self.np.open, "Show the Now playing display").changed();
                        changed |= ui.checkbox(&mut self.np.popout, "Pop it out onto the desktop").changed();
                        ui.add_enabled_ui(self.np.popout, |ui| {
                            changed |= ui.checkbox(&mut self.np.on_top, "Keep it above other windows").changed();
                        });
                        ui.add_space(4.0);
                        ui.label(RichText::new("Opacity").size(14.0).color(TEXT()));
                        changed |= ui
                            .add(Slider::new(&mut self.np.opacity, 0.2..=1.0).custom_formatter(pct))
                            .on_hover_text("Ctrl + mouse wheel over the display does this too")
                            .changed();
                        ui.label(RichText::new("Card behind the animation").size(14.0).color(TEXT()));
                        changed |= ui.add(Slider::new(&mut self.np.background, 0.0..=1.0).custom_formatter(pct)).changed();
                        let note = card_note(
                            crate::render::transparent_windows(),
                            crate::render::transparent_after_restart(),
                            self.np.popout,
                        );
                        ui.label(RichText::new(note).size(12.0).color(MUTED()));
                        ui.add_space(4.0);
                        ui.label(RichText::new("Effects").size(14.0).color(TEXT()));
                        ui.horizontal_wrapped(|ui| {
                            for (label, e) in [
                                ("Sakura petals", Effects::Sakura),
                                ("Sparkles", Effects::Sparkles),
                                ("Music notes", Effects::Notes),
                                ("Off", Effects::Off),
                            ] {
                                if chip(ui, label, self.np.effects == e) {
                                    self.np.effects = e;
                                    changed = true;
                                }
                            }
                        });
                        ui.add_space(4.0);
                        ui.label(RichText::new("Smoothness").size(14.0).color(TEXT()));
                        ui.horizontal_wrapped(|ui| {
                            for (label, fps) in [("30 fps", 30), ("60 fps", 60), ("Screen rate", 0)] {
                                if chip(ui, label, self.np.fps == fps) {
                                    self.np.fps = fps;
                                    changed = true;
                                }
                            }
                        });
                        ui.label(
                            RichText::new("30 fps looks smooth and uses the least of your graphics card. Screen rate follows your monitor (up to 144 times a second or more).")
                                .size(12.0)
                                .color(MUTED()),
                        );
                        ui.add_space(4.0);
                        ui.label(RichText::new("Animation").size(14.0).color(TEXT()));
                        ui.horizontal_wrapped(|ui| {
                            for (label, a) in [
                                ("Vinyl record", Animation::Vinyl),
                                ("Dancing bars", Animation::Bars),
                                ("Album cover", Animation::Cover),
                                ("My GIF", Animation::Gif),
                            ] {
                                if chip(ui, label, self.np.animation == a) {
                                    self.np.animation = a;
                                    changed = true;
                                    if a == Animation::Gif && self.np.gif.is_none() {
                                        choose_gif = true;
                                    }
                                }
                            }
                        });
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 10.0;
                            if pill_button(ui, "Choose GIF\u{2026}", false).clicked() {
                                choose_gif = true;
                            }
                            let anim = crate::ui::lock_np(&self.np_model).anim.as_ref().map(|a| (a.frames.len(), a.total));
                            let status = match (&self.np.gif, anim) {
                                (None, _) => "No GIF chosen yet".to_owned(),
                                (Some(_), None) => "Loading\u{2026}".to_owned(),
                                (Some(_), Some((1, _))) => "A still picture".to_owned(),
                                (Some(_), Some((n, total))) => format!("{n} frames, {total:.1} s loop"),
                            };
                            ui.label(RichText::new(status).color(MUTED()));
                        });
                        ui.label(RichText::new("GIF or animated WebP, or a PNG / JPEG picture.").size(12.0).color(MUTED()));
                        changed |= ui.checkbox(&mut self.np.animate_when_paused, "Keep animating while the music is paused").changed();
                        changed |= ui.checkbox(&mut self.np.show_info, "Show the song and controls under the animation").changed();
                        if ui.button("Reset its size and place").clicked() {
                            self.np.size = crate::state::NowPlayingSettings::default().size;
                            self.np.window_pos = None;
                            self.np_window_start = None;
                            // The in-app panel remembers its own size; forget it.
                            ui.ctx().memory_mut(|m| m.reset_areas());
                            changed = true;
                        }
                        if changed {
                            self.mark_dirty();
                        }
                    },
                );

                // ---- Sound output -----------------------------------------------------
                if self.devices.is_empty() {
                    self.refresh_devices();
                }
                card(ui, "Sound output", "Where Finale plays sound. \u{201C}System default\u{201D} follows Windows when you plug in headphones.", |ui| {
                    let default = crate::audio::default_device_name().unwrap_or_else(|| "none".to_owned());
                    if ui.radio(self.output_device.is_none(), format!("System default  ({default})")).clicked() {
                        device = Some(None);
                    }
                    for n in self.devices.clone() {
                        let on = self.output_device.as_deref() == Some(n.as_str());
                        if ui.radio(on, &n).clicked() {
                            device = Some(Some(n));
                        }
                    }
                    if let Some(want) = &self.output_device {
                        if !self.devices.contains(want) {
                            ui.label(RichText::new(format!("\u{201C}{want}\u{201D} isn't connected now, so the default plays.")).size(12.5).color(GOLD()));
                        }
                    }
                    ui.horizontal(|ui| {
                        if ui.button("Refresh list").clicked() {
                            refresh_devices = true;
                        }
                        let now = self.audio.device_name().unwrap_or("nothing");
                        ui.label(RichText::new(format!("Playing on: {now}")).size(12.5).color(MUTED()));
                    });
                });

                // ---- Lyrics -----------------------------------------------------------
                card(ui, "Lyrics", "Shown on the Lyrics page (Y, or the microphone in the player bar). Time-synced lyrics play karaoke-style.", |ui| {
                    let mut changed = false;
                    changed |= ui
                        .checkbox(&mut self.lyrics_settings.online, "Look lyrics up online (LRCLIB, lrclib.net)")
                        .changed();
                    ui.label(
                        RichText::new("Sends only the song's title and first artist, while lyrics are on screen. Answers are kept, so each song is looked up once. Lyrics in the song file or a .lrc file next to it are always used first.")
                            .size(12.0)
                            .color(MUTED()),
                    );
                    changed |= ui
                        .checkbox(&mut self.lyrics_settings.karaoke, "Show the line being sung on the Now playing display")
                        .changed();
                    if changed {
                        self.mark_dirty();
                    }
                });

                // ---- Interface size ---------------------------------------------------
                card(ui, "Interface size", "Makes everything bigger or smaller. Ctrl + plus / minus works too.", |ui| {
                    let mut scale = self.appearance.ui_scale;
                    let r = ui.add(Slider::new(&mut scale, 0.75..=1.5).custom_formatter(pct).step_by(0.05));
                    // Apply when you let go, so the slider doesn't jump under the pointer.
                    self.appearance.ui_scale = scale;
                    if r.drag_stopped() || (r.changed() && !r.dragged()) {
                        restyle = true;
                    }
                });

                // ---- Sleep timer ------------------------------------------------------
                card(ui, "Sleep timer", "Pause the music after a while.", |ui| {
                    ui.horizontal_wrapped(|ui| {
                        if chip(ui, "Off", self.sleep.is_none()) {
                            sleep = Some(None);
                        }
                        for mins in [15u64, 30, 45, 60, 90] {
                            if chip(ui, &format!("{mins} min"), false) {
                                sleep = Some(Some(Sleep::At(Instant::now() + Duration::from_secs(mins * 60))));
                            }
                        }
                        if chip(ui, "End of song", self.sleep == Some(Sleep::EndOfSong)) {
                            sleep = Some(Some(Sleep::EndOfSong));
                        }
                    });
                    let status = match self.sleep {
                        None => "Off".to_owned(),
                        Some(Sleep::EndOfSong) => "Pausing when this song ends".to_owned(),
                        Some(Sleep::At(t)) => {
                            let s = t.saturating_duration_since(Instant::now()).as_secs();
                            format!("Pausing in {}:{:02}", s / 60, s % 60)
                        }
                    };
                    ui.label(RichText::new(status).color(GOLD()));
                });

                // ---- Startup ----------------------------------------------------------
                card(ui, "When Finale starts", "", |ui| {
                    ui.label(RichText::new("Open on").color(MUTED()));
                    ui.horizontal_wrapped(|ui| {
                        for (label, page) in [
                            ("Home", StartPage::Home),
                            ("Your Library", StartPage::Library),
                            ("Liked Songs", StartPage::Liked),
                            ("Queue", StartPage::Queue),
                        ] {
                            if chip(ui, label, self.startup.page == page) {
                                self.startup.page = page;
                                self.mark_dirty();
                            }
                        }
                    });
                    if ui.checkbox(&mut self.startup.resume, "Pick up where I left off (same song, same spot, paused)").changed() {
                        self.mark_dirty();
                    }
                });

                // ---- Shortcuts --------------------------------------------------------
                card(ui, "Keyboard shortcuts", "", |ui| {
                    egui::Grid::new("shortcuts").num_columns(2).spacing(vec2(28.0, 6.0)).show(ui, |ui| {
                        for (k, what) in [
                            ("Space", "Play / pause"),
                            ("\u{2190} / \u{2192}", "Back / forward 5 seconds"),
                            ("Ctrl + \u{2190} / \u{2192}", "Previous / next song"),
                            ("Ctrl + \u{2191} / \u{2193}", "Volume up / down"),
                            ("M", "Mute"),
                            ("S / R", "Shuffle / repeat"),
                            ("L", "Like the playing song"),
                            ("Q", "Show the queue"),
                            ("Y", "Show the lyrics"),
                            ("N", "Show the Now playing display"),
                            ("Ctrl + F", "Search"),
                            ("Ctrl + A", "Select every song in a list"),
                            ("Ctrl / Shift + click", "Select several songs"),
                            ("Delete", "Remove selected songs from a playlist or the queue"),
                            ("Esc", "Clear the selection"),
                        ] {
                            ui.label(RichText::new(k).color(GOLD()).font(FontId::monospace(13.0)));
                            ui.label(RichText::new(what).color(TEXT()));
                            ui.end_row();
                        }
                    });
                });
            });
        });

        if restyle {
            self.apply_appearance();
        }
        if refresh_devices {
            self.refresh_devices();
        }
        if let Some(d) = device {
            self.set_output_device(d);
        }
        if choose_bg {
            self.choose_background();
        }
        if remove_bg {
            self.remove_background();
        }
        if choose_gif {
            self.choose_gif();
        }
        if let Some(s) = sleep {
            self.set_sleep(s);
        }
        if self.sleep.is_some() {
            ui.ctx().request_repaint_after(Duration::from_secs(1));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_card_note_says_when_the_desktop_can_show() {
        assert!(card_note(true, false, true).contains("on your desktop"));
        assert!(card_note(false, true, true).contains("Restart Finale to let"));
        // Docked: it can be see-through, it just isn't yet.
        let docked = card_note(false, true, false);
        assert!(docked.contains("pop it out and restart") && !docked.contains("can't"), "{docked}");
        // OpenGL / Vulkan: a restart won't help.
        for popout in [false, true] {
            let never = card_note(false, false, popout);
            assert!(never.contains("can't") && !never.to_lowercase().contains("restart"), "{never}");
        }
    }
}
