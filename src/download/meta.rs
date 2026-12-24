//! Turning what a site says about a video or track into a clean song title,
//! artist and file name, and spotting songs you already have.

/// Title, artist and album for a downloaded song.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct SongMeta {
    pub title: String,
    pub artist: String,
    pub album: Option<String>,
}

/// What the site told us (only the parts we use).
#[derive(Clone, Debug, Default)]
pub struct Raw<'a> {
    /// The video / upload title, e.g. "YOASOBI「アイドル」Official Music Video".
    pub title: &'a str,
    /// Proper music details, when the site has them (YouTube Music, "Topic" channels).
    pub track: Option<&'a str>,
    pub artist: Option<&'a str>,
    pub album: Option<&'a str>,
    /// Channel / uploader name.
    pub uploader: Option<&'a str>,
}

pub const UNKNOWN_ARTIST: &str = "Unknown Artist";

/// Words that mark a bracketed part (or a " | " part) as noise, not part of
/// the song name: "(Official Video)", "[MV]", "(Lyrics)", ...
const JUNK: &[&str] = &[
    "official", "video", "audio", "lyric", "lyrics", "mv", "m/v", "pv", "visualizer", "visualiser", "hd", "hq",
    "4k", "1080p", "720p", "vietsub", "engsub", "subbed", "subs", "musicvideo",
];

fn non_empty(s: Option<&str>) -> Option<&str> {
    s.map(str::trim).filter(|s| !s.is_empty())
}

/// The best title / artist / album we can make from `r`. Several singers
/// become "A, B, C": the main artists ("A, B", "A × B", "A & B"), then
/// featured ones ("feat. C", "ft. C", "with C"). A cover is credited to
/// whoever sings it ("cover by D", or the channel), with " (Cover)" added
/// to the title.
pub fn song_meta(r: &Raw) -> SongMeta {
    let uploader = non_empty(r.uploader).map(clean_uploader).filter(|s| !s.is_empty());
    let album = non_empty(r.album).map(str::to_owned);
    let fallback = || non_empty(r.artist).map(str::to_owned).or(uploader.clone());

    if let Some(track) = non_empty(r.track) {
        let (title, credits) = take_credits(track);
        let artist = credit(fallback(), &credits, uploader.as_deref());
        return SongMeta { title: credits.titled(&title), artist, album };
    }

    let cleaned = strip_junk(r.title);
    let cleaned = if cleaned.is_empty() { r.title.trim().to_owned() } else { cleaned };
    let (cleaned, credits) = take_credits(&cleaned);
    // "Song / Singer【歌ってみた】": for a cover the right side is who sings.
    let split = match (credits.cover.is_some(), cleaned.find(" / ").or_else(|| cleaned.find('／'))) {
        (true, Some(i)) if !cleaned.contains(" - ") => {
            let sep = if cleaned[i..].starts_with(" / ") { 3 } else { '／'.len_utf8() };
            let (title, singer) = (cleaned[..i].trim(), cleaned[i + sep..].trim());
            (!title.is_empty() && !singer.is_empty()).then(|| (singer.to_owned(), title.to_owned()))
        }
        _ => split_artist_title(&cleaned, uploader.as_deref()),
    };
    let (main, title) = match split {
        Some((artist, title)) => (Some(artist), title),
        None => (fallback(), cleaned),
    };
    let artist = credit(main, &credits, uploader.as_deref());
    SongMeta { title: credits.titled(&unquote(&title)), artist, album }
}

/// Featured singers and covers read out of a title.
#[derive(Default, Debug, PartialEq)]
struct Credits {
    featured: Vec<String>,
    /// It's a cover; by whom, when the title says.
    cover: Option<Option<String>>,
}

impl Credits {
    fn titled(&self, title: &str) -> String {
        let title = title.trim();
        if self.cover.is_some() && !title.to_lowercase().contains("cover") { format!("{title} (Cover)") } else { title.to_owned() }
    }
}

/// What a bracketed part ("feat. X", "Cover by Y", "歌ってみた", "prod. Z") says.
enum Credit {
    Featuring(String),
    Cover(Option<String>),
    Producer,
}

