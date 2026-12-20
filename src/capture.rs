use longscreenshot::stitcher::RgbFrame;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Region {
    pub left: i32,
    pub top: i32,
    pub width: i32,
    pub height: i32,
}

#[cfg(windows)]
pub struct ScreenCapturer {
    region: Region,
    screen_dc: windows_sys::Win32::Graphics::Gdi::HDC,
    mem_dc: windows_sys::Win32::Graphics::Gdi::HDC,
    bitmap: windows_sys::Win32::Graphics::Gdi::HBITMAP,
    old_obj: windows_sys::Win32::Graphics::Gdi::HGDIOBJ,
    bits_ptr: *const u8,
}

#[cfg(windows)]
unsafe impl Send for ScreenCapturer {}

#[cfg(windows)]
impl ScreenCapturer {
    pub fn new(region: Region) -> Result<Self, String> {
        use std::ptr::null_mut;
        use windows_sys::Win32::Graphics::Gdi::*;

        unsafe {
            let screen_dc = GetDC(null_mut());
            if screen_dc.is_null() {
                return Err("GetDC(NULL) failed".to_string());
            }
            let mem_dc = CreateCompatibleDC(screen_dc);
            if mem_dc.is_null() {
                ReleaseDC(null_mut(), screen_dc);
                return Err("CreateCompatibleDC failed".to_string());
            }

            let mut bmi: BITMAPINFO = std::mem::zeroed();
            bmi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
            bmi.bmiHeader.biWidth = region.width;
            // Top-down DIB (negative height) so row 0 is the top of the region
            bmi.bmiHeader.biHeight = -region.height;
            bmi.bmiHeader.biPlanes = 1;
            bmi.bmiHeader.biBitCount = 32;
            bmi.bmiHeader.biCompression = BI_RGB;

            let mut bits: *mut std::ffi::c_void = null_mut();
            let bitmap = CreateDIBSection(mem_dc, &bmi, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
            if bitmap.is_null() || bits.is_null() {
                DeleteDC(mem_dc);
                ReleaseDC(null_mut(), screen_dc);
                return Err("CreateDIBSection failed".to_string());
            }
            let old_obj = SelectObject(mem_dc, bitmap as _);
            Ok(Self {
                region,
                screen_dc,
                mem_dc,
                bitmap,
                old_obj,
                bits_ptr: bits as *const u8,
            })
        }
    }

    pub fn grab(&mut self) -> Result<RgbFrame, String> {
        use windows_sys::Win32::Graphics::Gdi::{BitBlt, SRCCOPY};
        let w = self.region.width as usize;
        let h = self.region.height as usize;

        unsafe {
            if BitBlt(
                self.mem_dc,
                0,
                0,
                self.region.width,
                self.region.height,
                self.screen_dc,
                self.region.left,
                self.region.top,
                SRCCOPY,
            ) == 0
            {
                return Err("BitBlt failed".to_string());
            }

            let bgra = std::slice::from_raw_parts(self.bits_ptr, w * h * 4);
            let mut rgb = vec![0u8; w * h * 3];
            for (src, dst) in bgra
                .as_chunks::<4>()
                .0
                .iter()
                .zip(rgb.as_chunks_mut::<3>().0.iter_mut())
            {
                dst[0] = src[2];
                dst[1] = src[1];
                dst[2] = src[0];
            }
            Ok(RgbFrame::new(w, h, rgb))
        }
    }
}

#[cfg(windows)]
impl Drop for ScreenCapturer {
    fn drop(&mut self) {
        use std::ptr::null_mut;
        use windows_sys::Win32::Graphics::Gdi::{DeleteDC, DeleteObject, ReleaseDC, SelectObject};
        unsafe {
            SelectObject(self.mem_dc, self.old_obj);
            DeleteObject(self.bitmap as _);
            DeleteDC(self.mem_dc);
            ReleaseDC(null_mut(), self.screen_dc);
        }
    }
}

#[cfg(target_os = "linux")]
pub struct ScreenCapturer {
    region: Region,
    conn: x11rb::rust_connection::RustConnection,
    root: u32,
}

#[cfg(target_os = "linux")]
impl ScreenCapturer {
    pub fn new(region: Region) -> Result<Self, String> {
        use x11rb::connection::Connection;
        let (conn, screen_num) =
            x11rb::connect(None).map_err(|e| format!("X11 connect failed: {e}"))?;
        let root = conn.setup().roots[screen_num].root;
        Ok(Self { region, conn, root })
    }

    pub fn grab(&mut self) -> Result<RgbFrame, String> {
        use x11rb::protocol::xproto::{ConnectionExt, ImageFormat};
        let reply = self
            .conn
            .get_image(
                ImageFormat::Z_PIXMAP,
                self.root,
                self.region.left as i16,
                self.region.top as i16,
                self.region.width as u16,
                self.region.height as u16,
                !0,
            )
            .map_err(|e| format!("get_image request failed: {e}"))?
            .reply()
            .map_err(|e| format!("get_image reply failed: {e}"))?;

        let w = self.region.width as usize;
        let h = self.region.height as usize;
        let mut rgb = vec![0u8; w * h * 3];
        for (src, dst) in reply
            .data
            .as_chunks::<4>()
            .0
            .iter()
            .zip(rgb.as_chunks_mut::<3>().0.iter_mut())
        {
            dst[0] = src[2];
            dst[1] = src[1];
            dst[2] = src[0];
        }
        Ok(RgbFrame::new(w, h, rgb))
    }
}
