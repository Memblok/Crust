//! Start Menu shortcut carrying the Cross AppUserModelID.
//!
//! Windows groups taskbar buttons and jump lists by AppUserModelID. The host
//! window is tagged with `Cross.Browser` at runtime, and a per-user Start Menu
//! shortcut with the same ID and icon makes pinning and launching present
//! Cross instead of Firefox.

use crate::window::CROSS_AUMID;
use std::path::{Path, PathBuf};

/// Create or refresh the per-user Start Menu shortcut for Cross.
pub fn ensure_start_menu_shortcut() -> Result<PathBuf, String> {
    let exe = std::env::current_exe().map_err(|e| format!("cannot locate cross.exe: {e}"))?;
    let link = start_menu_link()?;
    create_shortcut(&link, &exe)?;
    Ok(link)
}

fn start_menu_link() -> Result<PathBuf, String> {
    let appdata = std::env::var_os("APPDATA")
        .ok_or_else(|| "APPDATA is not set; cannot locate Start Menu".to_string())?;
    Ok(PathBuf::from(appdata)
        .join("Microsoft")
        .join("Windows")
        .join("Start Menu")
        .join("Programs")
        .join("Cross.lnk"))
}

#[cfg(windows)]
fn create_shortcut(link_path: &Path, exe: &Path) -> Result<(), String> {
    imp::create_shortcut(link_path, exe, CROSS_AUMID)
}

#[cfg(not(windows))]
fn create_shortcut(_link_path: &Path, _exe: &Path) -> Result<(), String> {
    Err("Start Menu shortcuts are only available on Windows".to_string())
}

#[cfg(windows)]
mod imp {
    use std::ffi::{c_void, OsStr};
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;

    type Hr = i32;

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

    const CLSID_SHELL_LINK: Guid = Guid {
        data1: 0x0002_1401,
        data2: 0,
        data3: 0,
        data4: [0xC0, 0, 0, 0, 0, 0, 0, 0x46],
    };
    const IID_ISHELL_LINK_W: Guid = Guid {
        data1: 0x0002_14F9,
        data2: 0,
        data3: 0,
        data4: [0xC0, 0, 0, 0, 0, 0, 0, 0x46],
    };
    const IID_IPERSIST_FILE: Guid = Guid {
        data1: 0x0000_010B,
        data2: 0,
        data3: 0,
        data4: [0xC0, 0, 0, 0, 0, 0, 0, 0x46],
    };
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
    const PKEY_APP_ID: u32 = 5;
    const CLSCTX_INPROC_SERVER: u32 = 1;
    const COINIT_APARTMENTTHREADED: u32 = 2;
    const RPC_E_CHANGED_MODE: Hr = 0x8001_0106u32 as i32;

    #[repr(C)]
    struct IShellLinkWVtable {
        query_interface:
            unsafe extern "system" fn(*mut c_void, *const Guid, *mut *mut c_void) -> Hr,
        add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
        release: unsafe extern "system" fn(*mut c_void) -> u32,
        get_path: unsafe extern "system" fn(*mut c_void, *mut u16, i32, *mut c_void, u32) -> Hr,
        get_id_list: unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> Hr,
        set_id_list: unsafe extern "system" fn(*mut c_void, *mut c_void) -> Hr,
        get_description: unsafe extern "system" fn(*mut c_void, *mut u16, i32) -> Hr,
        set_description: unsafe extern "system" fn(*mut c_void, *const u16) -> Hr,
        get_working_directory: unsafe extern "system" fn(*mut c_void, *mut u16, i32) -> Hr,
        set_working_directory: unsafe extern "system" fn(*mut c_void, *const u16) -> Hr,
        get_arguments: unsafe extern "system" fn(*mut c_void, *mut u16, i32) -> Hr,
        set_arguments: unsafe extern "system" fn(*mut c_void, *const u16) -> Hr,
        get_hotkey: unsafe extern "system" fn(*mut c_void, *mut u16) -> Hr,
        set_hotkey: unsafe extern "system" fn(*mut c_void, u16) -> Hr,
        get_show_cmd: unsafe extern "system" fn(*mut c_void, *mut i32) -> Hr,
        set_show_cmd: unsafe extern "system" fn(*mut c_void, i32) -> Hr,
        get_icon_location: unsafe extern "system" fn(*mut c_void, *mut u16, i32, *mut i32) -> Hr,
        set_icon_location: unsafe extern "system" fn(*mut c_void, *const u16, i32) -> Hr,
        set_relative_path: unsafe extern "system" fn(*mut c_void, *const u16) -> Hr,
        resolve: unsafe extern "system" fn(*mut c_void, *mut c_void, u32) -> Hr,
        set_path: unsafe extern "system" fn(*mut c_void, *const u16) -> Hr,
    }

