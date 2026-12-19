//! Talking to yt-dlp: looking up what is behind a link, and downloading one
//! song with progress.

use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::Value;

use super::meta::{Raw, SongMeta, song_meta};
use super::tools::Tools;
use crate::state::AudioFormat;

/// One song behind a link.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    /// What to give yt-dlp to download just this song.
    pub url: String,
    /// Stable id, e.g. "Youtube:eTplxWaAD8o", for "downloaded before".
    pub source: String,
    /// Best guess at the song's name and artist (the real details come with
    /// the download).
    pub meta: SongMeta,
    pub secs: Option<u32>,
    pub thumbnail: Option<String>,
    /// Private, deleted or otherwise not downloadable.
    pub unavailable: bool,
}

/// What a link points to: one song, or a playlist / album / set.
#[derive(Clone, Debug, PartialEq)]
pub struct Lookup {
    pub title: String,
    pub is_playlist: bool,
    pub entries: Vec<Entry>,
    pub thumbnail: Option<String>,
    /// The site, e.g. "YouTube", "SoundCloud".
    pub site: String,
    /// Only the first this-many songs were fetched (a YouTube Mix never
    /// ends; huge playlists are cut).
    pub capped: Option<usize>,
}

/// Songs fetched from a YouTube Mix (they go on forever).
pub const MIX_CAP: usize = 50;
/// Songs fetched from any other playlist.
pub const PLAYLIST_CAP: usize = 1000;

/// Is this a YouTube Mix / radio (a "playlist" that never ends)? Album
/// playlists from YouTube Music (RDCLAK…) are real playlists.
pub fn is_mix(url: &str) -> bool {
    url.split(['?', '&'])
        .find_map(|p| p.strip_prefix("list="))
        .is_some_and(|l| l.starts_with("RD") && !l.starts_with("RDCLAK"))
}

/// "YoutubeTab" → "YouTube", "SoundcloudSet" → "SoundCloud".
pub fn site_name(extractor: &str) -> String {
    let lower = extractor.to_lowercase();
    for (key, name) in [
        ("youtube", "YouTube"),
        ("soundcloud", "SoundCloud"),
        ("bandcamp", "Bandcamp"),
        ("vimeo", "Vimeo"),
        ("niconico", "Niconico"),
        ("bilibili", "Bilibili"),
        ("tiktok", "TikTok"),
        ("twitter", "X / Twitter"),
        ("mixcloud", "Mixcloud"),
        ("audiomack", "Audiomack"),
        ("generic", "Web"),
    ] {
        if lower.starts_with(key) {
            return name.to_owned();
        }
    }
    let mut s = extractor.to_owned();
    for suffix in ["Tab", "Playlist", "Set", "Album", "User", "Channel"] {
        if s.len() > suffix.len() && s.ends_with(suffix) {
            s.truncate(s.len() - suffix.len());
            break;
        }
    }
    s
}

/// Download progress of one song.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Progress {
    pub done: u64,
    pub total: Option<u64>,
    /// Bytes per second.
    pub speed: Option<f64>,
    /// Seconds left.
    pub eta: Option<u32>,
}

impl Progress {
    pub fn fraction(&self) -> Option<f32> {
        self.total.filter(|&t| t > 0).map(|t| (self.done as f32 / t as f32).clamp(0.0, 1.0))
    }
}

/// What yt-dlp is doing right now.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Phase {
    Starting,
    Downloading(Progress),
    /// Turning it into M4A / MP3.
    Converting,
    /// The last try failed; waiting, then try number `attempt` of `of`.
    Retrying { attempt: u32, of: u32 },
}

/// The files of one finished download, still in its work folder.
pub struct Downloaded {
    pub audio: PathBuf,
    pub thumbnail: Option<PathBuf>,
    pub info: Value,
}

const PROGRESS_TAG: &str = "[finale]";

/// A yt-dlp command with our usual options.
pub fn command(tools: &Tools) -> Option<Command> {
    let exe = tools.yt_dlp.as_ref()?;
    let mut c = Command::new(exe);
    c.env("PYTHONIOENCODING", "utf-8")
        .env("PYTHONUTF8", "1")
        .arg("--ignore-config")
        .stdin(Stdio::null());
    if let Some(js) = &tools.js_runtime {
        c.args(["--js-runtimes", js]);
    }
    hide_console(&mut c);
    Some(c)
}

/// Don't flash a console window for each yt-dlp run (the app has none).
pub fn hide_console(c: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        c.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(not(windows))]
    let _ = c;
}

