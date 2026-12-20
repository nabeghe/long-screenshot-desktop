use crate::capture::Region;

#[cfg_attr(target_os = "linux", allow(dead_code))]
pub const SELECT_HINT: &str = "Drag a box around the area to capture  (Esc to cancel)";
#[cfg_attr(target_os = "linux", allow(dead_code))]
pub const ACCENT_RGB: (u8, u8, u8) = (92, 164, 156);

pub fn clamp_selection(
    x0: i32,
    y0: i32,
    x1: i32,
    y1: i32,
    screen_left: i32,
    screen_top: i32,
    screen_right: i32,
    screen_bottom: i32,
) -> Option<Region> {
    let left = screen_left.max(x0.min(x1));
    let top = screen_top.max(y0.min(y1));
    let right = screen_right.min(x0.max(x1));
    let bottom = screen_bottom.min(y0.max(y1));
    if right <= left || bottom <= top {
        return None;
    }
    Some(Region {
        left,
        top,
        width: right - left,
        height: bottom - top,
    })
}

pub fn select_region() -> Option<Region> {
    #[cfg(windows)]
    {
        windows_impl::select_region()
    }
    #[cfg(target_os = "linux")]
    {
        linux_impl::select_region()
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        None
    }
}

pub struct CaptureVeil {
    #[cfg(windows)]
    inner: windows_impl::VeilHandle,
    #[cfg(target_os = "linux")]
    inner: linux_impl::VeilHandle,
}

impl CaptureVeil {
    pub fn show_around(region: Region) -> Self {
        #[cfg(windows)]
        {
            Self {
                inner: windows_impl::VeilHandle::spawn(region),
            }
        }
        #[cfg(target_os = "linux")]
        {
            Self {
                inner: linux_impl::VeilHandle::spawn(region),
            }
        }
    }

    pub fn set_visible(&self, visible: bool) {
        #[cfg(any(windows, target_os = "linux"))]
        self.inner.set_visible(visible);
    }

    pub fn close(&self) {
        #[cfg(any(windows, target_os = "linux"))]
        self.inner.close();
    }
}

#[cfg(windows)]
mod windows_impl {
    use super::*;
    use std::cell::RefCell;
    use std::ptr::{null, null_mut};
    use std::sync::atomic::{AtomicIsize, Ordering};
    use std::sync::Arc;
    use std::thread;
    use std::time::Duration;
    use windows_sys::Win32::Foundation::*;
    use windows_sys::Win32::Graphics::Gdi::*;
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        GetAsyncKeyState, ReleaseCapture, SetCapture, SetFocus, VK_ESCAPE,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::*;

    fn to_wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    const ACCENT_COLORREF: u32 =
        (ACCENT_RGB.0 as u32) | ((ACCENT_RGB.1 as u32) << 8) | ((ACCENT_RGB.2 as u32) << 16);

    struct SelectState {
        v_left: i32,
        v_top: i32,
        v_width: i32,
        v_height: i32,
        dragging: bool,
        start: (i32, i32),
        end: (i32, i32),
        result: Option<Region>,
    }

    thread_local! {
        static SELECT_STATE: RefCell<Option<SelectState>> = const { RefCell::new(None) };
    }

