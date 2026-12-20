#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HotkeyStatus {
    Active,
    Conflict,
    NotRunning,
}

pub fn run_daemon() {
    #[cfg(windows)]
    {
        windows_impl::run_daemon();
    }
    #[cfg(target_os = "linux")]
    {
        linux_impl::run_daemon();
    }
}

pub fn ensure_daemon_running() {
    if is_daemon_running() {
        return;
    }
    if let Ok(exe) = crate::hotkey::current_launch_exe() {
        let mut cmd = std::process::Command::new(exe);
        cmd.arg("--daemon");
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const DETACHED_PROCESS: u32 = 0x0000_0008;
            const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
            cmd.creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP);
        }
        let _ = cmd.spawn();
    }
}

pub fn is_daemon_running() -> bool {
    #[cfg(windows)]
    {
        windows_impl::is_daemon_running()
    }
    #[cfg(target_os = "linux")]
    {
        linux_impl::is_daemon_running()
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        false
    }
}

pub fn notify_daemon_reload() {
    #[cfg(windows)]
    {
        windows_impl::notify_daemon_reload();
    }
    #[cfg(target_os = "linux")]
    {
        linux_impl::notify_daemon_reload();
    }
}

pub fn notify_daemon_quit() {
    #[cfg(windows)]
    {
        windows_impl::notify_daemon_quit();
    }
    #[cfg(target_os = "linux")]
    {
        linux_impl::notify_daemon_quit();
    }
}

pub fn query_hotkey_status() -> HotkeyStatus {
    #[cfg(windows)]
    {
        windows_impl::query_hotkey_status()
    }
    #[cfg(target_os = "linux")]
    {
        if linux_impl::is_daemon_running() {
            HotkeyStatus::Active
        } else {
            HotkeyStatus::NotRunning
        }
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        HotkeyStatus::NotRunning
    }
}

/// Acquires a single-instance capture guard so pressing the hotkey twice never spawns two overlays.
/// Returns `Some(CaptureGuard)` if this process may proceed, or `None` if a capture is already active.
pub struct CaptureGuard {
    #[cfg(windows)]
    handle: windows_sys::Win32::Foundation::HANDLE,
}

impl CaptureGuard {
    pub fn try_acquire() -> Option<Self> {
        #[cfg(windows)]
        {
            use std::ptr::null;
            use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS};
            use windows_sys::Win32::System::Threading::CreateMutexW;

            let name: Vec<u16> = "Local\\LongScreenshotCaptureMutex\0".encode_utf16().collect();
            unsafe {
                let h = CreateMutexW(null(), 0, name.as_ptr());
                if h.is_null() {
                    return Some(Self { handle: h });
                }
                if GetLastError() == ERROR_ALREADY_EXISTS {
                    CloseHandle(h);
                    return None;
                }
                Some(Self { handle: h })
            }
        }
        #[cfg(not(windows))]
        {
            Some(Self {})
        }
    }
}

#[cfg(windows)]
impl Drop for CaptureGuard {
    fn drop(&mut self) {
        if !self.handle.is_null() {
            unsafe {
                windows_sys::Win32::Foundation::CloseHandle(self.handle);
            }
        }
    }
}

