#!/usr/bin/env bash
# Package AloLite as a self-contained AppImage with bundled GTK/WebKitGTK runtime libraries.
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
cd "$ROOT_DIR"

VERSION="${1:-$(cargo metadata --locked --no-deps --format-version 1 \
  | jq -r '.packages[] | select(.name == "alolite-core") | .version')}"

echo "=== Packaging .AppImage for AloLite v${VERSION} ==="
if [ ! -f target/release/alolite-mcp ] || [ ! -f target/release/alolite-desktop ]; then
  bun install --frozen-lockfile
  (cd apps/desktop && bun run build)
  cargo build --release --locked --bin alolite-mcp --bin alolite-desktop
  strip target/release/alolite-mcp target/release/alolite-desktop || true
fi

APPDIR="${ROOT_DIR}/AppDir"
TOOLS_DIR="${TMPDIR:-/tmp}/alolite-appimage-tools"
trap 'rm -rf "$APPDIR"' EXIT

rm -rf "$APPDIR"
mkdir -p \
  dist \
  "$TOOLS_DIR" \
  "$APPDIR/usr/bin" \
  "$APPDIR/usr/share/applications" \
  "$APPDIR/usr/share/icons/hicolor/256x256/apps" \
  "$APPDIR/usr/share/metainfo"

cp target/release/alolite-mcp "$APPDIR/usr/bin/alolite-mcp"
cp target/release/alolite-desktop "$APPDIR/usr/bin/alolite-desktop"
cp packaging/linux/alolite.desktop "$APPDIR/usr/share/applications/alolite.desktop"
cp packaging/linux/io.github.ngxccc.alolite.metainfo.xml \
  "$APPDIR/usr/share/metainfo/io.github.ngxccc.alolite.metainfo.xml"
cp packaging/linux/io.github.ngxccc.alolite.metainfo.xml \
  "$APPDIR/usr/share/metainfo/alolite.appdata.xml"
cp assets/app_icon.png "$APPDIR/usr/share/icons/hicolor/256x256/apps/alolite.png"
cp assets/app_icon.png "$APPDIR/usr/share/icons/hicolor/256x256/apps/io.github.ngxccc.alolite.png"

ensure_tool() {
  local name="$1"
  local url="$2"
  if command -v "$name" >/dev/null 2>&1; then
    command -v "$name"
    return
  fi
  local dest="${TOOLS_DIR}/${name}"
  if [ ! -x "$dest" ]; then
    curl -fsSL -o "$dest" "$url"
    chmod +x "$dest"
  fi
  echo "$dest"
}

LINUXDEPLOY="$(ensure_tool "linuxdeploy" \
  "https://github.com/linuxdeploy/linuxdeploy/releases/download/continuous/linuxdeploy-x86_64.AppImage")"
ensure_tool "linuxdeploy-plugin-gtk.sh" \
  "https://raw.githubusercontent.com/linuxdeploy/linuxdeploy-plugin-gtk/7a3fbc31a9e5075073ff8790f26effbac5f84453/linuxdeploy-plugin-gtk.sh" >/dev/null
APPIMAGETOOL="$(ensure_tool "appimagetool" \
  "https://github.com/AppImage/appimagetool/releases/download/continuous/appimagetool-x86_64.AppImage")"

export PATH="${TOOLS_DIR}:${PATH}"
export APPIMAGE_EXTRACT_AND_RUN=1
export DEPLOY_GTK_VERSION=3
export NO_STRIP="${NO_STRIP:-1}"

WEBKIT_HELPER_DIR=""
for candidate in \
  /usr/lib/x86_64-linux-gnu/webkit2gtk-4.1 \
  /usr/lib/webkit2gtk-4.1 \
  /usr/libexec/webkit2gtk-4.1; do
  if [ -d "$candidate" ] && [ -x "$candidate/WebKitWebProcess" ]; then
    WEBKIT_HELPER_DIR="$candidate"
    break
  fi
done

if [ -z "$WEBKIT_HELPER_DIR" ]; then
  echo "ERROR: Could not locate webkit2gtk-4.1 helper processes (WebKitWebProcess)." >&2
  exit 1
fi

