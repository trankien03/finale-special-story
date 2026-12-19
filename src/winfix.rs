//! Windows only: lets the see-through "Now playing" pop-out really show the
//! desktop behind it.
//!
//! The app draws with the GPU into a DirectComposition layer that keeps its
//! transparency. Under that layer Windows still keeps the window's old GDI
//! surface, which starts out white, so clear pixels showed white. The window
//! uses DWM "blur behind" (set by winit for transparent windows), where black
//! GDI pixels count as clear, so painting that surface black lets the desktop
//! through. The surface can be reset when the window is resized, so this is
//! simply done every frame while the pop-out is open (a tiny window, cheap).

#[cfg(windows)]
mod imp {
    #[repr(C)]
    #[derive(Default)]
    struct Rect {
        left: i32,
        top: i32,
        right: i32,
        bottom: i32,
    }

    type EnumProc = unsafe extern "system" fn(hwnd: isize, lparam: isize) -> i32;

    #[link(name = "user32")]
    unsafe extern "system" {
        fn EnumThreadWindows(thread_id: u32, f: EnumProc, lparam: isize) -> i32;
        fn GetClassNameW(hwnd: isize, buf: *mut u16, len: i32) -> i32;
        fn IsWindowVisible(hwnd: isize) -> i32;
        fn GetDC(hwnd: isize) -> isize;
        fn ReleaseDC(hwnd: isize, dc: isize) -> i32;
        fn GetClientRect(hwnd: isize, rect: *mut Rect) -> i32;
        fn FillRect(dc: isize, rect: *const Rect, brush: isize) -> i32;
    }

    #[link(name = "gdi32")]
    unsafe extern "system" {
        fn GetStockObject(which: i32) -> isize;
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentThreadId() -> u32;
    }

    const BLACK_BRUSH: i32 = 4;

    /// winit's window class.
    fn is_winit_window(hwnd: isize) -> bool {
        let mut buf = [0u16; 64];
        // SAFETY: the buffer is valid for its length; a bad handle just returns 0.
        let n = unsafe { GetClassNameW(hwnd, buf.as_mut_ptr(), buf.len() as i32) };
        n > 0 && String::from_utf16_lossy(&buf[..n as usize]) == "Window Class"
    }

    unsafe extern "system" fn visit(hwnd: isize, main: isize) -> i32 {
        // SAFETY: plain Win32 calls on a window handle Windows just gave us.
        unsafe {
            if hwnd != main && IsWindowVisible(hwnd) != 0 && is_winit_window(hwnd) {
                let mut r = Rect::default();
                if GetClientRect(hwnd, &mut r) != 0 {
                    let dc = GetDC(hwnd);
                    if dc != 0 {
                        FillRect(dc, &r, GetStockObject(BLACK_BRUSH));
                        ReleaseDC(hwnd, dc);
                    }
                }
            }
        }
        1 // keep going
    }

    /// Clears the GDI surface of every app window except `main` (all made on
    /// this thread by winit: in practice, the pop-out).
    pub fn clear_backing(main: isize) {
        // SAFETY: enumerates this thread's own windows with a callback that
        // only reads and paints them.
        unsafe {
            EnumThreadWindows(GetCurrentThreadId(), visit, main);
        }
    }
}

/// See the module docs. Does nothing outside Windows.
pub fn clear_popout_backing(main_window: isize) {
    #[cfg(windows)]
    imp::clear_backing(main_window);
    #[cfg(not(windows))]
    let _ = main_window;
}
