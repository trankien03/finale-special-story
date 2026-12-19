//! The setup window: choose where to install, shortcuts, progress, done.
//! Also the "remove Finale" window when run as the uninstaller.

use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, TryRecvError};

use egui::{
    Align, Align2, Color32, CornerRadius, CursorIcon, FontId, Frame, Layout, Margin, Rect, RichText, Sense, Stroke,
    TextEdit, TextureHandle, Ui, Vec2, pos2, vec2,
};

use crate::elevate;
use crate::install::{self, APP_NAME, Installed, Options, Scope, VERSION};

// Colors from the app icon.
const NIGHT: Color32 = Color32::from_rgb(0x15, 0x12, 0x2c);
const PANEL: Color32 = Color32::from_rgb(0x1f, 0x1b, 0x3d);
const FIELD: Color32 = Color32::from_rgb(0x2a, 0x25, 0x52);
const LINE: Color32 = Color32::from_rgb(0x3c, 0x36, 0x6e);
const TEXT: Color32 = Color32::from_rgb(0xee, 0xf4, 0xfb);
const MUTED: Color32 = Color32::from_rgb(0xa9, 0xb3, 0xd6);
const MAGENTA: Color32 = Color32::from_rgb(0xff, 0x3f, 0xb4);
const MAGENTA_HOVER: Color32 = Color32::from_rgb(0xff, 0x6c, 0xc6);
const CYAN: Color32 = Color32::from_rgb(0x6f, 0xd0, 0xf5);
const ERROR: Color32 = Color32::from_rgb(0xff, 0x8a, 0x9a);

pub enum Mode {
    Install,
    Uninstall { dir: PathBuf, scope: Scope },
}

enum Stage {
    Choose,
    Working,
    Done,
    Failed(String),
}

enum Msg {
    Progress(f32, String),
    Done(Result<(), String>),
}

pub struct SetupApp {
    mode: Mode,
    stage: Stage,
    /// Earlier installs: just for you, and for everyone.
    existing_user: Option<Installed>,
    existing_machine: Option<Installed>,
    /// Who to install for.
    scope: Scope,
    dir: String,
    desktop: bool,
    start_menu: bool,
    launch: bool,
    remove_data: bool,
    progress: f32,
    /// Waiting on the admin part (no progress to show).
    waiting: bool,
    status: String,
    rx: Option<Receiver<Msg>>,
    pick: Option<Receiver<Option<PathBuf>>>,
    icon: Option<TextureHandle>,
}

pub fn style(ctx: &egui::Context) {
    let mut v = egui::Visuals::dark();
    v.panel_fill = NIGHT;
    v.window_fill = PANEL;
    v.extreme_bg_color = FIELD;
    v.selection.bg_fill = MAGENTA.gamma_multiply(0.55);
    v.selection.stroke = Stroke::new(1.0, TEXT);
    v.hyperlink_color = CYAN;
    v.override_text_color = Some(TEXT);
    for w in [&mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open] {
        w.corner_radius = CornerRadius::same(6);
    }
    v.widgets.inactive.bg_fill = FIELD;
    v.widgets.inactive.weak_bg_fill = FIELD;
    v.widgets.inactive.bg_stroke = Stroke::new(1.0, LINE);
    v.widgets.hovered.bg_fill = LINE;
    v.widgets.hovered.weak_bg_fill = LINE;
    v.widgets.hovered.bg_stroke = Stroke::new(1.0, CYAN.gamma_multiply(0.7));
    v.widgets.active.bg_fill = MAGENTA.gamma_multiply(0.6);
    ctx.set_visuals(v);
    ctx.global_style_mut(|s| {
        s.spacing.item_spacing = vec2(8.0, 8.0);
        s.spacing.button_padding = vec2(12.0, 6.0);
        s.spacing.icon_width = 18.0;
        s.spacing.icon_width_inner = 10.0;
    });
}

