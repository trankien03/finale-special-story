use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::{Duration, Instant};

use egui::{ColorImage, Context, Key, Modifiers, TextureHandle};

mod downloads;
mod watch;

pub use downloads::{FolderFor, Have, Pick, fmt_bytes, open_folder, show_in_folder, status_text};

use crate::anim::{self, Decoded};
use crate::audio::{self, Audio};
use crate::data::{Library, ScannedTrack, fnv1a};
use crate::media::{Media, MediaCmd, NowPlaying};
use crate::player::Player;
use crate::scan::{self, ScanMsg};
use crate::download::tools::InstallMsg;
use crate::download::{Job, Manager, Tools};
use crate::lyrics::{self, Lyrics};
use crate::state::{
    self, Animation, Appearance, DownloadSettings, LyricsSettings, NowPlayingSettings, Resume, Saved, SavedPlaylist,
    StartPage, Startup, TrackEdit,
};
use crate::theme;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum View {
    Home,
    Search,
    Library,
    Liked,
    Queue,
    /// The artist named in `FinaleApp::artist`.
    Artist,
    Album(usize),
    /// One of the demo library's built-in playlists.
    Playlist(usize),
    /// One of your own playlists (`FinaleApp::playlists`).
    MyPlaylist(usize),
    Settings,
    /// Songs downloading from links.
    Downloads,
    /// The playing song's lyrics.
    Lyrics,
}

/// Lyrics for the playing song.
#[derive(Clone)]
pub enum LyricsStatus {
    /// Not looked for (nothing asked for them yet).
    Idle,
    Loading,
    Found(std::sync::Arc<Lyrics>),
    None,
    Failed(String),
}

/// Sleep timer: pause the music later.
#[derive(Clone, Copy, PartialEq)]
pub enum Sleep {
    At(Instant),
    /// When the song playing now ends.
    EndOfSong,
}

/// What a file picked in a dialog, or a picture being decoded, is for.
#[derive(Clone, Copy, PartialEq, Eq)]
enum PicFor {
    Background,
    Gif,
}

/// Background pictures are kept at most this wide/tall.
const BACKGROUND_PX: u32 = 2560;

/// A playlist you made. Songs are remembered by `Track::key()`, so the
/// playlist survives restarts and library changes.
pub struct UserPlaylist {
    pub name: String,
    pub keys: Vec<String>,
    /// `keys` that are in the library right now, as track ids.
    pub ids: Vec<usize>,
    pub hue: f32,
    pub motif: u8,
}

impl UserPlaylist {
    fn new(name: String, keys: Vec<String>) -> Self {
        let h = fnv1a(&name);
        Self { name, keys, ids: Vec::new(), hue: (h % 1000) as f32 / 1000.0, motif: ((h >> 10) % 4) as u8 }
    }
}

/// What can be done to songs from their right-click menu.
#[derive(Clone)]
pub enum TrackAction {
    PlayNext(Vec<usize>),
    AddToQueue(Vec<usize>),
    AddToPlaylist(usize, Vec<usize>),
    NewPlaylistWith(Vec<usize>),
    RemoveFromPlaylist { playlist: usize, ids: Vec<usize> },
    /// Queue positions.
    RemoveFromQueue(Vec<usize>),
    MoveInQueue { from: usize, to: usize },
    /// Dragged in the queue: positions, dropped before position `gap`.
    MoveQueueRows { positions: Vec<usize>, gap: usize },
    /// Dragged in a playlist: rows (indexes into its songs), dropped before row `gap`.
    MovePlaylistRows { playlist: usize, rows: Vec<usize>, gap: usize },
    ToggleLike(usize),
    /// Like (true) or unlike several songs.
    SetLiked(Vec<usize>, bool),
    GoToArtist(String),
    GoToAlbum(usize),
    Edit(usize),
    RemoveFromLibrary(Vec<usize>),
}

/// The picture part of the "Edit details" dialog.
pub enum ImagePick {
    /// Leave the song's picture as it is.
    Keep,
    /// Go back to the album's cover.
    Reset,
    /// A newly chosen picture, already shrunk.
    New { image: ColorImage, preview: TextureHandle },
}

/// A dialog shown over the app.
pub enum Modal {
    EditTrack { id: usize, title: String, artist: String, image: ImagePick, whole_album: bool },
    NewPlaylist { name: String, add: Vec<usize> },
    RenamePlaylist { index: usize, name: String },
    DeletePlaylist { index: usize },
}

/// A short message shown above the player bar.
pub struct Toast {
    pub text: String,
    pub error: bool,
    /// `egui` time at which it disappears.
    pub until: f64,
}

/// A scan that is running in the background.
pub struct ScanJob {
    rx: Receiver<ScanMsg>,
    pub total: usize,
    pub done: usize,
    added: usize,
    /// Startup rescans don't announce themselves.
    quiet: bool,
}

pub struct FinaleApp {
    pub lib: Library,
    pub view: View,
    pub player: Player,
    pub liked: HashSet<usize>,
    pub search: String,
    pub library_tab: usize,
    /// Artist shown on the artist page.
    pub artist: String,
    pub playlists: Vec<UserPlaylist>,
    pub modal: Option<Modal>,
    /// Ask the search box to take keyboard focus (Ctrl+F).
    pub focus_search: bool,
    /// Songs selected in a song list.
    pub selection: crate::ui::Selection,
    /// After songs were dragged, the list (whose songs just changed) that
    /// keeps the selection.
    pub selection_follow: Option<crate::ui::ListMode>,

    pub audio: Audio,
    /// Most recently started songs, newest first.
    pub recent: Vec<usize>,
    pub toast: Option<Toast>,
    pub scan: Option<ScanJob>,
    /// Output device chosen by the user; `None` follows the system default.
    pub output_device: Option<String>,
    pub appearance: Appearance,
    pub np: NowPlayingSettings,
    pub startup: Startup,
    /// Background picture (and its width / height).
    pub background: Option<(TextureHandle, f32)>,
    /// Your GIF for the "Now playing" display, once decoded.
    /// The Now playing card's song, settings, GIF and animation, shared
    /// with the pop-out window (which draws on its own schedule).
    pub np_model: crate::ui::SharedNp,
    /// Size and place the pop-out window opened with. Kept fixed while it is
    /// open, so moving or resizing it doesn't fight the window builder.
    pub np_window_start: Option<([f32; 2], Option<[f32; 2]>)>,
    /// The main window's handle (Windows), 0 until known.
    pub main_window: isize,
    pub sleep: Option<Sleep>,
    /// When the last frame ran (for real time between frames).
    last_frame: Instant,

