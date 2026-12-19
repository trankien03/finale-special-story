//! The "Now playing" display: an anime-style card with an animation (a
//! spinning record, dancing bars, the cover, or your own GIF), drifting
//! sakura petals / sparkles / music notes, the song and small controls.
//!
//! It has no window bar: drag it anywhere to move it, drag its edges to
//! resize, and right-click (or use the buttons that show on hover) for
//! options. It floats inside the app, or pops out onto the desktop. Both
//! the whole display and its card can be made see-through.

use std::f32::consts::{PI, TAU};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use egui::{
    Align, Align2, Color32, CornerRadius, CursorIcon, FontId, Frame, Galley, Id, Key, Layout, Mesh, Modifiers,
    Painter, PointerButton, Pos2, Rect, ResizeDirection, Sense, Shadow, Shape, Slider, Stroke, StrokeKind, Ui,
    UiBuilder, Vec2, ViewportBuilder, ViewportCommand, ViewportId, WindowLevel,
    ecolor::Hsva,
    epaint::{RectShape, Vertex},
    pos2,
    text::{LayoutJob, TextFormat},
    vec2,
};

use super::widgets::{icon_button, play_button, seek_bar, truncated, Icon};
use crate::anim;
use crate::app::{FinaleApp, SHORTCUTS, View};
use crate::art::{self, Cover};
use crate::data::fmt_time;
use crate::lyrics::Lyrics;
use crate::state::{Animation, Effects, NowPlayingSettings};
use crate::theme::*;

/// Height of the song info and controls under the animation.
const INFO_H: f32 = 108.0;
/// Height of the "NOW PLAYING" tag row.
const TAG_H: f32 = 30.0;
const PAD: f32 = 12.0;
const RADIUS: u8 = 18;
/// How far in from the edge the pop-out window can be grabbed to resize it.
const EDGE: f32 = 6.0;
const MIN_SIZE: [f32; 2] = [200.0, 240.0];
const SAKURA: Color32 = Color32::from_rgb(255, 183, 204);
const SAKURA_LIGHT: Color32 = Color32::from_rgb(255, 228, 236);

/// What the buttons and the options menu asked for.
#[derive(Default)]
struct NpClicks {
    close: bool,
    toggle_popout: bool,
    toggle_pin: bool,
    open_settings: bool,
    choose_gif: bool,
    /// A setting changed: save it soon.
    changed: bool,
}

impl NpClicks {
    fn merge(&mut self, o: NpClicks) {
        self.close |= o.close;
        self.toggle_popout |= o.toggle_popout;
        self.toggle_pin |= o.toggle_pin;
        self.open_settings |= o.open_settings;
        self.choose_gif |= o.choose_gif;
        self.changed |= o.changed;
    }

    fn any(&self) -> bool {
        self.close || self.toggle_popout || self.toggle_pin || self.open_settings || self.choose_gif || self.changed
    }
}

/// Playback buttons pressed on the card.
#[derive(Clone, Copy, Debug)]
enum PlayerCmd {
    Prev,
    Toggle,
    Next,
    Seek(f32),
}

/// The small round buttons that show while the pointer is over the display.
#[derive(Clone, Copy)]
enum Btn {
    Close,
    PopOut,
    Dock,
    Pin,
    More,
}

/// The pop-out window.
const POPOUT: &str = "finale_now_playing";

fn popout_id() -> ViewportId {
    ViewportId::from_hash_of(POPOUT)
}

/// Everything the Now playing card shows, and what was done on it.
///
/// Shared with the pop-out window, which draws on its own schedule: its
/// animation runs at 30 fps while the main window only redraws when
/// something in it changes (before, the whole main window redrew with it).
/// The app copies the song and settings in, and takes clicks, playback
/// buttons, shortcut keys and window moves out.
pub struct NpModel {
    // ---- From the app ----
    pub np: NowPlayingSettings,
    title: String,
    artist: String,
    cover: Option<Cover>,
    playing: bool,
    /// Song position when the app last looked, and when that was (the
    /// pop-out moves it on by itself in between).
    elapsed: f32,
    synced: Instant,
    duration: f32,
    /// Your GIF, once decoded.
    pub anim: Option<anim::Animation>,
    /// Time-synced lyrics, for the karaoke line (when that's turned on).
    lyrics: Option<Arc<Lyrics>>,
    main_window: isize,

    // ---- Animation state, moved on by whichever window draws the card ----
    clock: f64,
    energy: f32,
    last_draw: Instant,

    // ---- For the app ----
    clicks: NpClicks,
    player: Vec<PlayerCmd>,
    keys: Vec<(Modifiers, Key)>,
    size: Option<[f32; 2]>,
    pos: Option<[f32; 2]>,
}

impl Default for NpModel {
    fn default() -> Self {
        Self {
            np: NowPlayingSettings::default(),
            title: String::new(),
            artist: String::new(),
            cover: None,
            playing: false,
            elapsed: 0.0,
            synced: Instant::now(),
            duration: 0.0,
            anim: None,
            lyrics: None,
            main_window: 0,
            clock: 0.0,
            energy: 0.0,
            last_draw: Instant::now(),
            clicks: NpClicks::default(),
            player: Vec::new(),
            keys: Vec::new(),
            size: None,
            pos: None,
        }
    }
}

pub type SharedNp = Arc<Mutex<NpModel>>;

