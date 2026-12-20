---
name: windows-overlay-and-capture
description: Conventions for Win32 DPI awareness, virtual-screen coordinates, click-through shaped capture veils, and CF_DIB clipboard output.
---

# Windows Overlay & Capture Conventions

1. **DPI Awareness**: Always call `SetProcessDpiAwareness(2)` (`PROCESS_PER_MONITOR_DPI_AWARE`) before querying `GetSystemMetrics` or creating any window.
2. **Virtual Screen Bounds**: Use `SM_XVIRTUALSCREEN`, `SM_YVIRTUALSCREEN`, `SM_CXVIRTUALSCREEN`, and `SM_CYVIRTUALSCREEN` so multi-monitor setups with negative coordinates map accurately.
3. **Click-Through Veil**: Combine `WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE` with `SetWindowRgn` (`RGN_DIFF`) to punch out the capture box, and draw the 2 px accent border *outside* the hole so it never appears in grabbed frames.
4. **Clipboard**: Encode `CF_DIB` with `BITMAPINFOHEADER` (`biBitCount = 24`, `BI_RGB`, bottom-up BGR rows padded to 4-byte boundaries).
