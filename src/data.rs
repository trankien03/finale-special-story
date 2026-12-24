//! The music library.
//!
//! There are two kinds: the made-up **demo** library shown on first run (its
//! songs have no audio file), and the **local** library built from folders and
//! files the user adds. The local library is append-only: track, album and
//! playlist indices never change once handed out, so the play queue and the
//! open page stay valid while a scan is still adding music.

use std::collections::HashMap;
use std::path::PathBuf;

use egui::TextureHandle;

use crate::art::Cover;

pub struct Track {
    pub title: String,
    pub artist: String,
    pub album: usize,
    pub secs: u32,
    /// `None` for demo songs (nothing to play).
    pub path: Option<PathBuf>,
    pub disc: u32,
    pub number: u32,
    /// Stable identity across runs (the file path, or `demo:<title>`), used
    /// to remember likes, playlists and edits. Never changes, even if the
    /// song is renamed.
    pub key: String,
    /// The user's own picture for this song (overrides the album cover).
    pub art: Option<TextureHandle>,
    /// Removed from the library by the user. The slot stays so indices
    /// never move; removed songs are hidden everywhere.
    pub removed: bool,
    /// Title and artist as the file's tags have them (before any edit).
    pub orig_title: String,
    pub orig_artist: String,
}

impl Track {
    pub fn key(&self) -> String {
        self.key.clone()
    }
}

/// One artist, as listed on the Artists tab.
pub struct Artist {
    pub name: String,
    pub tracks: Vec<usize>,
    /// Albums with at least one of this artist's songs, first seen first.
    pub albums: Vec<usize>,
}

pub struct Album {
    pub title: String,
    pub artist: String,
    /// 0 = unknown.
    pub year: u16,
    pub hue: f32,
    pub motif: u8,
    pub tracks: Vec<usize>,
    /// Embedded cover art, once decoded.
    pub art: Option<TextureHandle>,
    /// Scanner's album key (empty for the demo); names the cached cover file.
    pub key: String,
    has_album_artist: bool,
    various: bool,
}

impl Album {
    pub fn cover(&self) -> Cover {
        Cover { hue: self.hue, motif: self.motif, tex: self.art.as_ref().map(|t| t.id()) }
    }

    /// "Nova Lane<sep>2026" (year omitted when unknown).
    pub fn byline(&self, sep: &str) -> String {
        if self.year > 0 { format!("{}{sep}{}", self.artist, self.year) } else { self.artist.clone() }
    }
}

pub struct Playlist {
    pub name: String,
    pub blurb: String,
    pub hue: f32,
    pub motif: u8,
    pub tracks: Vec<usize>,
}

/// One audio file as read by the scanner, before it joins the library.
pub struct ScannedTrack {
    pub path: PathBuf,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub album_artist: Option<String>,
    /// Identifies the album: title plus folder, so same-named albums in
    /// different folders stay apart and compilations stay together.
    pub album_key: String,
    pub year: u16,
    pub disc: u32,
    pub number: u32,
    pub secs: u32,
    pub cover: Option<egui::ColorImage>,
}

#[derive(Default, Debug, PartialEq, Eq)]
pub struct MergeStats {
    pub added: usize,
    pub new_albums: usize,
}

pub struct Library {
    pub tracks: Vec<Track>,
    pub albums: Vec<Album>,
    pub playlists: Vec<Playlist>,
    /// All tracks A to Z (kept up to date by `merge`).
    pub by_title: Vec<usize>,
    pub is_demo: bool,
    path_index: HashMap<PathBuf, usize>,
    album_index: HashMap<String, usize>,
}

type AlbumRow = (&'static str, &'static str, u16, f32, u8, &'static [(&'static str, u32)]);