mkdir -p "${APPDIR}${WEBKIT_HELPER_DIR}"
cp -a "${WEBKIT_HELPER_DIR}/." "${APPDIR}${WEBKIT_HELPER_DIR}/"

DEPLOY_ARGS=(
  --appdir "$APPDIR"
  --executable "$APPDIR/usr/bin/alolite-desktop"
  --executable "$APPDIR/usr/bin/alolite-mcp"
  --desktop-file "$APPDIR/usr/share/applications/alolite.desktop"
  --icon-file assets/app_icon.png
  --icon-filename alolite
  --plugin gtk
)

for helper in WebKitWebProcess WebKitNetworkProcess WebKitGPUProcess; do
  if [ -x "${APPDIR}${WEBKIT_HELPER_DIR}/${helper}" ]; then
    DEPLOY_ARGS+=(--deploy-deps-only "${APPDIR}${WEBKIT_HELPER_DIR}/${helper}")
  fi
done

INJECTED_BUNDLE="${APPDIR}${WEBKIT_HELPER_DIR}/injected-bundle/libwebkit2gtkinjectedbundle.so"
if [ -f "$INJECTED_BUNDLE" ]; then
  DEPLOY_ARGS+=(--deploy-deps-only "$INJECTED_BUNDLE")
fi

"$LINUXDEPLOY" "${DEPLOY_ARGS[@]}"

# Rewrite compile-time /usr/lib (8 bytes) or /usr/libexec (12 bytes) prefixes in bundled
# libwebkit2gtk-4.1 so WebKit resolves helper processes relative to $APPDIR/usr.
for webkit_lib in "$APPDIR"/usr/lib/libwebkit2gtk-4.1.so*; do
  [ -f "$webkit_lib" ] && [ ! -L "$webkit_lib" ] || continue
  orig_size="$(stat -c%s "$webkit_lib")"
  if [[ "$WEBKIT_HELPER_DIR" == /usr/libexec/* ]]; then
    LC_ALL=C sed -i 's|/usr/libexec|././/libexec|g' "$webkit_lib"
  else
    LC_ALL=C sed -i 's|/usr/lib|././/lib|g' "$webkit_lib"
  fi
  new_size="$(stat -c%s "$webkit_lib")"
  if [ "$orig_size" != "$new_size" ]; then
    echo "ERROR: Binary patch changed size of ${webkit_lib} (${orig_size} -> ${new_size})." >&2
    exit 1
  fi
done

rm -f "$APPDIR/AppRun" "$APPDIR/AppRun.wrapped"
cat > "$APPDIR/AppRun" << 'EOF'
#!/bin/sh
HERE="$(dirname "$(readlink -f "${0}")")"
export APPDIR="${HERE}"
export PATH="${HERE}/usr/bin:${PATH}"
export LD_LIBRARY_PATH="${HERE}/usr/lib${LD_LIBRARY_PATH:+:${LD_LIBRARY_PATH}}"
if [ -d "${HERE}/apprun-hooks" ]; then
  for hook in "${HERE}/apprun-hooks/"*.sh; do
    if [ -f "$hook" ]; then
      . "$hook"
    fi
  done
fi
cd "${HERE}/usr" || exit 1
exec "${HERE}/usr/bin/alolite-desktop" "$@"
EOF
chmod +x "$APPDIR/AppRun"

if ! ls "$APPDIR"/usr/lib/libwebkit2gtk-4.1.so* >/dev/null 2>&1; then
  echo "ERROR: libwebkit2gtk-4.1 was not bundled into AppDir/usr/lib." >&2
  exit 1
fi
if [ ! -x "${APPDIR}${WEBKIT_HELPER_DIR}/WebKitWebProcess" ] \
  || [ ! -x "${APPDIR}${WEBKIT_HELPER_DIR}/WebKitNetworkProcess" ]; then
  echo "ERROR: WebKitWebProcess or WebKitNetworkProcess missing from AppDir." >&2
  exit 1
fi

ARCH=x86_64 "$APPIMAGETOOL" --appimage-extract-and-run "$APPDIR" "dist/alolite-${VERSION}-x86_64.AppImage"
chmod +x "dist/alolite-${VERSION}-x86_64.AppImage"
echo "Created: dist/alolite-${VERSION}-x86_64.AppImage"
