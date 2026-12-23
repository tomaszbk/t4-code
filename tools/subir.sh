#!/bin/sh
# Publica el último commit para todos: una versión nueva en github.com/tomaszbk/t4-code, con la de Mac
# y la de Android. Las T4 que ya están instaladas la ofrecen solas.
#
#   tools/subir.sh notas.txt             arma todo y lo deja en .local/publicas, sin subir nada
#   tools/subir.sh notas.txt --subir     además lo sube
#
# Las notas, en inglés, un renglón por cosa: es lo que lee quien actualiza. El sitio está en docs/ y se
# actualiza con cada push a main.
set -e
root=$(cd "$(dirname "$0")/.." && pwd)
repo=tomaszbk/t4-code
main=$(dirname "$(git -C "$root" rev-parse --path-format=absolute --git-common-dir)")
to=$main/.local/publicas

# La versión sale de lo que ya está en GitHub, así el código publicado es el que se compiló.
git -C "$root" fetch -q https://github.com/$repo main
if [ "$2" = --subir ] && { [ "$(git -C "$root" rev-parse HEAD FETCH_HEAD | uniq | wc -l)" -ne 1 ] || [ -n "$(git -C "$root" status --porcelain)" ]; }; then
  echo "subir: primero guardá todo y hacé git push a main" >&2
  exit 1
fi

notas=$(cd "$(dirname "$1")" && pwd)/$(basename "$1")
[ -s "$notas" ]
version=0.1.$(git -C "$root" rev-list --count HEAD)
export T4_FEED=https://github.com/$repo/releases/latest/download
export T4_LLAVE=$main/.local/llave-de-versiones
export T4_FEED_KEY
export T4_FIRMA=$main/.local/llave-de-mac
[ -f "$T4_FIRMA.p12" ] || { echo "subir: falta $T4_FIRMA.p12, ver tools/firma-mac.sh" >&2; exit 1; }
mkdir -p "$to"
export CARGO_TARGET_DIR=$("$root/tools/carpeta-de-compilacion.sh")
(cd "$root" && nice cargo build --release -p t4-update)
T4_FEED_KEY=$("$CARGO_TARGET_DIR/release/t4-publish" key "$T4_LLAVE")
"$root/tools/android.sh" "$to"
T4_APK=$to/T4.apk T4_NOTAS=$notas "$root/tools/publicar.sh" "$to"

# Nada de quien lo armó.
rm -rf "$to/revisar"
mkdir "$to/revisar"
unzip -q "$to/versiones/T4-mac.zip" -d "$to/revisar/mac"
unzip -q "$to/versiones/T4-android.apk" -d "$to/revisar/android"
if grep -rlaiE "$HOME|$(id -un)@|$(hostname -s)" "$to/revisar"; then
  echo "subir: lo de arriba lleva datos de esta computadora" >&2
  exit 1
fi
cp "$to/revisar/mac/T4.app/Contents/Resources/LICENSES.txt" "$to/versiones/"
rm -rf "$to/revisar"
[ "$2" = --subir ] || { echo "$to/versiones"; exit; }

# Se ve recién cuando subieron todos los archivos.
gh release create "v$version" -R "$repo" --draft --target main --title "T4 $version" \
  --notes "$(sed 's/^/- /' "$notas")" "$to"/versiones/T4-mac.zip "$to"/versiones/T4-android.apk \
  "$to"/versiones/latest.json "$to"/versiones/LICENSES.txt
gh release edit "v$version" -R "$repo" --draft=false --latest
