//! The two free programs downloads need: yt-dlp (fetches from YouTube,
//! SoundCloud and many more sites) and ffmpeg (turns what it fetched into
//! M4A or MP3). Finale looks for them in its own tools folder, a folder you
//! chose, or on the PATH, and can fetch them from their official GitHub
//! release pages (Windows), checking each against its published checksum.

use std::fs::File;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::Duration;

use sha2::{Digest, Sha256};

const YT_DLP_URL: &str = "https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp.exe";
const YT_DLP_SUMS: &str = "https://github.com/yt-dlp/yt-dlp/releases/latest/download/SHA2-256SUMS";
const FFMPEG_ZIP: &str = "ffmpeg-master-latest-win64-gpl-shared.zip";
const FFMPEG_BASE: &str = "https://github.com/yt-dlp/FFmpeg-Builds/releases/download/latest/";

/// Where the tools were found. Cheap to clone.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tools {
    pub yt_dlp: Option<PathBuf>,
    /// The folder holding ffmpeg and ffprobe.
    pub ffmpeg_dir: Option<PathBuf>,
    /// A JavaScript runtime for yt-dlp's YouTube support, as
    /// "deno:C:\...\deno.exe" or "node:C:\...\node.exe".
    pub js_runtime: Option<String>,
}

impl Tools {
    pub fn ready(&self) -> bool {
        self.yt_dlp.is_some() && self.ffmpeg_dir.is_some()
    }
}

fn exe(name: &str) -> String {
    if cfg!(windows) { format!("{name}.exe") } else { name.to_owned() }
}

/// Finale's own tools folder.
pub fn tools_dir() -> Option<PathBuf> {
    match crate::state::home_override() {
        Some(home) => Some(home.join("tools")),
        None => dirs::data_local_dir().map(|d| d.join("Finale").join("tools")),
    }
}

fn on_path(name: &str) -> Option<PathBuf> {
    let file = exe(name);
    std::env::split_paths(&std::env::var_os("PATH")?).map(|d| d.join(&file)).find(|p| p.is_file())
}

/// Look for the tools: `custom` folder first, then Finale's tools folder,
/// then the PATH.
pub fn find(custom: Option<&Path>) -> Tools {
    let own = tools_dir();
    let mut dirs: Vec<PathBuf> = Vec::new();
    if let Some(c) = custom {
        dirs.push(c.to_owned());
        dirs.push(c.join("bin"));
    }
    if let Some(o) = &own {
        dirs.push(o.clone());
        dirs.push(o.join("ffmpeg"));
    }
    let in_dirs = |name: &str| dirs.iter().map(|d| d.join(exe(name))).find(|p| p.is_file());

    let yt_dlp = in_dirs("yt-dlp").or_else(|| on_path("yt-dlp"));
    let ffmpeg_dir = dirs
        .iter()
        .find(|d| d.join(exe("ffmpeg")).is_file() && d.join(exe("ffprobe")).is_file())
        .cloned()
        .or_else(|| {
            let f = on_path("ffmpeg")?;
            let d = f.parent()?.to_owned();
            d.join(exe("ffprobe")).is_file().then_some(d)
        });
    let js_runtime = in_dirs("deno")
        .or_else(|| on_path("deno"))
        .map(|p| format!("deno:{}", p.display()))
        .or_else(|| on_path("node").map(|p| format!("node:{}", p.display())));
    let tools = Tools { yt_dlp, ffmpeg_dir, js_runtime };
    log::debug!("Download tools: {tools:?}");
    tools
}

