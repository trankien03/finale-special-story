//! Finding music on disk: the "add files / add folder" dialogs and the
//! background scanner that reads tags, duration and cover art.
//!
//! Everything here runs off the UI thread and talks to the app over channels,
//! so a big folder never freezes the window.
//!
//! Tags are cached (`library.json` plus shrunk cover pictures in a cache
//! folder), so files that haven't changed since the last run are not read
//! again and a big library loads in moments.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

use lofty::picture::PictureType;
use lofty::prelude::*;
use serde::{Deserialize, Serialize};

use crate::data::{ScannedTrack, fnv1a};

/// File types the decoder can play.
pub const AUDIO_EXTS: &[&str] = &["mp3", "flac", "ogg", "oga", "wav", "m4a", "aif", "aiff"];

/// Cover art is shrunk to this many pixels square. Every album keeps one of
/// these on the GPU (256 px is ~256 KB), so a big library stays light.
const COVER_PX: u32 = 256;

pub fn is_audio(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| AUDIO_EXTS.iter().any(|x| x.eq_ignore_ascii_case(e)))
}

pub enum ScanMsg {
    /// How many audio files were found (sent first).
    Total(usize),
    /// Some more tracks, and how many files have been read so far.
    Batch(Vec<ScannedTrack>, usize),
    Done,
}

/// All audio files under `sources` (files are taken as they are, folders are
/// searched recursively), in a stable order and without duplicates.
pub fn collect_files(sources: &[PathBuf]) -> Vec<PathBuf> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for src in sources {
        if src.is_file() {
            if is_audio(src) && seen.insert(src.clone()) {
                out.push(src.clone());
            }
            continue;
        }
        for entry in walkdir::WalkDir::new(src).sort_by_file_name().into_iter().flatten() {
            let p = entry.path();
            if entry.file_type().is_file() && is_audio(p) && seen.insert(p.to_owned()) {
                out.push(p.to_owned());
            }
        }
    }
    out
}

/// "01 - Song Name.mp3" becomes "Song Name".
pub fn title_from_filename(path: &Path) -> String {
    let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let rest = stem.trim_start_matches(|c: char| c.is_ascii_digit());
    let cleaned = if rest.len() != stem.len() {
        rest.trim_start_matches([' ', '-', '_', '.', ')', '–']).trim()
    } else {
        stem.trim()
    };
    let cleaned = cleaned.replace('_', " ");
    if cleaned.is_empty() { stem } else { cleaned }
}

/// Folder name to group an album by. "Disc 2" style subfolders belong to the
/// album folder above them.
fn album_folder(path: &Path) -> PathBuf {
    let mut dir = path.parent().unwrap_or(Path::new("")).to_owned();
    let name = dir.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
    let digits = name.trim_start_matches(|c: char| c.is_ascii_alphabetic() || c == ' ');
    let prefix = &name[..name.len() - digits.len()];
    let is_disc = ["cd", "disc", "disk"].contains(&prefix.trim())
        && !digits.is_empty()
        && digits.trim().chars().all(|c| c.is_ascii_digit());
    if is_disc {
        if let Some(up) = dir.parent() {
            dir = up.to_owned();
        }
    }
    dir
}

fn non_empty(s: Option<impl AsRef<str>>) -> Option<String> {
    s.map(|s| s.as_ref().trim().to_owned()).filter(|s| !s.is_empty())
}

pub fn decode_cover(bytes: &[u8]) -> Option<egui::ColorImage> {
    let img = image::load_from_memory(bytes).ok()?;
    let img = img.resize_to_fill(COVER_PX, COVER_PX, image::imageops::FilterType::Triangle).to_rgba8();
    let size = [img.width() as usize, img.height() as usize];
    Some(egui::ColorImage::from_rgba_unmultiplied(size, img.as_raw()))
}

