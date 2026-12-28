#!/bin/sh
# Compila el que firma las versiones y dice dónde quedó. Ver tools/publicador/main.blood.
set -e
root=$(cd "$(dirname "$0")/.." && pwd)
to=$root/build/publicador
mkdir -p "$to/src"
cp "$root/tools/publicador/package.blood" "$to/"
cp "$root/tools/publicador/main.blood" "$root/src/feed.blood" "$to/src/"
(cd "$to" && blood build --release -o t4-publicador >&2)
echo "$to/t4-publicador"
