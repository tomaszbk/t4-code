#!/bin/sh
# Arma T4 para Linux, en Linux, y dice dónde quedó. No lo instala.
#
#   tools/linux.sh [carpeta]     por defecto, build: T4-linux-x86_64.tar.gz o T4-linux-arm64.tar.gz, según la máquina
#
#   T4_WGPU=PREFIJO     dónde está lib/libwgpu_native.so v29, si no la encuentra clang
#   T4_GLIBC=2.39       la glibc más nueva que puede pedir. Con la de Ubuntu 24.04 y Mint 22 anda en todas las de hoy
#   BLOOD_CPU=...       otro procesador mínimo
#
# Adentro va una carpeta `t4` que anda desde cualquier lado: el programa busca libwgpu_native en su propio `lib`. Lo
# demás que usa lo trae cualquier escritorio. Lo que hace falta para compilar está en linux/README.md.
set -e
root=$(cd "$(dirname "$0")/.." && pwd)
basta() { echo "linux: $1" >&2; exit 1; }
[ "$(uname -s)" = Linux ] || basta "esto se corre en Linux"
# Sin decirlo, Blood compila para procesadores más nuevos que los que todavía se usan.
case $(uname -m) in
x86_64) arq=x86_64 cpu=x86-64-v2 ;;
aarch64 | arm64) arq=arm64 cpu=generic ;;
*) basta "no hay T4 para $(uname -m)" ;;
esac
clang=${BLOOD_CC:-clang}
for p in blood "$clang" readelf strip ldd tar gzip pkg-config; do command -v "$p" >/dev/null || basta "falta $p"; done
pkg-config --exists --print-errors xcb-xinput xcb-shape atspi-2 || basta "faltan encabezados de XInput, Shape o AT-SPI"
# `ui` mete sus shaders con #embed. La clang de Ubuntu 24.04 y Mint 22 es la 18, que no lo tiene.
vclang=$("$clang" -dumpversion | cut -d. -f1)
[ "$vclang" -ge 19 ] || basta "$clang es la $vclang y hace falta la 19: instalá clang-19 y lld-19, y corré con BLOOD_CC=clang-19"
mkdir -p "${1:-$root/build}"
to=$(cd "${1:-$root/build}" && pwd)
version=$(sed -n 's/^pub const VERSION: str = "\(.*\)"$/\1/p' "$root/src/feed.blood")
[ -n "$version" ]
tmp=$(mktemp -d "$to/.T4-linux.XXXXXX")
trap 'rm -rf "$tmp"' EXIT

app=$tmp/t4
mkdir -p "$app/lib" "$app/fonts"
for estilo in Regular Medium SemiBold Bold Italic BoldItalic; do
  fuente=Inter-$estilo.ttf
  [ -s "$root/assets/fonts/$fuente" ] || basta "falta assets/fonts/$fuente"
  cp "$root/assets/fonts/$fuente" "$app/fonts/"
done
chmod 644 "$app/fonts/"*.ttf

# Los encabezados de wgpu deben estar en un directorio de sistema para que Blood acepte los de ui.
# Desde 0.0.24 ui declara las bibliotecas que detecta en la sección ELF .blood.deplibs.
[ -r /usr/local/include/webgpu/webgpu.h ] || [ -r /usr/include/webgpu/webgpu.h ] ||
  basta "instalá los encabezados de wgpu-native v29 en /usr/local/include/webgpu (linux/README.md)"
cat > "$tmp/cc" <<P
#!/bin/sh
exec "$(command -v "$clang")" -Wno-unused-command-line-argument -DUI_LINUX_HAS_WGPU=1 ${T4_WGPU:+-L"$T4_WGPU/lib"} -Wl,-rpath,'\$ORIGIN/lib' -L/usr/local/lib "\$@"
P
chmod +x "$tmp/cc"
(cd "$root" && BLOOD_CC=$tmp/cc BLOOD_CPU=${BLOOD_CPU:-$cpu} blood build t4.main --release -o "$tmp/crudo" >&2)

