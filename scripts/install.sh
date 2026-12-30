#!/usr/bin/env bash
# Online Linux installer for AloLite (routes to .deb, .rpm, or .AppImage with SHA-256 verification).
set -euo pipefail

REPO="ngxccc/alolite"
VERSION="${ALOLITE_VERSION:-latest}"
METHOD="${ALOLITE_INSTALL_METHOD:-}"
CPU_PROFILE="${ALOLITE_CPU_PROFILE:-}"
OS_RELEASE_PATH="${ALOLITE_OS_RELEASE:-/etc/os-release}"
CPUINFO_PATH="${ALOLITE_CPUINFO:-/proc/cpuinfo}"
ACTION="install"

APPIMAGE_BIN="$HOME/.local/bin/alolite-desktop"
APPIMAGE_DESKTOP="$HOME/.local/share/applications/alolite.desktop"

usage() {
    cat << 'EOF'
Cách dùng: install.sh [tùy chọn]

Tùy chọn:
  --version <tag>   Cài phiên bản cụ thể (ví dụ: v0.2.1). Mặc định: latest
  --uninstall       Gỡ cài đặt AloLite (AppImage hoặc hướng dẫn lệnh theo distro)
  -h, --help        Hiển thị hướng dẫn này

Biến môi trường:
  ALOLITE_VERSION         Phiên bản cần cài (mặc định: latest)
  ALOLITE_INSTALL_METHOD  Ép kiểu cài đặt: deb | rpm | appimage
  ALOLITE_CPU_PROFILE     Ép profile CPU Linux: v2 | v3 (mặc định: tự nhận diện)
EOF
}

while [ "$#" -gt 0 ]; do
    case "$1" in
        --version)
            if [ "$#" -lt 2 ]; then
                echo "Lỗi: --version cần giá trị (ví dụ: v0.2.1)." >&2
                exit 1
            fi
            VERSION="$2"
            shift 2
            ;;
        --uninstall)
            ACTION="uninstall"
            shift
            ;;
        -h|--help)
            usage
            exit 0
            ;;
        *)
            echo "Lỗi: Tham số không hợp lệ: $1" >&2
            usage >&2
            exit 1
            ;;
    esac
done

run_as_root() {
    if [ "$(id -u)" -eq 0 ]; then
        "$@"
    elif command -v sudo >/dev/null 2>&1; then
        sudo "$@"
    else
        echo "Lỗi: Cần quyền root hoặc sudo để cài đặt gói hệ thống." >&2
        exit 1
    fi
}

detect_method() {
    if [ -n "$METHOD" ]; then
        case "$METHOD" in
            deb|rpm|appimage)
                echo "$METHOD"
                return
                ;;
            *)
                echo "Lỗi: ALOLITE_INSTALL_METHOD phải là deb, rpm, hoặc appimage (nhận được: $METHOD)." >&2
                exit 1
                ;;
        esac
    fi

    local os_id="" os_like=""
    if [ -r "$OS_RELEASE_PATH" ]; then
        # Read OS identifiers without sourcing arbitrary shell code; tolerate missing fields under pipefail.
        os_id="$(grep -E '^ID=' "$OS_RELEASE_PATH" | head -n1 | cut -d= -f2- | tr -d '"' | tr '[:upper:]' '[:lower:]' || true)"
        os_like="$(grep -E '^ID_LIKE=' "$OS_RELEASE_PATH" | head -n1 | cut -d= -f2- | tr -d '"' | tr '[:upper:]' '[:lower:]' || true)"
    fi

    if command -v apt-get >/dev/null 2>&1 && [[ " $os_id $os_like " =~ (debian|ubuntu) ]]; then
        echo "deb"
    elif command -v dnf >/dev/null 2>&1 && [[ " $os_id $os_like " =~ (fedora|rhel|centos|rocky|almalinux) ]]; then
        echo "rpm"
    else
        echo "appimage"
    fi
}

detect_cpu_profile() {
    if [ -n "$CPU_PROFILE" ]; then
        case "$CPU_PROFILE" in
            v2|x86-64-v2|x86_64-v2|legacy)
                echo "v2"
                return
                ;;
            v3|x86-64-v3|x86_64-v3|modern)
                echo "v3"
                return
                ;;
            *)
                echo "Lỗi: ALOLITE_CPU_PROFILE phải là v2 hoặc v3 (nhận được: $CPU_PROFILE)." >&2
                exit 1
                ;;
        esac
    fi

    if [ -r "$CPUINFO_PATH" ]; then
        local flags=""
        flags="$(grep -m1 -E '^flags[[:space:]]*:' "$CPUINFO_PATH" | cut -d: -f2- || true)"
        local padded=" ${flags} "
        if [[ "$padded" == *" avx2 "* ]] && \
           [[ "$padded" == *" fma "* ]] && \
           [[ "$padded" == *" bmi1 "* ]] && \
           [[ "$padded" == *" bmi2 "* ]] && \
           [[ "$padded" == *" movbe "* ]] && \
           [[ "$padded" == *" f16c "* ]]; then
            echo "v3"
            return
        fi
    fi

    echo "v2"
}

