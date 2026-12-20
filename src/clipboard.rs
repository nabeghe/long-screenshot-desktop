use longscreenshot::stitcher::RgbFrame;

pub fn copy_image_to_clipboard(image: &RgbFrame) -> Result<(), String> {
    #[cfg(windows)]
    {
        copy_windows(image)
    }
    #[cfg(target_os = "linux")]
    {
        copy_linux(image)
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        let _ = image;
        Err("Clipboard image copy is not supported on this OS".to_string())
    }
}

#[cfg(windows)]
fn copy_windows(image: &RgbFrame) -> Result<(), String> {
    use std::ptr::{copy_nonoverlapping, null_mut};
    use windows_sys::Win32::Foundation::GlobalFree;
    use windows_sys::Win32::Graphics::Gdi::{BITMAPINFOHEADER, BI_RGB};
    use windows_sys::Win32::System::DataExchange::{
        CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
    };
    use windows_sys::Win32::System::Memory::{
        GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE,
    };

    const CF_DIB: u32 = 8;
    let w = image.width;
    let h = image.height;
    // 24-bit DIB rows must be padded to 4-byte boundaries
    let row_stride = (w * 3 + 3) & !3;
    let pixel_bytes = row_stride * h;
    let header_size = std::mem::size_of::<BITMAPINFOHEADER>();
    let total_size = header_size + pixel_bytes;

    let header = BITMAPINFOHEADER {
        biSize: header_size as u32,
        biWidth: w as i32,
        biHeight: h as i32, // bottom-up DIB for maximum clipboard compatibility
        biPlanes: 1,
        biBitCount: 24,
        biCompression: BI_RGB,
        biSizeImage: pixel_bytes as u32,
        biXPelsPerMeter: 0,
        biYPelsPerMeter: 0,
        biClrUsed: 0,
        biClrImportant: 0,
    };

    unsafe {
        let hmem = GlobalAlloc(GMEM_MOVEABLE, total_size);
        if hmem.is_null() {
            return Err("GlobalAlloc failed".to_string());
        }
        let ptr = GlobalLock(hmem) as *mut u8;
        if ptr.is_null() {
            GlobalFree(hmem);
            return Err("GlobalLock failed".to_string());
        }

        copy_nonoverlapping(
            &header as *const BITMAPINFOHEADER as *const u8,
            ptr,
            header_size,
        );

        let dst_pixels = std::slice::from_raw_parts_mut(ptr.add(header_size), pixel_bytes);
        dst_pixels.fill(0);
        for y in 0..h {
            // Bottom-up order: row 0 in DIB is bottom row (h - 1 - y) in RGB image
            let src_row = image.row(h - 1 - y);
            let dst_row = &mut dst_pixels[y * row_stride..y * row_stride + w * 3];
            for (s, d) in src_row
                .as_chunks::<3>()
                .0
                .iter()
                .zip(dst_row.as_chunks_mut::<3>().0.iter_mut())
            {
                d[0] = s[2];
                d[1] = s[1];
                d[2] = s[0];
            }
        }
        GlobalUnlock(hmem);

        if OpenClipboard(null_mut()) == 0 {
            GlobalFree(hmem);
            return Err("OpenClipboard failed".to_string());
        }
        EmptyClipboard();
        if SetClipboardData(CF_DIB, hmem).is_null() {
            CloseClipboard();
            GlobalFree(hmem);
            return Err("SetClipboardData(CF_DIB) failed".to_string());
        }
        CloseClipboard();
    }
    Ok(())
}

#[cfg(target_os = "linux")]
fn copy_linux(image: &RgbFrame) -> Result<(), String> {
    use std::io::Write;
    use std::process::{Command, Stdio};

    let mut png_bytes = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut png_bytes, image.width as u32, image.height as u32);
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder
            .write_header()
            .map_err(|e| format!("PNG header error: {e}"))?;
        writer
            .write_image_data(&image.data)
            .map_err(|e| format!("PNG encode error: {e}"))?;
    }

    let tmp_path = std::env::temp_dir().join(format!("scrollstitch_{}.png", std::process::id()));
    std::fs::write(&tmp_path, &png_bytes).map_err(|e| format!("Write temp PNG failed: {e}"))?;

    let result = if which_exists("copyq") {
        let mut child = Command::new("copyq")
            .args(["copy", "image/png", "-"])
            .stdin(Stdio::piped())
            .spawn()
            .map_err(|e| e.to_string())?;
        if let Some(stdin) = child.stdin.as_mut() {
            let _ = stdin.write_all(&png_bytes);
        }
        child.wait().map(|s| s.success()).map_err(|e| e.to_string())
    } else if which_exists("wl-copy") {
        let mut child = Command::new("wl-copy")
            .args(["--type", "image/png"])
            .stdin(Stdio::piped())
            .spawn()
            .map_err(|e| e.to_string())?;
        if let Some(stdin) = child.stdin.as_mut() {
            let _ = stdin.write_all(&png_bytes);
        }
        child.wait().map(|s| s.success()).map_err(|e| e.to_string())
    } else if which_exists("xclip") {
        Command::new("xclip")
            .args(["-selection", "clipboard", "-t", "image/png", "-i"])
            .arg(&tmp_path)
            .status()
            .map(|s| s.success())
            .map_err(|e| e.to_string())
    } else {
        let _ = std::fs::remove_file(&tmp_path);
        return Err("No clipboard utility found (install copyq, wl-clipboard, or xclip)".to_string());
    };

    let _ = std::fs::remove_file(&tmp_path);
    match result {
        Ok(true) => Ok(()),
        Ok(false) => Err("Clipboard command exited with non-zero status".to_string()),
        Err(e) => Err(e),
    }
}

#[cfg(target_os = "linux")]
fn which_exists(bin: &str) -> bool {
    std::env::var_os("PATH")
        .map(|paths| std::env::split_paths(&paths).any(|p| p.join(bin).is_file()))
        .unwrap_or(false)
}