# El auxiliar de escritorio tiene su propio proceso y sus propias dependencias.
# Blood y los tests siguen enlazando con las bibliotecas de siempre.
BLOOD_CC="$clang" "$root/linux/voz-compilar.sh" "$tmp/t4-voz"
strip -o "$app/lib/t4-voz" "$tmp/t4-voz"
chmod 755 "$app/lib/t4-voz"
# La barra busca primero esta copia y después la del sistema. También sirve
# el paquete de ejecución sin encabezados ni archivo .pc.
capa=libgtk-layer-shell.so.0
dir_capa=$(pkg-config --variable=libdir gtk-layer-shell-0 2>/dev/null || :)
for origen_capa in "${dir_capa:-/usr/local/lib}/$capa" "$("$clang" -print-file-name="$capa")" "/usr/lib/$capa" "/usr/lib64/$capa"; do
  case "$origen_capa" in /*) ;; *) continue ;; esac
  [ -f "$origen_capa" ] || continue
  strip --strip-unneeded -o "$app/lib/$capa" "$origen_capa"
  chmod 755 "$app/lib/$capa"
  break
done
[ -f "$app/lib/$capa" ] || basta "falta $capa: instalá libgtk-layer-shell0 o libgtk-layer-shell-dev"
# GIO y GdkPixbuf ya vienen con los encabezados de GTK de la barra. El
# ejecutable sólo intenta cargar este módulo cuando se activan los avisos o la bandeja.
"$clang" -std=gnu17 -Wall -Wextra -O2 -fPIC -shared -Wl,-z,defs -fstack-protector-strong \
    "$root/linux/avisos-gio.c" $(pkg-config --cflags --libs gio-2.0 gdk-pixbuf-2.0) -ldl -o "$tmp/t4-avisos.so"
strip -o "$app/lib/t4-avisos.so" "$tmp/t4-avisos.so"
# El visor es opcional. El proceso principal no enlaza con WebKitGTK.
if pkg-config --exists 'webkit2gtk-4.1 >= 2.40' json-c; then
  "$clang" -std=gnu17 -O2 -Wall -Wextra -fstack-protector-strong \
    "$root/linux/html-visor.c" $(pkg-config --cflags --libs webkit2gtk-4.1 json-c) -lm -o "$tmp/t4-html"
  strip -o "$app/lib/t4-html" "$tmp/t4-html"
  chmod 755 "$app/lib/t4-html"
else
  echo "Faltan WebKitGTK 4.1 o json-c. Las páginas de HTML se abrirán en el navegador." >&2
fi
strip -o "$app/t4" "$tmp/crudo"
if command -v patchelf >/dev/null; then patchelf --set-rpath '$ORIGIN/lib' "$app/t4"; fi
dinamica() { LC_ALL=C readelf -dW "$1"; }
necesita() { dinamica "$1" | sed -n 's/.*(NEEDED).*\[\(.*\)\]$/\1/p'; }
case $(dinamica "$app/t4" | sed -n 's/.*(R[A-Z]*PATH).*\[\(.*\)\]$/\1/p') in
'$ORIGIN/lib' | '$ORIGIN/lib:'*) ;;
*) basta "el programa no busca primero en su carpeta lib; con patchelf instalado se arregla" ;;
esac

# La biblioteca con la que se enlazó, con el nombre por el que la va a buscar.
wgpu=$(necesita "$app/t4" | grep '^libwgpu_native\.so' || :)
[ -n "$wgpu" ] || basta "el programa no usa wgpu: falta wgpu-native v29"
if [ -n "$T4_WGPU" ]; then origen=$T4_WGPU/lib/$wgpu
else origen=$(ldd "$tmp/crudo" | awk -v n="$wgpu" '$1 == n && $3 ~ /^\// { print $3 }'); fi
[ -f "$origen" ] || origen=/usr/local/lib/$wgpu
[ -f "$origen" ] || basta "no se encuentra $wgpu; decí dónde está con T4_WGPU"
strip --strip-unneeded -o "$app/lib/$wgpu" "$origen"
chmod 755 "$app/t4" "$app/lib/$wgpu"

# `ui` compila sin ventana y sin avisar si faltan los paquetes de desarrollo.
for l in libwayland-client.so libxkbcommon.so libxcb.so libharfbuzz.so libfontconfig.so libfreetype.so; do
  necesita "$app/t4" | grep -q "^$l" || basta "se compiló sin $l: falta su paquete de desarrollo"
done
# Nada que no traiga cualquier escritorio.
for l in $(necesita "$app/t4"; necesita "$app/lib/$wgpu"); do
  case $l in
  "$wgpu" | libc.so.6 | libm.so.6 | libdl.so.2 | libpthread.so.0 | librt.so.1 | libutil.so.1 | libgcc_s.so.1 | ld-linux-*) ;;
  libwayland-client.so.0 | libxkbcommon.so.0 | libxcb.so.1 | libxcb-randr.so.0 | libxcb-render.so.0) ;;
  libharfbuzz.so.0 | libfontconfig.so.1 | libfreetype.so.6 | libdbus-1.so.3) ;;
  *) basta "usa $l, que no está en todas las distribuciones" ;;
  esac
done
pide=$(LC_ALL=C readelf -VW "$app/t4" "$app/lib/"* | grep -oE 'GLIBC_[0-9]+(\.[0-9]+)+' | sed 's/GLIBC_//' | sort -uV | tail -1)
tope=${T4_GLIBC:-2.39}
[ -n "$pide" ] || basta "no se pudo ver qué glibc pide"
[ "$(printf '%s\n%s\n' "$pide" "$tope" | sort -V | tail -1)" = "$tope" ] ||
  basta "pide la glibc $pide, y Ubuntu 24.04 y Mint 22 tienen la 2.39: hay que compilarlo en una distribución más vieja (linux/README.md)"

echo "$version" > "$app/VERSION"
cp "$root/assets/t4.svg" "$root/assets/t4.png" "$root/linux/install.sh" "$app/"
"$root/tools/licencias.sh" linux > "$app/LICENSES.txt"
chmod 644 "$app/VERSION" "$app/t4.svg" "$app/t4.png" "$app/LICENSES.txt"
chmod 755 "$app" "$app/lib" "$app/fonts" "$app/install.sh"

archivo=T4-linux-$arq.tar.gz
tar --owner=0 --group=0 --numeric-owner -C "$tmp" -cf - t4 | gzip -9n > "$tmp/$archivo"

# Lo que se va a bajar, mirado desde el archivo: sin datos de esta computadora, y arrancando desde otra carpeta.
mkdir "$tmp/revisar"
tar -xzf "$tmp/$archivo" -C "$tmp/revisar"
if grep -rlaiE "$HOME|$(id -un)@|$(uname -n)" "$tmp/revisar"; then basta "lo de arriba lleva datos de esta computadora"; fi
[ "$(env -i HOME=/ "$tmp/revisar/t4/t4" --version)" = "T4 $version" ] || basta "el programa empaquetado no arranca"
[ -f "$tmp/revisar/t4/lib/$capa" ] || basta "al paquete de Linux le falta $capa"
env -i "$(command -v ldd)" "$tmp/revisar/t4/t4" | grep -F "$wgpu" | grep -qF "$tmp/revisar/t4/lib/" || basta "no usa la $wgpu que lleva adentro"
mv "$tmp/$archivo" "$to/$archivo"
echo "glibc $pide, $(wc -c < "$to/$archivo" | tr -d ' ') bytes" >&2
echo "$to/$archivo"
