# AGENTS.md

Guidelines and architectural reference for AI coding agents working in the **LongScreenshot** repository.

## Project Overview

LongScreenshot is a native Rust desktop application for real-time vertical scrolling screen capture and image stitching. It is engineered for minimal binary size, sub-50 ms startup, and low per-frame CPU/memory overhead.

## Repository Layout

- `src/lib.rs` — Library root exporting `config`, `preview`, `recording`, and `stitcher`.
- `src/main.rs` — CLI entry point (`--daemon`, `--capture`, `--debug`, `--record`, `replay`), DPI initialization, Control Hub / capture worker coordination.
- `src/tray.rs` — Lightweight background system tray daemon (`Shell_NotifyIconW`, `RegisterHotKey`, single-instance mutex, live IPC reload/quit, Linux `x11rb` `grab_key`).
- `src/hub.rs` — Modern 3-tab Control Hub UI (`Capture`, `Settings`, `About & Support`), interactive hotkey recorder, folder picker, and install/uninstall controls.
- `src/config.rs` — Zero-dependency INI configuration persistence (`config.ini` / `config.conf`).
- `src/stitcher.rs` — Streaming stitching engine:
  - `frames_differ`: Strided 4×4 idle-frame filter.
  - `detect_static_bounds`: Top/bottom sticky bar detector.
  - `estimate_shift`: `realfft` vertical gradient normalized cross-correlation + 4-band cell verification + `stuck_bars` edge scan.
  - `StreamingStitcher`: Bidirectional immutable-strip canvas, O(1) shallow-copy undo checkpoints, pending small-move coalescing, and per-column static side-panel cropping.
  - `StitchSnapshot`: Lock-free immutable snapshot with O(`out_w * out_h`) `render_region` supersampling.
- `src/preview.rs` — Strip-chart recorder live preview UI built on `eframe`/`egui` (`glow`) with chart paper grid, pixel ruler, minimap + lens bracket, zoomable detail view, pen carriage, options menu, and debug telemetry panel.
- `src/selector.rs` — Full virtual-screen drag region selector and click-through shaped capture veil (Win32 on Windows, `x11rb` on Linux).
- `src/capture.rs` — Zero-allocation reusable-buffer screen region grabber (`BitBlt` on Windows, `x11rb` `get_image` on Linux).
- `src/clipboard.rs` — System clipboard image writer (`CF_DIB` on Windows; `copyq`/`wl-copy`/`xclip` on Linux).
- `src/hotkey.rs` — Start Menu `.lnk` / `.desktop` install & uninstall, folder picker, and URL/folder launcher.
- `src/input.rs` — Global `Esc` listener.
- `src/recording.rs` — Async deduplicated PNG `FrameRecorder` (`frames.txt` manifest) and deterministic `replay` runner.
- `tests/` — Integration and regression test suites (`stitcher_scenarios.rs`, `stitcher_metadata.rs`, `preview_math.rs`, `recording_replay.rs`).

## Build & Verification Commands

```sh
cargo test --workspace
cargo clippy --all-targets -- -D warnings
cargo build --release
```

> **Windows Toolchain Note**: If MSVC `link.exe` is not installed on the local Windows host, use the GNU toolchain: `cargo +stable-x86_64-pc-windows-gnu test --workspace` and `cargo +stable-x86_64-pc-windows-gnu build --release`.

## Versioning & Release Process

1. **Bump Version**: Update `version = "X.Y.Z"` in `Cargo.toml`, then run `cargo check --workspace` so `Cargo.lock` updates cleanly.
2. **Verify**: Run `cargo test --workspace` and `cargo build --release`. Confirm `target/release/longscreenshot.exe` (or `longscreenshot`) stays compact (~3–6 MB).
3. **Local Windows Binary**: Copy `target/release/longscreenshot.exe` to `dist/LongScreenshot-vX.Y.Z-windows-x86_64.exe` (`dist/` is git-ignored).
4. **Cross-Platform GitHub Release**: Commit the version bump and push a matching tag:
   ```sh
   git tag vX.Y.Z
   git push origin vX.Y.Z
   ```
   `.github/workflows/release.yml` automatically builds and attaches `LongScreenshot-vX.Y.Z-windows-x86_64.exe` and `LongScreenshot-vX.Y.Z-linux-x86_64` directly to the GitHub Release.

## Core Invariants & Engineering Rules

1. **Dependency & Binary Size Discipline**: Keep `[dependencies]` minimal. Do not introduce `wgpu`, `serde`/`ron` persistence bloat, or heavy image/UI frameworks unless strictly necessary. Always verify release binary size after dependency changes.
2. **Immutable Strips**: `StreamingStitcher` stores RGB strips as `Arc<RgbStrip>`. Never mutate strip pixel buffers in place; slicing creates copies only of trimmed remainders so undo checkpoints remain O(num_strips) pointer clones.
3. **Coordinate Convention**:
   - Positive `dy` means the user scrolled **down** (content moved up: `curr[y] == prev[y + dy]`).
   - Negative `dy` means the user scrolled **up**.
   - Canvas `_top` starts at `0` and goes negative when rows are prepended above.
4. **Thread Safety**: The capture worker owns `StreamingStitcher` behind a `Mutex` and publishes immutable `StitchSnapshot` values to the UI thread. Never block the UI thread on screen grabs or FFT calls.
5. **Testing**: Every stitching edge case (sticky bars, hiding headers, side panels, rapid flicks, Page Down jumps, repeating rows) must remain covered by deterministic synthetic tests in `tests/`.