    /// "Download from link": the window, the Downloads list and its settings.
    pub download_dialog: Option<Box<crate::ui::DownloadDialog>>,
    pub downloads: Vec<Job>,
    pub dl: DownloadSettings,
    /// Where yt-dlp / ffmpeg are (looked up when needed).
    pub tools: Tools,
    pub dl_install: Option<Receiver<InstallMsg>>,
    pub dl_install_progress: Option<(&'static str, u64, Option<u64>)>,
    pub dl_install_error: Option<String>,
    pub dl_update: Option<Receiver<Result<String, String>>>,
    /// Sound outputs, as last listed.
    pub devices: Vec<String>,
    pub lyrics: LyricsStatus,
    pub lyrics_settings: LyricsSettings,
    /// The song (key) the lyrics are for or being looked up for.
    lyrics_for: Option<String>,
    lyrics_rx: Option<Receiver<(String, Result<Option<Lyrics>, String>)>>,
    /// Lyric line the Lyrics page last scrolled to.
    pub lyrics_line: Option<usize>,
    /// When you last scrolled the lyrics yourself.
    pub lyrics_follow_paused: Option<Instant>,
    dl_folder_pick: Option<Receiver<Option<(FolderFor, PathBuf)>>>,
    dl_manager: Option<Manager>,
    /// Songs downloaded from links: source id → file.
    downloaded: BTreeMap<String, String>,
    /// Finished downloads waiting to be added to the library.
    dl_scan: Vec<PathBuf>,
    dl_next_id: u64,
    /// Songs done / failed since the Downloads list was last idle.
    dl_finished: (usize, usize),

    /// A picture is being decoded for this.
    decoding: Vec<(PicFor, Receiver<Result<Decoded, String>>)>,
    pic_dialog: Option<(PicFor, Receiver<Option<PathBuf>>)>,
    pending_resume: Option<Resume>,
    /// Start the next loaded song this many seconds in (resume).
    resume_at: Option<f32>,

    scan_queue: Vec<(Vec<PathBuf>, bool)>,
    scan_started: Instant,
    dialog: Option<Receiver<Vec<PathBuf>>>,
    image_dialog: Option<Receiver<Option<PathBuf>>>,
    sources: Vec<PathBuf>,
    /// Liked songs by `Track::key()`; survives library changes and restarts.
    liked_keys: HashSet<String>,
    edits: BTreeMap<String, TrackEdit>,
    removed_keys: HashSet<String>,
    /// Pictures from "Edit details", by file name, loaded once.
    art_cache: HashMap<String, TextureHandle>,
    ctx: Context,

    state_path: Option<PathBuf>,
    dirty: bool,
    last_save: Instant,
    saved_volume: f32,

    /// `player.load_id` the audio engine has caught up with.
    loaded_id: u64,
    /// The current song is a real file playing through the engine.
    real: bool,
    /// Songs in a row that failed to load (stops endless skipping).
    fail_streak: usize,

    media: Option<Media>,
    media_tried: bool,
    /// Last known system default output (to follow it when it changes).
    default_device: Option<String>,
    device_check: Instant,
    /// Debug builds: what was last logged (see `watch.rs`).
    watch: watch::Watch,
}

const DEMO_LIKES: [&str; 5] = ["Curtain Call", "Last Train Home", "Rain on Glass", "Afterglow", "First Light"];
const DEMO_RECENT: [&str; 5] = ["Curtain Call", "Afterglow", "Rain on Glass", "Lantern Season", "Mile Marker"];
const RECENT_MAX: usize = 12;

/// The keyboard shortcuts (Ctrl+F for search is handled separately).
pub const SHORTCUTS: &[(Modifiers, Key)] = &[
    (Modifiers::COMMAND, Key::ArrowRight),
    (Modifiers::COMMAND, Key::ArrowLeft),
    (Modifiers::COMMAND, Key::ArrowUp),
    (Modifiers::COMMAND, Key::ArrowDown),
    (Modifiers::NONE, Key::Space),
    (Modifiers::NONE, Key::ArrowRight),
    (Modifiers::NONE, Key::ArrowLeft),
    (Modifiers::NONE, Key::M),
    (Modifiers::NONE, Key::S),
    (Modifiers::NONE, Key::R),
    (Modifiers::NONE, Key::L),
    (Modifiers::NONE, Key::N),
    (Modifiers::NONE, Key::Q),
    (Modifiers::NONE, Key::Y),
];

/// Nothing moving: still look every few seconds (new default sound output).
const REPAINT_IDLE: Duration = Duration::from_secs(3);
/// A song playing: the progress bar and time move (4 times a second is smooth).
const REPAINT_PLAYING: Duration = Duration::from_millis(250);
/// Minimized while playing: only to keep the music going.
const REPAINT_HIDDEN: Duration = Duration::from_secs(1);
/// The last moments of a song, so the next one starts without a gap.
const REPAINT_SONG_END: Duration = Duration::from_millis(15);
/// A scan or other progress bar.
const REPAINT_PROGRESS: Duration = Duration::from_millis(100);

impl FinaleApp {
    pub fn new(ctx: Context) -> Self {
        let state_path = state::default_path();
        let saved = state_path.as_deref().and_then(state::load);
        let first_run = saved.is_none();
        let saved = saved.unwrap_or_default();

        let sources: Vec<PathBuf> = saved.sources.iter().map(PathBuf::from).collect();
        // With saved music folders, skip the demo so it doesn't flash up
        // while the real library loads.
        let lib = if sources.is_empty() { Library::sample() } else { Library::empty_local() };

        let mut player = Player::new();
        let volume = saved.volume.unwrap_or(0.7).clamp(0.0, 1.0);
        player.volume = volume;

        let liked_keys: HashSet<String> = if first_run {
            DEMO_LIKES.iter().map(|t| format!("demo:{t}")).collect()
        } else {
            saved.liked.into_iter().collect()
        };

        log::info!(
            "Settings: {} ({})",
            state_path.as_ref().map(|p| p.display().to_string()).unwrap_or_else(|| "none".to_owned()),
            if first_run { "first run" } else { "loaded" }
        );
        log::debug!(
            "Saved: {} music folders/files, {} playlists, {} liked, {} edits, {} removed, {} downloaded",
            saved.sources.len(),
            saved.playlists.len(),
            liked_keys.len(),
            saved.edits.len(),
            saved.removed.len(),
            saved.downloaded.len()
        );
        let audio = Audio::open(saved.output_device.as_deref());
        log::info!(
            "Sound output: {}",
            audio.device_name().map(str::to_owned).or_else(|| audio.init_error().map(|e| format!("none ({e})"))).unwrap_or_else(|| "none".to_owned())
        );
        let pending_resume = if saved.startup.resume { saved.resume } else { None };
        let mut app = Self {
            lib,
            view: View::Home,
            player,
            liked: HashSet::new(),
            search: String::new(),
            library_tab: 0,
            artist: String::new(),
            playlists: saved.playlists.into_iter().map(|p| UserPlaylist::new(p.name, p.tracks)).collect(),
            modal: None,
            focus_search: false,
            selection: Default::default(),
            selection_follow: None,
            audio,
            recent: Vec::new(),
            toast: None,
            scan: None,
            output_device: saved.output_device,
            appearance: saved.appearance,
            np: saved.now_playing,
            startup: saved.startup,
            background: None,
            np_model: Default::default(),
            np_window_start: None,
            main_window: 0,
            sleep: None,
            last_frame: Instant::now(),
            download_dialog: None,
            downloads: Vec::new(),
            dl: saved.downloads,
            tools: Tools::default(),
            dl_install: None,
            dl_install_progress: None,
            dl_install_error: None,
            dl_update: None,
            devices: Vec::new(),
            lyrics: LyricsStatus::Idle,
            lyrics_settings: saved.lyrics,
            lyrics_for: None,
            lyrics_rx: None,
            lyrics_line: None,
            lyrics_follow_paused: None,
            dl_folder_pick: None,
            dl_manager: None,
            downloaded: saved.downloaded,
            dl_scan: Vec::new(),
            dl_next_id: 0,
            dl_finished: (0, 0),
            decoding: Vec::new(),
            pic_dialog: None,
            pending_resume,
            resume_at: None,
            scan_queue: Vec::new(),
            scan_started: Instant::now(),
            dialog: None,
            image_dialog: None,
            sources: sources.clone(),
            liked_keys,
            edits: saved.edits,
            removed_keys: saved.removed.into_iter().collect(),
            art_cache: HashMap::new(),
            ctx,
            state_path,
            dirty: false,
            last_save: Instant::now(),
            saved_volume: volume,
            loaded_id: 0,
            real: false,
            fail_streak: 0,
            media: None,
            media_tried: false,
            default_device: audio::default_device_name(),
            device_check: Instant::now(),
            watch: watch::Watch::new(),
        };
        app.apply_saved(0, false);
        app.rebuild_liked();
        app.rebuild_playlists();
        app.loaded_id = app.player.load_id;
        app.apply_appearance();
        if let Some(f) = app.appearance.background.clone() {
            app.load_picture(PicFor::Background, &f);
        }
        if let Some(f) = app.np.gif.clone() {
            app.load_picture(PicFor::Gif, &f);
        }
        app.view = match app.startup.page {
            StartPage::Home => View::Home,
            StartPage::Library => View::Library,
            StartPage::Liked => View::Liked,
            StartPage::Queue => View::Queue,
        };
        if let Some(e) = app.audio.init_error().map(str::to_owned) {
            app.toast(format!("{e}. Playback will be silent."), true);
        } else if let Some(want) = &app.output_device {
            if app.audio.device_name() != Some(want.as_str()) {
                app.toast(format!("\u{201C}{want}\u{201D} isn't connected, so sound plays on the default output."), false);
            }
        }

        if app.lib.is_demo {
            app.queue_demo();
            app.resume();
        } else {
            app.enqueue_scan(sources, true);
        }

        // Handy for screenshots / quick checks: FINALE_VIEW=album|library|search|liked|playlist|queue
        if let Ok(v) = std::env::var("FINALE_VIEW") {
            app.view = match v.as_str() {
                "album" => View::Album(0),
                "library" => View::Library,
                "search" => View::Search,
                "liked" => View::Liked,
                "queue" => View::Queue,
                "playlist" if !app.lib.playlists.is_empty() => View::Playlist(0),
                _ => View::Home,
            };
        }
        if let Ok(q) = std::env::var("FINALE_SEARCH") {
            app.search = q;
            app.view = View::Search;
        }
        if std::env::var("FINALE_PLAY").is_ok() {
            app.player.playing = true;
        }
        app
    }