/// The command line, for the debug log.
fn describe(c: &Command) -> String {
    let mut s = c.get_program().to_string_lossy().into_owned();
    for a in c.get_args() {
        let a = a.to_string_lossy();
        if a.contains(' ') { s.push_str(&format!(" \"{a}\"")) } else { s.push(' '); s.push_str(&a) }
    }
    s
}

/// Does this YouTube link point at a video inside a playlist?
pub fn video_in_playlist(url: &str) -> bool {
    let u = url.to_lowercase();
    (u.contains("youtube.com/watch") || u.contains("youtu.be/") || u.contains("music.youtube.com/watch"))
        && u.contains("list=")
}

/// Ask yt-dlp what `url` is. `whole_playlist` picks for links that are both a
/// video and a playlist. Blocking: run it on a background thread.
pub fn lookup(tools: &Tools, url: &str, whole_playlist: Option<bool>) -> Result<Lookup, String> {
    let mut c = command(tools).ok_or("yt-dlp isn't installed")?;
    let cap = if is_mix(url) { MIX_CAP } else { PLAYLIST_CAP };
    c.args(["-J", "--flat-playlist", "--no-warnings", "--playlist-end", &cap.to_string()]);
    match whole_playlist {
        Some(true) => c.arg("--yes-playlist"),
        Some(false) => c.arg("--no-playlist"),
        None => &mut c,
    };
    c.arg("--").arg(url);
    log::debug!("Running {}", describe(&c));
    let started = std::time::Instant::now();
    let out = c.output().map_err(|e| format!("Couldn't start yt-dlp: {e}"))?;
    log::debug!("yt-dlp look-up finished in {:.1} s ({})", started.elapsed().as_secs_f32(), out.status);
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        log::warn!("yt-dlp look-up failed: {}", err.trim());
        return Err(friendly_error(&err));
    }
    let json: Value = serde_json::from_slice(&out.stdout).map_err(|_| "yt-dlp gave an answer Finale couldn't read".to_owned())?;
    let mut l = parse_lookup(&json, url)?;
    if l.is_playlist && l.entries.len() >= cap {
        l.capped = Some(cap);
    }
    Ok(l)
}

fn s<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
    v.get(key).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty())
}

fn secs(v: &Value) -> Option<u32> {
    v.get("duration").and_then(Value::as_f64).filter(|d| *d > 0.0).map(|d| d.round() as u32)
}

/// The biggest thumbnail in a yt-dlp "thumbnails" list, or "thumbnail".
fn best_thumbnail(v: &Value) -> Option<String> {
    if let Some(list) = v.get("thumbnails").and_then(Value::as_array) {
        let best = list
            .iter()
            .filter_map(|t| Some((s(t, "url")?, t.get("width").and_then(Value::as_u64).unwrap_or(0))))
            .max_by_key(|&(_, w)| w);
        if let Some((url, _)) = best {
            return Some(url.to_owned());
        }
    }
    s(v, "thumbnail").map(str::to_owned)
}

/// The song details yt-dlp gives for one video / track.
pub fn raw_of(v: &Value) -> Raw<'_> {
    Raw {
        title: s(v, "title").unwrap_or(""),
        track: s(v, "track"),
        artist: s(v, "artist").or_else(|| s(v, "creator")),
        album: s(v, "album"),
        uploader: s(v, "uploader").or_else(|| s(v, "channel")),
    }
}

fn entry_of(v: &Value, fallback_url: &str, site: &str) -> Entry {
    let url = s(v, "webpage_url").or_else(|| s(v, "url")).or_else(|| s(v, "original_url")).unwrap_or(fallback_url).to_owned();
    let ie = s(v, "extractor_key").or_else(|| s(v, "ie_key")).unwrap_or(site);
    let source = match s(v, "id") {
        Some(id) => format!("{ie}:{id}"),
        None => url.clone(),
    };
    let title = s(v, "title").unwrap_or("");
    let unavailable = title.is_empty()
        || matches!(title, "[Private video]" | "[Deleted video]" | "[Unavailable video]")
        || v.get("availability").and_then(Value::as_str).is_some_and(|a| a == "private" || a == "needs_auth");
    Entry {
        url,
        source,
        meta: song_meta(&raw_of(v)),
        secs: secs(v),
        thumbnail: best_thumbnail(v),
        unavailable,
    }
}

