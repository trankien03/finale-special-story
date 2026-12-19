//! Setup for Finale: Special Story. Run it to install or update Finale for
//! the current user; installed as `uninstall.exe`, `--uninstall` removes it.
//! If the window can't open (no OpenGL), plain message boxes do the same.

// No console window.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod install;
mod ui;

use std::path::PathBuf;

use install::{APP_NAME, Options, VERSION};

struct Args {
    uninstall: bool,
    dir: Option<PathBuf>,
    temp_copy: bool,
}

fn args() -> Args {
    let mut a = Args { uninstall: false, dir: None, temp_copy: false };
    let mut it = std::env::args_os().skip(1);
    while let Some(arg) = it.next() {
        match arg.to_string_lossy().as_ref() {
            "--uninstall" => a.uninstall = true,
            "--temp-copy" => a.temp_copy = true,
            "--dir" => a.dir = it.next().map(PathBuf::from),
            _ => {}
        }
    }
    a
}

fn main() {
    let args = args();
    let mode = if args.uninstall {
        // Run as <install dir>\uninstall.exe, or as its temp copy.
        let dir = args
            .dir
            .clone()
            .or_else(|| std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.to_owned())))
            .unwrap_or_else(install::default_dir);
        if !args.temp_copy && install::hand_over_to_temp_copy(&dir) {
            return;
        }
        ui::Mode::Uninstall { dir }
    } else {
        ui::Mode::Install
    };
    let uninstalling = matches!(mode, ui::Mode::Uninstall { .. });
    let fallback_dir = match &mode {
        ui::Mode::Uninstall { dir } => dir.clone(),
        ui::Mode::Install => install::installed().map(|i| i.dir).unwrap_or_else(install::default_dir),
    };

    let title = if uninstalling { format!("Uninstall {APP_NAME}") } else { format!("{APP_NAME} Setup") };
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(&title)
            .with_inner_size([620.0, 440.0])
            .with_resizable(false)
            .with_maximize_button(false)
            .with_icon(icon()),
        renderer: eframe::Renderer::Glow,
        centered: true,
        ..Default::default()
    };
    let shown = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        eframe::run_native(&title, options, Box::new(move |cc| Ok(Box::new(ui::SetupApp::new(&cc.egui_ctx, mode)))))
    }));
    if !matches!(shown, Ok(Ok(()))) {
        fallback(uninstalling, fallback_dir);
    }
    if args.temp_copy {
        install::delete_self_later();
    }
}

fn icon() -> std::sync::Arc<egui::IconData> {
    let icon = image::load_from_memory(include_bytes!("../../assets/icon.png"))
        .map(|img| {
            let img = img.to_rgba8();
            let (width, height) = img.dimensions();
            egui::IconData { rgba: img.into_raw(), width, height }
        })
        .unwrap_or_default();
    std::sync::Arc::new(icon)
}

/// Setup with message boxes only, for PCs where the window can't open.
fn fallback(uninstalling: bool, dir: PathBuf) {
    if uninstalling {
        let q = format!("Remove {APP_NAME} from this PC?\n\nYour settings and music files are kept.");
        if !msg::ask(&q) {
            return;
        }
        match install::uninstall(&dir, false) {
            Ok(()) => msg::info(&format!("{APP_NAME} has been removed.")),
            Err(e) => msg::error(&e),
        }
        return;
    }
    let q = format!(
        "Install {APP_NAME} {VERSION} to\n{}\n\nShortcuts are added to the Start menu and the desktop.",
        dir.display()
    );
    if !msg::ask(&q) {
        return;
    }
    let opts = Options { dir: dir.clone(), desktop: true, start_menu: true };
    match install::install(&opts, &|_, _| {}) {
        Ok(()) => {
            if msg::ask(&format!("{APP_NAME} is installed. Open it now?")) {
                install::launch(&dir);
            }
        }
        Err(e) => msg::error(&e),
    }
}

#[cfg(windows)]
mod msg {
    #[link(name = "user32")]
    unsafe extern "system" {
        fn MessageBoxW(hwnd: isize, text: *const u16, caption: *const u16, kind: u32) -> i32;
    }

    fn show(text: &str, kind: u32) -> i32 {
        let wide = |s: &str| s.encode_utf16().chain(std::iter::once(0)).collect::<Vec<u16>>();
        let (t, c) = (wide(text), wide(super::APP_NAME));
        // SAFETY: both strings are NUL-terminated UTF-16 that outlive the call.
        unsafe { MessageBoxW(0, t.as_ptr(), c.as_ptr(), kind) }
    }

    pub fn ask(text: &str) -> bool {
        const MB_YESNO: u32 = 0x4;
        const MB_ICONQUESTION: u32 = 0x20;
        const IDYES: i32 = 6;
        show(text, MB_YESNO | MB_ICONQUESTION) == IDYES
    }

    pub fn info(text: &str) {
        show(text, 0x40);
    }

    pub fn error(text: &str) {
        show(text, 0x10);
    }
}

#[cfg(not(windows))]
mod msg {
    pub fn ask(text: &str) -> bool {
        eprintln!("{text} (assuming yes)");
        true
    }
    pub fn info(text: &str) {
        eprintln!("{text}");
    }
    pub fn error(text: &str) {
        eprintln!("{text}");
    }
}