    // ---- Library ----------------------------------------------------------------

    /// Demo only: queue the featured album, paused, so the player bar is alive.
    fn queue_demo(&mut self) {
        if let Some(&first) = self.lib.album_order(true).first() {
            self.player.queue = self.lib.albums[first].tracks.clone();
            self.player.pos = 1.min(self.player.queue.len().saturating_sub(1));
            self.player.elapsed = 47.0;
        }
        self.recent = DEMO_RECENT.iter().filter_map(|n| self.lib.find(n)).collect();
    }

    fn rebuild_liked(&mut self) {
        self.liked = self
            .lib
            .visible_ids()
            .filter(|&i| self.liked_keys.contains(&self.lib.tracks[i].key))
            .collect();
    }

    fn rebuild_playlists(&mut self) {
        for pl in &mut self.playlists {
            pl.ids = pl
                .keys
                .iter()
                .filter_map(|k| self.lib.id_for_key(k))
                .filter(|&i| !self.lib.tracks[i].removed)
                .collect();
        }
    }

    /// Apply saved edits and removals to tracks `first..` (new arrivals).
    /// `restore` (the user added these files again): removed songs come back.
    fn apply_saved(&mut self, first: usize, restore: bool) -> usize {
        let mut restored = 0;
        for id in first..self.lib.tracks.len() {
            let key = self.lib.tracks[id].key.clone();
            if let Some(e) = self.edits.get(&key).cloned() {
                self.apply_edit_to(id, &e);
            }
            if self.removed_keys.contains(&key) {
                if restore {
                    self.removed_keys.remove(&key);
                    self.dirty = true;
                    restored += 1;
                } else {
                    self.lib.remove(id);
                }
            }
        }
        restored
    }

    fn apply_edit_to(&mut self, id: usize, e: &TrackEdit) {
        let t = &self.lib.tracks[id];
        let title = e.title.clone().unwrap_or_else(|| t.orig_title.clone());
        let artist = e.artist.clone().unwrap_or_else(|| t.orig_artist.clone());
        if title != t.title {
            self.lib.set_title(id, title);
        }
        if artist != self.lib.tracks[id].artist {
            self.lib.set_artist(id, artist);
        }
        self.lib.tracks[id].art = e.image.as_deref().and_then(|f| self.load_art(f));
    }

    fn load_art(&mut self, file: &str) -> Option<TextureHandle> {
        if let Some(t) = self.art_cache.get(file) {
            return Some(t.clone());
        }
        let img = scan::load_png(&state::covers_dir()?.join(file))?;
        let tex = self.ctx.load_texture(format!("art-{file}"), img, egui::TextureOptions::LINEAR);
        self.art_cache.insert(file.to_owned(), tex.clone());
        Some(tex)
    }

    pub fn toggle_like(&mut self, id: usize) {
        let key = self.lib.tracks[id].key();
        if self.liked.remove(&id) {
            self.liked_keys.remove(&key);
        } else {
            self.liked.insert(id);
            self.liked_keys.insert(key);
        }
        self.dirty = true;
    }

    /// Tracks for the list-type views, in display order.
    pub fn liked_ids(&self) -> Vec<usize> {
        let mut v: Vec<usize> = self.liked.iter().copied().collect();
        v.sort_unstable();
        v
    }

    pub fn current_duration(&self) -> f32 {
        self.player.current().map(|i| self.lib.tracks[i].secs as f32).unwrap_or(0.0)
    }

    pub fn toast(&mut self, text: impl Into<String>, error: bool) {
        let text = text.into();
        if error {
            log::warn!("Message: {text}");
        } else {
            log::info!("Message: {text}");
        }
        let now = self.ctx.input(|i| i.time);
        let secs = if error { 6.0 } else { 4.0 };
        self.toast = Some(Toast { text, error, until: now + secs });
    }

    pub fn open_artist(&mut self, name: &str) {
        self.artist = name.to_owned();
        self.view = View::Artist;
    }

    // ---- Appearance, background, animation ---------------------------------------

    /// Apply the theme colors, background strength and interface size.
    pub fn apply_appearance(&mut self) {
        let strength = if self.background.is_some() { self.appearance.background_strength } else { 0.0 };
        theme::set_backdrop(strength);
        theme::apply(&self.ctx, &self.appearance.colors());
        let scale = self.appearance.ui_scale.clamp(0.6, 2.0);
        if (self.ctx.zoom_factor() - scale).abs() > 0.001 {
            self.ctx.set_zoom_factor(scale);
        }
        self.dirty = true;
    }

    pub fn choose_background(&mut self) {
        if self.pic_dialog.is_none() {
            let rx = scan::pick_one(self.ctx.clone(), "Choose a background picture", &["png", "jpg", "jpeg", "webp", "gif"]);
            self.pic_dialog = Some((PicFor::Background, rx));
        }
    }

    pub fn choose_gif(&mut self) {
        if self.pic_dialog.is_none() {
            let rx = scan::pick_one(self.ctx.clone(), "Choose a GIF or picture", &["gif", "webp", "png", "jpg", "jpeg"]);
            self.pic_dialog = Some((PicFor::Gif, rx));
        }
    }

    fn pic_dir(what: PicFor) -> Option<PathBuf> {
        match what {
            PicFor::Background => state::backgrounds_dir(),
            PicFor::Gif => state::animations_dir(),
        }
    }

    /// Start decoding a kept picture file.
    fn load_picture(&mut self, what: PicFor, file: &str) {
        let Some(dir) = Self::pic_dir(what) else { return };
        let max_still = if what == PicFor::Background { BACKGROUND_PX } else { 900 };
        self.decoding.retain(|(w, _)| *w != what);
        self.decoding.push((what, anim::decode_async(dir.join(file), max_still, self.ctx.clone())));
    }

    /// A file was picked: keep a copy (so it still works if the original
    /// moves) and load it.
    fn picture_picked(&mut self, what: PicFor, path: PathBuf) {
        log::info!("Picture chosen for the {}: {}", if what == PicFor::Background { "background" } else { "Now playing display" }, path.display());
        let Some(dir) = Self::pic_dir(what) else { return };
        let prefix = if what == PicFor::Background { "background" } else { "animation" };
        let Some(name) = anim::keep_copy(&path, &dir, prefix) else {
            self.toast("Couldn't copy that file.", true);
            return;
        };
        let old = match what {
            PicFor::Background => self.appearance.background.replace(name.clone()),
            PicFor::Gif => {
                self.np.animation = Animation::Gif;
                self.np.gif.replace(name.clone())
            }
        };
        if let Some(old) = old.filter(|o| *o != name) {
            let _ = std::fs::remove_file(dir.join(old));
        }
        self.load_picture(what, &name);
        self.dirty = true;
    }

