#!/bin/sh
# Arma la versión del último commit y la suma a la carpeta de versiones. Las T4 que miran esa carpeta
# la ofrecen solas: al abrir, y cada una hora.
#
#   tools/publicar.sh [carpeta]     por defecto, .local: ahí van `versiones` y la llave
#   T4_APK=T4.apk T4_NOTAS=notas.txt tools/publicar.sh     con la de Android, y qué cambió escrito a mano
#
# Para que la bajen otros, tools/subir.sh. La llave no se copia a ningún lado: quien la tiene puede
# hacer pasar cualquier cosa por una actualización.
set -e
root=$(cd "$(dirname "$0")/.." && pwd)
to=${1:-$root/.local}
if [ -n "$(git -C "$root" status --porcelain)" ]; then
  echo "publicar: hay cambios sin commit, y la versión sale de los commits" >&2
  exit 1
fi
mkdir -p "$to/versiones"
to=$(cd "$to" && pwd)
export CARGO_TARGET_DIR=$("$root/tools/carpeta-de-compilacion.sh")
export T4_LLAVE=${T4_LLAVE:-$to/llave-de-versiones}
export T4_FEED=${T4_FEED:-$to/versiones}
armado=$(mktemp -d "$to/.publicar.XXXXXX")
trap 'rm -rf "$armado"' EXIT
"$root/tools/empaquetar.sh" "$armado" >/dev/null
# Qué cambió desde la última que se publicó: un renglón por commit.
total=$(git -C "$root" rev-list --count HEAD)
antes=$(sed -n 's/.*version\\":\\"0\.1\.\([0-9]*\).*/\1/p' "$to/versiones/latest.json" 2>/dev/null || true)
{
  if [ -n "$T4_NOTAS" ]; then cat "$T4_NOTAS"
  else git -C "$root" log --format=%s -n "$((total - ${antes:-$((total - 5))}))"; fi
} | "$CARGO_TARGET_DIR/release/t4-publish" "$armado/T4.app" "$to/versiones" "$T4_LLAVE" ${T4_APK:+"$T4_APK"}
