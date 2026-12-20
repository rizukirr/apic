#!/usr/bin/env bash
# Wraps an already-built Linux apic-gui binary into an AppImage with embedded
# update information, and writes the matching .zsync and .sha256 files next to
# it in the current directory.
#
# Usage: bundle-appimage.sh <arch> <tag> <binary>
#   e.g. bundle-appimage.sh x86_64 v1.3.0 target/release/apic-gui
#
# <arch> must be the arch of this machine, since appimagetool runs here.
set -euo pipefail

ARCH="${1:?arch required (x86_64 or aarch64)}"
TAG="${2:?release tag required (e.g. v1.3.0)}"
BIN="${3:?path to the apic-gui binary required}"
REPO=rizukirr/apic

TOOL_VERSION=1.9.1
RUNTIME_VERSION=20251108
case "$ARCH" in
    x86_64)
        TOOL_SHA=ed4ce84f0d9caff66f50bcca6ff6f35aae54ce8135408b3fa33abfc3cb384eb0
        RUNTIME_SHA=2fca8b443c92510f1483a883f60061ad09b46b978b2631c807cd873a47ec260d
        ;;
    aarch64)
        TOOL_SHA=f0837e7448a0c1e4e650a93bb3e85802546e60654ef287576f46c71c126a9158
        RUNTIME_SHA=00cbdfcf917cc6c0ff6d3347d59e0ca1f7f45a6df1a428a0d6d8a78664d87444
        ;;
    *) echo "error: unsupported arch: $ARCH" >&2; exit 1 ;;
esac

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
[[ -x "$BIN" ]] || { echo "error: binary not found: $BIN (build it first)" >&2; exit 1; }

WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT

fetch() { # <url> <sha256> <destination>
    curl -sSfL --retry 3 -o "$3" "$1"
    echo "$2  $3" | sha256sum -c --quiet -
}
fetch "https://github.com/AppImage/appimagetool/releases/download/$TOOL_VERSION/appimagetool-$ARCH.AppImage" \
    "$TOOL_SHA" "$WORK/appimagetool"
fetch "https://github.com/AppImage/type2-runtime/releases/download/$RUNTIME_VERSION/runtime-$ARCH" \
    "$RUNTIME_SHA" "$WORK/runtime"
chmod +x "$WORK/appimagetool"

# No libraries are bundled: the GUI links only to glibc and libgcc and loads X11, Wayland
# and GL from the host, which must match the host's graphics driver.
APPDIR="$WORK/AppDir"
install -Dm755 "$BIN" "$APPDIR/usr/bin/apic-gui"
install -Dm644 "$ROOT/apic-gui/assets/icon.png" "$APPDIR/usr/share/icons/hicolor/256x256/apps/apic-gui.png"
install -Dm644 "$ROOT/apic-gui/dist/apic-gui.desktop" "$APPDIR/apic-gui.desktop"
ln -s usr/bin/apic-gui "$APPDIR/AppRun"
ln -s usr/share/icons/hicolor/256x256/apps/apic-gui.png "$APPDIR/apic-gui.png"
ln -s apic-gui.png "$APPDIR/.DirIcon"
cat >> "$APPDIR/apic-gui.desktop" <<DESKTOP
X-AppImage-Name=apic
X-AppImage-Version=${TAG#v}
X-AppImage-Arch=$ARCH
X-AppImage-Homepage=https://github.com/$REPO
X-AppImage-UpdateURL=https://github.com/$REPO
DESKTOP

OUT="apic-gui-$TAG-$ARCH.AppImage"
rm -f "$OUT" "$OUT.zsync" "$OUT.sha256"
# Extract-and-run, because CI machines and containers often have no FUSE.
# appimagetool writes the .zsync file whenever update information is given.
env -u VERSION ARCH="$ARCH" "$WORK/appimagetool" --appimage-extract-and-run \
    --runtime-file "$WORK/runtime" \
    --updateinformation "gh-releases-zsync|${REPO/\//|}|latest|apic-gui-*-$ARCH.AppImage.zsync" \
    "$APPDIR" "$OUT"
[[ -f "$OUT.zsync" ]] || { echo "error: appimagetool wrote no $OUT.zsync" >&2; exit 1; }
sha256sum "$OUT" > "$OUT.sha256"

echo "Built $OUT (version ${TAG#v}, $ARCH)"
