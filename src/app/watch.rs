//! Debug builds: each frame, notice what changed and log it, whatever caused
//! it (a click, a shortcut, a media key, the song ending). Settings, volume
//! and the search box are logged once they settle, field by field.

use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::{FinaleApp, Modal, View};
use crate::player::Repeat;

/// How long a setting must stay put before it's logged (sliders move a lot).
const SETTLE: Duration = Duration::from_millis(400);

pub(super) struct Watch {
    first: bool,
    view: View,
    artist: String,
    track: Option<usize>,
    playing: bool,
    shuffle: bool,
    repeat: Repeat,
    queue_len: usize,
    elapsed: f32,
    at: Instant,
    modal: &'static str,
    download_window: bool,
    settings_logged: Value,
    settings_seen: Value,
    settings_changed: Instant,
    /// Frames drawn since `frames_since` (the redraw rate is logged).
    frames: u32,
    frames_since: Instant,
    /// What asked for those frames ("src/app.rs:1544" → how many times).
    causes: std::collections::HashMap<String, u32>,
}

impl Watch {
    pub(super) fn new() -> Self {
        Self {
            first: true,
            view: View::Home,
            artist: String::new(),
            track: None,
            playing: false,
            shuffle: false,
            repeat: Repeat::Off,
            queue_len: 0,
            elapsed: 0.0,
            at: Instant::now(),
            modal: "",
            download_window: false,
            settings_logged: Value::Null,
            settings_seen: Value::Null,
            settings_changed: Instant::now(),
            frames: 0,
            frames_since: Instant::now(),
            causes: Default::default(),
        }
    }
}

fn modal_name(m: &Option<Modal>) -> &'static str {
    match m {
        None => "",
        Some(Modal::EditTrack { .. }) => "Edit details",
        Some(Modal::NewPlaylist { .. }) => "New playlist",
        Some(Modal::RenamePlaylist { .. }) => "Rename playlist",
        Some(Modal::DeletePlaylist { .. }) => "Delete playlist",
    }
}

/// "settings.appearance.ui_scale: 1.0 → 1.25" for every leaf that differs.
fn diff(path: &str, old: &Value, new: &Value, out: &mut Vec<String>) {
    match (old, new) {
        (Value::Object(a), Value::Object(b)) => {
            for (k, nv) in b {
                let ov = a.get(k).unwrap_or(&Value::Null);
                diff(&format!("{path}.{k}"), ov, nv, out);
            }
        }
        _ if old != new => out.push(format!("{path}: {old} \u{2192} {new}")),
        _ => {}
    }
}

fn mmss(s: f32) -> String {
    let s = s.max(0.0) as u32;
    format!("{}:{:02}", s / 60, s % 60)
}

impl FinaleApp {
    /// "“Title” by Artist".
    pub(super) fn song_name(&self, id: usize) -> String {
        self.lib.tracks.get(id).map(|t| format!("\u{201C}{}\u{201D} by {}", t.title, t.artist)).unwrap_or_default()
    }

    /// "“Title” by Artist" for one song, "“Title” by Artist and 4 more" for several.
    pub(super) fn songs_name(&self, ids: &[usize]) -> String {
        match ids {
            [] => "no songs".to_owned(),
            [one] => self.song_name(*one),
            [first, rest @ ..] => format!("{} and {} more", self.song_name(*first), rest.len()),
        }
    }