    unsafe extern "system" fn select_wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        match msg {
            WM_LBUTTONDOWN => {
                let x = (lparam & 0xFFFF) as i16 as i32;
                let y = ((lparam >> 16) & 0xFFFF) as i16 as i32;
                SELECT_STATE.with(|s| {
                    if let Some(st) = s.borrow_mut().as_mut() {
                        st.dragging = true;
                        st.start = (x, y);
                        st.end = (x, y);
                    }
                });
                SetCapture(hwnd);
                InvalidateRect(hwnd, null(), 0);
                0
            }
            WM_MOUSEMOVE => {
                let x = (lparam & 0xFFFF) as i16 as i32;
                let y = ((lparam >> 16) & 0xFFFF) as i16 as i32;
                let mut need_paint = false;
                SELECT_STATE.with(|s| {
                    if let Some(st) = s.borrow_mut().as_mut() {
                        if st.dragging {
                            st.end = (x, y);
                            need_paint = true;
                        }
                    }
                });
                if need_paint {
                    InvalidateRect(hwnd, null(), 0);
                }
                0
            }
            WM_LBUTTONUP => {
                let x = (lparam & 0xFFFF) as i16 as i32;
                let y = ((lparam >> 16) & 0xFFFF) as i16 as i32;
                ReleaseCapture();
                SELECT_STATE.with(|s| {
                    if let Some(st) = s.borrow_mut().as_mut() {
                        if st.dragging {
                            st.dragging = false;
                            st.end = (x, y);
                            st.result = clamp_selection(
                                st.v_left + st.start.0,
                                st.v_top + st.start.1,
                                st.v_left + st.end.0,
                                st.v_top + st.end.1,
                                st.v_left,
                                st.v_top,
                                st.v_left + st.v_width,
                                st.v_top + st.v_height,
                            );
                        }
                    }
                });
                DestroyWindow(hwnd);
                0
            }
            WM_KEYDOWN | WM_SYSKEYDOWN => {
                if wparam as u16 == VK_ESCAPE {
                    KillTimer(hwnd, 1);
                    ReleaseCapture();
                    DestroyWindow(hwnd);
                }
                0
            }
            WM_TIMER => {
                if wparam == 1 && (GetAsyncKeyState(VK_ESCAPE as i32) as u16 & 0x8000) != 0 {
                    KillTimer(hwnd, 1);
                    ReleaseCapture();
                    DestroyWindow(hwnd);
                }
                0
            }
            WM_PAINT => {
                let mut ps: PAINTSTRUCT = std::mem::zeroed();
                let hdc = BeginPaint(hwnd, &mut ps);
                let mut rect: RECT = std::mem::zeroed();
                GetClientRect(hwnd, &mut rect);
                let w = rect.right - rect.left;
                let h = rect.bottom - rect.top;

                let mem_dc = CreateCompatibleDC(hdc);
                let bmp = CreateCompatibleBitmap(hdc, w, h);
                let old_bmp = SelectObject(mem_dc, bmp as _);

                let black_brush = GetStockObject(BLACK_BRUSH) as HBRUSH;
                FillRect(mem_dc, &rect, black_brush);

                SELECT_STATE.with(|s| {
                    if let Some(st) = s.borrow().as_ref() {
                        if !st.dragging {
                            let font_name = to_wide("Segoe UI");
                            let font = CreateFontW(
                                -36,
                                0,
                                0,
                                0,
                                FW_BOLD as i32,
                                0,
                                0,
                                0,
                                DEFAULT_CHARSET as u32,
                                OUT_DEFAULT_PRECIS as u32,
                                CLIP_DEFAULT_PRECIS as u32,
                                CLEARTYPE_QUALITY as u32,
                                DEFAULT_PITCH as u32,
                                font_name.as_ptr(),
                            );
                            let old_font = SelectObject(mem_dc, font as _);
                            SetTextColor(mem_dc, 0x00FFFFFF);
                            SetBkMode(mem_dc, TRANSPARENT as i32);
                            let mut hint = to_wide(SELECT_HINT);
                            let mut draw_rect = rect;
                            DrawTextW(
                                mem_dc,
                                hint.as_mut_ptr(),
                                -1,
                                &mut draw_rect,
                                DT_CENTER | DT_VCENTER | DT_SINGLELINE,
                            );
                            SelectObject(mem_dc, old_font);
                            DeleteObject(font as _);
                        } else {
                            let pen = CreatePen(PS_SOLID as i32, 2, ACCENT_COLORREF);
                            let old_pen = SelectObject(mem_dc, pen as _);
                            let null_brush = GetStockObject(NULL_BRUSH);
                            let old_brush = SelectObject(mem_dc, null_brush);
                            let l = st.start.0.min(st.end.0);
                            let t = st.start.1.min(st.end.1);
                            let r = st.start.0.max(st.end.0);
                            let b = st.start.1.max(st.end.1);
                            Rectangle(mem_dc, l, t, r, b);
                            SelectObject(mem_dc, old_brush);
                            SelectObject(mem_dc, old_pen);
                            DeleteObject(pen as _);
                        }
                    }
                });

                BitBlt(hdc, 0, 0, w, h, mem_dc, 0, 0, SRCCOPY);
                SelectObject(mem_dc, old_bmp);
                DeleteObject(bmp as _);
                DeleteDC(mem_dc);
                EndPaint(hwnd, &ps);
                0
            }
            WM_DESTROY => {
                PostQuitMessage(0);
                0
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }

    pub fn select_region() -> Option<Region> {
        unsafe {
            let v_left = GetSystemMetrics(SM_XVIRTUALSCREEN);
            let v_top = GetSystemMetrics(SM_YVIRTUALSCREEN);
            let v_width = GetSystemMetrics(SM_CXVIRTUALSCREEN);
            let v_height = GetSystemMetrics(SM_CYVIRTUALSCREEN);

            SELECT_STATE.with(|s| {
                *s.borrow_mut() = Some(SelectState {
                    v_left,
                    v_top,
                    v_width,
                    v_height,
                    dragging: false,
                    start: (0, 0),
                    end: (0, 0),
                    result: None,
                });
            });

            let hinstance = GetModuleHandleW(null());
            let class_name = to_wide("LongScreenshotRegionSelect");
            let cursor = LoadCursorW(null_mut(), IDC_CROSS);

            let wc = WNDCLASSW {
                style: CS_HREDRAW | CS_VREDRAW,
                lpfnWndProc: Some(select_wnd_proc),
                cbClsExtra: 0,
                cbWndExtra: 0,
                hInstance: hinstance,
                hIcon: null_mut(),
                hCursor: cursor,
                hbrBackground: GetStockObject(BLACK_BRUSH) as HBRUSH,
                lpszMenuName: null(),
                lpszClassName: class_name.as_ptr(),
            };
            RegisterClassW(&wc);

            let title = to_wide("Select Region");
            let hwnd = CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
                class_name.as_ptr(),
                title.as_ptr(),
                WS_POPUP,
                v_left,
                v_top,
                v_width,
                v_height,
                null_mut(),
                null_mut(),
                hinstance,
                null(),
            );
            if hwnd.is_null() {
                return None;
            }

            SetLayeredWindowAttributes(hwnd, 0, 102, LWA_ALPHA);
            ShowWindow(hwnd, SW_SHOW);

            // Background-spawned --capture processes may be blocked by Windows' foreground lock;
            // temporarily attach to the foreground thread so Esc/keyboard focus lands on the overlay.
            let fg = GetForegroundWindow();
            let cur_tid = windows_sys::Win32::System::Threading::GetCurrentThreadId();
            let fg_tid = if !fg.is_null() {
                GetWindowThreadProcessId(fg, null_mut())
            } else {
                0
            };
            if fg_tid != 0 && fg_tid != cur_tid {
                windows_sys::Win32::System::Threading::AttachThreadInput(fg_tid, cur_tid, 1);
                SetForegroundWindow(hwnd);
                BringWindowToTop(hwnd);
                SetFocus(hwnd);
                windows_sys::Win32::System::Threading::AttachThreadInput(fg_tid, cur_tid, 0);
            } else {
                SetForegroundWindow(hwnd);
                SetFocus(hwnd);
            }

            // Fallback Esc timer in case foreground is an elevated window that refuses focus
            SetTimer(hwnd, 1, 25, None);

            let mut msg: MSG = std::mem::zeroed();
            while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }

            UnregisterClassW(class_name.as_ptr(), hinstance);
            let res = SELECT_STATE.with(|s| s.borrow_mut().take().and_then(|st| st.result));
            if res.is_some() {
                thread::sleep(Duration::from_millis(80));
            }
            res
        }
    }

    struct VeilHole {
        x: i32,
        y: i32,
        w: i32,
        h: i32,
    }

    thread_local! {
        static VEIL_HOLE: RefCell<Option<VeilHole>> = const { RefCell::new(None) };
    }

    unsafe extern "system" fn veil_wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        match msg {
            WM_PAINT => {
                let mut ps: PAINTSTRUCT = std::mem::zeroed();
                let hdc = BeginPaint(hwnd, &mut ps);
                let mut rect: RECT = std::mem::zeroed();
                GetClientRect(hwnd, &mut rect);
                let black_brush = GetStockObject(BLACK_BRUSH) as HBRUSH;
                FillRect(hdc, &rect, black_brush);

                VEIL_HOLE.with(|cell| {
                    if let Some(hole) = cell.borrow().as_ref() {
                        let pen = CreatePen(PS_SOLID as i32, 2, ACCENT_COLORREF);
                        let old_pen = SelectObject(hdc, pen as _);
                        let old_brush = SelectObject(hdc, GetStockObject(NULL_BRUSH));
                        // 1px outside the hole so the accent border never enters the capture box
                        Rectangle(
                            hdc,
                            hole.x - 1,
                            hole.y - 1,
                            hole.x + hole.w + 1,
                            hole.y + hole.h + 1,
                        );
                        SelectObject(hdc, old_brush);
                        SelectObject(hdc, old_pen);
                        DeleteObject(pen as _);
                    }
                });
                EndPaint(hwnd, &ps);
                0
            }
            WM_CLOSE => {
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

    pub struct VeilHandle {
        hwnd: Arc<AtomicIsize>,
    }

    impl VeilHandle {
        pub fn spawn(region: Region) -> Self {
            let hwnd_cell = Arc::new(AtomicIsize::new(0));
            let hwnd_out = Arc::clone(&hwnd_cell);

            thread::spawn(move || unsafe {
                let v_left = GetSystemMetrics(SM_XVIRTUALSCREEN);
                let v_top = GetSystemMetrics(SM_YVIRTUALSCREEN);
                let v_width = GetSystemMetrics(SM_CXVIRTUALSCREEN);
                let v_height = GetSystemMetrics(SM_CYVIRTUALSCREEN);

                let hole = VeilHole {
                    x: region.left - v_left,
                    y: region.top - v_top,
                    w: region.width,
                    h: region.height,
                };
                VEIL_HOLE.with(|c| {
                    *c.borrow_mut() = Some(VeilHole {
                        x: hole.x,
                        y: hole.y,
                        w: hole.w,
                        h: hole.h,
                    });
                });

                let hinstance = GetModuleHandleW(null());
                let class_name = to_wide("LongScreenshotVeil");
                let wc = WNDCLASSW {
                    style: CS_HREDRAW | CS_VREDRAW,
                    lpfnWndProc: Some(veil_wnd_proc),
                    cbClsExtra: 0,
                    cbWndExtra: 0,
                    hInstance: hinstance,
                    hIcon: null_mut(),
                    hCursor: null_mut(),
                    hbrBackground: GetStockObject(BLACK_BRUSH) as HBRUSH,
                    lpszMenuName: null(),
                    lpszClassName: class_name.as_ptr(),
                };
                RegisterClassW(&wc);

                let title = to_wide("Capture Veil");
                let hwnd = CreateWindowExW(
                    WS_EX_LAYERED
                        | WS_EX_TRANSPARENT
                        | WS_EX_TOPMOST
                        | WS_EX_TOOLWINDOW
                        | WS_EX_NOACTIVATE,
                    class_name.as_ptr(),
                    title.as_ptr(),
                    WS_POPUP,
                    v_left,
                    v_top,
                    v_width,
                    v_height,
                    null_mut(),
                    null_mut(),
                    hinstance,
                    null(),
                );
                if hwnd.is_null() {
                    return;
                }

                SetLayeredWindowAttributes(hwnd, 0, 120, LWA_ALPHA);

                // Subtract the capture hole from the veil region so it is never obscured or occluded
                let full_rgn = CreateRectRgn(0, 0, v_width, v_height);
                let hole_rgn = CreateRectRgn(hole.x, hole.y, hole.x + hole.w, hole.y + hole.h);
                CombineRgn(full_rgn, full_rgn, hole_rgn, RGN_DIFF);
                DeleteObject(hole_rgn as _);
                SetWindowRgn(hwnd, full_rgn, 1);

                ShowWindow(hwnd, SW_SHOWNA);
                hwnd_cell.store(hwnd as isize, Ordering::SeqCst);

                let mut msg: MSG = std::mem::zeroed();
                while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
                UnregisterClassW(class_name.as_ptr(), hinstance);
            });

            Self { hwnd: hwnd_out }
        }

        pub fn set_visible(&self, visible: bool) {
            let raw = self.hwnd.load(Ordering::SeqCst);
            if raw != 0 {
                unsafe {
                    ShowWindowAsync(raw as HWND, if visible { SW_SHOWNA } else { SW_HIDE });
                }
            }
        }

        pub fn close(&self) {
            let raw = self.hwnd.load(Ordering::SeqCst);
            if raw != 0 {
                unsafe {
                    PostMessageW(raw as HWND, WM_CLOSE, 0, 0);
                }
            }
        }
    }
}

#[cfg(target_os = "linux")]
mod linux_impl {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;
    use std::thread;
    use std::time::Duration;
    use x11rb::connection::Connection;
    use x11rb::protocol::shape::{self, ConnectionExt as ShapeExt};
    use x11rb::protocol::xproto::*;
    use x11rb::protocol::Event;

    pub fn select_region() -> Option<Region> {
        let (conn, screen_num) = x11rb::connect(None).ok()?;
        let screen = &conn.setup().roots[screen_num];
        let root = screen.root;
        let width = screen.width_in_pixels;
        let height = screen.height_in_pixels;

        let win = conn.generate_id().ok()?;
        let values = CreateWindowAux::new()
            .override_redirect(1)
            .event_mask(
                EventMask::BUTTON_PRESS
                    | EventMask::BUTTON_RELEASE
                    | EventMask::POINTER_MOTION
                    | EventMask::KEY_PRESS
                    | EventMask::EXPOSURE,
            );
        conn.create_window(
            x11rb::COPY_FROM_PARENT as u8,
            win,
            root,
            0,
            0,
            width,
            height,
            0,
            WindowClass::INPUT_OUTPUT,
            screen.root_visual,
            &values,
        )
        .ok()?;

        // Set _NET_WM_WINDOW_OPACITY to ~40%
        if let Ok(atom) = conn.intern_atom(false, b"_NET_WM_WINDOW_OPACITY").ok()?.reply() {
            let opacity: u32 = (0.4 * u32::MAX as f64) as u32;
            let _ = conn.change_property(
                PropMode::REPLACE,
                win,
                atom.atom,
                AtomEnum::CARDINAL,
                32,
                1,
                &opacity.to_ne_bytes(),
            );
        }

        let gc = conn.generate_id().ok()?;
        let _ = conn.create_gc(
            gc,
            win,
            &CreateGCAux::new()
                .foreground(0x005CA49C)
                .line_width(2)
                .subwindow_mode(SubwindowMode::INCLUDE_INFERIORS),
        );

        let _ = conn.map_window(win);
        let _ = conn.set_input_focus(InputFocus::POINTER_ROOT, win, x11rb::CURRENT_TIME);
        let _ = conn.grab_pointer(
            false,
            win,
            EventMask::BUTTON_PRESS | EventMask::BUTTON_RELEASE | EventMask::POINTER_MOTION,
            GrabMode::ASYNC,
            GrabMode::ASYNC,
            x11rb::NONE,
            x11rb::NONE,
            x11rb::CURRENT_TIME,
        );
        let _ = conn.flush();

        let mut start: Option<(i32, i32)> = None;
        let mut result = None;

        loop {
            let Ok(event) = conn.wait_for_event() else {
                break;
            };
            match event {
                Event::ButtonPress(e) if e.detail == 1 => {
                    start = Some((e.root_x as i32, e.root_y as i32));
                }
                Event::MotionNotify(e) => {
                    if let Some(st) = start {
                        let end = (e.root_x as i32, e.root_y as i32);
                        let _ = conn.clear_area(false, win, 0, 0, width, height);
                        let l = st.0.min(end.0) as i16;
                        let t = st.1.min(end.1) as i16;
                        let w = (st.0 - end.0).unsigned_abs() as u16;
                        let h = (st.1 - end.1).unsigned_abs() as u16;
                        let _ = conn.poly_rectangle(win, gc, &[Rectangle { x: l, y: t, width: w, height: h }]);
                        let _ = conn.flush();
                    }
                }
                Event::ButtonRelease(e) if e.detail == 1 => {
                    let end = (e.root_x as i32, e.root_y as i32);
                    if let Some(st) = start {
                        result = clamp_selection(
                            st.0,
                            st.1,
                            end.0,
                            end.1,
                            0,
                            0,
                            width as i32,
                            height as i32,
                        );
                    }
                    break;
                }
                Event::KeyPress(e) if e.detail == 9 => {
                    break;
                }
                _ => {}
            }
        }

        let _ = conn.ungrab_pointer(x11rb::CURRENT_TIME);
        let _ = conn.destroy_window(win);
        let _ = conn.flush();
        if result.is_some() {
            thread::sleep(Duration::from_millis(80));
        }
        result
    }

    pub struct VeilHandle {
        visible: Arc<AtomicBool>,
        closed: Arc<AtomicBool>,
    }

    impl VeilHandle {
        pub fn spawn(region: Region) -> Self {
            let visible = Arc::new(AtomicBool::new(true));
            let closed = Arc::new(AtomicBool::new(false));
            let vis_c = Arc::clone(&visible);
            let cls_c = Arc::clone(&closed);

            thread::spawn(move || {
                let Ok((conn, screen_num)) = x11rb::connect(None) else {
                    return;
                };
                let screen = &conn.setup().roots[screen_num];
                let root = screen.root;
                let sw = screen.width_in_pixels as i16;
                let sh = screen.height_in_pixels as i16;

                let Ok(win) = conn.generate_id() else { return };
                let _ = conn.create_window(
                    x11rb::COPY_FROM_PARENT as u8,
                    win,
                    root,
                    0,
                    0,
                    sw as u16,
                    sh as u16,
                    0,
                    WindowClass::INPUT_OUTPUT,
                    screen.root_visual,
                    &CreateWindowAux::new()
                        .override_redirect(1)
                        .background_pixel(screen.black_pixel),
                );
                if let Ok(Ok(atom)) = conn.intern_atom(false, b"_NET_WM_WINDOW_OPACITY").map(|c| c.reply()) {
                    let opacity: u32 = (0.47 * u32::MAX as f64) as u32;
                    let _ = conn.change_property(
                        PropMode::REPLACE,
                        win,
                        atom.atom,
                        AtomEnum::CARDINAL,
                        32,
                        1,
                        &opacity.to_ne_bytes(),
                    );
                }

                // Cut out the capture region via XShape bounding rectangles (4 strips around the hole)
                let rx = region.left as i16;
                let ry = region.top as i16;
                let rw = region.width as i16;
                let rh = region.height as i16;
                let rects = [
                    Rectangle { x: 0, y: 0, width: sw as u16, height: ry.max(0) as u16 },
                    Rectangle { x: 0, y: ry + rh, width: sw as u16, height: (sh - (ry + rh)).max(0) as u16 },
                    Rectangle { x: 0, y: ry, width: rx.max(0) as u16, height: rh.max(0) as u16 },
                    Rectangle { x: rx + rw, y: ry, width: (sw - (rx + rw)).max(0) as u16, height: rh.max(0) as u16 },
                ];
                let _ = conn.shape_rectangles(shape::SO::SET, shape::SK::BOUNDING, ClipOrdering::UNSORTED, win, 0, 0, &rects);
                // Empty input shape makes it click-through
                let _ = conn.shape_rectangles(shape::SO::SET, shape::SK::INPUT, ClipOrdering::UNSORTED, win, 0, 0, &[]);
                let _ = conn.map_window(win);
                let _ = conn.flush();

                let mut mapped = true;
                while !cls_c.load(Ordering::SeqCst) {
                    let want = vis_c.load(Ordering::SeqCst);
                    if want != mapped {
                        if want {
                            let _ = conn.map_window(win);
                        } else {
                            let _ = conn.unmap_window(win);
                        }
                        let _ = conn.flush();
                        mapped = want;
                    }
                    thread::sleep(Duration::from_millis(50));
                }
                let _ = conn.destroy_window(win);
                let _ = conn.flush();
            });

            Self { visible, closed }
        }

        pub fn set_visible(&self, visible: bool) {
            self.visible.store(visible, Ordering::SeqCst);
        }

        pub fn close(&self) {
            self.closed.store(true, Ordering::SeqCst);
        }
    }
}
