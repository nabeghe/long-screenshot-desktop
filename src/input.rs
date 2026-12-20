use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum ExitReason {
    None = 0,
    Escape = 1,
    Done = 2,
    Cancelled = 3,
}

impl ExitReason {
    fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::Escape,
            2 => Self::Done,
            3 => Self::Cancelled,
            _ => Self::None,
        }
    }
}

#[derive(Clone)]
pub struct KeyboardController {
    exit_flag: Arc<AtomicBool>,
    reason: Arc<AtomicU8>,
}

impl Default for KeyboardController {
    fn default() -> Self {
        Self::new()
    }
}

impl KeyboardController {
    pub fn new() -> Self {
        Self {
            exit_flag: Arc::new(AtomicBool::new(false)),
            reason: Arc::new(AtomicU8::new(ExitReason::None as u8)),
        }
    }

    pub fn request_exit(&self, reason: ExitReason) {
        self.reason.store(reason as u8, Ordering::SeqCst);
        self.exit_flag.store(true, Ordering::SeqCst);
    }

    pub fn should_exit(&self) -> bool {
        self.exit_flag.load(Ordering::SeqCst)
    }

    pub fn exit_reason(&self) -> ExitReason {
        ExitReason::from_u8(self.reason.load(Ordering::SeqCst))
    }

    pub fn start_escape_listener(&self) {
        let ctrl = self.clone();
        thread::spawn(move || {
            #[cfg(windows)]
            {
                use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
                const VK_ESCAPE: i32 = 0x1B;
                // Wait briefly so an Esc pressed during region selection doesn't trigger immediately
                thread::sleep(Duration::from_millis(250));
                while !ctrl.should_exit() {
                    let state = unsafe { GetAsyncKeyState(VK_ESCAPE) };
                    if (state as u16 & 0x8000) != 0 {
                        ctrl.request_exit(ExitReason::Escape);
                        break;
                    }
                    thread::sleep(Duration::from_millis(25));
                }
            }
            #[cfg(target_os = "linux")]
            {
                use x11rb::connection::Connection;
                use x11rb::protocol::xproto::ConnectionExt;
                if let Ok((conn, _)) = x11rb::connect(None) {
                    // X11 Escape keycode is typically 9, or query keysym 0xFF1B
                    let setup = conn.setup();
                    let min_kc = setup.min_keycode;
                    let max_kc = setup.max_keycode;
                    let esc_kc = conn
                        .get_keyboard_mapping(min_kc, max_kc - min_kc + 1)
                        .ok()
                        .and_then(|c| c.reply().ok())
                        .and_then(|reply| {
                            let per = reply.keysyms_per_keycode as usize;
                            for i in 0..=(max_kc - min_kc) as usize {
                                if per > 0 && reply.keysyms.get(i * per) == Some(&0xFF1B) {
                                    return Some(min_kc + i as u8);
                                }
                            }
                            None
                        })
                        .unwrap_or(9);

                    thread::sleep(Duration::from_millis(250));
                    while !ctrl.should_exit() {
                        if let Ok(cookie) = conn.query_keymap() {
                            if let Ok(reply) = cookie.reply() {
                                let byte = (esc_kc / 8) as usize;
                                let bit = esc_kc % 8;
                                if (reply.keys[byte] & (1 << bit)) != 0 {
                                    ctrl.request_exit(ExitReason::Escape);
                                    break;
                                }
                            }
                        }
                        thread::sleep(Duration::from_millis(25));
                    }
                }
            }
        });
    }
}
