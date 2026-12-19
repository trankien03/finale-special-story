//! Installing and removing Finale, either for you only (files in
//! %LOCALAPPDATA%\Programs, your Start menu and desktop, no admin rights) or
//! for everyone on the PC (Program Files, the shared Start menu and desktop,
//! admin rights). Either way it gets an entry in Windows' installed apps.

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

/// Who Finale is installed for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    /// Just you: no admin rights needed.
    User,
    /// Everyone on this PC: needs admin rights.
    Machine,
}

fn env_dir(var: &str, fallback: &str) -> PathBuf {
    std::env::var_os(var).map(PathBuf::from).unwrap_or_else(|| PathBuf::from(fallback))
}

impl Scope {
    pub fn default_dir(self) -> PathBuf {
        match self {
            Scope::User => dirs::data_local_dir().unwrap_or_else(|| PathBuf::from(r"C:\")).join("Programs").join(SHORT_NAME),
            // The 64-bit Program Files, even if asked from 32-bit code.
            Scope::Machine => std::env::var_os("ProgramW6432")
                .map(PathBuf::from)
                .unwrap_or_else(|| env_dir("ProgramFiles", r"C:\Program Files"))
                .join(SHORT_NAME),
        }
    }

    fn start_menu_link(self) -> Option<PathBuf> {
        let programs = match self {
            Scope::User => dirs::data_dir()?.join(r"Microsoft\Windows\Start Menu\Programs"),
            Scope::Machine => env_dir("ProgramData", r"C:\ProgramData").join(r"Microsoft\Windows\Start Menu\Programs"),
        };
        Some(programs.join(format!("{SHORT_NAME}.lnk")))
    }

    fn desktop_link(self) -> Option<PathBuf> {
        let desktop = match self {
            Scope::User => dirs::desktop_dir()?,
            Scope::Machine => env_dir("PUBLIC", r"C:\Users\Public").join("Desktop"),
        };
        Some(desktop.join(format!("{SHORT_NAME}.lnk")))
    }

    /// The command-line flag for this scope.
    pub fn flag(self) -> Option<&'static str> {
        match self {
            Scope::User => None,
            Scope::Machine => Some("--all-users"),
        }
    }

    /// Changing it needs admin rights this program doesn't have.
    pub fn needs_elevation(self) -> bool {
        self == Scope::Machine && !crate::elevate::is_elevated()
    }

    #[cfg(windows)]
    fn registry(self) -> winreg::RegKey {
        use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
        winreg::RegKey::predef(match self {
            Scope::User => HKEY_CURRENT_USER,
            Scope::Machine => HKEY_LOCAL_MACHINE,
        })
    }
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
    pub scope: Scope,
}

#[cfg(windows)]
pub fn installed(scope: Scope) -> Option<Installed> {
    let key = scope.registry().open_subkey(REG_KEY).ok()?;
    let dir: String = key.get_value("InstallLocation").ok()?;
    let dir = PathBuf::from(dir);
    dir.join(EXE).is_file().then(|| Installed { dir, version: key.get_value("DisplayVersion").ok(), scope })
}

#[cfg(not(windows))]
pub fn installed(_scope: Scope) -> Option<Installed> {
    None
}

pub struct Options {
    pub dir: PathBuf,
    pub desktop: bool,
    pub start_menu: bool,
    pub scope: Scope,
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
    for (wanted, link) in [(opts.start_menu, opts.scope.start_menu_link()), (opts.desktop, opts.scope.desktop_link())] {
        let Some(link) = link else { continue };
        if wanted {
            shortcut(&link, &exe, dir).map_err(|e| format!("Couldn't add a shortcut: {e}"))?;
        } else {
            let _ = std::fs::remove_file(&link);
        }
    }

