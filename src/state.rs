//! What the app remembers between runs: your music folders/files, liked
//! songs, playlists, song edits, removed songs, volume and output device. Stored as a small JSON file in the OS config folder
//! (on Windows: `%APPDATA%\Finale\state.json`).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::theme::ThemeColors;

#[derive(Serialize, Deserialize, Default, Debug, PartialEq)]
#[serde(default)]
pub struct Saved {
    /// Folders and files the user added.
    pub sources: Vec<String>,
    /// `Track::key()` of every liked song.
    pub liked: Vec<String>,
    pub volume: Option<f32>,
    /// Your own playlists, songs by `Track::key()`.
    pub playlists: Vec<SavedPlaylist>,
    /// Changes made with "Edit details", by `Track::key()`. The music files
    /// themselves are never written to.
    pub edits: BTreeMap<String, TrackEdit>,
    /// Songs removed from the library, by `Track::key()`.
    pub removed: Vec<String>,
    /// Output device name; `None` follows the system default.
    pub output_device: Option<String>,
    pub appearance: Appearance,
    pub now_playing: NowPlayingSettings,
    pub startup: Startup,
    /// Where you left off, for "resume last song".
    pub resume: Option<Resume>,
    pub downloads: DownloadSettings,
    /// Songs downloaded from links: source id ("Youtube:abc123") → file.
    /// Used to spot songs you already downloaded.
    pub downloaded: BTreeMap<String, String>,
    pub lyrics: LyricsSettings,
}

/// Lyrics choices.
#[derive(Serialize, Deserialize, Debug, PartialEq, Clone)]
#[serde(default)]
pub struct LyricsSettings {
    /// Look lyrics up on LRCLIB (lrclib.net) when a song has none of its own.
    pub online: bool,
    /// Show the line being sung on the Now playing display.
    pub karaoke: bool,
}

impl Default for LyricsSettings {
    fn default() -> Self {
        Self { online: true, karaoke: true }
    }
}

/// The file type downloads are saved as.
#[derive(Serialize, Deserialize, Debug, PartialEq, Clone, Copy, Default)]
pub enum AudioFormat {
    /// AAC in M4A: best quality, YouTube's audio kept as it is.
    #[default]
    M4a,
    /// MP3: plays everywhere.
    Mp3,
}

impl AudioFormat {
    pub fn ext(self) -> &'static str {
        match self {
            AudioFormat::M4a => "m4a",
            AudioFormat::Mp3 => "mp3",
        }
    }

    /// yt-dlp format choice: for M4A prefer a stream that already is AAC.
    pub fn source_formats(self) -> &'static str {
        match self {
            AudioFormat::M4a => "bestaudio[ext=m4a]/bestaudio/best",
            AudioFormat::Mp3 => "bestaudio/best",
        }
    }
}

/// "Download from link" choices, remembered between runs.
#[derive(Serialize, Deserialize, Debug, PartialEq, Clone)]
#[serde(default)]
pub struct DownloadSettings {
    /// Where songs are saved; `None` = Music\Finale.
    pub folder: Option<PathBuf>,
    pub format: AudioFormat,
    /// The playlist chosen last time (by name).
    pub playlist: Option<String>,
    /// Leave songs you already have unticked.
    pub skip_existing: bool,
    /// A folder with your own copies of yt-dlp / ffmpeg.
    pub tools_dir: Option<PathBuf>,
}

impl Default for DownloadSettings {
    fn default() -> Self {
        Self { folder: None, format: AudioFormat::M4a, playlist: None, skip_existing: true, tools_dir: None }
    }
}

impl DownloadSettings {
    /// The download folder in use.
    pub fn folder(&self) -> PathBuf {
        self.folder.clone().unwrap_or_else(default_download_dir)
    }
}

/// Music\Finale (or Finale next to the home folder if there is no Music folder).
pub fn default_download_dir() -> PathBuf {
    dirs::audio_dir()
        .or_else(|| dirs::home_dir().map(|h| h.join("Music")))
        .unwrap_or_else(|| PathBuf::from("."))
        .join("Finale")
}

