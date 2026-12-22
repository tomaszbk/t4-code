#!/bin/sh
# Arma la copia de OpenCode con los cambios de T4: la revisión fijada, solo `packages/desktop`, más
# los parches de esta carpeta. Da siempre el mismo commit, que es el que pide Cargo.toml.
#
#   tools/opencode/preparar.sh <checkout de OpenCode> <carpeta de destino, nueva>
set -e
base=9399e28ed575268f8fedd04d790b7c32c0352b54
here=$(cd "$(dirname "$0")" && pwd)
from=$1 to=$2
[ -n "$to" ] && [ ! -e "$to" ] || { echo "uso: preparar.sh <origen> <destino nuevo>" >&2; exit 1; }
export GIT_AUTHOR_NAME=T4 GIT_AUTHOR_EMAIL=t4@localhost GIT_COMMITTER_NAME=T4 GIT_COMMITTER_EMAIL=t4@localhost
export GIT_AUTHOR_DATE='2026-12-22T00:00:00Z' GIT_COMMITTER_DATE='2026-12-22T00:00:00Z'
mkdir -p "$to"
git -C "$from" archive "$base" LICENSE packages/desktop | tar -x -C "$to"
cd "$to"
git init -q -b t4
git config core.autocrlf false
git config commit.gpgsign false
git add -A -f
git commit -q -m "OpenCode $base, packages/desktop"
for p in "$here"/*.patch; do
  [ -e "$p" ] || continue
  git apply --index "$p"
  git commit -q -m "$(basename "$p" .patch)"
done
git rev-parse HEAD