    progress(0.97, "Adding Finale to the installed apps\u{2026}");
    register(dir, total_size, opts.scope)?;
    progress(1.0, "Done");
    Ok(())
}

#[cfg(windows)]
fn register(dir: &Path, bytes: u64, scope: Scope) -> Result<(), String> {
    let fail = |e: std::io::Error| format!("Couldn't add Finale to the installed apps: {e}");
    let (key, _) = scope.registry().create_subkey(REG_KEY).map_err(fail)?;
    let exe = dir.join(EXE);
    let uninstaller = dir.join(UNINSTALLER);
    key.set_value("DisplayName", &APP_NAME).map_err(fail)?;
    key.set_value("DisplayVersion", &VERSION).map_err(fail)?;
    key.set_value("Publisher", &"Finale").map_err(fail)?;
    key.set_value("DisplayIcon", &exe.to_string_lossy().into_owned()).map_err(fail)?;
    key.set_value("InstallLocation", &dir.to_string_lossy().into_owned()).map_err(fail)?;
    let flag = scope.flag().map(|f| format!(" {f}")).unwrap_or_default();
    key.set_value("UninstallString", &format!("\"{}\" --uninstall{flag}", uninstaller.display())).map_err(fail)?;
    key.set_value("QuietUninstallString", &format!("\"{}\" --uninstall --silent{flag}", uninstaller.display()))
        .map_err(fail)?;
    key.set_value("NoModify", &1u32).map_err(fail)?;
    key.set_value("NoRepair", &1u32).map_err(fail)?;
    key.set_value("EstimatedSize", &((bytes / 1024) as u32)).map_err(fail)?;
    Ok(())
}

#[cfg(not(windows))]
fn register(_dir: &Path, _bytes: u64, _scope: Scope) -> Result<(), String> {
    Ok(())
}

/// Remove Finale from `dir`. Only Finale's own files are deleted, never the
/// folder's other contents. Settings stay (see [`remove_data`]); music files
/// are never touched.
pub fn uninstall(dir: &Path, scope: Scope) -> Result<(), String> {
    let exe = dir.join(EXE);
    if !replaceable(&exe) {
        return Err("Finale is open. Close it, then press Try again.".to_owned());
    }
    for link in [scope.start_menu_link(), scope.desktop_link()].into_iter().flatten() {
        let _ = std::fs::remove_file(link);
    }
    #[cfg(windows)]
    {
        let _ = scope.registry().delete_subkey_all(REG_KEY);
    }
    remove_program_files(dir)
}

/// Delete your Finale settings, playlists, tag cache and download tools.
pub fn remove_data() -> Result<(), String> {
    for d in data_dirs() {
        if d.is_dir() {
            std::fs::remove_dir_all(&d).map_err(|e| format!("Couldn't remove {}: {e}", d.display()))?;
        }
    }
    Ok(())
}

/// Delete Finale's files from `dir`, and the folder only if nothing else is in it.
/// The running uninstaller (a silent uninstall started from the folder) is
/// deleted a moment after it exits.
fn remove_program_files(dir: &Path) -> Result<(), String> {
    let me = std::env::current_exe().ok();
    for name in [EXE, UNINSTALLER] {
        let path = dir.join(name);
        if me.as_deref() == Some(path.as_path()) {
            delete_later(&path, Some(dir));
        } else if path.exists() {
            std::fs::remove_file(&path).map_err(|e| format!("Couldn't remove {}: {e}", path.display()))?;
        }
    }
    let _ = std::fs::remove_dir(dir); // fails (and keeps it) unless empty
    Ok(())
}

/// The uninstaller can't delete itself while it runs, so it runs from a
/// copy in the temp folder. Returns true if it handed over to that copy.
pub fn hand_over_to_temp_copy(dir: &Path, scope: Scope) -> bool {
    let Ok(me) = std::env::current_exe() else { return false };
    if !me.starts_with(dir) {
        return false;
    }
    let copy = std::env::temp_dir().join(format!("finale-uninstall-{}.exe", std::process::id()));
    if std::fs::copy(&me, &copy).is_err() {
        return false;
    }
    let mut cmd = std::process::Command::new(&copy);
    cmd.arg("--uninstall").arg("--dir").arg(dir).arg("--temp-copy");
    if let Some(f) = scope.flag() {
        cmd.arg(f);
    }
    cmd.spawn().is_ok()
}

/// Delete this temporary uninstaller copy shortly after it exits.
pub fn delete_self_later() {
    if let Ok(me) = std::env::current_exe() {
        delete_later(&me, None);
    }
}

/// Delete `file` (and then the folder `dir`, if empty) a moment from now,
/// after this program has exited.
fn delete_later(file: &Path, dir: Option<&Path>) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let rmdir = dir.map(|d| format!(" & rmdir \"{}\"", d.display())).unwrap_or_default();
        // Passed as written: cmd doesn't understand Rust's \" escaping.
        let _ = std::process::Command::new("cmd")
            .raw_arg(format!("/c ping 127.0.0.1 -n 3 > nul & del /q \"{}\"{rmdir}", file.display()))
            .creation_flags(0x0800_0000) // no console window
            .spawn();
    }
    #[cfg(not(windows))]
    {
        let _ = std::fs::remove_file(file);
        if let Some(d) = dir {
            let _ = std::fs::remove_dir(d);
        }
    }
}

/// Start Finale after installing.
pub fn launch(dir: &Path) {
    let _ = std::process::Command::new(dir.join(EXE)).current_dir(dir).spawn();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_follow_the_scope() {
        let d = Scope::User.default_dir();
        assert!(d.ends_with(r"AppData\Local\Programs\Finale Special Story"), "{}", d.display());
        let d = Scope::Machine.default_dir();
        assert!(d.ends_with(r"Program Files\Finale Special Story"), "{}", d.display());
        let user_menu = Scope::User.start_menu_link().unwrap();
        assert!(user_menu.ends_with(r"Roaming\Microsoft\Windows\Start Menu\Programs\Finale Special Story.lnk"));
        let all_menu = Scope::Machine.start_menu_link().unwrap();
        assert!(all_menu.ends_with(r"ProgramData\Microsoft\Windows\Start Menu\Programs\Finale Special Story.lnk"));
        assert!(Scope::Machine.desktop_link().unwrap().ends_with(r"Public\Desktop\Finale Special Story.lnk"));
        assert_eq!((Scope::User.flag(), Scope::Machine.flag()), (None, Some("--all-users")));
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
