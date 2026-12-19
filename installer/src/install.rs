//! Installing and removing Finale for the current user: files in
//! %LOCALAPPDATA%\Programs, Start menu and desktop shortcuts, and an entry
//! in Windows' installed apps list. No admin rights needed.

use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

/// The app's full name.
pub const APP_NAME: &str = "Finale: Special Story";
/// The name for folders and shortcuts (no ":" allowed there).
pub const SHORT_NAME: &str = "Finale Special Story";
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
const EXE: &str = "finale.exe";
const UNINSTALLER: &str = "uninstall.exe";
#[cfg(windows)]
const REG_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\FinaleSpecialStory";

/// Finale itself, packed by build.rs.
static PAYLOAD: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/payload.zip"));

pub fn default_dir() -> PathBuf {
    dirs::data_local_dir().unwrap_or_else(|| PathBuf::from(r"C:\")).join("Programs").join(SHORT_NAME)
}

fn start_menu_link() -> Option<PathBuf> {
    dirs::data_dir().map(|d| d.join(r"Microsoft\Windows\Start Menu\Programs").join(format!("{SHORT_NAME}.lnk")))
}

fn desktop_link() -> Option<PathBuf> {
    dirs::desktop_dir().map(|d| d.join(format!("{SHORT_NAME}.lnk")))
}

/// Finale's own settings and caches (removed only when asked).
pub fn data_dirs() -> Vec<PathBuf> {
    [dirs::config_dir(), dirs::cache_dir()].into_iter().flatten().map(|d| d.join("Finale")).collect()
}

/// An earlier install, from the installed apps list.
#[derive(Clone, Debug)]
pub struct Installed {
    pub dir: PathBuf,
    pub version: Option<String>,
}

#[cfg(windows)]
pub fn installed() -> Option<Installed> {
    use winreg::RegKey;
    use winreg::enums::HKEY_CURRENT_USER;
    let key = RegKey::predef(HKEY_CURRENT_USER).open_subkey(REG_KEY).ok()?;
    let dir: String = key.get_value("InstallLocation").ok()?;
    let dir = PathBuf::from(dir);
    dir.join(EXE).is_file().then(|| Installed { dir, version: key.get_value("DisplayVersion").ok() })
}

#[cfg(not(windows))]
pub fn installed() -> Option<Installed> {
    None
}

pub struct Options {
    pub dir: PathBuf,
    pub desktop: bool,
    pub start_menu: bool,
}

/// Is a program file free to be replaced (not running)?
fn replaceable(path: &Path) -> bool {
    !path.exists() || OpenOptions::new().write(true).open(path).is_ok()
}

fn shortcut(link: &Path, target: &Path, dir: &Path) -> Result<(), String> {
    let mut sl = mslnk::ShellLink::new(target).map_err(|e| e.to_string())?;
    sl.set_working_dir(Some(dir.to_string_lossy().into_owned()));
    sl.set_name(Some("A music player for your own songs".to_owned()));
    sl.set_icon_location(Some(target.to_string_lossy().into_owned()));
    if let Some(parent) = link.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    sl.create_lnk(link).map_err(|e| e.to_string())
}

/// Install (or update) Finale. `progress` gets 0..1 and a short status.
pub fn install(opts: &Options, progress: &dyn Fn(f32, &str)) -> Result<(), String> {
    if PAYLOAD.is_empty() {
        return Err("This installer was built without Finale inside. Build Finale first, then the installer.".to_owned());
    }
    let dir = &opts.dir;
    std::fs::create_dir_all(dir).map_err(|e| format!("Couldn't create {}: {e}", dir.display()))?;
    let exe = dir.join(EXE);
    if !replaceable(&exe) {
        return Err("Finale is open. Close it, then press Try again.".to_owned());
    }

    // Unpack the app (to a temporary name first, so a failed copy never
    // leaves a broken finale.exe behind).
    progress(0.02, "Unpacking Finale\u{2026}");
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(PAYLOAD)).map_err(|e| format!("The installer is damaged: {e}"))?;
    let mut total_size = 0u64;
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i).map_err(|e| format!("The installer is damaged: {e}"))?;
        let Some(name) = entry.enclosed_name().and_then(|n| n.file_name().map(|f| f.to_owned())) else { continue };
        let size = entry.size().max(1);
        let target = dir.join(&name);
        let part = dir.join(format!("{}.new", name.to_string_lossy()));
        let mut out = File::create(&part).map_err(|e| format!("Couldn't write to {}: {e}", dir.display()))?;
        let mut buf = vec![0u8; 256 * 1024];
        let mut done = 0u64;
        loop {
            let n = entry.read(&mut buf).map_err(|e| format!("The installer is damaged: {e}"))?;
            if n == 0 {
                break;
            }
            out.write_all(&buf[..n]).map_err(|e| format!("Couldn't write to {}: {e}", dir.display()))?;
            done += n as u64;
            progress(0.02 + 0.83 * (done as f32 / size as f32).min(1.0), "Unpacking Finale\u{2026}");
        }
        drop(out);
        std::fs::rename(&part, &target).map_err(|e| {
            let _ = std::fs::remove_file(&part);
            format!("Couldn't replace {}: {e}", target.display())
        })?;
        total_size += done;
    }

    // The installer itself becomes the uninstaller.
    progress(0.88, "Adding the uninstaller\u{2026}");
    let me = std::env::current_exe().map_err(|e| e.to_string())?;
    let uninstaller = dir.join(UNINSTALLER);
    if me != uninstaller {
        std::fs::copy(&me, &uninstaller).map_err(|e| format!("Couldn't add the uninstaller: {e}"))?;
    }
    total_size += std::fs::metadata(&uninstaller).map(|m| m.len()).unwrap_or(0);

    progress(0.93, "Adding shortcuts\u{2026}");
    for (wanted, link) in [(opts.start_menu, start_menu_link()), (opts.desktop, desktop_link())] {
        let Some(link) = link else { continue };
        if wanted {
            shortcut(&link, &exe, dir).map_err(|e| format!("Couldn't add a shortcut: {e}"))?;
        } else {
            let _ = std::fs::remove_file(&link);
        }
    }

    progress(0.97, "Adding Finale to your installed apps\u{2026}");
    register(dir, total_size)?;
    progress(1.0, "Done");
    Ok(())
}