    fn picture_decoded(&mut self, what: PicFor, result: Result<Decoded, String>) {
        let decoded = match result {
            Ok(d) => d,
            Err(e) => {
                let which = if what == PicFor::Background { "background picture" } else { "animation" };
                self.toast(format!("Couldn't load the {which}: {e}"), true);
                return;
            }
        };
        match what {
            PicFor::Background => {
                let Some((img, _)) = decoded.into_iter().next() else { return };
                let [w, h] = img.resolution();
                let tex = self.ctx.load_texture("background", img, egui::TextureOptions::LINEAR);
                self.background = Some((tex, w as f32 / h.max(1) as f32));
                self.apply_appearance();
            }
            PicFor::Gif => {
                crate::ui::lock_np(&self.np_model).anim = anim::Animation::upload(&self.ctx, "np-anim", decoded);
            }
        }
    }

    pub fn remove_background(&mut self) {
        if let (Some(f), Some(dir)) = (self.appearance.background.take(), state::backgrounds_dir()) {
            let _ = std::fs::remove_file(dir.join(f));
        }
        self.background = None;
        self.apply_appearance();
    }

    fn poll_pictures(&mut self) {
        if let Some((what, rx)) = &self.pic_dialog {
            let what = *what;
            match rx.try_recv() {
                Ok(picked) => {
                    self.pic_dialog = None;
                    if let Some(p) = picked {
                        self.picture_picked(what, p);
                    }
                }
                Err(TryRecvError::Disconnected) => self.pic_dialog = None,
                Err(TryRecvError::Empty) => {}
            }
        }
        let mut done = Vec::new();
        self.decoding.retain(|(what, rx)| match rx.try_recv() {
            Ok(r) => {
                done.push((*what, r));
                false
            }
            Err(TryRecvError::Disconnected) => false,
            Err(TryRecvError::Empty) => true,
        });
        for (what, r) in done {
            self.picture_decoded(what, r);
        }
    }

    /// Settings changed: save them soon.
    pub fn mark_dirty(&mut self) {
        self.dirty = true;
    }

    pub fn toggle_now_playing(&mut self) {
        self.np.open = !self.np.open;
        self.dirty = true;
    }

    // ---- Sleep timer and resume ---------------------------------------------------

    pub fn set_sleep(&mut self, sleep: Option<Sleep>) {
        self.sleep = sleep;
        match sleep {
            None => self.toast("Sleep timer off", false),
            Some(Sleep::EndOfSong) => self.toast("Music will pause when this song ends", false),
            Some(Sleep::At(t)) => {
                let mins = (t.saturating_duration_since(Instant::now()).as_secs_f32() / 60.0).round();
                self.toast(format!("Music will pause in {mins} minutes"), false);
            }
        }
    }

    fn sleep_now(&mut self) {
        self.sleep = None;
        self.player.playing = false;
        self.toast("Sleep timer: music paused. Good night!", false);
    }

    fn check_sleep(&mut self) {
        if let Some(Sleep::At(t)) = self.sleep {
            if Instant::now() >= t {
                self.sleep_now();
            } else {
                self.ctx.request_repaint_after(Duration::from_secs(1));
            }
        }
    }

    /// Bring back the queue you had last time, paused where you left off.
    fn resume(&mut self) {
        let Some(r) = self.pending_resume.take() else { return };
        let ids: Vec<usize> = r
            .queue
            .iter()
            .filter_map(|k| self.lib.id_for_key(k))
            .filter(|&i| !self.lib.tracks[i].removed)
            .collect();
        if ids.len() != r.queue.len() || ids.is_empty() {
            return; // the library changed; don't guess
        }
        self.player.play_list(ids, r.pos);
        self.player.playing = false;
        self.player.elapsed = r.elapsed;
        self.resume_at = Some(r.elapsed);
    }

    // ---- Song actions (right-click menu) ----------------------------------------

    pub fn apply_action(&mut self, action: TrackAction) {
        if log::log_enabled!(log::Level::Info) {
            log::info!("Song menu: {}", self.describe_action(&action));
        }
        match action {
            TrackAction::PlayNext(ids) => {
                let n = ids.len();
                self.player.play_next(&ids);
                self.toast(format!("{} will play next", self.songs_label(&ids, n)), false);
            }
            TrackAction::AddToQueue(ids) => {
                let n = ids.len();
                self.player.add_to_queue(&ids);
                self.toast(format!("Added {} to the queue", self.songs_label(&ids, n)), false);
            }
            TrackAction::AddToPlaylist(p, ids) => self.add_to_playlist(p, &ids),
            TrackAction::NewPlaylistWith(ids) => {
                let name = self.next_playlist_name();
                self.modal = Some(Modal::NewPlaylist { name, add: ids });
            }
            TrackAction::RemoveFromPlaylist { playlist, ids } => {
                if let Some(pl) = self.playlists.get_mut(playlist) {
                    let keys: Vec<&String> = ids.iter().map(|&id| &self.lib.tracks[id].key).collect();
                    pl.keys.retain(|k| !keys.contains(&k));
                    pl.ids.retain(|i| !ids.contains(i));
                    self.dirty = true;
                    if ids.len() > 1 {
                        let name = pl.name.clone();
                        self.toast(format!("Removed {} songs from \u{201C}{name}\u{201D}", ids.len()), false);
                    }
                }
            }
            TrackAction::RemoveFromQueue(positions) => self.player.remove_positions(&positions),
            TrackAction::MoveInQueue { from, to } => self.player.move_item(from, to),
            TrackAction::MoveQueueRows { positions, gap } => self.player.move_block(&positions, gap),
            TrackAction::MovePlaylistRows { playlist, rows, gap } => self.move_in_playlist(playlist, &rows, gap),
            TrackAction::ToggleLike(id) => self.toggle_like(id),
            TrackAction::SetLiked(ids, like) => {
                for id in &ids {
                    if self.liked.contains(id) != like {
                        self.toggle_like(*id);
                    }
                }
                let what = self.songs_label(&ids, ids.len());
                self.toast(if like { format!("Added {what} to Liked Songs") } else { format!("Removed {what} from Liked Songs") }, false);
            }
            TrackAction::GoToArtist(name) => self.open_artist(&name),
            TrackAction::GoToAlbum(a) => self.view = View::Album(a),
            TrackAction::Edit(id) => {
                let t = &self.lib.tracks[id];
                self.modal = Some(Modal::EditTrack {
                    id,
                    title: t.title.clone(),
                    artist: t.artist.clone(),
                    image: ImagePick::Keep,
                    whole_album: false,
                });
            }
            TrackAction::RemoveFromLibrary(ids) => match ids.as_slice() {
                [id] => self.remove_from_library(*id),
                _ => {
                    for &id in &ids {
                        self.take_out_of_library(id);
                    }
                    self.toast(format!("Removed {} songs from your library. The files were not deleted.", ids.len()), false);
                }
            },
        }
    }

    /// Move playlist rows (indexes into its songs) together before row `gap`.
    /// Songs that are missing right now keep their place in the saved list.
    fn move_in_playlist(&mut self, p: usize, rows: &[usize], gap: usize) {
        let Some(pl) = self.playlists.get_mut(p) else { return };
        let moving: Vec<String> = {
            let mut rs: Vec<usize> = rows.iter().copied().filter(|&r| r < pl.ids.len()).collect();
            rs.sort_unstable();
            rs.dedup();
            rs.iter().map(|&r| self.lib.tracks[pl.ids[r]].key.clone()).collect()
        };
        if moving.is_empty() {
            return;
        }
        // The first song at or after the gap that isn't moving: insert before it.
        let anchor = (gap..pl.ids.len()).map(|r| &self.lib.tracks[pl.ids[r]].key).find(|k| !moving.contains(k)).cloned();
        pl.keys.retain(|k| !moving.contains(k));
        let at = anchor.and_then(|a| pl.keys.iter().position(|k| *k == a)).unwrap_or(pl.keys.len());
        for (k, key) in moving.into_iter().enumerate() {
            pl.keys.insert(at + k, key);
        }
        self.rebuild_playlists();
        self.dirty = true;
    }