/// `text` without an ASCII prefix `p` (any case), if it starts with it.
fn strip_prefix_ci<'a>(text: &'a str, p: &str) -> Option<&'a str> {
    let head = text.get(..p.len())?;
    head.eq_ignore_ascii_case(p).then(|| &text[p.len()..])
}

/// Where an ASCII `needle` (any case) is in `text`.
fn find_ci(text: &str, needle: &str) -> Option<usize> {
    let n = needle.len();
    (0..=text.len().saturating_sub(n))
        .find(|&i| text.is_char_boundary(i) && text.get(i..i + n).is_some_and(|w| w.eq_ignore_ascii_case(needle)))
}

fn read_credit(text: &str) -> Option<Credit> {
    let t = text.trim();
    for p in ["feat.", "feat ", "ft.", "ft ", "featuring ", "with "] {
        if let Some(rest) = strip_prefix_ci(t, p) {
            return Some(Credit::Featuring(rest.trim().to_owned()));
        }
    }
    for p in ["covered by ", "cover by ", "cover:", "cover by:"] {
        if let Some(i) = find_ci(t, p) {
            let by = t[i + p.len()..].trim();
            return Some(Credit::Cover((!by.is_empty()).then(|| by.to_owned())));
        }
    }
    let lower = t.to_lowercase();
    let cover_word = lower.split(|c: char| !c.is_alphanumeric()).any(|w| w == "cover" || w == "covered");
    if cover_word || t.contains("歌ってみた") || t.contains("カバー") || t.contains("翻唱") {
        return Some(Credit::Cover(None));
    }
    if ["prod.", "prod ", "produced by"].iter().any(|p| strip_prefix_ci(t, p).is_some()) {
        return Some(Credit::Producer);
    }
    None
}

/// Where a run of names after "feat." / "cover by" ends.
fn names_end(s: &str) -> usize {
    [" - ", " – ", " — ", "- ", "「", "『", " / ", "／", " | ", "(", "[", "【"]
        .iter()
        .filter_map(|stop| s.find(stop))
        .min()
        .unwrap_or(s.len())
}

/// Take credits out of a title: bracketed ones ("(feat. X)", "[Cover by Y]",
/// "【歌ってみた】"), then ones written inline ("A feat. B - Song",
/// "Song cover by C"). Producer credits are dropped.
fn take_credits(title: &str) -> (String, Credits) {
    let mut credits = Credits::default();
    let apply = |c: Credit, credits: &mut Credits| match c {
        Credit::Featuring(n) => credits.featured.extend(split_featured(&n)),
        Credit::Cover(by) => {
            if credits.cover.as_ref().is_none_or(|b| b.is_none()) {
                credits.cover = Some(by);
            }
        }
        Credit::Producer => {}
    };

    // Brackets.
    let mut out = String::new();
    let mut rest = title;
    loop {
        let open = rest.char_indices().find(|&(_, c)| matches!(c, '(' | '[' | '【' | '（'));
        let Some((i, c)) = open else {
            out.push_str(rest);
            break;
        };
        let close = match c {
            '(' => ')',
            '[' => ']',
            '【' => '】',
            _ => '）',
        };
        let inner_start = i + c.len_utf8();
        match rest[inner_start..].find(close) {
            Some(j) => {
                let inner = &rest[inner_start..inner_start + j];
                let after = inner_start + j + close.len_utf8();
                match read_credit(inner) {
                    Some(credit) => {
                        apply(credit, &mut credits);
                        out.push_str(&rest[..i]);
                        out.push(' ');
                    }
                    None => out.push_str(&rest[..after]),
                }
                rest = &rest[after..];
            }
            None => {
                out.push_str(rest);
                break;
            }
        }
    }

    // Inline: "A feat. B - Song", "Song ft. B", "Song cover by C".
    for word in [" feat. ", " feat ", " ft. ", " ft ", " featuring ", " covered by ", " cover by "] {
        while let Some(i) = find_ci(&out, word) {
            let names_at = i + word.len();
            let end = names_at + names_end(&out[names_at..]);
            let names = out[names_at..end].trim().trim_end_matches(['-', '–', '—']).trim().to_owned();
            let credit = if word.contains("cover") { Credit::Cover(Some(names)) } else { Credit::Featuring(names) };
            apply(credit, &mut credits);
            out.replace_range(i..end, if end < out.len() { " " } else { "" });
        }
    }
    for marker in ["歌ってみた", "翻唱"] {
        if out.contains(marker) {
            out = out.replace(marker, " ");
            apply(Credit::Cover(None), &mut credits);
        }
    }
    let out = out.split_whitespace().collect::<Vec<_>>().join(" ");
    (out.trim_matches(|c: char| c.is_whitespace() || c == '-' || c == '|').to_owned(), credits)
}

