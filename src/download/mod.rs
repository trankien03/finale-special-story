//! Downloading songs from links: YouTube, SoundCloud, Bandcamp and the many
//! other sites yt-dlp supports. Looks links up, runs a small queue of
//! downloads in the background, and names / tags the results.

pub mod finish;
pub mod meta;
pub mod tools;
pub mod ytdlp;

use std::collections::{HashSet, VecDeque};
use std::path::PathBuf;
use std::process::Child;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};

use egui::ColorImage;

pub use finish::Overrides;
pub use meta::SongMeta;
pub use tools::Tools;
pub use ytdlp::{Entry, Lookup, Phase};

use crate::state::AudioFormat;

/// How many songs download at the same time.
const WORKERS: usize = 2;
/// Tries per song before giving up (sites and connections fail now and then).
pub const ATTEMPTS: u32 = 5;
/// Seconds to wait before try 2, 3, 4 and 5.
const RETRY_WAIT: [u64; 4] = [2, 4, 8, 15];

/// Is a failure worth trying again? Not for problems that won't go away
/// by themselves (a private video, a link no site supports, a full disk).
pub fn worth_retrying(error: &str) -> bool {
    const PERMANENT: [&str; 12] = [
        "Cancelled",
        "can't download from this link",
        "is private",
        "signed-in account",
        "isn't available",
        "Nothing was found",
        "No audio could be found",
        "isn't installed",
        "ffmpeg is missing",
        "Couldn't use the folder",
        "Couldn't save",
        "Couldn't find a folder",
    ];
    !PERMANENT.iter().any(|p| error.contains(p))
}

/// One song to download.
#[derive(Clone, Debug)]
pub struct JobSpec {
    pub id: u64,
    pub url: String,
    pub overrides: Overrides,
    pub folder: PathBuf,
    pub format: AudioFormat,
    pub tools: Tools,
}

/// Where one song in the Downloads list is.
#[derive(Clone, Debug, PartialEq)]
pub enum JobState {
    Waiting,
    Running(Phase),
    Done(PathBuf),
    Failed(String),
    Cancelled,
}

/// One song in the Downloads list.
pub struct Job {
    pub spec: JobSpec,
    /// Stable id of the song on its site ("Youtube:abc123").
    pub source: String,
    pub title: String,
    pub artist: String,
    /// Playlist (by name) to add the song to when it's done.
    pub playlist: Option<String>,
    pub state: JobState,
}

impl Job {
    /// Waiting or downloading.
    pub fn active(&self) -> bool {
        matches!(self.state, JobState::Waiting | JobState::Running(_))
    }
}

/// News from the download queue.
pub enum Event {
    Phase(u64, Phase),
    /// Where the song went and its details, or why it failed.
    Done(u64, Result<(PathBuf, SongMeta), String>),
}

struct Shared {
    queue: Mutex<VecDeque<JobSpec>>,
    wake: Condvar,
    cancelled: Mutex<HashSet<u64>>,
    shutdown: AtomicBool,
    /// The yt-dlp each worker is running, so it can be stopped.
    running: Vec<Arc<Mutex<Option<Child>>>>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Temporary folders for downloads in progress.
fn work_root() -> Option<PathBuf> {
    crate::scan::cache_dir().map(|d| d.join("downloading"))
}

/// The download queue. Songs wait their turn; [`WORKERS`] download at once.
pub struct Manager {
    shared: Arc<Shared>,
    tx: Sender<Event>,
    rx: Receiver<Event>,
    started: bool,
    ctx: egui::Context,
}

impl Manager {
    pub fn new(ctx: egui::Context) -> Self {
        // Leftovers from a run that was closed mid-download.
        if let Some(root) = work_root() {
            let _ = std::fs::remove_dir_all(root);
        }
        let (tx, rx) = mpsc::channel();
        Self {
            shared: Arc::new(Shared {
                queue: Mutex::new(VecDeque::new()),
                wake: Condvar::new(),
                cancelled: Mutex::new(HashSet::new()),
                shutdown: AtomicBool::new(false),
                running: (0..WORKERS).map(|_| Arc::new(Mutex::new(None))).collect(),
            }),
            tx,
            rx,
            started: false,
            ctx,
        }
    }

    pub fn push(&mut self, job: JobSpec) {
        if !self.started {
            self.started = true;
            for slot in 0..WORKERS {
                let (shared, tx, ctx) = (self.shared.clone(), self.tx.clone(), self.ctx.clone());
                std::thread::spawn(move || worker(shared, slot, tx, ctx));
            }
        }
        lock(&self.shared.cancelled).remove(&job.id);
        lock(&self.shared.queue).push_back(job);
        self.shared.wake.notify_one();
    }

    /// Stop a song: drops it from the queue, or stops its download.
    pub fn cancel(&self, id: u64) {
        lock(&self.shared.cancelled).insert(id);
        lock(&self.shared.queue).retain(|j| j.id != id);
    }