    /// "“Song”" for one song, "3 songs" for more.
    fn songs_label(&self, ids: &[usize], n: usize) -> String {
        if n == 1 { format!("\u{201C}{}\u{201D}", self.lib.tracks[ids[0]].title) } else { format!("{n} songs") }
    }

    /// Take a song out of the library (and the queue, likes, playlists).
    /// The file itself is not touched; adding it again brings it back.
    pub fn remove_from_library(&mut self, id: usize) {
        let title = self.lib.tracks[id].title.clone();
        self.take_out_of_library(id);
        self.toast(
            format!("Removed \u{201C}{title}\u{201D} from your library. The file was not deleted."),
            false,
        );
    }

    fn take_out_of_library(&mut self, id: usize) {
        let key = self.lib.tracks[id].key.clone();
        self.lib.remove(id);
        self.player.remove_track(id);
        self.liked.remove(&id);
        self.recent.retain(|&r| r != id);
        for pl in &mut self.playlists {
            pl.ids.retain(|&i| i != id);
        }
        self.removed_keys.insert(key);
        self.dirty = true;
    }

    // ---- Playlists --------------------------------------------------------------

    pub fn next_playlist_name(&self) -> String {
        (1..)
            .map(|n| format!("My Playlist #{n}"))
            .find(|n| !self.playlists.iter().any(|p| &p.name == n))
            .unwrap_or_default()
    }

    pub fn new_playlist_dialog(&mut self) {
        let name = self.next_playlist_name();
        self.modal = Some(Modal::NewPlaylist { name, add: Vec::new() });
    }

    pub fn create_playlist(&mut self, name: String, add: Vec<usize>) {
        let name = if name.trim().is_empty() { self.next_playlist_name() } else { name.trim().to_owned() };
        log::info!("Playlist created: \u{201C}{name}\u{201D} with {} songs", add.len());
        self.playlists.push(UserPlaylist::new(name, Vec::new()));
        let i = self.playlists.len() - 1;
        if add.is_empty() {
            self.view = View::MyPlaylist(i);
            self.dirty = true;
        } else {
            self.add_to_playlist(i, &add);
        }
    }

    pub fn add_to_playlist(&mut self, p: usize, ids: &[usize]) {
        let Some(pl) = self.playlists.get_mut(p) else { return };
        let mut added = 0;
        for &id in ids {
            let key = &self.lib.tracks[id].key;
            if !pl.keys.contains(key) {
                pl.keys.push(key.clone());
                pl.ids.push(id);
                added += 1;
            }
        }
        let name = pl.name.clone();
        self.dirty = true;
        if added == 0 {
            self.toast(format!("Already in \u{201C}{name}\u{201D}"), false);
        } else {
            let what = if added == 1 { self.songs_label(ids, 1) } else { format!("{added} songs") };
            self.toast(format!("Added {what} to \u{201C}{name}\u{201D}"), false);
        }
    }

    pub fn rename_playlist(&mut self, index: usize, name: String) {
        if let Some(pl) = self.playlists.get_mut(index) {
            if !name.trim().is_empty() {
                log::info!("Playlist renamed: \u{201C}{}\u{201D} \u{2192} \u{201C}{}\u{201D}", pl.name, name.trim());
                pl.name = name.trim().to_owned();
                self.dirty = true;
            }
        }
    }

    pub fn delete_playlist(&mut self, index: usize) {
        if index >= self.playlists.len() {
            return;
        }
        let name = self.playlists.remove(index).name;
        self.view = match self.view {
            View::MyPlaylist(i) if i == index => View::Library,
            View::MyPlaylist(i) if i > index => View::MyPlaylist(i - 1),
            v => v,
        };
        self.dirty = true;
        self.toast(format!("Deleted the playlist \u{201C}{name}\u{201D}"), false);
    }

    // ---- Editing song details ---------------------------------------------------

    pub fn choose_image(&mut self) {
        if self.image_dialog.is_none() {
            self.image_dialog = Some(scan::pick_image(self.ctx.clone()));
        }
    }

    /// Picture picked in the dialog: shrink it and show it in the edit dialog.
    fn image_picked(&mut self, path: PathBuf) {
        let image = std::fs::read(&path).ok().and_then(|b| scan::decode_cover(&b));
        let Some(image) = image else {
            self.toast("That picture couldn't be opened (use a PNG or JPEG file).", true);
            return;
        };
        if let Some(Modal::EditTrack { image: pick, .. }) = &mut self.modal {
            let preview = self.ctx.load_texture("edit-preview", image.clone(), egui::TextureOptions::LINEAR);
            *pick = ImagePick::New { image, preview };
        }
    }

    /// Save the "Edit details" dialog. Only differences from the file's own
    /// tags are stored, so clearing a field goes back to the original.
    pub fn save_edit(&mut self, id: usize, title: String, artist: String, image: ImagePick, whole_album: bool) {
        let title = title.trim().to_owned();
        let artist = artist.trim().to_owned();
        log::info!(
            "Edit details of {}: title \u{201C}{title}\u{201D}, artist \u{201C}{artist}\u{201D}, picture {}{}",
            self.song_name(id),
            match image {
                ImagePick::Keep => "unchanged",
                ImagePick::Reset => "back to the album cover",
                ImagePick::New { .. } => "new",
            },
            if whole_album { " (whole album)" } else { "" }
        );

        // A new picture is stored once and shared by every song it is used for.
        let new_file = match &image {
            ImagePick::New { image, .. } => {
                let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
                let name = format!("{:08x}-{}", fnv1a(&self.lib.tracks[id].key), stamp.as_millis());
                match state::covers_dir().and_then(|d| scan::save_png(&d, &name, image)) {
                    Some(f) => Some(f),
                    None => {
                        self.toast("Couldn't save the picture.", true);
                        return;
                    }
                }
            }
            _ => None,
        };

        let targets: Vec<usize> = if whole_album && !matches!(image, ImagePick::Keep) {
            self.lib.albums[self.lib.tracks[id].album].tracks.clone()
        } else {
            vec![id]
        };
        let old_files: HashSet<String> = self.edits.values().filter_map(|e| e.image.clone()).collect();

        for &t in &targets {
            let key = self.lib.tracks[t].key.clone();
            let mut e = self.edits.get(&key).cloned().unwrap_or_default();
            if t == id {
                let tr = &self.lib.tracks[id];
                e.title = (!title.is_empty() && title != tr.orig_title).then(|| title.clone());
                e.artist = (!artist.is_empty() && artist != tr.orig_artist).then(|| artist.clone());
            }
            match &image {
                ImagePick::Keep => {}
                ImagePick::Reset => e.image = None,
                ImagePick::New { .. } => e.image = new_file.clone(),
            }
            self.apply_edit_to(t, &e);
            if e.is_empty() {
                self.edits.remove(&key);
            } else {
                self.edits.insert(key, e);
            }
        }

        // Delete pictures nothing uses any more.
        let in_use: HashSet<String> = self.edits.values().filter_map(|e| e.image.clone()).collect();
        if let Some(dir) = state::covers_dir() {
            for f in old_files.difference(&in_use) {
                let _ = std::fs::remove_file(dir.join(f));
                self.art_cache.remove(f);
            }
        }
        self.dirty = true;
        self.toast("Saved. Your music file was not changed.", false);
    }

    // ---- Adding music -------------------------------------------------------------

    /// True if the user has added any folders/files (so "back to demo" makes sense).
    pub fn has_sources(&self) -> bool {
        !self.sources.is_empty()
    }

    pub fn add_files_dialog(&mut self) {
        if self.dialog.is_none() {
            self.dialog = Some(scan::pick_files(self.ctx.clone()));
        }
    }

    pub fn add_folders_dialog(&mut self) {
        if self.dialog.is_none() {
            self.dialog = Some(scan::pick_folders(self.ctx.clone()));
        }
    }

    /// Remember these files/folders and scan them (dialog results, drag and drop).
    pub fn add_sources(&mut self, paths: Vec<PathBuf>) {
        for p in &paths {
            log::info!("Adding music: {}", p.display());
        }
        let mut fresh = Vec::new();
        for p in paths {
            if !self.sources.contains(&p) {
                self.sources.push(p.clone());
            }
            fresh.push(p);
        }
        if !fresh.is_empty() {
            self.dirty = true;
            self.enqueue_scan(fresh, false);
        }
    }