/// Featured singers: "B & C", "B, C", "B and C", "B × C".
fn split_featured(s: &str) -> Vec<String> {
    let mut names = vec![s.to_owned()];
    for sep in [",", "，", "、", " & ", " and ", " × ", " x ", " / "] {
        names = names.iter().flat_map(|n| n.split(sep).map(str::to_owned).collect::<Vec<_>>()).collect();
    }
    names.into_iter().map(|n| n.trim().to_owned()).filter(|n| !n.is_empty()).collect()
}

/// Main artists: "A, B", "A × B", "A x B", and "A & B" unless that's the
/// channel's own name (a band like "Simon & Garfunkel").
fn split_main(s: &str, uploader: Option<&str>) -> Vec<String> {
    let mut names = crate::data::split_artists(s);
    names = names.iter().flat_map(|n| n.split(" x ").map(str::to_owned).collect::<Vec<_>>()).collect();
    let is_channel = |n: &str| uploader.is_some_and(|u| normalize(u) == normalize(n));
    names
        .into_iter()
        .flat_map(|n| if n.contains(" & ") && !is_channel(&n) { n.split(" & ").map(str::to_owned).collect() } else { vec![n] })
        .map(|n| n.trim().to_owned())
        .filter(|n| !n.is_empty())
        .collect()
}

/// The artist credit: main artists (or, for a cover, who sings it) and then
/// featured ones, without repeats, as "A, B, C".
fn credit(main: Option<String>, credits: &Credits, uploader: Option<&str>) -> String {
    let main = match &credits.cover {
        // A cover is credited to its singer: named, or the channel that posted it.
        Some(by) => by.clone().or_else(|| uploader.map(str::to_owned)).or(main),
        None => main,
    };
    let mut names = main.map(|m| split_main(&m, uploader)).unwrap_or_default();
    names.extend(credits.featured.iter().cloned());
    let mut out: Vec<String> = Vec::new();
    for n in names {
        if !out.iter().any(|o| normalize(o) == normalize(&n)) {
            out.push(n);
        }
    }
    if out.is_empty() { UNKNOWN_ARTIST.to_owned() } else { out.join(", ") }
}

/// "'PPPP' feat. Miku" → "PPPP feat. Miku": quotes around the song name
/// at the start of a title.
pub fn unquote(s: &str) -> String {
    let s = s.trim();
    let mut chars = s.chars();
    let Some(open) = chars.next() else { return String::new() };
    let close = match open {
        '\'' => '\'',
        '"' => '"',
        '\u{2018}' => '\u{2019}',
        '\u{201C}' => '\u{201D}',
        _ => return s.to_owned(),
    };
    let rest = &s[open.len_utf8()..];
    match rest.find(close) {
        Some(i) if i > 0 => {
            let (name, after) = (&rest[..i], &rest[i + close.len_utf8()..]);
            format!("{name}{after}").trim().to_owned()
        }
        _ => s.to_owned(),
    }
}

