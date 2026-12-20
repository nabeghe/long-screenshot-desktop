use std::path::{Path, PathBuf};

/// Parse a hotkey string like `"Ctrl+Alt+E"` into Windows `(modifiers, vk_code)` word.
/// Returns `None` if no valid modifier+key combination is present.
#[allow(dead_code)]
pub fn parse_hotkey_code(hotkey: &str) -> Option<u16> {
    let mut mods: u8 = 0;
    let mut vk: Option<u8> = None;

    for part in hotkey.split('+').map(|p| p.trim().to_ascii_uppercase()) {
        match part.as_str() {
            "CTRL" | "CONTROL" => mods |= 0x02,
            "SHIFT" => mods |= 0x01,
            "ALT" => mods |= 0x04,
            k if k.len() == 1 => {
                let b = k.as_bytes()[0];
                if b.is_ascii_uppercase() || b.is_ascii_digit() {
                    vk = Some(b);
                }
            }
            k if k.starts_with('F') => {
                if let Ok(num) = k[1..].parse::<u8>() {
                    if (1..=12).contains(&num) {
                        vk = Some(0x70 + num - 1);
                    }
                }
            }
            _ => {}
        }
    }

    let key = vk?;
    if mods == 0 {
        return None;
    }
    Some(((mods as u16) << 8) | (key as u16))
}

#[allow(dead_code)]
pub fn format_hotkey_code(hk: u16) -> String {
    let mods = (hk >> 8) as u8;
    let vk = (hk & 0xFF) as u8;
    let mut parts = Vec::new();
    if mods & 0x02 != 0 {
        parts.push("Ctrl".to_string());
    }
    if mods & 0x01 != 0 {
        parts.push("Shift".to_string());
    }
    if mods & 0x04 != 0 {
        parts.push("Alt".to_string());
    }
    let key = if vk.is_ascii_uppercase() || vk.is_ascii_digit() {
        (vk as char).to_string()
    } else if (0x70..=0x7B).contains(&vk) {
        format!("F{}", vk - 0x70 + 1)
    } else {
        "E".to_string()
    };
    parts.push(key);
    parts.join("+")
}

#[allow(dead_code)]
pub(crate) fn resolve_launch_exe(
    appimage_env: Option<&std::ffi::OsStr>,
    current_exe: PathBuf,
) -> PathBuf {
    if let Some(val) = appimage_env {
        if !val.is_empty() {
            return PathBuf::from(val);
        }
    }
    current_exe
}

/// Returns `true` when running inside a mounted Linux AppImage (`APPIMAGE` env var is set).
#[allow(dead_code)]
pub fn is_running_in_appimage() -> bool {
    #[cfg(target_os = "linux")]
    {
        std::env::var_os("APPIMAGE").is_some_and(|v| !v.is_empty())
    }
    #[cfg(not(target_os = "linux"))]
    {
        false
    }
}

/// Returns the persistent executable path to launch, update, or register in shortcuts.
/// On Linux AppImage runs, prefers the `APPIMAGE` file path over the temporary
/// read-only mount path returned by `std::env::current_exe()`.
pub fn current_launch_exe() -> Result<PathBuf, String> {
    let exe = std::env::current_exe().map_err(|e| format!("current_exe failed: {e}"))?;
    #[cfg(target_os = "linux")]
    {
        let appimage = std::env::var_os("APPIMAGE");
        Ok(resolve_launch_exe(appimage.as_deref(), exe))
    }
    #[cfg(not(target_os = "linux"))]
    {
        Ok(exe)
    }
}

/// Pure helper to detect whether `exe_dir` belongs to a Windows MSI installation
/// (either via an `msi-installed` marker file or by residing inside `Program Files`).
#[allow(dead_code)]
pub(crate) fn is_msi_install_dir(exe_dir: &Path, program_files: Option<&Path>) -> bool {
    if exe_dir.join("msi-installed").exists() {
        return true;
    }
    if let Some(pf) = program_files {
        let exe_s = exe_dir.to_string_lossy().to_ascii_lowercase();
        let pf_s = pf.to_string_lossy().to_ascii_lowercase();
        if !pf_s.is_empty() && exe_s.starts_with(&pf_s) {
            return true;
        }
    }
    false
}

