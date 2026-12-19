//! The app side of "Download from link": the Downloads list, the
//! "already have it?" check, and putting finished songs into the library
//! and playlists.

use std::path::{Path, PathBuf};
use std::sync::mpsc::TryRecvError;

use super::{FinaleApp, UserPlaylist};
use crate::download::meta::SongIndex;
use crate::download::tools::{self, InstallMsg};
use crate::download::{Entry, Event, Job, JobSpec, JobState, Manager, Overrides, Phase};

/// Whether you already have a song from a link.
#[derive(Clone, Debug, PartialEq)]
pub enum Have {
    No,
    /// This song (by id) is in your library.
    Library(usize),
    /// Downloaded before; the file is still there but not in the library.
    File(String),
    /// Already in the Downloads list.
    Queued,
}

impl Have {
    pub fn yes(&self) -> bool {
        *self != Have::No
    }
}

/// One song to download, as chosen in the download window.
pub struct Pick {
    pub entry: Entry,
    pub overrides: Overrides,
}

impl FinaleApp {
    pub fn egui_ctx(&self) -> egui::Context {
        self.ctx.clone()
    }

    /// Look for yt-dlp and ffmpeg again.
    pub fn refresh_tools(&mut self) {
        self.tools = tools::find(self.dl.tools_dir.as_deref());
    }

    /// The library's songs by name (none while the demo is showing).
    pub fn song_index(&self) -> SongIndex {
        if self.lib.is_demo {
            return SongIndex::default();
        }
        SongIndex::new(self.lib.visible_ids().map(|i| {
            let t = &self.lib.tracks[i];
            (t.title.as_str(), t.artist.as_str(), t.secs, i)
        }))
    }

    /// Do you already have this song?
    pub fn have(&self, e: &Entry, index: &SongIndex) -> Have {
        if self.downloads.iter().any(|j| j.source == e.source && j.active()) {
            return Have::Queued;
        }
        let done_now = self.downloads.iter().rev().find_map(|j| match &j.state {
            JobState::Done(p) if j.source == e.source => Some(p.to_string_lossy().into_owned()),
            _ => None,
        });
        if let Some(path) = done_now.or_else(|| self.downloaded.get(&e.source).cloned()) {
            if let Some(id) = self.lib.id_for_key(&path).filter(|&id| !self.lib.tracks[id].removed) {
                return Have::Library(id);
            }
            if Path::new(&path).is_file() {
                return Have::File(path);
            }
        }
        match index.find(&e.meta.title, &e.meta.artist, e.secs) {
            Some(id) => Have::Library(id),
            None => Have::No,
        }
    }

    /// The playlist called `name`, made if there is none.
    pub fn playlist_named(&mut self, name: &str) -> usize {
        if let Some(i) = self.playlists.iter().position(|p| p.name == name) {
            return i;
        }
        self.playlists.push(UserPlaylist::new(name.to_owned(), Vec::new()));
        self.dirty = true;
        self.playlists.len() - 1
    }

    /// Put a song file (by path) into a playlist. It shows up there once the
    /// library has it.
    fn add_key_to_playlist(&mut self, playlist: &str, key: String) {
        let Some(pl) = self.playlists.iter_mut().find(|p| p.name == playlist) else { return };
        if !pl.keys.contains(&key) {
            pl.keys.push(key);
            self.dirty = true;
        }
    }