    fn enqueue_scan(&mut self, paths: Vec<PathBuf>, quiet: bool) {
        if paths.is_empty() {
            return;
        }
        self.scan_queue.push((paths, quiet));
        self.start_next_scan();
    }

    fn start_next_scan(&mut self) {
        if self.scan.is_some() || self.scan_queue.is_empty() {
            return;
        }
        let (paths, quiet) = self.scan_queue.remove(0);
        log::info!("Scan started: {} folders/files{}", paths.len(), if quiet { " (in the background)" } else { "" });
        for p in &paths {
            log::debug!("  scanning {}", p.display());
        }
        self.scan_started = Instant::now();
        self.scan = Some(ScanJob {
            rx: scan::spawn_cached(paths, self.ctx.clone(), scan::cache_dir()),
            total: 0,
            done: 0,
            added: 0,
            quiet,
        });
    }

    /// Drop all local music and go back to the demo library. Files on disk are untouched.
    pub fn forget_music(&mut self) {
        log::info!("Clearing the library (back to the demo)");
        self.scan = None; // the scanner thread notices and stops
        self.scan_queue.clear();
        self.sources.clear();
        self.removed_keys.clear();
        self.reset_playback();
        self.lib = Library::sample();
        self.apply_saved(0, false);
        self.rebuild_liked();
        self.rebuild_playlists();
        self.queue_demo();
        self.view = View::Home;
        self.library_tab = 0;
        self.dirty = true;
        self.toast("Library cleared. Your music files were not touched.", false);
    }

    fn reset_playback(&mut self) {
        self.audio.stop();
        self.player.clear();
        self.loaded_id = self.player.load_id;
        self.real = false;
        self.fail_streak = 0;
        self.recent.clear();
    }

    fn merge_batch(&mut self, tracks: Vec<ScannedTrack>) {
        if tracks.is_empty() {
            return;
        }
        let quiet = self.scan.as_ref().is_none_or(|j| j.quiet);
        if self.lib.is_demo {
            // First real music: the demo makes way for it.
            self.reset_playback();
            self.lib = Library::empty_local();
            self.liked.clear();
            self.view = View::Home;
            self.library_tab = 0;
        }

        // Songs removed earlier and now added again by the user come back.
        let mut restored = 0;
        if !quiet {
            for t in &tracks {
                let key = t.path.to_string_lossy();
                if let Some(id) = self.lib.id_for_key(&key).filter(|&id| self.lib.tracks[id].removed) {
                    self.lib.restore(id);
                    self.removed_keys.remove(key.as_ref());
                    restored += 1;
                }
            }
        }

        let first_new = self.lib.tracks.len();
        let stats = self.lib.merge(&self.ctx, tracks);
        restored += self.apply_saved(first_new, !quiet);
        self.rebuild_liked();
        self.rebuild_playlists();
        if let Some(job) = &mut self.scan {
            job.added += stats.added + restored;
        }
    }

    /// Collect results from the file dialogs and the scanner. Cheap; runs every frame.
    fn poll_background(&mut self) {
        self.poll_pictures();
        self.poll_downloads();
        if let Some(rx) = &self.dialog {
            match rx.try_recv() {
                Ok(paths) => {
                    self.dialog = None;
                    self.add_sources(paths);
                }
                Err(TryRecvError::Disconnected) => self.dialog = None,
                Err(TryRecvError::Empty) => {}
            }
        }
        if let Some(rx) = &self.image_dialog {
            match rx.try_recv() {
                Ok(picked) => {
                    self.image_dialog = None;
                    if let Some(p) = picked {
                        self.image_picked(p);
                    }
                }
                Err(TryRecvError::Disconnected) => self.image_dialog = None,
                Err(TryRecvError::Empty) => {}
            }
        }

        let mut finished = None;
        let mut batches: Vec<Vec<ScannedTrack>> = Vec::new();
        if let Some(job) = &mut self.scan {
            loop {
                match job.rx.try_recv() {
                    Ok(ScanMsg::Total(n)) => job.total = n,
                    Ok(ScanMsg::Batch(tracks, done)) => {
                        job.done = done;
                        batches.push(tracks);
                    }
                    Ok(ScanMsg::Done) | Err(TryRecvError::Disconnected) => {
                        finished = Some((job.total, job.quiet));
                        break;
                    }
                    Err(TryRecvError::Empty) => break,
                }
            }
        }
        for b in batches {
            self.merge_batch(b);
        }
        if let Some((total, quiet)) = finished {
            // `merge_batch` counted into the job, so read the final count from it.
            let added = self.scan.as_ref().map_or(0, |j| j.added);
            log::info!(
                "Scan finished in {:.1} s: {total} audio files, {added} new songs; library has {} songs",
                self.scan_started.elapsed().as_secs_f32(),
                self.lib.tracks.len()
            );
            self.scan = None;
            if !quiet {
                if added > 0 {
                    let word = if added == 1 { "song" } else { "songs" };
                    self.toast(format!("Added {added} {word} to your library"), false);
                } else if total == 0 {
                    self.toast("No playable audio found (mp3, flac, ogg, wav, m4a, aiff).", true);
                } else {
                    self.toast("Those songs are already in your library.", false);
                }
            } else if self.lib.tracks.is_empty() {
                self.toast("Couldn't find your music. Is the folder still available?", true);
            } else {
                self.resume();
            }
            self.start_next_scan();
        }
    }

    // ---- Audio ------------------------------------------------------------------

    fn note_recent(&mut self, id: usize) {
        self.recent.retain(|&r| r != id);
        self.recent.insert(0, id);
        self.recent.truncate(RECENT_MAX);
    }

    /// The engine must switch to (or restart) `player.current()`.
    fn load_current(&mut self, start: f32) {
        self.audio.stop();
        self.real = false;
        let Some(id) = self.player.current() else { return };
        self.note_recent(id);
        let Some(path) = self.lib.tracks[id].path.clone() else {
            return; // demo song: simulated clock
        };

        log::debug!("Loading {} at {start:.1} s", path.display());
        match self.audio.load(&path, start, self.player.playing) {
            Ok(duration) => {
                self.real = true;
                self.fail_streak = 0;
                if let Some(d) = duration.map(|d| d.round() as u32).filter(|&d| d > 0) {
                    self.lib.tracks[id].secs = d;
                }
            }
            Err(e) => {
                let title = self.lib.tracks[id].title.clone();
                log::warn!("Can't play {}: {e}", path.display());
                self.toast(format!("Can't play \u{201C}{title}\u{201D}: {e}"), true);
                self.fail_streak += 1;
                if self.player.playing {
                    if self.fail_streak < self.player.queue.len() {
                        self.player.next();
                    } else {
                        self.player.playing = false;
                        self.fail_streak = 0;
                    }
                }
            }
        }
    }

    /// Keep the audio engine and `Player` state in step. Runs every frame.
    fn sync_audio(&mut self, dt: f32) {
        self.audio.set_volume(self.player.effective_volume());

        if self.loaded_id != self.player.load_id {
            self.loaded_id = self.player.load_id;
            let start = self.resume_at.take().unwrap_or(0.0);
            self.load_current(start);
            if self.real && start > 0.0 {
                self.player.elapsed = start;
            }
        }

        if !self.real {
            // Demo song (or nothing loaded): simulated clock.
            self.player.pending_seek = None;
            let dur = self.current_duration();
            if self.sleep == Some(Sleep::EndOfSong) && self.player.playing && self.player.elapsed + dt >= dur {
                self.player.elapsed = 0.0;
                self.sleep_now();
                return;
            }
            self.player.tick(dt, dur);
            return;
        }

        if self.player.playing == self.audio.is_paused() {
            if self.player.playing {
                self.audio.play();
            } else {
                self.audio.pause();
            }
        }

        if let Some(to) = self.player.pending_seek.take() {
            if let Err(e) = self.audio.seek(to) {
                self.toast(format!("Couldn't seek: {e}"), true);
            }
        } else {
            let dur = self.current_duration();
            let pos = self.audio.position();
            self.player.elapsed = if dur > 0.0 { pos.min(dur) } else { pos };
        }

        if self.player.playing && self.audio.finished() {
            if self.sleep == Some(Sleep::EndOfSong) {
                // Stop at the end, ready to play the song again.
                self.player.seek(0.0);
                self.sleep_now();
            } else {
                self.player.on_ended();
            }
        }
    }