/// Returns `true` when running from a Windows `.msi` installation (e.g. `Program Files`).
#[allow(dead_code)]
pub fn is_msi_install() -> bool {
    #[cfg(windows)]
    {
        let Ok(exe) = std::env::current_exe() else {
            return false;
        };
        let Some(dir) = exe.parent() else {
            return false;
        };
        let pf = std::env::var_os("ProgramFiles").map(PathBuf::from);
        let pf86 = std::env::var_os("ProgramFiles(x86)").map(PathBuf::from);
        is_msi_install_dir(dir, pf.as_deref()) || is_msi_install_dir(dir, pf86.as_deref())
    }
    #[cfg(not(windows))]
    {
        false
    }
}

pub fn is_installed() -> bool {
    #[cfg(windows)]
    {
        windows_impl::shortcut_path().is_some_and(|p| p.exists())
    }
    #[cfg(target_os = "linux")]
    {
        linux_impl::desktop_path().is_some_and(|p| p.exists())
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        false
    }
}

pub fn sync_shortcut_target(hotkey: &str) {
    #[cfg(windows)]
    {
        windows_impl::sync_shortcut_target(hotkey);
    }
    #[cfg(not(windows))]
    {
        let _ = hotkey;
    }
}

pub fn install_shortcut(_hotkey: &str, start_on_login: bool) -> Result<(), String> {
    #[cfg(windows)]
    {
        windows_impl::install_shortcut()?;
        let _ = windows_impl::set_autostart(start_on_login);
        Ok(())
    }
    #[cfg(target_os = "linux")]
    {
        linux_impl::install_desktop()?;
        let _ = linux_impl::set_autostart(start_on_login);
        Ok(())
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        let _ = start_on_login;
        Err("Install shortcut is not supported on this OS".to_string())
    }
}

pub fn set_autostart(enabled: bool) -> Result<(), String> {
    #[cfg(windows)]
    {
        windows_impl::set_autostart(enabled)
    }
    #[cfg(target_os = "linux")]
    {
        linux_impl::set_autostart(enabled)
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        let _ = enabled;
        Ok(())
    }
}

pub fn uninstall_app() -> Result<(), String> {
    crate::tray::notify_daemon_quit();
    if longscreenshot::config::is_portable_mode() {
        if let Some(cfg_file) = longscreenshot::config::config_file_path() {
            if cfg_file.exists() {
                let _ = std::fs::remove_file(&cfg_file);
            }
        }
    } else if let Some(cfg_dir) = longscreenshot::config::config_dir() {
        if cfg_dir.exists() {
            let _ = std::fs::remove_dir_all(&cfg_dir);
        }
    }
    #[cfg(windows)]
    {
        let _ = windows_impl::set_autostart(false);
        windows_impl::uninstall_shortcut()
    }
    #[cfg(target_os = "linux")]
    {
        let _ = linux_impl::set_autostart(false);
        linux_impl::uninstall_desktop()
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        Ok(())
    }
}

pub fn pick_folder(initial: &Path) -> Option<PathBuf> {
    #[cfg(windows)]
    {
        windows_impl::pick_folder(initial)
    }
    #[cfg(target_os = "linux")]
    {
        linux_impl::pick_folder(initial)
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        let _ = initial;
        None
    }
}

pub fn open_url(url: &str) {
    #[cfg(windows)]
    {
        windows_impl::shell_open(url);
    }
    #[cfg(target_os = "linux")]
    {
        let _ = std::process::Command::new("xdg-open").arg(url).spawn();
    }
}

