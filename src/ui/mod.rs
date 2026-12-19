//! UI is split across files, each adding an `impl FinaleApp` block.

mod cards;
mod detail;
mod dialogs;
mod lyrics;
mod downloads;
mod home;
mod library;
mod now_playing;
mod player_bar;
mod queue;
mod settings;
mod sidebar;
mod tracklist;
pub mod widgets;

pub use downloads::DownloadDialog;
pub use tracklist::{ListMode, Selection};
pub use now_playing::{SharedNp, lock as lock_np};

use egui::{
    Align, Align2, Area, CornerRadius, FontId, Frame, Id, LayerId, Layout, Margin, Order, RichText, Stroke, Ui,
    UiBuilder, vec2,
};

use crate::app::{FinaleApp, View};
use crate::theme::*;
use widgets::{Icon, paint_icon, pill_button};

impl FinaleApp {
    pub fn main_panel(&mut self, root: &mut Ui) {
        egui::CentralPanel::default()
            .frame(Frame::new().fill(panel(BG())).inner_margin(Margin::ZERO))
            .show(root, |ui| {
                let no_music = self.lib.album_order(true).is_empty();
                if no_music && matches!(self.view, View::Home | View::Album(_) | View::Artist) {
                    self.empty_view(ui);
                    return;
                }
                match self.view {
                    View::Home => self.home_view(ui),
                    View::Search => self.search_view(ui),
                    View::Library => self.library_view(ui),
                    View::Queue => self.queue_view(ui),
                    View::Settings => self.settings_view(ui),
                    View::Downloads => self.downloads_view(ui),
                    View::Lyrics => self.lyrics_view(ui),
                    View::Liked | View::Album(_) | View::Playlist(_) | View::MyPlaylist(_) | View::Artist => {
                        self.detail_view(ui)
                    }
                }
            });
    }

    /// Your background picture, behind everything (cover-fit). The panels
    /// on top are see-through by the chosen strength.
    pub fn paint_background(&self, ui: &mut Ui) {
        let ctx = ui.ctx();
        let screen = ctx.content_rect();
        let p = ctx.layer_painter(LayerId::background());
        // Always opaque: the window itself may be able to show the desktop.
        p.rect_filled(screen.expand(2.0), 0, BG());
        let Some((tex, aspect)) = &self.background else { return };
        let sa = screen.aspect_ratio();
        let uv = if *aspect > sa {
            let w = sa / aspect;
            egui::Rect::from_min_max(egui::pos2(0.5 - w / 2.0, 0.0), egui::pos2(0.5 + w / 2.0, 1.0))
        } else {
            let h = aspect / sa;
            egui::Rect::from_min_max(egui::pos2(0.0, 0.5 - h / 2.0), egui::pos2(1.0, 0.5 + h / 2.0))
        };
        p.image(tex.id(), screen, uv, egui::Color32::WHITE);
    }

    /// Shown when there is no music at all: still scanning, or nothing found.
    fn empty_view(&mut self, ui: &mut Ui) {
        let scanning = self.scan.is_some();
        let area = ui.max_rect();
        let mut add_folder = false;
        let mut add_files = false;
        let mut reset = false;

        let col = egui::Rect::from_center_size(area.center(), vec2(520.0, 280.0));
        ui.scope_builder(UiBuilder::new().max_rect(col).layout(Layout::top_down(Align::Center)), |ui| {
            let (r, _) = ui.allocate_exact_size(vec2(64.0, 64.0), egui::Sense::hover());
            paint_icon(ui.painter(), Icon::Note, r.center(), 52.0, GOLD());
            ui.add_space(8.0);
            if scanning {
                ui.label(RichText::new("Loading your music\u{2026}").size(28.0).color(TEXT()));
                if let Some(job) = &self.scan {
                    let text = if job.total > 0 {
                        format!("{} of {} files", job.done, job.total)
                    } else {
                        "Looking for audio files".to_owned()
                    };
                    ui.label(RichText::new(text).size(14.0).color(MUTED()));
                }
            } else {
                ui.label(RichText::new("No music yet").size(28.0).color(TEXT()));
                ui.label(
                    RichText::new("Add a folder or some files, or drop them onto this window.")
                        .size(14.0)
                        .color(MUTED()),
                );
                ui.add_space(18.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 12.0;
                    let w: f32 = 250.0;
                    ui.add_space(((520.0 - w) * 0.5).max(0.0));
                    if pill_button(ui, "Add folder", true).clicked() {
                        add_folder = true;
                    }
                    if pill_button(ui, "Add files", false).clicked() {
                        add_files = true;
                    }
                });
                if self.has_sources() {
                    ui.add_space(14.0);
                    if pill_button(ui, "Back to demo library", false).clicked() {
                        reset = true;
                    }
                }
            }
        });

        if add_folder {
            self.add_folders_dialog();
        }
        if add_files {
            self.add_files_dialog();
        }
        if reset {
            self.forget_music();
        }
    }

    /// Toast messages and the "drop files here" hint, painted above everything.
    pub fn overlays(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let now = ctx.input(|i| i.time);

        if ctx.input(|i| !i.raw.hovered_files.is_empty()) {
            let screen = ctx.content_rect();
            let painter = ctx.layer_painter(LayerId::new(Order::Foreground, Id::unique("drop_hint")));
            painter.rect_filled(screen, 0, egui::Color32::from_black_alpha(200));
            let inner = screen.shrink(28.0);
            painter.rect_stroke(
                inner,
                CornerRadius::same(18),
                Stroke::new(2.0, GOLD()),
                egui::StrokeKind::Inside,
            );
            painter.text(
                inner.center() - vec2(0.0, 14.0),
                Align2::CENTER_CENTER,
                "Drop music here",
                FontId::proportional(34.0),
                TEXT(),
            );
            painter.text(
                inner.center() + vec2(0.0, 24.0),
                Align2::CENTER_CENTER,
                "Songs or whole folders are added to your library",
                FontId::proportional(15.0),
                MUTED(),
            );
        }

        if let Some(t) = &self.toast {
            if now >= t.until {
                self.toast = None;
                return;
            }
            let (text, error) = (t.text.clone(), t.error);
            ctx.request_repaint_after(std::time::Duration::from_secs_f64((t.until - now).clamp(0.05, 1.0)));
            Area::new(Id::unique("toast"))
                .order(Order::Tooltip)
                .anchor(Align2::CENTER_BOTTOM, vec2(0.0, -112.0))
                .interactable(false)
                .show(&ctx, |ui| {
                    Frame::new()
                        .fill(RAISED())
                        .stroke(Stroke::new(1.0, if error { ACCENT() } else { LINE() }))
                        .corner_radius(CornerRadius::same(10))
                        .inner_margin(Margin::symmetric(18, 12))
                        .show(ui, |ui| {
                            ui.set_max_width(560.0);
                            ui.label(RichText::new(text).size(14.0).color(if error { TEXT() } else { GOLD() }));
                        });
                });
        }
    }
}