/// "Artist - Topic" → "Artist", "TaylorSwiftVEVO" → "TaylorSwift", "Ado Official" → "Ado".
pub fn clean_uploader(s: &str) -> String {
    let mut s = s.trim().to_owned();
    // "Aiobahn and 2 more" (a video with several channels).
    if let Some(i) = s.rfind(" and ") {
        let tail = s[i + 5..].trim();
        if let Some(n) = tail.strip_suffix(" more")
            && !n.is_empty()
            && n.chars().all(|c| c.is_ascii_digit())
        {
            s.truncate(i);
        }
    }
    for suffix in [" - topic", " official youtube channel", " official channel", " official", "vevo"] {
        let cut = s.len().wrapping_sub(suffix.len());
        if s.len() > suffix.len() && s.is_char_boundary(cut) && s[cut..].eq_ignore_ascii_case(suffix) {
            s.truncate(cut);
            s = s.trim_end().to_owned();
        }
    }
    s
}

fn is_junk(text: &str) -> bool {
    let lower = text.to_lowercase();
    if lower.contains("music video") {
        return true;
    }
    lower
        .split(|c: char| !(c.is_alphanumeric() || c == '/'))
        .filter(|w| !w.is_empty())
        .any(|w| JUNK.contains(&w))
}

/// Removes "(Official Video)", "[MV]", "【Lyrics】", "| Official Music Video",
/// "#shorts" and the like. Keeps things like "(feat. X)" or "(Remix)".
pub fn strip_junk(title: &str) -> String {
    let mut out = String::new();
    let mut chars = title.chars().peekable();
    while let Some(c) = chars.next() {
        let close = match c {
            '(' => Some(')'),
            '[' => Some(']'),
            '【' => Some('】'),
            _ => None,
        };
        if let Some(close) = close {
            let inner: String = chars.clone().take_while(|&x| x != close).collect();
            let closed = chars.clone().any(|x| x == close);
            if closed && is_junk(&inner) {
                // Skip up to and including the closing bracket.
                for x in chars.by_ref() {
                    if x == close {
                        break;
                    }
                }
                out.push(' ');
                continue;
            }
        }
        out.push(c);
    }
    // " | Official Music Video" style tails.
    let parts: Vec<&str> = out.split(" | ").collect();
    let kept: Vec<&str> = parts.iter().copied().filter(|p| !is_junk(p)).collect();
    let mut s = if kept.is_empty() { parts[0].to_owned() } else { kept.join(" | ") };
    // Hashtags ("#shorts").
    s = s.split_whitespace().filter(|w| !w.starts_with('#')).collect::<Vec<_>>().join(" ");
    s.trim_matches(|c: char| c.is_whitespace() || c == '-' || c == '|').to_owned()
}

/// Names that are the same, or where one holds the other and is at least
/// half its length ("Ayase / YOASOBI" and "YOASOBI"; not "Adore" and "Ado").
fn same_name(a: &str, b: &str) -> bool {
    let (a, b) = (normalize(a), normalize(b));
    let (short, long) = if a.chars().count() <= b.chars().count() { (a, b) } else { (b, a) };
    let (ns, nl) = (short.chars().count(), long.chars().count());
    ns > 0 && (short == long || (ns >= 4 && ns * 2 >= nl && long.contains(&short)))
}