pub fn open_folder(path: &Path) {
    let _ = std::fs::create_dir_all(path);
    #[cfg(windows)]
    {
        windows_impl::shell_open(&path.to_string_lossy());
    }
    #[cfg(target_os = "linux")]
    {
        let _ = std::process::Command::new("xdg-open").arg(path).spawn();
    }
}

pub fn reveal_file_in_explorer(path: &Path) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let _ = std::process::Command::new("explorer.exe")
            .raw_arg(format!("/select,\"{}\"", path.display()))
            .spawn();
    }
    #[cfg(target_os = "linux")]
    {
        if let Some(parent) = path.parent() {
            let _ = std::process::Command::new("xdg-open").arg(parent).spawn();
        }
    }
}

pub fn pick_save_png_path(initial_dir: &Path, default_name: &str) -> Option<PathBuf> {
    #[cfg(windows)]
    {
        windows_impl::pick_save_png_path(initial_dir, default_name)
    }
    #[cfg(target_os = "linux")]
    {
        linux_impl::pick_save_png_path(initial_dir, default_name)
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        let _ = (initial_dir, default_name);
        None
    }
}

#[cfg(windows)]
mod windows_impl {
    use super::*;
    use std::ptr::{null, null_mut};
    use windows_sys::core::{GUID, HRESULT};
    use windows_sys::Win32::Foundation::*;
    use windows_sys::Win32::System::Com::*;
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    pub fn shortcut_path() -> Option<PathBuf> {
        let appdata = std::env::var_os("APPDATA")?;
        Some(
            PathBuf::from(appdata)
                .join("Microsoft")
                .join("Windows")
                .join("Start Menu")
                .join("Programs")
                .join("LongScreenshot.lnk"),
        )
    }

    fn to_wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    #[link(name = "shell32")]
    extern "system" {
        fn ShellExecuteW(
            hwnd: HWND,
            lpOperation: *const u16,
            lpFile: *const u16,
            lpParameters: *const u16,
            lpDirectory: *const u16,
            nShowCmd: i32,
        ) -> isize;
        fn SHBrowseForFolderW(lpbi: *mut BrowseInfoW) -> *mut std::ffi::c_void;
        fn SHGetPathFromIDListW(pidl: *const std::ffi::c_void, pszPath: *mut u16) -> i32;
        fn SHChangeNotify(wEventId: i32, uFlags: u32, dwItem1: *const std::ffi::c_void, dwItem2: *const std::ffi::c_void);
    }

    const SHCNE_DELETE: i32 = 0x0000_0004;
    const SHCNE_UPDATEITEM: i32 = 0x0000_2000;
    const SHCNE_UPDATEDIR: i32 = 0x0000_1000;
    const SHCNF_PATHW: u32 = 0x0005;

    #[repr(C)]
    struct BrowseInfoW {
        hwnd_owner: HWND,
        pidl_root: *const std::ffi::c_void,
        psz_display_name: *mut u16,
        lpsz_title: *const u16,
        ul_flags: u32,
        lpfn: *const std::ffi::c_void,
        lparam: isize,
        i_image: i32,
    }

    pub fn shell_open(target: &str) {
        let op = to_wide("open");
        let file = to_wide(target);
        unsafe {
            ShellExecuteW(
                null_mut(),
                op.as_ptr(),
                file.as_ptr(),
                null(),
                null(),
                SW_SHOWNORMAL,
            );
        }
    }