const ALBUMS: &[AlbumRow] = &[
    (
        "Finale: Special Story", "Nova Lane", 2026, 0.985, 3,
        &[
            ("Overture for an Empty Hall", 134),
            ("Last Train Home", 228),
            ("Curtain Call", 252),
            ("Encore, Please", 211),
            ("Lights Down Slowly", 302),
            ("The Story Ends Here", 380),
        ],
    ),
    (
        "Paper Lanterns", "Mireille Ao", 2025, 0.075, 0,
        &[
            ("First Light", 202),
            ("Lantern Season", 237),
            ("Salt & Honey", 178),
            ("Rooftops in May", 245),
            ("Slow Burn", 220),
        ],
    ),
    (
        "Static Garden", "Hollow Parade", 2024, 0.40, 1,
        &[
            ("Neon Pollen", 198),
            ("Glass Orchard", 241),
            ("Dial Tone Lullaby", 189),
            ("Greenhouse Effect", 225),
            ("Night Shift", 270),
        ],
    ),
    (
        "Quiet Hours", "The Quiet Orchestra", 2024, 0.60, 2,
        &[
            ("Prelude in Blue", 165),
            ("Midnight Strings", 310),
            ("Rain on Glass", 260),
            ("Adagio for Nobody", 362),
            ("Dawn Chorus", 213),
        ],
    ),
    (
        "Afterglow Club", "Kite & Ember", 2026, 0.83, 0,
        &[
            ("Velvet Static", 205),
            ("Heat Haze", 230),
            ("Closing Time", 255),
            ("Afterglow", 238),
            ("Taxi Light", 192),
            ("Last Dance, First Light", 300),
        ],
    ),
    (
        "Wide Open Roads", "Juniper Hale", 2023, 0.13, 2,
        &[
            ("Mile Marker", 224),
            ("Dust & Diesel", 209),
            ("Open Window", 242),
            ("Homeward", 280),
        ],
    ),
];

/// The separate singers in an artist credit: "A, B", "A feat. B", "A × B",
/// "A; B", "A / B" and "A、B" all name two. Names are trimmed and kept in
/// order without repeats. "&" and "with" are left alone: they're part of band
/// names like "Simon & Garfunkel" and "Dance With the Dead".
pub fn split_artists(credit: &str) -> Vec<String> {
    const SEPARATORS: [&str; 10] =
        [",", "，", "、", ";", " / ", " feat. ", " feat ", " ft. ", " featuring ", " × "];
    let mut parts = vec![credit.to_owned()];
    for sep in SEPARATORS {
        parts = parts
            .into_iter()
            .flat_map(|p| {
                let lower = p.to_lowercase();
                // Split case-insensitively ("Feat.", "FT.") at the same byte positions.
                let mut out = Vec::new();
                let mut start = 0;
                if lower.len() == p.len() {
                    let mut from = 0;
                    while let Some(i) = lower[from..].find(sep) {
                        let at = from + i;
                        out.push(p[start..at].to_owned());
                        start = at + sep.len();
                        from = start;
                    }
                }
                out.push(p[start..].to_owned());
                out
            })
            .collect();
    }
    let mut names: Vec<String> = Vec::new();
    for n in parts {
        let n = n.trim().trim_matches(|c: char| c == '(' || c == ')').trim();
        if !n.is_empty() && !names.iter().any(|m| m.to_lowercase() == n.to_lowercase()) {
            names.push(n.to_owned());
        }
    }
    if names.is_empty() {
        names.push(credit.trim().to_owned());
    }
    names
}

pub fn fnv1a(s: &str) -> u32 {
    let mut h: u32 = 0x811C_9DC5;
    for b in s.bytes() {
        h ^= b as u32;
        h = h.wrapping_mul(0x0100_0193);
    }
    h
}

impl Library {
    fn empty(is_demo: bool) -> Self {
        Library {
            tracks: Vec::new(),
            albums: Vec::new(),
            playlists: Vec::new(),
            by_title: Vec::new(),
            is_demo,
            path_index: HashMap::new(),
            album_index: HashMap::new(),
        }
    }

    /// A library with nothing in it yet; scanned music is merged in.
    pub fn empty_local() -> Self {
        Self::empty(false)
    }