/// Splits "Artist - Title", "Artist「Title」" or "Title / Artist" (when the
/// channel name says which side is the artist).
pub fn split_artist_title(s: &str, uploader: Option<&str>) -> Option<(String, String)> {
    // Japanese style: YOASOBI「アイドル」, Ado『唱』.
    for (open, close) in [('「', '」'), ('『', '』')] {
        if let (Some(a), Some(b)) = (s.find(open), s.rfind(close))
            && a < b
        {
            let artist = s[..a].trim().trim_end_matches(['-', '/', ':']).trim();
            let title = s[a + open.len_utf8()..b].trim();
            if !artist.is_empty() && !title.is_empty() {
                return Some((artist.to_owned(), title.to_owned()));
            }
        }
    }
    for sep in [" - ", " – ", " — "] {
        if let Some(i) = s.find(sep) {
            let (left, right) = (s[..i].trim(), s[i + sep.len()..].trim());
            if left.is_empty() || right.is_empty() {
                continue;
            }
            // Usually "Artist - Title", but swap if the channel is clearly the right side.
            if let Some(up) = uploader
                && same_name(right, up)
                && !same_name(left, up)
            {
                return Some((right.to_owned(), left.to_owned()));
            }
            return Some((left.to_owned(), right.to_owned()));
        }
    }
    // "Artist。- Title": a dash with a space only after it, right after
    // punctuation or the channel's name. (Not "Song -Piano ver.-".)
    for (i, c) in s.char_indices() {
        if !matches!(c, '-' | '–' | '—') {
            continue;
        }
        let before = s[..i].chars().next_back();
        let after = s[i + c.len_utf8()..].chars().next();
        if !(before.is_some_and(|b| !b.is_whitespace()) && after.is_some_and(char::is_whitespace)) {
            continue;
        }
        let (left, right) = (s[..i].trim(), s[i + c.len_utf8()..].trim());
        if left.is_empty() || right.is_empty() {
            continue;
        }
        let up = uploader.map(normalize).filter(|u| u.chars().count() >= 3);
        let by_channel = up.is_some_and(|u| normalize(left).starts_with(&u));
        if before.is_some_and(|b| !b.is_alphanumeric()) || by_channel {
            return Some((left.to_owned(), right.to_owned()));
        }
    }
    // "Title / Artist" only when the channel confirms the artist side.
    if let (Some(i), Some(up)) = (s.find(" / "), uploader) {
        let (left, right) = (s[..i].trim(), s[i + 3..].trim());
        if !left.is_empty() && !right.is_empty() {
            if same_name(right, up) {
                return Some((right.to_owned(), left.to_owned()));
            }
            if same_name(left, up) {
                return Some((left.to_owned(), right.to_owned()));
            }
        }
    }
    None
}

/// Lower-case letters and digits only (any script), for comparing names.
pub fn normalize(s: &str) -> String {
    s.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

/// Is this the same song? Same title, and the same artist or (when the artist
/// differs, e.g. a channel name) a length within two seconds. The rule
/// [`SongIndex`] follows, kept here plainly so the tests can check it.
#[cfg(test)]
pub fn same_song(a_title: &str, a_artist: &str, a_secs: Option<u32>, b_title: &str, b_artist: &str, b_secs: u32) -> bool {
    let (at, bt) = (normalize(&strip_junk(a_title)), normalize(&strip_junk(b_title)));
    if at.is_empty() || at != bt {
        return false;
    }
    let (aa, ba) = (normalize(a_artist), normalize(b_artist));
    if !aa.is_empty() && aa == ba {
        return true;
    }
    matches!(a_secs, Some(s) if b_secs > 0 && s.abs_diff(b_secs) <= 2)
}

/// Your library's songs by name, for quickly checking whole playlists.
#[derive(Default)]
pub struct SongIndex(std::collections::HashMap<String, Vec<(String, u32, usize)>>);

impl SongIndex {
    /// From (title, artist, seconds, id) of each song.
    pub fn new<'a>(songs: impl Iterator<Item = (&'a str, &'a str, u32, usize)>) -> Self {
        let mut map: std::collections::HashMap<String, Vec<(String, u32, usize)>> = Default::default();
        for (title, artist, secs, id) in songs {
            let t = normalize(&strip_junk(title));
            if !t.is_empty() {
                map.entry(t).or_default().push((normalize(artist), secs, id));
            }
        }
        Self(map)
    }

    /// The id of a song that is the same as this one, by the rule of [`same_song`].
    pub fn find(&self, title: &str, artist: &str, secs: Option<u32>) -> Option<usize> {
        let list = self.0.get(&normalize(&strip_junk(title)))?;
        let a = normalize(artist);
        list.iter()
            .find(|(la, ls, _)| (!a.is_empty() && *la == a) || matches!(secs, Some(s) if *ls > 0 && s.abs_diff(*ls) <= 2))
            .map(|&(_, _, id)| id)
    }
}

/// "Artist - Title.ext", safe for Windows (and every other system).
pub fn file_name(meta: &SongMeta, ext: &str) -> String {
    let stem = if meta.artist.is_empty() || meta.artist == UNKNOWN_ARTIST {
        meta.title.clone()
    } else {
        format!("{} - {}", meta.artist, meta.title)
    };
    format!("{}.{ext}", safe_stem(&stem))
}

