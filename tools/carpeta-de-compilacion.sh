#!/bin/sh
# Le da a este checkout su propia carpeta de compilación, clonada de la del principal: en APFS no
# ocupa espacio y evita recompilar Rune. Compartir una sola no sirve: Cargo distingue las crates
# propias por su ruta dentro del proyecto, y toma como al día las que compiló otro checkout.
#
#   export CARGO_TARGET_DIR=$(tools/carpeta-de-compilacion.sh)
set -e
root=$(cd "$(dirname "$0")/.." && pwd)
main=$(dirname "$(git -C "$root" rev-parse --path-format=absolute --git-common-dir)")
[ "$root" = "$main" ] && { echo "$root/target"; exit; }
own="$root/.local/target"
if [ ! -d "$own" ]; then
  mkdir -p "$root/.local"
  rm -rf "$own.new"
  # Si otro está compilando, algún archivo intermedio puede desaparecer en el camino.
  cp -cRp "$main/target" "$own.new" 2>/dev/null || true
  rm -rf "$own.new"/*/incremental
  # Lo propio se compila de nuevo.
  for crate in "$root"/apps/* "$root"/crates/* "$root"/probes/*; do
    name=$(basename "$crate")
    rm -rf "$own.new"/*/.fingerprint/"$name"-[0-9a-f]*
  done
  mv "$own.new" "$own"
fi
echo "$own"