uninstall_alolite() {
    local removed=0

    for target in "$APPIMAGE_BIN" "$APPIMAGE_DESKTOP"; do
        if [ -e "$target" ]; then
            rm -f "$target"
            removed=1
        fi
    done

    if [ "$removed" -eq 1 ]; then
        if command -v update-desktop-database >/dev/null 2>&1; then
            update-desktop-database "$HOME/.local/share/applications" >/dev/null 2>&1 || true
        fi
        echo "Đã gỡ bản cài đặt AppImage tại ~/.local."
    fi

    if command -v dpkg >/dev/null 2>&1 && dpkg -s alolite >/dev/null 2>&1; then
        echo "Phát hiện gói .deb đang được cài. Gỡ bằng lệnh: sudo apt-get remove alolite"
        removed=1
    fi
    if command -v rpm >/dev/null 2>&1 && rpm -q alolite >/dev/null 2>&1; then
        echo "Phát hiện gói .rpm đang được cài. Gỡ bằng lệnh: sudo dnf remove alolite"
        removed=1
    fi

    if [ "$removed" -eq 0 ]; then
        echo "Không tìm thấy bản cài đặt AloLite nào."
    fi
}

if [ "$ACTION" = "uninstall" ]; then
    uninstall_alolite
    exit 0
fi

OS_NAME="$(uname -s)"
ARCH_NAME="$(uname -m)"
if [ "$OS_NAME" != "Linux" ]; then
    echo "Lỗi: Script này chỉ hỗ trợ Linux (hiện tại: $OS_NAME)." >&2
    exit 1
fi
if [ "$ARCH_NAME" != "x86_64" ]; then
    echo "Lỗi: Bản phát hành hiện chỉ hỗ trợ kiến trúc x86_64 (hiện tại: $ARCH_NAME)." >&2
    exit 1
fi

for cmd in curl sha256sum grep; do
    if ! command -v "$cmd" >/dev/null 2>&1; then
        echo "Lỗi: Thiếu công cụ bắt buộc '$cmd'." >&2
        exit 1
    fi
done

if [ "$VERSION" != "latest" ]; then
    if [[ "$VERSION" == *$'\n'* ]] || [[ "$VERSION" == *$'\r'* ]] || [[ "$VERSION" == *..* ]] || [[ ! "$VERSION" =~ ^v[0-9]+\.[0-9]+\.[0-9]+([-.][0-9A-Za-z.]+)?$ ]]; then
        echo "Lỗi: Phiên bản không hợp lệ: $VERSION (chấp nhận 'latest' hoặc thẻ semver như v0.2.1)." >&2
        exit 1
    fi
fi

TARGET_METHOD="$(detect_method)"
TARGET_CPU_PROFILE="$(detect_cpu_profile)"

CURL_PROTO_ARGS=(--proto '=https' --tlsv1.2)
if [ -n "${ALOLITE_BASE_URL:-}" ]; then
    BASE_URL="${ALOLITE_BASE_URL%/}"
    case "$BASE_URL" in
        https://*)
            CURL_PROTO_ARGS=(--proto '=https' --tlsv1.2)
            ;;
        file://*)
            CURL_PROTO_ARGS=(--proto '=file')
            ;;
        *)
            echo "Lỗi: ALOLITE_BASE_URL chỉ hỗ trợ https:// (hoặc file:// cho kiểm thử cục bộ)." >&2
            exit 1
            ;;
    esac
elif [ "$VERSION" = "latest" ]; then
    BASE_URL="https://github.com/${REPO}/releases/latest/download"
else
    BASE_URL="https://github.com/${REPO}/releases/download/${VERSION}"
fi

TMP_DIR="$(mktemp -d)"
trap 'rm -rf "$TMP_DIR"' EXIT

echo "Đang tải danh sách checksum từ ${BASE_URL}/SHA256SUMS.txt..."
curl -fsSL "${CURL_PROTO_ARGS[@]}" "${BASE_URL}/SHA256SUMS.txt" -o "$TMP_DIR/SHA256SUMS.txt"

