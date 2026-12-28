#!/bin/sh
# Arma una versión entera, la comprueba y la deja en una carpeta. No sube nada: para eso, tools/subir.sh.
#
#   T4_LLAVES=CARPETA [T4_LINUX=T4-linux-x86_64.tar.gz] tools/publicar.sh NOTAS DESTINO
#   T4_LLAVES=CARPETA T4_LINUX=T4-linux-x86_64.tar.gz tools/publicar.sh --sumar-linux DESTINO
#
# T4_LINUX es el paquete que armó tools/linux.sh en una máquina con Linux. Con --sumar-linux no se arma nada: a la
# versión que ya está publicada se le agrega ese paquete, y los de Mac y Android quedan como están.
#
# NOTAS es un texto en inglés, un renglón por cosa: es lo que lee quien actualiza. La versión sale de
# src/feed.blood (`VERSION` y `NUMERO_ANDROID`). En CARPETA están `llave-de-versiones`, `llave-de-mac` y
# `llave-de-android`. Ninguna se copia: quien las tiene puede hacer pasar cualquier cosa por una actualización.
set -e
root=$(cd "$(dirname "$0")/.." && pwd)
feed=https://github.com/tomaszbk/t4-code/releases/latest/download
basta() { echo "publicar: $1" >&2; exit 1; }
[ $# -eq 2 ] && [ -d "$T4_LLAVES" ] && { [ "$1" = --sumar-linux ] || [ -s "$1" ]; } || basta "uso: T4_LLAVES=CARPETA tools/publicar.sh NOTAS|--sumar-linux DESTINO"
notas=
if [ "$1" = --sumar-linux ]; then [ -n "$T4_LINUX" ] || basta "falta T4_LINUX"
else notas=$(cd "$(dirname "$1")" && pwd)/$(basename "$1"); fi
linux=
if [ -n "$T4_LINUX" ]; then
  [ -s "$T4_LINUX" ] || basta "no está $T4_LINUX"
  linux=$(cd "$(dirname "$T4_LINUX")" && pwd)/$(basename "$T4_LINUX")
  # Las T4 de cada procesador buscan el suyo por este nombre, y en latest.json hay lugar para uno.
  [ "$(basename "$linux")" = T4-linux-x86_64.tar.gz ] || basta "se publica T4-linux-x86_64.tar.gz, no $(basename "$linux")"
fi
mkdir -p "$2"
to=$(cd "$2" && pwd)
tmp=$(mktemp -d "$to/.publicar.XXXXXX")
trap 'rm -rf "$tmp"' EXIT

# Antes que nada, que la llave sea la que esperan las T4 instaladas: tiene que verificar lo ya publicado.
firma=$("$root/tools/publicador.sh")
llave=$("$firma" llave "$T4_LLAVES/llave-de-versiones")
[ "$llave" = "$(sed -n 's/^pub const LLAVE_PUBLICA: str = "\(.*\)"$/\1/p' "$root/src/feed.blood")" ] || basta "la llave no es la que lleva la app"
curl -fsSL "$feed/latest.json" -o "$tmp/publicada.json"
antes=$("$firma" comprobar "$tmp/publicada.json" "$llave") || basta "la llave no verifica la versión publicada"
version=$(sed -n 's/^pub const VERSION: str = "\(.*\)"$/\1/p' "$root/src/feed.blood")

# Lo que se va a bajar, mirado desde el archivo que se sube.
sin_datos_de_aca() { if grep -rlaiE "$HOME|$(id -un)@|$(hostname -s)" "$1"; then basta "lo de arriba lleva datos de esta computadora"; fi; }
revisar_linux() {
  mkdir -p "$tmp/revisar/linux"
  tar -xzf "$linux" -C "$tmp/revisar/linux"
  [ "$(ls -A "$tmp/revisar/linux")" = t4 ] || basta "el paquete de Linux no es una sola carpeta t4"
  de_linux=$tmp/revisar/linux/t4
  [ "$(cat "$de_linux/VERSION")" = "$version" ] || basta "el paquete de Linux no es la $version"
  [ -x "$de_linux/t4" ] && ls "$de_linux"/lib/libwgpu_native.so* >/dev/null || basta "al paquete de Linux le falta el programa o su biblioteca"
  # ELF de 64 bits para x86-64.
  [ "$(od -An -tx1 -N20 "$de_linux/t4" | tr -d ' \n' | cut -c1-10,37-40)" = 7f454c46023e00 ] || basta "el programa del paquete de Linux no es para x86_64"
  grep -qaF "T4 $version" "$de_linux/t4" || basta "el programa del paquete de Linux no es la $version"
  sin_datos_de_aca "$de_linux"
  [ "$linux" -ef "$to/$(basename "$linux")" ] || cp "$linux" "$to/"
}

if [ -z "$notas" ]; then
  [ "$antes" = "$version" ] || basta "la publicada es la $antes, y esto es la $version"
  revisar_linux
  "$firma" sumar-linux "$T4_LLAVES/llave-de-versiones" "$tmp/publicada.json" "$linux" > "$tmp/latest.json"
  [ "$("$firma" comprobar "$tmp/latest.json" "$llave")" = "$version" ]
  mv "$tmp/latest.json" "$to/latest.json"
  ls -l "$to" >&2
  echo "$version"
  exit
fi

[ "$antes" != "$version" ] && [ "$(printf '%s\n%s\n' "$antes" "$version" | sort -t. -k1,1n -k2,2n -k3,3n | tail -1)" = "$version" ] || basta "$version no es más nueva que $antes"
echo "la llave verifica la $antes publicada" >&2

# El pkg fetch de Android puede reemplazar una dependencia mientras la
# compilación de Mac la está leyendo de la misma caché. Terminar una antes
# de arrancar la otra también evita borrar el temporal con un proceso activo.
T4_LLAVE_ANDROID=$T4_LLAVES/llave-de-android "$root/tools/android.sh" --release "$tmp" > "$tmp/android.log" 2>&1 ||
  { cat "$tmp/android.log" >&2; basta "no se pudo armar la de Android"; }
T4_FIRMA=$T4_LLAVES/llave-de-mac "$root/tools/empaquetar.sh" "$tmp" >&2 || basta "no se pudo armar la de Mac"
rm -f "$to/T4-mac.zip" "$to/T4-android.apk" "$to/latest.json" "$to/LICENSES.txt"
[ -n "$linux" ] || rm -f "$to/T4-linux-x86_64.tar.gz"
ditto -c -k --keepParent "$tmp/T4.app" "$to/T4-mac.zip"
mv "$tmp/T4-android.apk" "$to/"
cp "$tmp/T4.app/Contents/Resources/LICENSES.txt" "$to/"

mkdir "$tmp/revisar" "$tmp/revisar/mac" "$tmp/revisar/android"
ditto -x -k "$to/T4-mac.zip" "$tmp/revisar/mac"
unzip -q "$to/T4-android.apk" -d "$tmp/revisar/android"
app=$tmp/revisar/mac/T4.app
codesign --verify --strict "$app"
for par in CFBundleIdentifier=local.t4 "CFBundleShortVersionString=$version" "CFBundleVersion=$version" CFBundleExecutable=t4; do
  [ "$(plutil -extract "${par%%=*}" raw -o - "$app/Contents/Info.plist")" = "${par#*=}" ] || basta "el paquete de Mac no dice $par"
done
sin_datos_de_aca "$tmp/revisar"
[ -z "$linux" ] || revisar_linux

"$firma" firmar "$T4_LLAVES/llave-de-versiones" "$to/T4-mac.zip" "$to/T4-android.apk" "$notas" ${linux:+"$linux"} > "$to/latest.json"
[ "$("$firma" comprobar "$to/latest.json" "$llave" "$to")" = "$version" ]
ls -l "$to" >&2
echo "$version"