    /// Start downloading `picks`; `have` are songs you already have that go
    /// into the playlist from the library instead.
    pub fn start_downloads(&mut self, picks: Vec<Pick>, have: Vec<Have>, playlist: Option<String>) {
        if let Some(name) = &playlist {
            self.playlist_named(name);
        }
        self.dl.playlist = playlist.clone();
        self.dirty = true;

        // Songs you already have: straight into the playlist.
        let mut added = 0;
        if let Some(name) = &playlist {
            for h in have {
                let key = match h {
                    Have::Library(id) => self.lib.tracks[id].key.clone(),
                    Have::File(path) => {
                        self.bring_back(Path::new(&path));
                        path
                    }
                    Have::No | Have::Queued => continue,
                };
                self.add_key_to_playlist(name, key);
                added += 1;
            }
            self.rebuild_playlists();
        }

        if !self.downloads.iter().any(Job::active) {
            self.dl_finished = (0, 0);
        }
        let n = picks.len();
        let folder = self.dl.folder();
        log::info!(
            "Downloading {n} songs to {} as {:?}{}; {added} already-owned songs added to the playlist",
            folder.display(),
            self.dl.format,
            playlist.as_deref().map(|p| format!(", into playlist \u{201C}{p}\u{201D}")).unwrap_or_default()
        );
        for p in picks {
            self.dl_next_id += 1;
            let spec = JobSpec {
                id: self.dl_next_id,
                url: p.entry.url.clone(),
                overrides: p.overrides.clone(),
                folder: folder.clone(),
                format: self.dl.format,
                tools: self.tools.clone(),
            };
            let title = p.overrides.title.clone().unwrap_or_else(|| p.entry.meta.title.clone());
            let artist = p.overrides.artist.clone().unwrap_or_else(|| p.entry.meta.artist.clone());
            self.dl_manager.get_or_insert_with(|| Manager::new(self.ctx.clone())).push(spec.clone());
            self.downloads.push(Job {
                spec,
                source: p.entry.source,
                title,
                artist,
                playlist: playlist.clone(),
                state: JobState::Waiting,
            });
        }
        let into = playlist.map(|p| format!(" into \u{201C}{p}\u{201D}")).unwrap_or_default();
        let msg = match (n, added) {
            (0, a) => format!("Added {a} song{} you already have{into}", if a == 1 { "" } else { "s" }),
            (1, 0) => format!("Downloading 1 song{into}. Follow it under Downloads."),
            (n, 0) => format!("Downloading {n} songs{into}. Follow them under Downloads."),
            (n, a) => format!("Downloading {n} songs{into}; {a} you already have were added from your library."),
        };
        self.toast(msg, false);
    }

    pub fn cancel_download(&mut self, i: usize) {
        let Some(job) = self.downloads.get_mut(i) else { return };
        if job.active() {
            log::info!("Download {} cancelled: {}", job.spec.id, job.title);
            if let Some(m) = &self.dl_manager {
                m.cancel(job.spec.id);
            }
            job.state = JobState::Cancelled;
        }
    }

    pub fn retry_download(&mut self, i: usize) {
        self.refresh_tools();
        if !self.downloads.iter().any(Job::active) {
            self.dl_finished = (0, 0);
        }
        self.dl_next_id += 1;
        let (id, tools, folder, format) = (self.dl_next_id, self.tools.clone(), self.dl.folder(), self.dl.format);
        let Some(job) = self.downloads.get_mut(i) else { return };
        job.spec.id = id;
        job.spec.tools = tools;
        job.spec.folder = folder;
        job.spec.format = format;
        job.state = JobState::Waiting;
        log::info!("Download {} retried: {}", id, job.title);
        let spec = job.spec.clone();
        self.dl_manager.get_or_insert_with(|| Manager::new(self.ctx.clone())).push(spec);
    }

    pub fn clear_finished_downloads(&mut self) {
        self.downloads.retain(Job::active);
    }

    /// Make sure a file is in (or comes back to) the library.
    fn bring_back(&mut self, path: &Path) {
        let key = path.to_string_lossy().into_owned();
        self.removed_keys.remove(&key);
        match self.lib.id_for_key(&key) {
            Some(id) if self.lib.tracks[id].removed => self.lib.restore(id),
            Some(_) => {}
            None => self.dl_scan.push(path.to_owned()),
        }
        self.cover_with_source(path);
        self.dirty = true;
    }

