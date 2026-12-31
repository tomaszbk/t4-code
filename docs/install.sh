#!/bin/sh
# Installs T4 Code, or replaces it with the latest version. Nothing here needs your password.
#
#   curl -fsSL https://tomaszbk.github.io/t4-code/install.sh | sh
main() {
  set -e
  fail() { echo "$1" >&2; exit 1; }
  [ "$(uname -s)" = Darwin ] && [ "$(sysctl -n hw.optional.arm64 2>/dev/null)" = 1 ] ||
    fail "This version of T4 needs a Mac with Apple silicon."
  version=$(sw_vers -productVersion)
  major=${version%%.*}
  minor=${version#*.}
  [ "$major" -gt 14 ] || { [ "$major" -eq 14 ] && [ "${minor%%.*}" -ge 4 ]; } ||
    fail "T4 needs macOS 14.4 or later."
  to=/Applications
  [ -w "$to" ] || { to=$HOME/Applications; mkdir -p "$to"; }
  app=$to/T4.app
  if pgrep -f "^$app/Contents/MacOS/t4" >/dev/null; then fail "T4 is open. Quit it and try again."; fi
  # Next to where it goes, so putting it there is a single step.
  new=$(mktemp -d "$to/.T4.XXXXXX")
  trap 'rm -rf "$new"' EXIT
  echo "Downloading T4…"
  curl -fL --progress-bar -o "$new/T4.zip" \
    "${T4_FROM:-https://github.com/tomaszbk/t4-code/releases/latest/download}/T4-mac.zip"
  ditto -x -k "$new/T4.zip" "$new"
  xattr -dr com.apple.quarantine "$new/T4.app" 2>/dev/null || true
  codesign --verify --strict "$new/T4.app" 2>/dev/null || fail "The download is damaged. Try again."
  id=$(plutil -extract CFBundleIdentifier raw -o - "$new/T4.app/Contents/Info.plist" 2>/dev/null || true)
  [ "$id" = "local.t4" ] || fail "Unexpected bundle identifier ($id)."
  [ ! -e "$app" ] || mv "$app" "$new/previous.app"
  mv "$new/T4.app" "$app" || { [ ! -e "$new/previous.app" ] || mv "$new/previous.app" "$app"; exit 1; }
  echo "T4 is installed in $to."
  [ -n "$T4_NO_OPEN" ] || open "$app"
}
main