    /// What a right-click menu action does, in words.
    pub(super) fn describe_action(&self, a: &super::TrackAction) -> String {
        use super::TrackAction as A;
        let pl = |p: usize| self.playlists.get(p).map(|p| format!("\u{201C}{}\u{201D}", p.name)).unwrap_or_default();
        match a {
            A::PlayNext(ids) => format!("play next: {}", self.songs_name(ids)),
            A::AddToQueue(ids) => format!("add to queue: {}", self.songs_name(ids)),
            A::AddToPlaylist(p, ids) => format!("add to playlist {}: {}", pl(*p), self.songs_name(ids)),
            A::NewPlaylistWith(ids) => format!("new playlist with {}", self.songs_name(ids)),
            A::RemoveFromPlaylist { playlist, ids } => format!("remove {} from {}", self.songs_name(ids), pl(*playlist)),
            A::RemoveFromQueue(ps) => format!("remove queue items {:?}", ps.iter().map(|p| p + 1).collect::<Vec<_>>()),
            A::MoveInQueue { from, to } => format!("move queue item {} to {}", from + 1, to + 1),
            A::MoveQueueRows { positions, gap } => {
                format!("drag queue items {:?} to before {}", positions.iter().map(|p| p + 1).collect::<Vec<_>>(), gap + 1)
            }
            A::MovePlaylistRows { playlist, rows, gap } => {
                format!("drag rows {:?} of {} to before row {}", rows.iter().map(|r| r + 1).collect::<Vec<_>>(), pl(*playlist), gap + 1)
            }
            A::ToggleLike(id) => format!("like / unlike {}", self.song_name(*id)),
            A::SetLiked(ids, like) => format!("{} {}", if *like { "like" } else { "unlike" }, self.songs_name(ids)),
            A::GoToArtist(name) => format!("go to artist \u{201C}{name}\u{201D}"),
            A::GoToAlbum(a) => format!("go to album {}", self.lib.albums.get(*a).map(|a| a.title.as_str()).unwrap_or("?")),
            A::Edit(id) => format!("edit details of {}", self.song_name(*id)),
            A::RemoveFromLibrary(ids) => format!("remove from library: {}", self.songs_name(ids)),
        }
    }

    fn settings_snapshot(&self) -> Value {
        json!({
            "appearance": self.appearance,
            "now_playing": self.np,
            "startup": self.startup,
            "downloads": self.dl,
            "output_device": self.output_device,
            "volume_pct": (self.player.volume * 100.0).round(),
            "muted": self.player.muted,
            "search": self.search,
            "library_tab": self.library_tab,
            "lyrics": self.lyrics_settings,
        })
    }