    /// Switch sound to `device` (`None` = system default) and carry on
    /// playing from the same spot.
    pub fn set_output_device(&mut self, device: Option<String>) {
        self.output_device = device;
        self.dirty = true;
        self.reopen_audio();
        match (self.audio.init_error(), self.audio.device_name()) {
            (Some(e), _) => {
                let e = e.to_owned();
                self.toast(e, true);
            }
            (None, Some(name)) => {
                let name = name.to_owned();
                self.toast(format!("Playing on {name}"), false);
            }
            _ => {}
        }
    }

    fn reopen_audio(&mut self) {
        let at = self.player.elapsed;
        self.audio.stop();
        self.audio = Audio::open(self.output_device.as_deref());
        log::info!(
            "Sound output: {} (asked for {})",
            self.audio.device_name().unwrap_or("none"),
            self.output_device.as_deref().unwrap_or("the system default")
        );
        self.audio.set_volume(self.player.effective_volume());
        if self.real {
            self.load_current(at);
        }
    }

    /// Following the system default: when it changes (headphones plugged
    /// in, say), move to it. Checked every few seconds.
    fn follow_default_device(&mut self) {
        if self.device_check.elapsed() < Duration::from_secs(3) {
            return;
        }
        self.device_check = Instant::now();
        let now = audio::default_device_name();
        if now != self.default_device {
            log::info!("System default output changed: {:?} \u{2192} {:?}", self.default_device, now);
            self.default_device = now.clone();
            if self.output_device.is_none() && now.is_some() {
                self.reopen_audio();
            }
        }
    }

    // ---- How often to redraw ----------------------------------------------------------

    /// Redraw only as often as something on screen changes. Drawing at the
    /// screen's refresh rate (144 times a second here) while a song plays
    /// kept the graphics card busy for a progress bar.
    fn schedule_repaint(&self, ctx: &Context) {
        let minimized = ctx.input(|i| i.viewport().minimized.unwrap_or(false));
        let mut next = REPAINT_IDLE;
        let mut want = |d: Duration| next = next.min(d);
        if self.player.playing {
            want(if minimized { REPAINT_HIDDEN } else { REPAINT_PLAYING });
            // Near the end of a song, look often so the next one starts at once.
            let dur = self.current_duration();
            let left = dur - self.player.elapsed;
            if dur > 0.0 && (-2.0..1.5).contains(&left) {
                want(REPAINT_SONG_END);
            }
        }
        if self.scan.is_some() {
            want(REPAINT_PROGRESS);
        }
        // Karaoke on the Lyrics page.
        let synced = matches!(&self.lyrics, LyricsStatus::Found(l) if l.synced);
        if self.view == View::Lyrics && self.player.playing && synced && !minimized {
            want(Duration::from_millis(33));
        }
        if self.lyrics_rx.is_some() {
            want(REPAINT_PROGRESS);
        }
        // The in-app Now playing display (the pop-out redraws by itself).
        if !minimized && self.np_in_app_animating() {
            want(self.np_frame());
        }
        if next.is_zero() {
            ctx.request_repaint();
        } else {
            ctx.request_repaint_after(next);
        }
    }

    // ---- Sound outputs and lyrics ----------------------------------------------------

    /// List the sound outputs again (they come and go).
    pub fn refresh_devices(&mut self) {
        self.devices = audio::output_devices();
    }

    /// Lyrics are wanted while the Lyrics page or the karaoke display shows.
    fn wants_lyrics(&self) -> bool {
        self.view == View::Lyrics || (self.np.open && self.lyrics_settings.karaoke)
    }

