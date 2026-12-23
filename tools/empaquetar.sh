#!/bin/sh
# Arma T4.app para esta Mac, firmada localmente. No la instala ni la abre.
#
#   tools/empaquetar.sh [carpeta de destino]     por defecto, .local
#
# macOS solo muestra avisos de una app empaquetada y firmada. A quien la baje con el navegador macOS
# le pide confirmar, porque la firma no es de Apple: ver docs/install.sh.
set -e
root=$(cd "$(dirname "$0")/.." && pwd)
to=${1:-$root/.local}
export CARGO_TARGET_DIR=$("$root/tools/carpeta-de-compilacion.sh")
. "$root/tools/sin-rutas.sh"
# La versión sube sola con cada commit: es lo que muestra Settings y lo que lleva el paquete.
export T4_VERSION=0.1.$(git -C "$root" rev-list --count HEAD)
mkdir -p "$to"
to=$(cd "$to" && pwd)
# De dónde va a sacar las próximas, y con qué llave las comprueba: ver tools/publicar.sh.
(cd "$root" && nice cargo build --release -p t4-update)
export T4_FEED=${T4_FEED:-$to/versiones}
export T4_FEED_KEY=$("$CARGO_TARGET_DIR/release/t4-publish" key "${T4_LLAVE:-$to/llave-de-versiones}")
(cd "$root" && nice cargo build --release -p t4)
new=$(mktemp -d "$to/.T4.XXXXXX")
trap 'rm -rf "$new"' EXIT
app=$new/T4.app
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
strip -x -o "$app/Contents/MacOS/t4" "$CARGO_TARGET_DIR/release/t4"
cp "$root/assets/T4.icns" "$app/Contents/Resources/"
"$root/tools/licencias.py" > "$app/Contents/Resources/LICENSES.txt"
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
<key>CFBundleShortVersionString</key><string>$T4_VERSION</string>
<key>CFBundleVersion</key><string>$T4_VERSION</string>
<key>LSMinimumSystemVersion</key><string>13.0</string>
<key>NSHighResolutionCapable</key><true/>
<key>NSLocalNetworkUsageDescription</key><string>T4 connects to T3 Code on your other computers.</string>
<key>NSMicrophoneUsageDescription</key><string>T4 listens only while you dictate or record a meeting, and transcribes it on your own computers.</string>
<key>NSAudioCaptureUsageDescription</key><string>T4 records what the others say in a meeting only while you record one, and transcribes it on your own computers.</string>
</dict></plist>
P
# Con la firma propia los permisos de macOS duran de una versión a la otra. Sin ella anda igual.
if [ -n "$T4_FIRMA" ]; then "$root/tools/firma-mac.sh" firmar "$T4_FIRMA" "$app" 2>/dev/null
else codesign --force --sign - "$app" 2>/dev/null; fi
codesign --verify --strict "$app"
[ ! -e "$to/T4.app" ] || rm -rf "$to/T4.app"
mv "$app" "$to/T4.app"
echo "$to/T4.app"
