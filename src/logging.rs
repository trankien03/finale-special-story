//! Debug builds only: everything the app does is logged to the console and
//! to `finale-debug.log` next to the exe (the previous run's log is kept as
//! `finale-debug.old.log`). Release builds compile all logging out.
//!
//! Finale's own messages are logged at every level; libraries (graphics,
//! audio, HTTP) only when they warn. `FINALE_LOG=trace` also shows the
//! chattiest messages (every scanned file, every download progress line).

use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use log::{Level, LevelFilter, Log, Metadata, Record};

struct Logger {
    file: Mutex<Option<File>>,
    start: Instant,
    ours: LevelFilter,
}

impl Log for Logger {
    fn enabled(&self, m: &Metadata) -> bool {
        if m.target().starts_with("finale") { m.level() <= self.ours } else { m.level() <= Level::Warn }
    }

    fn log(&self, r: &Record) {
        if !self.enabled(r.metadata()) {
            return;
        }
        let t = self.start.elapsed().as_secs_f64();
        let target = r.target().strip_prefix("finale::").unwrap_or(r.target());
        let line = format!("[{t:9.3}] {:<5} {target}: {}", r.level(), r.args());
        eprintln!("{line}");
        if let Some(f) = self.file.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
            let _ = writeln!(f, "{line}");
        }
    }

    fn flush(&self) {
        if let Some(f) = self.file.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
            let _ = f.flush();
        }
    }
}

/// Where the debug log goes: next to the exe.
pub fn log_path() -> Option<PathBuf> {
    std::env::current_exe().ok()?.parent().map(|d| d.join("finale-debug.log"))
}

/// "2026-12-19 13:45:07 UTC", without a date library.
fn utc_now() -> String {
    let secs = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let (days, rem) = ((secs / 86_400) as i64, secs % 86_400);
    // Civil date from days since 1970-01-01 (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02} {:02}:{:02}:{:02} UTC", rem / 3600, rem % 3600 / 60, rem % 60)
}

/// Start logging (debug builds only).
pub fn init() {
    if !cfg!(debug_assertions) {
        return;
    }
    let path = log_path();
    // A renderer-fallback restart continues the same log.
    let restarted = std::env::var(crate::render::STAGE_VAR).is_ok_and(|s| s != "0");
    let file = path.as_ref().and_then(|p| {
        if !restarted && p.exists() {
            let _ = std::fs::rename(p, p.with_file_name("finale-debug.old.log"));
        }
        OpenOptions::new().create(true).append(true).open(p).ok()
    });
    let ours = match std::env::var("FINALE_LOG").ok().as_deref() {
        Some("trace") => LevelFilter::Trace,
        Some("info") => LevelFilter::Info,
        _ => LevelFilter::Debug,
    };
    let logger = Logger { file: Mutex::new(file), start: Instant::now(), ours };
    if log::set_boxed_logger(Box::new(logger)).is_err() {
        return;
    }
    log::set_max_level(LevelFilter::Trace);

    // Crashes go into the log too.
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        log::error!("PANIC: {info}");
        log::logger().flush();
        previous(info);
    }));

    log::info!(
        "Finale {} (debug build) started {}{}",
        env!("CARGO_PKG_VERSION"),
        utc_now(),
        if restarted { " (restarted with another renderer)" } else { "" }
    );
    if let Some(p) = &path {
        log::info!("Log file: {}", p.display());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utc_clock_is_well_formed() {
        let s = utc_now();
        assert_eq!(s.len(), "2026-12-19 13:45:07 UTC".len(), "{s}");
        assert!(s.starts_with("20") && s.ends_with(" UTC"), "{s}");
    }
}
