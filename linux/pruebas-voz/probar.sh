#!/bin/sh
# Todo lo que ve GTK pertenece al servidor virtual. El audio sintético usa
# appsrc. No se heredan direcciones de escritorios, buses o micrófonos.
set -eu
raiz=$(cd "$(dirname "$0")/../.." && pwd)
tmp=$(mktemp -d "${TMPDIR:-/tmp}/t4-prueba-voz.XXXXXXXX")
trap 'rm -rf "$tmp"' EXIT
cd "$tmp"
export HOME=$tmp TMPDIR=$tmp XDG_RUNTIME_DIR=$tmp
cc=${BLOOD_CC:-clang}
"$raiz/linux/voz-compilar.sh" lib/t4-voz
"$cc" -std=c23 -Wall -Wextra -Werror -U__ELF__ -fno-gnu-inline-asm "$raiz/linux/voz.c" "$raiz/linux/pruebas-voz/puente.c" -o puente
aislado() {
    env -i PATH="$PATH" HOME="$tmp" TMPDIR="$tmp" XDG_RUNTIME_DIR="$tmp" LANG=C.UTF-8 GDK_BACKEND=x11 \
        GSETTINGS_BACKEND=memory NO_AT_BRIDGE=1 GTK_USE_PORTAL=0 PULSE_SERVER="unix:$tmp/sin-pulso" \
        PIPEWIRE_REMOTE="t4-prueba-sin-pipewire" DBUS_SESSION_BUS_ADDRESS="unix:path=$tmp/sin-bus" \
        G_DEBUG=fatal-criticals xvfb-run -a -s '-screen 0 1440x900x24 -nolisten tcp' "$@"
}
aislado ./puente
pruebas=$raiz/linux/pruebas-voz
"$cc" -std=gnu17 -Wall -Wextra -Werror "$pruebas/sesion.c" "$pruebas/capa.c" "$pruebas/x11.c" "$pruebas/tinta.c" \
    "$pruebas/portal.c" "$raiz/linux/voz/pantalla.c" "$raiz/linux/voz/video.c" "$raiz/linux/voz/micro.c" "$raiz/linux/voz/archivos.c" -Wl,--wrap=gst_parse_launch \
    $(pkg-config --cflags --libs gtk+-3.0 gio-unix-2.0 \
    json-c gstreamer-app-1.0 gstreamer-video-1.0 x11 x11-xcb xcb xcomposite) -lm -ldl -o sesion
cat > bus.conf <<P
<busconfig>
  <type>session</type>
  <listen>unix:tmpdir=$tmp</listen>
  <policy context="default">
    <allow user="*"/><allow own="*"/><allow send_destination="*"/><allow receive_sender="*"/>
  </policy>
</busconfig>
P
# En la última prueba el proceso deja de leer antes del primer cuadro.
# El botón de cancelar debe seguir respondiendo aun con el tubo lleno.
mkdir bin
real=$(command -v ffmpeg)
cat >bin/ffmpeg <<EOF
#!/bin/sh
if [ -f sin-lectura ] && [ "\$2" != "-encoders" ]; then exec sleep 6; fi
exec "$real" "\$@"
EOF
chmod +x bin/ffmpeg
PATH="$tmp/bin:$PATH" aislado dbus-run-session --config-file="$tmp/bus.conf" -- env T4_BUS_AISLADO=1 ./sesion
"$cc" -std=gnu17 -Wall -Wextra -Werror "$pruebas/campos.c" "$raiz/linux/voz/campos.c" \
    $(pkg-config --cflags --libs gtk+-3.0 json-c atspi-2 gstreamer-app-1.0) -o campos
aislado dbus-run-session --config-file="$tmp/bus.conf" -- ./campos
