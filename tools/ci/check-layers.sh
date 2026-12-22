#!/bin/sh
# Los de datos y t4-eco tienen que servir sin Rune ni OpenCode (plan, sección 5).
set -e
for crate in t3-wire t3-state t3-actions t4-eco; do
  tree=$(cargo tree -p "$crate" -e normal --prefix none)
  if echo "$tree" | grep -E '^(rune|opencode|session-view)'; then
    echo "$crate depende de la interfaz" >&2; exit 1
  fi
done
echo "capas: bien"
