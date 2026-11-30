#!/bin/sh
# Build the FluidCraft AppImage: dist/FluidCraft-<version>-<arch>.AppImage (+ .sha256).
#
# Usage: packaging/linux/appimage.sh [--skip-build | --compat]
#   --compat      package target/compat/ (built by build-compat.sh in Ubuntu 22.04: runs on
#                 glibc 2.35 and newer) instead of this machine's release build
# Needs: cargo and rsvg-convert (icons). appimagetool is used from PATH (or $APPIMAGETOOL);
# without it the official release is downloaded once into target/appimage/.
# The AppImage runs on distributions with a glibc at least as new as the build host's.
set -eu

ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
cd "$ROOT"
VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1)"
ARCH="$(uname -m)"
WORK="$ROOT/target/appimage"
APPDIR="$WORK/FluidCraft.AppDir"
OUT="$ROOT/dist/FluidCraft-$VERSION-$ARCH.AppImage"
BIN="target/release"

case "${1:-}" in
  --compat) BIN="target/compat" ;;
  --skip-build) ;;
  *) cargo build --release --locked -p fluidcraft -p fluidcraft-cli ;;
esac

rm -rf "$APPDIR"
mkdir -p "$APPDIR/usr/bin" "$APPDIR/usr/share/applications"
install -m 755 "$BIN/fluidcraft" "$BIN/fluidcraft-cli" "$APPDIR/usr/bin/"
install -m 755 packaging/linux/AppRun "$APPDIR/AppRun"
install -m 644 packaging/linux/fluidcraft.desktop "$APPDIR/usr/share/applications/"
install -m 644 packaging/linux/fluidcraft.desktop "$APPDIR/fluidcraft.desktop"
for size in 32 48 64 128 256; do
  dir="$APPDIR/usr/share/icons/hicolor/${size}x${size}/apps"
  mkdir -p "$dir"
  rsvg-convert -w "$size" -h "$size" assets/icon/fluidcraft.svg -o "$dir/fluidcraft.png"
done
mkdir -p "$APPDIR/usr/share/icons/hicolor/scalable/apps"
install -m 644 assets/icon/fluidcraft.svg "$APPDIR/usr/share/icons/hicolor/scalable/apps/"
cp "$APPDIR/usr/share/icons/hicolor/256x256/apps/fluidcraft.png" "$APPDIR/fluidcraft.png"
ln -sf fluidcraft.png "$APPDIR/.DirIcon"

TOOL="${APPIMAGETOOL:-$(command -v appimagetool || true)}"
if [ -z "$TOOL" ]; then
  TOOL="$WORK/appimagetool-$ARCH.AppImage"
  if [ ! -x "$TOOL" ]; then
    echo "Downloading appimagetool…"
    curl -fsSL -o "$TOOL" \
      "https://github.com/AppImage/appimagetool/releases/download/continuous/appimagetool-$ARCH.AppImage"
    chmod +x "$TOOL"
  fi
fi

mkdir -p "$ROOT/dist"
rm -f "$OUT"
# Extract-and-run: no FUSE needed to build.
ARCH="$ARCH" APPIMAGE_EXTRACT_AND_RUN=1 "$TOOL" --no-appstream "$APPDIR" "$OUT"
(cd "$ROOT/dist" && sha256sum "$(basename "$OUT")" >"$(basename "$OUT").sha256")
echo "Built $OUT"