/// Removes characters Windows doesn't allow in file names, trailing dots and
/// spaces, reserved names, and keeps it a sensible length.
pub fn safe_stem(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            ':' | '/' | '\\' | '|' => out.push('-'),
            '"' => out.push('\''),
            '<' | '>' | '?' | '*' => {}
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    let mut out = out.split_whitespace().collect::<Vec<_>>().join(" ");
    if out.chars().count() > 150 {
        out = out.chars().take(150).collect();
    }
    let out = out.trim_end_matches(['.', ' ']).trim_start().to_owned();
    let upper = out.to_uppercase();
    let reserved = matches!(upper.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || ((upper.starts_with("COM") || upper.starts_with("LPT"))
            && upper.len() == 4
            && upper.as_bytes()[3].is_ascii_digit());
    match (out.is_empty(), reserved) {
        (true, _) => "Song".to_owned(),
        (_, true) => format!("_{out}"),
        _ => out,
    }
}

/// `dir/name`, or `dir/name (2)`, `(3)`... if that file already exists.
pub fn unique_path(dir: &std::path::Path, name: &str) -> std::path::PathBuf {
    let first = dir.join(name);
    if !first.exists() {
        return first;
    }
    let (stem, ext) = match name.rsplit_once('.') {
        Some((s, e)) => (s, format!(".{e}")),
        None => (name, String::new()),
    };
    (2..)
        .map(|n| dir.join(format!("{stem} ({n}){ext}")))
        .find(|p| !p.exists())
        .expect("some free name")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn meta(title: &str, uploader: &str) -> SongMeta {
        song_meta(&Raw { title, uploader: Some(uploader), ..Default::default() })
    }

    #[test]
    fn music_details_win_when_the_site_has_them() {
        let m = song_meta(&Raw {
            title: "Some Video Title (Official Video)",
            track: Some("Idol"),
            artist: Some("YOASOBI"),
            album: Some("THE BOOK 3"),
            uploader: Some("YOASOBI - Topic"),
        });
        assert_eq!(m, SongMeta { title: "Idol".into(), artist: "YOASOBI".into(), album: Some("THE BOOK 3".into()) });
    }

    #[test]
    fn artist_dash_title_with_noise_removed() {
        let m = meta("Rick Astley - Never Gonna Give You Up (Official Music Video)", "Rick Astley");
        assert_eq!((m.artist.as_str(), m.title.as_str()), ("Rick Astley", "Never Gonna Give You Up"));
        let m = meta("Daft Punk - Get Lucky [Official Audio] ft. Pharrell Williams", "Daft Punk");
        assert_eq!((m.artist.as_str(), m.title.as_str()), ("Daft Punk, Pharrell Williams", "Get Lucky"));
        let m = meta("LiSA - Gurenge | Official Music Video #shorts", "LiSA Official");
        assert_eq!((m.artist.as_str(), m.title.as_str()), ("LiSA", "Gurenge"));
    }

    #[test]
    fn keeps_useful_brackets() {
        let m = meta("Artist - Song (feat. Someone) [Remix]", "Artist");
        assert_eq!((m.artist.as_str(), m.title.as_str()), ("Artist, Someone", "Song [Remix]"));
        assert_eq!(strip_junk("Song (Live at Budokan)"), "Song (Live at Budokan)");
    }

    #[test]
    fn japanese_titles() {
        let m = meta("YOASOBI「アイドル」 Official Music Video", "Ayase / YOASOBI");
        assert_eq!((m.artist.as_str(), m.title.as_str()), ("YOASOBI", "アイドル"));
        let m = meta("【MV】ドライフラワー / 優里", "優里");
        assert_eq!((m.artist.as_str(), m.title.as_str()), ("優里", "ドライフラワー"));
    }

    #[test]
    fn title_first_uploads_are_swapped_by_the_channel_name() {
        let m = meta("Bad Habit - Steve Lacy", "Steve Lacy");
        assert_eq!((m.artist.as_str(), m.title.as_str()), ("Steve Lacy", "Bad Habit"));
    }

    #[test]
    fn no_separator_falls_back_to_the_channel() {
        let m = meta("Cool Song (Lyrics)", "Some Band - Topic");
        assert_eq!((m.artist.as_str(), m.title.as_str()), ("Some Band", "Cool Song"));
        let m = song_meta(&Raw { title: "Untitled", ..Default::default() });
        assert_eq!(m.artist, UNKNOWN_ARTIST);
    }

    #[test]
    fn uploader_suffixes_are_removed() {
        assert_eq!(clean_uploader("Rick Astley - Topic"), "Rick Astley");
        assert_eq!(clean_uploader("TaylorSwiftVEVO"), "TaylorSwift");
        assert_eq!(clean_uploader("Ado Official"), "Ado");
        assert_eq!(clean_uploader("VEVO"), "VEVO");
    }

    #[test]
    fn file_names_are_safe() {
        let m = SongMeta { title: "What? A: \"Song\" / Part 2.".into(), artist: "AC/DC".into(), album: None };
        assert_eq!(file_name(&m, "m4a"), "AC-DC - What A- 'Song' - Part 2.m4a");
        let m = SongMeta { title: "CON".into(), artist: UNKNOWN_ARTIST.into(), album: None };
        assert_eq!(file_name(&m, "mp3"), "_CON.mp3");
        let m = SongMeta { title: "???".into(), artist: String::new(), album: None };
        assert_eq!(file_name(&m, "mp3"), "Song.mp3");
        let long = "x".repeat(400);
        assert!(safe_stem(&long).chars().count() <= 150);
    }

    #[test]
    fn unique_names_count_up() {
        let dir = std::env::temp_dir().join(format!("finale-meta-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let a = unique_path(&dir, "A - B.m4a");
        std::fs::write(&a, b"x").unwrap();
        let b = unique_path(&dir, "A - B.m4a");
        assert_eq!(b.file_name().unwrap(), "A - B (2).m4a");
        std::fs::write(&b, b"x").unwrap();
        assert_eq!(unique_path(&dir, "A - B.m4a").file_name().unwrap(), "A - B (3).m4a");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn finds_the_same_song() {
        assert!(same_song("Never Gonna Give You Up", "Rick Astley", None, "never gonna give you up!", "RICK ASTLEY", 213));
        // Artist differs (a channel name), but the length matches.
        assert!(same_song("Idol", "Some Channel", Some(214), "Idol", "YOASOBI", 213));
        assert!(!same_song("Idol", "Some Channel", Some(250), "Idol", "YOASOBI", 213));
        assert!(!same_song("Idol", "YOASOBI", None, "Idol 2", "YOASOBI", 213));
        assert!(same_song("Gurenge (Official Video)", "LiSA", None, "Gurenge", "LiSA", 0));
    }

    #[test]
    fn quotes_and_several_channels() {
        let raw = Raw { title: "TAK - 'PPPP' feat. Hatsune Miku", uploader: Some("TAK"), ..Raw::default() };
        let m = song_meta(&raw);
        assert_eq!((m.artist.as_str(), m.title.as_str()), ("TAK, Hatsune Miku", "PPPP"));
        assert_eq!(unquote("\u{201C}Song\u{201D}"), "Song");
        assert_eq!(unquote("Don't Stop"), "Don't Stop");
        assert_eq!(unquote("'90s Love"), "'90s Love");
        assert_eq!(clean_uploader("Aiobahn and 2 more"), "Aiobahn");
        assert_eq!(clean_uploader("Simon and Garfunkel"), "Simon and Garfunkel");
    }

    #[test]
    fn dash_right_after_punctuation() {
        let raw = Raw {
            title: "Aiobahn +81 feat. ななひら & P丸様。- 天天天国地獄国 (Official Music Video)",
            uploader: Some("Aiobahn"),
            ..Raw::default()
        };
        let m = song_meta(&raw);
        assert_eq!((m.artist.as_str(), m.title.as_str()), ("Aiobahn +81, ななひら, P丸様。", "天天天国地獄国"));
        // Dashes used like brackets stay in the title.
        let raw = Raw { title: "夜に駆ける -Piano ver.-", uploader: Some("Someone"), ..Raw::default() };
        let m = song_meta(&raw);
        assert_eq!((m.artist.as_str(), m.title.as_str()), ("Someone", "夜に駆ける -Piano ver."));
        // Hyphenated words aren't split either.
        assert_eq!(split_artist_title("Spider-Man Theme", Some("Band")), None);
    }

    #[test]
    fn several_singers_become_a_list() {
        let cases = [
            // (title, channel) → (artist, title)
            ("Ado × 初音ミク - 唱 (Official Video)", "Ado", "Ado, 初音ミク", "唱"),
            ("YOASOBI, Ado - Song", "YOASOBI", "YOASOBI, Ado", "Song"),
            ("Lady Gaga & Bradley Cooper - Shallow", "Lady Gaga", "Lady Gaga, Bradley Cooper", "Shallow"),
            ("Simon & Garfunkel - The Sound of Silence", "Simon & Garfunkel", "Simon & Garfunkel", "The Sound of Silence"),
            ("Marshmello feat. Bastille - Happier", "Marshmello", "Marshmello, Bastille", "Happier"),
            ("Song Title (feat. B & C)", "A", "A, B, C", "Song Title"),
            ("A - Song (with B) (prod. Z)", "A", "A, B", "Song"),
            ("A - Song featuring B, C", "A", "A, B, C", "Song"),
            ("Dance With the Dead - Riot (with B)", "Dance With the Dead", "Dance With the Dead, B", "Riot"),
        ];
        for (title, channel, artist, song) in cases {
            let m = meta(title, channel);
            assert_eq!((m.artist.as_str(), m.title.as_str()), (artist, song), "{title}");
        }
    }

    #[test]
    fn covers_are_credited_to_the_singer() {
        let cases = [
            ("YOASOBI - アイドル (Cover by Ado)", "Some Channel", "Ado", "アイドル (Cover)"),
            ("Ed Sheeran - Shape of You | cover by J.Fla", "J.Fla", "J.Fla", "Shape of You (Cover)"),
            ("ドライフラワー / まふまふ【歌ってみた】", "まふまふ", "まふまふ", "ドライフラワー (Cover)"),
            ("【歌ってみた】ドライフラワー / 優里 covered by そらる", "そらる", "そらる", "ドライフラワー (Cover)"),
            ("Bad Habit (Cover)", "Some Singer", "Some Singer", "Bad Habit (Cover)"),
        ];
        for (title, channel, artist, song) in cases {
            let m = meta(title, channel);
            assert_eq!((m.artist.as_str(), m.title.as_str()), (artist, song), "{title}");
        }
    }

    #[test]
    fn music_details_get_featured_singers_too() {
        let m = song_meta(&Raw { title: "x", track: Some("Song (feat. Cee)"), artist: Some("A, B"), ..Raw::default() });
        assert_eq!((m.artist.as_str(), m.title.as_str()), ("A, B, Cee", "Song"));
    }

    #[test]
    fn index_agrees_with_same_song() {
        let lib = [("Never Gonna Give You Up", "Rick Astley", 213), ("Idol", "YOASOBI", 213), ("Gurenge", "LiSA", 0)];
        let idx = SongIndex::new(lib.iter().enumerate().map(|(i, &(t, a, s))| (t, a, s, i)));
        let cases = [
            ("never gonna give you up!", "RICK ASTLEY", None),
            ("Idol", "Some Channel", Some(214)),
            ("Idol", "Some Channel", Some(250)),
            ("Idol 2", "YOASOBI", None),
            ("Gurenge (Official Video)", "LiSA", None),
            ("Unknown", "Nobody", Some(100)),
        ];
        for (t, a, s) in cases {
            let expected = lib.iter().any(|&(lt, la, ls)| same_song(t, a, s, lt, la, ls));
            assert_eq!(idx.find(t, a, s).is_some(), expected, "{t} / {a}");
        }
        assert_eq!(idx.find("Idol", "YOASOBI", None), Some(1));
    }
}