    pub fn pick_save_png_path(initial_dir: &Path, default_name: &str) -> Option<PathBuf> {
        use windows_sys::Win32::UI::Controls::Dialogs::{
            GetSaveFileNameW, OFN_OVERWRITEPROMPT, OFN_PATHMUSTEXIST, OPENFILENAMEW,
        };
        let _ = std::fs::create_dir_all(initial_dir);
        let mut file_buf = vec![0u16; 512];
        for (dst, ch) in file_buf.iter_mut().zip(default_name.encode_utf16()) {
            *dst = ch;
        }
        let filter: Vec<u16> = "PNG Image (*.png)\0*.png\0\0".encode_utf16().collect();
        let init_dir_w = to_wide(&initial_dir.to_string_lossy());
        let def_ext = to_wide("png");
        let title = to_wide("Save Screenshot As");

        unsafe {
            let mut ofn: OPENFILENAMEW = std::mem::zeroed();
            ofn.lStructSize = std::mem::size_of::<OPENFILENAMEW>() as u32;
            ofn.hwndOwner = null_mut();
            ofn.lpstrFilter = filter.as_ptr();
            ofn.lpstrFile = file_buf.as_mut_ptr();
            ofn.nMaxFile = file_buf.len() as u32;
            ofn.lpstrInitialDir = init_dir_w.as_ptr();
            ofn.lpstrTitle = title.as_ptr();
            ofn.lpstrDefExt = def_ext.as_ptr();
            ofn.Flags = OFN_OVERWRITEPROMPT | OFN_PATHMUSTEXIST;
            if GetSaveFileNameW(&mut ofn) != 0 {
                let len = file_buf.iter().position(|&c| c == 0).unwrap_or(0);
                if len > 0 {
                    return Some(PathBuf::from(String::from_utf16_lossy(&file_buf[..len])));
                }
            }
            None
        }
    }

    pub fn pick_folder(_initial: &Path) -> Option<PathBuf> {
        const BIF_RETURNONLYFSDIRS: u32 = 0x0001;
        const BIF_NEWDIALOGSTYLE: u32 = 0x0040;
        let title = to_wide("Select Screenshots Output Folder");
        let mut display = vec![0u16; 260];
        let mut bi = BrowseInfoW {
            hwnd_owner: null_mut(),
            pidl_root: null(),
            psz_display_name: display.as_mut_ptr(),
            lpsz_title: title.as_ptr(),
            ul_flags: BIF_RETURNONLYFSDIRS | BIF_NEWDIALOGSTYLE,
            lpfn: null(),
            lparam: 0,
            i_image: 0,
        };
        unsafe {
            let hr = CoInitializeEx(null(), COINIT_APARTMENTTHREADED as u32);
            let did_init = hr == S_OK || hr == S_FALSE;
            let pidl = SHBrowseForFolderW(&mut bi);
            let out = if !pidl.is_null() {
                let mut path_buf = vec![0u16; 512];
                let ok = SHGetPathFromIDListW(pidl, path_buf.as_mut_ptr()) != 0;
                CoTaskMemFree(pidl);
                if ok {
                    let len = path_buf.iter().position(|&c| c == 0).unwrap_or(0);
                    Some(PathBuf::from(String::from_utf16_lossy(&path_buf[..len])))
                } else {
                    None
                }
            } else {
                None
            };
            if did_init {
                CoUninitialize();
            }
            out
        }
    }

