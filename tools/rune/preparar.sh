#!/bin/sh
# Arma la copia de Rune con los cambios de T4: la revisión fijada, solo `rune-gpu`, más los parches de
# esta carpeta. Lo demás de Rune sale de su repositorio. Da siempre el mismo commit, que es el que pide
# Cargo.toml.
#
#   tools/rune/preparar.sh <checkout de Rune> <carpeta de destino, nueva>
set -e
base=ee8292efbc2fae95cba793cdda7db67c8221f25f
here=$(cd "$(dirname "$0")" && pwd)
from=$1 to=$2
[ -n "$to" ] && [ ! -e "$to" ] || { echo "uso: preparar.sh <origen> <destino nuevo>" >&2; exit 1; }
export GIT_AUTHOR_NAME=T4 GIT_AUTHOR_EMAIL=t4@localhost GIT_COMMITTER_NAME=T4 GIT_COMMITTER_EMAIL=t4@localhost
export GIT_AUTHOR_DATE='2026-12-22T00:00:00Z' GIT_COMMITTER_DATE='2026-12-22T00:00:00Z'
mkdir -p "$to"
git -C "$from" archive "$base" LICENSE Cargo.toml crates/rune-gpu | tar -x -C "$to"
cd "$to"
# Los demás crates, del repositorio de Rune y no de esta carpeta: si no, habría dos de cada uno.
{
  printf '[workspace]\nresolver = "3"\nmembers = ["crates/rune-gpu"]\n\n'
  sed -n -e "s|path = \"crates/[a-z0-9-]*\"|git = \"https://github.com/anomalyco/rune\", rev = \"$base\"|" \
    -e '/^\[workspace.package\]/,$p' Cargo.toml
} > Cargo.toml.new
mv Cargo.toml.new Cargo.toml
git init -q -b t4
git config core.autocrlf false
git config commit.gpgsign false
git add -A -f
git commit -q -m "Rune $base, crates/rune-gpu"
for p in "$here"/*.patch; do
  [ -e "$p" ] || continue
  git apply --index "$p"
  git commit -q -m "$(basename "$p" .patch)"
done
git rev-parse HEAD
