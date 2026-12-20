# LongScreenshot

A fast, compact desktop utility that captures a selected screen region and stitches scrolling content into a single seamless vertical image in real time.

## Demo

https://github.com/user-attachments/assets/5c7fc2b5-b393-40dd-8887-23030b2aa700

## Highlights

- **Control Hub & System Integration**: Built-in launcher menu with **Capture**, **Settings** (custom global hotkey recorder, configurable screenshots folder, auto-save toggle, tolerance), **Install / Uninstall** (Start Menu shortcut on Windows, `.desktop` entry on Linux), and **About & Support**.
- **Bidirectional Continuous Stitching**: Scroll down, scroll back up, flick rapidly, or jump with Page Down. Incoming frames are aligned in real time using FFT-based vertical gradient cross-correlation and cell-level pixel verification.
- **Sticky Header & Footer Isolation**: Fixed navigation bars, chat input boxes, and floating banners along the top or bottom edges are detected automatically, excluded from alignment matching, and rendered cleanly once at the outer edges.
- **Automatic Side-Panel Cropping**: Non-scrolling sidebars and fixed columns are detected via per-column motion voting and trimmed away while preserving the page's natural margin and background color.
- **Strip-Chart Live Preview**: Compact always-on-top instrument window with a full-height minimap, calibrated pixel ruler, zoomable detail view (`Ctrl + Scroll`, double-click reset), **Undo** checkpoints, overlap auto-pause, and a red lost-overlap indicator.
- **Direct Clipboard & Auto-Save**: Copies the finished stitch to the system clipboard and optionally saves a timestamped PNG to your configured screenshots folder.
- **Session Recording & Deterministic Replay**: Record raw frames with `--record <DIR>` and replay offline via `replay <DIR>`.

## Download

Prebuilt binaries are published on the [GitHub Releases](../../releases) page:

- **Windows Installer (x86_64 — Recommended)**: Download and run `LongScreenshot-vX.Y.Z-windows-x86_64.msi` for a standard `Program Files` installation with Start Menu integration and clean Add/Remove Programs uninstall.
- **Windows Portable (x86_64)**: Download and extract `LongScreenshot-vX.Y.Z-windows-x86_64-portable.zip` (includes a `portable` marker file so `config.ini` and `Screenshots/` stay next to `LongScreenshot.exe` without touching `%APPDATA%`, Start Menu, or the Registry). A standalone `LongScreenshot-vX.Y.Z-windows-x86_64.exe` is also provided.
- **Linux AppImage (x86_64, X11 — Recommended)**: Download `LongScreenshot-vX.Y.Z-linux-x86_64.AppImage`, make it executable (`chmod +x LongScreenshot-vX.Y.Z-linux-x86_64.AppImage`), and run it. On systems without FUSE 2 (`libfuse2`), run it with `--appimage-extract-and-run`.
- **Linux Standalone Binary (x86_64, X11)**: Download `LongScreenshot-vX.Y.Z-linux-x86_64`, `chmod +x LongScreenshot-vX.Y.Z-linux-x86_64`, and run it.

## Building from Source

Requires Rust 1.78+ (edition 2021).

```sh
cargo build --release
```

The stripped, LTO-optimized binary is written to `target/release/longscreenshot` (or `longscreenshot.exe` on Windows).

## CLI Options

```text
longscreenshot [--daemon] [--capture] [--debug] [--record <DIR>]
longscreenshot replay <DIR> [--tolerance <FLOAT>]
```

- `--daemon`: Runs the lightweight system tray background service for instant (<5 ms) global hotkeys.
- `--capture`: Skip the Control Hub and jump straight into region selection (invoked automatically by the tray daemon hotkey).
- `--debug`: Enables the telemetry panel and live tolerance slider in the preview window.
- `--record <DIR>`: Writes deduplicated PNG frames and a `frames.txt` manifest into `<DIR>`.
- `replay <DIR> [--tolerance <VAL>]`: Replays a recorded session and writes `<DIR>/stitched.png`.

### Linux Clipboard Requirements

On Linux (X11), install one of `copyq`, `wl-clipboard` (`wl-copy`), or `xclip` for clipboard image output.

## Releasing

Update `version` in `Cargo.toml`, commit, and push a `v*` tag (`git tag v0.1.0 && git push origin v0.1.0`). GitHub Actions builds both Windows and Linux release archives automatically.

## License

Released under the [MIT License](LICENSE).