    #[repr(C)]
    struct IShellLinkWVtbl {
        query_interface:
            unsafe extern "system" fn(*mut std::ffi::c_void, *const GUID, *mut *mut std::ffi::c_void) -> HRESULT,
        add_ref: unsafe extern "system" fn(*mut std::ffi::c_void) -> u32,
        release: unsafe extern "system" fn(*mut std::ffi::c_void) -> u32,
        get_path: unsafe extern "system" fn(*mut std::ffi::c_void, *mut u16, i32, *mut std::ffi::c_void, u32) -> HRESULT,
        get_id_list: unsafe extern "system" fn(*mut std::ffi::c_void, *mut *mut std::ffi::c_void) -> HRESULT,
        set_id_list: unsafe extern "system" fn(*mut std::ffi::c_void, *const std::ffi::c_void) -> HRESULT,
        get_description: unsafe extern "system" fn(*mut std::ffi::c_void, *mut u16, i32) -> HRESULT,
        set_description: unsafe extern "system" fn(*mut std::ffi::c_void, *const u16) -> HRESULT,
        get_working_directory: unsafe extern "system" fn(*mut std::ffi::c_void, *mut u16, i32) -> HRESULT,
        set_working_directory: unsafe extern "system" fn(*mut std::ffi::c_void, *const u16) -> HRESULT,
        get_arguments: unsafe extern "system" fn(*mut std::ffi::c_void, *mut u16, i32) -> HRESULT,
        set_arguments: unsafe extern "system" fn(*mut std::ffi::c_void, *const u16) -> HRESULT,
        get_hotkey: unsafe extern "system" fn(*mut std::ffi::c_void, *mut u16) -> HRESULT,
        set_hotkey: unsafe extern "system" fn(*mut std::ffi::c_void, u16) -> HRESULT,
        get_show_cmd: unsafe extern "system" fn(*mut std::ffi::c_void, *mut i32) -> HRESULT,
        set_show_cmd: unsafe extern "system" fn(*mut std::ffi::c_void, i32) -> HRESULT,
        get_icon_location: unsafe extern "system" fn(*mut std::ffi::c_void, *mut u16, i32, *mut i32) -> HRESULT,
        set_icon_location: unsafe extern "system" fn(*mut std::ffi::c_void, *const u16, i32) -> HRESULT,
        set_relative_path: unsafe extern "system" fn(*mut std::ffi::c_void, *const u16, u32) -> HRESULT,
        resolve: unsafe extern "system" fn(*mut std::ffi::c_void, HWND, u32) -> HRESULT,
        set_path: unsafe extern "system" fn(*mut std::ffi::c_void, *const u16) -> HRESULT,
    }

    #[repr(C)]
    struct IPersistFileVtbl {
        query_interface:
            unsafe extern "system" fn(*mut std::ffi::c_void, *const GUID, *mut *mut std::ffi::c_void) -> HRESULT,
        add_ref: unsafe extern "system" fn(*mut std::ffi::c_void) -> u32,
        release: unsafe extern "system" fn(*mut std::ffi::c_void) -> u32,
        get_class_id: unsafe extern "system" fn(*mut std::ffi::c_void, *mut GUID) -> HRESULT,
        is_dirty: unsafe extern "system" fn(*mut std::ffi::c_void) -> HRESULT,
        load: unsafe extern "system" fn(*mut std::ffi::c_void, *const u16, u32) -> HRESULT,
        save: unsafe extern "system" fn(*mut std::ffi::c_void, *const u16, i32) -> HRESULT,
    }

    const CLSID_SHELL_LINK: GUID = GUID {
        data1: 0x00021401,
        data2: 0x0000,
        data3: 0x0000,
        data4: [0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46],
    };
    const IID_ISHELL_LINK_W: GUID = GUID {
        data1: 0x000214F9,
        data2: 0x0000,
        data3: 0x0000,
        data4: [0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46],
    };
    const IID_IPERSIST_FILE: GUID = GUID {
        data1: 0x0000010B,
        data2: 0x0000,
        data3: 0x0000,
        data4: [0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46],
    };

    pub fn sync_shortcut_target(_hotkey: &str) {
        let Some(lnk) = shortcut_path() else { return };
        if !lnk.exists() {
            return;
        }
        let Ok(exe) = std::env::current_exe() else { return };
        let lnk_w = to_wide(&lnk.to_string_lossy());
        let mut current_target = String::new();
        let mut current_hk: u16 = 0;
        unsafe {
            let hr = CoInitializeEx(null(), COINIT_APARTMENTTHREADED as u32);
            let did_init = hr == S_OK || hr == S_FALSE;
            let mut sl: *mut std::ffi::c_void = null_mut();
            if CoCreateInstance(
                &CLSID_SHELL_LINK,
                null_mut(),
                CLSCTX_INPROC_SERVER,
                &IID_ISHELL_LINK_W,
                &mut sl,
            ) == S_OK
                && !sl.is_null()
            {
                let sl_vt = *(sl as *const *const IShellLinkWVtbl);
                let mut pf: *mut std::ffi::c_void = null_mut();
                if ((*sl_vt).query_interface)(sl, &IID_IPERSIST_FILE, &mut pf) == S_OK
                    && !pf.is_null()
                {
                    let pf_vt = *(pf as *const *const IPersistFileVtbl);
                    if ((*pf_vt).load)(pf as *mut _, lnk_w.as_ptr(), 0) == S_OK {
                        let mut buf = vec![0u16; 512];
                        let _ = ((*sl_vt).get_path)(sl as *mut _, buf.as_mut_ptr(), 512, null_mut(), 0);
                        let len = buf.iter().position(|&c| c == 0).unwrap_or(0);
                        current_target = String::from_utf16_lossy(&buf[..len]);
                        let _ = ((*sl_vt).get_hotkey)(sl as *mut _, &mut current_hk);
                    }
                    ((*pf_vt).release)(pf);
                }
                ((*sl_vt).release)(sl);
            }
            if did_init {
                CoUninitialize();
            }
        }
        // Re-save cleanly if target moved OR if an old Explorer .lnk hotkey is still set
        if !current_target.eq_ignore_ascii_case(&exe.to_string_lossy()) || current_hk != 0 {
            let _ = install_shortcut();
        }
    }

