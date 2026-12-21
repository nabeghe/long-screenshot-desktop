#!/usr/bin/env bash
set -euo pipefail

if [ "$#" -lt 2 ] || [ "$#" -gt 3 ]; then
  echo "Usage: $0 <binary-path> <output-appimage-path> [version]" >&2
  exit 2
fi

BIN_PATH="$1"
OUT_PATH="$2"
RAW_VERSION="${3:-}"
if [ -z "$RAW_VERSION" ]; then
  RAW_VERSION="$(awk -F'"' '/^version[[:space:]]*=/ { print $2; exit }' Cargo.toml)"
fi
APP_VERSION="${RAW_VERSION#v}"
APPDIR="AppDir"

if [ ! -f "$BIN_PATH" ]; then
  echo "Binary not found: $BIN_PATH" >&2
  exit 1
fi

mkdir -p "$(dirname "$OUT_PATH")"
rm -rf "$APPDIR"
mkdir -p "$APPDIR/usr/bin" "$APPDIR/usr/lib" "$APPDIR/usr/share/icons/hicolor/256x256/apps"

cp "$BIN_PATH" "$APPDIR/usr/bin/longscreenshot"
chmod +x "$APPDIR/usr/bin/longscreenshot"

# Official AppImage excludelist: core system, GPU/OpenGL, and base X11 libraries
# that must come from the host system rather than being bundled.
is_excluded_lib() {
  case "$1" in
    ld-linux*.so*|\
    libc.so.*|libm.so.*|libdl.so.*|librt.so.*|libpthread.so.*|libresolv.so.*|\
    libanl.so.*|libBrokenLocale.so.*|libcidn.so.*|libmvec.so.*|libnss_*.so.*|\
    libthread_db.so.*|libutil.so.*|\
    libgcc_s.so.*|libstdc++.so.*|\
    libGL.so.*|libEGL.so.*|libGLdispatch.so.*|libGLX.so.*|libOpenGL.so.*|\
    libdrm.so.*|libglapi.so.*|libgbm.so.*|\
    libX11.so.*|libX11-xcb.so.*|libxcb.so.*|libxcb-dri2.so.*|libxcb-dri3.so.*|\
    libwayland-client.so.*|libasound.so.*|libjack.so.*|libpipewire-*.so.*|\
    libfontconfig.so.*|libfreetype.so.*|libharfbuzz.so.*|libfribidi.so.*|\
    libexpat.so.*|libz.so.*|libuuid.so.*|libICE.so.*|libSM.so.*|\
    libcom_err.so.*|libgpg-error.so.*|libgmp.so.*|libusb-1.0.so.*)
      return 0
      ;;
    *)
      return 1
      ;;
  esac
}

find_system_lib() {
  local soname="$1"
  PATH="$PATH:/sbin:/usr/sbin" ldconfig -p \
    | awk -v lib="$soname" '$1 == lib && $0 ~ /x86-64/ { print $NF; exit }'
}

bundle_lib_recursive() {
  local lib_path="$1"
  local soname
  soname="$(basename "$lib_path")"

  if is_excluded_lib "$soname"; then
    return 0
  fi

  local dest="$APPDIR/usr/lib/$soname"
  if [ -e "$dest" ]; then
    return 0
  fi

  cp -L "$lib_path" "$dest"
  chmod 0644 "$dest"

  # Provide unversioned .so symlink (e.g. libxkbcommon-x11.so -> libxkbcommon-x11.so.0)
  # for crates that dlopen libraries without a version suffix.
  case "$soname" in
    *.so.*)
      local unversioned="${soname%%.so.*}.so"
      if [ ! -e "$APPDIR/usr/lib/$unversioned" ]; then
        ln -sf "$soname" "$APPDIR/usr/lib/$unversioned"
      fi
      ;;
  esac

  local dep_path
  while IFS= read -r dep_path; do
    [ -n "$dep_path" ] && [ -f "$dep_path" ] && bundle_lib_recursive "$dep_path"
  done < <(ldd "$dest" 2>/dev/null | awk '/=> \// { print $3 }')
}

# Bundle direct non-excluded shared library dependencies of the binary.
while IFS= read -r dep_path; do
  [ -n "$dep_path" ] && [ -f "$dep_path" ] && bundle_lib_recursive "$dep_path"
done < <(ldd "$BIN_PATH" 2>/dev/null | awk '/=> \// { print $3 }')

# Bundle runtime libraries loaded dynamically via dlopen by eframe/winit/x11rb on X11.
REQUIRED_DLOPEN_LIBS=(
  libxkbcommon.so.0
  libxkbcommon-x11.so.0
  libxcb-xkb.so.1
  libxcb-shape.so.0
  libXcursor.so.1
  libXi.so.6
  libXrandr.so.2
  libXfixes.so.3
  libXrender.so.1
  libXext.so.6
)

for lib in "${REQUIRED_DLOPEN_LIBS[@]}"; do
  lib_path="$(find_system_lib "$lib")"
  if [ -z "$lib_path" ] || [ ! -f "$lib_path" ]; then
    echo "ERROR: Required runtime library not found on host: $lib" >&2
    exit 1
  fi
  bundle_lib_recursive "$lib_path"
done

echo "Bundled libraries in $APPDIR/usr/lib:"
ls -la "$APPDIR/usr/lib"

cat <<'EOF' > "$APPDIR/AppRun"
#!/bin/sh
HERE="$(dirname "$(readlink -f "$0")")"
export LD_LIBRARY_PATH="$HERE/usr/lib${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
exec "$HERE/usr/bin/longscreenshot" "$@"
EOF
chmod +x "$APPDIR/AppRun"

cat <<EOF > "$APPDIR/longscreenshot.desktop"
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
X-AppImage-Version=${APP_VERSION}
X-AppImage-Arch=x86_64
X-AppImage-UpdateURL=https://github.com/nabeghe/long-screenshot-desktop
EOF

cp assets/icon.png "$APPDIR/longscreenshot.png"
cp assets/icon.png "$APPDIR/usr/share/icons/hicolor/256x256/apps/longscreenshot.png"
ln -sf longscreenshot.png "$APPDIR/.DirIcon"

TOOL="./appimagetool-x86_64.AppImage"
if [ ! -x "$TOOL" ]; then
  curl -fsSL -o "$TOOL" \
    https://github.com/AppImage/appimagetool/releases/download/continuous/appimagetool-x86_64.AppImage
  chmod +x "$TOOL"
fi

UPINFO="gh-releases-zsync|nabeghe|long-screenshot-desktop|latest|LongScreenshot-*-x86_64.AppImage.zsync"
ARCH=x86_64 VERSION="$APP_VERSION" "$TOOL" --appimage-extract-and-run -u "$UPINFO" "$APPDIR" "$OUT_PATH"
chmod +x "$OUT_PATH"

ZSYNC_PATH="${OUT_PATH}.zsync"
if [ ! -f "$ZSYNC_PATH" ] && [ -f "$(basename "$OUT_PATH").zsync" ]; then
  mv "$(basename "$OUT_PATH").zsync" "$ZSYNC_PATH"
fi
if [ ! -f "$ZSYNC_PATH" ]; then
  echo "ERROR: Expected zsync file was not generated: $ZSYNC_PATH" >&2
  exit 1
fi
