//! Media keys and the system "now playing" overlay (Windows media flyout,
//! MPRIS on Linux, Now Playing on macOS) via `souvlaki`.
//!
//! Key presses arrive on another thread; they are passed to the app over a
//! channel and the window is woken up to handle them.

use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver};
use std::time::Duration;

use souvlaki::{MediaControlEvent, MediaControls, MediaMetadata, MediaPlayback, MediaPosition, PlatformConfig, SeekDirection};

/// What a media key (or the overlay's buttons) asked for.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum MediaCmd {
    Toggle,
    Play,
    Pause,
    Next,
    Prev,
    Stop,
    /// Jump by this many seconds (negative = back).
    SeekBy(f32),
    /// Jump to this position in seconds.
    SetPos(f32),
}

/// What the overlay should show.
#[derive(Clone, PartialEq, Default)]
pub struct NowPlaying {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub secs: u32,
    pub cover: Option<PathBuf>,
}

pub struct Media {
    controls: MediaControls,
    rx: Receiver<MediaCmd>,
    shown: Option<NowPlaying>,
    shown_playing: Option<bool>,
}

impl Media {
    /// `hwnd` is the main window (required on Windows). Fails quietly: the
    /// app works without media keys.
    pub fn new(hwnd: Option<*mut std::ffi::c_void>, ctx: egui::Context) -> Option<Self> {
        let config = PlatformConfig { display_name: "Finale", dbus_name: "finale_special_story", hwnd };
        let mut controls = MediaControls::new(config).ok()?;
        let (tx, rx) = mpsc::channel();
        controls
            .attach(move |e: MediaControlEvent| {
                let cmd = match e {
                    MediaControlEvent::Toggle => Some(MediaCmd::Toggle),
                    MediaControlEvent::Play => Some(MediaCmd::Play),
                    MediaControlEvent::Pause => Some(MediaCmd::Pause),
                    MediaControlEvent::Next => Some(MediaCmd::Next),
                    MediaControlEvent::Previous => Some(MediaCmd::Prev),
                    MediaControlEvent::Stop => Some(MediaCmd::Stop),
                    MediaControlEvent::Seek(d) => Some(MediaCmd::SeekBy(signed(d, 10.0))),
                    MediaControlEvent::SeekBy(d, by) => Some(MediaCmd::SeekBy(signed(d, by.as_secs_f32()))),
                    MediaControlEvent::SetPosition(MediaPosition(p)) => Some(MediaCmd::SetPos(p.as_secs_f32())),
                    _ => None,
                };
                if let Some(c) = cmd {
                    let _ = tx.send(c);
                    ctx.request_repaint();
                }
            })
            .ok()?;
        Some(Self { controls, rx, shown: None, shown_playing: None })
    }

    pub fn poll(&self) -> Vec<MediaCmd> {
        self.rx.try_iter().collect()
    }

    /// Tell the system what's playing. Cheap when nothing changed.
    pub fn update(&mut self, now: Option<NowPlaying>, playing: bool, elapsed: f32) {
        if now != self.shown {
            match &now {
                Some(n) => {
                    let cover_url = n.cover.as_ref().map(|p| format!("file://{}", p.display()));
                    let _ = self.controls.set_metadata(MediaMetadata {
                        title: Some(&n.title),
                        artist: Some(&n.artist),
                        album: Some(&n.album),
                        cover_url: cover_url.as_deref(),
                        duration: (n.secs > 0).then(|| Duration::from_secs(n.secs as u64)),
                    });
                }
                None => {
                    let _ = self.controls.set_metadata(MediaMetadata::default());
                }
            }
            self.shown = now.clone();
            self.shown_playing = None;
        }
        let state = now.as_ref().map(|_| playing);
        if state != self.shown_playing {
            let progress = Some(MediaPosition(Duration::from_secs_f32(elapsed.max(0.0))));
            let playback = match state {
                None => MediaPlayback::Stopped,
                Some(true) => MediaPlayback::Playing { progress },
                Some(false) => MediaPlayback::Paused { progress },
            };
            let _ = self.controls.set_playback(playback);
            self.shown_playing = state;
        }
    }
}

fn signed(d: SeekDirection, secs: f32) -> f32 {
    match d {
        SeekDirection::Forward => secs,
        SeekDirection::Backward => -secs,
    }
}