    pub fn set_autostart(enabled: bool) -> Result<(), String> {
        use windows_sys::Win32::System::Registry::{
            RegCloseKey, RegDeleteValueW, RegOpenKeyExW, RegSetValueExW, HKEY, HKEY_CURRENT_USER,
            KEY_WRITE, REG_SZ,
        };
        let subkey = to_wide(r"Software\Microsoft\Windows\CurrentVersion\Run");
        let val_name = to_wide("LongScreenshot");
        unsafe {
            let mut hkey: HKEY = null_mut();
            if RegOpenKeyExW(HKEY_CURRENT_USER, subkey.as_ptr(), 0, KEY_WRITE, &mut hkey) != 0 {
                return Err("Failed to open Windows Run registry key".to_string());
            }
            let res = if enabled {
                let exe = std::env::current_exe().map_err(|e| format!("current_exe failed: {e}"))?;
                let cmd = to_wide(&format!("\"{}\" --daemon", exe.display()));
                let byte_len = (cmd.len() * 2) as u32;
                let st = RegSetValueExW(
                    hkey,
                    val_name.as_ptr(),
                    0,
                    REG_SZ,
                    cmd.as_ptr() as *const u8,
                    byte_len,
                );
                if st == 0 {
                    Ok(())
                } else {
                    Err(format!("RegSetValueExW failed ({st})"))
                }
            } else {
                let _ = RegDeleteValueW(hkey, val_name.as_ptr());
                Ok(())
            };
            RegCloseKey(hkey);
            res
        }
    }

