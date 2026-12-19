//! Asking Windows for admin rights (the UAC prompt), only when installing
//! or removing Finale for everyone on the PC. The setup window itself never
//! runs as admin: it starts a second copy of itself, elevated and windowless
//! (`--silent`), and waits for it.

/// Running with admin rights?
#[cfg(windows)]
pub fn is_elevated() -> bool {
    #[link(name = "shell32")]
    unsafe extern "system" {
        fn IsUserAnAdmin() -> i32;
    }
    // SAFETY: takes no arguments and only reads the process token.
    unsafe { IsUserAnAdmin() != 0 }
}

#[cfg(not(windows))]
pub fn is_elevated() -> bool {
    false
}

/// Quote one command-line argument the way Windows programs read them.
pub fn quote(arg: &str) -> String {
    if !arg.is_empty() && !arg.contains([' ', '\t', '"']) {
        return arg.to_owned();
    }
    // Paths can't contain quotes, so only a trailing backslash needs care.
    let mut s = String::from("\"");
    s.push_str(arg);
    if arg.ends_with('\\') {
        s.push('\\');
    }
    s.push('"');
    s
}

/// Run this program again with admin rights and `args`, wait for it, and
/// return its exit code. Fails if the person says No to the prompt.
#[cfg(windows)]
pub fn run_elevated(args: &[String]) -> Result<u32, String> {
    use std::ffi::c_void;

    #[repr(C)]
    struct ShellExecuteInfoW {
        cb_size: u32,
        f_mask: u32,
        hwnd: isize,
        verb: *const u16,
        file: *const u16,
        parameters: *const u16,
        directory: *const u16,
        show: i32,
        inst_app: isize,
        id_list: *mut c_void,
        class: *const u16,
        hkey_class: isize,
        hot_key: u32,
        icon_or_monitor: isize,
        process: isize,
    }
    #[link(name = "shell32")]
    unsafe extern "system" {
        fn ShellExecuteExW(info: *mut ShellExecuteInfoW) -> i32;
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn WaitForSingleObject(handle: isize, ms: u32) -> u32;
        fn GetExitCodeProcess(handle: isize, code: *mut u32) -> i32;
        fn CloseHandle(handle: isize) -> i32;
        fn GetLastError() -> u32;
    }
    const SEE_MASK_NOCLOSEPROCESS: u32 = 0x40;
    const SEE_MASK_NOASYNC: u32 = 0x100;
    const INFINITE: u32 = 0xFFFF_FFFF;
    const ERROR_CANCELLED: u32 = 1223;

    let wide = |s: &str| s.encode_utf16().chain(std::iter::once(0)).collect::<Vec<u16>>();
    let me = std::env::current_exe().map_err(|e| e.to_string())?;
    let file = wide(&me.to_string_lossy());
    let verb = wide("runas");
    let params = wide(&args.iter().map(|a| quote(a)).collect::<Vec<_>>().join(" "));
    let mut info = ShellExecuteInfoW {
        cb_size: std::mem::size_of::<ShellExecuteInfoW>() as u32,
        f_mask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC,
        hwnd: 0,
        verb: verb.as_ptr(),
        file: file.as_ptr(),
        parameters: params.as_ptr(),
        directory: std::ptr::null(),
        show: 0, // SW_HIDE: the elevated copy has no window anyway
        inst_app: 0,
        id_list: std::ptr::null_mut(),
        class: std::ptr::null(),
        hkey_class: 0,
        hot_key: 0,
        icon_or_monitor: 0,
        process: 0,
    };
    // SAFETY: every pointer refers to a NUL-terminated UTF-16 buffer that
    // lives until the call returns; `info` has the layout ShellExecuteExW expects.
    if unsafe { ShellExecuteExW(&mut info) } == 0 {
        // SAFETY: plain query of the calling thread's last error.
        let err = unsafe { GetLastError() };
        return Err(if err == ERROR_CANCELLED {
            "Admin permission was declined, so nothing was changed.".to_owned()
        } else {
            format!("Couldn't ask Windows for admin permission (error {err}).")
        });
    }
    if info.process == 0 {
        return Err("Windows didn't start the admin part of setup.".to_owned());
    }
    let mut code = 1u32;
    // SAFETY: `process` is a valid handle returned by ShellExecuteExW, closed once below.
    unsafe {
        WaitForSingleObject(info.process, INFINITE);
        GetExitCodeProcess(info.process, &mut code);
        CloseHandle(info.process);
    }
    Ok(code)
}

#[cfg(not(windows))]
pub fn run_elevated(_args: &[String]) -> Result<u32, String> {
    Err("Installing for everyone is only supported on Windows.".to_owned())
}

/// Run the elevated, windowless copy with `args` (plus a result file) and
/// turn its answer into Ok / the error it reported.
pub fn run_elevated_setup(mut args: Vec<String>) -> Result<(), String> {
    let result = std::env::temp_dir().join(format!("finale-setup-result-{}.txt", std::process::id()));
    let _ = std::fs::remove_file(&result);
    args.push("--result-file".to_owned());
    args.push(result.to_string_lossy().into_owned());
    let code = run_elevated(&args)?;
    let text = std::fs::read_to_string(&result).unwrap_or_default();
    let _ = std::fs::remove_file(&result);
    match (code, text.trim()) {
        (0, _) => Ok(()),
        (_, t) if !t.is_empty() => Err(t.trim_start_matches("error: ").to_owned()),
        (c, _) => Err(format!("The admin part of setup failed (code {c}).")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arguments_are_quoted_for_windows() {
        assert_eq!(quote("--silent"), "--silent");
        assert_eq!(quote(r"C:\Program Files\Finale Special Story"), r#""C:\Program Files\Finale Special Story""#);
        assert_eq!(quote(r"C:\Some Dir\"), r#""C:\Some Dir\\""#);
        assert_eq!(quote(""), r#""""#);
    }
}
