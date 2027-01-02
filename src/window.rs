//! Native window controls for the Gecko window hosting the Cross shell.
//!
//! The web shell cannot minimize or close its own host window through DOM
//! APIs, so the local bridge asks this module to act on the Windows handle
//! owning the host Firefox process.
//!
//! Cross also owns the host window's visible identity: its own icon, title and
//! taskbar AppUserModelID. Gecko keeps rendering the page, while Windows shows
//! Cross as the application.

use std::sync::atomic::{AtomicIsize, AtomicU32, Ordering};

/// Windows AppUserModelID shared by the host window and the Start Menu shortcut.
pub(crate) const CROSS_AUMID: &str = "Cross.Browser";

pub struct HostWindow {
    pid: AtomicU32,
    hwnd: AtomicIsize,
}

impl HostWindow {
    pub fn new() -> Self {
        Self {
            pid: AtomicU32::new(0),
            hwnd: AtomicIsize::new(0),
        }
    }

    /// Attach the host Firefox process after it has been spawned.
    pub fn set_pid(&self, pid: u32) {
        self.pid.store(pid, Ordering::Relaxed);
        self.hwnd.store(0, Ordering::Relaxed);
    }

    /// Re-apply the Cross icon, title and taskbar identity to the host window.
    /// Firefox may reset its title or icon while navigating, so callers run
    /// this again on the host supervision loop.
    pub fn enforce_identity(&self) -> Result<(), String> {
        imp::enforce_identity(self.pid.load(Ordering::Relaxed), &self.hwnd)
    }

    pub fn minimize(&self) -> Result<(), String> {
        imp::minimize(self.pid.load(Ordering::Relaxed), &self.hwnd)
    }