/// Make a [`Lookup`] from yt-dlp's `-J --flat-playlist` answer.
pub fn parse_lookup(v: &Value, url: &str) -> Result<Lookup, String> {
    let raw_site = s(v, "extractor_key").or_else(|| s(v, "ie_key")).unwrap_or("Web");
    let site = site_name(raw_site);
    let is_playlist = s(v, "_type") == Some("playlist");
    if !is_playlist {
        let e = entry_of(v, url, raw_site);
        return Ok(Lookup {
            title: e.meta.title.clone(),
            is_playlist: false,
            thumbnail: e.thumbnail.clone(),
            entries: vec![e],
            site,
            capped: None,
        });
    }
    let entries: Vec<Entry> = v
        .get("entries")
        .and_then(Value::as_array)
        .map(|list| list.iter().filter(|e| e.is_object()).map(|e| entry_of(e, url, raw_site)).collect())
        .unwrap_or_default();
    if entries.is_empty() {
        return Err("That playlist looks empty".to_owned());
    }
    let thumbnail = best_thumbnail(v).or_else(|| entries.iter().find_map(|e| e.thumbnail.clone()));
    Ok(Lookup {
        title: s(v, "title").unwrap_or("Playlist").to_owned(),
        is_playlist: true,
        entries,
        thumbnail,
        site,
        capped: None,
    })
}

/// Read one of our progress lines: "[finale] done/total/estimate/speed/eta".
pub fn parse_progress(line: &str) -> Option<Progress> {
    let rest = line.trim().strip_prefix(PROGRESS_TAG)?.trim();
    let f: Vec<&str> = rest.split('/').collect();
    if f.len() != 5 {
        return None;
    }
    let num = |s: &str| s.trim().parse::<f64>().ok().filter(|v| v.is_finite() && *v >= 0.0);
    let done = num(f[0])? as u64;
    let total = num(f[1]).or_else(|| num(f[2])).map(|t| t as u64);
    Some(Progress { done, total, speed: num(f[3]), eta: num(f[4]).map(|e| e as u32) })
}

/// Turn yt-dlp's error output into one short sentence for people.
pub fn friendly_error(stderr: &str) -> String {
    let lower = stderr.to_lowercase();
    let has = |s: &str| lower.contains(s);
    let msg = if has("is not a valid url") || has("unsupported url") {
        "Finale can't download from this link."
    } else if has("private video") {
        "This video is private."
    } else if has("confirm your age") || has("age-restricted") {
        "This video needs a signed-in account (age check)."
    } else if has("not a bot") {
        "YouTube asked for a sign-in check. Try again later, or update the downloader."
    } else if has("video unavailable") || has("not available") || has("has been removed") {
        "This song or video isn't available."
    } else if has("http error 403") || has("forbidden") {
        "The site refused the download. Updating the downloader often fixes this."
    } else if has("http error 404") {
        "Nothing was found at this link."
    } else if has("requested format is not available") || has("no video formats") {
        "No audio could be found at this link."
    } else if has("ffmpeg") && (has("not found") || has("not installed")) {
        "ffmpeg is missing. Get the download tools again."
    } else if has("getaddrinfo") || has("unable to download webpage") || has("timed out") || has("connection") {
        "Couldn't reach the site. Check your internet connection."
    } else {
        // The last error line, without yt-dlp's prefixes.
        let line = stderr
            .lines()
            .rev()
            .find(|l| l.contains("ERROR"))
            .or_else(|| stderr.lines().rev().find(|l| !l.trim().is_empty()))
            .unwrap_or("Something went wrong.");
        let mut line = line.trim().trim_start_matches("ERROR:").trim();
        // "[youtube] abc123: Message" → "Message".
        if line.starts_with('[')
            && let Some(i) = line.find("] ")
        {
            line = &line[i + 2..];
        }
        if let Some(i) = line.find(": ")
            && !line[..i].contains(' ')
        {
            line = &line[i + 2..];
        }
        let mut text: String = line.chars().take(160).collect();
        if text.is_empty() {
            text = "Something went wrong.".to_owned();
        }
        return text;
    };
    msg.to_owned()
}

