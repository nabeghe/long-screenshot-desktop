---
name: release-and-versioning
description: Bump ScrollStitch version, verify tests and binary size, package local Windows release, and publish cross-platform GitHub Releases via v* tags.
---

# Release & Versioning Workflow

## 1. Bump Version

1. Edit `version = "X.Y.Z"` in `Cargo.toml`.
2. Sync `Cargo.lock`:
   ```sh
   cargo check --workspace
   ```
   (On Windows without MSVC `link.exe`, use `cargo +stable-x86_64-pc-windows-gnu check --workspace`.)

## 2. Verify Before Tagging

```sh
cargo test --workspace
cargo build --release
```

Confirm all tests pass and `target/release/longscreenshot.exe` remains ~3–6 MB.

## 3. Local Windows Archive (Optional)

Copy `target/release/longscreenshot.exe` to `dist/LongScreenshot-vX.Y.Z-windows-x86_64.exe`.

```powershell
New-Item -ItemType Directory -Force -Path dist/stage | Out-Null
Copy-Item target/release/longscreenshot.exe, README.md, LICENSE dist/stage/
Compress-Archive -Path dist/stage/* -DestinationPath dist/longscreenshot-vX.Y.Z-windows-x86_64.zip -Force
Remove-Item -Recurse -Force dist/stage
```

## 4. Publish GitHub Release (Windows + Linux)

Linux X11/OpenGL binaries require `libx11-dev`, `libxcb-shape0-dev`, and `libgl1-mesa-dev`, which are built automatically by `.github/workflows/release.yml` on tag push:

```sh
git add Cargo.toml Cargo.lock
git commit -m "chore: release vX.Y.Z"
git tag vX.Y.Z
git push origin main --tags
```
