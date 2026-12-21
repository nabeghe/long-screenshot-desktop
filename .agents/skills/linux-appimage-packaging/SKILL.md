---
name: linux-appimage-packaging
description: Package, verify, and maintain LongScreenshot Linux AppImages with bundled X11/XKB dlopen runtime libraries, AppImageHub compliance, X-AppImage-* desktop metadata, and .zsync delta updates.
---

# Linux AppImage Packaging & Compliance

Guidelines and invariants for building portable, AppImageHub-compliant Linux AppImages in `scripts/package-appimage.sh`, `.github/workflows/ci.yml`, and `.github/workflows/release.yml`.

## 1. Asset Naming Convention (AppImageHub Rule)

- **AppImage filename**: `LongScreenshot-vX.Y.Z-x86_64.AppImage`
  - **Never** include `linux` in the `.AppImage` filename (AppImageHub flags `-linux-x86_64.AppImage` as a warning because all AppImages target Linux).
- **Delta update file**: `LongScreenshot-vX.Y.Z-x86_64.AppImage.zsync` (published alongside the `.AppImage` in GitHub Releases).
- **Standalone Linux binary**: `LongScreenshot-vX.Y.Z-linux-x86_64` (keeps `linux` to distinguish from Windows).
- **Self-updater (`src/updater.rs`)**: `extract_linux_asset_url` must match `"x86_64.AppImage"` for AppImage runs (works for both the standard name and legacy `-linux-x86_64.AppImage` releases).

## 2. Bundling Runtime & `dlopen` Libraries

Rust GUI crates (`eframe`, `winit`, `xkbcommon-dl`, `x11-dl`, `x11rb`) load X11/XKB libraries dynamically via `dlopen` at runtime. **`ldd` on the binary alone will NOT detect them.** Missing `libxkbcommon-x11.so` causes an immediate crash before any window opens on minimal Linux systems and AppImageHub test containers.

### Required `dlopen` Libraries to Bundle

`scripts/package-appimage.sh` must resolve these via `ldconfig -p` (x86-64) and copy them + their recursive non-excluded dependencies into `AppDir/usr/lib/`:

- `libxkbcommon.so.0`
- `libxkbcommon-x11.so.0`
- `libxcb-xkb.so.1`
- `libxcb-shape.so.0`
- `libXcursor.so.1`
- `libXi.so.6`
- `libXrandr.so.2`
- `libXfixes.so.3`
- `libXrender.so.1`
- `libXext.so.6`

### Critical Bundling Rules

1. **Dereference symlinks (`cp -L`)**: Copy actual ELF files under their SONAME in `AppDir/usr/lib/` so symlinks never dangle on target machines.
2. **Create unversioned `.so` symlinks**: For every `*.so.*` bundled (e.g., `libxkbcommon-x11.so.0`), create `libxkbcommon-x11.so -> libxkbcommon-x11.so.0` so `dlopen` calls without a version suffix succeed.
3. **Export `LD_LIBRARY_PATH` in `AppRun`**:
   ```sh
   #!/bin/sh
   HERE="$(dirname "$(readlink -f "$0")")"
   export LD_LIBRARY_PATH="$HERE/usr/lib${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
   exec "$HERE/usr/bin/longscreenshot" "$@"
   ```
4. **Respect the official AppImage `excludelist`**: Never bundle core C/C++, GPU/OpenGL, or base X11 libraries — they must come from the host system:
   - `ld-linux*`, `libc.so.*`, `libm.so.*`, `libdl.so.*`, `librt.so.*`, `libpthread.so.*`, `libresolv.so.*`, `libgcc_s.so.*`, `libstdc++.so.*`
   - `libGL*`, `libEGL*`, `libOpenGL*`, `libdrm*`, `libglapi*`, `libgbm*`
   - `libX11.so.*`, `libX11-xcb.so.*`, `libxcb.so.*`, `libxcb-dri2.so.*`, `libxcb-dri3.so.*`, `libwayland-client.so.*`
   - `libfontconfig.so.*`, `libfreetype.so.*`, `libharfbuzz.so.*`, `libfribidi.so.*`, `libexpat.so.*`, `libz.so.*`, `libasound.so.*`, `libpipewire-*.so.*`
