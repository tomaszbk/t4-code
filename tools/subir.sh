#!/bin/sh
# Publica el último commit para todos: una versión nueva en github.com/tomaszbk/t4-code, con la de Mac
# y la de Android, y el sitio de donde se bajan. Las T4 que ya están instaladas la ofrecen solas.
#
#   tools/subir.sh notas.txt             arma todo y lo deja en .local/publicas, sin subir nada
#   tools/subir.sh notas.txt --subir     además lo sube
#   tools/subir.sh --sitio               sube solo el sitio, sin versión nueva
#
# Las notas, en inglés, un renglón por cosa: es lo que lee quien actualiza. El código no se sube.
set -e
root=$(cd "$(dirname "$0")/.." && pwd)
repo=tomaszbk/t4-code
main=$(dirname "$(git -C "$root" rev-parse --path-format=absolute --git-common-dir)")
to=$main/.local/publicas

# El sitio y el README, que son lo único que hay en el repositorio.
sitio() {
  rm -rf "$to/repo"
  gh repo clone "$repo" "$to/repo" -- -q
  rsync -a --delete --exclude .git "$root/sitio/" "$to/repo/"
  cp "$to/versiones/LICENSES.txt" "$to/repo/"
  quien=$(gh api user --jq '"\(.id)+\(.login)@users.noreply.github.com"')
  cd "$to/repo"
  git add -A
  git -c user.name=tomaszbk -c user.email="$quien" commit -qm "$1" --allow-empty
  git -c credential.helper= -c credential.helper='!gh auth git-credential' push -q origin HEAD:main
}
[ "$1" = --sitio ] && { sitio Site; exit; }

notas=$(cd "$(dirname "$1")" && pwd)/$(basename "$1")
[ -s "$notas" ]
version=0.1.$(git -C "$root" rev-list --count HEAD)
export T4_FEED=https://github.com/$repo/releases/latest/download
export T4_LLAVE=$main/.local/llave-de-versiones
export T4_FEED_KEY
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

sitio "T4 $version"
# Se ve recién cuando subieron todos los archivos.
gh release create "v$version" -R "$repo" --draft --target main --title "T4 $version" \
  --notes "$(sed 's/^/- /' "$notas")" "$to"/versiones/T4-mac.zip "$to"/versiones/T4-android.apk \
  "$to"/versiones/latest.json "$to"/versiones/LICENSES.txt
gh release edit "v$version" -R "$repo" --draft=false --latest