pub fn lock(m: &SharedNp) -> MutexGuard<'_, NpModel> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl NpModel {
    /// The animation is (still) moving.
    pub fn animating(&self) -> bool {
        self.playing || self.np.animate_when_paused || self.energy > 0.002
    }

    /// Time between animation frames (zero: every screen refresh).
    pub fn frame(&self) -> Duration {
        if self.np.fps == 0 { Duration::ZERO } else { Duration::from_secs_f32(1.0 / self.np.fps.clamp(10, 240) as f32) }
    }

    /// Something for the app to do.
    fn has_news(&self) -> bool {
        self.clicks.any() || !self.player.is_empty() || !self.keys.is_empty() || self.size.is_some() || self.pos.is_some()
    }

    /// The song position, moved on since the app last looked.
    fn shown_elapsed(&self) -> f32 {
        let since = if self.playing { self.synced.elapsed().as_secs_f32().min(2.0) } else { 0.0 };
        (self.elapsed + since).min(self.duration.max(self.elapsed))
    }

    /// Move the animation on by the real time since it was last drawn.
    fn tick(&mut self) {
        let now = Instant::now();
        let dt = now.duration_since(self.last_draw).as_secs_f32().min(0.1);
        self.last_draw = now;
        let target = if self.playing || self.np.animate_when_paused { 1.0 } else { 0.0 };
        self.energy += (target - self.energy) * (dt * 4.0).min(1.0);
        if target > 0.0 {
            self.clock += dt as f64;
        }
    }

    fn remember_size(&mut self, size: Vec2) {
        let s = [size.x.round(), size.y.round()];
        if (s[0] - self.np.size[0]).abs() >= 1.0 || (s[1] - self.np.size[1]).abs() >= 1.0 {
            self.np.size = s;
            self.size = Some(s);
        }
    }

    fn remember_pos(&mut self, pos: Pos2) {
        let p = [pos.x.round(), pos.y.round()];
        let moved = match self.np.window_pos {
            Some(old) => (p[0] - old[0]).abs() >= 1.0 || (p[1] - old[1]).abs() >= 1.0,
            None => true,
        };
        if moved {
            self.np.window_pos = Some(p);
            self.pos = Some(p);
        }
    }

    /// The pop-out window's own frame: draw, pass on keys and moves, and
    /// ask for the next frame only while something moves.
    fn draw_popout(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let full = ctx.content_rect();
        if crate::render::transparent_windows() {
            crate::winfix::clear_popout_backing(self.main_window);
        }
        self.card(ui, full, true);
        // Space, arrows and the other shortcuts work here too.
        if !ctx.egui_wants_keyboard_input() {
            let keys: Vec<(Modifiers, Key)> =
                ctx.input_mut(|i| SHORTCUTS.iter().copied().filter(|&(m, k)| i.consume_key(m, k)).collect());
            self.keys.extend(keys);
        }
        let (close, inner, outer) =
            ctx.input(|i| (i.viewport().close_requested(), i.viewport().inner_rect, i.viewport().outer_rect));
        if let Some(r) = inner {
            self.remember_size(r.size());
        }
        if let Some(r) = outer {
            self.remember_pos(r.min);
        }
        // Closing the window (Alt+F4) puts the display back inside the app.
        if close {
            self.clicks.toggle_popout = true;
        }
        if self.has_news() {
            ctx.request_repaint_of(ViewportId::ROOT);
        }
        if self.animating() {
            let f = self.frame();
            if f.is_zero() {
                ctx.request_repaint();
            } else {
                ctx.request_repaint_after(f);
            }
        }
    }

    /// The whole display inside `full`: card, tag, animation, effects, song
    /// info, and the buttons that show on hover.
    fn card(&mut self, ui: &mut Ui, full: Rect, popout: bool) {
        self.tick();
        let mut clicks = NpClicks::default();
        let ctx = ui.ctx().clone();
        let id = Id::unique("finale_np_card").with(popout);
        ui.multiply_opacity(self.np.opacity.clamp(0.2, 1.0));

        // Drag anywhere to move the pop-out (the in-app panel moves by itself),
        // right-click for options.
        let sense = if popout { Sense::click_and_drag() } else { Sense::click() };
        let bg = ui.interact(full, id, sense);
        if popout && bg.drag_started_by(PointerButton::Primary) {
            ctx.send_viewport_cmd(ViewportCommand::StartDrag);
        }
        if popout {
            resize_edges(ui, full, id);
        }
        let mut menu = NpClicks::default();
        bg.context_menu(|ui| menu = self.menu(ui, popout));
        clicks.merge(menu);

        let hovered = ui.rect_contains_pointer(full) || bg.context_menu_opened();
        let show = ctx.animate_bool_with_time(id.with("hover"), hovered, 0.18);
        // Ctrl + mouse wheel over the display changes how see-through it is.
        if hovered {
            let zoom = ui.input(|i| i.zoom_delta());
            if (zoom - 1.0).abs() > 1e-4 {
                self.np.opacity = (self.np.opacity + (zoom - 1.0) * 0.6).clamp(0.2, 1.0);
                clicks.changed = true;
            }
        }

        let p = ui.painter().with_clip_rect(full);
        let t = self.clock as f32;
        let card_alpha = self.np.background.clamp(0.0, 1.0);
        if popout && !crate::render::transparent_windows() {
            // This graphics path can't show the desktop: fade into the theme instead.
            p.rect_filled(full, 0, BG());
        }
        let edge_alpha = card_alpha.max(show * 0.9);
        paint_card(&p, full, card_alpha, edge_alpha, t);

        // ---- Tag, animation, effects ------------------------------------------------
        let inner = full.shrink(PAD);
        paint_tag(&p, inner.min, self.playing, t, self.energy);
        let info_h = if self.np.show_info { INFO_H } else { 0.0 };
        let anim_rect = Rect::from_min_max(
            pos2(inner.left(), inner.top() + TAG_H),
            pos2(inner.right(), (inner.bottom() - info_h).max(inner.top() + TAG_H + 40.0)),
        );
        self.paint_animation(&p, anim_rect);
        let fx = 0.35 + 0.65 * self.energy;
        paint_effects(&p.with_clip_rect(full.shrink(3.0)), full.shrink(6.0), anim_rect, self.np.effects, t, fx);
        self.paint_karaoke_line(&p, anim_rect);

        // ---- Song info and controls -------------------------------------------------
        if self.np.show_info {
            let info = Rect::from_min_max(pos2(inner.left(), inner.bottom() - info_h + 6.0), inner.max);
            self.info(ui, info, card_alpha);
        }

        // ---- Buttons that show on hover ---------------------------------------------
        if show > 0.01 {
            let d = 24.0;
            let mut x = full.right() - PAD - d;
            let y = full.top() + PAD - 2.0;
            let mut next = || {
                let r = Rect::from_min_size(pos2(x, y), vec2(d, d));
                x -= d + 6.0;
                r
            };
            if hover_button(ui, next(), id.with("close"), show, Btn::Close, false, "Close (N)") {
                clicks.close = true;
            }
            let (b, tip) = if popout { (Btn::Dock, "Put it back inside Finale") } else { (Btn::PopOut, "Pop out onto the desktop") };
            if hover_button(ui, next(), id.with("popout"), show, b, false, tip) {
                clicks.toggle_popout = true;
            }
            if popout && hover_button(ui, next(), id.with("pin"), show, Btn::Pin, self.np.on_top, "Keep above other windows") {
                clicks.toggle_pin = true;
            }
            let more_rect = next();
            let more = ui.interact(more_rect, id.with("more"), Sense::click());
            paint_hover_button(ui, &more, more_rect, show, Btn::More, false);
            let more = more.on_hover_cursor(CursorIcon::PointingHand).on_hover_text("Options");
            let mut menu = NpClicks::default();
            egui::Popup::menu(&more).show(|ui| menu = self.menu(ui, popout));
            clicks.merge(menu);

            if popout {
                // A grip in the corner, so you know the edges can be dragged.
                let c = full.right_bottom() - vec2(7.0, 7.0);
                let s = Stroke::new(1.3, TEXT().gamma_multiply(0.55 * show));
                for k in [4.0, 8.0] {
                    p.line_segment([c - vec2(k, 0.0), c - vec2(0.0, k)], s);
                }
            }
        }
        self.clicks.merge(clicks);
    }

    /// Right-click menu (and the ⋯ button): quick settings.
    fn menu(&mut self, ui: &mut Ui, popout: bool) -> NpClicks {
        let mut c = NpClicks::default();
        ui.set_min_width(210.0);
        ui.label(egui::RichText::new("Animation").small().color(MUTED()));
        for (label, a) in [
            ("Vinyl record", Animation::Vinyl),
            ("Dancing bars", Animation::Bars),
            ("Album cover", Animation::Cover),
            ("My GIF", Animation::Gif),
        ] {
            if ui.radio(self.np.animation == a, label).clicked() {
                self.np.animation = a;
                c.changed = true;
                if a == Animation::Gif && self.np.gif.is_none() {
                    c.choose_gif = true;
                }
            }
        }
        if ui.button("Choose GIF\u{2026}").clicked() {
            c.choose_gif = true;
            ui.close();
        }
        ui.separator();
        ui.label(egui::RichText::new("Effects").small().color(MUTED()));
        for (label, e) in [
            ("Sakura petals", Effects::Sakura),
            ("Sparkles", Effects::Sparkles),
            ("Music notes", Effects::Notes),
            ("Off", Effects::Off),
        ] {
            if ui.radio(self.np.effects == e, label).clicked() {
                self.np.effects = e;
                c.changed = true;
            }
        }
        ui.separator();
        ui.label(egui::RichText::new("Opacity").small().color(MUTED()));
        c.changed |= ui
            .add(Slider::new(&mut self.np.opacity, 0.2..=1.0).custom_formatter(super::settings::pct))
            .changed();
        ui.label(egui::RichText::new("Card behind the animation").small().color(MUTED()));
        c.changed |= ui
            .add(Slider::new(&mut self.np.background, 0.0..=1.0).custom_formatter(super::settings::pct))
            .changed();
        c.changed |= ui.checkbox(&mut self.np.show_info, "Song and controls").changed();
        ui.separator();
        let label = if popout { "Put back inside Finale" } else { "Pop out onto the desktop" };
        if ui.button(label).clicked() {
            c.toggle_popout = true;
            ui.close();
        }
        if popout && ui.checkbox(&mut self.np.on_top, "Keep above other windows").changed() {
            c.changed = true;
        }
        if ui.button("More settings\u{2026}").clicked() {
            c.open_settings = true;
            ui.close();
        }
        if ui.button("Close").clicked() {
            c.close = true;
            ui.close();
        }
        c
    }

    fn info(&mut self, ui: &mut Ui, info: Rect, card_alpha: f32) {
        let p = ui.painter().clone();
        let w = info.width();
        // An outline like anime subtitles: readable on any picture or desktop.
        let outline = BG().gamma_multiply(0.35 + 0.55 * (1.0 - card_alpha));
        let center_text = |y: f32, s: &str, size: f32, color: Color32, bold: bool| {
            let g = truncated(&p, s, FontId::proportional(size), color, w - 4.0);
            outlined(&p, pos2(info.center().x - g.size().x * 0.5, y), g, color, outline, bold);
        };
        center_text(info.top(), &self.title, 16.0, TEXT(), true);
        center_text(info.top() + 22.0, &self.artist, 12.5, mix(GOLD(), TEXT(), 0.25), false);

        let dur = self.duration;
        let elapsed = self.shown_elapsed();
        let mut seek_to = None;
        let bar = Rect::from_min_size(pos2(info.left(), info.top() + 44.0), vec2(w, 18.0));
        let tw = 34.0;
        let small = |x: f32, align: Align2, s: String| {
            let g = p.layout_no_wrap(s, FontId::proportional(11.0), MUTED());
            let r = align.anchor_size(pos2(x, bar.center().y), g.size());
            outlined(&p, r.min, g, MUTED(), outline, false);
        };
        small(bar.left() + tw * 0.5, Align2::CENTER_CENTER, fmt_time(elapsed));
        small(bar.right() - tw * 0.5, Align2::CENTER_CENTER, fmt_time(dur));
        let seek_rect = Rect::from_min_max(pos2(bar.left() + tw + 6.0, bar.top()), pos2(bar.right() - tw - 6.0, bar.bottom()));
        ui.scope_builder(UiBuilder::new().max_rect(seek_rect).layout(Layout::left_to_right(Align::Center)), |ui| {
            let frac = if dur > 0.0 { elapsed / dur } else { 0.0 };
            seek_to = seek_bar(ui, frac, seek_rect.width().max(40.0));
        });
        if let Some(f) = seek_to {
            self.elapsed = f * dur;
            self.synced = Instant::now();
            self.player.push(PlayerCmd::Seek(f * dur));
        }

        let controls_w = 32.0 + 40.0 + 32.0 + 2.0 * 12.0;
        let row = Rect::from_min_size(pos2(info.center().x - controls_w * 0.5, info.top() + 64.0), vec2(controls_w, 40.0));
        ui.scope_builder(UiBuilder::new().max_rect(row).layout(Layout::left_to_right(Align::Center)), |ui| {
            ui.spacing_mut().item_spacing.x = 12.0;
            if icon_button(ui, Icon::Prev, 32.0, 16.0, false).clicked() {
                self.player.push(PlayerCmd::Prev);
            }
            if play_button(ui, self.playing, 40.0).clicked() {
                // Show the change at once; the app confirms it next frame.
                self.playing = !self.playing;
                self.player.push(PlayerCmd::Toggle);
            }
            if icon_button(ui, Icon::Next, 32.0, 16.0, false).clicked() {
                self.player.push(PlayerCmd::Next);
            }
        });
    }

    /// The line being sung, over the bottom of the animation, filling in as
    /// it's sung; the next line under it.
    fn paint_karaoke_line(&self, p: &Painter, anim: Rect) {
        let Some(l) = &self.lyrics else { return };
        let t = self.shown_elapsed();
        let Some(i) = l.current(t) else { return };
        let width = (anim.width() - 20.0).max(60.0);
        let text = if l.lines[i].text.is_empty() { "\u{266A}" } else { l.lines[i].text.as_str() };
        let g = super::lyrics::centered_galley(p, text, 16.5, width, TEXT());
        let next = l.lines.get(i + 1).map(|n| n.text.as_str()).filter(|s| !s.is_empty());
        let ng = next.map(|n| super::lyrics::centered_galley(p, n, 12.0, width, MUTED()));
        let h = g.size().y + ng.as_ref().map_or(0.0, |n| n.size().y + 4.0) + 14.0;
        let band = Rect::from_min_max(pos2(anim.left() + 4.0, anim.bottom() - h), pos2(anim.right() - 4.0, anim.bottom() - 2.0));
        p.rect_filled(band, CornerRadius::same(10), BG().gamma_multiply(0.62));
        let pos = pos2(band.center().x, band.top() + 7.0);
        // A soft shadow keeps it readable on any picture.
        p.galley_with_override_text_color(pos + vec2(1.0, 1.5), g.clone(), Color32::from_black_alpha(160));
        super::lyrics::paint_karaoke(p, &g, pos, l.progress(i, t), TEXT().gamma_multiply(0.7), SAKURA);
        if let Some(ng) = ng {
            p.galley_with_override_text_color(pos2(band.center().x, pos.y + g.size().y + 4.0), ng, MUTED());
        }
    }

    fn paint_animation(&self, p: &Painter, rect: Rect) {
        let t = self.clock as f32;
        let energy = self.energy;
        let cover = self.cover.unwrap_or(Cover::generated(0.95, 3));
        let p = p.with_clip_rect(rect.expand(4.0));
        match self.np.animation {
            Animation::Vinyl => paint_vinyl(&p, rect, cover, t, energy),
            Animation::Bars => paint_bars(&p, rect, t, energy),
            Animation::Cover => paint_cover_card(&p, rect, cover, t, energy),
            Animation::Gif => match &self.anim {
                Some(a) => {
                    let tex = a.frame_at(self.clock);
                    // Fit inside, keeping the picture's shape.
                    let (w, h) = if a.aspect > rect.aspect_ratio() {
                        (rect.width(), rect.width() / a.aspect)
                    } else {
                        (rect.height() * a.aspect, rect.height())
                    };
                    let r = Rect::from_center_size(rect.center(), vec2(w, h));
                    rounded_image(&p, r, 10, tex.id());
                }
                None => {
                    let msg = if self.np.gif.is_some() { "Loading your animation\u{2026}" } else { "Right-click \u{2192} Choose GIF\u{2026}" };
                    let g = p.layout_no_wrap(msg.to_owned(), FontId::proportional(14.0), MUTED());
                    let at = rect.center() - g.size() * 0.5;
                    outlined(&p, at, g, MUTED(), BG().gamma_multiply(0.6), false);
                }
            },
        }
    }
}