    pub fn install_shortcut() -> Result<(), String> {
        let lnk = shortcut_path().ok_or("APPDATA environment variable not found")?;
        let exe = std::env::current_exe().map_err(|e| format!("current_exe failed: {e}"))?;

        if let Some(parent) = lnk.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("Failed to create Start Menu folder: {e}"))?;
        }
        let lnk_w = to_wide(&lnk.to_string_lossy());
        let exe_w = to_wide(&exe.to_string_lossy());
        let empty_w = to_wide("");
        let desc_w = to_wide("LongScreenshot — Scrolling Screen Capture");
        let dir_w = to_wide(
            &exe.parent()
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_default(),
        );

        unsafe {
            let hr = CoInitializeEx(null(), COINIT_APARTMENTTHREADED as u32);
            let did_init = hr == S_OK || hr == S_FALSE;
            let mut sl: *mut std::ffi::c_void = null_mut();
            let ok = if CoCreateInstance(
                &CLSID_SHELL_LINK,
                null_mut(),
                CLSCTX_INPROC_SERVER,
                &IID_ISHELL_LINK_W,
                &mut sl,
            ) == S_OK
                && !sl.is_null()
            {
                let sl_vt = *(sl as *const *const IShellLinkWVtbl);
                let mut pf: *mut std::ffi::c_void = null_mut();
                let saved = if ((*sl_vt).query_interface)(sl, &IID_IPERSIST_FILE, &mut pf) == S_OK
                    && !pf.is_null()
                {
                    let pf_vt = *(pf as *const *const IPersistFileVtbl);
                    ((*sl_vt).set_path)(sl, exe_w.as_ptr());
                    ((*sl_vt).set_arguments)(sl, empty_w.as_ptr());
                    ((*sl_vt).set_description)(sl, desc_w.as_ptr());
                    ((*sl_vt).set_working_directory)(sl, dir_w.as_ptr());
                    ((*sl_vt).set_icon_location)(sl, exe_w.as_ptr(), 0);
                    // Clear Explorer .lnk hotkey so the native tray daemon owns RegisterHotKey exclusively
                    ((*sl_vt).set_hotkey)(sl, 0);
                    let res = ((*pf_vt).save)(pf, lnk_w.as_ptr(), 1) == S_OK;
                    ((*pf_vt).release)(pf);
                    res
                } else {
                    false
                };
                ((*sl_vt).release)(sl);
                saved
            } else {
                false
            };
            if did_init {
                CoUninitialize();
            }
            if ok {
                SHChangeNotify(SHCNE_UPDATEITEM, SHCNF_PATHW, lnk_w.as_ptr() as _, null());
                if let Some(parent) = lnk.parent() {
                    let p_w = to_wide(&parent.to_string_lossy());
                    SHChangeNotify(SHCNE_UPDATEDIR, SHCNF_PATHW, p_w.as_ptr() as _, null());
                }
                Ok(())
            } else {
                Err("Failed to create Windows Start Menu shortcut".to_string())
            }
        }
    }

    pub fn uninstall_shortcut() -> Result<(), String> {
        if let Some(lnk) = shortcut_path() {
            if lnk.exists() {
                let lnk_w = to_wide(&lnk.to_string_lossy());
                std::fs::remove_file(&lnk)
                    .map_err(|e| format!("Failed to remove shortcut: {e}"))?;
                unsafe {
                    SHChangeNotify(SHCNE_DELETE, SHCNF_PATHW, lnk_w.as_ptr() as _, null());
                    if let Some(parent) = lnk.parent() {
                        let p_w = to_wide(&parent.to_string_lossy());
                        SHChangeNotify(SHCNE_UPDATEDIR, SHCNF_PATHW, p_w.as_ptr() as _, null());
                    }
                }
            }
        }
        Ok(())
    }
}

#[cfg(target_os = "linux")]
mod linux_impl {
    use super::*;

    pub fn desktop_path() -> Option<PathBuf> {
        let home = std::env::var_os("HOME")?;
        Some(
            PathBuf::from(home)
                .join(".local")
                .join("share")
                .join("applications")
                .join("longscreenshot.desktop"),
        )
    }

    fn autostart_path() -> Option<PathBuf> {
        let home = std::env::var_os("HOME")?;
        Some(
            PathBuf::from(home)
                .join(".config")
                .join("autostart")
                .join("longscreenshot.desktop"),
        )
    }