/// Read one file. Never fails: if the tags can't be read the track is still
/// listed, named after its file, so it can still be played.
///
/// `covered` holds the albums that already have cover art, so each album's
/// picture is decoded only once.
pub fn read_track(path: &Path, covered: &mut HashSet<String>) -> ScannedTrack {
    let tagged = lofty::read_from_path(path).ok();
    let tag = tagged.as_ref().and_then(|t| t.primary_tag().or_else(|| t.first_tag()));

    let title = non_empty(tag.and_then(|t| t.title())).unwrap_or_else(|| title_from_filename(path));
    let artist = non_empty(tag.and_then(|t| t.artist())).unwrap_or_else(|| "Unknown Artist".to_owned());
    let folder = album_folder(path);
    let album_tag = non_empty(tag.and_then(|t| t.album()));
    let has_picture = tagged.iter().flat_map(|t| t.tags()).any(|t| !t.pictures().is_empty());
    let album = album_tag.clone().unwrap_or_else(|| {
        folder
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| "Unknown Album".to_owned())
    });
    let album_artist = non_empty(tag.and_then(|t| t.get_string(ItemKey::AlbumArtist)));
    let year = tag.and_then(|t| t.date()).map(|d| d.year).unwrap_or(0);
    let number = tag.and_then(|t| t.track()).unwrap_or(0);
    let disc = tag.and_then(|t| t.disk()).unwrap_or(1);
    let secs = tagged.as_ref().map(|t| t.properties().duration().as_secs_f64().round() as u32).unwrap_or(0);

    // No album, but a picture of its own (a downloaded song, a single): its
    // own entry named after the song, so it keeps its picture. Untagged
    // files without one stay grouped by folder.
    let (album, album_key) = if album_tag.is_none() && has_picture {
        (title.clone(), format!("single|{}", path.to_string_lossy().to_lowercase()))
    } else {
        let key = format!("{}|{}", album.to_lowercase(), folder.to_string_lossy().to_lowercase());
        (album, key)
    };

    let mut cover = None;
    if !covered.contains(&album_key) {
        let pictures = tagged.iter().flat_map(|t| t.tags()).flat_map(|t| t.pictures());
        let mut best: Option<&lofty::picture::Picture> = None;
        for p in pictures {
            if p.pic_type() == PictureType::CoverFront {
                best = Some(p);
                break;
            }
            best.get_or_insert(p);
        }
        cover = best.and_then(|p| decode_cover(p.data()));
        if cover.is_some() {
            covered.insert(album_key.clone());
        }
    }

    ScannedTrack {
        path: path.to_owned(),
        title,
        artist,
        album,
        album_artist,
        album_key,
        year,
        disc,
        number,
        secs,
        cover,
    }
}

// ---- Tag cache -------------------------------------------------------------------

/// Bump when what `read_track` finds changes, so old entries are re-read.
/// 2: songs without an album but with a picture are singles.
const CACHE_VERSION: u32 = 2;

#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
struct Cache {
    version: u32,
    /// By file path.
    tracks: HashMap<String, Cached>,
    /// Album key to cover picture file name (in `covers/`).
    covers: HashMap<String, String>,
}

/// Everything `read_track` found, except the picture. Valid while the
/// file's size and modified time stay the same.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
struct Cached {
    size: u64,
    mtime: u64,
    title: String,
    artist: String,
    album: String,
    album_artist: Option<String>,
    album_key: String,
    year: u16,
    disc: u32,
    number: u32,
    secs: u32,
}

fn stamp(path: &Path) -> Option<(u64, u64)> {
    let m = std::fs::metadata(path).ok()?;
    let mtime = m.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs();
    Some((m.len(), mtime))
}

fn load_cache(dir: &Path) -> Cache {
    std::fs::read_to_string(dir.join("library.json"))
        .ok()
        .and_then(|t| serde_json::from_str::<Cache>(&t).ok())
        .filter(|c| c.version == CACHE_VERSION)
        .unwrap_or_default()
}

fn save_cache(dir: &Path, cache: &Cache) {
    let _ = std::fs::create_dir_all(dir);
    let tmp = dir.join("library.json.tmp");
    if let Ok(json) = serde_json::to_string(cache) {
        if std::fs::write(&tmp, json).is_ok() {
            let _ = std::fs::rename(&tmp, dir.join("library.json"));
        }
    }
}

