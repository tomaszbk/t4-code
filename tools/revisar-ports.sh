#!/bin/sh
# Revisión manual. Sólo consulta los HEAD públicos y muestra qué comparar.
# Mover cada referencia después de revisar el diff, adaptar el cambio y probar.
set -eu
case "${1:-}" in
    --sin-red) red=no ;;
    '') red=si ;;
    *) echo 'Uso: tools/revisar-ports.sh [--sin-red]' >&2; exit 2 ;;
esac
[ "$#" -le 1 ] || exit 2
fallo=0
revisar_fuente() {
    nombre=$1
    proyecto=$2
    base=$3
    url=https://github.com/$proyecto
    printf '\n%s · %s\n' "$nombre" "$url/commit/$base"
    [ "$red" = si ] || return 0
    if ! salida=$(GIT_TERMINAL_PROMPT=0 git -c http.lowSpeedLimit=10 -c http.lowSpeedTime=20 ls-remote --exit-code "$url.git" HEAD); then
        printf 'No se pudo consultar %s. La referencia se conserva.\n' "$nombre" >&2
        fallo=1
        return
    fi
    actual=$(printf '%s\n' "$salida" | awk '$2 == "HEAD" && length($1) == 40 && $1 ~ /^[0-9a-f]+$/ {print $1}')
    if [ "${#actual}" -ne 40 ]; then
        printf 'La respuesta de %s no contiene una revisión válida.\n' "$nombre" >&2
        fallo=1
    elif [ "$actual" = "$base" ]; then
        printf 'Sin cambios desde la revisión.\n'
    else
        printf 'Revisar %s/compare/%s...%s\n' "$url" "$base" "$actual"
    fi
}

revisar_fuente T3 pingdotgg/t3code dbef48a3e1fc7131aa392d6d28ee41c893c43bef
revisar_fuente Hex anomalyco/hex 8014ab6b17dd98d7b169523c11ed1cf41dd0dc38
revisar_fuente Freefall walidboulanouar/freefall 855d3eeb535fd69f07bb223c2dac695e5e71addf
exit "$fallo"