    #[repr(C)]
    struct IPersistFileVtable {
        query_interface:
            unsafe extern "system" fn(*mut c_void, *const Guid, *mut *mut c_void) -> Hr,
        add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
        release: unsafe extern "system" fn(*mut c_void) -> u32,
        get_class_id: unsafe extern "system" fn(*mut c_void, *mut Guid) -> Hr,
        is_dirty: unsafe extern "system" fn(*mut c_void) -> Hr,
        load: unsafe extern "system" fn(*mut c_void, *const u16, u32) -> Hr,
        save: unsafe extern "system" fn(*mut c_void, *const u16, i32) -> Hr,
        save_completed: unsafe extern "system" fn(*mut c_void, *const u16) -> Hr,
        get_cur_file: unsafe extern "system" fn(*mut c_void, *mut *mut u16) -> Hr,
    }

    #[repr(C)]
    struct IPropertyStoreVtable {
        query_interface:
            unsafe extern "system" fn(*mut c_void, *const Guid, *mut *mut c_void) -> Hr,
        add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
        release: unsafe extern "system" fn(*mut c_void) -> u32,
        get_count: unsafe extern "system" fn(*mut c_void, *mut u32) -> Hr,
        get_at: unsafe extern "system" fn(*mut c_void, u32, *mut PropertyKey) -> Hr,
        get_value:
            unsafe extern "system" fn(*mut c_void, *const PropertyKey, *mut PropVariant) -> Hr,
        set_value:
            unsafe extern "system" fn(*mut c_void, *const PropertyKey, *const PropVariant) -> Hr,
        commit: unsafe extern "system" fn(*mut c_void) -> Hr,
    }

    #[link(name = "ole32")]
    extern "system" {
        fn CoInitializeEx(pvReserved: *mut c_void, dwCoInit: u32) -> Hr;
        fn CoUninitialize();
        fn CoCreateInstance(
            rclsid: *const Guid,
            pUnkOuter: *mut c_void,
            dwClsContext: u32,
            riid: *const Guid,
            ppv: *mut *mut c_void,
        ) -> Hr;
        fn PropVariantClear(pvar: *mut PropVariant) -> Hr;
    }

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn wide_os(text: &OsStr) -> Vec<u16> {
        text.encode_wide().chain(std::iter::once(0)).collect()
    }

    /// Borrow the vtable of a COM object. `object` points at the object, whose
    /// first word is the vtable pointer.
    unsafe fn vtable<'a, T>(object: *mut c_void) -> &'a T {
        &**(object as *const *const T)
    }

    pub fn create_shortcut(link_path: &Path, exe: &Path, aumid: &str) -> Result<(), String> {
        if let Some(dir) = link_path.parent() {
            std::fs::create_dir_all(dir)
                .map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
        }
        let exe_wide = wide_os(exe.as_os_str());
        let exe_dir = wide_os(
            exe.parent()
                .map(|p| p.as_os_str())
                .unwrap_or(OsStr::new("")),
        );
        let link_wide = wide_os(link_path.as_os_str());
        let description = wide("Cross browser");
        let empty = wide("");
        let aumid_wide = wide(aumid);

        unsafe {
            let hr = CoInitializeEx(std::ptr::null_mut(), COINIT_APARTMENTTHREADED);
            let initialized = hr == 0 || hr == 1; // S_OK or S_FALSE
            if hr < 0 && hr != RPC_E_CHANGED_MODE {
                return Err(format!("cannot initialize COM: HRESULT {hr:#x}"));
            }
            let mut link: *mut c_void = std::ptr::null_mut();
            let created = CoCreateInstance(
                &CLSID_SHELL_LINK,
                std::ptr::null_mut(),
                CLSCTX_INPROC_SERVER,
                &IID_ISHELL_LINK_W,
                &mut link,
            );
            let result = if created < 0 || link.is_null() {
                Err(format!("cannot create shell link: HRESULT {created:#x}"))
            } else {
                let vt: &IShellLinkWVtable = vtable(link);
                let mut result = write_link(
                    vt,
                    link,
                    &exe_wide,
                    &exe_dir,
                    &empty,
                    &description,
                    &aumid_wide,
                    &link_wide,
                );
                if result.is_ok() {
                    result = verify_saved(vt, link, &link_wide, &aumid_wide);
                }
                (vt.release)(link);
                result
            };
            if initialized {
                CoUninitialize();
            }
            result
        }
    }