    /// Remember the download folder as a music folder (so the songs are
    /// there next time), unless one of your folders already holds it.
    fn cover_with_source(&mut self, file: &Path) {
        if self.sources.iter().any(|s| file == s || file.starts_with(s)) {
            return;
        }
        if let Some(dir) = file.parent() {
            self.sources.push(dir.to_owned());
            self.dirty = true;
        }
    }

    fn download_done(&mut self, i: usize, result: Result<(PathBuf, crate::download::SongMeta), String>) {
        let Some(job) = self.downloads.get_mut(i) else { return };
        if job.state == JobState::Cancelled {
            return;
        }
        match result {
            Ok((path, meta)) => {
                job.title = meta.title;
                job.artist = meta.artist;
                job.state = JobState::Done(path.clone());
                let (source, playlist) = (job.source.clone(), job.playlist.clone());
                let key = path.to_string_lossy().into_owned();
                self.downloaded.insert(source, key.clone());
                self.bring_back(&path);
                if let Some(name) = playlist {
                    self.add_key_to_playlist(&name, key);
                }
                self.dl_finished.0 += 1;
            }
            Err(e) if e == "Cancelled" => job.state = JobState::Cancelled,
            Err(e) => {
                job.state = JobState::Failed(e);
                self.dl_finished.1 += 1;
            }
        }
        self.dirty = true;

        if !self.downloads.iter().any(Job::active) {
            let (ok, failed) = std::mem::take(&mut self.dl_finished);
            let msg = match (ok, failed) {
                (0, 0) => return,
                (1, 0) => {
                    let t = self.downloads.iter().rev().find(|j| matches!(j.state, JobState::Done(_)));
                    format!("Downloaded \u{201C}{}\u{201D}", t.map(|j| j.title.as_str()).unwrap_or("the song"))
                }
                (n, 0) => format!("Downloaded {n} songs"),
                (0, 1) => "The download failed. See Downloads for why.".to_owned(),
                (0, f) => format!("{f} downloads failed. See Downloads for why."),
                (n, f) => format!("Downloaded {n} songs; {f} failed (see Downloads)"),
            };
            self.toast(msg, ok == 0);
        }
    }

    /// News from downloads, tool installs and updates. Runs every frame.
    pub(super) fn poll_downloads(&mut self) {
        let events = self.dl_manager.as_ref().map(Manager::poll).unwrap_or_default();
        for ev in events {
            let id = match &ev {
                Event::Phase(id, _) | Event::Done(id, _) => *id,
            };
            let Some(i) = self.downloads.iter().position(|j| j.spec.id == id) else { continue };
            match ev {
                Event::Phase(_, p) => {
                    if self.downloads[i].active() {
                        self.downloads[i].state = JobState::Running(p);
                    }
                }
                Event::Done(_, r) => self.download_done(i, r),
            }
        }
        // Finished songs join the library a few at a time.
        if self.scan.is_none() && !self.dl_scan.is_empty() {
            let paths = std::mem::take(&mut self.dl_scan);
            self.enqueue_scan(paths, true);
        }

        if let Some(rx) = &self.dl_install {
            let mut done = None;
            loop {
                match rx.try_recv() {
                    Ok(InstallMsg::Progress { what, done, total }) => self.dl_install_progress = Some((what, done, total)),
                    Ok(InstallMsg::Done(r)) => {
                        done = Some(r);
                        break;
                    }
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => {
                        done = Some(Err("The download of the tools stopped.".to_owned()));
                        break;
                    }
                }
            }
            if let Some(r) = done {
                self.dl_install = None;
                self.dl_install_progress = None;
                self.refresh_tools();
                match r {
                    Ok(()) if self.tools.ready() => {
                        self.dl_install_error = None;
                        self.toast("Download tools are ready", false);
                    }
                    Ok(()) => self.dl_install_error = Some("The tools were downloaded but can't be found.".to_owned()),
                    Err(e) => self.dl_install_error = Some(e),
                }
            }
        }

        if let Some(rx) = &self.dl_update {
            match rx.try_recv() {
                Ok(r) => {
                    self.dl_update = None;
                    match r {
                        Ok(msg) => self.toast(msg, false),
                        Err(e) => self.toast(e, true),
                    }
                }
                Err(TryRecvError::Disconnected) => self.dl_update = None,
                Err(TryRecvError::Empty) => {}
            }
        }
        if let Some(rx) = &self.dl_folder_pick {
            match rx.try_recv() {
                Ok(picked) => {
                    self.dl_folder_pick = None;
                    if let Some((what, dir)) = picked {
                        log::info!("Folder chosen for {what:?}: {}", dir.display());
                        match what {
                            FolderFor::Downloads => self.dl.folder = Some(dir),
                            FolderFor::Tools => {
                                self.dl.tools_dir = Some(dir);
                                self.refresh_tools();
                                if !self.tools.ready() {
                                    self.toast("yt-dlp and ffmpeg (with ffprobe) weren't found in that folder.", true);
                                }
                            }
                        }
                        self.dirty = true;
                    }
                }
                Err(TryRecvError::Disconnected) => self.dl_folder_pick = None,
                Err(TryRecvError::Empty) => {}
            }
        }
    }

