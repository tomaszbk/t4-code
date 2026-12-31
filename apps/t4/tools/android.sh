#!/bin/sh
# Builds the signed arm64 APK at bin/T4-android.apk, without a global Java or Gradle.
#
#   tools/android.sh
#
# T4_ANDROID_ENV names the script that sets JAVA_HOME, ANDROID_HOME and the NDK.
# ANDROID_KEYSTORE_FILE and its passwords sign with a real key instead of the debug one.
# Android only updates an app that is signed with the same key.
set -e
cd "$(dirname "$0")/.."
. "${T4_ANDROID_ENV:-$HOME/.local/opt/android/entorno.sh}"
export ANDROID_NDK_HOME="${ANDROID_NDK_HOME:-$ANDROID_NDK_LATEST_HOME}"
export GRADLE_USER_HOME="${GRADLE_USER_HOME:-$HOME/.local/opt/android/gradle}"
wails3 task android:package ARCH=arm64
"$ANDROID_HOME/build-tools/35.0.1/apksigner" verify --verbose bin/T4-android.apk
ls -lh bin/T4-android.apk