    #[allow(clippy::too_many_arguments)]
    unsafe fn write_link(
        vt: &IShellLinkWVtable,
        link: *mut c_void,
        exe_wide: &[u16],
        exe_dir: &[u16],
        empty: &[u16],
        description: &[u16],
        aumid_wide: &[u16],
        link_wide: &[u16],
    ) -> Result<(), String> {
        let calls = [
            ((vt.set_path)(link, exe_wide.as_ptr()), "SetPath"),
            (
                (vt.set_working_directory)(link, exe_dir.as_ptr()),
                "SetWorkingDirectory",
            ),
            ((vt.set_arguments)(link, empty.as_ptr()), "SetArguments"),
            (
                (vt.set_description)(link, description.as_ptr()),
                "SetDescription",
            ),
            (
                (vt.set_icon_location)(link, exe_wide.as_ptr(), 0),
                "SetIconLocation",
            ),
        ];
        for (hr, name) in calls {
            if hr < 0 {
                return Err(format!("shortcut {name} failed: HRESULT {hr:#x}"));
            }
        }

        let mut store: *mut c_void = std::ptr::null_mut();
        let hr = (vt.query_interface)(link, &IID_IPROPERTYSTORE, &mut store);
        if hr < 0 || store.is_null() {
            return Err(format!("shortcut property store failed: HRESULT {hr:#x}"));
        }
        let store_vt: &IPropertyStoreVtable = vtable(store);
        let key = PropertyKey {
            fmtid: FMTID_APPUSERMODEL,
            pid: PKEY_APP_ID,
        };
        let prop = PropVariant {
            vt: 31, // VT_LPWSTR
            r1: 0,
            r2: 0,
            r3: 0,
            data: [aumid_wide.as_ptr() as usize as u64, 0],
        };
        let set = (store_vt.set_value)(store, &key, &prop);
        let result = if set < 0 {
            Err(format!("shortcut AppUserModelID failed: HRESULT {set:#x}"))
        } else {
            let commit = (store_vt.commit)(store);
            if commit < 0 {
                Err(format!("shortcut commit failed: HRESULT {commit:#x}"))
            } else {
                Ok(())
            }
        };
        (store_vt.release)(store);
        result?;

        let mut persist: *mut c_void = std::ptr::null_mut();
        let hr = (vt.query_interface)(link, &IID_IPERSIST_FILE, &mut persist);
        if hr < 0 || persist.is_null() {
            return Err(format!(
                "shortcut persist interface failed: HRESULT {hr:#x}"
            ));
        }
        let persist_vt: &IPersistFileVtable = vtable(persist);
        let saved = (persist_vt.save)(persist, link_wide.as_ptr(), 1);
        (persist_vt.release)(persist);
        if saved < 0 {
            return Err(format!("cannot save shortcut: HRESULT {saved:#x}"));
        }
        Ok(())
    }

    /// Re-open the saved file and check the AppUserModelID actually persisted.
    unsafe fn verify_saved(
        vt: &IShellLinkWVtable,
        link: *mut c_void,
        link_wide: &[u16],
        aumid_wide: &[u16],
    ) -> Result<(), String> {
        let mut persist: *mut c_void = std::ptr::null_mut();
        let hr = (vt.query_interface)(link, &IID_IPERSIST_FILE, &mut persist);
        if hr < 0 || persist.is_null() {
            return Err(format!("shortcut load interface failed: HRESULT {hr:#x}"));
        }
        let persist_vt: &IPersistFileVtable = vtable(persist);
        let loaded = (persist_vt.load)(persist, link_wide.as_ptr(), 0);
        (persist_vt.release)(persist);
        if loaded < 0 {
            return Err(format!("cannot read back shortcut: HRESULT {loaded:#x}"));
        }
        let mut store: *mut c_void = std::ptr::null_mut();
        let hr = (vt.query_interface)(link, &IID_IPROPERTYSTORE, &mut store);
        if hr < 0 || store.is_null() {
            return Err(format!("shortcut readback store failed: HRESULT {hr:#x}"));
        }
        let store_vt: &IPropertyStoreVtable = vtable(store);
        let key = PropertyKey {
            fmtid: FMTID_APPUSERMODEL,
            pid: PKEY_APP_ID,
        };
        let mut value = PropVariant {
            vt: 0,
            r1: 0,
            r2: 0,
            r3: 0,
            data: [0, 0],
        };
        let got = (store_vt.get_value)(store, &key, &mut value);
        let result = if got < 0 {
            Err(format!("shortcut has no AppUserModelID: HRESULT {got:#x}"))
        } else if value.vt != 31 || value.data[0] == 0 {
            Err("shortcut AppUserModelID is not a string".to_string())
        } else {
            let text_ptr = value.data[0] as usize as *const u16;
            let mut len = 0usize;
            while *text_ptr.add(len) != 0 {
                len += 1;
            }
            let stored = std::slice::from_raw_parts(text_ptr, len);
            let expected = &aumid_wide[..aumid_wide.len() - 1];
            if stored == expected {
                Ok(())
            } else {
                Err("shortcut AppUserModelID does not match Cross.Browser".to_string())
            }
        };
        PropVariantClear(&mut value);
        (store_vt.release)(store);
        result
    }
}

#[cfg(test)]
mod tests {
    #[cfg(windows)]
    #[test]
    fn shortcut_roundtrip_stores_cross_app_id() {
        let dir = std::env::temp_dir().join(format!("cross-shortcut-test-{}", std::process::id()));
        let link = dir.join("Cross.lnk");
        let exe = std::env::current_exe().expect("test exe");
        super::imp::create_shortcut(&link, &exe, crate::window::CROSS_AUMID).expect("create link");
        assert!(link.is_file());
        assert!(std::fs::metadata(&link).expect("metadata").len() > 0);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
