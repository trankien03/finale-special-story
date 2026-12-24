//! Lyrics: found next to the song (a `.lrc` file with the same name), in its
//! tags, or online at LRCLIB (lrclib.net, a free, open lyrics database).
//! Time-synced lyrics (LRC) drive the karaoke display: the line being sung
//! fills in as it goes, word by word when the file has word timings.
//!
//! Online lookups send only the song's title and first artist (its length is
//! compared here, to pick the right version), happen only while lyrics are
//! on screen, can be turned off in Settings, and are kept in the cache
//! folder so each song is looked up once.

use std::path::{Path, PathBuf};

use lofty::prelude::*;
use lofty::tag::ItemKey;

/// One lyric line.
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    /// When it starts, in seconds (0 for lyrics without timing).
    pub time: f32,
    pub text: String,
    /// Word timings, when the file has them ("<00:12.30>word").
    pub words: Vec<(f32, String)>,
}

/// Where lyrics came from.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Source {
    /// A `.lrc` file next to the song.
    File,
    /// The song's own tags.
    Tags,
    /// lrclib.net.
    Online,
}

impl Source {
    pub fn label(self) -> &'static str {
        match self {
            Source::File => "from the .lrc file next to the song",
            Source::Tags => "from the song file",
            Source::Online => "from LRCLIB (lrclib.net)",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Lyrics {
    pub lines: Vec<Line>,
    /// The lines have times (karaoke works).
    pub synced: bool,
    pub source: Source,
}

/// "[01:02.34]" / "<01:02.34>" → seconds.
fn parse_stamp(s: &str) -> Option<f32> {
    let (m, rest) = s.split_once(':')?;
    let m: f32 = m.trim().parse().ok()?;
    let rest = rest.replace(':', ".");
    let secs: f32 = rest.trim().parse().ok()?;
    (m >= 0.0 && secs >= 0.0).then_some(m * 60.0 + secs)
}

/// Read LRC text. Lines without a time are dropped when others have one;
/// lyrics with no times at all become plain lines.
pub fn parse(text: &str, source: Source) -> Option<Lyrics> {
    let mut offset = 0.0f32;
    let mut timed: Vec<Line> = Vec::new();
    let mut plain: Vec<Line> = Vec::new();
    for raw in text.lines() {
        let mut rest = raw.trim();
        let mut times = Vec::new();
        while let Some(body) = rest.strip_prefix('[') {
            let Some(end) = body.find(']') else { break };
            let tag = &body[..end];
            if let Some(t) = parse_stamp(tag) {
                times.push(t);
            } else if let Some(v) = tag.strip_prefix("offset:") {
                // Milliseconds; positive means the lyrics come sooner.
                offset = v.trim().parse::<f32>().unwrap_or(0.0) / 1000.0;
            }
            rest = body[end + 1..].trim_start();
        }
        // Word timings: "<00:01.00>Hel<00:01.40>lo".
        let mut words = Vec::new();
        let mut text_out = String::new();
        let mut r = rest;
        while let Some(i) = r.find('<') {
            let before = &r[..i];
            if !before.is_empty() {
                if let Some(last) = words.last_mut() {
                    let (_, w): &mut (f32, String) = last;
                    w.push_str(before);
                }
                text_out.push_str(before);
            }
            let Some(j) = r[i..].find('>') else {
                text_out.push_str(&r[i..]);
                r = "";
                break;
            };
            match parse_stamp(&r[i + 1..i + j]) {
                Some(t) => words.push((t, String::new())),
                None => text_out.push_str(&r[i..i + j + 1]),
            }
            r = &r[i + j + 1..];
        }
        if let Some(last) = words.last_mut() {
            last.1.push_str(r);
        }
        text_out.push_str(r);
        let text_line = text_out.trim().to_owned();
        words.retain(|(_, w)| !w.is_empty());
        if times.is_empty() {
            if !text_line.is_empty() {
                plain.push(Line { time: 0.0, text: text_line, words: Vec::new() });
            }
        } else {
            for t in times {
                timed.push(Line { time: (t - offset).max(0.0), text: text_line.clone(), words: words.clone() });
            }
        }
    }
    if !timed.is_empty() {
        timed.sort_by(|a, b| a.time.total_cmp(&b.time));
        for l in &mut timed {
            for w in &mut l.words {
                w.0 = (w.0 - offset).max(0.0);
            }
        }
        return Some(Lyrics { lines: timed, synced: true, source });
    }
    (!plain.is_empty()).then_some(Lyrics { lines: plain, synced: false, source })
}

impl Lyrics {
    /// The line being sung at `t` seconds (none before the first line).
    pub fn current(&self, t: f32) -> Option<usize> {
        if !self.synced {
            return None;
        }
        let i = self.lines.partition_point(|l| l.time <= t);
        i.checked_sub(1)
    }

    /// How far through line `i` the singing is at `t` (0..1), for the
    /// karaoke fill: by word timings, or spread over the line's time.
    pub fn progress(&self, i: usize, t: f32) -> f32 {
        let Some(line) = self.lines.get(i) else { return 0.0 };
        let next = self.lines.get(i + 1).map(|l| l.time);
        if line.words.len() > 1 {
            let total: usize = line.words.iter().map(|(_, w)| w.chars().count()).sum::<usize>().max(1);
            let mut done = 0usize;
            for (k, (wt, w)) in line.words.iter().enumerate() {
                let n = w.chars().count();
                let end = line.words.get(k + 1).map(|x| x.0).or(next).unwrap_or(wt + 1.0);
                if t < *wt {
                    break;
                }
                if t < end {
                    let f = ((t - wt) / (end - wt).max(0.05)).clamp(0.0, 1.0);
                    return (done as f32 + f * n as f32) / total as f32;
                }
                done += n;
            }
            return (done as f32 / total as f32).clamp(0.0, 1.0);
        }
        // About as long as it takes to sing it, but not past the next line.
        let chars = line.text.chars().count() as f32;
        let natural = (0.6 + chars * 0.09).clamp(1.0, 6.0);
        let span = next.map_or(natural, |n| (n - line.time).min(natural.max((n - line.time) * 0.8))).max(0.3);
        ((t - line.time) / span).clamp(0.0, 1.0)
    }
}

// ---- Finding lyrics -------------------------------------------------------------------

/// What the lookup needs to know about the song.
#[derive(Clone, Debug)]
pub struct Query {
    pub path: Option<PathBuf>,
    pub title: String,
    pub artist: String,
    pub secs: u32,
}

/// A `.lrc` file next to the song, or lyrics in its tags.
pub fn find_local(path: &Path) -> Option<Lyrics> {
    let lrc = path.with_extension("lrc");
    if let Ok(text) = std::fs::read_to_string(&lrc) {
        if let Some(l) = parse(&text, Source::File) {
            return Some(l);
        }
    }
    let tagged = lofty::read_from_path(path).ok()?;
    let text = tagged.tags().iter().find_map(|t| t.get_string(ItemKey::Lyrics).map(str::to_owned))?;
    parse(&text, Source::Tags)
}

fn cache_file(q: &Query) -> Option<PathBuf> {
    let key = format!("{}|{}|{}", q.artist.to_lowercase(), q.title.to_lowercase(), q.secs);
    crate::scan::cache_dir().map(|d| d.join("lyrics").join(format!("{:08x}.lrc", crate::data::fnv1a(&key))))
}

/// Forget the cached online lookup for a song ("Search again").
pub fn forget(q: &Query) {
    if let Some(c) = cache_file(q) {
        let _ = std::fs::remove_file(c);
    }
}

/// The title without what lyric sites don't have: "(Cover)", "(feat. X)", "[Remix]"...
fn search_title(title: &str) -> String {
    let mut out = String::new();
    let mut depth = 0;
    for c in title.chars() {
        match c {
            '(' | '[' | '【' | '（' => depth += 1,
            ')' | ']' | '】' | '）' => depth = (depth - 1).max(0),
            _ if depth == 0 => out.push(c),
            _ => {}
        }
    }
    let out = out.trim().to_owned();
    if out.is_empty() { title.trim().to_owned() } else { out }
}

/// Look the song up on LRCLIB. `Ok(None)` when it has no lyrics for it.
fn fetch_online(q: &Query) -> Result<Option<String>, String> {
    let agent = crate::download::tools::agent();
    let title = search_title(&q.title);
    let artist = crate::data::split_artists(&q.artist).into_iter().next().unwrap_or_default();
    let mut tries: Vec<Vec<(&str, String)>> = vec![vec![("track_name", title.clone()), ("artist_name", artist.clone())]];
    // Covers and re-uploads: the title alone.
    tries.push(vec![("track_name", title.clone())]);
    for params in tries {
        let mut req = agent
            .get("https://lrclib.net/api/search")
            .header("User-Agent", concat!("Finale music player ", env!("CARGO_PKG_VERSION")));
        for (k, v) in &params {
            req = req.query(*k, v);
        }
        log::debug!("LRCLIB search: {params:?}");
        let mut resp = req.call().map_err(|e| format!("Couldn't reach LRCLIB: {e}"))?;
        let body = resp.body_mut().with_config().limit(4 * 1024 * 1024).read_to_vec().map_err(|e| e.to_string())?;
        let found: serde_json::Value = serde_json::from_slice(&body).map_err(|e| e.to_string())?;
        if let Some(text) = best_match(&found, q.secs) {
            return Ok(Some(text));
        }
    }
    Ok(None)
}

/// From LRCLIB's search results: the closest in length (within 4 s, or any
/// when the length is unknown), synced lyrics first.
fn best_match(results: &serde_json::Value, secs: u32) -> Option<String> {
    let list = results.as_array()?;
    let mut best: Option<(u32, bool, String)> = None;
    for r in list {
        let dur = r.get("duration").and_then(|d| d.as_f64()).unwrap_or(0.0);
        let diff = if secs == 0 || dur <= 0.0 { 0 } else { (dur - secs as f64).abs().round() as u32 };
        if diff > 4 {
            continue;
        }
        let synced = r.get("syncedLyrics").and_then(|s| s.as_str()).filter(|s| !s.trim().is_empty());
        let plain = r.get("plainLyrics").and_then(|s| s.as_str()).filter(|s| !s.trim().is_empty());
        let Some(text) = synced.or(plain) else { continue };
        let candidate = (diff, synced.is_some(), text.to_owned());
        let better = match &best {
            None => true,
            Some((d, s, _)) => (candidate.1 && !*s) || (candidate.1 == *s && candidate.0 < *d),
        };
        if better {
            best = Some(candidate);
        }
    }
    best.map(|(_, _, t)| t)
}

/// Find lyrics for a song: next to it, in its tags, in the cache, then
/// online (if allowed). Blocking: run it on a background thread.
pub fn find(q: &Query, online: bool) -> Result<Option<Lyrics>, String> {
    if let Some(path) = &q.path
        && let Some(l) = find_local(path)
    {
        log::info!("Lyrics for \u{201C}{}\u{201D} {}", q.title, l.source.label());
        return Ok(Some(l));
    }
    let cache = cache_file(q);
    if let Some(c) = &cache
        && let Ok(text) = std::fs::read_to_string(c)
    {
        // An empty cache file means "LRCLIB has none".
        return Ok(parse(&text, Source::Online));
    }
    if !online {
        return Ok(None);
    }
    let found = fetch_online(q)?;
    if let Some(c) = &cache {
        if let Some(dir) = c.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::write(c, found.as_deref().unwrap_or(""));
    }
    log::info!("Lyrics for \u{201C}{}\u{201D}: {}", q.title, if found.is_some() { "found on LRCLIB" } else { "none on LRCLIB" });
    Ok(found.and_then(|t| parse(&t, Source::Online)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_lrc_with_offsets_repeats_and_word_times() {
        let text = "[ar:Someone]\n[offset:+500]\n[00:01.00]First\n[00:05.50][00:20.00]Chorus\n\n[00:10.00]<00:10.00>Wo<00:10.50>rds <00:11.00>here\n";
        let l = parse(text, Source::File).unwrap();
        assert!(l.synced);
        let times: Vec<f32> = l.lines.iter().map(|x| x.time).collect();
        assert_eq!(times, [0.5, 5.0, 9.5, 19.5]);
        assert_eq!(l.lines[1].text, "Chorus");
        assert_eq!(l.lines[3].text, "Chorus");
        assert_eq!(l.lines[2].text, "Words here");
        assert_eq!(l.lines[2].words.len(), 3);
        assert_eq!(l.lines[2].words[0], (9.5, "Wo".to_owned()));
    }

    #[test]
    fn plain_text_is_unsynced() {
        let l = parse("Line one\nLine two\n", Source::Tags).unwrap();
        assert!(!l.synced);
        assert_eq!(l.lines.len(), 2);
        assert_eq!(l.current(3.0), None);
        assert!(parse("\n  \n", Source::Tags).is_none());
    }

    #[test]
    fn finds_the_line_and_how_far_into_it() {
        let l = parse("[00:02.00]Hello there\n[00:06.00]Next line", Source::Online).unwrap();
        assert_eq!(l.current(1.0), None);
        assert_eq!(l.current(2.0), Some(0));
        assert_eq!(l.current(7.0), Some(1));
        assert_eq!(l.progress(0, 2.0), 0.0);
        let mid = l.progress(0, 2.8);
        assert!(mid > 0.2 && mid < 0.9, "{mid}");
        assert_eq!(l.progress(0, 5.9), 1.0);
        // Word timings fill word by word.
        let w = parse("[00:00.00]<00:00.00>aa<00:01.00>bb\n[00:02.00]x", Source::File).unwrap();
        assert!((w.progress(0, 0.5) - 0.25).abs() < 0.01);
        assert!((w.progress(0, 1.5) - 0.75).abs() < 0.01);
    }

    #[test]
    fn picks_the_closest_synced_result() {
        let results: serde_json::Value = serde_json::from_str(
            r#"[{"duration": 200, "plainLyrics": "plain near", "syncedLyrics": null},
                {"duration": 203, "plainLyrics": "p", "syncedLyrics": "[00:01.00]synced"},
                {"duration": 250, "plainLyrics": "p", "syncedLyrics": "[00:01.00]too long"}]"#,
        )
        .unwrap();
        assert_eq!(best_match(&results, 201).as_deref(), Some("[00:01.00]synced"));
        assert_eq!(best_match(&results, 400), None);
    }

    #[test]
    fn search_titles_drop_brackets() {
        assert_eq!(search_title("アイドル (Cover)"), "アイドル");
        assert_eq!(search_title("Song [Remix] (feat. X)"), "Song");
        assert_eq!(search_title("(Intro)"), "(Intro)");
    }

    #[test]
    fn a_lrc_next_to_the_song_wins() {
        let dir = std::env::temp_dir().join(format!("finale-lyrics-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let song = dir.join("song.wav");
        crate::testutil::write_wav(&song, 0.2, 8000);
        std::fs::write(dir.join("song.lrc"), "[00:00.50]From the file").unwrap();
        let l = find_local(&song).unwrap();
        assert_eq!((l.source, l.lines[0].text.as_str()), (Source::File, "From the file"));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