/// Progress of getting the tools.
pub enum InstallMsg {
    Progress { what: &'static str, done: u64, total: Option<u64> },
    Done(Result<(), String>),
}

/// An HTTP client (rustls with the `ring` backend).
#[allow(deprecated)] // `ring` lacks post-quantum key exchange; fine for fetching tools and pictures.
pub fn agent() -> ureq::Agent {
    let _ = rustls::crypto::ring::default_provider().install_default();
    ureq::Agent::config_builder()
        .timeout_connect(Some(Duration::from_secs(20)))
        .timeout_recv_response(Some(Duration::from_secs(30)))
        .user_agent("Finale music player")
        .build()
        .into()
}

/// Fetch a small text or picture (up to 20 MB).
pub fn fetch_small(url: &str) -> Result<Vec<u8>, String> {
    let mut resp = agent().get(url).call().map_err(|e| e.to_string())?;
    resp.body_mut().with_config().limit(20 * 1024 * 1024).read_to_vec().map_err(|e| e.to_string())
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// The checksum for `file` in a "<sha256>  <name>" list.
pub fn checksum_for(list: &str, file: &str) -> Option<String> {
    list.lines().find_map(|l| {
        let mut parts = l.split_whitespace();
        let sum = parts.next()?;
        let name = parts.next()?.trim_start_matches('*');
        (name == file && sum.len() == 64).then(|| sum.to_lowercase())
    })
}

/// Download `url` into `dest` while hashing it; fails unless the SHA-256
/// matches `expected`.
fn download_checked(
    url: &str,
    dest: &Path,
    expected: &str,
    what: &'static str,
    tx: &Sender<InstallMsg>,
    ctx: &egui::Context,
) -> Result<(), String> {
    log::info!("Downloading {what} from {url}");
    let mut resp = agent().get(url).call().map_err(|e| format!("Couldn't download {what}: {e}"))?;
    let total = resp.body().content_length();
    let mut reader = resp.body_mut().as_reader();
    let part = dest.with_extension("part");
    let mut file = File::create(&part).map_err(|e| format!("Couldn't save {what}: {e}"))?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 256 * 1024];
    let mut done = 0u64;
    let mut last_report = 0u64;
    loop {
        let n = reader.read(&mut buf).map_err(|e| format!("Download of {what} stopped: {e}"))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
        file.write_all(&buf[..n]).map_err(|e| format!("Couldn't save {what}: {e}"))?;
        done += n as u64;
        if done - last_report >= 512 * 1024 {
            last_report = done;
            let _ = tx.send(InstallMsg::Progress { what, done, total });
            ctx.request_repaint();
        }
    }
    drop(file);
    let got = hex(&hasher.finalize());
    log::info!("{what}: {done} bytes, SHA-256 {got} (expected {expected})");
    if got != expected {
        let _ = std::fs::remove_file(&part);
        return Err(format!("The {what} download didn't match its published checksum, so it wasn't used."));
    }
    std::fs::rename(&part, dest).map_err(|e| format!("Couldn't save {what}: {e}"))
}

/// Pull ffmpeg / ffprobe and their DLLs out of the build's zip into `dir`.
fn unpack_ffmpeg(zip_path: &Path, dir: &Path) -> Result<(), String> {
    let file = File::open(zip_path).map_err(|e| e.to_string())?;
    let mut zip = zip::ZipArchive::new(file).map_err(|e| format!("The ffmpeg download is damaged: {e}"))?;
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let mut found = 0;
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i).map_err(|e| e.to_string())?;
        let Some(name) = entry.enclosed_name() else { continue };
        let in_bin = name.parent().and_then(|p| p.file_name()).is_some_and(|p| p == "bin");
        let Some(file_name) = name.file_name().map(|n| n.to_string_lossy().into_owned()) else { continue };
        let lower = file_name.to_lowercase();
        if !entry.is_file() || !in_bin || lower.starts_with("ffplay") {
            continue;
        }
        if !(lower.ends_with(".exe") || lower.ends_with(".dll")) {
            continue;
        }
        let mut out = File::create(dir.join(&file_name)).map_err(|e| e.to_string())?;
        std::io::copy(&mut entry, &mut out).map_err(|e| e.to_string())?;
        if lower == "ffmpeg.exe" || lower == "ffprobe.exe" {
            found += 1;
        }
    }
    if found < 2 {
        return Err("The ffmpeg download didn't contain ffmpeg and ffprobe.".to_owned());
    }
    Ok(())
}

fn install_blocking(tx: &Sender<InstallMsg>, ctx: &egui::Context, need_yt_dlp: bool, need_ffmpeg: bool) -> Result<(), String> {
    if !cfg!(windows) {
        return Err("Install yt-dlp and ffmpeg with your system's package manager, then try again.".to_owned());
    }
    let dir = tools_dir().ok_or("Couldn't find a folder for the tools")?;
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;

    if need_yt_dlp {
        let sums = String::from_utf8_lossy(&fetch_small(YT_DLP_SUMS)?).into_owned();
        let sum = checksum_for(&sums, "yt-dlp.exe").ok_or("yt-dlp's checksum list didn't include yt-dlp.exe")?;
        download_checked(YT_DLP_URL, &dir.join("yt-dlp.exe"), &sum, "yt-dlp", tx, ctx)?;
    }
    if need_ffmpeg {
        let sums = String::from_utf8_lossy(&fetch_small(&format!("{FFMPEG_BASE}checksums.sha256"))?).into_owned();
        let sum = checksum_for(&sums, FFMPEG_ZIP).ok_or("ffmpeg's checksum list didn't include the build")?;
        let zip_path = dir.join(FFMPEG_ZIP);
        download_checked(&format!("{FFMPEG_BASE}{FFMPEG_ZIP}"), &zip_path, &sum, "ffmpeg", tx, ctx)?;
        let _ = tx.send(InstallMsg::Progress { what: "ffmpeg (unpacking)", done: 0, total: None });
        ctx.request_repaint();
        let result = unpack_ffmpeg(&zip_path, &dir.join("ffmpeg"));
        let _ = std::fs::remove_file(&zip_path);
        result?;
    }
    Ok(())
}

