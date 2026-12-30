#!/bin/sh
# Arma T4 para Android (arm64-v8a) y dice dónde quedó. No lo instala en ningún lado.
#
#   tools/android.sh             build/T4.apk, para probar: firmado con una llave cualquiera y depurable
#   tools/android.sh --dev       lo mismo sin optimizar
#   T4_LLAVE_ANDROID=LLAVE tools/android.sh --release [carpeta]     T4-android.apk, el que se publica
#
# LLAVE.jks y LLAVE.clave son las de siempre: Android no deja actualizar una app firmada con otra.
set -e
cd "$(dirname "$0")/.."
publicar=
if [ "$1" = --release ]; then
  shift
  publicar=$(mkdir -p "${1:-build}" && cd "${1:-build}" && pwd)/T4-android.apk
  set -- --release
  [ -f "$T4_LLAVE_ANDROID.jks" ] && [ -f "$T4_LLAVE_ANDROID.clave" ] || { echo "android: falta la llave, en T4_LLAVE_ANDROID" >&2; exit 1; }
fi
version=$(sed -n 's/^pub const VERSION: str = "\(.*\)"$/\1/p' src/feed.blood)
numero=$(sed -n 's/^pub const NUMERO_ANDROID: u64 = \([0-9]*\)$/\1/p' src/feed.blood)
[ -n "$version" ] && [ -n "$numero" ]
depurable=true
[ -z "$publicar" ] || depurable=false
. "${T4_ANDROID_ENV:-$HOME/.local/opt/android/entorno.sh}"
export ANDROID_NDK_HOME="${ANDROID_NDK_HOME:-$ANDROID_NDK_LATEST_HOME}"
herramientas=$ANDROID_HOME/build-tools/35.0.1
jar=$ANDROID_HOME/platforms/android-35/android.jar
raiz=$PWD/build/android
apk=$PWD/build/apk