/// Download `url` as audio into `work` (an empty folder), reporting progress.
/// Stops early once `cancelled` says so. Blocking.
pub fn download(
    tools: &Tools,
    url: &str,
    format: AudioFormat,
    work: &Path,
    cancelled: &dyn Fn() -> bool,
    running: &Arc<Mutex<Option<Child>>>,
    mut on_phase: impl FnMut(Phase),
) -> Result<Downloaded, String> {
    let mut c = command(tools).ok_or("yt-dlp isn't installed")?;
    let ffmpeg = tools.ffmpeg_dir.as_ref().ok_or("ffmpeg isn't installed")?;
    let template = format!(
        "download:{PROGRESS_TAG} %(progress.downloaded_bytes)s/%(progress.total_bytes)s/%(progress.total_bytes_estimate)s/%(progress.speed)s/%(progress.eta)s"
    );
    c.args(["--no-playlist", "--newline", "--no-mtime", "--no-warnings"])
        // For M4A, take YouTube's AAC stream as it is (no re-encoding) when there is one.
        .args(["-f", format.source_formats(), "-x", "--audio-format", format.ext(), "--audio-quality", "0"])
        .arg("--ffmpeg-location")
        .arg(ffmpeg)
        .args(["--write-thumbnail", "--write-info-json", "--no-write-playlist-metafiles"])
        .args(["--progress-template", &template])
        .arg("-o")
        .arg(work.join("media.%(ext)s"))
        .arg("--")
        .arg(url)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    log::debug!("Running {}", describe(&c));
    let mut child = c.spawn().map_err(|e| format!("Couldn't start yt-dlp: {e}"))?;
    let (tx, rx) = mpsc::channel::<(bool, String)>();
    let readers = [
        child.stdout.take().map(|o| reader(o, false, tx.clone())),
        child.stderr.take().map(|e| reader(e, true, tx.clone())),
    ];
    drop(tx);
    *running.lock().unwrap_or_else(|e| e.into_inner()) = Some(child);

    let mut errors = String::new();
    on_phase(Phase::Starting);
    loop {
        if cancelled() {
            if let Some(ch) = running.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
                let _ = ch.kill();
            }
        }
        match rx.recv_timeout(Duration::from_millis(150)) {
            Ok((is_err, line)) => {
                if parse_progress(&line).is_none() {
                    log::debug!(target: "finale::ytdlp", "{}{line}", if is_err { "! " } else { "" });
                } else {
                    log::trace!(target: "finale::ytdlp", "{line}");
                }
                if let Some(p) = parse_progress(&line) {
                    on_phase(Phase::Downloading(p));
                } else if line.starts_with("[ExtractAudio]") || line.starts_with("[Fixup") {
                    on_phase(Phase::Converting);
                } else if is_err || line.starts_with("ERROR") {
                    errors.push_str(&line);
                    errors.push('\n');
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
    for r in readers.into_iter().flatten() {
        let _ = r.join();
    }
    let status = running.lock().unwrap_or_else(|e| e.into_inner()).take().map(|mut ch| ch.wait());
    if cancelled() {
        return Err("Cancelled".to_owned());
    }
    match status {
        Some(Ok(st)) if st.success() => {}
        _ => return Err(friendly_error(&errors)),
    }
    collect(work)
}

fn reader(stream: impl Read + Send + 'static, is_err: bool, tx: mpsc::Sender<(bool, String)>) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || {
        let mut r = BufReader::new(stream);
        let mut buf = Vec::new();
        loop {
            buf.clear();
            match r.read_until(b'\n', &mut buf) {
                Ok(0) | Err(_) => break,
                Ok(_) => {
                    let line = String::from_utf8_lossy(&buf).trim_end().to_owned();
                    if tx.send((is_err, line)).is_err() {
                        break;
                    }
                }
            }
        }
    })
}

/// Find the audio file, thumbnail and details yt-dlp left in `work`.
pub fn collect(work: &Path) -> Result<Downloaded, String> {
    let mut audio = None;
    let mut thumbnail = None;
    let mut info = None;
    for e in std::fs::read_dir(work).map_err(|e| e.to_string())?.flatten() {
        let p = e.path();
        let name = p.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
        let ext = p.extension().map(|x| x.to_string_lossy().to_lowercase()).unwrap_or_default();
        if name.ends_with(".info.json") {
            info = std::fs::read(&p).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok());
        } else if matches!(ext.as_str(), "jpg" | "jpeg" | "png" | "webp") {
            thumbnail = Some(p);
        } else if matches!(ext.as_str(), "m4a" | "mp3" | "ogg" | "opus" | "flac" | "wav") {
            audio = Some(p);
        }
    }
    Ok(Downloaded {
        audio: audio.ok_or("The download finished but no audio file was made.")?,
        thumbnail,
        info: info.unwrap_or(Value::Null),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_a_single_video() {
        let v: Value = serde_json::from_str(
            r#"{"id":"eTplxWaAD8o","title":"Artist - Song (Official Video)","uploader":"Artist",
                "extractor_key":"Youtube","webpage_url":"https://www.youtube.com/watch?v=eTplxWaAD8o",
                "duration":215.4,"thumbnails":[{"url":"small.jpg","width":120},{"url":"big.jpg","width":1280},{"url":"nowidth.webp"}]}"#,
        )
        .unwrap();
        let l = parse_lookup(&v, "https://youtu.be/eTplxWaAD8o").unwrap();
        assert!(!l.is_playlist);
        assert_eq!(l.site, "YouTube");
        let e = &l.entries[0];
        assert_eq!(e.source, "Youtube:eTplxWaAD8o");
        assert_eq!(e.url, "https://www.youtube.com/watch?v=eTplxWaAD8o");
        assert_eq!((e.meta.artist.as_str(), e.meta.title.as_str()), ("Artist", "Song"));
        assert_eq!(e.secs, Some(215));
        assert_eq!(e.thumbnail.as_deref(), Some("big.jpg"));
        assert!(!e.unavailable);
    }

    #[test]
    fn reads_a_flat_playlist() {
        let v: Value = serde_json::from_str(
            r#"{"_type":"playlist","title":"My Mix","extractor_key":"YoutubeTab","entries":[
                {"_type":"url","ie_key":"Youtube","id":"a1","url":"https://www.youtube.com/watch?v=a1","title":"X - One","duration":200,"channel":"X"},
                {"_type":"url","ie_key":"Youtube","id":"b2","url":"https://www.youtube.com/watch?v=b2","title":"[Private video]"},
                null,
                {"_type":"url","ie_key":"Youtube","id":"c3","url":"https://www.youtube.com/watch?v=c3","title":"Two","channel":"Y - Topic"}
            ]}"#,
        )
        .unwrap();
        let l = parse_lookup(&v, "u").unwrap();
        assert!(l.is_playlist);
        assert_eq!(l.title, "My Mix");
        assert_eq!(l.entries.len(), 3);
        assert_eq!(l.entries[0].source, "Youtube:a1");
        assert_eq!(l.entries[0].meta.title, "One");
        assert!(l.entries[1].unavailable);
        assert_eq!((l.entries[2].meta.artist.as_str(), l.entries[2].meta.title.as_str()), ("Y", "Two"));
        let empty: Value = serde_json::from_str(r#"{"_type":"playlist","entries":[]}"#).unwrap();
        assert!(parse_lookup(&empty, "u").is_err());
    }

    #[test]
    fn reads_progress_lines() {
        let p = parse_progress("[finale] 1048576/4194304/NA/524288.5/6").unwrap();
        assert_eq!(p.done, 1_048_576);
        assert_eq!(p.total, Some(4_194_304));
        assert_eq!(p.eta, Some(6));
        assert!((p.fraction().unwrap() - 0.25).abs() < 1e-6);
        // Only an estimate of the size; speed unknown.
        let p = parse_progress("[finale] 100/NA/400.0/NA/NA").unwrap();
        assert_eq!((p.total, p.speed, p.eta), (Some(400), None, None));
        assert!(parse_progress("[download] 10% of 4MiB").is_none());
        assert!(parse_progress("[finale] garbage").is_none());
    }

    #[test]
    fn errors_read_like_sentences() {
        assert_eq!(friendly_error("ERROR: [youtube] abc: Private video. Sign in if you've been granted access"), "This video is private.");
        assert_eq!(friendly_error("ERROR: Unsupported URL: https://example.com/"), "Finale can't download from this link.");
        assert_eq!(
            friendly_error("WARNING: x\nERROR: [generic] something odd: The thing broke"),
            "something odd: The thing broke"
        );
        assert_eq!(friendly_error(""), "Something went wrong.");
    }

    #[test]
    fn mixes_and_site_names() {
        assert!(is_mix("https://www.youtube.com/watch?v=eTplxWaAD8o&list=RDeTplxWaAD8o"));
        assert!(!is_mix("https://music.youtube.com/playlist?list=RDCLAK5uy_abc"));
        assert!(!is_mix("https://www.youtube.com/playlist?list=PL123"));
        assert_eq!(site_name("YoutubeTab"), "YouTube");
        assert_eq!(site_name("SoundcloudSet"), "SoundCloud");
        assert_eq!(site_name("BandcampAlbum"), "Bandcamp");
        assert_eq!(site_name("FooBarPlaylist"), "FooBar");
    }

    #[test]
    fn spots_videos_inside_playlists() {
        assert!(video_in_playlist("https://www.youtube.com/watch?v=abc&list=PL123"));
        assert!(video_in_playlist("https://youtu.be/abc?list=PL1"));
        assert!(!video_in_playlist("https://youtu.be/eTplxWaAD8o?si=-dqlsZCTXZNWtr7B"));
        assert!(!video_in_playlist("https://www.youtube.com/playlist?list=PL123"));
    }
}