/// Save a decoded cover as PNG; returns the file name.
pub fn save_png(dir: &Path, name: &str, img: &egui::ColorImage) -> Option<String> {
    std::fs::create_dir_all(dir).ok()?;
    let [w, h] = img.resolution();
    let bytes: Vec<u8> = img.pixels().iter().flat_map(|c| c.to_srgba_unmultiplied()).collect();
    let rgba = image::RgbaImage::from_raw(w as u32, h as u32, bytes)?;
    let file = format!("{name}.png");
    rgba.save_with_format(dir.join(&file), image::ImageFormat::Png).ok()?;
    Some(file)
}

/// Load a picture file (from the cache or the covers folder).
pub fn load_png(path: &Path) -> Option<egui::ColorImage> {
    let img = image::open(path).ok()?.to_rgba8();
    let size = [img.width() as usize, img.height() as usize];
    Some(egui::ColorImage::from_rgba_unmultiplied(size, img.as_raw()))
}

fn from_cache(path: &Path, c: &Cached) -> ScannedTrack {
    ScannedTrack {
        path: path.to_owned(),
        title: c.title.clone(),
        artist: c.artist.clone(),
        album: c.album.clone(),
        album_artist: c.album_artist.clone(),
        album_key: c.album_key.clone(),
        year: c.year,
        disc: c.disc,
        number: c.number,
        secs: c.secs,
        cover: None,
    }
}

fn to_cache(t: &ScannedTrack, (size, mtime): (u64, u64)) -> Cached {
    Cached {
        size,
        mtime,
        title: t.title.clone(),
        artist: t.artist.clone(),
        album: t.album.clone(),
        album_artist: t.album_artist.clone(),
        album_key: t.album_key.clone(),
        year: t.year,
        disc: t.disc,
        number: t.number,
        secs: t.secs,
    }
}

/// Reads tracks, from the cache when the file hasn't changed.
struct Reader {
    dir: Option<PathBuf>,
    cache: Cache,
    covered: HashSet<String>,
    changed: bool,
    /// Files read for real (not from the cache). Used by tests.
    #[cfg_attr(not(test), allow(dead_code))]
    fresh: usize,
}

impl Reader {
    fn new(dir: Option<PathBuf>) -> Self {
        let cache = dir.as_deref().map(load_cache).unwrap_or_default();
        Self { dir, cache, covered: HashSet::new(), changed: false, fresh: 0 }
    }

    fn read(&mut self, path: &Path) -> ScannedTrack {
        let key = path.to_string_lossy().into_owned();
        let st = stamp(path);
        if let (Some((size, mtime)), Some(c)) = (st, self.cache.tracks.get(&key)) {
            if c.size == size && c.mtime == mtime {
                let mut t = from_cache(path, c);
                if !self.covered.contains(&t.album_key) {
                    let pic = self.cache.covers.get(&t.album_key).zip(self.dir.as_deref());
                    if let Some(img) = pic.and_then(|(f, d)| load_png(&d.join("covers").join(f))) {
                        t.cover = Some(img);
                        self.covered.insert(t.album_key.clone());
                    }
                }
                return t;
            }
        }
        self.fresh += 1;
        let t = read_track(path, &mut self.covered);
        if let Some(st) = st {
            self.cache.tracks.insert(key, to_cache(&t, st));
            self.changed = true;
        }
        if let (Some(img), Some(dir)) = (&t.cover, &self.dir) {
            let name = format!("{:08x}", fnv1a(&t.album_key));
            if let Some(file) = save_png(&dir.join("covers"), &name, img) {
                self.cache.covers.insert(t.album_key.clone(), file);
                self.changed = true;
            }
        }
        t
    }

    /// Forget files under `sources` that no longer exist, then save.
    fn finish(mut self, sources: &[PathBuf], found: &[PathBuf]) {
        let Some(dir) = self.dir.take() else { return };
        let found: HashSet<String> = found.iter().map(|p| p.to_string_lossy().into_owned()).collect();
        let before = self.cache.tracks.len();
        self.cache.tracks.retain(|k, _| {
            found.contains(k) || !sources.iter().any(|s| Path::new(k).starts_with(s))
        });
        if self.changed || self.cache.tracks.len() != before {
            self.cache.version = CACHE_VERSION;
            save_cache(&dir, &self.cache);
        }
    }
}