/// A rounded button; the primary one is filled magenta.
fn pill(ui: &mut Ui, label: &str, primary: bool, enabled: bool) -> bool {
    let font = FontId::proportional(15.0);
    let color = if primary { Color32::WHITE } else { TEXT };
    let galley = ui.painter().layout_no_wrap(label.to_owned(), font, color);
    let size = galley.size() + vec2(40.0, 18.0);
    let (rect, resp) = ui.allocate_exact_size(size, if enabled { Sense::click() } else { Sense::hover() });
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, label));
    let resp = if enabled { resp.on_hover_cursor(CursorIcon::PointingHand) } else { resp };
    let round = CornerRadius::same((size.y / 2.0) as u8);
    let alpha = if enabled { 1.0 } else { 0.4 };
    if primary {
        let fill = if resp.hovered() { MAGENTA_HOVER } else { MAGENTA };
        ui.painter().rect_filled(rect, round, fill.gamma_multiply(alpha));
    } else {
        let stroke = if resp.hovered() { TEXT } else { MUTED };
        ui.painter().rect_stroke(rect, round, Stroke::new(1.3, stroke.gamma_multiply(alpha)), egui::StrokeKind::Inside);
    }
    ui.painter().galley(rect.center() - galley.size() / 2.0, galley, color.gamma_multiply(alpha));
    enabled && resp.clicked()
}

fn muted(text: impl Into<String>) -> RichText {
    RichText::new(text).size(13.5).color(MUTED)
}

impl SetupApp {
    pub fn new(ctx: &egui::Context, mode: Mode) -> Self {
        style(ctx);
        let icon = image::load_from_memory(include_bytes!("../../assets/icon.png")).ok().map(|img| {
            let img = img.to_rgba8();
            let size = [img.width() as usize, img.height() as usize];
            ctx.load_texture("icon", egui::ColorImage::from_rgba_unmultiplied(size, img.as_raw()), egui::TextureOptions::LINEAR)
        });
        let existing_user = install::installed(Scope::User);
        let existing_machine = install::installed(Scope::Machine);
        // Updating keeps the earlier choice; a first install is just for you.
        let (scope, dir) = match (&mode, existing_user.as_ref().or(existing_machine.as_ref())) {
            (Mode::Uninstall { dir, scope }, _) => (*scope, dir.clone()),
            (Mode::Install, Some(e)) => (e.scope, e.dir.clone()),
            (Mode::Install, None) => (Scope::User, Scope::User.default_dir()),
        };
        Self {
            mode,
            stage: Stage::Choose,
            existing_user,
            existing_machine,
            scope,
            dir: dir.display().to_string(),
            desktop: true,
            start_menu: true,
            launch: true,
            remove_data: false,
            progress: 0.0,
            waiting: false,
            status: String::new(),
            rx: None,
            pick: None,
            icon,
        }
    }

    fn start(&mut self, ctx: &egui::Context) {
        let (tx, rx) = mpsc::channel();
        let dir = PathBuf::from(self.dir.trim());
        let ctx = ctx.clone();
        match &self.mode {
            Mode::Install if self.scope.needs_elevation() => {
                // For everyone: a second, admin copy of setup does the work.
                let mut args = vec!["--silent".to_owned(), "--all-users".to_owned(), "--dir".to_owned()];
                args.push(dir.to_string_lossy().into_owned());
                if !self.desktop {
                    args.push("--no-desktop".to_owned());
                }
                if !self.start_menu {
                    args.push("--no-start-menu".to_owned());
                }
                self.waiting = true;
                std::thread::spawn(move || {
                    let _ = tx.send(Msg::Progress(0.0, "Waiting for admin permission, then installing for everyone\u{2026}".to_owned()));
                    ctx.request_repaint();
                    let r = elevate::run_elevated_setup(args);
                    let _ = tx.send(Msg::Done(r));
                    ctx.request_repaint();
                });
            }
            Mode::Install => {
                let opts = Options { dir, desktop: self.desktop, start_menu: self.start_menu, scope: self.scope };
                std::thread::spawn(move || {
                    let report = |p: f32, s: &str| {
                        let _ = tx.send(Msg::Progress(p, s.to_owned()));
                        ctx.request_repaint();
                    };
                    let r = install::install(&opts, &report);
                    let _ = tx.send(Msg::Done(r));
                    ctx.request_repaint();
                });
            }
            Mode::Uninstall { dir, scope } => {
                let (dir, scope, remove_data) = (dir.clone(), *scope, self.remove_data);
                self.waiting = scope.needs_elevation();
                std::thread::spawn(move || {
                    let r = if scope.needs_elevation() {
                        let _ = tx.send(Msg::Progress(0.0, "Waiting for admin permission, then removing Finale\u{2026}".to_owned()));
                        ctx.request_repaint();
                        let mut args = vec!["--silent".to_owned(), "--uninstall".to_owned(), "--all-users".to_owned()];
                        args.extend(["--dir".to_owned(), dir.to_string_lossy().into_owned()]);
                        elevate::run_elevated_setup(args)
                    } else {
                        let _ = tx.send(Msg::Progress(0.5, "Removing Finale\u{2026}".to_owned()));
                        install::uninstall(&dir, scope)
                    };
                    // Your own settings: removed by you, never by the admin copy.
                    let r = r.and_then(|()| if remove_data { install::remove_data() } else { Ok(()) });
                    let _ = tx.send(Msg::Done(r));
                    ctx.request_repaint();
                });
            }
        }
        self.progress = 0.0;
        self.status = "Starting\u{2026}".to_owned();
        self.stage = Stage::Working;
        self.rx = Some(rx);
    }

