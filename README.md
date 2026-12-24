# Finale: Special Story

<img src="assets/icon-512.png" width="96" alt="Finale icon: a music note over a starry galaxy">

A desktop music player for your own music, with karaoke lyrics, downloads from links and an
anime-style Now playing display. Written in Rust with [egui/eframe](https://github.com/emilk/egui).

![Home page with a song playing](docs/home.png)

- **Your music:** add folders or files; albums, artists, playlists, likes and search
- **[Lyrics and karaoke](#lyrics-and-karaoke):** time-synced lyrics that fill in as they're sung
- **[Download from a link](#download-from-a-link):** YouTube, SoundCloud, Bandcamp and more, whole playlists too
- **[Now playing display](#now-playing-display):** a floating card with petals, vinyl or your own GIF, also on your desktop
- **[Select and drag](#select-several-songs-and-drag-to-reorder):** act on many songs at once, drag to reorder
- **[Make it yours](#make-it-yours-settings):** themes, background picture, sound output, sleep timer

Until you add music, the app shows a demo library of made-up songs (they have no audio).

## Install it (Windows)

<img src="docs/installer.png" width="420" alt="The installer, with Just me and Everyone who uses this PC">

- **Installer:** run `finale-0.2.2-beta-setup-windows-x64.exe` and choose who it's for:
  - **Just me:** no admin password; installs to `%LOCALAPPDATA%\Programs\Finale Special Story`
    with shortcuts in your Start menu and on your desktop.
  - **Everyone who uses this PC:** Windows asks for admin permission; installs to
    `C:\Program Files\Finale Special Story` with shortcuts in everyone's Start menu and on the
    shared desktop. Only that part runs as admin; your own settings are never touched by it.

  You can pick another folder and turn the shortcuts off. Running the installer again updates
  Finale. To remove it: **Settings › Apps › Finale: Special Story › Uninstall**. Your settings and
  playlists are kept unless you tick "Also delete my settings…"; music files are never deleted.
- **Silent install** (for scripts): `finale-0.2.2-beta-setup-windows-x64.exe --silent` with
  `--all-users` (from an admin prompt), `--dir <folder>`, `--no-desktop`, `--no-start-menu`.
  Remove with `uninstall.exe --uninstall --silent` (add `--all-users` / `--remove-data`).
- **Portable:** unzip `finale-0.2.2-beta-windows-x64.zip` anywhere and run `finale.exe`.

The beta isn't signed, so Windows may show "Windows protected your PC" the first time: click
**More info › Run anyway**.

## Run it

1. Install Rust: <https://rustup.rs> (on Windows it will ask you to install the
   *Visual Studio C++ Build Tools*, which you need).
2. In this folder:

```
cargo run --release
```

The first build takes a few minutes. Later builds are fast.

## Add your music

- Click **Add folder** or **Add files** (sidebar, Home, or Your Library). You can pick several at once.
- Or **drag files and folders onto the window**.
- Folders are searched recursively. Everything is read in the background, so you can keep
  using the app (and playing songs) while a big library loads.
- The app remembers your folders, liked songs and volume (see "Saved settings"), and re-reads
  your folders on every start, so new files show up automatically.
- Or download songs and playlists from YouTube, SoundCloud and more (see "Download from a link").
- **Clear library** (Your Library) forgets your added music and returns to the demo.
  Your music files are never changed or deleted.

Plays: **mp3, flac, ogg (vorbis), wav, m4a (AAC and ALAC), aiff**.
Song titles, artists, albums, track numbers, years and cover art come from the file's tags.
Songs are grouped into albums by album name + folder, so two different albums called "Greatest
Hits" stay separate and "Disc 1 / Disc 2" subfolders stay together. A song with no album but with
its own picture is shown as a single, with that picture. Files with no tags at all are named after
the file and grouped by folder.

**Songs by several artists** are listed under each of them: `A, B`, `A feat. B`, `A × B`, `A; B` and
`A / B` all count as two artists. `&` is left alone, so "Simon & Garfunkel" stays one.

## Download from a link

![Download from link window](docs/download.png)

Click **Download from link** (sidebar, under ADD MUSIC), or just press **Ctrl+V** with a link
anywhere in Finale. The link is looked up right away.

- Works with **YouTube, YouTube Music, SoundCloud, Bandcamp** and the many other sites
  [yt-dlp](https://github.com/yt-dlp/yt-dlp) supports. Spotify can't be downloaded from.
- **Whole playlists, albums and sets**: every song is listed with a tick box. For a YouTube link
  that is a song inside a playlist, pick **Just this song** or **The whole playlist**. A YouTube
  Mix never ends, so only its first 50 songs are listed (other playlists: the first 1000).
- **Already have it?** Each song is checked against your library (same title, and the same artist
  or the same length) and against what you downloaded before. Those are marked *In library* /
  *Downloaded before* and left unticked. Untick **Skip songs I already have** to get them anyway.
- **Pick a playlist** to add the songs to, or **New playlist…** right in the same window (for a
  playlist link the name is filled in for you). Songs you already have go into that playlist from
  your library instead of being downloaded again.
- **Pick the folder** (default `Music\Finale`) and **M4A** (best quality; YouTube's audio is kept
  as it is) or **MP3**. Finale remembers your choices.
- **Failed downloads are retried by themselves**: up to 5 tries, waiting 2, 4, 8 and 15 seconds in
  between. Problems that won't go away (a private or removed video, a full disk) stop right away
  and say why.
- The **Downloads** page (sidebar) shows each song's progress, speed and time left, with Cancel,
  Try again, Show in folder and Play. Two songs download at a time. **Update downloader** fetches
  a newer yt-dlp when a site stops working.

### Names, artists and pictures

Files are saved as `Artist - Title.m4a`. Title, artists and picture are written into the file, so
they show up in other players too, and for a single song you can change the title and artist first.

| The video is called | You get |
|---|---|
| `A - Song (Official Video)` | A · Song |
| `A feat. B & C - Song`, `A - Song (ft. B, C)` | A, B, C · Song |
| `A × B - Song`, `A, B - Song` | A, B · Song |
| `A - Song (Cover by D)`, or `【歌ってみた】Song` on D's channel | D · Song (Cover) |

The picture is the site's album art when it has one, otherwise the video thumbnail cut to a square.
The album is only filled in when the site names one.

### The two tools it needs

Downloads need two free tools: **yt-dlp** and **ffmpeg**. The first time, Finale offers to fetch
them from their official GitHub release pages (about 116 MB, once), checks each against its
published SHA-256 checksum, and keeps them in `%LOCALAPPDATA%\Finale\tools`. If you already have
them, choose **I have them…** and pick their folder, or put them on your `PATH`. On YouTube,
yt-dlp works best with a JavaScript runtime: Finale passes it [Deno](https://deno.com) or Node.js
when either is installed.

Only download music you have the right to keep.

## Play and organize

![An album playing](docs/album-playing.png)

**The player bar** keeps everything on one row: the song (each artist is a link to their page) and
its heart, the playback buttons, the seek bar, then queue, lyrics, Now playing display, sound output
and volume. In a narrow window the seek bar becomes a thin line along the bar's top edge.

- **Playback**: play/pause, previous/next (previous restarts the song after 3 s), seek, volume, mute,
  shuffle, repeat (off/all/one), automatic next song, skips files that can't be played
- **Library**: Home (recently added, your playlists, recently played), Library (All / Albums / Artists /
  Songs / Playlists), [Search](docs/search.png) by song / artist / album, album and artist pages, Liked Songs
- **Right-click any song**: Play next, Add to queue, Add to playlist, Like, Go to artist / album,
  **Edit details** (title, artist, picture; optionally the picture for the whole album) and
  **Remove from library**. Edits are stored by Finale; your music files are never changed. A removed
  song comes back if you add its file or folder again.
- **Queue**: what plays now and next (sidebar, `Q`, or the list button in the player bar); jump to
  a song, reorder it, or clear what's left
- **Playlists**: create (sidebar or Library), add songs, reorder, rename, delete; saved between runs
- **Media keys** and the Windows media overlay (title, artist, cover, play/pause/next/previous)
- **Fast start**: tags and covers are cached, so unchanged files aren't read again
- **Big libraries**: song lists only draw the rows you can see, so thousands of songs scroll smoothly

### Select several songs and drag to reorder

![Three songs selected in a playlist](docs/playlist.png)

- **Click** a song to select it, **Ctrl+click** to add or take out one, **Shift+click** for a range,
  **Ctrl+A** for the whole list, **Esc** to clear. Double-click a song, or click its number, to play it.
- **Right-click the selection** for one menu for all of them: Play next, Add to queue, Add to
  playlist, Like, or remove from the playlist, the queue or the library.
- **Delete** takes the selected songs out of a playlist or the queue. It never deletes files.
- **Drag** songs to a new place in the queue and in your playlists, several at once if they're
  selected. A line shows where they'll land.

![Dragging a song in the queue](docs/queue.png)

## Lyrics and karaoke

![The Lyrics page, with the current line filling in](docs/lyrics.png)

Press `Y` or the microphone in the player bar. Time-synced lyrics follow the song and the line being
sung fills in as it goes, word by word if the lyrics have word timings. **Click a line** to jump
there. Scroll by hand and it stops following for a few seconds. Lyrics without timing are shown as
plain text.

Finale looks in this order, and **Search again** starts over:

1. a `.lrc` file next to the song with the same name (`Song.m4a` → `Song.lrc`), so you can use your own
2. lyrics stored in the song file
3. [LRCLIB](https://lrclib.net), a free, open lyrics database

The online search sends only the song's title and first artist, only while lyrics are on screen, and
the answer is kept so each song is looked up once. Turn it off in **Settings › Lyrics**.

The line being sung also shows on the Now playing display (same place in Settings to turn it off).

## Now playing display

<img src="docs/now-playing.png" width="320" alt="The Now playing card with a spinning record, petals and a karaoke line">

An anime-style card with a slanted "NOW PLAYING ♪" tag, the song, small controls and the lyric being
sung. Press `N` or the record button in the player bar to show or hide it.

- **Animation**: spinning vinyl record, dancing bars, the album cover, or **your own GIF / animated
  WebP**, with drifting **sakura petals, sparkles or music notes**
- **No window bar**: drag it anywhere to move it, drag its edges to resize it, and right-click it (or
  use the buttons that show when you point at it) for quick options
- **Pop out** puts it on your desktop, where it can stay above other windows. On the DirectX 12
  renderer it's see-through there; if it was docked when Finale started, that takes a restart.
- **Opacity** fades the whole display (20 to 100 %, also Ctrl + mouse wheel over it), and **Card** sets
  how solid the card behind the animation is: at 0 % only the animation, the song and the controls float
- **Smoothness**: 30 fps (default, easiest on the graphics card), 60 fps or your screen's full rate

## Make it yours (Settings)

![Sound output and Lyrics in Settings](docs/settings.png)

Open **Settings** in the sidebar.

- **Color theme**: 8 presets (Stage at Night, Midnight Blue, Forest, Sakura, Synthwave, Ember, Mono,
  Daylight), or your own theme from four colors: background, text, accent and highlight. Every other
  shade is mixed from those, so it stays readable.
- **Background picture**: any PNG, JPEG, WebP or GIF behind the whole app, with a strength slider
  (how much of it shows through).
- **Now playing**: everything about the [Now playing display](#now-playing-display).
- **Sound output**: choose which device plays, or "System default", which follows Windows when the
  default changes (for example when headphones are plugged in). The speaker button in the player bar
  has the same list.
- **Lyrics**: the online search and the karaoke line on the Now playing display.
- **Interface size** (75 to 150 %), **sleep timer** (15 to 90 minutes, or end of song),
  **start page** and **pick up where you left off**.

## Keyboard shortcuts

(Not while typing in a text field.)

| Key | Does |
|---|---|
| `Space` | Play / pause |
| `←` / `→` | Back / forward 5 seconds |
| `Ctrl+←` / `Ctrl+→` | Previous / next song |
| `Ctrl+↑` / `Ctrl+↓` | Volume up / down |
| `M` | Mute |
| `S` / `R` | Shuffle / repeat |
| `L` | Like the playing song |
| `Q` | Show / hide the queue |
| `Y` | Show / hide the lyrics |
| `N` | Show / hide the Now playing display |
| `Ctrl+F` | Search |
| `Ctrl+V` | Paste a link to download it |
| `Ctrl+A` | Select every song in the list you last clicked in |
| `Ctrl+click` / `Shift+click` | Select one more song / a range |
| `Delete` | Take the selected songs out of a playlist or the queue |
| `Esc` | Clear the selection |

## Saved settings

Stored in a small JSON file: `%APPDATA%\Finale\state.json` on Windows
(`~/.config/Finale/state.json` on Linux, `~/Library/Application Support/Finale/state.json` on macOS).
Delete it to start fresh. Pictures chosen in "Edit details" are kept next to it in `covers\`,
background pictures in `backgrounds\` and your Now playing GIFs in `animations\` (copies, so the
originals can move).
The download folder, format and the list of songs you downloaded (to spot ones you already have)
are kept in `state.json` too.
The tag cache lives in `%LOCALAPPDATA%\Finale` (`library.json` and `covers\`), with the lyrics found
online in `lyrics\`; both are safe to delete.
The download tools are in `%LOCALAPPDATA%\Finale\tools` (delete the folder to remove them).
To try things without touching your setup, set `FINALE_HOME` to another folder: settings and the
tag cache (and the download tools) are kept there instead.

## Project layout

| File | Purpose |
|---|---|
| `src/main.rs` | Startup, with automatic renderer fallback |
| `src/render.rs` | Renderer choice (DX12 / OpenGL / Vulkan), graphics card choice, see-through windows + tests |
| `src/app.rs` | App state (`FinaleApp`): glue between library, scanner, player and audio; saving |
| `src/audio.rs` | **Audio backend** (`rodio`): load, play/pause, seek, volume, track end. Tests play real files |
| `src/player.rs` | Queue, shuffle, repeat, position (the state machine) + tests |
| `src/scan.rs` | **Library scanner**: add-files/folder dialogs, tag + cover-art reading, background thread |
| `src/data.rs` | Library model (tracks, albums, artists), splitting artist credits, merging scanned music, demo library |
| `src/state.rs` | Saved settings (folders, likes, playlists, edits, removed songs, volume, device, downloads, lyrics) |
| `src/lyrics.rs` | **Lyrics**: `.lrc` files, tags and LRCLIB, reading LRC timings, karaoke progress |
| `src/media.rs` | Media keys and the system "now playing" overlay (`souvlaki`) |
| `src/art.rs` | Procedural cover art (used when a song has no picture) |
| `src/theme.rs` | Theme presets, palette mixing and egui styling |
| `src/anim.rs` | GIF / WebP / picture decoding for the Now playing display and background |
| `src/logging.rs` | Debug-build log (console + `finale-debug.log`); compiled out of release builds |
| `src/app/watch.rs` | Debug builds: notices what changed each frame (page, song, playback, settings) and logs it |
| `src/winfix.rs` | Windows only: lets the see-through pop-out window show the desktop |
| `src/download/` | **Download from link**: running yt-dlp (look-up, progress, errors), the download queue with retries, song and artist naming, square covers and tags, fetching the tools |
| `src/app/downloads.rs` | Downloads list, "already have it?" check, adding finished songs to the library and playlists |
| `src/ui/` | Sidebar, player bar, pages (home, library, search, album, queue, lyrics, downloads, settings), the song list with selecting and dragging, Now playing display, dialogs |
| `assets/` | App icon: `finale.ico` (built into finale.exe), `icon.png` (window and taskbar), `finale.rc` |
| `build.rs` | Builds the icon into finale.exe on Windows (`embed-resource`) |
| `installer/` | **The installer** (`finale-setup`): setup window, shortcuts, installed-apps entry, uninstaller; Finale is packed inside by its `build.rs` |
| `examples/make_icon.rs` | Draws the icon in the cover character's colors; `cargo run --example make_icon` redraws it |

Run the tests with `cargo test`. They decode and play real audio files through the same code the
app uses (no sound card needed), and read tags and cover art from generated files.

## If the window doesn't appear

The app picks its graphics renderer by itself. On Windows it tries DirectX 12, then OpenGL, then
Vulkan; if one fails at startup it restarts itself on the next. On a PC with two graphics cards it
uses the one that drives your main screen.

To choose yourself (PowerShell):

```
$env:FINALE_RENDERER="dx12"; cargo run      # or: glow, vulkan
$env:FINALE_GPU="low"; cargo run            # integrated GPU (or: high = discrete)
$env:FINALE_TRANSPARENT="0"; cargo run      # no see-through windows
```

If every renderer fails, the reason is printed in the console (use `cargo run`
without `--release`) and saved to `%TEMP%\finale-error.log`.

## If you hear nothing

- Unless you chose a device, Finale plays through your system's **default output device**. Check it in
  Windows sound settings. When the default changes, Finale follows within a few seconds.
- Choose a device in **Settings › Sound output** or with the speaker button in the player bar.
- If no output device can be opened, you'll see a message at startup and songs won't play.
- A song that can't be decoded shows an error message and the app moves on to the next one.

## Dev tips

- **Debug log:** debug builds (`cargo run`) log everything the app does to the console and to
  `target\debug\finale-debug.log` (the previous run is kept as `finale-debug.old.log`):
  - startup: renderer, GPU, settings file, sound output, media keys;
  - pages, songs, play / pause, seeks, shuffle / repeat, queue changes, shortcut keys, media keys,
    right-click menu actions and dialogs;
  - every setting change, field by field, once it settles (volume, theme, sliders…);
  - scans (with timing), saving, playlists, edits, every on-screen message and error;
  - downloads: look-ups, each job, the exact yt-dlp command and everything it prints, tool installs.

  Every 10 seconds it also logs how often the app redrew and what asked for it.
  `FINALE_LOG=trace` adds every scanned file and download progress line; `FINALE_LOG=info` hides
  the details. Panics are written to the log too. Release builds log nothing (it's compiled out).
- **Make a release:** `cargo build --release`, then `cargo build --release -p finale-setup`. The
  installer packs `target/release/finale.exe` (or the file named by `FINALE_EXE`), so build the app first.
- Set `FINALE_VIEW=album|library|search|liked|queue|playlist` to start on a given page.
- `FINALE_PLAY=1` starts playing (demo songs only); `FINALE_SEARCH=night` opens search with a query.