/// Where the tag cache lives.
pub fn cache_dir() -> Option<PathBuf> {
    match crate::state::home_override() {
        Some(home) => Some(home.join("cache")),
        None => dirs::cache_dir().map(|d| d.join("Finale")),
    }
}

/// Scan `sources` on a background thread (no tag cache).
#[cfg(test)]
pub fn spawn(sources: Vec<PathBuf>, ctx: egui::Context) -> Receiver<ScanMsg> {
    spawn_cached(sources, ctx, None)
}

/// Scan `sources` on a background thread, using the tag cache in `cache`.
/// The window is woken up whenever there is something new to show.
pub fn spawn_cached(sources: Vec<PathBuf>, ctx: egui::Context, cache: Option<PathBuf>) -> Receiver<ScanMsg> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let files = collect_files(&sources);
        if tx.send(ScanMsg::Total(files.len())).is_err() {
            return;
        }
        ctx.request_repaint();

        let mut reader = Reader::new(cache);
        let mut batch = Vec::new();
        let mut last_send = Instant::now();
        for (i, file) in files.iter().enumerate() {
            log::trace!("Reading {}", file.display());
            batch.push(reader.read(file));
            if batch.len() >= 25 || last_send.elapsed() > Duration::from_millis(300) {
                if tx.send(ScanMsg::Batch(std::mem::take(&mut batch), i + 1)).is_err() {
                    return; // The app dropped the receiver (e.g. library cleared).
                }
                ctx.request_repaint();
                last_send = Instant::now();
            }
        }
        if !batch.is_empty() && tx.send(ScanMsg::Batch(batch, files.len())).is_err() {
            return;
        }
        reader.finish(&sources, &files);
        let _ = tx.send(ScanMsg::Done);
        ctx.request_repaint();
    });
    rx
}

fn music_dir_dialog(title: &str) -> rfd::FileDialog {
    let mut dialog = rfd::FileDialog::new().set_title(title);
    if let Some(dir) = dirs::audio_dir().filter(|d| d.is_dir()) {
        dialog = dialog.set_directory(dir);
    }
    dialog
}

/// Show a "choose picture" dialog on its own thread.
pub fn pick_image(ctx: egui::Context) -> Receiver<Option<PathBuf>> {
    pick_one(ctx, "Choose a picture", &["png", "jpg", "jpeg"])
}

/// Show a "choose a file" dialog for one file with one of `exts`.
pub fn pick_one(ctx: egui::Context, title: &'static str, exts: &'static [&'static str]) -> Receiver<Option<PathBuf>> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut dialog = rfd::FileDialog::new().set_title(title);
        if let Some(dir) = dirs::picture_dir().filter(|d| d.is_dir()) {
            dialog = dialog.set_directory(dir);
        }
        let picked = dialog.add_filter("Pictures", exts).pick_file();
        let _ = tx.send(picked);
        ctx.request_repaint();
    });
    rx
}

/// Show the "add files" dialog on its own thread. The receiver yields the
/// chosen files (empty if the dialog was cancelled).
pub fn pick_files(ctx: egui::Context) -> Receiver<Vec<PathBuf>> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let picked = music_dir_dialog("Add music files")
            .add_filter("Audio files", AUDIO_EXTS)
            .pick_files()
            .unwrap_or_default();
        let _ = tx.send(picked);
        ctx.request_repaint();
    });
    rx
}

