//! The play queue: what's playing now and what comes next.

use egui::{Frame, Margin, RichText, ScrollArea, Ui};

use super::home::section_title;
use super::tracklist::ListMode;
use super::widgets::pill_button;
use crate::app::FinaleApp;
use crate::data::fmt_minutes;
use crate::theme::*;

impl FinaleApp {
    pub fn queue_view(&mut self, ui: &mut Ui) {
        let mut clear = false;
        ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            Frame::new().inner_margin(Margin::symmetric(32, 28)).show(ui, |ui| {
                ui.label(RichText::new("Queue").size(34.0).color(TEXT()));
                let Some(cur) = self.player.current() else {
                    ui.add_space(10.0);
                    ui.label(
                        RichText::new("Nothing in the queue. Play something, or right-click a song and choose \u{201C}Add to queue\u{201D}.")
                            .size(15.0)
                            .color(MUTED()),
                    );
                    return;
                };
                let pos = self.player.pos;

                section_title(ui, "Now playing");
                ui.add_space(4.0);
                self.track_list_in(ui, &[cur], true, true, ListMode::Queue { first: pos });

                let upcoming: Vec<usize> = self.player.queue[self.player.upcoming()].to_vec();
                ui.add_space(18.0);
                ui.horizontal(|ui| {
                    let title = if upcoming.is_empty() {
                        "Next up".to_owned()
                    } else {
                        format!("Next up  \u{00B7}  {} songs, {}", upcoming.len(), fmt_minutes(self.lib.total_secs(&upcoming)))
                    };
                    ui.label(RichText::new(title).size(22.0).color(TEXT()));
                    if !upcoming.is_empty() {
                        ui.add_space(12.0);
                        if pill_button(ui, "Clear", false).on_hover_text("Remove every song after this one").clicked() {
                            clear = true;
                        }
                    }
                });
                if self.player.shuffle && upcoming.len() > self.player.pinned() + 1 {
                    ui.label(
                        RichText::new("Shuffle is on: after any \u{201C}Play next\u{201D} songs, the rest play in random order.")
                            .size(13.0)
                            .color(MUTED()),
                    );
                }
                ui.add_space(4.0);
                if upcoming.is_empty() {
                    ui.label(
                        RichText::new("Nothing after this song. Right-click any song and choose \u{201C}Play next\u{201D} or \u{201C}Add to queue\u{201D}.")
                            .size(14.0)
                            .color(MUTED()),
                    );
                } else {
                    self.track_list_in(ui, &upcoming, true, true, ListMode::Queue { first: pos + 1 });
                    ui.add_space(8.0);
                    ui.label(RichText::new("Right-click a song to move it or take it out of the queue.").size(12.5).color(MUTED()));
                }
                ui.add_space(24.0);
            });
        });
        if clear {
            self.player.clear_upcoming();
        }
    }
}
