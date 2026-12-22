#!/bin/sh
# Corre el CLI oficial de T3 contra un directorio de datos aparte. Nunca toca ~/.t3/userdata ni el puerto 3773.
# Uso: t3-test.sh serve | t3-test.sh pair | t3-test.sh <subcomando> ...
root=$(cd "$(dirname "$0")/../.." && pwd)
base="${T4_TEST_BASE:-$root/.local/t3-home}"
port="${T4_TEST_PORT:-3901}"
app='/Applications/T3 Code (Beta).app/Contents'
[ "$port" = 3773 ] && { echo "3773 es el servidor real" >&2; exit 1; }
case "$base" in "$HOME/.t3"|"$HOME/.t3/"|"$HOME/.t3/userdata"*) echo "base-dir real" >&2; exit 1;; esac
mkdir -p "$base"
run() {
  # Entorno limpio: sin las variables T3CODE_*/CLAUDE* del hilo que lo lanza.
  exec env -i HOME="$HOME" USER="$USER" LOGNAME="$USER" SHELL=/bin/zsh LANG=en_US.UTF-8 TMPDIR="$TMPDIR" \
    PATH="$HOME/.local/bin:/usr/bin:/bin:/usr/sbin:/sbin" \
    ELECTRON_RUN_AS_NODE=1 T3CODE_TELEMETRY_ENABLED=false T3CODE_HOME="$base" \
    "$app/MacOS/T3 Code (Beta)" "$app/Resources/app.asar/apps/server/dist/bin.mjs" "$@"
}
cmd="$1"; shift
case "$cmd" in
  serve) run serve --base-dir "$base" --host 127.0.0.1 --port "$port" "$@" ;;
  *) run "$cmd" "$@" --base-dir "$base" ;;
esac