    /// Made-up demo library shown until the user adds their own music.
    pub fn sample() -> Self {
        let mut lib = Self::empty(true);
        for (ai, &(title, artist, year, hue, motif, list)) in ALBUMS.iter().enumerate() {
            let mut ids = Vec::new();
            for (n, &(t, secs)) in list.iter().enumerate() {
                ids.push(lib.tracks.len());
                lib.tracks.push(Track {
                    title: t.to_owned(),
                    artist: artist.to_owned(),
                    album: ai,
                    secs,
                    path: None,
                    disc: 1,
                    number: n as u32 + 1,
                    key: format!("demo:{t}"),
                    art: None,
                    removed: false,
                    orig_title: t.to_owned(),
                    orig_artist: artist.to_owned(),
                });
            }
            lib.albums.push(Album {
                title: title.to_owned(),
                artist: artist.to_owned(),
                year,
                hue,
                motif,
                tracks: ids,
                art: None,
                key: String::new(),
                has_album_artist: true,
                various: false,
            });
        }
        let pick = |lib: &Library, names: &[&str]| -> Vec<usize> {
            names.iter().filter_map(|n| lib.find(n)).collect()
        };
        let playlists = vec![
            Playlist {
                name: "Midnight Drive".to_owned(),
                blurb: "Headlights, empty roads, windows down.".to_owned(),
                hue: 0.72, motif: 1,
                tracks: pick(&lib, &["Last Train Home", "Velvet Static", "Mile Marker",
                    "Heat Haze", "Taxi Light", "Open Window", "Night Shift"]),
            },
            Playlist {
                name: "Rainy Day Strings".to_owned(),
                blurb: "Soft strings for staying in.".to_owned(),
                hue: 0.58, motif: 2,
                tracks: pick(&lib, &["Prelude in Blue", "Rain on Glass", "Midnight Strings",
                    "Adagio for Nobody", "Dawn Chorus", "Overture for an Empty Hall"]),
            },
            Playlist {
                name: "Encore Mix".to_owned(),
                blurb: "The ones you always ask for twice.".to_owned(),
                hue: 0.04, motif: 0,
                tracks: pick(&lib, &["Encore, Please", "Curtain Call", "Lantern Season",
                    "Afterglow", "Closing Time", "Lights Down Slowly", "First Light"]),
            },
        ];
        lib.playlists = playlists;
        lib.sort_titles();
        lib
    }

    pub fn find(&self, title: &str) -> Option<usize> {
        self.tracks.iter().position(|t| t.title == title && !t.removed)
    }

    /// The track with this `Track::key`, if it is in the library (removed or not).
    pub fn id_for_key(&self, key: &str) -> Option<usize> {
        match key.strip_prefix("demo:") {
            Some(_) if self.is_demo => self.tracks.iter().position(|t| t.key == key),
            Some(_) => None,
            None => self.path_index.get(&PathBuf::from(key)).copied(),
        }
    }

    /// The song's own picture if it has one, else its album's cover.
    pub fn track_cover(&self, id: usize) -> Cover {
        let t = &self.tracks[id];
        match &t.art {
            Some(tex) => Cover { tex: Some(tex.id()), ..self.albums[t.album].cover() },
            None => self.albums[t.album].cover(),
        }
    }