#[cfg(windows)]
mod windows_impl {
    use super::HotkeyStatus;
    use crate::hotkey::parse_hotkey_code;
    use longscreenshot::config::AppConfig;
    use std::cell::RefCell;
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::Foundation::*;
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::System::Threading::CreateMutexW;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        GetAsyncKeyState, RegisterHotKey, UnregisterHotKey, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT,
        MOD_SHIFT, VK_CONTROL, VK_MENU, VK_SHIFT,
    };
    use windows_sys::Win32::UI::Shell::{
        Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY,
        NOTIFYICONDATAW,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::*;

    const CLASS_NAME: &str = "LongScreenshotTrayWnd";
    const HOTKEY_ID: i32 = 1;
    const TRAY_UID: u32 = 1;

    const WM_LS_TRAY: u32 = WM_APP + 1;
    const WM_LS_RELOAD: u32 = WM_APP + 10;
    const WM_LS_QUIT: u32 = WM_APP + 11;
    const WM_LS_STATUS: u32 = WM_APP + 12;
    const WM_LS_TRIGGER: u32 = WM_APP + 13;

    const IDM_CAPTURE: usize = 1001;
    const IDM_HUB: usize = 1002;
    const IDM_EXIT: usize = 1003;

    struct TrayState {
        hwnd: HWND,
        hotkey_str: String,
        hotkey_ok: bool,
        target_mods: u8,
        target_vk: u32,
        hhook: HHOOK,
        last_trigger: std::time::Instant,
        taskbar_msg: u32,
        hicon: HICON,
    }

    thread_local! {
        static TRAY_STATE: RefCell<Option<TrayState>> = const { RefCell::new(None) };
    }

    fn to_wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn find_daemon_hwnd() -> HWND {
        let cls = to_wide(CLASS_NAME);
        unsafe { FindWindowW(cls.as_ptr(), null()) }
    }

    pub fn is_daemon_running() -> bool {
        !find_daemon_hwnd().is_null()
    }

    pub fn notify_daemon_reload() {
        let hwnd = find_daemon_hwnd();
        if !hwnd.is_null() {
            unsafe {
                PostMessageW(hwnd, WM_LS_RELOAD, 0, 0);
            }
        }
    }

    pub fn notify_daemon_quit() {
        let hwnd = find_daemon_hwnd();
        if !hwnd.is_null() {
            unsafe {
                PostMessageW(hwnd, WM_LS_QUIT, 0, 0);
            }
        }
    }

    pub fn query_hotkey_status() -> HotkeyStatus {
        let hwnd = find_daemon_hwnd();
        if hwnd.is_null() {
            return HotkeyStatus::NotRunning;
        }
        let mut result: usize = 0;
        let ok = unsafe {
            SendMessageTimeoutW(
                hwnd,
                WM_LS_STATUS,
                0,
                0,
                SMTO_ABORTIFHUNG | SMTO_NORMAL,
                500,
                &mut result,
            )
        };
        if ok == 0 {
            return HotkeyStatus::NotRunning;
        }
        if result == 1 {
            HotkeyStatus::Active
        } else {
            HotkeyStatus::Conflict
        }
    }

    fn spawn_self(args: &[&str]) {
        if let Ok(exe) = std::env::current_exe() {
            let _ = std::process::Command::new(exe).args(args).spawn();
        }
    }

    unsafe fn fill_nid(hwnd: HWND, hicon: HICON, tip: &str) -> NOTIFYICONDATAW {
        let mut nid: NOTIFYICONDATAW = std::mem::zeroed();
        nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
        nid.hWnd = hwnd;
        nid.uID = TRAY_UID;
        nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
        nid.uCallbackMessage = WM_LS_TRAY;
        nid.hIcon = hicon;
        let tip_w: Vec<u16> = tip.encode_utf16().take(127).collect();
        for (dst, &ch) in nid.szTip.iter_mut().zip(tip_w.iter()) {
            *dst = ch;
        }
        nid
    }

    unsafe fn add_or_modify_tray(hwnd: HWND, msg: u32) {
        TRAY_STATE.with(|cell| {
            if let Some(st) = cell.borrow().as_ref() {
                let status = if st.hotkey_ok {
                    format!("LongScreenshot ({})", st.hotkey_str)
                } else {
                    format!("LongScreenshot ({} busy)", st.hotkey_str)
                };
                let nid = fill_nid(hwnd, st.hicon, &status);
                Shell_NotifyIconW(msg, &nid);
            }
        });
    }

    unsafe fn remove_tray(hwnd: HWND) {
        let mut nid: NOTIFYICONDATAW = std::mem::zeroed();
        nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
        nid.hWnd = hwnd;
        nid.uID = TRAY_UID;
        Shell_NotifyIconW(NIM_DELETE, &nid);
    }

    unsafe extern "system" fn ll_keyboard_proc(
        ncode: i32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        if ncode >= 0 && (wparam as u32 == WM_KEYDOWN || wparam as u32 == WM_SYSKEYDOWN) {
            let kb = &*(lparam as *const KBDLLHOOKSTRUCT);
            // Ignore injected keystrokes and check key match
            if (kb.flags & 0x10) == 0 {
                let mut matched_hwnd: HWND = null_mut();
                TRAY_STATE.with(|cell| {
                    if let Some(st) = cell.borrow_mut().as_mut() {
                        if kb.vkCode == st.target_vk && st.target_mods != 0 {
                            let need_ctrl = (st.target_mods & 0x02) != 0;
                            let need_shift = (st.target_mods & 0x01) != 0;
                            let need_alt = (st.target_mods & 0x04) != 0;

                            let ctrl_down = (GetAsyncKeyState(VK_CONTROL as i32) as u16 & 0x8000) != 0;
                            let shift_down = (GetAsyncKeyState(VK_SHIFT as i32) as u16 & 0x8000) != 0;
                            let alt_down = (GetAsyncKeyState(VK_MENU as i32) as u16 & 0x8000) != 0;

                            if ctrl_down == need_ctrl
                                && shift_down == need_shift
                                && alt_down == need_alt
                                && st.last_trigger.elapsed()
                                    >= std::time::Duration::from_millis(350)
                            {
                                st.last_trigger = std::time::Instant::now();
                                matched_hwnd = st.hwnd;
                            }
                        }
                    }
                });
                if !matched_hwnd.is_null() {
                    PostMessageW(matched_hwnd, WM_LS_TRIGGER, 0, 0);
                    return 1;
                }
            }
        }
        CallNextHookEx(null_mut(), ncode, wparam, lparam)
    }

    unsafe fn unregister_hotkey_and_hook(hwnd: HWND) {
        UnregisterHotKey(hwnd, HOTKEY_ID);
        TRAY_STATE.with(|cell| {
            if let Some(st) = cell.borrow_mut().as_mut() {
                if !st.hhook.is_null() {
                    UnhookWindowsHookEx(st.hhook);
                    st.hhook = null_mut();
                }
            }
        });
    }

    unsafe fn register_current_hotkey(hwnd: HWND) {
        unregister_hotkey_and_hook(hwnd);
        let cfg = AppConfig::load();
        let mut ok = false;
        let mut raw_mods = 0u8;
        let mut vk = 0u32;
        let mut new_hook: HHOOK = null_mut();

        if let Some(hk_code) = parse_hotkey_code(&cfg.hotkey) {
            raw_mods = (hk_code >> 8) as u8;
            vk = (hk_code & 0xFF) as u32;
            let mut fs_mods = MOD_NOREPEAT;
            if raw_mods & 0x02 != 0 {
                fs_mods |= MOD_CONTROL;
            }
            if raw_mods & 0x01 != 0 {
                fs_mods |= MOD_SHIFT;
            }
            if raw_mods & 0x04 != 0 {
                fs_mods |= MOD_ALT;
            }
            ok = RegisterHotKey(hwnd, HOTKEY_ID, fs_mods, vk) != 0;

            // If RegisterHotKey is blocked (e.g. ERROR_HOTKEY_ALREADY_REGISTERED from Explorer/another app),
            // automatically install a low-level keyboard hook so the shortcut works reliably anyway.
            if !ok {
                let hinst = GetModuleHandleW(null());
                new_hook = SetWindowsHookExW(WH_KEYBOARD_LL, Some(ll_keyboard_proc), hinst, 0);
                if !new_hook.is_null() {
                    ok = true;
                }
            }
        }

        TRAY_STATE.with(|cell| {
            if let Some(st) = cell.borrow_mut().as_mut() {
                st.hwnd = hwnd;
                st.hotkey_str = cfg.hotkey;
                st.hotkey_ok = ok;
                st.target_mods = raw_mods;
                st.target_vk = vk;
                st.hhook = new_hook;
            }
        });
    }

    unsafe fn show_context_menu(hwnd: HWND) {
        let menu = CreatePopupMenu();
        if menu.is_null() {
            return;
        }
        let hk_str = TRAY_STATE.with(|c| {
            c.borrow()
                .as_ref()
                .map(|s| s.hotkey_str.clone())
                .unwrap_or_else(|| "Ctrl+Alt+E".to_string())
        });
        let cap_label = to_wide(&format!("Start Capture ({hk_str})"));
        let hub_label = to_wide("Open Control Hub");
        let exit_label = to_wide("Exit");

        AppendMenuW(menu, MF_STRING, IDM_CAPTURE, cap_label.as_ptr());
        AppendMenuW(menu, MF_STRING, IDM_HUB, hub_label.as_ptr());
        AppendMenuW(menu, MF_SEPARATOR, 0, null());
        AppendMenuW(menu, MF_STRING, IDM_EXIT, exit_label.as_ptr());

        let mut pt: POINT = std::mem::zeroed();
        GetCursorPos(&mut pt);
        SetForegroundWindow(hwnd);
        TrackPopupMenu(
            menu,
            TPM_LEFTALIGN | TPM_BOTTOMALIGN | TPM_RIGHTBUTTON,
            pt.x,
            pt.y,
            0,
            hwnd,
            null(),
        );
        PostMessageW(hwnd, WM_NULL, 0, 0);
        DestroyMenu(menu);
    }

    unsafe extern "system" fn tray_wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        let taskbar_msg = TRAY_STATE.with(|c| c.borrow().as_ref().map(|s| s.taskbar_msg).unwrap_or(0));
        if taskbar_msg != 0 && msg == taskbar_msg {
            // Windows Explorer restarted: re-add tray icon and re-register hotkey
            register_current_hotkey(hwnd);
            add_or_modify_tray(hwnd, NIM_ADD);
            return 0;
        }

        match msg {
            WM_HOTKEY => {
                if wparam as i32 == HOTKEY_ID {
                    spawn_self(&["--capture"]);
                }
                0
            }
            WM_LS_TRIGGER => {
                spawn_self(&["--capture"]);
                0
            }
            WM_LS_TRAY => {
                let ev = (lparam & 0xFFFF) as u32;
                match ev {
                    WM_LBUTTONUP | WM_LBUTTONDBLCLK => {
                        spawn_self(&[]);
                    }
                    WM_RBUTTONUP | WM_CONTEXTMENU => {
                        show_context_menu(hwnd);
                    }
                    _ => {}
                }
                0
            }
            WM_COMMAND => {
                match wparam & 0xFFFF {
                    IDM_CAPTURE => spawn_self(&["--capture"]),
                    IDM_HUB => spawn_self(&[]),
                    IDM_EXIT => {
                        remove_tray(hwnd);
                        unregister_hotkey_and_hook(hwnd);
                        DestroyWindow(hwnd);
                    }
                    _ => {}
                }
                0
            }
            WM_LS_RELOAD => {
                register_current_hotkey(hwnd);
                add_or_modify_tray(hwnd, NIM_MODIFY);
                0
            }
            WM_LS_STATUS => {
                let ok = TRAY_STATE.with(|c| c.borrow().as_ref().is_some_and(|s| s.hotkey_ok));
                if ok { 1 } else { 0 }
            }
            WM_LS_QUIT | WM_CLOSE => {
                remove_tray(hwnd);
                unregister_hotkey_and_hook(hwnd);
                DestroyWindow(hwnd);
                0
            }
            WM_DESTROY => {
                PostQuitMessage(0);
                0
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }

    pub fn run_daemon() {
        unsafe {
            let mutex_name = to_wide("Local\\LongScreenshotDaemonMutex");
            let mutex = CreateMutexW(null(), 0, mutex_name.as_ptr());
            if mutex.is_null() || GetLastError() == ERROR_ALREADY_EXISTS {
                if !mutex.is_null() {
                    CloseHandle(mutex);
                }
                return;
            }

            let hinstance = GetModuleHandleW(null());
            let class_name = to_wide(CLASS_NAME);
            let wc = WNDCLASSW {
                style: 0,
                lpfnWndProc: Some(tray_wnd_proc),
                cbClsExtra: 0,
                cbWndExtra: 0,
                hInstance: hinstance,
                hIcon: null_mut(),
                hCursor: null_mut(),
                hbrBackground: null_mut(),
                lpszMenuName: null(),
                lpszClassName: class_name.as_ptr(),
            };
            RegisterClassW(&wc);

            // Load embedded icon resource ID 1 from assets/app.rc
            #[allow(clippy::manual_dangling_ptr)]
            let mut hicon = LoadIconW(hinstance, 1usize as *const u16);
            if hicon.is_null() {
                hicon = LoadIconW(null_mut(), IDI_APPLICATION);
            }
            let taskbar_msg = RegisterWindowMessageW(to_wide("TaskbarCreated").as_ptr());

            TRAY_STATE.with(|c| {
                *c.borrow_mut() = Some(TrayState {
                    hwnd: null_mut(),
                    hotkey_str: String::new(),
                    hotkey_ok: false,
                    target_mods: 0,
                    target_vk: 0,
                    hhook: null_mut(),
                    last_trigger: std::time::Instant::now()
                        - std::time::Duration::from_secs(1),
                    taskbar_msg,
                    hicon,
                });
            });

            let hwnd = CreateWindowExW(
                0,
                class_name.as_ptr(),
                to_wide("LongScreenshot Daemon").as_ptr(),
                WS_OVERLAPPEDWINDOW,
                0,
                0,
                0,
                0,
                null_mut(),
                null_mut(),
                hinstance,
                null(),
            );
            if !hwnd.is_null() {
                register_current_hotkey(hwnd);
                add_or_modify_tray(hwnd, NIM_ADD);

                let mut msg: MSG = std::mem::zeroed();
                while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }

            UnregisterClassW(class_name.as_ptr(), hinstance);
            CloseHandle(mutex);
        }
    }
}

#[cfg(target_os = "linux")]
mod linux_impl {
    use longscreenshot::config::AppConfig;
    use std::path::PathBuf;
    use std::time::Duration;

    fn pid_file() -> PathBuf {
        std::env::temp_dir().join("longscreenshot_daemon.pid")
    }

    pub fn is_daemon_running() -> bool {
        let Ok(txt) = std::fs::read_to_string(pid_file()) else {
            return false;
        };
        let Ok(pid) = txt.trim().parse::<u32>() else {
            return false;
        };
        std::path::Path::new(&format!("/proc/{pid}")).exists()
    }

    pub fn notify_daemon_reload() {
        notify_daemon_quit();
        std::thread::sleep(Duration::from_millis(120));
        super::ensure_daemon_running();
    }

    pub fn notify_daemon_quit() {
        if let Ok(txt) = std::fs::read_to_string(pid_file()) {
            if let Ok(pid) = txt.trim().parse::<i32>() {
                let _ = std::process::Command::new("kill")
                    .arg(pid.to_string())
                    .status();
            }
        }
        let _ = std::fs::remove_file(pid_file());
    }

    pub fn run_daemon() {
        if is_daemon_running() {
            return;
        }
        let _ = std::fs::write(pid_file(), std::process::id().to_string());
        let cfg = AppConfig::load();

        use x11rb::connection::Connection;
        use x11rb::protocol::xproto::*;
        use x11rb::protocol::Event;

        let Ok((conn, screen_num)) = x11rb::connect(None) else {
            let _ = std::fs::remove_file(pid_file());
            return;
        };
        let root = conn.setup().roots[screen_num].root;

        // Parse hotkey modifiers and keysym
        let mut mods = ModMask::from(0u16);
        let mut target_keysym = 0u32;
        for part in cfg.hotkey.split('+').map(|p| p.trim().to_ascii_uppercase()) {
            match part.as_str() {
                "CTRL" | "CONTROL" => mods |= ModMask::CONTROL,
                "ALT" => mods |= ModMask::M1,
                "SHIFT" => mods |= ModMask::SHIFT,
                k if k.len() == 1 => {
                    let b = k.as_bytes()[0].to_ascii_lowercase();
                    target_keysym = b as u32;
                }
                k if k.starts_with('F') => {
                    if let Ok(n) = k[1..].parse::<u32>() {
                        if (1..=12).contains(&n) {
                            target_keysym = 0xFFBD + n;
                        }
                    }
                }
                _ => {}
            }
        }

        if target_keysym != 0 {
            let setup = conn.setup();
            let min_kc = setup.min_keycode;
            let max_kc = setup.max_keycode;
            if let Ok(reply) = conn
                .get_keyboard_mapping(min_kc, max_kc - min_kc + 1)
                .ok()
                .and_then(|c| c.reply().ok())
                .ok_or(())
            {
                let per = reply.keysyms_per_keycode as usize;
                let mut kc = None;
                for i in 0..=(max_kc - min_kc) as usize {
                    if per > 0 && reply.keysyms.get(i * per) == Some(&target_keysym) {
                        kc = Some(min_kc + i as u8);
                        break;
                    }
                }
                if let Some(keycode) = kc {
                    // Grab with/without CapsLock (LOCK) and NumLock (M2)
                    for extra in [ModMask::from(0u16), ModMask::LOCK, ModMask::M2, ModMask::LOCK | ModMask::M2] {
                        let _ = conn.grab_key(
                            false,
                            root,
                            mods | extra,
                            keycode,
                            GrabMode::ASYNC,
                            GrabMode::ASYNC,
                        );
                    }
                    let _ = conn.flush();
                    while let Ok(ev) = conn.wait_for_event() {
                        if let Event::KeyPress(_) = ev {
                            if let Ok(exe) = crate::hotkey::current_launch_exe() {
                                let _ = std::process::Command::new(exe).arg("--capture").spawn();
                            }
                        }
                    }
                }
            }
        }
        let _ = std::fs::remove_file(pid_file());
    }
}