    fn poll(&mut self) {
        if let Some(rx) = &self.rx {
            loop {
                match rx.try_recv() {
                    Ok(Msg::Progress(p, s)) => {
                        self.progress = p;
                        self.status = s;
                    }
                    Ok(Msg::Done(r)) => {
                        self.waiting = false;
                        self.stage = match r {
                            Ok(()) => Stage::Done,
                            Err(e) => Stage::Failed(e),
                        };
                        self.rx = None;
                        break;
                    }
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => {
                        self.stage = Stage::Failed("Setup stopped unexpectedly.".to_owned());
                        self.rx = None;
                        break;
                    }
                }
            }
        }
        if let Some(rx) = &self.pick {
            match rx.try_recv() {
                Ok(picked) => {
                    if let Some(p) = picked {
                        // Installing into a chosen folder: use a subfolder for Finale.
                        self.dir = p.join(install::SHORT_NAME).display().to_string();
                    }
                    self.pick = None;
                }
                Err(TryRecvError::Disconnected) => self.pick = None,
                Err(TryRecvError::Empty) => {}
            }
        }
    }

    fn header(&self, ui: &mut Ui) {
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 86.0), Sense::hover());
        let p = ui.painter();
        let icon_rect = Rect::from_min_size(rect.min + vec2(0.0, 4.0), Vec2::splat(78.0));
        if let Some(icon) = &self.icon {
            p.image(icon.id(), icon_rect, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
        }
        let x = icon_rect.right() + 18.0;
        p.text(pos2(x, rect.top() + 14.0), Align2::LEFT_TOP, APP_NAME, FontId::proportional(26.0), TEXT);
        let sub = match self.mode {
            Mode::Install => format!("Version {VERSION} beta  \u{00B7}  a music player for your own songs"),
            Mode::Uninstall { .. } => format!("Version {VERSION}  \u{00B7}  uninstall"),
        };
        p.text(pos2(x + 1.0, rect.top() + 50.0), Align2::LEFT_TOP, sub, FontId::proportional(14.0), MUTED);
        // A thin magenta-to-cyan line, like the icon's ribbon.
        let y = rect.bottom() - 1.0;
        let steps = 40;
        for i in 0..steps {
            let t = i as f32 / steps as f32;
            let c = lerp_color(MAGENTA, CYAN, t);
            let x0 = rect.left() + rect.width() * t;
            let x1 = rect.left() + rect.width() * (t + 1.0 / steps as f32);
            p.line_segment([pos2(x0, y), pos2(x1, y)], Stroke::new(2.0, c.gamma_multiply(0.8)));
        }
    }

    fn body(&mut self, ui: &mut Ui, ctx: &egui::Context) {
        match (&self.mode, &self.stage) {
            (Mode::Install, Stage::Choose) => {
                let title = match self.existing() {
                    Some(e) => format!("Update Finale (installed: {})", e.version.as_deref().unwrap_or("older version")),
                    None => "Install Finale on this PC".to_owned(),
                };
                ui.label(RichText::new(title).size(19.0));
                ui.add_space(2.0);
                ui.label(muted("Install for"));
                let before = self.scope;
                ui.radio_value(&mut self.scope, Scope::User, "Just me  \u{2014}  no admin password needed");
                ui.radio_value(&mut self.scope, Scope::Machine, "Everyone who uses this PC  \u{2014}  Windows asks for admin permission");
                if self.scope != before {
                    self.scope_changed(before);
                }
                if self.other_existing().is_some() {
                    ui.label(muted(match self.scope {
                        Scope::User => "Finale is also installed for everyone; this adds a second copy just for you.",
                        Scope::Machine => "Finale is also installed just for you; you can remove that copy in Settings \u{203A} Apps.",
                    }));
                }
                ui.add_space(4.0);
                ui.label(muted("Install to"));
                ui.horizontal(|ui| {
                    ui.add(
                        TextEdit::singleline(&mut self.dir)
                            .font(FontId::proportional(14.0))
                            .margin(Margin::symmetric(8, 6))
                            .desired_width(ui.available_width() - 100.0),
                    );
                    if ui.button("Browse\u{2026}").clicked() && self.pick.is_none() {
                        let (tx, rx) = mpsc::channel();
                        let ctx = ctx.clone();
                        std::thread::spawn(move || {
                            let _ = tx.send(rfd::FileDialog::new().set_title("Install Finale in").pick_folder());
                            ctx.request_repaint();
                        });
                        self.pick = Some(rx);
                    }
                });
                ui.add_space(4.0);
                let (menu, desktop) = match self.scope {
                    Scope::User => ("Add Finale to the Start menu", "Put a shortcut on the desktop"),
                    Scope::Machine => ("Add Finale to everyone's Start menu", "Put a shortcut on everyone's desktop"),
                };
                ui.checkbox(&mut self.start_menu, menu);
                ui.checkbox(&mut self.desktop, desktop);
                ui.checkbox(&mut self.launch, "Open Finale when setup is done");
            }
            (Mode::Uninstall { dir, scope }, Stage::Choose) => {
                ui.label(RichText::new("Remove Finale from this PC?").size(19.0));
                ui.label(muted(format!("From {}", dir.display())));
                if *scope == Scope::Machine {
                    ui.label(muted("It's installed for everyone, so Windows asks for admin permission."));
                }
                ui.add_space(6.0);
                ui.checkbox(&mut self.remove_data, "Also delete my settings, playlists, likes and download tools");
                ui.label(muted("Your music files, including songs you downloaded, are never deleted."));
            }
            (_, Stage::Working) => {
                let what = if matches!(self.mode, Mode::Install) { "Installing\u{2026}" } else { "Removing\u{2026}" };
                ui.label(RichText::new(what).size(19.0));
                ui.add_space(8.0);
                ui.add(
                    egui::ProgressBar::new(self.progress)
                        .desired_height(10.0)
                        .fill(MAGENTA)
                        .corner_radius(5)
                        .animate(self.waiting),
                );
                ui.label(muted(&self.status));
            }
            (Mode::Install, Stage::Done) => {
                ui.label(RichText::new("Finale is installed").size(19.0));
                let place = match (self.start_menu, self.desktop) {
                    (true, true) => Some("in the Start menu and on your desktop"),
                    (true, false) => Some("in the Start menu"),
                    (false, true) => Some("on your desktop"),
                    (false, false) => None,
                };
                if let Some(place) = place {
                    ui.label(muted(format!("You'll find it {place}.")));
                }
                ui.label(muted("To remove it later: Settings \u{203A} Apps \u{203A} Finale: Special Story."));
                ui.add_space(6.0);
                ui.checkbox(&mut self.launch, "Open Finale now");
            }
            (Mode::Uninstall { .. }, Stage::Done) => {
                ui.label(RichText::new("Finale has been removed").size(19.0));
                let note = if self.remove_data {
                    "Your settings were deleted too. Your music files were not touched."
                } else {
                    "Your settings and playlists were kept, in case you install Finale again."
                };
                ui.label(muted(note));
            }
            (_, Stage::Failed(e)) => {
                ui.label(RichText::new("Something went wrong").size(19.0));
                ui.label(RichText::new(e).size(14.0).color(ERROR));
            }
        }
    }

    fn footer(&mut self, ui: &mut Ui, ctx: &egui::Context) {
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            let close = |ctx: &egui::Context| ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            match (&self.mode, &self.stage) {
                (Mode::Install, Stage::Choose) => {
                    let label = if self.existing().is_some() { "Update" } else { "Install" };
                    if pill(ui, label, true, !self.dir.trim().is_empty()) {
                        self.start(ctx);
                    }
                    if pill(ui, "Cancel", false, true) {
                        close(ctx);
                    }
                }
                (Mode::Uninstall { .. }, Stage::Choose) => {
                    if pill(ui, "Remove", true, true) {
                        self.start(ctx);
                    }
                    if pill(ui, "Cancel", false, true) {
                        close(ctx);
                    }
                }
                (_, Stage::Working) => {
                    pill(ui, "Please wait\u{2026}", true, false);
                }
                (Mode::Install, Stage::Done) => {
                    if pill(ui, "Finish", true, true) {
                        if self.launch {
                            install::launch(&PathBuf::from(self.dir.trim()));
                        }
                        close(ctx);
                    }
                }
                (Mode::Uninstall { .. }, Stage::Done) => {
                    if pill(ui, "Close", true, true) {
                        close(ctx);
                    }
                }
                (_, Stage::Failed(_)) => {
                    if pill(ui, "Try again", true, true) {
                        self.stage = Stage::Choose;
                    }
                    if pill(ui, "Close", false, true) {
                        close(ctx);
                    }
                }
            }
        });
    }
}