    pub fn close(&self) -> Result<(), String> {
        imp::close(self.pid.load(Ordering::Relaxed), &self.hwnd)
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
    use std::sync::atomic::{AtomicIsize, Ordering as AtomicOrdering};

    type Hwnd = *mut c_void;
    type Handle = *mut c_void;
    type Bool = i32;

    const SW_MINIMIZE: i32 = 6;
    const WM_CLOSE: u32 = 0x0010;
    const WM_SETICON: u32 = 0x0080;
    const WM_GETICON: u32 = 0x007F;
    const ICON_SMALL: usize = 0;
    const ICON_BIG: usize = 1;
    const IMAGE_ICON: u32 = 1;
    const LR_DEFAULTCOLOR: u32 = 0;
    const SM_CXICON: i32 = 11;
    const SM_CXSMICON: i32 = 49;
    const SMTO_ABORTIFHUNG: u32 = 0x0002;
    const TH32CS_SNAPPROCESS: u32 = 0x0000_0002;
    const INVALID_HANDLE_VALUE: Handle = -1isize as Handle;

    const CROSS_TITLE: [u16; 6] = [
        b'C' as u16,
        b'r' as u16,
        b'o' as u16,
        b's' as u16,
        b's' as u16,
        0,
    ];
    const ICON_RESOURCE_ID: usize = 1;
    static BIG_ICON: AtomicIsize = AtomicIsize::new(0);
    static SMALL_ICON: AtomicIsize = AtomicIsize::new(0);
    static AUMID_HWND: AtomicIsize = AtomicIsize::new(0);

    #[repr(C)]
    struct Guid {
        data1: u32,
        data2: u16,
        data3: u16,
        data4: [u8; 8],
    }

    #[repr(C)]
    struct PropertyKey {
        fmtid: Guid,
        pid: u32,
    }

    #[repr(C)]
    struct PropVariant {
        vt: u16,
        r1: u16,
        r2: u16,
        r3: u16,
        data: [u64; 2],
    }

    #[repr(C)]
    struct IPropertyStoreVtable {
        query_interface:
            unsafe extern "system" fn(*mut c_void, *const Guid, *mut *mut c_void) -> i32,
        add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
        release: unsafe extern "system" fn(*mut c_void) -> u32,
        get_count: unsafe extern "system" fn(*mut c_void, *mut u32) -> i32,
        get_at: unsafe extern "system" fn(*mut c_void, u32, *mut PropertyKey) -> i32,
        get_value:
            unsafe extern "system" fn(*mut c_void, *const PropertyKey, *mut PropVariant) -> i32,
        set_value:
            unsafe extern "system" fn(*mut c_void, *const PropertyKey, *const PropVariant) -> i32,
        commit: unsafe extern "system" fn(*mut c_void) -> i32,
    }

    const IID_IPROPERTYSTORE: Guid = Guid {
        data1: 0x886D_8EEB,
        data2: 0x8CF2,
        data3: 0x4446,
        data4: [0x8D, 0x02, 0xCD, 0xBA, 0x1D, 0xBD, 0xCF, 0x99],
    };
    const FMTID_APPUSERMODEL: Guid = Guid {
        data1: 0x9F4C_2855,
        data2: 0x9F79,
        data3: 0x4B39,
        data4: [0xA8, 0xD0, 0xE1, 0xD4, 0x2D, 0xE1, 0xD5, 0xF3],
    };
    // PKEY_AppUserModel_* property ids under FMTID_APPUSERMODEL.
    const PKEY_RELAUNCH_COMMAND: u32 = 2;
    const PKEY_RELAUNCH_ICON: u32 = 3;
    const PKEY_RELAUNCH_NAME: u32 = 4;
    const PKEY_APP_ID: u32 = 5;
    const AUMID: &str = super::CROSS_AUMID;
    const CLSID_TASKBARLIST: Guid = Guid {
        data1: 0x56FD_F344,
        data2: 0xFD6D,
        data3: 0x11D0,
        data4: [0x95, 0x8A, 0x00, 0x60, 0x97, 0xC9, 0xA0, 0x90],
    };
    const IID_ITASKBARLIST: Guid = Guid {
        data1: 0x56FD_F342,
        data2: 0xFD6D,
        data3: 0x11D0,
        data4: [0x95, 0x8A, 0x00, 0x60, 0x97, 0xC9, 0xA0, 0x90],
    };

    #[repr(C)]
    struct ITaskbarListVtable {
        query_interface:
            unsafe extern "system" fn(*mut c_void, *const Guid, *mut *mut c_void) -> i32,
        add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
        release: unsafe extern "system" fn(*mut c_void) -> u32,
        hr_init: unsafe extern "system" fn(*mut c_void) -> i32,
        add_tab: unsafe extern "system" fn(*mut c_void, Hwnd) -> i32,
        delete_tab: unsafe extern "system" fn(*mut c_void, Hwnd) -> i32,
        activate_tab: unsafe extern "system" fn(*mut c_void, Hwnd) -> i32,
        set_active_alt: unsafe extern "system" fn(*mut c_void, Hwnd, Hwnd) -> i32,
    }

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
        fn GetWindowTextW(hWnd: Hwnd, lpString: *mut u16, nMaxCount: i32) -> i32;
        fn IsWindow(hWnd: Hwnd) -> Bool;
        fn SetWindowTextW(hWnd: Hwnd, lpString: *const u16) -> Bool;
        fn LoadImageW(
            hInst: Handle,
            name: *const u16,
            type_: u32,
            cx: i32,
            cy: i32,
            fuLoad: u32,
        ) -> Handle;
        fn DestroyIcon(hIcon: Handle) -> Bool;
        fn SendMessageTimeoutW(
            hWnd: Hwnd,
            msg: u32,
            wParam: usize,
            lParam: isize,
            flags: u32,
            timeout: u32,
            result: *mut usize,
        ) -> isize;
        fn GetSystemMetrics(nIndex: i32) -> i32;
        fn ShowWindow(hWnd: Hwnd, nCmdShow: i32) -> Bool;
        fn PostMessageW(hWnd: Hwnd, msg: u32, wParam: usize, lParam: isize) -> Bool;
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn CreateToolhelp32Snapshot(dwFlags: u32, th32ProcessID: u32) -> Handle;
        fn Process32FirstW(hSnapshot: Handle, lppe: *mut ProcessEntry32W) -> Bool;
        fn Process32NextW(hSnapshot: Handle, lppe: *mut ProcessEntry32W) -> Bool;
        fn CloseHandle(hObject: Handle) -> Bool;
        fn GetModuleHandleW(lpModuleName: *const u16) -> Handle;
    }

    #[link(name = "shell32")]
    extern "system" {
        fn SHGetPropertyStoreForWindow(hwnd: Hwnd, riid: *const Guid, ppv: *mut *mut c_void)
            -> i32;
    }

