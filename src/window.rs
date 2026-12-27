//! Native window controls for the Gecko window hosting the Cross shell.
//!
//! The web shell cannot minimize or close its own host window through DOM
//! APIs, so the local bridge asks this module to act on the Windows handle
//! owning the host Firefox process.

use std::sync::atomic::{AtomicU32, Ordering};

pub struct HostWindow {
    pid: AtomicU32,
}

impl HostWindow {
    pub fn new() -> Self {
        Self {
            pid: AtomicU32::new(0),
        }
    }

    /// Attach the host Firefox process after it has been spawned.
    pub fn set_pid(&self, pid: u32) {
        self.pid.store(pid, Ordering::Relaxed);
    }

    pub fn minimize(&self) -> Result<(), String> {
        imp::minimize(self.pid.load(Ordering::Relaxed))
    }

    pub fn close(&self) -> Result<(), String> {
        imp::close(self.pid.load(Ordering::Relaxed))
    }
}

impl Default for HostWindow {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(windows)]
mod imp {
    use std::ffi::c_void;

    type Hwnd = *mut c_void;
    type Bool = i32;

    const SW_MINIMIZE: i32 = 6;
    const WM_CLOSE: u32 = 0x0010;

    #[link(name = "user32")]
    extern "system" {
        fn EnumWindows(
            lpEnumFunc: Option<unsafe extern "system" fn(Hwnd, isize) -> Bool>,
            lParam: isize,
        ) -> Bool;
        fn GetWindowThreadProcessId(hWnd: Hwnd, lpdwProcessId: *mut u32) -> u32;
        fn IsWindowVisible(hWnd: Hwnd) -> Bool;
        fn GetWindowTextLengthW(hWnd: Hwnd) -> i32;
        fn ShowWindow(hWnd: Hwnd, nCmdShow: i32) -> Bool;
        fn PostMessageW(hWnd: Hwnd, msg: u32, wParam: usize, lParam: isize) -> Bool;
    }

    struct Search {
        pid: u32,
        hwnd: isize,
    }

    unsafe extern "system" fn find_main_window(hwnd: Hwnd, lparam: isize) -> Bool {
        let search = &mut *(lparam as *mut Search);
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, &mut pid);
        // Firefox creates helper top-level windows; the visible titled one is
        // the host window the user sees.
        if pid == search.pid && IsWindowVisible(hwnd) != 0 && GetWindowTextLengthW(hwnd) > 0 {
            search.hwnd = hwnd as isize;
            return 0;
        }
        1
    }

    fn window_for_pid(pid: u32) -> Hwnd {
        if pid == 0 {
            return std::ptr::null_mut();
        }
        let mut search = Search { pid, hwnd: 0 };
        unsafe {
            EnumWindows(
                Some(find_main_window),
                (&mut search as *mut Search) as isize,
            );
        }
        search.hwnd as Hwnd
    }

    fn require_window(pid: u32) -> Result<Hwnd, String> {
        let hwnd = window_for_pid(pid);
        if hwnd.is_null() {
            Err("Cross window not found".to_string())
        } else {
            Ok(hwnd)
        }
    }

    pub fn minimize(pid: u32) -> Result<(), String> {
        let hwnd = require_window(pid)?;
        unsafe {
            ShowWindow(hwnd, SW_MINIMIZE);
        }
        Ok(())
    }

    pub fn close(pid: u32) -> Result<(), String> {
        let hwnd = require_window(pid)?;
        let sent = unsafe { PostMessageW(hwnd, WM_CLOSE, 0, 0) };
        if sent == 0 {
            Err("cannot close Cross window".to_string())
        } else {
            Ok(())
        }
    }
}

#[cfg(not(windows))]
mod imp {
    pub fn minimize(_pid: u32) -> Result<(), String> {
        Err("window controls are only available on Windows".to_string())
    }

    pub fn close(_pid: u32) -> Result<(), String> {
        Err("window controls are only available on Windows".to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::HostWindow;

    #[test]
    fn host_window_without_pid_reports_error() {
        let window = HostWindow::new();
        assert!(window.minimize().is_err());
        assert!(window.close().is_err());
    }
}