impl SetupApp {
    /// The earlier install for the chosen scope.
    fn existing(&self) -> Option<&Installed> {
        match self.scope {
            Scope::User => self.existing_user.as_ref(),
            Scope::Machine => self.existing_machine.as_ref(),
        }
    }

    /// The earlier install for the other scope.
    fn other_existing(&self) -> Option<&Installed> {
        match self.scope {
            Scope::User => self.existing_machine.as_ref(),
            Scope::Machine => self.existing_user.as_ref(),
        }
    }

    /// Switched between "just me" and "everyone": follow with the folder,
    /// unless you chose one yourself.
    fn scope_changed(&mut self, before: Scope) {
        let was_default = PathBuf::from(self.dir.trim()) == before.default_dir()
            || self.existing_for(before).is_some_and(|e| PathBuf::from(self.dir.trim()) == e.dir);
        if was_default {
            let dir = self.existing().map(|e| e.dir.clone()).unwrap_or_else(|| self.scope.default_dir());
            self.dir = dir.display().to_string();
        }
    }

    fn existing_for(&self, scope: Scope) -> Option<&Installed> {
        match scope {
            Scope::User => self.existing_user.as_ref(),
            Scope::Machine => self.existing_machine.as_ref(),
        }
    }
}

fn lerp_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let l = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgb(l(a.r(), b.r()), l(a.g(), b.g()), l(a.b(), b.b()))
}

impl eframe::App for SetupApp {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        self.poll();
        let ctx = ui.ctx().clone();
        egui::CentralPanel::default().frame(Frame::new().fill(NIGHT).inner_margin(Margin::same(26))).show(ui, |ui| {
            self.header(ui);
            ui.add_space(14.0);
            let footer_h = 44.0;
            let body_h = (ui.available_height() - footer_h).max(60.0);
            ui.allocate_ui_with_layout(vec2(ui.available_width(), body_h), Layout::top_down(Align::LEFT), |ui| {
                ui.set_min_height(body_h);
                self.body(ui, &ctx);
            });
            self.footer(ui, &ctx);
        });
        if matches!(self.stage, Stage::Working) {
            ctx.request_repaint_after(std::time::Duration::from_millis(50));
        }
    }
}