impl FinaleApp {
    pub fn now_playing_display(&mut self, root: &mut Ui) {
        if !self.np.open || !self.np.popout {
            // The pop-out opens with the latest size and place next time.
            self.np_window_start = None;
        }
        if !self.np.open {
            return;
        }
        let ctx = root.ctx().clone();

        if self.np.popout {
            let (size, pos) = *self.np_window_start.get_or_insert((self.np.size, self.np.window_pos));
            let level = if self.np.on_top { WindowLevel::AlwaysOnTop } else { WindowLevel::Normal };
            let mut builder = ViewportBuilder::default()
                .with_title("Now playing \u{00B7} Finale")
                .with_inner_size(size)
                .with_min_inner_size(MIN_SIZE)
                .with_decorations(false)
                .with_transparent(crate::render::transparent_windows())
                .with_resizable(true)
                .with_window_level(level);
            if let Some(p) = pos {
                builder = builder.with_position(p);
            }
            // Drawn on its own schedule (see `NpModel`).
            let model = self.np_model.clone();
            ctx.show_viewport_deferred(popout_id(), builder, move |ui, _class| lock(&model).draw_popout(ui));
        } else {
            // First shown at the right, above the player bar.
            let screen = ctx.content_rect();
            let default_pos = pos2(
                (screen.right() - self.np.size[0] - 48.0).max(screen.left()),
                (screen.bottom() - 96.0 - self.np.size[1] - 48.0).max(screen.top() + 8.0),
            );
            let shade = (self.np.background * self.np.opacity).clamp(0.0, 1.0);
            let frame = Frame::NONE.corner_radius(CornerRadius::same(RADIUS)).shadow(Shadow {
                offset: [0, 10],
                blur: 28,
                spread: 0,
                color: Color32::from_black_alpha((90.0 * shade) as u8),
            });
            let model = &self.np_model;
            let resp = egui::Window::new("Now playing")
                .id(Id::unique("finale_now_playing_window"))
                .title_bar(false)
                .collapsible(false)
                .resizable(true)
                .default_size(self.np.size)
                .default_pos(default_pos)
                .min_size(vec2(MIN_SIZE[0], MIN_SIZE[1]))
                .frame(frame)
                .show(&ctx, |ui| {
                    let full = ui.available_rect_before_wrap();
                    ui.set_min_size(full.size());
                    lock(model).card(ui, full, false);
                });
            if let Some(r) = resp {
                lock(&self.np_model).remember_size(r.response.rect.size());
            }
            // Clicks on the in-app display take effect straight away.
            self.sync_now_playing(&ctx);
        }
    }

