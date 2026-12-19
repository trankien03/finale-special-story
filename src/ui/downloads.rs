//! "Download from link": the window you paste a link into, and the
//! Downloads page that follows the songs as they arrive.

use std::sync::mpsc::{Receiver, TryRecvError};

use egui::{
    Align, Color32, ColorImage, ComboBox, CornerRadius, CursorIcon, FontId, Frame, Id, Key, Layout, Margin,
    Rect, RichText, ScrollArea, Sense, Stroke, TextEdit, TextureHandle, Ui, pos2, vec2,
};

use super::library::chip;
use super::widgets::{Icon, paint_icon, pill_button, text_at};
use crate::app::{FinaleApp, FolderFor, Have, Pick, View, fmt_bytes, open_folder, show_in_folder, status_text};
use crate::art::{self, Cover};
use crate::data::fmt_time;
use crate::download::ytdlp::video_in_playlist;
use crate::download::{JobState, Lookup, Overrides, lookup_async, preview_async};
use crate::state::{AudioFormat, default_download_dir};
use crate::theme::*;

/// The playlist chosen in the window.
#[derive(Clone, PartialEq)]
enum Target {
    None,
    Existing(String),
    New,
}

struct Row {
    checked: bool,
    have: Have,
}

/// The "Download from link" window.
pub struct DownloadDialog {
    url: String,
    /// The link (and playlist choice) the result shown is for.
    looked_up: Option<String>,
    pending: Option<(Receiver<Result<Lookup, String>>, String)>,
    /// For a song inside a playlist: get the whole playlist.
    whole_playlist: bool,
    result: Option<Lookup>,
    error: Option<String>,
    rows: Vec<Row>,
    /// Single song: the names to save it under.
    title: String,
    artist: String,
    preview: Option<TextureHandle>,
    preview_rx: Option<Receiver<Option<ColorImage>>>,
    target: Target,
    new_name: String,
    focus: bool,
}

#[derive(Default)]
struct Act {
    lookup: bool,
    close: bool,
    download: bool,
    install: bool,
    pick_tools: bool,
    pick_folder: bool,
    reset_folder: bool,
    see_downloads: bool,
}

fn small(text: impl Into<String>) -> RichText {
    RichText::new(text).size(13.0).color(MUTED())
}

fn text_field(ui: &mut Ui, label: &str, text: &mut String, hint: &str) {
    ui.label(small(label));
    ui.add(
        TextEdit::singleline(text)
            .hint_text(hint)
            .font(FontId::proportional(15.0))
            .margin(Margin::symmetric(10, 7))
            .desired_width(f32::INFINITY),
    );
}

/// A pill button that can be greyed out.
fn pill_if(ui: &mut Ui, enabled: bool, label: &str, filled: bool) -> bool {
    ui.add_enabled_ui(enabled, |ui| {
        if !enabled {
            ui.multiply_opacity(0.4);
        }
        pill_button(ui, label, filled).clicked()
    })
    .inner
}

/// The picture of the song or playlist (or a placeholder while it loads).
fn preview_cover(d: &DownloadDialog) -> Cover {
    let seed = d.looked_up.as_deref().map(crate::data::fnv1a).unwrap_or(0);
    Cover { tex: d.preview.as_ref().map(|t| t.id()), ..Cover::generated((seed % 1000) as f32 / 1000.0, (seed >> 10) as u8 % 4) }
}

fn have_note(app: &FinaleApp, have: &Have) -> Option<String> {
    match have {
        Have::No => None,
        Have::Library(id) => {
            let t = &app.lib.tracks[*id];
            Some(format!("Already in your library as \u{201C}{}\u{201D} by {}", t.title, t.artist))
        }
        Have::File(path) => {
            let name = std::path::Path::new(path).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            Some(format!("Downloaded before: {name}"))
        }
        Have::Queued => Some("Already in your Downloads list.".to_owned()),
    }
}