    /// Songs that are still in the library (not removed), in library order.
    pub fn visible_ids(&self) -> impl Iterator<Item = usize> + '_ {
        (0..self.tracks.len()).filter(|&i| !self.tracks[i].removed)
    }

    /// Hide a song everywhere. Its slot stays so other indices don't move.
    pub fn remove(&mut self, id: usize) {
        if self.tracks[id].removed {
            return;
        }
        self.tracks[id].removed = true;
        let a = self.tracks[id].album;
        self.albums[a].tracks.retain(|&t| t != id);
        self.by_title.retain(|&t| t != id);
        for pl in &mut self.playlists {
            pl.tracks.retain(|&t| t != id);
        }
        self.refresh_album_artist(a);
    }

    /// Bring a removed song back (it was added again by the user).
    pub fn restore(&mut self, id: usize) {
        if !self.tracks[id].removed {
            return;
        }
        self.tracks[id].removed = false;
        let a = self.tracks[id].album;
        self.albums[a].tracks.push(id);
        self.sort_album(a);
        self.refresh_album_artist(a);
        self.sort_titles();
    }

    pub fn set_title(&mut self, id: usize, title: String) {
        self.tracks[id].title = title;
        self.sort_album(self.tracks[id].album);
        self.sort_titles();
    }

    pub fn set_artist(&mut self, id: usize, artist: String) {
        self.tracks[id].artist = artist;
        self.refresh_album_artist(self.tracks[id].album);
    }

    /// Albums without an "album artist" tag show their one artist, or
    /// "Various Artists" when the songs disagree.
    fn refresh_album_artist(&mut self, a: usize) {
        if self.albums[a].has_album_artist {
            return;
        }
        let mut names = self.albums[a].tracks.iter().map(|&i| self.tracks[i].artist.as_str());
        let Some(first) = names.next() else { return };
        let various = names.any(|n| n != first);
        let artist = if various { "Various Artists".to_owned() } else { first.to_owned() };
        let album = &mut self.albums[a];
        album.artist = artist;
        album.various = various;
    }

    /// Every artist with at least one song, A to Z. Artist names are
    /// matched ignoring case.
    pub fn artists(&self) -> Vec<Artist> {
        let mut index: HashMap<String, usize> = HashMap::new();
        let mut out: Vec<Artist> = Vec::new();
        for id in self.visible_ids() {
            let t = &self.tracks[id];
            // A song by "A, B" is listed under both.
            for name in split_artists(&t.artist) {
                let i = *index.entry(name.to_lowercase()).or_insert_with(|| {
                    out.push(Artist { name: name.clone(), tracks: Vec::new(), albums: Vec::new() });
                    out.len() - 1
                });
                out[i].tracks.push(id);
                if !out[i].albums.contains(&t.album) {
                    out[i].albums.push(t.album);
                }
            }
        }
        out.sort_by_cached_key(|a| a.name.to_lowercase());
        out
    }

    /// One artist's songs, grouped by album in album order.
    pub fn artist_tracks(&self, name: &str) -> Vec<usize> {
        let k = name.to_lowercase();
        let by = |i: usize| {
            let a = &self.tracks[i].artist;
            a.to_lowercase() == k || split_artists(a).iter().any(|n| n.to_lowercase() == k)
        };
        let mut ids: Vec<usize> = self.visible_ids().filter(|&i| by(i)).collect();
        let pos = |i: usize| {
            let t = &self.tracks[i];
            let n = self.albums[t.album].tracks.iter().position(|&x| x == i).unwrap_or(usize::MAX);
            (t.album, n)
        };
        ids.sort_by_key(|&i| pos(i));
        ids
    }

    pub fn total_secs(&self, ids: &[usize]) -> u32 {
        ids.iter().map(|&i| self.tracks[i].secs).sum()
    }

    /// Order to show albums in: demo keeps its hand-made order; a local
    /// library is A to Z, or newest first for "recently added" rows.
    pub fn album_order(&self, newest_first: bool) -> Vec<usize> {
        // Albums whose songs were all removed are hidden.
        let mut ids: Vec<usize> = (0..self.albums.len()).filter(|&i| !self.albums[i].tracks.is_empty()).collect();
        if self.is_demo {
            return ids;
        }
        if newest_first {
            ids.reverse();
        } else {
            ids.sort_by_cached_key(|&i| self.albums[i].title.to_lowercase());
        }
        ids
    }

    /// Disc, then track number (untagged numbers last), then title.
    fn sort_album(&mut self, a: usize) {
        let mut ids = std::mem::take(&mut self.albums[a].tracks);
        ids.sort_by_cached_key(|&i| {
            let t = &self.tracks[i];
            (t.disc.max(1), if t.number == 0 { u32::MAX } else { t.number }, t.title.to_lowercase())
        });
        self.albums[a].tracks = ids;
    }

    fn sort_titles(&mut self) {
        let mut ids: Vec<usize> = self.visible_ids().collect();
        ids.sort_by_cached_key(|&i| self.tracks[i].title.to_lowercase());
        self.by_title = ids;
    }

    /// Add scanned tracks. Already-known files are skipped. Existing indices
    /// never move. Cover art becomes a texture on first sight of each album.
    pub fn merge(&mut self, ctx: &egui::Context, items: Vec<ScannedTrack>) -> MergeStats {
        let mut stats = MergeStats::default();
        let mut touched: Vec<usize> = Vec::new();

        for it in items {
            if self.path_index.contains_key(&it.path) {
                continue;
            }
            let album_id = match self.album_index.get(&it.album_key) {
                Some(&i) => i,
                None => {
                    let h = fnv1a(&it.album_key);
                    let id = self.albums.len();
                    self.albums.push(Album {
                        title: it.album.clone(),
                        artist: it.album_artist.clone().unwrap_or_else(|| it.artist.clone()),
                        year: 0,
                        hue: (h % 1000) as f32 / 1000.0,
                        motif: ((h >> 10) % 4) as u8,
                        tracks: Vec::new(),
                        art: None,
                        key: it.album_key.clone(),
                        has_album_artist: it.album_artist.is_some(),
                        various: false,
                    });
                    self.album_index.insert(it.album_key.clone(), id);
                    stats.new_albums += 1;
                    id
                }
            };

            let album = &mut self.albums[album_id];
            if album.year == 0 {
                album.year = it.year;
            }
            if !album.has_album_artist {
                if let Some(aa) = &it.album_artist {
                    album.artist = aa.clone();
                    album.has_album_artist = true;
                    album.various = false;
                } else if !album.various && album.artist != it.artist {
                    album.artist = "Various Artists".to_owned();
                    album.various = true;
                }
            }
            if album.art.is_none() {
                if let Some(img) = it.cover {
                    album.art = Some(ctx.load_texture(
                        format!("cover-{album_id}"),
                        img,
                        egui::TextureOptions::LINEAR,
                    ));
                }
            }

            let id = self.tracks.len();
            self.path_index.insert(it.path.clone(), id);
            self.tracks.push(Track {
                orig_title: it.title.clone(),
                orig_artist: it.artist.clone(),
                title: it.title,
                artist: it.artist,
                album: album_id,
                secs: it.secs,
                key: it.path.to_string_lossy().into_owned(),
                path: Some(it.path),
                disc: it.disc,
                number: it.number,
                art: None,
                removed: false,
            });
            album.tracks.push(id);
            if !touched.contains(&album_id) {
                touched.push(album_id);
            }
            stats.added += 1;
        }

        for a in touched {
            self.sort_album(a);
        }
        if stats.added > 0 {
            self.sort_titles();
        }
        stats
    }
}

