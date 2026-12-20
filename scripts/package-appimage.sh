#!/usr/bin/env bash
set -euo pipefail

if [ "$#" -ne 2 ]; then
  echo "Usage: $0 <binary-path> <output-appimage-path>" >&2
  exit 2
fi

BIN_PATH="$1"
OUT_PATH="$2"
APPDIR="AppDir"

if [ ! -f "$BIN_PATH" ]; then
  echo "Binary not found: $BIN_PATH" >&2
  exit 1
fi

mkdir -p "$(dirname "$OUT_PATH")"
rm -rf "$APPDIR"
mkdir -p "$APPDIR/usr/bin" "$APPDIR/usr/share/icons/hicolor/256x256/apps"

cp "$BIN_PATH" "$APPDIR/usr/bin/longscreenshot"
chmod +x "$APPDIR/usr/bin/longscreenshot"

cat <<'EOF' > "$APPDIR/AppRun"
#!/bin/sh
HERE="$(dirname "$(readlink -f "$0")")"
exec "$HERE/usr/bin/longscreenshot" "$@"
EOF
chmod +x "$APPDIR/AppRun"

cat <<'EOF' > "$APPDIR/longscreenshot.desktop"
[Desktop Entry]
Type=Application
Name=LongScreenshot
Comment=Scrolling Screen Capture & Stitcher
Exec=longscreenshot
Icon=longscreenshot
Terminal=false
Categories=Utility;Graphics;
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

ARCH=x86_64 "$TOOL" --appimage-extract-and-run "$APPDIR" "$OUT_PATH"
chmod +x "$OUT_PATH"
