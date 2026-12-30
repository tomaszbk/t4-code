#!/bin/sh
# Los avisos de lo que T4 usa o porta, para que viajen con cada versión. Salen por la salida. Con `linux`, también los
# de lo que solo va en ese paquete; con `android`, los del suyo.
set -e
root=$(cd "$(dirname "$0")/.." && pwd)
blood=$(dirname "$(blood toolchain which 2>/dev/null || readlink -f "$(command -v blood)")")
[ -f "$blood/THIRD-PARTY-NOTICES.md" ] || blood=$HOME/.blood/toolchains/v$(sed -n 's/^ *toolchain: "\(.*\)"/\1/p' "$root/package.blood")
cat <<P
T4 is an unofficial client for T3 Code. It uses or ports code from these projects.

P
una() { printf '\n==== %s ====\n\n' "$1"; cat "$2"; }
una "T3 Code: behavior, measures, texts, filled icons" "$root/licencias/t3code.txt"
if [ "${1:-}" != android ]; then
    una "Hex: spoken cues and annotated capture" "$root/licencias/hex.txt"
    una "Freefall: guidance, commands and desktop controls" "$root/licencias/freefall.txt"
fi
una "VS Code Codicons: source-control" "$root/licencias/codicons.txt"
una "Lucide 0.564: line icons" "$root/licencias/lucide.txt"
una "Pierre Trees 1.0.0: file icons" "$root/licencias/pierre.txt"
una "Blood: language, standard library and packages" "$blood/LICENSE"
una "Blood: third-party notices" "$blood/THIRD-PARTY-NOTICES.md"
una "Unicode License V3" "$blood/UNICODE-LICENSE.txt"
[ "$1" != android ] || una "ZXing 3.5.3: QR codes" "$root/licencias/zxing.txt"
[ "$1" != linux ] || una "wgpu-native 29: lib/libwgpu_native.so" "$root/licencias/wgpu-native.txt"
[ "$1" != linux ] || una "GTK Layer Shell: lib/libgtk-layer-shell.so.0" "$root/licencias/gtk-layer-shell.txt"
[ "$1" != linux ] || una "Inter 4.1: fonts/Inter-*.ttf" "$root/licencias/inter.txt"