/// Colors, background picture and interface size.
#[derive(Serialize, Deserialize, Debug, PartialEq, Clone)]
#[serde(default)]
pub struct Appearance {
    /// Index into `theme::PRESETS`; `None` = your own colors in `custom`.
    pub preset: Option<usize>,
    pub custom: ThemeColors,
    /// File name in the backgrounds folder.
    pub background: Option<String>,
    /// How strongly the picture shows through (0..0.9).
    pub background_strength: f32,
    /// Interface zoom (1.0 = 100%).
    pub ui_scale: f32,
}

impl Default for Appearance {
    fn default() -> Self {
        Self { preset: Some(0), custom: ThemeColors::default(), background: None, background_strength: 0.35, ui_scale: 1.0 }
    }
}

impl Appearance {
    /// The colors in use.
    pub fn colors(&self) -> ThemeColors {
        match self.preset {
            Some(i) => crate::theme::PRESETS.get(i).map(|p| p.1).unwrap_or_default(),
            None => self.custom,
        }
    }
}

#[derive(Serialize, Deserialize, Debug, PartialEq, Clone, Copy, Default)]
pub enum Animation {
    /// A record spinning with the album cover as its label.
    #[default]
    Vinyl,
    /// Dancing bars.
    Bars,
    /// The cover, gently pulsing.
    Cover,
    /// Your own GIF (or picture).
    Gif,
}

/// Little things drifting over the "Now playing" display.
#[derive(Serialize, Deserialize, Debug, PartialEq, Clone, Copy, Default)]
pub enum Effects {
    /// Cherry blossom petals falling.
    #[default]
    Sakura,
    /// Twinkling stars.
    Sparkles,
    /// Music notes floating up.
    Notes,
    Off,
}

/// The "Now playing" display.
#[derive(Serialize, Deserialize, Debug, PartialEq, Clone)]
#[serde(default)]
pub struct NowPlayingSettings {
    pub open: bool,
    /// In its own window outside the app.
    pub popout: bool,
    /// The pop-out window stays above other windows.
    pub on_top: bool,
    pub animation: Animation,
    /// File name in the animations folder.
    pub gif: Option<String>,
    /// Keep the animation moving while the music is paused.
    pub animate_when_paused: bool,
    pub show_info: bool,
    pub size: [f32; 2],
    /// How see-through the whole display is (0.2..1).
    pub opacity: f32,
    /// How solid its card is behind the animation (0 = only the animation
    /// and text float on their own).
    pub background: f32,
    pub effects: Effects,
    /// Where the pop-out window was last, on the desktop.
    pub window_pos: Option<[f32; 2]>,
    /// Animation frames per second; 0 = as fast as the screen refreshes.
    /// 30 looks smooth and uses far less of the graphics card.
    pub fps: u32,
}

impl Default for NowPlayingSettings {
    fn default() -> Self {
        Self {
            open: false,
            popout: false,
            on_top: true,
            animation: Animation::Vinyl,
            gif: None,
            animate_when_paused: false,
            show_info: true,
            size: [320.0, 430.0],
            opacity: 1.0,
            background: 0.85,
            effects: Effects::Sakura,
            window_pos: None,
            fps: 30,
        }
    }
}

#[derive(Serialize, Deserialize, Debug, PartialEq, Clone, Copy, Default)]
pub enum StartPage {
    #[default]
    Home,
    Library,
    Liked,
    Queue,
}

#[derive(Serialize, Deserialize, Debug, PartialEq, Clone, Default)]
#[serde(default)]
pub struct Startup {
    pub page: StartPage,
    /// Bring back the queue and song you were playing, paused at the same spot.
    pub resume: bool,
}

#[derive(Serialize, Deserialize, Debug, PartialEq, Clone, Default)]
#[serde(default)]
pub struct Resume {
    pub queue: Vec<String>,
    pub pos: usize,
    pub elapsed: f32,
}

#[derive(Serialize, Deserialize, Default, Debug, PartialEq, Clone)]
#[serde(default)]
pub struct SavedPlaylist {
    pub name: String,
    pub tracks: Vec<String>,
}

#[derive(Serialize, Deserialize, Default, Debug, PartialEq, Clone)]
#[serde(default)]
pub struct TrackEdit {
    pub title: Option<String>,
    pub artist: Option<String>,
    /// File name of a picture in the covers folder (see `covers_dir`).
    pub image: Option<String>,
}

impl TrackEdit {
    pub fn is_empty(&self) -> bool {
        self.title.is_none() && self.artist.is_none() && self.image.is_none()
    }
}

