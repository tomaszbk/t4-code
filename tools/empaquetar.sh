#!/bin/sh
# Arma T4.app para esta Mac y dice dónde quedó. No la instala ni la abre.
#
#   tools/empaquetar.sh [carpeta]                    por defecto, build
#   T4_FIRMA=LLAVE tools/empaquetar.sh carpeta       con la firma propia (ver tools/firma-mac.sh)
#
# Sin T4_FIRMA queda firmada solo para esta Mac: anda igual, pero macOS vuelve a pedir los permisos.
set -e
root=$(cd "$(dirname "$0")/.." && pwd)
to=${1:-$root/build}
mkdir -p "$to"
to=$(cd "$to" && pwd)
version=$(sed -n 's/^pub const VERSION: str = "\(.*\)"$/\1/p' "$root/src/feed.blood")
[ -n "$version" ]
new=$(mktemp -d "$to/.T4.XXXXXX")
trap 'rm -rf "$new"' EXIT
app=$new/T4.app
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
# El mínimo debe coincidir con LSMinimumSystemVersion. Si se omite, Blood apunta a macOS 15.
export MACOSX_DEPLOYMENT_TARGET=14.4
(cd "$root" && blood build t4.main --release -o "$new/t4" >&2)
strip -x -o "$app/Contents/MacOS/t4" "$new/t4" 2>/dev/null
vtool -show-build "$app/Contents/MacOS/t4" | grep -q "minos $MACOSX_DEPLOYMENT_TARGET$" ||
  { echo "empaquetar: Blood no compiló para la macOS $MACOSX_DEPLOYMENT_TARGET" >&2; exit 1; }
cp "$root/assets/T4.icns" "$app/Contents/Resources/"
"$root/tools/licencias.sh" > "$app/Contents/Resources/LICENSES.txt"
cat > "$app/Contents/Info.plist" <<P
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleName</key><string>T4</string>
<key>CFBundleDisplayName</key><string>T4</string>
<key>CFBundleIdentifier</key><string>local.t4</string>
<key>CFBundleExecutable</key><string>t4</string>
<key>CFBundleIconFile</key><string>T4</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleShortVersionString</key><string>$version</string>
<key>CFBundleVersion</key><string>$version</string>
<key>LSMinimumSystemVersion</key><string>$MACOSX_DEPLOYMENT_TARGET</string>
<key>NSHighResolutionCapable</key><true/>
<key>NSMicrophoneUsageDescription</key><string>T4 uses the microphone to transcribe your voice into notes and questions.</string>
<key>NSLocalNetworkUsageDescription</key><string>T4 connects to T3 Code on your other computers.</string>
</dict></plist>
P
if [ -n "$T4_FIRMA" ]; then "$root/tools/firma-mac.sh" firmar "$T4_FIRMA" "$app" 2>/dev/null
else codesign --force --sign - "$app" 2>/dev/null; fi
codesign --verify --strict "$app"
[ ! -e "$to/T4.app" ] || rm -rf "$to/T4.app"
mv "$app" "$to/T4.app"
echo "$to/T4.app"