/// 3:05 style. Hours are folded into minutes (music rarely needs more).
pub fn fmt_time(secs: f32) -> String {
    let s = secs.max(0.0) as u32;
    format!("{}:{:02}", s / 60, s % 60)
}

/// "26 min" style for headers.
pub fn fmt_minutes(secs: u32) -> String {
    let m = (secs + 30) / 60;
    if m >= 60 { format!("{} hr {} min", m / 60, m % 60) } else { format!("{m} min") }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn st(path: &str, title: &str, artist: &str, album: &str, dir: &str, no: u32) -> ScannedTrack {
        ScannedTrack {
            path: PathBuf::from(path),
            title: title.into(),
            artist: artist.into(),
            album: album.into(),
            album_artist: None,
            album_key: format!("{}|{}", album.to_lowercase(), dir),
            year: 2020,
            disc: 1,
            number: no,
            secs: 100,
            cover: None,
        }
    }

    #[test]
    fn groups_tracks_into_albums_and_sorts_by_track_number() {
        let ctx = egui::Context::default();
        let mut lib = Library::empty_local();
        let s = lib.merge(&ctx, vec![
            st("/m/a/2.mp3", "Two", "Ann", "Alpha", "/m/a", 2),
            st("/m/a/1.mp3", "One", "Ann", "Alpha", "/m/a", 1),
            st("/m/b/1.mp3", "Solo", "Bob", "Beta", "/m/b", 1),
        ]);
        assert_eq!(s, MergeStats { added: 3, new_albums: 2 });
        assert_eq!(lib.albums.len(), 2);
        let titles: Vec<&str> = lib.albums[0].tracks.iter().map(|&i| lib.tracks[i].title.as_str()).collect();
        assert_eq!(titles, ["One", "Two"]);
        assert_eq!(lib.albums[0].year, 2020);
    }

    #[test]
    fn skips_files_that_are_already_in_the_library() {
        let ctx = egui::Context::default();
        let mut lib = Library::empty_local();
        lib.merge(&ctx, vec![st("/m/a/1.mp3", "One", "Ann", "Alpha", "/m/a", 1)]);
        let s = lib.merge(&ctx, vec![
            st("/m/a/1.mp3", "One", "Ann", "Alpha", "/m/a", 1),
            st("/m/a/2.mp3", "Two", "Ann", "Alpha", "/m/a", 2),
        ]);
        assert_eq!(s, MergeStats { added: 1, new_albums: 0 });
        assert_eq!(lib.tracks.len(), 2);
    }

    #[test]
    fn indices_stay_valid_when_more_music_arrives() {
        let ctx = egui::Context::default();
        let mut lib = Library::empty_local();
        lib.merge(&ctx, vec![st("/m/a/1.mp3", "One", "Ann", "Alpha", "/m/a", 1)]);
        lib.merge(&ctx, vec![st("/m/b/1.mp3", "Solo", "Bob", "Beta", "/m/b", 1)]);
        assert_eq!(lib.tracks[0].title, "One");
        assert_eq!(lib.tracks[1].title, "Solo");
        assert_eq!(lib.tracks[0].album, 0);
        assert_eq!(lib.tracks[1].album, 1);
    }

    #[test]
    fn mixed_artists_without_album_artist_become_various_artists() {
        let ctx = egui::Context::default();
        let mut lib = Library::empty_local();
        lib.merge(&ctx, vec![
            st("/m/c/1.mp3", "One", "Ann", "Mix", "/m/c", 1),
            st("/m/c/2.mp3", "Two", "Bob", "Mix", "/m/c", 2),
        ]);
        assert_eq!(lib.albums.len(), 1);
        assert_eq!(lib.albums[0].artist, "Various Artists");
    }

    #[test]
    fn same_album_name_in_two_folders_stays_separate() {
        let ctx = egui::Context::default();
        let mut lib = Library::empty_local();
        lib.merge(&ctx, vec![
            st("/m/x/1.mp3", "One", "Ann", "Hits", "/m/x", 1),
            st("/m/y/1.mp3", "One", "Bob", "Hits", "/m/y", 1),
        ]);
        assert_eq!(lib.albums.len(), 2);
    }

    #[test]
    fn untagged_track_numbers_sort_last() {
        let ctx = egui::Context::default();
        let mut lib = Library::empty_local();
        lib.merge(&ctx, vec![
            st("/m/a/z.mp3", "Zed", "Ann", "Alpha", "/m/a", 0),
            st("/m/a/1.mp3", "One", "Ann", "Alpha", "/m/a", 1),
        ]);
        let titles: Vec<&str> = lib.albums[0].tracks.iter().map(|&i| lib.tracks[i].title.as_str()).collect();
        assert_eq!(titles, ["One", "Zed"]);
    }

    #[test]
    fn removed_songs_disappear_and_can_come_back() {
        let ctx = egui::Context::default();
        let mut lib = Library::empty_local();
        lib.merge(&ctx, vec![
            st("/m/a/1.mp3", "One", "Ann", "Alpha", "/m/a", 1),
            st("/m/a/2.mp3", "Two", "Ann", "Alpha", "/m/a", 2),
            st("/m/b/1.mp3", "Solo", "Bob", "Beta", "/m/b", 1),
        ]);
        lib.remove(1);
        assert_eq!(lib.albums[0].tracks, vec![0]);
        assert!(!lib.by_title.contains(&1));
        assert_eq!(lib.tracks.len(), 3, "indices never move");
        // An album with nothing left is hidden.
        lib.remove(2);
        assert_eq!(lib.album_order(false), vec![0]);
        // The file is still known, so a rescan doesn't re-add it...
        let s = lib.merge(&ctx, vec![st("/m/a/2.mp3", "Two", "Ann", "Alpha", "/m/a", 2)]);
        assert_eq!(s.added, 0);
        // ...but it can be restored, back in its place.
        assert_eq!(lib.id_for_key("/m/a/2.mp3"), Some(1));
        lib.restore(1);
        assert_eq!(lib.albums[0].tracks, vec![0, 1]);
        assert!(lib.by_title.contains(&1));
    }

    #[test]
    fn edits_resort_and_update_the_album_artist() {
        let ctx = egui::Context::default();
        let mut lib = Library::empty_local();
        lib.merge(&ctx, vec![
            st("/m/a/1.mp3", "Bee", "Ann", "Alpha", "/m/a", 0),
            st("/m/a/2.mp3", "Cee", "Ann", "Alpha", "/m/a", 0),
        ]);
        let key = lib.tracks[1].key();
        lib.set_title(1, "Aay".into());
        assert_eq!(lib.albums[0].tracks, vec![1, 0]);
        assert_eq!(lib.by_title, vec![1, 0]);
        assert_eq!(lib.tracks[1].key(), key, "renaming keeps the identity");
        lib.set_artist(1, "Bob".into());
        assert_eq!(lib.albums[0].artist, "Various Artists");
        lib.set_artist(1, "Ann".into());
        assert_eq!(lib.albums[0].artist, "Ann");
    }

    #[test]
    fn artists_are_grouped_ignoring_case() {
        let ctx = egui::Context::default();
        let mut lib = Library::empty_local();
        lib.merge(&ctx, vec![
            st("/m/a/1.mp3", "One", "Ann", "Alpha", "/m/a", 1),
            st("/m/b/1.mp3", "Two", "ann", "Beta", "/m/b", 1),
            st("/m/c/1.mp3", "Three", "Bob", "Gamma", "/m/c", 1),
        ]);
        let artists = lib.artists();
        assert_eq!(artists.len(), 2);
        assert_eq!(artists[0].name, "Ann");
        assert_eq!(artists[0].tracks, vec![0, 1]);
        assert_eq!(artists[0].albums, vec![0, 1]);
        assert_eq!(lib.artist_tracks("ANN"), vec![0, 1]);
    }

    #[test]
    fn songs_with_several_singers_are_listed_under_each() {
        let ctx = egui::Context::default();
        let mut lib = Library::empty_local();
        lib.merge(&ctx, vec![
            st("/m/a/1.mp3", "One", "Ann, Bob", "Alpha", "/m/a", 1),
            st("/m/a/2.mp3", "Two", "Bob feat. Cy", "Alpha", "/m/a", 2),
            st("/m/a/3.mp3", "Three", "Simon & Garfunkel", "Alpha", "/m/a", 3),
        ]);
        let names: Vec<String> = lib.artists().into_iter().map(|a| a.name).collect();
        assert_eq!(names, ["Ann", "Bob", "Cy", "Simon & Garfunkel"]);
        assert_eq!(lib.artist_tracks("bob"), vec![0, 1]);
        assert_eq!(lib.artist_tracks("Ann, Bob"), vec![0], "the whole credit still works");
    }

    #[test]
    fn artist_credits_split_into_singers() {
        assert_eq!(split_artists("Aiobahn +81, ななひら, P丸様。"), ["Aiobahn +81", "ななひら", "P丸様。"]);
        assert_eq!(split_artists("YOASOBI feat. Ado; Ado"), ["YOASOBI", "Ado"]);
        assert_eq!(split_artists("A FT. B × C、D / E"), ["A", "B", "C", "D", "E"]);
        assert_eq!(split_artists("AC/DC"), ["AC/DC"]);
        assert_eq!(split_artists("Earth Wind & Fire"), ["Earth Wind & Fire"]);
        assert_eq!(split_artists("Dance With the Dead, Ann"), ["Dance With the Dead", "Ann"]);
        assert_eq!(split_artists("  "), [""]);
    }

    #[test]
    fn demo_library_is_flagged_and_keeps_its_order() {
        let lib = Library::sample();
        assert!(lib.is_demo);
        assert_eq!(lib.album_order(true), (0..lib.albums.len()).collect::<Vec<_>>());
        assert!(lib.tracks.iter().all(|t| t.path.is_none()));
    }

    #[test]
    fn local_album_order_is_alphabetical_or_newest_first() {
        let ctx = egui::Context::default();
        let mut lib = Library::empty_local();
        lib.merge(&ctx, vec![
            st("/m/b/1.mp3", "S", "Bob", "Beta", "/m/b", 1),
            st("/m/a/1.mp3", "O", "Ann", "alpha", "/m/a", 1),
        ]);
        assert_eq!(lib.album_order(false), vec![1, 0]);
        assert_eq!(lib.album_order(true), vec![1, 0]);
        lib.merge(&ctx, vec![st("/m/c/1.mp3", "C", "Cy", "Cee", "/m/c", 1)]);
        assert_eq!(lib.album_order(true), vec![2, 1, 0]);
    }
}