    /// Hand the song and settings to the Now playing card, and act on what
    /// was done on it. Runs every frame of the main window.
    pub fn sync_now_playing(&mut self, ctx: &egui::Context) {
        let np_model = self.np_model.clone();
        let mut m = lock(&np_model);

        // What was done on the card.
        if m.clicks.changed {
            // Settings changed on the card (its menu, Ctrl + mouse wheel).
            self.np = m.np.clone();
        }
        // Moved or resized: only those (so a slider being dragged on the
        // Settings page isn't put back).
        if let Some(size) = m.size.take() {
            self.np.size = size;
            self.mark_dirty();
        }
        if let Some(pos) = m.pos.take() {
            self.np.window_pos = Some(pos);
            self.mark_dirty();
        }
        let clicks = std::mem::take(&mut m.clicks);
        let cmds = std::mem::take(&mut m.player);
        let keys = std::mem::take(&mut m.keys);
        drop(m);
        for c in cmds {
            log::debug!("Now playing card: {c:?}");
            match c {
                PlayerCmd::Prev => self.player.prev(),
                PlayerCmd::Toggle => self.player.toggle(),
                PlayerCmd::Next => self.player.next(),
                PlayerCmd::Seek(s) => self.player.seek(s.min(self.current_duration())),
            }
        }
        for (mods, key) in keys {
            self.apply_shortcut(mods, key);
        }
        self.np_clicks(ctx, clicks);

        // What the card shows.
        let mut m = lock(&np_model);
        let current = self.player.current();
        let (title, artist) = match current {
            Some(id) => (self.lib.tracks[id].title.clone(), self.lib.tracks[id].artist.clone()),
            None => ("Nothing playing".to_owned(), String::new()),
        };
        let cover = current.map(|id| self.lib.track_cover(id));
        let lyrics = match &self.lyrics {
            crate::app::LyricsStatus::Found(l) if l.synced && self.lyrics_settings.karaoke => Some(l.clone()),
            _ => None,
        };
        let lyrics_changed = match (&m.lyrics, &lyrics) {
            (Some(a), Some(b)) => !Arc::ptr_eq(a, b),
            (None, None) => false,
            _ => true,
        };
        // The pop-out only redraws by itself while it moves: wake it for news.
        let news = m.title != title || m.playing != self.player.playing || m.np != self.np || m.cover != cover || lyrics_changed;
        m.lyrics = lyrics;
        m.np = self.np.clone();
        m.title = title;
        m.artist = artist;
        m.cover = cover;
        m.playing = self.player.playing;
        m.elapsed = self.player.elapsed;
        m.synced = Instant::now();
        m.duration = self.current_duration();
        m.main_window = self.main_window;
        drop(m);
        if news && self.np.open && self.np.popout {
            ctx.request_repaint_of(popout_id());
        }
    }

    fn np_clicks(&mut self, ctx: &egui::Context, c: NpClicks) {
        if c.close {
            self.np.open = false;
        }
        if c.toggle_popout {
            self.np.popout = !self.np.popout;
        }
        if c.toggle_pin {
            self.np.on_top = !self.np.on_top;
        }
        if c.open_settings {
            self.view = View::Settings;
            ctx.send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::Focus);
        }
        if c.choose_gif {
            self.choose_gif();
        }
        if c.close || c.toggle_popout || c.toggle_pin || c.changed {
            self.mark_dirty();
        }
    }

    /// The in-app display is on screen and moving (the main window must
    /// redraw for it; the pop-out redraws by itself).
    pub fn np_in_app_animating(&self) -> bool {
        self.np.open && !self.np.popout && lock(&self.np_model).animating()
    }

    pub fn np_frame(&self) -> Duration {
        lock(&self.np_model).frame()
    }
}

// ---- Window edges (pop-out) -----------------------------------------------------------

/// Lets you resize the pop-out window by dragging its edges, since it has no
/// window frame of its own.
fn resize_edges(ui: &Ui, r: Rect, id: Id) {
    use CursorIcon as C;
    use ResizeDirection as D;
    let (e, c) = (EDGE, EDGE * 2.0);
    let zones = [
        (D::NorthWest, Rect::from_min_size(r.left_top(), vec2(c, c)), C::ResizeNorthWest),
        (D::NorthEast, Rect::from_min_size(pos2(r.right() - c, r.top()), vec2(c, c)), C::ResizeNorthEast),
        (D::SouthWest, Rect::from_min_size(pos2(r.left(), r.bottom() - c), vec2(c, c)), C::ResizeSouthWest),
        (D::SouthEast, Rect::from_min_size(pos2(r.right() - c, r.bottom() - c), vec2(c, c)), C::ResizeSouthEast),
        (D::North, Rect::from_min_max(pos2(r.left() + c, r.top()), pos2(r.right() - c, r.top() + e)), C::ResizeNorth),
        (D::South, Rect::from_min_max(pos2(r.left() + c, r.bottom() - e), pos2(r.right() - c, r.bottom())), C::ResizeSouth),
        (D::West, Rect::from_min_max(pos2(r.left(), r.top() + c), pos2(r.left() + e, r.bottom() - c)), C::ResizeWest),
        (D::East, Rect::from_min_max(pos2(r.right() - e, r.top() + c), pos2(r.right(), r.bottom() - c)), C::ResizeEast),
    ];
    for (i, (dir, zone, cursor)) in zones.into_iter().enumerate() {
        let resp = ui.interact(zone, id.with(("edge", i)), Sense::drag()).on_hover_cursor(cursor);
        if resp.hovered() && ui.input(|i| i.pointer.primary_pressed()) {
            ui.ctx().send_viewport_cmd(ViewportCommand::BeginResize(dir));
        }
    }
}