/// `FINALE_HOME`, if set: keep settings and the tag cache there instead of
/// the usual folders (handy for trying things without touching your setup).
pub fn home_override() -> Option<PathBuf> {
    std::env::var_os("FINALE_HOME").filter(|v| !v.is_empty()).map(PathBuf::from)
}

pub fn config_dir() -> Option<PathBuf> {
    home_override().or_else(|| dirs::config_dir().map(|d| d.join("Finale")))
}

pub fn default_path() -> Option<PathBuf> {
    config_dir().map(|d| d.join("state.json"))
}

/// Background pictures (shrunk copies).
pub fn backgrounds_dir() -> Option<PathBuf> {
    config_dir().map(|d| d.join("backgrounds"))
}

/// GIFs and pictures for the "Now playing" display (copies).
pub fn animations_dir() -> Option<PathBuf> {
    config_dir().map(|d| d.join("animations"))
}

/// Pictures chosen with "Edit details" are kept here (shrunk copies).
pub fn covers_dir() -> Option<PathBuf> {
    config_dir().map(|d| d.join("covers"))
}

/// `None` when there is no state file yet (first run) or it can't be read.
pub fn load(path: &Path) -> Option<Saved> {
    let text = std::fs::read_to_string(path).ok()?;
    serde_json::from_str(&text).ok()
}

/// Write via a temporary file so a crash mid-write can't corrupt the state.
pub fn save(path: &Path, saved: &Saved) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("json.tmp");
    let json = serde_json::to_string_pretty(saved).map_err(std::io::Error::other)?;
    std::fs::write(&tmp, json)?;
    std::fs::rename(&tmp, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("finale-state-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir.join("state.json")
    }

    #[test]
    fn round_trips() {
        let p = temp("rt");
        let s = Saved {
            sources: vec!["E:\\Music".into(), "/home/me/Music/song.mp3".into()],
            liked: vec!["E:\\Music\\a.mp3".into()],
            volume: Some(0.35),
            playlists: vec![SavedPlaylist { name: "Road trip".into(), tracks: vec!["E:\\Music\\a.mp3".into()] }],
            edits: [(
                "E:\\Music\\a.mp3".to_string(),
                TrackEdit { title: Some("Better name".into()), artist: None, image: Some("abc.png".into()) },
            )]
            .into(),
            removed: vec!["E:\\Music\\b.mp3".into()],
            output_device: Some("Speakers".into()),
            appearance: Appearance { preset: None, background: Some("bg.png".into()), ..Default::default() },
            now_playing: NowPlayingSettings {
                open: true,
                animation: Animation::Gif,
                gif: Some("a.gif".into()),
                opacity: 0.6,
                background: 0.0,
                effects: Effects::Notes,
                window_pos: Some([40.0, 60.0]),
                ..Default::default()
            },
            startup: Startup { page: StartPage::Library, resume: true },
            resume: Some(Resume { queue: vec!["E:\\Music\\a.mp3".into()], pos: 0, elapsed: 12.5 }),
            downloads: DownloadSettings {
                folder: Some("D:\\Songs".into()),
                format: AudioFormat::Mp3,
                playlist: Some("Anime".into()),
                skip_existing: false,
                tools_dir: None,
            },
            downloaded: [("Youtube:abc".to_owned(), "D:\\Songs\\A - B.mp3".to_owned())].into_iter().collect(),
            lyrics: LyricsSettings { online: false, karaoke: true },
        };
        save(&p, &s).unwrap();
        assert_eq!(load(&p), Some(s));
        // Saving again replaces the file cleanly.
        save(&p, &Saved::default()).unwrap();
        assert_eq!(load(&p), Some(Saved::default()));
    }

    #[test]
    fn missing_file_means_first_run() {
        assert_eq!(load(&temp("missing")), None);
    }

    #[test]
    fn corrupt_file_is_ignored_and_unknown_fields_are_tolerated() {
        let p = temp("bad");
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, "{ not json").unwrap();
        assert_eq!(load(&p), None);
        std::fs::write(&p, r#"{"sources":["a"],"future_setting":true}"#).unwrap();
        assert_eq!(load(&p).unwrap().sources, vec!["a".to_string()]);
    }
}
