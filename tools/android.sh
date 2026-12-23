#!/bin/sh
# Arma T4.apk, firmado con una llave propia. No lo instala en ningún lado.
#
#   tools/android.sh [carpeta de destino]     por defecto, .local
#   T4_PRUEBA=1 tools/android.sh              deja mirar sus archivos con `adb shell run-as local.t4`
#
# Necesita el SDK, el NDK, un JDK y kotlinc: $T4_ANDROID/entorno.sh los pone a la vista. Android no
# deja actualizar una app firmada con otra llave: si se pierde, hay que desinstalar la anterior.
set -e
root=$(cd "$(dirname "$0")/.." && pwd)
main=$(dirname "$(git -C "$root" rev-parse --path-format=absolute --git-common-dir)")
to=${1:-$root/.local}
mkdir -p "$to"
to=$(cd "$to" && pwd)
kit=${T4_ANDROID:-$HOME/.local/opt/android}
. "$kit/entorno.sh"
. "$kit/cargo-ndk.sh"
export ANDROID_NDK_HOME=$ANDROID_NDK_LATEST_HOME
export CARGO_TARGET_DIR=$("$root/tools/carpeta-de-compilacion.sh")
number=$(git -C "$root" rev-list --count HEAD)
export T4_VERSION=0.1.$number
. "$root/tools/sin-rutas.sh"

key=${T4_LLAVE_ANDROID:-$main/.local/llave-de-android}
umask 077
if [ ! -e "$key.jks" ]; then
  head -c 24 /dev/urandom | base64 | tr -d '/+=\n' > "$key.clave"
  keytool -genkeypair -keystore "$key.jks" -storepass:file "$key.clave" -alias t4 \
    -keyalg RSA -keysize 3072 -validity 18000 -dname CN=T4 2>/dev/null
fi
export RUNE_ANDROID_KEYSTORE=$key.jks RUNE_ANDROID_KEY_ALIAS=t4
export RUNE_ANDROID_STORE_PASS=$(cat "$key.clave")

# Para bajar, comprimido: menos de la mitad. Al probar no, que tarda.
comprimido=1
[ -z "$T4_PRUEBA" ] || comprimido=

new=$(mktemp -d "$to/.apk.XXXXXX")
trap 'rm -rf "$new"' EXIT
sed -e "s/android:versionCode=\"1\"/android:versionCode=\"$number\"/" \
  -e "s/android:versionName=\"0.1.0\"/android:versionName=\"$T4_VERSION\"/" \
  ${T4_PRUEBA:+-e 's/android:hasCode="true"/android:hasCode="true" android:debuggable="true"/'} \
  "$root/apps/t4-android/AndroidManifest.xml" > "$new/AndroidManifest.xml"
cp -R "$root/apps/t4-android/res" "$new/res"
mkdir "$new/res/raw"
"$root/tools/licencias.py" > "$new/res/raw/licenses.txt"
cd "$root"
nice "$kit/rune-cli/release/rune" android build --release --abi arm64-v8a -p t4-android \
  --android-manifest "$new/AndroidManifest.xml" --res "$new/res" --source apps/t4-android/kotlin \
  --lib-name t4_android ${comprimido:+--compress-native-libs} \
  --strip symbols --target-dir "$CARGO_TARGET_DIR" -o "$new/out" > "$new/salida" 2>&1 || {
    cat "$new/salida" >&2
    exit 1
  }
mv "$new"/out/*.apk "$to/T4.apk"
chmod 644 "$to/T4.apk"
echo "$to/T4.apk"