fn badge(have: &Have, unavailable: bool) -> Option<&'static str> {
    if unavailable {
        return Some("Unavailable");
    }
    match have {
        Have::No => None,
        Have::Library(_) => Some("In library"),
        Have::File(_) => Some("Downloaded before"),
        Have::Queued => Some("In downloads"),
    }
}

/// A clickable checkbox row of a playlist: name, badge and length.
fn entry_row(ui: &mut Ui, row: &mut Row, text: &str, badge: Option<&str>, secs: Option<u32>, enabled: bool) {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::click());
    let resp = if enabled { resp.on_hover_cursor(CursorIcon::PointingHand) } else { resp };
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, enabled, row.checked, text));
    if enabled && resp.clicked() {
        row.checked = !row.checked;
    }
    let p = ui.painter();
    if enabled && resp.hovered() {
        p.rect_filled(rect, CornerRadius::same(6), HOVER());
    }
    let alpha = if enabled { 1.0 } else { 0.4 };
    let b = Rect::from_center_size(pos2(rect.left() + 16.0, rect.center().y), vec2(16.0, 16.0));
    if row.checked && enabled {
        p.rect_filled(b, CornerRadius::same(4), ACCENT());
        let c = b.center();
        p.line(
            vec![pos2(c.x - 4.5, c.y), pos2(c.x - 1.2, c.y + 3.5), pos2(c.x + 4.5, c.y - 3.5)],
            Stroke::new(2.0, ON_ACCENT()),
        );
    } else {
        p.rect_stroke(b, CornerRadius::same(4), Stroke::new(1.5, MUTED().gamma_multiply(alpha)), egui::StrokeKind::Inside);
    }
    let mut right = rect.right() - 8.0;
    if let Some(s) = secs {
        let g = p.layout_no_wrap(fmt_time(s as f32), FontId::proportional(12.5), MUTED());
        right -= g.size().x;
        p.galley(pos2(right, rect.center().y - g.size().y / 2.0), g, MUTED());
        right -= 12.0;
    }
    if let Some(bt) = badge {
        let color = if enabled { GOLD() } else { MUTED() };
        let g = p.layout_no_wrap(bt.to_owned(), FontId::proportional(11.5), color);
        let pill = Rect::from_min_size(pos2(right - g.size().x - 14.0, rect.center().y - 9.0), vec2(g.size().x + 14.0, 18.0));
        p.rect_stroke(pill, CornerRadius::same(9), Stroke::new(1.0, color.gamma_multiply(0.6)), egui::StrokeKind::Inside);
        p.galley(pill.center() - g.size() / 2.0, g, color);
        right = pill.left() - 10.0;
    }
    let left = rect.left() + 34.0;
    let color = if row.checked && enabled { TEXT() } else { MUTED().gamma_multiply(alpha.max(0.7)) };
    let font = FontId::proportional(14.0);
    let h = ui.fonts_mut(|f| f.row_height(&font));
    text_at(p, pos2(left, rect.center().y - h / 2.0), text, font, color, right - left);
}

impl FinaleApp {
    /// Open the window, optionally with a link already in it.
    pub fn open_download_dialog(&mut self, url: Option<String>) {
        self.refresh_tools();
        let target = match &self.dl.playlist {
            Some(n) if self.playlists.iter().any(|p| &p.name == n) => Target::Existing(n.clone()),
            _ => Target::None,
        };
        self.download_dialog = Some(Box::new(DownloadDialog {
            url: url.clone().unwrap_or_default(),
            looked_up: None,
            pending: None,
            whole_playlist: false,
            result: None,
            error: None,
            rows: Vec::new(),
            title: String::new(),
            artist: String::new(),
            preview: None,
            preview_rx: None,
            target,
            new_name: String::new(),
            focus: true,
        }));
        if url.is_some() && self.tools.ready() {
            if let Some(mut d) = self.download_dialog.take() {
                self.start_lookup(&mut d);
                self.download_dialog = Some(d);
            }
        }
    }

    fn start_lookup(&mut self, d: &mut DownloadDialog) {
        let url = d.url.trim().to_owned();
        if url.is_empty() || !self.tools.ready() {
            return;
        }
        let choice = video_in_playlist(&url).then_some(d.whole_playlist);
        d.error = None;
        d.pending = Some((lookup_async(self.egui_ctx(), self.tools.clone(), url.clone(), choice), url));
    }