#[cfg(windows)]
fn register(dir: &Path, bytes: u64) -> Result<(), String> {
    use winreg::RegKey;
    use winreg::enums::HKEY_CURRENT_USER;
    let fail = |e: std::io::Error| format!("Couldn't add Finale to your installed apps: {e}");
    let (key, _) = RegKey::predef(HKEY_CURRENT_USER).create_subkey(REG_KEY).map_err(fail)?;
    let exe = dir.join(EXE);
    let uninstaller = dir.join(UNINSTALLER);
    key.set_value("DisplayName", &APP_NAME).map_err(fail)?;
    key.set_value("DisplayVersion", &VERSION).map_err(fail)?;
    key.set_value("Publisher", &"Finale").map_err(fail)?;
    key.set_value("DisplayIcon", &exe.to_string_lossy().into_owned()).map_err(fail)?;
    key.set_value("InstallLocation", &dir.to_string_lossy().into_owned()).map_err(fail)?;
    key.set_value("UninstallString", &format!("\"{}\" --uninstall", uninstaller.display())).map_err(fail)?;
    key.set_value("NoModify", &1u32).map_err(fail)?;
    key.set_value("NoRepair", &1u32).map_err(fail)?;
    key.set_value("EstimatedSize", &((bytes / 1024) as u32)).map_err(fail)?;
    Ok(())
}

#[cfg(not(windows))]
fn register(_dir: &Path, _bytes: u64) -> Result<(), String> {
    Ok(())
}

