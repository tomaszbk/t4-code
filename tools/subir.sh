#!/bin/sh
# Publica una versión para todos en github.com/tomaszbk/t4-code. Las T4 ya instaladas la ofrecen solas.
#
#   T4_LLAVES=CARPETA tools/subir.sh NOTAS DESTINO     la arma con tools/publicar.sh y la sube
#   tools/subir.sh --armada NOTAS DESTINO              sube la que ya está armada en DESTINO
#   tools/subir.sh --sumar-linux DESTINO               suma el paquete de Linux a la que ya está publicada, con lo que
#                                                      dejó en DESTINO tools/publicar.sh --sumar-linux
#
# Con T4_LINUX=T4-linux-x86_64.tar.gz la nueva sale también para Linux (ver tools/publicar.sh).
set -e
root=$(cd "$(dirname "$0")/.." && pwd)
repo=tomaszbk/t4-code
armada=
sumar=
case $1 in
--armada) armada=1; shift ;;
--sumar-linux) armada=1; sumar=1 ;;
esac
[ $# -eq 2 ] && { [ -n "$sumar" ] || [ -s "$1" ]; } || { echo "uso: tools/subir.sh [--armada] NOTAS DESTINO | --sumar-linux DESTINO" >&2; exit 1; }
(cd "$root" && kai status --json) | grep -q '"files":\[\]' || { echo "subir: hay cambios sin guardar en Kai" >&2; exit 1; }
[ -n "$armada" ] || "$root/tools/publicar.sh" "$1" "$2" >/dev/null
llave=$(sed -n 's/^pub const LLAVE_PUBLICA: str = "\(.*\)"$/\1/p' "$root/src/feed.blood")
firma=$("$root/tools/publicador.sh")
if [ -n "$sumar" ]; then version=$("$firma" comprobar "$2/latest.json" "$llave")
else version=$("$firma" comprobar "$2/latest.json" "$llave" "$2"); fi
[ "$version" = "$(sed -n 's/^pub const VERSION: str = "\(.*\)"$/\1/p' "$root/src/feed.blood")" ]

# El paquete de Linux va si latest.json lo anuncia.
linux=
if grep -qF T4-linux-x86_64.tar.gz "$2/latest.json"; then linux=$2/T4-linux-x86_64.tar.gz; fi

if [ -n "$sumar" ]; then
  [ -n "$linux" ] && [ -s "$linux" ] || { echo "subir: en $2 no está el paquete de Linux" >&2; exit 1; }
  # Los demás paquetes tienen que ser los que ya están arriba. Lo único que cambia es lo de Linux.
  tmp=$(mktemp -d)
  trap 'rm -rf "$tmp"' EXIT
  gh release download "v$version" -R "$repo" -D "$tmp" -p T4-mac.zip -p T4-android.apk
  cp "$linux" "$tmp/"
  "$firma" comprobar "$2/latest.json" "$llave" "$tmp" >/dev/null
  # Primero el paquete: hasta que no está, nadie lo tiene que ver anunciado.
  gh release upload "v$version" -R "$repo" --clobber "$linux"
  gh release upload "v$version" -R "$repo" --clobber "$2/latest.json"
  exit
fi

# Se ve recién cuando subieron todos los archivos.
gh release create "v$version" -R "$repo" --draft --target main --title "T4 $version" --notes "$(sed 's/^/- /' "$1")" \
  "$2/T4-mac.zip" "$2/T4-android.apk" "$2/latest.json" "$2/LICENSES.txt" ${linux:+"$linux"}
gh release edit "v$version" -R "$repo" --draft=false --latest