    fn lookup_arrived(&mut self, d: &mut DownloadDialog, lookup: Lookup, url: String) {
        let ctx = self.egui_ctx();
        let index = self.song_index();
        d.rows = lookup
            .entries
            .iter()
            .map(|e| {
                let have = if e.unavailable { Have::No } else { self.have(e, &index) };
                let checked = !e.unavailable && !(self.dl.skip_existing && have.yes());
                Row { checked, have }
            })
            .collect();
        if let Some(e) = lookup.entries.first().filter(|_| !lookup.is_playlist) {
            d.title = e.meta.title.clone();
            d.artist = e.meta.artist.clone();
        }
        if d.new_name.trim().is_empty() || d.result.is_some() {
            d.new_name = if lookup.is_playlist { lookup.title.clone() } else { self.next_playlist_name() };
        }
        d.preview = None;
        d.preview_rx = lookup.thumbnail.clone().map(|u| preview_async(ctx.clone(), u));
        d.looked_up = Some(url);
        d.error = None;
        d.result = Some(lookup);
    }

    /// The "Download from link" window, when open.
    pub fn download_window(&mut self, ui: &mut Ui) {
        let Some(mut d) = self.download_dialog.take() else { return };
        let ctx = ui.ctx().clone();

        // Answers from the background.
        if let Some((rx, url)) = &d.pending {
            match rx.try_recv() {
                Ok(r) => {
                    let url = url.clone();
                    d.pending = None;
                    match r {
                        Ok(l) => self.lookup_arrived(&mut d, l, url),
                        Err(e) => {
                            d.error = Some(e);
                            d.result = None;
                            d.rows.clear();
                        }
                    }
                }
                Err(TryRecvError::Disconnected) => {
                    d.pending = None;
                    d.error = Some("The look-up stopped unexpectedly.".to_owned());
                }
                Err(TryRecvError::Empty) => {}
            }
        }
        if let Some(rx) = &d.preview_rx {
            match rx.try_recv() {
                Ok(img) => {
                    d.preview_rx = None;
                    d.preview = img.map(|img| ctx.load_texture("download-preview", img, egui::TextureOptions::LINEAR));
                }
                Err(TryRecvError::Disconnected) => d.preview_rx = None,
                Err(TryRecvError::Empty) => {}
            }
        }

        let mut act = Act::default();
        let ready = self.tools.ready();
        let playlist_names: Vec<String> = self.playlists.iter().map(|p| p.name.clone()).collect();
        let folder = self.dl.folder();
        let mut format = self.dl.format;
        let mut skip_existing = self.dl.skip_existing;
        let notes: Vec<Option<String>> = d.rows.iter().map(|r| have_note(self, &r.have)).collect();
        let installing = self.dl_install_progress;
        let install_error = self.dl_install_error.clone();
        let missing: Vec<&str> = [("yt-dlp", self.tools.yt_dlp.is_none()), ("ffmpeg", self.tools.ffmpeg_dir.is_none())]
            .into_iter()
            .filter_map(|(n, m)| m.then_some(n))
            .collect();
        let any_downloads = !self.downloads.is_empty();

        let frame = Frame::new()
            .fill(SURFACE())
            .stroke(Stroke::new(1.0, LINE()))
            .corner_radius(CornerRadius::same(14))
            .inner_margin(Margin::same(24));
        egui::Modal::new(Id::unique("download_dialog"))
            .frame(frame)
            .backdrop_color(Color32::from_black_alpha(170))
            .show(&ctx, |ui| {
                ui.set_width(620.0);
                ui.spacing_mut().item_spacing.y = 6.0;
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(vec2(30.0, 30.0), Sense::hover());
                    paint_icon(ui.painter(), Icon::Download, r.center(), 24.0, GOLD());
                    ui.label(RichText::new("Download from link").size(24.0).color(TEXT()));
                });
                ui.label(small(
                    "YouTube, YouTube Music, SoundCloud, Bandcamp and hundreds of other sites. Spotify can't be downloaded from.",
                ));
                ui.add_space(8.0);

                // The two tools downloads need.
                if !ready {
                    Frame::new()
                        .fill(RAISED())
                        .corner_radius(CornerRadius::same(10))
                        .inner_margin(Margin::same(14))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.label(RichText::new("Downloads need two free tools first").size(16.0).color(TEXT()));
                            let size = match (missing.contains(&"yt-dlp"), missing.contains(&"ffmpeg")) {
                                (true, true) => "about 116 MB",
                                (true, false) => "about 24 MB",
                                _ => "about 93 MB",
                            };
                            ui.label(small(format!(
                                "yt-dlp fetches the music and ffmpeg saves it as M4A or MP3. Missing: {}. \
                                 Finale can download them once from their official GitHub pages ({size}), \
                                 check them against their published checksums and keep them in its own folder.",
                                missing.join(" and ")
                            )));
                            ui.add_space(4.0);
                            if let Some((what, done, total)) = installing {
                                let text = match total {
                                    Some(t) => format!("Downloading {what}\u{2026}  {} of {}", fmt_bytes(done), fmt_bytes(t)),
                                    None if done > 0 => format!("Downloading {what}\u{2026}  {}", fmt_bytes(done)),
                                    None => format!("Getting {what}\u{2026}"),
                                };
                                ui.horizontal(|ui| {
                                    ui.add(egui::Spinner::new().size(14.0));
                                    ui.label(RichText::new(text).size(13.5).color(GOLD()));
                                });
                                let frac = total.filter(|&t| t > 0).map(|t| done as f32 / t as f32);
                                ui.add(egui::ProgressBar::new(frac.unwrap_or(0.0)).desired_height(6.0).animate(frac.is_none()));
                            } else {
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 10.0;
                                    if pill_button(ui, "Get them", true).clicked() {
                                        act.install = true;
                                    }
                                    if pill_button(ui, "I have them\u{2026}", false)
                                        .on_hover_text("Choose a folder that has yt-dlp, ffmpeg and ffprobe")
                                        .clicked()
                                    {
                                        act.pick_tools = true;
                                    }
                                });
                            }
                            if let Some(e) = &install_error {
                                ui.label(RichText::new(e).size(13.0).color(ACCENT()));
                            }
                        });
                    ui.add_space(8.0);
                }

                // The link.
                ui.horizontal(|ui| {
                    let before = d.url.len();
                    let resp = ui.add(
                        TextEdit::singleline(&mut d.url)
                            .hint_text("Paste a link, like https://youtu.be/\u{2026}")
                            .font(FontId::proportional(15.5))
                            .margin(Margin::symmetric(10, 8))
                            .desired_width(ui.available_width() - 112.0),
                    );
                    if d.focus {
                        resp.request_focus();
                        d.focus = false;
                    }
                    if resp.changed() {
                        if d.looked_up.as_deref().is_some_and(|u| u != d.url.trim()) {
                            d.result = None;
                            d.rows.clear();
                            d.looked_up = None;
                            d.preview = None;
                        }
                        d.error = None;
                        // A pasted link is looked up straight away.
                        if d.url.len() > before + 8 && d.url.trim().starts_with("http") {
                            act.lookup = true;
                        }
                    }
                    if resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                        act.lookup = true;
                    }
                    let can = ready && !d.url.trim().is_empty() && d.pending.is_none();
                    if pill_if(ui, can, "Look up", false) {
                        act.lookup = true;
                    }
                });
                if video_in_playlist(d.url.trim()) {
                    ui.horizontal(|ui| {
                        ui.label(small("This is a song in a playlist:"));
                        if chip(ui, "Just this song", !d.whole_playlist) && d.whole_playlist {
                            d.whole_playlist = false;
                            act.lookup = true;
                        }
                        if chip(ui, "The whole playlist", d.whole_playlist) && !d.whole_playlist {
                            d.whole_playlist = true;
                            act.lookup = true;
                        }
                    });
                }
                if d.pending.is_some() {
                    ui.horizontal(|ui| {
                        ui.add(egui::Spinner::new().size(16.0));
                        ui.label(small("Looking up the link\u{2026}"));
                    });
                }
                if let Some(e) = &d.error {
                    ui.label(RichText::new(e).size(13.5).color(ACCENT()));
                }

                // What's behind the link.
                if let Some(lookup) = &d.result {
                    ui.add_space(8.0);
                    let cover = preview_cover(&d);
                    if !lookup.is_playlist {
                        let e = &lookup.entries[0];
                        ui.horizontal_top(|ui| {
                            ui.spacing_mut().item_spacing.x = 18.0;
                            let (r, _) = ui.allocate_exact_size(vec2(132.0, 132.0), Sense::hover());
                            art::paint(ui.painter(), r, cover);
                            ui.vertical(|ui| {
                                text_field(ui, "Title", &mut d.title, &e.meta.title);
                                text_field(ui, "Artist", &mut d.artist, &e.meta.artist);
                                let mut info = vec![lookup.site.clone()];
                                if let Some(s) = e.secs {
                                    info.push(fmt_time(s as f32));
                                }
                                ui.label(small(info.join("  \u{00B7}  ")));
                            });
                        });
                        if let (Some(row), Some(Some(note))) = (d.rows.first_mut(), notes.first()) {
                            ui.add_space(4.0);
                            ui.label(RichText::new(note).size(13.5).color(GOLD()));
                            ui.checkbox(&mut row.checked, "Download it again anyway");
                        }
                    } else {
                        let have_n = d.rows.iter().filter(|r| r.have.yes()).count();
                        let gone = lookup.entries.iter().filter(|e| e.unavailable).count();
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 14.0;
                            let (r, _) = ui.allocate_exact_size(vec2(64.0, 64.0), Sense::hover());
                            art::paint(ui.painter(), r, cover);
                            ui.vertical(|ui| {
                                ui.add(egui::Label::new(RichText::new(&lookup.title).size(18.0).color(TEXT())).truncate());
                                let mut info = vec![format!("{} songs", lookup.entries.len()), lookup.site.clone()];
                                if have_n > 0 {
                                    info.push(format!("{have_n} you already have"));
                                }
                                if gone > 0 {
                                    info.push(format!("{gone} unavailable"));
                                }
                                ui.label(small(info.join("  \u{00B7}  ")));
                                if let Some(cap) = lookup.capped {
                                    let why = if crate::download::ytdlp::is_mix(d.looked_up.as_deref().unwrap_or("")) {
                                        "A YouTube Mix never ends, so"
                                    } else {
                                        "This playlist is very long, so"
                                    };
                                    ui.label(RichText::new(format!("{why} only the first {cap} songs are listed.")).size(12.5).color(GOLD()));
                                }
                            });
                        });
                        ui.horizontal(|ui| {
                            if ui.small_button("Select all").clicked() {
                                for (r, e) in d.rows.iter_mut().zip(&lookup.entries) {
                                    r.checked = !e.unavailable;
                                }
                            }
                            if ui.small_button("Select none").clicked() {
                                d.rows.iter_mut().for_each(|r| r.checked = false);
                            }
                            ui.add_space(8.0);
                            if ui.checkbox(&mut skip_existing, "Skip songs I already have").changed() {
                                for (r, e) in d.rows.iter_mut().zip(&lookup.entries) {
                                    if r.have.yes() && !e.unavailable {
                                        r.checked = !skip_existing;
                                    }
                                }
                            }
                        });
                        Frame::new().fill(BG().gamma_multiply(0.6)).corner_radius(CornerRadius::same(8)).inner_margin(Margin::same(4)).show(
                            ui,
                            |ui| {
                                ScrollArea::vertical().max_height(250.0).auto_shrink([false, true]).show(ui, |ui| {
                                    ui.spacing_mut().item_spacing.y = 0.0;
                                    for (row, e) in d.rows.iter_mut().zip(&lookup.entries) {
                                        let text = if e.meta.artist.is_empty() || e.meta.artist == crate::download::meta::UNKNOWN_ARTIST {
                                            e.meta.title.clone()
                                        } else {
                                            format!("{}  \u{2014}  {}", e.meta.artist, e.meta.title)
                                        };
                                        entry_row(ui, row, &text, badge(&row.have, e.unavailable), e.secs, !e.unavailable);
                                    }
                                });
                            },
                        );
                    }
                }

                // Where it goes.
                ui.add_space(12.0);
                egui::Grid::new("download_options").num_columns(2).spacing([16.0, 10.0]).show(ui, |ui| {
                    ui.label(small("Add to playlist"));
                    ui.horizontal(|ui| {
                        let shown = match &d.target {
                            Target::None => "Don't add to a playlist".to_owned(),
                            Target::Existing(n) => n.clone(),
                            Target::New => "New playlist\u{2026}".to_owned(),
                        };
                        ComboBox::from_id_salt("download_target").width(230.0).selected_text(shown).show_ui(ui, |ui| {
                            ui.selectable_value(&mut d.target, Target::None, "Don't add to a playlist");
                            for n in &playlist_names {
                                ui.selectable_value(&mut d.target, Target::Existing(n.clone()), n);
                            }
                            ui.selectable_value(&mut d.target, Target::New, "New playlist\u{2026}");
                        });
                        if d.target == Target::New {
                            ui.add(
                                TextEdit::singleline(&mut d.new_name)
                                    .hint_text("Playlist name")
                                    .margin(Margin::symmetric(8, 5))
                                    .desired_width(ui.available_width().min(240.0)),
                            );
                        }
                    });
                    ui.end_row();

                    ui.label(small("Save to"));
                    ui.horizontal(|ui| {
                        ui.scope(|ui| {
                            ui.set_max_width(330.0);
                            ui.add(
                                egui::Label::new(RichText::new(folder.display().to_string()).size(13.5).color(TEXT()))
                                    .truncate(),
                            )
                            .on_hover_text(folder.display().to_string());
                        });
                        if ui.button("Change\u{2026}").clicked() {
                            act.pick_folder = true;
                        }
                        if folder != default_download_dir() && ui.small_button("Default").on_hover_text(default_download_dir().display().to_string()).clicked() {
                            act.reset_folder = true;
                        }
                    });
                    ui.end_row();

                    ui.label(small("Save as"));
                    ui.horizontal(|ui| {
                        if chip(ui, "M4A  \u{00B7}  best quality", format == AudioFormat::M4a) {
                            format = AudioFormat::M4a;
                        }
                        if chip(ui, "MP3  \u{00B7}  plays everywhere", format == AudioFormat::Mp3) {
                            format = AudioFormat::Mp3;
                        }
                    });
                    ui.end_row();
                });

                // Counts for the button.
                let entries = d.result.as_ref().map(|l| l.entries.as_slice()).unwrap_or(&[]);
                let n = d.rows.iter().zip(entries).filter(|(r, e)| r.checked && !e.unavailable).count();
                let to_add = if d.target == Target::None {
                    0
                } else {
                    d.rows.iter().filter(|r| !r.checked && matches!(r.have, Have::Library(_) | Have::File(_))).count()
                };
                if to_add > 0 {
                    ui.add_space(4.0);
                    let what = if to_add == 1 { "The song you already have is" } else { "Songs you already have are" };
                    ui.label(small(format!("{what} added to the playlist from your library.")));
                }

                ui.add_space(14.0);
                ui.horizontal(|ui| {
                    if any_downloads && ui.link(small("See downloads")).clicked() {
                        act.see_downloads = true;
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 10.0;
                        let label = match (n, to_add) {
                            (0, a) if a > 0 => "Add to playlist".to_owned(),
                            (0 | 1, _) => "Download".to_owned(),
                            (n, _) => format!("Download {n} songs"),
                        };
                        if pill_if(ui, ready && d.pending.is_none() && (n > 0 || to_add > 0), &label, true) {
                            act.download = true;
                        }
                        if pill_button(ui, "Cancel", false).clicked() {
                            act.close = true;
                        }
                    });
                });
                if ui.input(|i| i.key_pressed(Key::Escape)) {
                    act.close = true;
                }
            });

        // Settings changed in the window are remembered.
        if format != self.dl.format || skip_existing != self.dl.skip_existing {
            self.dl.format = format;
            self.dl.skip_existing = skip_existing;
            self.mark_dirty();
        }
        if act.lookup {
            self.start_lookup(&mut d);
        }
        if act.install {
            self.install_tools();
        }
        if act.pick_tools {
            self.pick_download_folder(FolderFor::Tools);
        }
        if act.pick_folder {
            self.pick_download_folder(FolderFor::Downloads);
        }
        if act.reset_folder {
            self.dl.folder = None;
            self.mark_dirty();
        }
        if act.see_downloads {
            self.view = View::Downloads;
            act.close = true;
        }
        if act.download {
            self.download_chosen(&d);
            act.close = true;
        }
        if !act.close {
            self.download_dialog = Some(d);
        }
    }

    fn download_chosen(&mut self, d: &DownloadDialog) {
        let Some(lookup) = &d.result else { return };
        let playlist = match &d.target {
            Target::None => None,
            Target::Existing(n) => Some(n.clone()),
            Target::New if d.new_name.trim().is_empty() => Some(self.next_playlist_name()),
            Target::New => Some(d.new_name.trim().to_owned()),
        };
        let changed = |typed: &str, guess: &str| {
            let t = typed.trim();
            (!t.is_empty() && t != guess).then(|| t.to_owned())
        };
        let mut picks = Vec::new();
        let mut have = Vec::new();
        for (row, e) in d.rows.iter().zip(&lookup.entries) {
            if e.unavailable {
                continue;
            }
            if row.checked {
                let overrides = if lookup.is_playlist {
                    Overrides::default()
                } else {
                    Overrides { title: changed(&d.title, &e.meta.title), artist: changed(&d.artist, &e.meta.artist) }
                };
                picks.push(Pick { entry: e.clone(), overrides });
            } else if matches!(row.have, Have::Library(_) | Have::File(_)) {
                have.push(row.have.clone());
            }
        }
        self.start_downloads(picks, have, playlist);
    }

    /// The Downloads page.
    pub fn downloads_view(&mut self, ui: &mut Ui) {
        enum Do {
            Cancel(usize),
            Retry(usize),
            Show(usize),
            Play(usize),
        }
        let mut todo: Option<Do> = None;
        let mut open_dialog = false;
        let mut clear = false;
        let mut update = false;
        let folder = self.dl.folder();

        ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            Frame::new().inner_margin(Margin::symmetric(32, 28)).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Downloads").size(34.0).color(TEXT()));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 10.0;
                        if pill_button(ui, "Download from link", true).clicked() {
                            open_dialog = true;
                        }
                        let finished = self.downloads.iter().any(|j| !j.active());
                        if finished && pill_button(ui, "Clear finished", false).clicked() {
                            clear = true;
                        }
                        let busy = self.dl_update.is_some();
                        if pill_if(ui, !busy, if busy { "Updating\u{2026}" } else { "Update downloader" }, false) {
                            update = true;
                        }
                    });
                });
                ui.horizontal(|ui| {
                    ui.label(small(format!("Songs are saved in {}", folder.display())));
                    if ui.link(small("Open folder")).clicked() {
                        open_folder(&folder);
                    }
                });
                ui.add_space(14.0);

                if self.downloads.is_empty() {
                    ui.label(
                        RichText::new(
                            "Nothing here yet. Paste a YouTube, SoundCloud or other link (Ctrl+V anywhere in Finale works too) \
                             and the songs show up here while they download.",
                        )
                        .size(15.0)
                        .color(MUTED()),
                    );
                    return;
                }

                // Newest first.
                for i in (0..self.downloads.len()).rev() {
                    let job = &self.downloads[i];
                    let failed = matches!(job.state, JobState::Failed(_));
                    Frame::new()
                        .fill(panel(SURFACE()))
                        .stroke(Stroke::new(1.0, if failed { ACCENT().gamma_multiply(0.5) } else { LINE() }))
                        .corner_radius(CornerRadius::same(12))
                        .inner_margin(Margin::symmetric(16, 12))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal(|ui| {
                                let (r, _) = ui.allocate_exact_size(vec2(34.0, 34.0), Sense::hover());
                                let (icon, color) = match &job.state {
                                    JobState::Done(_) => (Icon::Note, GOLD()),
                                    JobState::Failed(_) | JobState::Cancelled => (Icon::Download, MUTED()),
                                    _ => (Icon::Download, ACCENT()),
                                };
                                ui.painter().circle_filled(r.center(), 17.0, RAISED());
                                paint_icon(ui.painter(), icon, r.center(), 17.0, color);

                                let buttons_w = 230.0;
                                ui.vertical(|ui| {
                                    ui.set_width((ui.available_width() - buttons_w).max(120.0));
                                    let name = if job.artist.is_empty() || job.artist == crate::download::meta::UNKNOWN_ARTIST {
                                        job.title.clone()
                                    } else {
                                        format!("{}  \u{2014}  {}", job.artist, job.title)
                                    };
                                    ui.add(egui::Label::new(RichText::new(name).size(15.0).color(TEXT())).truncate());
                                    let mut status = status_text(&job.state, job.spec.format.ext());
                                    if let (Some(p), JobState::Done(_)) = (&job.playlist, &job.state) {
                                        status.push_str(&format!("  \u{00B7}  in \u{201C}{p}\u{201D}"));
                                    }
                                    let color = if failed { ACCENT() } else { MUTED() };
                                    ui.add(egui::Label::new(RichText::new(status).size(12.5).color(color)).truncate());
                                    if let JobState::Running(phase) = &job.state {
                                        let frac = match phase {
                                            crate::download::Phase::Downloading(p) => p.fraction(),
                                            _ => None,
                                        };
                                        ui.add(
                                            egui::ProgressBar::new(frac.unwrap_or(0.0))
                                                .desired_height(4.0)
                                                .animate(frac.is_none())
                                                .fill(ACCENT()),
                                        );
                                    }
                                });
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    ui.spacing_mut().item_spacing.x = 8.0;
                                    match &job.state {
                                        JobState::Waiting | JobState::Running(_) => {
                                            if ui.button("Cancel").clicked() {
                                                todo = Some(Do::Cancel(i));
                                            }
                                        }
                                        JobState::Failed(_) | JobState::Cancelled => {
                                            if ui.button("Try again").clicked() {
                                                todo = Some(Do::Retry(i));
                                            }
                                        }
                                        JobState::Done(path) => {
                                            if ui.button("Show in folder").clicked() {
                                                todo = Some(Do::Show(i));
                                            }
                                            let key = path.to_string_lossy();
                                            if self.lib.id_for_key(&key).is_some() && ui.button("Play").clicked() {
                                                todo = Some(Do::Play(i));
                                            }
                                        }
                                    }
                                });
                            });
                        });
                    ui.add_space(8.0);
                }
            });
        });

        if open_dialog {
            self.open_download_dialog(None);
        }
        if clear {
            self.clear_finished_downloads();
        }
        if update {
            self.update_downloader();
        }
        match todo {
            Some(Do::Cancel(i)) => self.cancel_download(i),
            Some(Do::Retry(i)) => self.retry_download(i),
            Some(Do::Show(i)) => {
                if let JobState::Done(p) = &self.downloads[i].state {
                    show_in_folder(p);
                }
            }
            Some(Do::Play(i)) => {
                if let JobState::Done(p) = &self.downloads[i].state {
                    if let Some(id) = self.lib.id_for_key(&p.to_string_lossy()) {
                        self.player.play_list(vec![id], 0);
                        self.player.playing = true;
                    }
                }
            }
            None => {}
        }
        // Keep the progress moving while songs download.
        if self.downloads.iter().any(|j| j.active()) {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(250));
        }
    }
}
