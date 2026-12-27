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
    type Handle = *mut c_void;
    type Bool = i32;

    const SW_MINIMIZE: i32 = 6;
    const WM_CLOSE: u32 = 0x0010;
    const TH32CS_SNAPPROCESS: u32 = 0x0000_0002;
    const INVALID_HANDLE_VALUE: Handle = -1isize as Handle;

    #[repr(C)]
    struct ProcessEntry32W {
        dw_size: u32,
        cnt_usage: u32,
        th32_process_id: u32,
        th32_default_heap_id: usize,
        th32_module_id: u32,
        cnt_threads: u32,
        th32_parent_process_id: u32,
        pc_pri_class_base: i32,
        dw_flags: u32,
        sz_exe_file: [u16; 260],
    }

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

    #[link(name = "kernel32")]
    extern "system" {
        fn CreateToolhelp32Snapshot(dwFlags: u32, th32ProcessID: u32) -> Handle;
        fn Process32FirstW(hSnapshot: Handle, lppe: *mut ProcessEntry32W) -> Bool;
        fn Process32NextW(hSnapshot: Handle, lppe: *mut ProcessEntry32W) -> Bool;
        fn CloseHandle(hObject: Handle) -> Bool;
    }

    struct Search {
        pids: Vec<u32>,
        hwnd: isize,
    }

    /// All PIDs in the host process tree. Firefox's launcher spawns the browser
    /// process that actually owns the visible window, so matching only the
    /// spawned PID misses it.
    pub fn descendant_pids(root: u32) -> Vec<u32> {
        let mut pids = vec![root];
        let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
        if snapshot == INVALID_HANDLE_VALUE || snapshot.is_null() {
            return pids;
        }
        let mut entry = ProcessEntry32W {
            dw_size: std::mem::size_of::<ProcessEntry32W>() as u32,
            cnt_usage: 0,
            th32_process_id: 0,
            th32_default_heap_id: 0,
            th32_module_id: 0,
            cnt_threads: 0,
            th32_parent_process_id: 0,
            pc_pri_class_base: 0,
            dw_flags: 0,
            sz_exe_file: [0; 260],
        };
        let mut pairs: Vec<(u32, u32)> = Vec::new();
        unsafe {
            let mut ok = Process32FirstW(snapshot, &mut entry);
            while ok != 0 {
                pairs.push((entry.th32_process_id, entry.th32_parent_process_id));
                ok = Process32NextW(snapshot, &mut entry);
            }
            CloseHandle(snapshot);
        }
        let mut i = 0;
        while i < pids.len() {
            let parent = pids[i];
            for &(pid, ppid) in &pairs {
                if ppid == parent && !pids.contains(&pid) {
                    pids.push(pid);
                }
            }
            i += 1;
        }
        pids
    }

    unsafe extern "system" fn find_main_window(hwnd: Hwnd, lparam: isize) -> Bool {
        let search = &mut *(lparam as *mut Search);
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, &mut pid);
        // Firefox creates helper top-level windows; the visible titled one is
        // the host window the user sees.
        if search.pids.contains(&pid)
            && IsWindowVisible(hwnd) != 0
            && GetWindowTextLengthW(hwnd) > 0
        {
            search.hwnd = hwnd as isize;
            return 0;
        }
        1
    }

    fn window_for_pid(pid: u32) -> Hwnd {
        if pid == 0 {
            return std::ptr::null_mut();
        }
        let mut search = Search {
            pids: descendant_pids(pid),
            hwnd: 0,
        };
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

    #[cfg(windows)]
    #[test]
    fn descendant_lookup_includes_root_process() {
        let pid = std::process::id();
        let pids = super::imp::descendant_pids(pid);
        assert!(pids.contains(&pid));
    }
}