/// Remove Finale from `dir`. Only Finale's own files are deleted, never the
/// folder's other contents; `remove_data` also deletes settings and caches.
/// Music files are never touched.
pub fn uninstall(dir: &Path, remove_data: bool) -> Result<(), String> {
    let exe = dir.join(EXE);
    if !replaceable(&exe) {
        return Err("Finale is open. Close it, then press Try again.".to_owned());
    }
    for link in [start_menu_link(), desktop_link()].into_iter().flatten() {
        let _ = std::fs::remove_file(link);
    }
    #[cfg(windows)]
    {
        use winreg::RegKey;
        use winreg::enums::HKEY_CURRENT_USER;
        let _ = RegKey::predef(HKEY_CURRENT_USER).delete_subkey_all(REG_KEY);
    }
    remove_program_files(dir)?;
    if remove_data {
        for d in data_dirs() {
            if d.is_dir() {
                std::fs::remove_dir_all(&d).map_err(|e| format!("Couldn't remove {}: {e}", d.display()))?;
            }
        }
    }
    Ok(())
}

/// Delete Finale's files from `dir`, and the folder only if nothing else is in it.
fn remove_program_files(dir: &Path) -> Result<(), String> {
    for name in [EXE, UNINSTALLER] {
        let path = dir.join(name);
        if path.exists() {
            std::fs::remove_file(&path).map_err(|e| format!("Couldn't remove {}: {e}", path.display()))?;
        }
    }
    let _ = std::fs::remove_dir(dir); // fails (and keeps it) unless empty
    Ok(())
}

/// The uninstaller can't delete itself while it runs, so it runs from a
/// copy in the temp folder. Returns true if it handed over to that copy.
pub fn hand_over_to_temp_copy(dir: &Path) -> bool {
    let Ok(me) = std::env::current_exe() else { return false };
    if !me.starts_with(dir) {
        return false;
    }
    let copy = std::env::temp_dir().join(format!("finale-uninstall-{}.exe", std::process::id()));
    if std::fs::copy(&me, &copy).is_err() {
        return false;
    }
    std::process::Command::new(&copy)
        .arg("--uninstall")
        .arg("--dir")
        .arg(dir)
        .arg("--temp-copy")
        .spawn()
        .is_ok()
}

/// Delete this temporary uninstaller copy shortly after it exits.
pub fn delete_self_later() {
    let Ok(me) = std::env::current_exe() else { return };
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // Passed as written: cmd doesn't understand Rust's \" escaping.
        let _ = std::process::Command::new("cmd")
            .raw_arg(format!("/c ping 127.0.0.1 -n 3 > nul & del /q \"{}\"", me.display()))
            .creation_flags(0x0800_0000) // no console window
            .spawn();
    }
    #[cfg(not(windows))]
    let _ = std::fs::remove_file(me);
}

/// Start Finale after installing.
pub fn launch(dir: &Path) {
    let _ = std::process::Command::new(dir.join(EXE)).current_dir(dir).spawn();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_are_per_user() {
        let d = default_dir();
        assert!(d.ends_with(r"Programs\Finale Special Story"), "{}", d.display());
        assert!(start_menu_link().unwrap().ends_with(r"Start Menu\Programs\Finale Special Story.lnk"));
        assert!(data_dirs().iter().all(|d| d.ends_with("Finale")));
    }

    #[test]
    fn uninstall_leaves_other_files_alone() {
        let dir = std::env::temp_dir().join(format!("finale-setup-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(EXE), b"x").unwrap();
        std::fs::write(dir.join(UNINSTALLER), b"x").unwrap();
        std::fs::write(dir.join("my notes.txt"), b"keep me").unwrap();
        remove_program_files(&dir).unwrap();
        assert!(!dir.join(EXE).exists() && !dir.join(UNINSTALLER).exists());
        assert!(dir.join("my notes.txt").is_file(), "the folder and its other files stay");
        std::fs::remove_file(dir.join("my notes.txt")).unwrap();
        // An empty folder goes too.
        std::fs::write(dir.join(EXE), b"x").unwrap();
        remove_program_files(&dir).unwrap();
        assert!(!dir.exists());
    }

    #[test]
    fn shortcut_files_are_written() {
        let dir = std::env::temp_dir().join(format!("finale-setup-lnk-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let target = dir.join(EXE);
        std::fs::write(&target, b"x").unwrap();
        let link = dir.join("sub").join("Test.lnk");
        shortcut(&link, &target, &dir).unwrap();
        let bytes = std::fs::read(&link).unwrap();
        assert_eq!(&bytes[..4], &[0x4C, 0, 0, 0], "a .lnk file header");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