    #[link(name = "ole32")]
    extern "system" {
        fn CoInitializeEx(pvReserved: *mut c_void, dwCoInit: u32) -> i32;
        fn CoUninitialize();
        fn CoCreateInstance(
            rclsid: *const Guid,
            pUnkOuter: *mut c_void,
            dwClsContext: u32,
            riid: *const Guid,
            ppv: *mut *mut c_void,
        ) -> i32;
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

    /// Reuse the last host handle while it is still valid so the fast startup
    /// branding loop does not enumerate every process on each pass.
    fn window_for_pid_cached(pid: u32, cache: &AtomicIsize) -> Hwnd {
        let cached = cache.load(AtomicOrdering::Relaxed) as Hwnd;
        if !cached.is_null() && unsafe { IsWindow(cached) } != 0 {
            return cached;
        }
        let hwnd = window_for_pid(pid);
        if hwnd.is_null() {
            cache.store(0, AtomicOrdering::Relaxed);
        } else {
            cache.store(hwnd as isize, AtomicOrdering::Relaxed);
        }
        hwnd
    }

    fn require_window(pid: u32, cache: &AtomicIsize) -> Result<Hwnd, String> {
        if pid == 0 {
            return Err("Cross window not found".to_string());
        }
        let hwnd = window_for_pid_cached(pid, cache);
        if hwnd.is_null() {
            Err("Cross window not found".to_string())
        } else {
            Ok(hwnd)
        }
    }

    fn icon_handle(cache: &AtomicIsize, metric: i32) -> Handle {
        let cached = cache.load(AtomicOrdering::Relaxed);
        if cached != 0 {
            return cached as Handle;
        }
        let size = unsafe { GetSystemMetrics(metric) };
        let size = if size > 0 { size } else { 32 };
        let module = unsafe { GetModuleHandleW(std::ptr::null()) };
        let loaded = unsafe {
            LoadImageW(
                module,
                ICON_RESOURCE_ID as *const u16,
                IMAGE_ICON,
                size,
                size,
                LR_DEFAULTCOLOR,
            )
        };
        if loaded.is_null() {
            return std::ptr::null_mut();
        }
        match cache.compare_exchange(
            0,
            loaded as isize,
            AtomicOrdering::Relaxed,
            AtomicOrdering::Relaxed,
        ) {
            Ok(_) => loaded,
            Err(existing) => {
                // Another thread loaded the icon first; release our duplicate.
                unsafe {
                    DestroyIcon(loaded);
                }
                existing as Handle
            }
        }
    }

    #[cfg(test)]
    pub fn icon_resources_available() -> bool {
        !icon_handle(&BIG_ICON, SM_CXICON).is_null()
            && !icon_handle(&SMALL_ICON, SM_CXSMICON).is_null()
    }

    fn set_prop(store: *mut c_void, pid: u32, value: &str) -> bool {
        let vtable = unsafe { *(store as *mut *const IPropertyStoreVtable) };
        let wide: Vec<u16> = value.encode_utf16().chain(std::iter::once(0)).collect();
        let prop = PropVariant {
            vt: 31, // VT_LPWSTR
            r1: 0,
            r2: 0,
            r3: 0,
            data: [wide.as_ptr() as usize as u64, 0],
        };
        let key = PropertyKey {
            fmtid: FMTID_APPUSERMODEL,
            pid,
        };
        let hr = unsafe { ((*vtable).set_value)(store, &key, &prop) };
        hr >= 0
    }

    /// Tag the host window as Cross in the taskbar and jump list. The property
    /// store is stored on the window itself, so it applies across processes.
    fn apply_app_identity(hwnd: Hwnd) {
        let hr = unsafe { CoInitializeEx(std::ptr::null_mut(), 0x2) };
        let initialized = hr == 0 || hr == 1; // S_OK or S_FALSE
        if hr < 0 && hr != 0x8001_0106u32 as i32 {
            // RPC_E_CHANGED_MODE means COM is already usable on this thread.
            return;
        }
        unsafe {
            let mut store: *mut c_void = std::ptr::null_mut();
            let got = SHGetPropertyStoreForWindow(hwnd, &IID_IPROPERTYSTORE, &mut store);
            if got >= 0 && !store.is_null() {
                // Relaunch properties must exist before the explicit AppUserModelID:
                // setting the ID triggers the taskbar refresh and the shell then
                // reads these values when the user pins Cross.
                if let Ok(exe) = std::env::current_exe() {
                    let path = exe.to_string_lossy();
                    set_prop(store, PKEY_RELAUNCH_COMMAND, &format!("\"{path}\""));
                    set_prop(store, PKEY_RELAUNCH_ICON, &format!("{path},0"));
                }
                set_prop(store, PKEY_RELAUNCH_NAME, "Cross");
                set_prop(store, PKEY_APP_ID, AUMID);
                let vtable = *(store as *mut *const IPropertyStoreVtable);
                ((*vtable).commit)(store);
                ((*vtable).release)(store);
            }
            // Re-create the taskbar button so Windows drops Firefox's cached
            // group and reads the Cross relaunch properties written above.
            let mut taskbar: *mut c_void = std::ptr::null_mut();
            if CoCreateInstance(
                &CLSID_TASKBARLIST,
                std::ptr::null_mut(),
                23, // CLSCTX_ALL
                &IID_ITASKBARLIST,
                &mut taskbar,
            ) >= 0
                && !taskbar.is_null()
            {
                let vt = *(taskbar as *mut *const ITaskbarListVtable);
                if ((*vt).hr_init)(taskbar) >= 0 {
                    ((*vt).delete_tab)(taskbar, hwnd);
                    ((*vt).add_tab)(taskbar, hwnd);
                }
                ((*vt).release)(taskbar);
            }
            if initialized {
                CoUninitialize();
            }
        }
    }

    /// Own the host window's icon, title and taskbar identity. Firefox resets
    /// the title when the page title changes, so this stays idempotent.
    pub fn enforce_identity(pid: u32, cache: &AtomicIsize) -> Result<(), String> {
        let hwnd = require_window(pid, cache)?;
        unsafe {
            let mut title = [0u16; 32];
            let len = GetWindowTextW(hwnd, title.as_mut_ptr(), title.len() as i32);
            let already_cross = len == 5 && title[..5] == CROSS_TITLE[..5];
            if !already_cross {
                SetWindowTextW(hwnd, CROSS_TITLE.as_ptr());
            }

            let big = icon_handle(&BIG_ICON, SM_CXICON);
            let small = icon_handle(&SMALL_ICON, SM_CXSMICON);
            let mut result = 0usize;
            let mut current;
            // Only send WM_SETICON when Firefox has swapped our icon back.
            if !big.is_null() {
                current = 0;
                SendMessageTimeoutW(
                    hwnd,
                    WM_GETICON,
                    ICON_BIG,
                    0,
                    SMTO_ABORTIFHUNG,
                    500,
                    &mut current,
                );
                if current != big as usize {
                    SendMessageTimeoutW(
                        hwnd,
                        WM_SETICON,
                        ICON_BIG,
                        big as isize,
                        SMTO_ABORTIFHUNG,
                        500,
                        &mut result,
                    );
                }
            }
            if !small.is_null() {
                current = 0;
                SendMessageTimeoutW(
                    hwnd,
                    WM_GETICON,
                    ICON_SMALL,
                    0,
                    SMTO_ABORTIFHUNG,
                    500,
                    &mut current,
                );
                if current != small as usize {
                    SendMessageTimeoutW(
                        hwnd,
                        WM_SETICON,
                        ICON_SMALL,
                        small as isize,
                        SMTO_ABORTIFHUNG,
                        500,
                        &mut result,
                    );
                }
            }
        }
        let hwnd_key = hwnd as isize;
        if AUMID_HWND.load(AtomicOrdering::Relaxed) != hwnd_key {
            apply_app_identity(hwnd);
            AUMID_HWND.store(hwnd_key, AtomicOrdering::Relaxed);
        }
        Ok(())
    }

    pub fn minimize(pid: u32, cache: &AtomicIsize) -> Result<(), String> {
        let hwnd = require_window(pid, cache)?;
        unsafe {
            ShowWindow(hwnd, SW_MINIMIZE);
        }
        Ok(())
    }

    pub fn close(pid: u32, cache: &AtomicIsize) -> Result<(), String> {
        let hwnd = require_window(pid, cache)?;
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
    use std::sync::atomic::AtomicIsize;

    pub fn enforce_identity(_pid: u32, _cache: &AtomicIsize) -> Result<(), String> {
        Err("window identity is only available on Windows".to_string())
    }

    pub fn minimize(_pid: u32, _cache: &AtomicIsize) -> Result<(), String> {
        Err("window controls are only available on Windows".to_string())
    }

    pub fn close(_pid: u32, _cache: &AtomicIsize) -> Result<(), String> {
        Err("window controls are only available on Windows".to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::HostWindow;

    #[test]
    fn host_window_without_pid_reports_error() {
        let window = HostWindow::new();
        assert!(window.enforce_identity().is_err());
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

    #[cfg(windows)]
    #[test]
    fn embedded_icon_resources_load() {
        assert!(super::imp::icon_resources_available());
    }
}
