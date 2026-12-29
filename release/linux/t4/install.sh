#!/bin/sh
# Installs T4 for this user, from the unpacked folder. It does not need root, and running it again updates T4.
# Your data stays in ${XDG_DATA_HOME:-~/.local/share}/t4.
set -e
aca=$(cd "$(dirname "$0")" && pwd)
en=$HOME/.local/opt/t4
datos=$HOME/.local/share
case $XDG_DATA_HOME in /*) datos=$XDG_DATA_HOME ;; esac
basta() { echo "T4: $1" >&2; exit 1; }

for style in Regular Medium SemiBold Bold Italic BoldItalic; do
  [ -s "$aca/fonts/Inter-$style.ttf" ] || basta "missing or empty fonts/Inter-$style.ttf. Unpack the complete T4 archive."
done

if ! version=$("$aca/t4" --version); then
  faltan=$(ldd "$aca/t4" 2>&1 | grep 'not found' || :)
  basta "it does not start on this computer.${faltan:+
$faltan}"
fi

if [ "$aca" != "$en" ]; then
  # What is there is replaced as a whole: only if it is another T4.
  if [ -e "$en" ] && { [ ! -f "$en/VERSION" ] || [ ! -f "$en/t4" ]; }; then basta "$en exists and is not T4."; fi
  mkdir -p "$(dirname "$en")"
  rm -rf "$en.new" "$en.old"
  # Stage fonts/ with lib/ and t4 so upgrades also remove obsolete fonts.
  cp -R "$aca" "$en.new"
  [ ! -e "$en" ] || mv "$en" "$en.old"
  mv "$en.new" "$en"
  rm -rf "$en.old"
fi

mkdir -p "$HOME/.local/bin" "$datos/applications" "$datos/icons/hicolor/512x512/apps" "$datos/icons/hicolor/scalable/apps"
if [ -L "$HOME/.local/bin/t4" ] || [ ! -e "$HOME/.local/bin/t4" ]; then ln -sf "$en/t4" "$HOME/.local/bin/t4"; fi
cp "$en/t4.png" "$datos/icons/hicolor/512x512/apps/t4.png"
if [ -f "$en/t4.svg" ]; then cp "$en/t4.svg" "$datos/icons/hicolor/scalable/apps/t4.svg"; fi
cat > "$datos/applications/t4.desktop" <<P
[Desktop Entry]
Type=Application
Name=T4
Comment=Client for T3 Code
Exec="$en/t4"
Icon=$en/t4.png
Terminal=false
Categories=Development;
StartupWMClass=t4
P
command -v update-desktop-database >/dev/null 2>&1 && update-desktop-database -q "$datos/applications" 2>/dev/null || :
command -v gtk-update-icon-cache >/dev/null 2>&1 && gtk-update-icon-cache -f -q "$datos/icons/hicolor" 2>/dev/null || :
command -v kbuildsycoca6 >/dev/null 2>&1 && kbuildsycoca6 --noincremental >/dev/null 2>&1 || :
echo "$version is installed. Open it from your applications, or run ~/.local/bin/t4."