/// Show the "add folder" dialog (several folders can be picked at once).
pub fn pick_folders(ctx: egui::Context) -> Receiver<Vec<PathBuf>> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let picked = music_dir_dialog("Add music folders").pick_folders().unwrap_or_default();
        let _ = tx.send(picked);
        ctx.request_repaint();
    });
    rx
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use lofty::config::WriteOptions;
    use lofty::picture::{MimeType, Picture};
    use lofty::tag::{Tag, TagType};

    use super::*;
    use crate::testutil::write_wav;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("finale-scan-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn png(w: u32, h: u32) -> Vec<u8> {
        let img = image::RgbaImage::from_fn(w, h, |x, y| image::Rgba([(x * 4) as u8, (y * 4) as u8, 120, 255]));
        let mut out = Cursor::new(Vec::new());
        image::DynamicImage::ImageRgba8(img).write_to(&mut out, image::ImageFormat::Png).unwrap();
        out.into_inner()
    }

    fn tag_file(path: &Path, title: &str, artist: &str, album: &str, track: u32, art: Option<Vec<u8>>) {
        let mut tag = Tag::new(TagType::Id3v2);
        tag.set_title(title.to_owned());
        tag.set_artist(artist.to_owned());
        tag.set_album(album.to_owned());
        tag.set_track(track);
        tag.insert_text(ItemKey::AlbumArtist, "The Band".to_owned());
        if let Some(bytes) = art {
            tag.push_picture(Picture::unchecked(bytes).pic_type(PictureType::CoverFront).mime_type(MimeType::Png).build());
        }
        tag.save_to_path(path, WriteOptions::default()).unwrap();
    }

    #[test]
    fn extension_check_is_case_insensitive_and_strict() {
        assert!(is_audio(Path::new("a/b/Song.MP3")));
        assert!(is_audio(Path::new("x.flac")));
        assert!(!is_audio(Path::new("cover.jpg")));
        assert!(!is_audio(Path::new("notes.txt")));
        assert!(!is_audio(Path::new("noextension")));
    }

    #[test]
    fn filenames_become_readable_titles() {
        let t = |s: &str| title_from_filename(Path::new(s));
        assert_eq!(t("01 - Last Train Home.mp3"), "Last Train Home");
        assert_eq!(t("07. Curtain_Call.flac"), "Curtain Call");
        assert_eq!(t("Plain Name.wav"), "Plain Name");
        assert_eq!(t("1999.mp3"), "1999");
    }

    #[test]
    fn finds_audio_in_nested_folders_and_ignores_the_rest() {
        let root = temp_dir("collect");
        std::fs::create_dir_all(root.join("Album/Disc 1")).unwrap();
        write_wav(&root.join("Album/Disc 1/a.wav"), 0.2, 8000);
        write_wav(&root.join("Album/b.WAV"), 0.2, 8000);
        std::fs::write(root.join("Album/cover.jpg"), b"x").unwrap();
        std::fs::write(root.join("readme.txt"), b"x").unwrap();
        let single = root.join("Album/b.WAV");

        // The folder and one of its files given together: no duplicates.
        let files = collect_files(&[root.clone(), single.clone()]);
        assert_eq!(files.len(), 2);
        assert!(files.contains(&single));
        // A non-audio file given directly is ignored.
        assert!(collect_files(&[root.join("readme.txt")]).is_empty());
        // A missing path is ignored, not an error.
        assert!(collect_files(&[root.join("nope")]).is_empty());
    }

    #[test]
    fn reads_tags_duration_and_cover_art() {
        let dir = temp_dir("tags");
        let f = dir.join("whatever.wav");
        write_wav(&f, 2.0, 22_050);
        tag_file(&f, "Real Title", "Real Artist", "Real Album", 7, Some(png(64, 32)));

        let mut covered = HashSet::new();
        let t = read_track(&f, &mut covered);
        assert_eq!(t.title, "Real Title");
        assert_eq!(t.artist, "Real Artist");
        assert_eq!(t.album, "Real Album");
        assert_eq!(t.album_artist.as_deref(), Some("The Band"));
        assert_eq!(t.number, 7);
        assert_eq!(t.secs, 2);
        let cover = t.cover.expect("embedded cover should be decoded");
        // Wide pictures are cropped to a square.
        assert_eq!(cover.resolution(), [COVER_PX as usize, COVER_PX as usize]);
        assert!(covered.contains(&t.album_key));

        // A second track of the same album does not decode the picture again.
        let g = dir.join("second.wav");
        write_wav(&g, 1.0, 22_050);
        tag_file(&g, "Another", "Real Artist", "Real Album", 8, Some(png(64, 32)));
        let t2 = read_track(&g, &mut covered);
        assert_eq!(t2.album_key, t.album_key);
        assert!(t2.cover.is_none());
    }

    #[test]
    fn untagged_files_still_get_sensible_names() {
        let root = temp_dir("untagged");
        let album_dir = root.join("Some Album");
        std::fs::create_dir_all(&album_dir).unwrap();
        let f = album_dir.join("03 - Mystery Song.wav");
        write_wav(&f, 1.0, 8000);

        let t = read_track(&f, &mut HashSet::new());
        assert_eq!(t.title, "Mystery Song");
        assert_eq!(t.artist, "Unknown Artist");
        assert_eq!(t.album, "Some Album");
        assert_eq!(t.secs, 1);
        assert!(t.cover.is_none());
    }

    #[test]
    fn unreadable_tags_do_not_drop_the_file() {
        let dir = temp_dir("broken");
        let f = dir.join("04 - Broken.mp3");
        std::fs::write(&f, vec![0u8; 512]).unwrap();
        let t = read_track(&f, &mut HashSet::new());
        assert_eq!(t.title, "Broken");
        assert_eq!(t.secs, 0);
    }

    #[test]
    fn disc_subfolders_belong_to_the_album_folder() {
        let a = album_folder(Path::new("/music/Great Album/Disc 2/01.mp3"));
        let b = album_folder(Path::new("/music/Great Album/CD1/01.mp3"));
        let c = album_folder(Path::new("/music/Great Album/01.mp3"));
        assert_eq!(a, Path::new("/music/Great Album"));
        assert_eq!(b, Path::new("/music/Great Album"));
        assert_eq!(c, Path::new("/music/Great Album"));
        // "Discography" is a real folder name, not a disc.
        assert_eq!(album_folder(Path::new("/music/Discography/01.mp3")), Path::new("/music/Discography"));
    }

    #[test]
    fn unchanged_files_come_from_the_cache_with_their_cover() {
        let dir = temp_dir("cache");
        let music = dir.join("music");
        let cache = dir.join("cache");
        std::fs::create_dir_all(&music).unwrap();
        let f = music.join("a.wav");
        write_wav(&f, 1.0, 8000);
        tag_file(&f, "Cached Title", "Artist", "Album", 1, Some(png(32, 32)));
        let g = music.join("b.wav");
        write_wav(&g, 1.0, 8000);
        let files = vec![f.clone(), g.clone()];

        let mut r = Reader::new(Some(cache.clone()));
        let first: Vec<ScannedTrack> = files.iter().map(|p| r.read(p)).collect();
        assert_eq!(r.fresh, 2);
        r.finish(&[music.clone()], &files);

        let mut r = Reader::new(Some(cache.clone()));
        let again = r.read(&f);
        assert_eq!(r.fresh, 0, "unchanged file is not read again");
        assert_eq!(again.title, "Cached Title");
        assert_eq!(again.album_key, first[0].album_key);
        assert!(again.cover.is_some(), "cover comes back from the cache");

        // A changed file is read again.
        std::thread::sleep(Duration::from_millis(1100));
        write_wav(&g, 2.0, 8000);
        let b = r.read(&g);
        assert_eq!(r.fresh, 1);
        assert_eq!(b.secs, 2);

        // Deleted files are dropped from the cache.
        std::fs::remove_file(&g).unwrap();
        r.finish(&[music.clone()], &[f.clone()]);
        let c = load_cache(&cache);
        assert_eq!(c.tracks.len(), 1);
    }

    #[test]
    fn background_scan_reports_progress_and_finishes() {
        let root = temp_dir("spawn");
        for i in 0..60 {
            write_wav(&root.join(format!("{i:02} - Song {i}.wav")), 0.1, 8000);
        }
        let rx = spawn(vec![root], egui::Context::default());

        let mut total = None;
        let mut tracks = 0;
        let mut batches = 0;
        loop {
            match rx.recv_timeout(Duration::from_secs(20)).expect("scan stalled") {
                ScanMsg::Total(n) => total = Some(n),
                ScanMsg::Batch(b, done) => {
                    batches += 1;
                    tracks += b.len();
                    assert!(done >= tracks);
                }
                ScanMsg::Done => break,
            }
        }
        assert_eq!(total, Some(60));
        assert_eq!(tracks, 60);
        assert!(batches >= 2, "tracks should arrive in batches");
    }
}