# El paquete de Android: el mismo src/ de la Mac, sin su ventana ni sus pruebas.
mkdir -p "$raiz/src" "$raiz/blood-ui/mac"
rsync -a --delete android/c "$raiz/"
cp -p android/package.blood android/package.lock "$raiz/"
fuentes=$(ls src/*.blood | grep -v -e '^src/main.blood$' -e '_tests.blood$')
rsync -a --delete $fuentes android/src/ "$raiz/src/"

# La parte en C y Java de `ui.android` se compila desde acá, y un paquete no puede nombrar archivos de otro: se copia
# de los que fijó package.lock. Dónde los guarda lo dice `blood`: desde la 0.0.23, en su caché y no en `.blood/pkgs`.
(cd "$raiz" && blood pkg fetch >/dev/null)
paquete() {
  donde=$(cd "$raiz" && blood pkg info "$1" | sed -n 's/^ *cached: //p')
  # Vacío no es la carpeta actual: con eso el `rsync --delete` de abajo copiaría cualquier cosa.
  case $donde in
  /*) [ -f "$donde/package.blood" ] && echo "$donde" && return ;;
  esac
  echo "android: blood no dice dónde está $1" >&2
  return 1
}
ui=$(paquete ui)
ui_android=$(paquete ui.android)
rsync -a --delete --chmod=u+w --exclude='*.blood' "$ui_android/" "$raiz/blood-ui/android/"
# Lo que Blood todavía no trae (docs/parches-blood.md). Se cambia la copia, nunca el paquete. Sin -F0 podría entrar corrido
# en una versión nueva: así, si no coincide, se corta acá.
patch -s -p1 -F0 -d "$raiz/blood-ui/android" < parches/ui-android-gestos.patch || { echo "android: parches/ui-android-gestos.patch no es para este Blood" >&2; exit 1; }
patch -s -p1 -F0 -d "$raiz/blood-ui/android" < parches/ui-android-cursiva.patch || { echo "android: parches/ui-android-cursiva.patch no es para este Blood" >&2; exit 1; }
rsync -a --chmod=u+w "$ui"/ui_host_abi.h "$ui"/ui_host_abi_gen.h "$ui"/ui_clips.h "$ui"/ui_icons.h "$ui"/ui_ime.h "$raiz/blood-ui/"
rsync -a --chmod=u+w "$ui/mac/ui_types.h" "$raiz/blood-ui/mac/"

rm -rf "$apk"
mkdir -p "$apk/lib/arm64-v8a" "$raiz/clases"

# Lo que lee los QR: Android no trae nada para eso. Se baja una vez, y tiene que ser exactamente este.
zxing=$PWD/build/zxing-core-3.5.3.jar
if [ ! -f "$zxing" ]; then
  curl -fsSL -o "$zxing.parte" https://repo1.maven.org/maven2/com/google/zxing/core/3.5.3/core-3.5.3.jar
  huella=$(openssl dgst -sha256 -r "$zxing.parte" | cut -d' ' -f1)
  [ "$huella" = 8d8064c1636fdaef7189dd9055c7d59950a8940a12f2293956446ec3c109fd82 ] || { echo "android: ZXing no es el esperado: $huella" >&2; exit 1; }
  mv "$zxing.parte" "$zxing"
fi

# Java y los recursos van aparte, mientras compila Blood.
(
  rm -rf "$raiz/res" && cp -R android/res "$raiz/res" && mkdir "$raiz/res/raw"
  tools/licencias.sh android > "$raiz/res/raw/licenses.txt"
  sed -e "s/android:versionCode=\"1\"/android:versionCode=\"$numero\"/" -e "s/android:versionName=\"0.0.0\"/android:versionName=\"$version\"/" \
    -e "s/android:debuggable=\"false\"/android:debuggable=\"$depurable\"/" android/AndroidManifest.xml > "$raiz/AndroidManifest.xml"
  "$herramientas/aapt2" compile --dir "$raiz/res" -o "$raiz/recursos.zip"
  "$herramientas/aapt2" link -I "$jar" --manifest "$raiz/AndroidManifest.xml" -o build/base.apk --java "$raiz/r" "$raiz/recursos.zip"
  rm -rf "$raiz/clases" "$raiz/zxing" "$raiz/pruebas" && mkdir -p "$raiz/clases" "$raiz/zxing" "$raiz/pruebas"
  javac -nowarn -Xlint:-deprecation --release 17 -classpath "$jar:$zxing" -d "$raiz/clases" \
    $(find android/java "$raiz/r" "$raiz/blood-ui/android/java" -name '*.java')
  # Probar los adaptadores sin permisos, micrófono ni datos de una instalación real.
  javac --release 17 -classpath "$raiz/clases:$zxing:$jar" -d "$raiz/pruebas" android/pruebas/*Prueba.java
  for prueba in android/pruebas/*Prueba.java; do
    java -cp "$raiz/pruebas:$raiz/clases:$zxing" "local.t4.blood.$(basename "$prueba" .java)" >&2
  done
  # De ZXing va solo lo de los QR: entero pesa cuatro veces más.
  (cd "$raiz/zxing" && unzip -q "$zxing")
  "$herramientas/d8" --release --min-api 31 --lib "$jar" --output "$apk" $(find "$raiz/clases" -name '*.class') \
    $(find "$raiz/zxing/com/google/zxing" -maxdepth 1 -name '*.class' ! -name 'MultiFormat*') \
    $(find "$raiz/zxing/com/google/zxing/common" "$raiz/zxing/com/google/zxing/qrcode/decoder" "$raiz/zxing/com/google/zxing/qrcode/detector" -name '*.class') \
    "$raiz/zxing/com/google/zxing/qrcode/QRCodeReader.class"
) &
java=$!
(cd "$raiz" && blood build t4 "$@" --emit cdylib --target android-arm64 -o libapp.so >&2)
"$ANDROID_NDK_HOME"/toolchains/llvm/prebuilt/*/bin/llvm-strip --strip-unneeded -o "$apk/lib/arm64-v8a/libapp.so" "$raiz/libapp.so"
wait $java

# Para bajar, comprimido: menos de la mitad. Al probar no, que tarda.
nivel=0
[ -z "$publicar" ] || nivel=9
(cd "$apk" && zip -q -r -X "-$nivel" ../base.apk .)
"$herramientas/zipalign" -f -P 16 4 build/base.apk build/alineado.apk
if [ -n "$publicar" ]; then
  "$herramientas/apksigner" sign --ks "$T4_LLAVE_ANDROID.jks" --ks-pass "file:$T4_LLAVE_ANDROID.clave" --ks-key-alias t4 \
    --v4-signing-enabled false --out "$publicar" build/alineado.apk
else
  publicar=$PWD/build/T4.apk
  llave=build/depuracion.jks
  [ -e "$llave" ] || keytool -genkeypair -keystore "$llave" -storepass depuracion -alias t4 -keyalg RSA \
    -keysize 2048 -validity 3650 -dname CN=T4Debug 2>/dev/null
  "$herramientas/apksigner" sign --ks "$llave" --ks-pass pass:depuracion --v4-signing-enabled false --out "$publicar" build/alineado.apk
fi
"$herramientas/apksigner" verify "$publicar"
rm -rf build/base.apk build/alineado.apk "$apk"
echo "$publicar"
