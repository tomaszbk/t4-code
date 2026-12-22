#!/bin/sh
# t3-wire y t3-state tienen que servir sin Rune ni OpenCode (plan, sección 5).
set -e
for crate in t3-wire t3-state; do
  if cargo tree -p "$crate" -e normal --prefix none | grep -E '^(rune|opencode|session-view)'; then
    echo "$crate depende de la interfaz" >&2; exit 1
  fi
done
echo "capas: bien"