case "$TARGET_METHOD" in
    deb)      EXT_REGEX='\.deb$' ;;
    rpm)      EXT_REGEX='\.rpm$' ;;
    appimage) EXT_REGEX='\.AppImage$' ;;
esac

select_asset_line() {
    local sums_file="$1"
    local ext_regex="$2"
    local cpu_profile="$3"
    local line=""

    if [ "$cpu_profile" = "v3" ]; then
        line="$(grep -E "^[0-9a-fA-F]{64}[[:space:]]+[^[:space:]/]+-v3${ext_regex}" "$sums_file" | head -n1 || true)"
        if [ -n "$line" ]; then
            printf '%s\n' "$line"
            return
        fi
    fi

    line="$(grep -E "^[0-9a-fA-F]{64}[[:space:]]+[^[:space:]/]+-v2${ext_regex}" "$sums_file" | head -n1 || true)"
    if [ -n "$line" ]; then
        printf '%s\n' "$line"
        return
    fi

    # Fallback for older single-artifact releases without -v2/-v3 suffix (never pick -v3 on v2 CPU).
    grep -E "^[0-9a-fA-F]{64}[[:space:]]+[^[:space:]/]+${ext_regex}" "$sums_file" | grep -Ev -- "-v3${ext_regex}" | head -n1 || true
}

ASSET_LINE="$(select_asset_line "$TMP_DIR/SHA256SUMS.txt" "$EXT_REGEX" "$TARGET_CPU_PROFILE")"
if [ -z "$ASSET_LINE" ]; then
    echo "Lỗi: Không tìm thấy gói phù hợp (${TARGET_METHOD}, ${TARGET_CPU_PROFILE}) trong SHA256SUMS.txt." >&2
    exit 1
fi

ASSET_NAME="${ASSET_LINE##*[[:space:]]}"
case "$ASSET_NAME" in
    *..*)
        echo "Lỗi: Tên gói trong SHA256SUMS.txt không hợp lệ: $ASSET_NAME" >&2
        exit 1
        ;;
esac

echo "Đang tải ${ASSET_NAME}..."
curl -fsSL "${CURL_PROTO_ARGS[@]}" "${BASE_URL}/${ASSET_NAME}" -o "$TMP_DIR/$ASSET_NAME"

echo "Đang kiểm tra SHA-256..."
(cd "$TMP_DIR" && printf '%s\n' "$ASSET_LINE" | sha256sum -c -)

case "$TARGET_METHOD" in
    deb)
        echo "Đang cài đặt ${ASSET_NAME} qua apt-get..."
        run_as_root apt-get update -qq
        run_as_root apt-get install -y "$TMP_DIR/$ASSET_NAME"
        echo "Đã cài đặt xong AloLite. Mở bằng lệnh: alolite-desktop (MCP stdio: alolite-mcp)"
        ;;
    rpm)
        echo "Đang cài đặt ${ASSET_NAME} qua dnf..."
        run_as_root dnf install -y "$TMP_DIR/$ASSET_NAME"
        echo "Đã cài đặt xong AloLite. Mở bằng lệnh: alolite-desktop (MCP stdio: alolite-mcp)"
        ;;
    appimage)
        BIN_DIR="$(dirname "$APPIMAGE_BIN")"
        APP_DIR="$(dirname "$APPIMAGE_DESKTOP")"
        mkdir -p "$BIN_DIR" "$APP_DIR"

        install -m 755 "$TMP_DIR/$ASSET_NAME" "$APPIMAGE_BIN"

        cat > "$APPIMAGE_DESKTOP" << EOF
[Desktop Entry]
Type=Application
Version=1.0
Name=AloLite
GenericName=Instant Messaging Client
Comment=Lightweight native instant messaging client in Rust + Tauri
Exec=$APPIMAGE_BIN
Icon=alolite
Terminal=false
Categories=Network;InstantMessaging;Chat;
Keywords=zalo;chat;messenger;rust;tauri;alolite;
StartupWMClass=alolite-desktop
EOF
        if command -v update-desktop-database >/dev/null 2>&1; then
            update-desktop-database "$APP_DIR" >/dev/null 2>&1 || true
        fi

        echo "Đã cài đặt AppImage tại: $APPIMAGE_BIN"
        case ":${PATH}:" in
            *":${BIN_DIR}:"*) ;;
            *) echo "Lưu ý: Thêm $BIN_DIR vào PATH để chạy trực tiếp lệnh 'alolite-desktop'." ;;
        esac
        echo "Lưu ý: AppImage yêu cầu FUSE (libfuse2 / fuse2) trên một số bản phân phối Linux."
        ;;
esac
