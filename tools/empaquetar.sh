#!/bin/sh
# Arma T4.app para esta Mac, firmada localmente. No la instala ni la abre.
#
#   tools/empaquetar.sh [carpeta de destino]     por defecto, .local
#
# macOS solo muestra avisos de una app empaquetada y firmada. Con esta firma no se puede repartir.
set -e
root=$(cd "$(dirname "$0")/.." && pwd)
to=${1:-$root/.local}
export CARGO_TARGET_DIR=$("$root/tools/carpeta-de-compilacion.sh")
# La versión sube sola con cada commit: es lo que muestra Settings y lo que lleva el paquete.
export T4_VERSION=0.1.$(git -C "$root" rev-list --count HEAD)
(cd "$root" && nice cargo build --release -p t4)
mkdir -p "$to"
new=$(mktemp -d "$to/.T4.XXXXXX")
trap 'rm -rf "$new"' EXIT
app=$new/T4.app
mkdir -p "$app/Contents/MacOS"
cp "$CARGO_TARGET_DIR/release/t4" "$app/Contents/MacOS/t4"
cat > "$app/Contents/Info.plist" <<P
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleName</key><string>T4</string>
<key>CFBundleDisplayName</key><string>T4</string>
<key>CFBundleIdentifier</key><string>local.t4</string>
<key>CFBundleExecutable</key><string>t4</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleShortVersionString</key><string>$T4_VERSION</string>
<key>CFBundleVersion</key><string>$T4_VERSION</string>
<key>LSMinimumSystemVersion</key><string>13.0</string>
<key>NSHighResolutionCapable</key><true/>
<key>NSLocalNetworkUsageDescription</key><string>T4 connects to T3 Code on your other computers.</string>
</dict></plist>
P
codesign --force --sign - "$app"
codesign --verify --strict "$app"
[ ! -e "$to/T4.app" ] || rm -rf "$to/T4.app"
mv "$app" "$to/T4.app"
echo "$to/T4.app"