    /// Look the playing song's lyrics up when they're wanted, and take in
    /// what the lookup found. Runs every frame.
    fn update_lyrics(&mut self) {
        if let Some(rx) = &self.lyrics_rx {
            match rx.try_recv() {
                Ok((key, result)) => {
                    self.lyrics_rx = None;
                    if self.lyrics_for.as_deref() == Some(key.as_str()) {
                        self.lyrics = match result {
                            Ok(Some(l)) => LyricsStatus::Found(std::sync::Arc::new(l)),
                            Ok(None) => LyricsStatus::None,
                            Err(e) => LyricsStatus::Failed(e),
                        };
                        self.lyrics_line = None;
                    }
                }
                Err(TryRecvError::Disconnected) => self.lyrics_rx = None,
                Err(TryRecvError::Empty) => {}
            }
        }
        let Some(id) = self.player.current() else {
            self.lyrics = LyricsStatus::Idle;
            self.lyrics_for = None;
            return;
        };
        let key = self.lib.tracks[id].key.clone();
        if self.lyrics_for.as_deref() == Some(key.as_str()) || !self.wants_lyrics() || self.lyrics_rx.is_some() {
            return;
        }
        self.lyrics_for = Some(key.clone());
        self.lyrics = LyricsStatus::Loading;
        let t = &self.lib.tracks[id];
        let query = lyrics::Query {
            path: t.path.clone(),
            title: t.title.clone(),
            artist: t.artist.clone(),
            secs: t.secs,
        };
        let online = self.lyrics_settings.online && !self.lib.is_demo;
        let (tx, rx) = std::sync::mpsc::channel();
        let ctx = self.ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send((key, lyrics::find(&query, online)));
            ctx.request_repaint();
        });
        self.lyrics_rx = Some(rx);
    }

    /// "Search again": forget what was found (and cached) for this song.
    pub fn reload_lyrics(&mut self) {
        if let Some(id) = self.player.current() {
            let t = &self.lib.tracks[id];
            lyrics::forget(&lyrics::Query {
                path: None,
                title: t.title.clone(),
                artist: t.artist.clone(),
                secs: t.secs,
            });
        }
        self.lyrics_for = None;
        self.lyrics = LyricsStatus::Loading;
    }

    // ---- Media keys and keyboard ---------------------------------------------------

    fn start_media(&mut self, frame: &eframe::Frame) {
        if self.media_tried {
            return;
        }
        self.media_tried = true;
        #[cfg(windows)]
        let hwnd = {
            use raw_window_handle::{HasWindowHandle, RawWindowHandle};
            match frame.window_handle().map(|h| h.as_raw()) {
                Ok(RawWindowHandle::Win32(h)) => Some(h.hwnd.get() as *mut std::ffi::c_void),
                _ => return,
            }
        };
        #[cfg(windows)]
        if let Some(h) = hwnd {
            self.main_window = h as isize;
        }
        #[cfg(not(windows))]
        let hwnd = {
            let _ = frame;
            None
        };
        self.media = Media::new(hwnd, self.ctx.clone());
        log::info!("Media keys and system overlay: {}", if self.media.is_some() { "ready" } else { "not available" });
    }

    fn media_cmd(&mut self, cmd: MediaCmd) {
        log::info!("Media key: {cmd:?}");
        match cmd {
            MediaCmd::Toggle => self.player.toggle(),
            MediaCmd::Play => {
                if self.player.current().is_some() {
                    self.player.playing = true;
                }
            }
            MediaCmd::Pause | MediaCmd::Stop => self.player.playing = false,
            MediaCmd::Next => self.player.next(),
            MediaCmd::Prev => self.player.prev(),
            MediaCmd::SeekBy(s) => self.seek_by(s),
            MediaCmd::SetPos(s) => self.player.seek(s.min(self.current_duration())),
        }
    }

    fn seek_by(&mut self, secs: f32) {
        let dur = self.current_duration();
        let to = (self.player.elapsed + secs).clamp(0.0, (dur - 0.5).max(0.0));
        self.player.seek(to);
    }

    fn sync_media(&mut self) {
        let cmds = self.media.as_ref().map(Media::poll).unwrap_or_default();
        for c in cmds {
            self.media_cmd(c);
        }
        let now = self.player.current().map(|id| {
            let t = &self.lib.tracks[id];
            let album = &self.lib.albums[t.album];
            let edit_pic = self.edits.get(&t.key).and_then(|e| e.image.clone());
            let cover = match edit_pic {
                Some(f) => state::covers_dir().map(|d| d.join(f)),
                None if !album.key.is_empty() && album.art.is_some() => {
                    scan::cache_dir().map(|d| d.join("covers").join(format!("{:08x}.png", fnv1a(&album.key))))
                }
                None => None,
            };
            NowPlaying {
                title: t.title.clone(),
                artist: t.artist.clone(),
                album: album.title.clone(),
                secs: t.secs,
                cover: cover.filter(|p| p.is_file()),
            }
        });
        let (playing, elapsed) = (self.player.playing, self.player.elapsed);
        if let Some(m) = &mut self.media {
            m.update(now, playing, elapsed);
        }
    }

    /// Keyboard shortcuts (not while typing or while a dialog is open).
    pub fn shortcuts(&mut self, ctx: &Context) {
        if self.modal.is_some() || self.download_dialog.is_some() {
            return;
        }
        let cmd = Modifiers::COMMAND;
        let (next, prev, vol_up, vol_down, find) = ctx.input_mut(|i| {
            (
                i.consume_key(cmd, Key::ArrowRight),
                i.consume_key(cmd, Key::ArrowLeft),
                i.consume_key(cmd, Key::ArrowUp),
                i.consume_key(cmd, Key::ArrowDown),
                i.consume_key(cmd, Key::F),
            )
        });
        if find {
            self.view = View::Search;
            self.focus_search = true;
            return;
        }
        if ctx.egui_wants_keyboard_input() {
            return;
        }
        // A link pasted anywhere opens "Download from link" with it.
        let pasted = ctx.input(|i| {
            i.events.iter().find_map(|e| match e {
                egui::Event::Paste(t) if t.trim().starts_with("http") && !t.trim().contains(char::is_whitespace) => {
                    Some(t.trim().to_owned())
                }
                _ => None,
            })
        });
        if let Some(url) = pasted {
            self.open_download_dialog(Some(url));
            return;
        }
        for (on, key) in [(next, Key::ArrowRight), (prev, Key::ArrowLeft), (vol_up, Key::ArrowUp), (vol_down, Key::ArrowDown)] {
            if on {
                self.apply_shortcut(cmd, key);
            }
        }
        let pressed: Vec<(Modifiers, Key)> = ctx.input_mut(|i| {
            SHORTCUTS.iter().copied().filter(|&(m, k)| m == Modifiers::NONE && i.consume_key(m, k)).collect()
        });
        for (m, k) in pressed {
            self.apply_shortcut(m, k);
        }
    }

    /// Do what a shortcut key does (from the main window or the pop-out).
    pub fn apply_shortcut(&mut self, mods: Modifiers, key: Key) {
        if self.modal.is_some() || self.download_dialog.is_some() {
            return;
        }
        let ctrl = mods.command;
        match (ctrl, key) {
            (true, Key::ArrowRight) => self.player.next(),
            (true, Key::ArrowLeft) => self.player.prev(),
            (true, Key::ArrowUp | Key::ArrowDown) => {
                let step = if key == Key::ArrowUp { 0.05 } else { -0.05 };
                self.player.volume = (self.player.volume + step).clamp(0.0, 1.0);
                self.player.muted = false;
            }
            (false, Key::Space) => self.player.toggle(),
            (false, Key::ArrowRight) => self.seek_by(5.0),
            (false, Key::ArrowLeft) => self.seek_by(-5.0),
            (false, Key::M) => self.player.muted = !self.player.muted,
            (false, Key::S) => self.player.shuffle = !self.player.shuffle,
            (false, Key::R) => self.player.cycle_repeat(),
            (false, Key::L) => {
                if let Some(id) = self.player.current() {
                    self.toggle_like(id);
                }
            }
            (false, Key::N) => self.toggle_now_playing(),
            (false, Key::Q) => self.view = if self.view == View::Queue { View::Home } else { View::Queue },
            (false, Key::Y) => self.view = if self.view == View::Lyrics { View::Home } else { View::Lyrics },
            _ => {}
        }
    }

    // ---- Saving -----------------------------------------------------------------

    fn snapshot(&self) -> Saved {
        let mut liked: Vec<String> = self.liked_keys.iter().cloned().collect();
        liked.sort();
        let mut removed: Vec<String> = self.removed_keys.iter().cloned().collect();
        removed.sort();
        Saved {
            sources: self.sources.iter().filter_map(|p| p.to_str().map(str::to_owned)).collect(),
            liked,
            volume: Some(self.player.volume),
            playlists: self
                .playlists
                .iter()
                .map(|p| SavedPlaylist { name: p.name.clone(), tracks: p.keys.clone() })
                .collect(),
            edits: self.edits.clone(),
            removed,
            output_device: self.output_device.clone(),
            appearance: self.appearance.clone(),
            now_playing: self.np.clone(),
            startup: self.startup.clone(),
            resume: self.player.current().map(|_| Resume {
                queue: self.player.queue.iter().map(|&i| self.lib.tracks[i].key.clone()).collect(),
                pos: self.player.pos,
                elapsed: self.player.elapsed,
            }),
            downloads: self.dl.clone(),
            downloaded: self.downloaded.clone(),
            lyrics: self.lyrics_settings.clone(),
        }
    }

    fn save_state(&mut self) {
        if let Some(path) = &self.state_path {
            match state::save(path, &self.snapshot()) {
                Ok(()) => log::debug!("Settings saved"),
                Err(e) => log::warn!("Couldn't save settings to {}: {e}", path.display()),
            }
        }
        self.dirty = false;
        self.last_save = Instant::now();
        self.saved_volume = self.player.volume;
    }

    fn autosave(&mut self) {
        if (self.player.volume - self.saved_volume).abs() > 0.001 {
            self.dirty = true;
        }
        if self.dirty && self.last_save.elapsed() > Duration::from_secs(2) {
            self.save_state();
        }
    }
}

impl eframe::App for FinaleApp {
    /// Windows start fully clear: the main window paints its own opaque
    /// background, and the pop-out "Now playing" window may be see-through.
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.0; 4]
    }

    /// Runs before every `ui` pass: time, input and state only (no painting).
    fn logic(&mut self, ctx: &Context, frame: &mut eframe::Frame) {
        // Real time since the last frame: frames are no longer drawn at the
        // screen's refresh rate, so egui's frame-time guess would be wrong.
        let now = Instant::now();
        let dt = now.duration_since(self.last_frame).as_secs_f32().min(1.0);
        self.last_frame = now;

        self.start_media(frame);
        self.poll_background();

        // Music dropped onto the window.
        let dropped: Vec<PathBuf> =
            ctx.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).collect());
        if !dropped.is_empty() {
            self.add_sources(dropped);
        }

        self.shortcuts(ctx);
        self.check_sleep();
        // Ctrl +/- zoom is remembered too.
        let zoom = ctx.zoom_factor();
        if (zoom - self.appearance.ui_scale).abs() > 0.001 {
            self.appearance.ui_scale = zoom;
            self.dirty = true;
        }
        self.update_lyrics();
        self.sync_now_playing(ctx);
        self.sync_media();
        self.follow_default_device();
        self.sync_audio(dt);
        self.schedule_repaint(ctx);

        self.autosave();
        self.log_changes(ctx);
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.paint_background(ui);
        self.sidebar(ui);
        self.player_bar(ui);
        self.main_panel(ui);
        self.overlays(ui);
        self.now_playing_display(ui);
        self.dialogs(ui);
        self.download_window(ui);
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        log::info!("Closing Finale");
        self.stop_downloads();
        self.audio.stop();
        self.save_state();
    }
}
