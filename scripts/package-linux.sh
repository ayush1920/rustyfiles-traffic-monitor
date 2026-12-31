#!/usr/bin/env bash
# Run from the repository root. No installation or root access is required.
set -eu
app=traffic-monitor
panel=xfce4-traffic-monitor-plugin
version=0.1.3
arch=$(dpkg --print-architecture)
case $arch in
  amd64) triplet=x86_64-linux-gnu ;;
  arm64) triplet=aarch64-linux-gnu ;;
  *) echo "Unsupported architecture $arch" >&2; exit 1 ;;
esac
out=${OUT:-"$PWD/dist/linux"}
bin=${CARGO_TARGET_DIR:-target}/release
if [ "${SKIP_BUILD:-0}" != 1 ]; then cargo build --locked --release -p tm-app -p tm-xfce; fi
root=$(mktemp -d)
mkdir -p "$out"
for pkg in "$app" "$panel"; do
    dest=$root/$pkg
    mkdir -p "$dest/DEBIAN"
    if [ "$pkg" = "$app" ]; then
        desc="TrafficMonitor desktop and quota monitor"
        deps="libc6 (>= 2.38), libgtk-3-0t64 | libgtk-3-0, libgdk-pixbuf-2.0-0, libglib2.0-0t64 | libglib2.0-0, libgcc-s1"
        install -Dm755 "$bin/rustyfiles-traffic-monitor" "$dest/usr/bin/traffic-monitor"
        install -Dm644 assets/icon.svg "$dest/usr/share/icons/hicolor/scalable/apps/traffic-monitor.svg"
        mkdir -p "$dest/usr/share/applications"
        cat >"$dest/usr/share/applications/traffic-monitor.desktop" <<'EOF'
[Desktop Entry]
Type=Application
Name=TrafficMonitor
Comment=View network rates, resources and AI quotas
Icon=traffic-monitor
Exec=traffic-monitor
Categories=System;Monitor;
Terminal=false
EOF
    else
        desc="TrafficMonitor panel plugin for Xfce"
        deps="traffic-monitor (= $version), xfce4-panel (>= 4.16), libxfce4panel-2.0-4"
        install -Dm755 "$bin/libtrafficmonitor.so" "$dest/usr/lib/$triplet/xfce4/panel/plugins/libtrafficmonitor.so"
        mkdir -p "$dest/usr/share/xfce4/panel/plugins"
        cat >"$dest/usr/share/xfce4/panel/plugins/trafficmonitor.desktop" <<'EOF'
[Xfce Panel]
Type=X-XFCE-PanelPlugin
Name=TrafficMonitor
Comment=Network, resources and AI quotas
Icon=traffic-monitor
X-XFCE-Module=trafficmonitor
X-XFCE-Internal=FALSE
X-XFCE-API=2.0
EOF
    fi
    install -Dm644 assets/providers/LICENSE "$dest/usr/share/doc/$pkg/provider-icons.txt"
    cat >"$dest/DEBIAN/control" <<EOF
Package: $pkg
Version: $version
Architecture: $arch
Section: utils
Priority: optional
Maintainer: TrafficMonitor contributors <noreply@localhost>
Depends: $deps
Recommends: curl, libnotify-bin
Description: $desc
EOF
    dpkg-deb --root-owner-group --build "$dest" "$out/${pkg}_${version}_$arch.deb"
done
(cd "$out" && sha256sum "${app}_${version}_$arch.deb" "${panel}_${version}_$arch.deb" >SHA256SUMS)