// ---- Buttons ----------------------------------------------------------------------------

fn hover_button(ui: &mut Ui, rect: Rect, id: Id, show: f32, kind: Btn, active: bool, tip: &str) -> bool {
    let resp = ui.interact(rect, id, Sense::click());
    paint_hover_button(ui, &resp, rect, show, kind, active);
    resp.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(tip).clicked()
}

fn paint_hover_button(ui: &Ui, resp: &egui::Response, rect: Rect, show: f32, kind: Btn, active: bool) {
    let p = ui.painter();
    let c = rect.center();
    let r = rect.width() * 0.5;
    let hot = resp.hovered() || active;
    let fill = if hot { ACCENT() } else { SURFACE() };
    let ink = if hot { ON_ACCENT() } else { TEXT() };
    p.circle_filled(c + vec2(0.0, 1.5), r, Color32::from_black_alpha((50.0 * show) as u8));
    p.circle_filled(c, r, fill.gamma_multiply(0.92 * show));
    p.circle_stroke(c, r - 0.5, Stroke::new(1.0, mix(LINE(), ACCENT(), 0.4).gamma_multiply(show)));
    let s = Stroke::new(1.5, ink.gamma_multiply(show));
    let u = r * 0.36;
    match kind {
        Btn::Close => {
            p.line_segment([c + vec2(-u, -u), c + vec2(u, u)], s);
            p.line_segment([c + vec2(-u, u), c + vec2(u, -u)], s);
        }
        Btn::PopOut | Btn::Dock => {
            // A small window with an arrow leaving it (or coming back).
            let b = Rect::from_min_max(c + vec2(-u * 1.1, -u * 0.4), c + vec2(u * 0.4, u * 1.1));
            p.rect_stroke(b, CornerRadius::same(2), s, StrokeKind::Middle);
            let (from, to) = if matches!(kind, Btn::PopOut) {
                (c + vec2(-u * 0.1, u * 0.1), c + vec2(u * 1.1, -u * 1.1))
            } else {
                (c + vec2(u * 1.1, -u * 1.1), c + vec2(-u * 0.1, u * 0.1))
            };
            p.line_segment([from, to], s);
            let dir = (to - from).normalized();
            let side = vec2(-dir.y, dir.x);
            let head = u * 0.6;
            p.line_segment([to, to - dir * head + side * head * 0.7], s);
            p.line_segment([to, to - dir * head - side * head * 0.7], s);
        }
        Btn::Pin => {
            let head = c + vec2(u * 0.35, -u * 0.35);
            p.circle_filled(head, u * 0.62, ink.gamma_multiply(show));
            p.line_segment([head, c + vec2(-u * 1.0, u * 1.0)], s);
        }
        Btn::More => {
            for k in [-1.0, 0.0, 1.0] {
                p.circle_filled(c + vec2(k * u * 0.95, 0.0), 1.7, ink.gamma_multiply(show));
            }
        }
    }
}

// ---- The card ---------------------------------------------------------------------------

/// A rounded card with a soft two-tone gradient, manga halftone dots in two
/// corners, a double outline and twinkling corner stars. `alpha` is how
/// solid the card is; `edge` how visible its outline is (it shows on hover
/// even when the card is clear, so you can see where to grab it).
fn paint_card(p: &Painter, r: Rect, alpha: f32, edge: f32, t: f32) {
    let radius = RADIUS as f32;
    if alpha > 0.003 {
        let top = mix(SURFACE(), ACCENT(), 0.22).gamma_multiply(alpha);
        let bottom = mix(SURFACE(), GOLD(), 0.12).gamma_multiply(alpha);
        gradient_round_rect(p, r.shrink(0.5), radius, top, bottom);
        let dots = ACCENT().gamma_multiply(0.20 * alpha);
        halftone(p, r, radius, true, dots);
        halftone(p, r, radius, false, mix(ACCENT(), GOLD(), 0.5).gamma_multiply(0.16 * alpha));
    }
    if edge > 0.003 {
        let outer = mix(ACCENT(), Color32::WHITE, 0.25).gamma_multiply(edge);
        p.rect_stroke(r.shrink(0.75), CornerRadius::same(RADIUS), Stroke::new(1.5, outer), StrokeKind::Middle);
        let inner = mix(TEXT(), ACCENT(), 0.3).gamma_multiply(0.22 * edge);
        p.rect_stroke(r.shrink(4.5), CornerRadius::same(RADIUS - 4), Stroke::new(1.0, inner), StrokeKind::Middle);
        // Two little stars in the bottom corners.
        for (k, at) in [pos2(r.left() + 13.0, r.bottom() - 13.0), pos2(r.right() - 13.0, r.bottom() - 13.0)].into_iter().enumerate() {
            let tw = 0.65 + 0.35 * (t * 2.3 + k as f32 * 2.1).sin();
            paint_sparkle(p, at, 5.0 * tw, mix(GOLD(), Color32::WHITE, 0.4).gamma_multiply(edge * tw));
        }
    }
}

/// A rounded rectangle filled with a top-to-bottom gradient (a triangle fan
/// from the center; colors are linear in y, so the fan reproduces it exactly).
fn gradient_round_rect(p: &Painter, r: Rect, radius: f32, top: Color32, bottom: Color32) {
    let radius = radius.min(r.width() * 0.5).min(r.height() * 0.5);
    let color_at = |pos: Pos2| lerp_premul(top, bottom, ((pos.y - r.top()) / r.height().max(1.0)).clamp(0.0, 1.0));
    let mut mesh = Mesh::default();
    mesh.colored_vertex(r.center(), color_at(r.center()));
    let corners = [
        (pos2(r.right() - radius, r.bottom() - radius), 0.0),
        (pos2(r.left() + radius, r.bottom() - radius), 0.25),
        (pos2(r.left() + radius, r.top() + radius), 0.5),
        (pos2(r.right() - radius, r.top() + radius), 0.75),
    ];
    let steps = 8;
    for (c, turn) in corners {
        for i in 0..=steps {
            let a = (turn + 0.25 * i as f32 / steps as f32) * TAU;
            let pt = c + vec2(a.cos(), a.sin()) * radius;
            mesh.colored_vertex(pt, color_at(pt));
        }
    }
    let n = mesh.vertices.len() as u32 - 1;
    for i in 1..n {
        mesh.add_triangle(0, i, i + 1);
    }
    mesh.add_triangle(0, n, 1);
    p.add(Shape::mesh(mesh));
}