/// Get whichever tools are missing, on a background thread.
pub fn install(ctx: egui::Context, have: &Tools) -> Receiver<InstallMsg> {
    let (tx, rx) = mpsc::channel();
    let (need_yt_dlp, need_ffmpeg) = (have.yt_dlp.is_none(), have.ffmpeg_dir.is_none());
    std::thread::spawn(move || {
        log::info!("Getting download tools (yt-dlp: {need_yt_dlp}, ffmpeg: {need_ffmpeg})");
        let result = install_blocking(&tx, &ctx, need_yt_dlp, need_ffmpeg);
        match &result {
            Ok(()) => log::info!("Download tools installed"),
            Err(e) => log::warn!("Getting the download tools failed: {e}"),
        }
        let _ = tx.send(InstallMsg::Done(result));
        ctx.request_repaint();
    });
    rx
}

/// Run `yt-dlp -U` (sites change, and new yt-dlp versions keep up), on a
/// background thread. Answers with a short message.
pub fn update(ctx: egui::Context, tools: &Tools) -> Receiver<Result<String, String>> {
    let (tx, rx) = mpsc::channel();
    let cmd = super::ytdlp::command(tools);
    std::thread::spawn(move || {
        let result = match cmd {
            None => Err("yt-dlp isn't installed".to_owned()),
            Some(mut c) => match c.arg("-U").output() {
                Err(e) => Err(format!("Couldn't start yt-dlp: {e}")),
                Ok(out) => {
                    let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
                    let last = text.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("").trim().to_owned();
                    if out.status.success() {
                        Ok(if last.is_empty() { "yt-dlp is up to date".to_owned() } else { last })
                    } else {
                        Err(super::ytdlp::friendly_error(&text))
                    }
                }
            },
        };
        let _ = tx.send(result);
        ctx.request_repaint();
    });
    rx
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_checksums_in_lists() {
        let list = "aaaa  other.zip\n\
            ac608aee3626b8b2ccc9a7f33b6467687c090578b87b62111b6d4eab5480a5c2  yt-dlp.exe\n\
            B6D4F5DA88C0CBCEC05CB0CB3197ABCB82D8BFE28553EFEEDB69E6CB4370F0EC *ffmpeg.zip\n";
        assert_eq!(
            checksum_for(list, "yt-dlp.exe").as_deref(),
            Some("ac608aee3626b8b2ccc9a7f33b6467687c090578b87b62111b6d4eab5480a5c2")
        );
        assert_eq!(
            checksum_for(list, "ffmpeg.zip").as_deref(),
            Some("b6d4f5da88c0cbcec05cb0cb3197abcb82d8bfe28553efeedb69e6cb4370f0ec")
        );
        assert_eq!(checksum_for(list, "other.zip"), None); // not a real checksum
        assert_eq!(checksum_for(list, "missing.exe"), None);
    }

    #[test]
    fn hashes_like_sha256sum() {
        assert_eq!(hex(&Sha256::digest(b"abc")), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    }

    #[test]
    fn unpacks_only_the_programs_ffmpeg_needs() {
        let dir = std::env::temp_dir().join(format!("finale-tools-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let zip_path = dir.join("f.zip");
        {
            let mut z = zip::ZipWriter::new(File::create(&zip_path).unwrap());
            let opts = zip::write::SimpleFileOptions::default();
            for name in ["build/bin/ffmpeg.exe", "build/bin/ffprobe.exe", "build/bin/ffplay.exe", "build/bin/avcodec-62.dll", "build/doc/readme.txt", "build/lib/x.lib"] {
                z.start_file(name, opts).unwrap();
                z.write_all(name.as_bytes()).unwrap();
            }
            z.finish().unwrap();
        }
        let out = dir.join("ffmpeg");
        unpack_ffmpeg(&zip_path, &out).unwrap();
        let mut names: Vec<String> =
            std::fs::read_dir(&out).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        names.sort();
        assert_eq!(names, ["avcodec-62.dll", "ffmpeg.exe", "ffprobe.exe"]);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