    /// Log what changed since the last frame (debug builds only).
    pub(super) fn log_changes(&mut self, ctx: &egui::Context) {
        if !cfg!(debug_assertions) {
            return;
        }
        let now = Instant::now();
        let w = &self.watch;
        let mut lines: Vec<(log::Level, String)> = Vec::new();
        let info = |s: String| (log::Level::Info, s);

        if w.first {
            lines.push(info(format!(
                "Library: {} songs, {} albums{}; {} playlists, {} liked",
                self.lib.tracks.len(),
                self.lib.albums.len(),
                if self.lib.is_demo { " (demo)" } else { "" },
                self.playlists.len(),
                self.liked.len()
            )));
        }
        if self.view != w.view || (self.view == View::Artist && self.artist != w.artist) || w.first {
            let page = match self.view {
                View::Album(a) => format!("Album \u{201C}{}\u{201D}", self.lib.albums.get(a).map(|a| a.title.as_str()).unwrap_or("?")),
                View::MyPlaylist(p) => {
                    format!("Playlist \u{201C}{}\u{201D}", self.playlists.get(p).map(|p| p.name.as_str()).unwrap_or("?"))
                }
                View::Artist => format!("Artist \u{201C}{}\u{201D}", self.artist),
                v => format!("{v:?}"),
            };
            lines.push(info(format!("Page: {page}")));
        }

        let track = self.player.current();
        if track != w.track {
            match track {
                Some(id) => lines.push(info(format!(
                    "Song: {} (queue {}/{})",
                    self.song_name(id),
                    self.player.pos + 1,
                    self.player.queue.len()
                ))),
                None => lines.push(info("Song: none".to_owned())),
            }
        }
        if self.player.playing != w.playing {
            let at = mmss(self.player.elapsed);
            lines.push(info(if self.player.playing { format!("Playing (at {at})") } else { format!("Paused (at {at})") }));
        }
        // A jump in the song's position that time alone doesn't explain: a seek.
        if track.is_some() && track == w.track {
            let expected = w.elapsed + if w.playing { w.at.elapsed().as_secs_f32() } else { 0.0 };
            if (self.player.elapsed - expected).abs() > 1.5 {
                lines.push(info(format!("Seek: {} \u{2192} {}", mmss(w.elapsed), mmss(self.player.elapsed))));
            }
        }
        if self.player.shuffle != w.shuffle {
            lines.push(info(format!("Shuffle {}", if self.player.shuffle { "on" } else { "off" })));
        }
        if self.player.repeat != w.repeat {
            lines.push(info(format!("Repeat: {:?}", self.player.repeat)));
        }
        if self.player.queue.len() != w.queue_len && !w.first {
            lines.push((log::Level::Debug, format!("Queue: {} \u{2192} {} songs", w.queue_len, self.player.queue.len())));
        }
        let modal = modal_name(&self.modal);
        if modal != w.modal {
            lines.push(info(if modal.is_empty() {
                format!("Dialog closed: {}", w.modal)
            } else {
                format!("Dialog opened: {modal}")
            }));
        }
        let download_window = self.download_dialog.is_some();
        if download_window != w.download_window {
            lines.push(info(format!("Download window {}", if download_window { "opened" } else { "closed" })));
        }

        // Shortcut keys (not typing in a text box).
        if !ctx.egui_wants_keyboard_input() {
            ctx.input(|i| {
                for e in &i.events {
                    if let egui::Event::Key { key, pressed: true, repeat: false, modifiers, .. } = e {
                        let mods = [(modifiers.ctrl, "Ctrl+"), (modifiers.alt, "Alt+"), (modifiers.shift, "Shift+")]
                            .iter()
                            .filter(|(on, _)| *on)
                            .map(|(_, s)| *s)
                            .collect::<String>();
                        lines.push((log::Level::Debug, format!("Key: {mods}{}", key.name())));
                    }
                }
            });
        }

        // Settings, volume and search: logged once they stop changing.
        let snap = self.settings_snapshot();
        let w = &mut self.watch;
        if w.first {
            w.settings_logged = snap.clone();
            w.settings_seen = snap;
        } else {
            if snap != w.settings_seen {
                w.settings_seen = snap;
                w.settings_changed = now;
            }
            if w.settings_seen != w.settings_logged && w.settings_changed.elapsed() >= SETTLE {
                let mut out = Vec::new();
                diff("Setting", &w.settings_logged, &w.settings_seen, &mut out);
                for line in out {
                    lines.push(info(line));
                }
                w.settings_logged = w.settings_seen.clone();
            }
            if w.settings_seen != w.settings_logged {
                ctx.request_repaint_after(SETTLE);
            }
        }

        // How often the app redraws (it should be rare unless something moves).
        w.frames += 1;
        for c in ctx.repaint_causes() {
            let file = c.file.rsplit(['/', '\\']).next().unwrap_or(c.file);
            *w.causes.entry(format!("{file}:{}", c.line)).or_default() += 1;
        }
        let span = w.frames_since.elapsed();
        if span >= Duration::from_secs(10) {
            let mut causes: Vec<_> = w.causes.drain().collect();
            causes.sort_by(|a, b| b.1.cmp(&a.1));
            let top: Vec<String> = causes.iter().take(4).map(|(k, n)| format!("{k} \u{00D7}{n}")).collect();
            lines.push((
                log::Level::Debug,
                format!("Redraws: {:.1} per second (asked by {})", w.frames as f32 / span.as_secs_f32(), top.join(", ")),
            ));
            w.frames = 0;
            w.frames_since = now;
        }

        w.first = false;
        w.view = self.view;
        w.artist.clone_from(&self.artist);
        w.track = track;
        w.playing = self.player.playing;
        w.shuffle = self.player.shuffle;
        w.repeat = self.player.repeat;
        w.queue_len = self.player.queue.len();
        w.elapsed = self.player.elapsed;
        w.at = now;
        w.modal = modal;
        w.download_window = download_window;
        for (level, line) in lines {
            log::log!(target: "finale::app", level, "{line}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diffs_name_each_changed_field() {
        let a = json!({"appearance": {"ui_scale": 1.0, "preset": "Stage"}, "volume_pct": 70.0});
        let b = json!({"appearance": {"ui_scale": 1.25, "preset": "Stage"}, "volume_pct": 55.0});
        let mut out = Vec::new();
        diff("Setting", &a, &b, &mut out);
        assert_eq!(out, ["Setting.appearance.ui_scale: 1.0 \u{2192} 1.25", "Setting.volume_pct: 70.0 \u{2192} 55.0"]);
    }
}