/// Manga-style halftone dots that shrink away from a corner (top right, or
/// bottom left).
fn halftone(p: &Painter, r: Rect, radius: f32, top_right: bool, color: Color32) {
    let step = 9.0;
    let reach = (r.width().min(r.height()) * 0.42).min(140.0);
    let (corner, sx, sy) = if top_right {
        (pos2(r.right() - 7.0, r.top() + 7.0), -1.0, 1.0)
    } else {
        (pos2(r.left() + 7.0, r.bottom() - 7.0), 1.0, -1.0)
    };
    // Center of the rounded corner, to keep the dots inside it.
    let round_c = pos2(corner.x + sx * (radius - 7.0), corner.y + sy * (radius - 7.0));
    let n = (reach / step) as i32 + 1;
    for row in 0..n {
        for col in 0..n {
            let off = if row % 2 == 1 { step * 0.5 } else { 0.0 };
            let pos = pos2(corner.x + sx * (col as f32 * step + off), corner.y + sy * row as f32 * step);
            let d = (pos - corner).length() / reach;
            if d >= 1.0 {
                continue;
            }
            let rad = step * 0.36 * (1.0 - d);
            if rad < 0.45 {
                continue;
            }
            let in_corner = (pos.x - round_c.x) * sx < 0.0 && (pos.y - round_c.y) * sy < 0.0;
            if in_corner && (pos - round_c).length() > radius - rad - 3.0 {
                continue;
            }
            p.circle_filled(pos, rad, color);
        }
    }
}

/// The "NOW PLAYING ♪" tag: a slanted two-tone ribbon, like an anime title card.
fn paint_tag(p: &Painter, at: Pos2, playing: bool, t: f32, energy: f32) {
    let text = if playing { "NOW PLAYING" } else { "PAUSED" };
    let mut job = LayoutJob::default();
    job.append(
        text,
        0.0,
        TextFormat { font_id: FontId::proportional(11.0), color: ON_ACCENT(), extra_letter_spacing: 1.4, ..Default::default() },
    );
    let g = p.layout_job(job);
    let (h, skew) = (20.0, 6.0);
    let w = g.size().x + 20.0 + 14.0;
    let poly = |o: Vec2| vec![at + o + vec2(skew, 0.0), at + o + vec2(w + skew, 0.0), at + o + vec2(w, h), at + o + vec2(0.0, h)];
    p.add(Shape::convex_polygon(poly(vec2(3.0, 3.0)), GOLD(), Stroke::NONE));
    p.add(Shape::convex_polygon(poly(Vec2::ZERO), ACCENT(), Stroke::NONE));
    // A shine along the top edge.
    p.line_segment([at + vec2(skew + 3.0, 1.5), at + vec2(w + skew - 3.0, 1.5)], Stroke::new(1.0, Color32::from_white_alpha(70)));
    p.galley(pos2(at.x + 10.0, at.y + (h - g.size().y) * 0.5), g, ON_ACCENT());
    let bounce = -(t * 4.2).sin().abs() * 2.5 * energy;
    paint_note(p, pos2(at.x + w - 13.0, at.y + h * 0.5 + 3.5 + bounce), 12.0, ON_ACCENT(), false);
}

// ---- Effects ----------------------------------------------------------------------------

/// Petals, sparkles or notes drifting over the display. Everything comes from
/// the clock, so there is nothing to keep between frames. `fx` fades them a
/// little while paused.
fn paint_effects(p: &Painter, area: Rect, anim: Rect, effects: Effects, t: f32, fx: f32) {
    let size_k = (area.width() * area.height()).sqrt();
    match effects {
        Effects::Off => {}
        Effects::Sakura => {
            let n = ((size_k / 26.0) as u32).clamp(6, 22);
            for i in 0..n {
                let speed = 0.05 + 0.05 * hash(i, 1);
                let prog = (t * speed + hash(i, 2)).fract();
                let y = area.top() - 16.0 + prog * (area.height() + 32.0);
                let sway = (t * (0.6 + 0.8 * hash(i, 4)) + hash(i, 5) * TAU).sin() * 16.0;
                let x = area.left() + hash(i, 3) * area.width() + sway + prog * 26.0;
                let size = 6.0 + 6.0 * hash(i, 6);
                let angle = t * (0.6 + hash(i, 7)) * if i % 2 == 0 { 1.0 } else { -1.0 } + hash(i, 8) * TAU;
                let squash = (t * (0.8 + hash(i, 9)) + i as f32).cos().abs().max(0.25);
                let fade = (prog / 0.08).min((1.0 - prog) / 0.08).clamp(0.0, 1.0);
                paint_petal(p, pos2(x, y), size, angle, squash, fx * fade * (0.7 + 0.3 * hash(i, 10)));
            }
        }
        Effects::Sparkles => {
            let n = ((size_k / 34.0) as u32).clamp(5, 16);
            for i in 0..n {
                let freq = 0.5 + 0.6 * hash(i, 1);
                let phase = t * freq + hash(i, 2);
                // Each twinkle shows up somewhere new.
                let cycle = phase.floor() as u32;
                let k = phase.fract();
                let tw = (k * PI).sin().powi(2);
                let pos = pos2(
                    area.left() + 8.0 + hash(i * 31 + cycle, 3) * (area.width() - 16.0),
                    area.top() + 8.0 + hash(i * 31 + cycle, 4) * (area.height() - 16.0),
                );
                let size = (4.0 + 6.0 * hash(i * 31 + cycle, 5)) * (0.5 + 0.5 * tw);
                let color = if i % 3 == 0 { mix(ACCENT(), Color32::WHITE, 0.45) } else { mix(GOLD(), Color32::WHITE, 0.45) };
                paint_sparkle(p, pos, size, color.gamma_multiply(tw * fx));
            }
        }
        Effects::Notes => {
            let n = ((size_k / 40.0) as u32).clamp(5, 12);
            for i in 0..n {
                let speed = 0.12 + 0.1 * hash(i, 1);
                let prog = (t * speed + hash(i, 2)).fract();
                let y = anim.bottom() + 6.0 - prog * (anim.height() + 20.0);
                let x = area.left() + 10.0 + hash(i, 3) * (area.width() - 20.0) + (t * 1.3 + i as f32).sin() * 10.0;
                let size = 11.0 + 7.0 * hash(i, 4);
                let base = if i % 2 == 0 { ACCENT() } else { GOLD() };
                let color = mix(base, Color32::WHITE, 0.3).gamma_multiply((prog * PI).sin() * fx);
                paint_note(p, pos2(x, y), size, color, i % 3 == 0);
            }
        }
    }
}

/// A cherry blossom petal (with the little notch at its tip), tumbling:
/// `squash` flattens it as it turns over.
fn paint_petal(p: &Painter, c: Pos2, size: f32, angle: f32, squash: f32, alpha: f32) {
    if alpha <= 0.01 {
        return;
    }
    const OUTLINE: [(f32, f32); 12] = [
        (-0.50, 0.0),
        (-0.32, -0.20),
        (-0.05, -0.30),
        (0.25, -0.28),
        (0.44, -0.17),
        (0.52, -0.06),
        (0.40, 0.0),
        (0.52, 0.06),
        (0.44, 0.17),
        (0.25, 0.28),
        (-0.05, 0.30),
        (-0.32, 0.20),
    ];
    let (s, co) = angle.sin_cos();
    let at = |x: f32, y: f32| {
        let (x, y) = (x * size * 2.0, y * size * 2.0 * squash);
        c + vec2(x * co - y * s, x * s + y * co)
    };
    let mut mesh = Mesh::default();
    mesh.colored_vertex(at(0.0, 0.0), SAKURA_LIGHT.gamma_multiply(alpha));
    for (x, y) in OUTLINE {
        mesh.colored_vertex(at(x, y), SAKURA.gamma_multiply(alpha));
    }
    let n = OUTLINE.len() as u32;
    for i in 1..n {
        mesh.add_triangle(0, i, i + 1);
    }
    mesh.add_triangle(0, n, 1);
    p.add(Shape::mesh(mesh));
}