    /// News since the last call.
    pub fn poll(&self) -> Vec<Event> {
        self.rx.try_iter().collect()
    }

    /// Stop everything (the app is closing).
    pub fn shutdown(&self) {
        self.shared.shutdown.store(true, Ordering::Relaxed);
        lock(&self.shared.queue).clear();
        for slot in &self.shared.running {
            if let Some(child) = lock(slot).as_mut() {
                let _ = child.kill();
            }
        }
        self.shared.wake.notify_all();
    }
}

impl Drop for Manager {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn worker(shared: Arc<Shared>, slot: usize, tx: Sender<Event>, ctx: egui::Context) {
    loop {
        let job = {
            let mut q = lock(&shared.queue);
            loop {
                if shared.shutdown.load(Ordering::Relaxed) {
                    return;
                }
                if let Some(j) = q.pop_front() {
                    break j;
                }
                q = shared.wake.wait(q).unwrap_or_else(|e| e.into_inner());
            }
        };
        let cancelled = || shared.shutdown.load(Ordering::Relaxed) || lock(&shared.cancelled).contains(&job.id);
        if cancelled() {
            log::debug!("Download {} skipped (cancelled)", job.id);
            continue;
        }
        log::info!("Download {} started: {}", job.id, job.url);
        let mut attempt = 1;
        let result = loop {
            let result = match work_root().map(|r| r.join(job.id.to_string())) {
                None => Err("Couldn't find a folder to download into".to_owned()),
                Some(work) => {
                    let _ = std::fs::remove_dir_all(&work);
                    let result = std::fs::create_dir_all(&work)
                        .map_err(|e| e.to_string())
                        .and_then(|_| {
                            ytdlp::download(&job.tools, &job.url, job.format, &work, &cancelled, &shared.running[slot], |p| {
                                let _ = tx.send(Event::Phase(job.id, p));
                                ctx.request_repaint();
                            })
                        })
                        .and_then(|d| finish::finish(&d, &job.overrides, &job.folder, &job.url));
                    let _ = std::fs::remove_dir_all(&work);
                    result
                }
            };
            match result {
                Err(e) if attempt < ATTEMPTS && worth_retrying(&e) && !cancelled() => {
                    let wait = RETRY_WAIT[(attempt - 1) as usize];
                    log::warn!("Download {} try {attempt} of {ATTEMPTS} failed ({e}); trying again in {wait} s", job.id);
                    attempt += 1;
                    let _ = tx.send(Event::Phase(job.id, Phase::Retrying { attempt, of: ATTEMPTS }));
                    ctx.request_repaint();
                    // Wait, but stop at once if it's cancelled or the app closes.
                    let until = std::time::Instant::now() + std::time::Duration::from_secs(wait);
                    while std::time::Instant::now() < until && !cancelled() {
                        std::thread::sleep(std::time::Duration::from_millis(100));
                    }
                    if cancelled() {
                        break Err("Cancelled".to_owned());
                    }
                }
                Err(e) if attempt > 1 && e != "Cancelled" => break Err(format!("{e} (tried {attempt} times)")),
                other => break other,
            }
        };
        if shared.shutdown.load(Ordering::Relaxed) {
            return;
        }
        match &result {
            Ok((path, _)) => log::info!("Download {} saved: {}", job.id, path.display()),
            Err(e) => log::warn!("Download {} failed: {e}", job.id),
        }
        let _ = tx.send(Event::Done(job.id, result));
        ctx.request_repaint();
    }
}

/// Look a link up on a background thread.
pub fn lookup_async(ctx: egui::Context, tools: Tools, url: String, whole_playlist: Option<bool>) -> Receiver<Result<Lookup, String>> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        log::info!("Looking up {url} (whole playlist: {whole_playlist:?})");
        let result = ytdlp::lookup(&tools, &url, whole_playlist);
        match &result {
            Ok(l) => log::info!(
                "Look-up: {} \u{201C}{}\u{201D} on {}, {} songs{}",
                if l.is_playlist { "playlist" } else { "song" },
                l.title,
                l.site,
                l.entries.len(),
                l.capped.map(|c| format!(" (first {c} only)")).unwrap_or_default()
            ),
            Err(e) => log::warn!("Look-up failed: {e}"),
        }
        let _ = tx.send(result);
        ctx.request_repaint();
    });
    rx
}

/// Fetch a thumbnail for the download window, cut square like the song's
/// picture will be.
pub fn preview_async(ctx: egui::Context, url: String) -> Receiver<Option<ColorImage>> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let img = tools::fetch_small(&url).ok().and_then(|b| image::load_from_memory(&b).ok()).map(|img| {
            let img = finish::square_cover(img).resize(256, 256, image::imageops::FilterType::Triangle).to_rgba8();
            ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], img.as_raw())
        });
        let _ = tx.send(img);
        ctx.request_repaint();
    });
    rx
}
