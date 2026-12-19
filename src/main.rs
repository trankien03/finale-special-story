// Hide the console window on Windows release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod anim;
mod app;
mod art;
mod audio;
mod data;
mod download;
mod logging;
mod lyrics;
mod media;
mod player;
mod render;
mod scan;
mod state;
mod theme;
#[cfg(test)]
mod testutil;
mod ui;
mod winfix;

use std::process::ExitCode;
use std::time::{Duration, Instant};

use render::Renderer;

/// A renderer that fails to start does so almost immediately. If the app ran
/// longer than this, a failure is a real crash, not a graphics-setup problem,
/// so we don't retry with another renderer.
const STARTUP_WINDOW: Duration = Duration::from_secs(15);

fn run(renderer: Renderer) -> Result<(), String> {
    // See-through windows cost a little GPU: only when the pop-out is in use.
    let see_through = state::default_path().and_then(|p| state::load(&p)).is_some_and(|s| s.now_playing.popout);
    log::info!("See-through windows: {}", if see_through { "on (pop-out in use)" } else { "off" });
    let options = render::native_options(renderer, see_through);
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        eframe::run_native(
            "Finale: Special Story",
            options,
            Box::new(|cc| {
                theme::apply(&cc.egui_ctx, &theme::ThemeColors::default());
                Ok(Box::new(app::FinaleApp::new(cc.egui_ctx.clone())))
            }),
        )
    }));
    match result {
        Ok(Ok(())) => Ok(()),
        Ok(Err(e)) => Err(e.to_string()),
        Err(_) => Err("the graphics setup panicked".to_owned()),
    }
}

/// Start this same program again on the next renderer, wait for it, and
/// return its exit code. (A window system can't be re-initialised inside one
/// process, so a fresh process is the reliable way to try again.)
fn relaunch(next_stage: usize) -> Option<ExitCode> {
    let exe = std::env::current_exe().ok()?;
    let status = std::process::Command::new(exe)
        .args(std::env::args_os().skip(1))
        .env(render::STAGE_VAR, next_stage.to_string())
        .status()
        .ok()?;
    Some(if status.success() { ExitCode::SUCCESS } else { ExitCode::FAILURE })
}

fn main() -> ExitCode {
    logging::init();
    let plan = render::Plan::from_env();
    let renderer = plan.chain[plan.stage];
    log::info!(
        "Renderer: {} (try {} of {}), graphics card preference: {:?}",
        renderer.name(),
        plan.stage + 1,
        plan.chain.len(),
        render::gpu_preference()
    );
    let started = Instant::now();

    let Err(err) = run(renderer) else {
        log::info!("Finale closed");
        return ExitCode::SUCCESS;
    };

    let message = format!("Finale: renderer '{}' failed: {err}", renderer.name());
    log::error!("{message}");
    eprintln!("{message}");

    let can_retry = started.elapsed() < STARTUP_WINDOW && plan.stage + 1 < plan.chain.len();
    if can_retry {
        let next = plan.chain[plan.stage + 1];
        eprintln!("Finale: trying '{}' instead...", next.name());
        if let Some(code) = relaunch(plan.stage + 1) {
            return code;
        }
        eprintln!("Finale: could not restart the app.");
    }

    // Release builds on Windows have no console, so keep a log the user can open.
    let log = std::env::temp_dir().join("finale-error.log");
    let _ = std::fs::write(&log, format!("{message}\n"));
    eprintln!("Finale: details saved to {}", log.display());
    ExitCode::FAILURE
}