/// A four-pointed star with a soft glow.
fn paint_sparkle(p: &Painter, c: Pos2, r: f32, color: Color32) {
    if r < 0.5 || color.a() < 2 {
        return;
    }
    p.circle_filled(c, r * 0.9, color.gamma_multiply(0.18));
    let mut mesh = Mesh::default();
    mesh.colored_vertex(c, lerp_premul(color, Color32::WHITE.gamma_multiply(color.a() as f32 / 255.0), 0.6));
    for k in 0..8 {
        let a = k as f32 / 8.0 * TAU - PI * 0.5;
        let rr = if k % 2 == 0 { r } else { r * 0.24 };
        mesh.colored_vertex(c + vec2(a.cos(), a.sin()) * rr, color);
    }
    for i in 1..8 {
        mesh.add_triangle(0, i, i + 1);
    }
    mesh.add_triangle(0, 8, 1);
    p.add(Shape::mesh(mesh));
}

/// A music note (♪), or two joined (♫). `c` is the center of the (first) note head.
fn paint_note(p: &Painter, c: Pos2, s: f32, color: Color32, double: bool) {
    if color.a() < 2 {
        return;
    }
    let head = vec2(s * 0.24, s * 0.18);
    let stem_w = (s * 0.1).max(1.2);
    let stem = |hc: Pos2| (pos2(hc.x + head.x * 0.85, hc.y - head.y * 0.3), pos2(hc.x + head.x * 0.85, hc.y - s * 0.78));
    p.add(Shape::ellipse_filled(c, head, color));
    let (a0, a1) = stem(c);
    p.line_segment([a0, a1], Stroke::new(stem_w, color));
    if double {
        let c2 = c + vec2(s * 0.62, -s * 0.12);
        p.add(Shape::ellipse_filled(c2, head, color));
        let (b0, b1) = stem(c2);
        p.line_segment([b0, b1], Stroke::new(stem_w, color));
        p.line_segment([a1, b1], Stroke::new(stem_w * 1.8, color));
    } else {
        let flag = vec![a1, a1 + vec2(s * 0.26, s * 0.2), a1 + vec2(s * 0.2, s * 0.44)];
        p.add(Shape::line(flag, Stroke::new(stem_w, color)));
    }
}

// ---- Animations -------------------------------------------------------------------------

/// A record spinning at 33⅓ rpm, with the cover as its round label and a
/// soft glow around it that pulses with the music.
fn paint_vinyl(p: &Painter, rect: Rect, cover: Cover, t: f32, energy: f32) {
    let r = rect.width().min(rect.height()) * 0.44;
    let c = rect.center();
    let angle = t * 3.49;

    let pulse = 1.0 + 0.025 * (t * 4.2).sin() * energy;
    for k in 0..7 {
        let f = k as f32 / 7.0;
        let glow = mix(ACCENT(), GOLD(), f).gamma_multiply(0.07 * (1.0 - f) * (0.4 + 0.6 * energy));
        p.circle_filled(c, r * (1.03 + 0.035 * k as f32) * pulse, glow);
    }
    p.circle_filled(c + vec2(0.0, r * 0.04), r * 1.01, Color32::from_black_alpha(80));
    p.circle_filled(c, r, Color32::from_gray(14));
    for k in 0..18 {
        let rr = r * (0.45 + 0.53 * k as f32 / 18.0);
        let g = 26 + (k % 3) as u8 * 5;
        p.circle_stroke(c, rr, Stroke::new(1.0, Color32::from_gray(g)));
    }
    // Light catching the grooves (stays still while the record turns).
    for (a0, alpha) in [(-2.4_f32, 26u8), (0.75, 18)] {
        let arc: Vec<Pos2> = (0..=16)
            .map(|i| {
                let a = a0 + i as f32 / 16.0 * 0.8;
                c + vec2(a.cos(), a.sin()) * r * 0.78
            })
            .collect();
        p.add(Shape::line(arc, Stroke::new(r * 0.32, Color32::from_white_alpha(alpha / 3))));
    }
    p.circle_stroke(c, r, Stroke::new(2.0, mix(ACCENT(), Color32::WHITE, 0.35)));

    // The label turns with the record.
    let lr = r * 0.40;
    let n = 64;
    let mut mesh = match cover.tex {
        Some(tex) => Mesh::with_texture(tex),
        None => Mesh::default(),
    };
    let base = if cover.tex.is_some() {
        Color32::WHITE
    } else {
        Color32::from(Hsva::new(cover.hue.rem_euclid(1.0), 0.65, 0.75, 1.0))
    };
    let uv_of = |a: f32, k: f32| {
        if cover.tex.is_some() {
            pos2(0.5 + 0.5 * k * (a - angle).cos(), 0.5 + 0.5 * k * (a - angle).sin())
        } else {
            egui::epaint::WHITE_UV
        }
    };
    mesh.vertices.push(Vertex { pos: c, uv: uv_of(0.0, 0.0), color: base });
    for i in 0..=n {
        let a = i as f32 / n as f32 * TAU;
        mesh.vertices.push(Vertex { pos: c + vec2(a.cos(), a.sin()) * lr, uv: uv_of(a, 1.0), color: base });
    }
    for i in 0..n as u32 {
        mesh.add_triangle(0, 1 + i, 2 + i);
    }
    p.add(Shape::mesh(mesh));
    if cover.tex.is_none() {
        // A mark on a plain label, so you can see it turn.
        let m = c + vec2(angle.cos(), angle.sin()) * lr * 0.62;
        p.circle_filled(m, lr * 0.12, Color32::from_white_alpha(170));
    }
    p.circle_stroke(c, lr, Stroke::new(1.5, Color32::from_black_alpha(120)));
    p.circle_filled(c, r * 0.035, Color32::from_gray(8));
}

/// Rounded dancing bars with a glow, a little bead floating over each, and a
/// soft reflection. They settle down when paused.
fn paint_bars(p: &Painter, rect: Rect, t: f32, energy: f32) {
    let n = ((rect.width() / 18.0) as usize).clamp(8, 40);
    let gap = 4.0;
    let bw = (rect.width() - gap * (n as f32 - 1.0)) / n as f32;
    let base = rect.top() + rect.height() * 0.72;
    let max_h = rect.height() * 0.6;
    let round = CornerRadius::same((bw * 0.5).min(127.0) as u8);
    for i in 0..n {
        let f = i as f32;
        let wave = (t * (2.1 + (f * 0.37).sin()) + f * 0.71).sin() * 0.55
            + (t * (3.7 + (f * 0.53).cos()) + f * 1.93).sin() * 0.30
            + (t * 1.3 + f * 0.21).sin() * 0.15;
        let h = bw + max_h * (0.12 + 0.88 * wave.abs()) * (0.08 + 0.92 * energy);
        let x = rect.left() + f * (bw + gap);
        let k = f / (n - 1).max(1) as f32;
        let color = mix(ACCENT(), GOLD(), k);
        let bar = Rect::from_min_max(pos2(x, base - h), pos2(x + bw, base));
        p.rect_filled(bar.expand(2.5), round, color.gamma_multiply(0.16));
        p.rect_filled(bar, round, color);
        p.circle_filled(pos2(bar.center().x, bar.top() - bw * 0.9), bw * 0.32, mix(color, Color32::WHITE, 0.5));
        let refl = Rect::from_min_max(pos2(x, base + 3.0), pos2(x + bw, base + 3.0 + h * 0.3));
        p.rect_filled(refl, round, color.gamma_multiply(0.15));
    }
}