    pub fn install_tools(&mut self) {
        if self.dl_install.is_none() {
            self.dl_install_error = None;
            self.dl_install_progress = Some(("the tools", 0, None));
            self.dl_install = Some(tools::install(self.ctx.clone(), &self.tools));
        }
    }

    pub fn update_downloader(&mut self) {
        self.refresh_tools();
        if self.dl_update.is_none() {
            if self.tools.yt_dlp.is_none() {
                self.toast("yt-dlp isn't installed yet.", true);
                return;
            }
            self.toast("Checking for a newer yt-dlp\u{2026}", false);
            log::info!("Updating yt-dlp");
            self.dl_update = Some(tools::update(self.ctx.clone(), &self.tools));
        }
    }

    pub fn pick_download_folder(&mut self, what: FolderFor) {
        if self.dl_folder_pick.is_some() {
            return;
        }
        let (tx, rx) = std::sync::mpsc::channel();
        let ctx = self.ctx.clone();
        let start = match what {
            FolderFor::Downloads => Some(self.dl.folder()),
            FolderFor::Tools => self.dl.tools_dir.clone(),
        };
        std::thread::spawn(move || {
            let title = match what {
                FolderFor::Downloads => "Save downloaded songs in",
                FolderFor::Tools => "Folder with yt-dlp and ffmpeg",
            };
            let mut d = rfd::FileDialog::new().set_title(title);
            if let Some(dir) = start.filter(|d| d.is_dir()).or_else(dirs::audio_dir) {
                d = d.set_directory(dir);
            }
            let _ = tx.send(d.pick_folder().map(|p| (what, p)));
            ctx.request_repaint();
        });
        self.dl_folder_pick = Some(rx);
    }

    /// Stop downloads (the app is closing).
    pub(super) fn stop_downloads(&mut self) {
        if let Some(m) = &self.dl_manager {
            m.shutdown();
        }
    }
}

/// What a picked folder is for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum FolderFor {
    Downloads,
    Tools,
}

/// Show a file in Explorer (or open its folder elsewhere).
pub fn show_in_folder(path: &Path) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let _ = std::process::Command::new("explorer").raw_arg(format!("/select,\"{}\"", path.display())).spawn();
    }
    #[cfg(not(windows))]
    {
        let dir = if path.is_dir() { path } else { path.parent().unwrap_or(path) };
        let opener = if cfg!(target_os = "macos") { "open" } else { "xdg-open" };
        let _ = std::process::Command::new(opener).arg(dir).spawn();
    }
}

