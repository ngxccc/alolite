#!/usr/bin/env bash
set -euo pipefail

if [ "$(id -u)" -ne 0 ] && { [ -f "/usr/local/bin/alolite-mcp" ] || [ -f "/usr/local/bin/alolite" ] || [ -f "/usr/local/bin/alolite-desktop" ]; } && command -v sudo >/dev/null 2>&1; then
    exec sudo bash "$0" "$@"
fi

rm -f /usr/local/bin/alolite-mcp \
      /usr/local/bin/alolite \
      /usr/local/bin/alolite-desktop \
      /usr/local/share/applications/alolite.desktop \
      /usr/local/share/icons/hicolor/256x256/apps/alolite.png \
      /usr/local/share/metainfo/io.github.ngxccc.alolite.metainfo.xml \
      "$HOME/.local/bin/alolite-mcp" \
      "$HOME/.local/bin/alolite" \
      "$HOME/.local/bin/alolite-desktop" \
      "$HOME/.local/share/applications/alolite.desktop" \
      "$HOME/.local/share/icons/hicolor/256x256/apps/alolite.png" \
      "$HOME/.local/share/icons/hicolor/256x256/apps/io.github.ngxccc.alolite.png" \
      "$HOME/.local/share/metainfo/io.github.ngxccc.alolite.metainfo.xml"

echo "Đã gỡ cài đặt AloLite."