    pub fn set_autostart(enabled: bool) -> Result<(), String> {
        let Some(path) = autostart_path() else {
            return Ok(());
        };
        if !enabled {
            if path.exists() {
                let _ = std::fs::remove_file(&path);
            }
            return Ok(());
        }
        let exe = current_launch_exe()?;
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("Failed to create autostart dir: {e}"))?;
        }
        let body = format!(
            "[Desktop Entry]\nType=Application\nName=LongScreenshot Daemon\nExec=\"{}\" --daemon\nTerminal=false\nX-GNOME-Autostart-enabled=true\n",
            exe.display()
        );
        std::fs::write(&path, body).map_err(|e| format!("Failed to write autostart entry: {e}"))
    }

    pub fn install_desktop() -> Result<(), String> {
        let path = desktop_path().ok_or("HOME environment variable not found")?;
        let exe = current_launch_exe()?;
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("Failed to create applications dir: {e}"))?;
        }
        let body = format!(
            "[Desktop Entry]\nType=Application\nName=LongScreenshot\nComment=Scrolling Screen Capture & Stitcher\nExec=\"{}\"\nTerminal=false\nCategories=Utility;Graphics;\n",
            exe.display()
        );
        std::fs::write(&path, body).map_err(|e| format!("Failed to write .desktop file: {e}"))
    }

    pub fn uninstall_desktop() -> Result<(), String> {
        if let Some(path) = desktop_path() {
            if path.exists() {
                std::fs::remove_file(&path)
                    .map_err(|e| format!("Failed to remove .desktop file: {e}"))?;
            }
        }
        Ok(())
    }

    pub fn pick_save_png_path(initial_dir: &Path, default_name: &str) -> Option<PathBuf> {
        let _ = std::fs::create_dir_all(initial_dir);
        let default_path = initial_dir.join(default_name);
        if let Ok(out) = std::process::Command::new("zenity")
            .args([
                "--file-selection",
                "--save",
                "--confirm-overwrite",
                "--title=Save Screenshot As",
            ])
            .arg(format!("--filename={}", default_path.display()))
            .output()
        {
            if out.status.success() {
                let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
                if !s.is_empty() {
                    return Some(PathBuf::from(s));
                }
            }
        }
        if let Ok(out) = std::process::Command::new("kdialog")
            .args(["--getsavefilename"])
            .arg(&default_path)
            .arg("*.png |PNG Image")
            .output()
        {
            if out.status.success() {
                let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
                if !s.is_empty() {
                    return Some(PathBuf::from(s));
                }
            }
        }
        None
    }

    pub fn pick_folder(initial: &Path) -> Option<PathBuf> {
        if let Ok(out) = std::process::Command::new("zenity")
            .args(["--file-selection", "--directory", "--title=Select Screenshots Folder"])
            .arg(format!("--filename={}/", initial.display()))
            .output()
        {
            if out.status.success() {
                let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
                if !s.is_empty() {
                    return Some(PathBuf::from(s));
                }
            }
        }
        if let Ok(out) = std::process::Command::new("kdialog")
            .args(["--getexistingdirectory"])
            .arg(initial)
            .output()
        {
            if out.status.success() {
                let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
                if !s.is_empty() {
                    return Some(PathBuf::from(s));
                }
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hotkey_parse_and_format_roundtrip() {
        let code = parse_hotkey_code("Ctrl+Alt+E").unwrap();
        assert_eq!(format_hotkey_code(code), "Ctrl+Alt+E");
        let f_code = parse_hotkey_code("Ctrl+Shift+F9").unwrap();
        assert_eq!(format_hotkey_code(f_code), "Ctrl+Shift+F9");
        assert!(parse_hotkey_code("E").is_none());
    }

    #[test]
    fn resolve_launch_exe_prefers_non_empty_appimage() {
        let mounted = PathBuf::from("/tmp/.mount_LongSc123/usr/bin/longscreenshot");
        let appimage = std::ffi::OsStr::new("/home/user/Applications/LongScreenshot.AppImage");
        assert_eq!(
            resolve_launch_exe(Some(appimage), mounted.clone()),
            PathBuf::from("/home/user/Applications/LongScreenshot.AppImage")
        );
        assert_eq!(
            resolve_launch_exe(Some(std::ffi::OsStr::new("")), mounted.clone()),
            mounted
        );
        assert_eq!(resolve_launch_exe(None, mounted.clone()), mounted);
    }

    #[test]
    fn msi_install_dir_detects_program_files_and_marker() {
        let pf = PathBuf::from(r"C:\Program Files");
        let installed = PathBuf::from(r"C:\Program Files\LongScreenshot");
        let portable = PathBuf::from(r"D:\Tools\LongScreenshot");
        assert!(is_msi_install_dir(&installed, Some(&pf)));
        assert!(!is_msi_install_dir(&portable, Some(&pf)));
    }
}
