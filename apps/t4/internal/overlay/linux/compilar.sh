#!/bin/sh
# Builds the floating annotation bar for Linux. It is a separate GTK 3 process, so T4
# itself never needs these libraries. gtk-layer-shell is loaded at run time if present.
set -eu
src=$(cd "$(dirname "$0")" && pwd)
libs="gtk+-3.0 gio-unix-2.0 json-c gstreamer-app-1.0 gstreamer-video-1.0 x11 x11-xcb xcb xcomposite atspi-2"
pkg-config --exists --print-errors $libs
destino=${1:-lib/t4-voz}
mkdir -p "$(dirname "$destino")"
exec "${CC:-cc}" -std=gnu17 -Wall -Wextra -O2 -fstack-protector-strong \
    "$src"/*.c $(pkg-config --cflags --libs $libs) -lm -ldl -o "$destino"