/// Open a folder in Explorer.
pub fn open_folder(dir: &Path) {
    let _ = std::fs::create_dir_all(dir);
    let opener = if cfg!(windows) {
        "explorer"
    } else if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    let _ = std::process::Command::new(opener).arg(dir).spawn();
}

/// "1.2 MB".
pub fn fmt_bytes(b: u64) -> String {
    let b = b as f64;
    if b >= 1e9 {
        format!("{:.1} GB", b / 1e9)
    } else if b >= 1e6 {
        format!("{:.1} MB", b / 1e6)
    } else if b >= 1e3 {
        format!("{:.0} KB", b / 1e3)
    } else {
        format!("{b:.0} B")
    }
}

/// The status line of one download.
pub fn status_text(state: &JobState, format_ext: &str) -> String {
    match state {
        JobState::Waiting => "Waiting\u{2026}".to_owned(),
        JobState::Running(Phase::Starting) => "Starting\u{2026}".to_owned(),
        JobState::Running(Phase::Downloading(p)) => {
            let mut parts = Vec::new();
            match (p.fraction(), p.total) {
                (Some(f), Some(t)) => parts.push(format!("{:.0}%  \u{00B7}  {} of {}", f * 100.0, fmt_bytes(p.done), fmt_bytes(t))),
                _ => parts.push(fmt_bytes(p.done)),
            }
            if let Some(s) = p.speed.filter(|s| *s > 0.0) {
                parts.push(format!("{}/s", fmt_bytes(s as u64)));
            }
            if let Some(e) = p.eta {
                parts.push(format!("{}:{:02} left", e / 60, e % 60));
            }
            format!("Downloading  \u{00B7}  {}", parts.join("  \u{00B7}  "))
        }
        JobState::Running(Phase::Converting) => format!("Saving as {}\u{2026}", format_ext.to_uppercase()),
        JobState::Running(Phase::Retrying { attempt, of }) => {
            format!("That didn't work, trying again ({attempt} of {of})\u{2026}")
        }
        JobState::Done(p) => {
            format!("Saved as {}", p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default())
        }
        JobState::Failed(e) => e.clone(),
        JobState::Cancelled => "Cancelled".to_owned(),
    }
}

#[cfg(test)]
mod retry_tests {
    use crate::download::worth_retrying;

    #[test]
    fn only_passing_problems_are_retried() {
        for e in ["Couldn't reach the site. Check your internet connection.", "The site refused the download. Updating the downloader often fixes this.", "something odd: The thing broke"] {
            assert!(worth_retrying(e), "{e}");
        }
        for e in ["Cancelled", "This video is private.", "Finale can't download from this link.", "yt-dlp isn't installed", "Couldn't save the song to D:\\x: denied"] {
            assert!(!worth_retrying(e), "{e}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::download::ytdlp::Progress;

    #[test]
    fn sizes_and_status_read_well() {
        assert_eq!(fmt_bytes(512), "512 B");
        assert_eq!(fmt_bytes(1_500_000), "1.5 MB");
        let p = Progress { done: 2_000_000, total: Some(8_000_000), speed: Some(1_000_000.0), eta: Some(65) };
        assert_eq!(
            status_text(&JobState::Running(Phase::Downloading(p)), "m4a"),
            "Downloading  \u{00B7}  25%  \u{00B7}  2.0 MB of 8.0 MB  \u{00B7}  1.0 MB/s  \u{00B7}  1:05 left"
        );
        assert_eq!(status_text(&JobState::Running(Phase::Converting), "mp3"), "Saving as MP3\u{2026}");
        assert_eq!(
            status_text(&JobState::Running(Phase::Retrying { attempt: 2, of: 5 }), "m4a"),
            "That didn't work, trying again (2 of 5)\u{2026}"
        );
        assert_eq!(status_text(&JobState::Done(PathBuf::from("x/A - B.m4a")), "m4a"), "Saved as A - B.m4a");
    }
}