/// The cover on a white card, floating gently and pulsing with the music.
fn paint_cover_card(p: &Painter, rect: Rect, cover: Cover, t: f32, energy: f32) {
    let s = rect.width().min(rect.height()) * 0.80 * (1.0 + 0.025 * (t * 2.2).sin() * energy);
    let bob = (t * 1.6).sin() * 4.0 * energy;
    let r = Rect::from_center_size(rect.center() + vec2(0.0, bob), vec2(s, s));
    for i in 0..6 {
        let spread = i as f32 * 2.5;
        p.rect_filled(r.translate(vec2(0.0, 6.0 - bob * 0.5)).expand(6.0 + spread), CornerRadius::same(14), Color32::from_black_alpha(14));
    }
    p.rect_filled(r.expand(6.0), CornerRadius::same(12), Color32::from_gray(250));
    match cover.tex {
        Some(tex) => rounded_image(p, r, 8, tex),
        None => art::paint(p, r, cover),
    }
    // A sparkle on the card's corner.
    let tw = 0.7 + 0.3 * (t * 2.0).sin();
    paint_sparkle(p, r.right_top() + vec2(-2.0, 2.0), 9.0 * tw, mix(GOLD(), Color32::WHITE, 0.5));
}

// ---- Helpers ----------------------------------------------------------------------------

/// A picture with rounded corners.
fn rounded_image(p: &Painter, r: Rect, radius: u8, tex: egui::TextureId) {
    let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    p.add(RectShape::filled(r, CornerRadius::same(radius), Color32::WHITE).with_texture(tex, uv));
}

/// Text with an outline around it (and fake bold by drawing it twice).
fn outlined(p: &Painter, pos: Pos2, g: Arc<Galley>, color: Color32, outline: Color32, bold: bool) {
    if outline.a() > 0 {
        for (dx, dy) in [(-1.0, 0.0), (1.0, 0.0), (0.0, -1.0), (0.0, 1.0), (-0.8, -0.8), (0.8, 0.8), (-0.8, 0.8), (0.8, -0.8)] {
            p.galley_with_override_text_color(pos + vec2(dx, dy) * 1.2, g.clone(), outline);
        }
    }
    if bold {
        p.galley(pos + vec2(0.6, 0.0), g.clone(), color);
    }
    p.galley(pos, g, color);
}

fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let l = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t) as u8;
    Color32::from_rgb(l(a.r(), b.r()), l(a.g(), b.g()), l(a.b(), b.b()))
}

/// Blend two (premultiplied) colors, alpha included.
fn lerp_premul(a: Color32, b: Color32, t: f32) -> Color32 {
    let l = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgba_premultiplied(l(a.r(), b.r()), l(a.g(), b.g()), l(a.b(), b.b()), l(a.a(), b.a()))
}

/// A stable pseudo-random number in 0..1 for particle `i`, property `k`.
fn hash(i: u32, k: u32) -> f32 {
    let mut x = i.wrapping_mul(0x9E37_79B1) ^ k.wrapping_mul(0x85EB_CA77).rotate_left(13);
    x ^= x >> 15;
    x = x.wrapping_mul(0x2C1B_3C6D);
    x ^= x >> 12;
    x = x.wrapping_mul(0x297A_2D39);
    x ^= x >> 15;
    x as f32 / u32::MAX as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Run the card for a few frames with these input events, as a headless egui.
    fn card_frames(m: &mut NpModel, frames: Vec<Vec<egui::Event>>, popout: bool) {
        let ctx = egui::Context::default();
        let full = Rect::from_min_size(Pos2::ZERO, vec2(320.0, 430.0));
        for (i, events) in std::iter::once(Vec::new()).chain(frames).enumerate() {
            let input = egui::RawInput {
                screen_rect: Some(full),
                time: Some(i as f64 * 0.05),
                events,
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| {
                if popout {
                    m.draw_popout(ui);
                } else {
                    m.card(ui, full, false);
                }
            });
            out.textures_delta.clear(); // no GPU here

        }
    }

    fn click(at: Pos2) -> Vec<Vec<egui::Event>> {
        let button = |pressed| egui::Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        vec![vec![egui::Event::PointerMoved(at)], vec![button(true)], vec![button(false)]]
    }

    #[test]
    fn card_buttons_reach_the_app() {
        let mut m = NpModel { title: "Song".into(), duration: 100.0, ..Default::default() };
        m.np.show_info = true;
        // The play button: centered, in the controls row under the song.
        let info_top = 430.0 - PAD - INFO_H + 6.0;
        card_frames(&mut m, click(pos2(160.0, info_top + 84.0)), false);
        assert!(matches!(m.player.as_slice(), [PlayerCmd::Toggle]), "{:?}", m.player);
        assert!(m.playing, "shown as playing straight away");
        assert!(m.has_news());
    }

    #[test]
    fn popout_passes_shortcut_keys_on() {
        let mut m = NpModel::default();
        let key = |pressed| egui::Event::Key {
            key: Key::Space,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: Modifiers::NONE,
        };
        card_frames(&mut m, vec![vec![key(true)], vec![key(false)]], true);
        assert_eq!(m.keys, [(Modifiers::NONE, Key::Space)]);
        assert!(m.has_news(), "wakes the main window");
    }

    #[test]
    fn animation_runs_on_real_time_and_settles_when_paused() {
        let mut m = NpModel { playing: true, ..Default::default() };
        m.np.fps = 30;
        assert_eq!(m.frame(), Duration::from_secs_f32(1.0 / 30.0));
        m.last_draw = Instant::now() - Duration::from_millis(50);
        m.tick();
        assert!(m.clock > 0.04 && m.energy > 0.0);
        assert!(m.animating());
        m.playing = false;
        for _ in 0..200 {
            m.last_draw = Instant::now() - Duration::from_millis(100);
            m.tick();
        }
        assert!(!m.animating(), "stops asking for frames once settled");
        m.np.fps = 0;
        assert!(m.frame().is_zero());
    }

    #[test]
    fn hash_is_stable_and_in_range() {
        for i in 0..200 {
            for k in 0..12 {
                let h = hash(i, k);
                assert!((0.0..=1.0).contains(&h));
                assert_eq!(h, hash(i, k));
            }
        }
        // Different particles get different values.
        assert_ne!(hash(1, 3), hash(2, 3));
        assert_ne!(hash(1, 3), hash(1, 4));
    }

    #[test]
    fn premultiplied_blend_keeps_alpha_in_step() {
        let a = Color32::from_rgba_premultiplied(100, 0, 0, 100);
        let b = Color32::from_rgba_premultiplied(0, 0, 200, 200);
        let m = lerp_premul(a, b, 0.5);
        assert_eq!((m.r(), m.b(), m.a()), (50, 100, 150));
        assert_eq!(lerp_premul(a, b, 0.0), a);
        assert_eq!(lerp_premul(a, b, 1.0), b);
    }
}