5. **Fail loudly if any required library is missing** on the build host so CI never silently publishes an incomplete AppImage.
6. **Keep `LF` line endings** on `scripts/package-appimage.sh` (Windows `CRLF` breaks `#!/usr/bin/env bash` on Linux).

## 3. Desktop Entry & AppManager Update Metadata

`AppDir/longscreenshot.desktop` must include dynamic `X-AppImage-*` keys for AppImage managers (e.g., AppManager):

```ini
[Desktop Entry]
Type=Application
Name=LongScreenshot
Comment=Scrolling Screen Capture & Stitcher
Exec=longscreenshot
Icon=longscreenshot
Terminal=false
Categories=Utility;Graphics;
X-AppImage-Homepage=https://github.com/nabeghe/long-screenshot-desktop
X-AppImage-Name=LongScreenshot
X-AppImage-Version=<APP_VERSION>
X-AppImage-Arch=x86_64
X-AppImage-UpdateURL=https://github.com/nabeghe/long-screenshot-desktop
```

- Pass the release tag as the 3rd argument to `scripts/package-appimage.sh` (fallback: parse `version` from `Cargo.toml`) and strip any leading `v` (`v1.1.2` -> `1.1.2`). Never hardcode `X-AppImage-Version`.

## 4. Delta Updates (`.zsync` & `appimagetool -u`)

- Install `zsync` on Linux build runners so `zsyncmake` is available to `appimagetool`.
- Embed GitHub Releases update info when invoking `appimagetool`:
  ```sh
  UPINFO="gh-releases-zsync|nabeghe|long-screenshot-desktop|latest|LongScreenshot-*-x86_64.AppImage.zsync"
  ARCH=x86_64 VERSION="$APP_VERSION" "$TOOL" --appimage-extract-and-run -u "$UPINFO" "$APPDIR" "$OUT_PATH"
  ```
- Ensure `"${OUT_PATH}.zsync"` is present (move `"$(basename "$OUT_PATH").zsync"` from CWD if `appimagetool` wrote it there) and fail the build if missing.
- Attach `dist/LongScreenshot-*-x86_64.AppImage.zsync` to GitHub Releases in `.github/workflows/release.yml`.

## 5. Offline Startup & Host Compatibility

- **Offline requirement**: AppImageHub tests run without network access. Auto-update checks (`src/updater.rs`) must run on a background thread and silently ignore network failures without blocking or crashing the GUI window.
- **glibc compatibility**: Build on `ubuntu-22.04` (glibc 2.35) rather than newer runners unless necessary.
- **Required Linux runner packages**:
  ```sh
  sudo apt-get install -y libx11-dev libxcb-shape0-dev libgl1-mesa-dev \
    libxkbcommon0 libxkbcommon-x11-0 libxcb-xkb1 \
    libxcursor1 libxi6 libxrandr2 libxfixes3 zsync
  ```

## 6. Verification Checklist

Before releasing or after editing AppImage packaging:

1. Syntax-check script: `bash -n scripts/package-appimage.sh`
2. Confirm `LF` line endings on `scripts/package-appimage.sh`.
3. Run `cargo test --workspace` (especially `updater::tests::json_helpers_extract_tag_and_asset`).
4. In Linux CI (`.github/workflows/ci.yml`), verify:
   - `AppDir/usr/lib/libxkbcommon-x11.so.0` exists and `AppDir/usr/lib/libxkbcommon-x11.so` is a symlink.
   - `dist/LongScreenshot-ci-x86_64.AppImage.zsync` is generated.
   - `X-AppImage-Version=<semver>` is present in `AppDir/longscreenshot.desktop`.
   - `./dist/LongScreenshot-ci-x86_64.AppImage --appimage-extract-and-run --version` outputs `LongScreenshot`.
5. After publishing a new GitHub Release, comment `/retest` on the AppImageHub catalog PR (if open) to trigger re-verification.
