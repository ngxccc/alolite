#!/usr/bin/env bash
# Package AloLite as a Red Hat package (.rpm)
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
cd "$ROOT_DIR"

VERSION="${1:-$(cargo metadata --locked --no-deps --format-version 1 \
  | jq -r '.packages[] | select(.name == "alolite-core") | .version')}"

echo "=== Packaging .rpm for AloLite v${VERSION} ==="
if [ ! -f target/release/alolite-mcp ] || [ ! -f target/release/alolite-desktop ]; then
  bun install --frozen-lockfile
  (cd apps/desktop && bun run build)
  cargo build --release --locked --bin alolite-mcp --bin alolite-desktop
  strip target/release/alolite-mcp target/release/alolite-desktop || true
fi

mkdir -p dist rpmbuild/{BUILD,RPMS,SOURCES,SPECS,SRPMS}

cat > rpmbuild/SPECS/alolite.spec << EOF
Name:           alolite
Version:        ${VERSION}
Release:        1
Summary:        Lightweight native messaging client in Rust + Tauri
License:        Proprietary (Source-Available)
URL:            https://github.com/ngxccc/alolite
BuildArch:      x86_64
AutoReqProv:    no
Requires:       gtk3, webkit2gtk4.1, libsoup3, gstreamer1-plugins-base, gstreamer1-plugins-good
Recommends:     gstreamer1-plugins-bad-free, gstreamer1-libav
%description
Lightweight native desktop messaging client written in Rust + Tauri.

%install
mkdir -p %{buildroot}/usr/bin
mkdir -p %{buildroot}/usr/share/applications
mkdir -p %{buildroot}/usr/share/icons/hicolor/256x256/apps
mkdir -p %{buildroot}/usr/share/metainfo
install -m 755 %{_topdir}/../target/release/alolite-mcp %{buildroot}/usr/bin/alolite-mcp
install -m 755 %{_topdir}/../target/release/alolite-desktop %{buildroot}/usr/bin/alolite-desktop
install -m 644 %{_topdir}/../packaging/linux/alolite.desktop %{buildroot}/usr/share/applications/alolite.desktop
install -m 644 %{_topdir}/../assets/app_icon.png %{buildroot}/usr/share/icons/hicolor/256x256/apps/alolite.png
install -m 644 %{_topdir}/../packaging/linux/io.github.ngxccc.alolite.metainfo.xml %{buildroot}/usr/share/metainfo/io.github.ngxccc.alolite.metainfo.xml

%files
/usr/bin/alolite-mcp
/usr/bin/alolite-desktop
/usr/share/applications/alolite.desktop
/usr/share/icons/hicolor/256x256/apps/alolite.png
/usr/share/metainfo/io.github.ngxccc.alolite.metainfo.xml
EOF

rpmbuild --define "_topdir $(pwd)/rpmbuild" -bb rpmbuild/SPECS/alolite.spec
cp rpmbuild/RPMS/x86_64/*.rpm "dist/alolite-${VERSION}-1.x86_64.rpm"
rm -rf rpmbuild
echo "Created: dist/alolite-${VERSION}-1.x86_64.rpm"
