#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"

if [ "$(id -u)" -eq 0 ]; then
    BIN_DIR="/usr/local/bin"
    APP_DIR="/usr/local/share/applications"
    ICON_DIR="/usr/local/share/icons/hicolor/256x256/apps"
    METAINFO_DIR="/usr/local/share/metainfo"
elif command -v sudo >/dev/null 2>&1; then
    echo "Cài đặt AloLite vào /usr/local/bin (yêu cầu quyền sudo)..."
    exec sudo bash "$0" "$@"
else
    BIN_DIR="$HOME/.local/bin"
    APP_DIR="$HOME/.local/share/applications"
    ICON_DIR="$HOME/.local/share/icons/hicolor/256x256/apps"
    METAINFO_DIR="$HOME/.local/share/metainfo"
fi

mkdir -p "$BIN_DIR" "$APP_DIR" "$ICON_DIR" "$METAINFO_DIR"

install -m 755 "$SCRIPT_DIR/alolite-mcp" "$BIN_DIR/alolite-mcp"
install -m 755 "$SCRIPT_DIR/alolite-desktop" "$BIN_DIR/alolite-desktop"
install -m 644 "$SCRIPT_DIR/alolite.desktop" "$APP_DIR/alolite.desktop"
install -m 644 "$SCRIPT_DIR/alolite.png" "$ICON_DIR/alolite.png"
install -m 644 "$SCRIPT_DIR/io.github.ngxccc.alolite.metainfo.xml" "$METAINFO_DIR/io.github.ngxccc.alolite.metainfo.xml"

if command -v update-desktop-database >/dev/null 2>&1; then
    update-desktop-database "$APP_DIR" >/dev/null 2>&1 || true
fi

echo "Đã cài đặt thành công AloLite tại $BIN_DIR/{alolite-mcp,alolite-desktop}"
echo "Chạy ứng dụng bằng lệnh: alolite-desktop (hoặc mở từ menu ứng dụng)."

if command -v gst-inspect-1.0 >/dev/null 2>&1; then
    if ! gst-inspect-1.0 qtdemux >/dev/null 2>&1 || ! gst-inspect-1.0 avdec_h264 >/dev/null 2>&1; then
        echo "Lưu ý: Thiếu GStreamer H.264/MP4 plugins (gstreamer1.0-plugins-good, gstreamer1.0-libav) để phát video trực tiếp."
    fi
else
    echo "Lưu ý: Cần cài GStreamer (gstreamer1.0-plugins-base, gstreamer1.0-plugins-good, gstreamer1.0-libav) để phát video trực tiếp."
fi
