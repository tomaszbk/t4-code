#!/bin/sh
# La firma propia de T4 en la Mac. macOS recuerda los permisos (micrófono, pantalla) por quién firma:
# con la misma llave, una versión nueva sigue siendo la misma app. No es una firma de Apple: a quien la
# baja por primera vez con el navegador macOS le sigue pidiendo confirmar.
#
#   tools/firma-mac.sh crear LLAVE          una llave nueva, en LLAVE.p12 y LLAVE.clave. Guardarlas:
#                                           con otra, los permisos se piden de nuevo.
#   tools/firma-mac.sh firmar LLAVE T4.app
#
# No toca el Llavero de la persona: usa uno temporal que se borra al terminar.
set -e
umask 077
llave=$2
tmp=$(mktemp -d)
trap 'security delete-keychain "$tmp/t4.keychain" 2>/dev/null || :; rm -rf "$tmp"' EXIT

case $1 in
crear)
  [ ! -e "$llave.p12" ] || { echo "firma: ya hay una en $llave.p12" >&2; exit 1; }
  cat > "$tmp/cert.conf" <<P
[req]
distinguished_name = quien
x509_extensions = para
prompt = no
[quien]
CN = T4 Code
[para]
basicConstraints = critical,CA:false
keyUsage = critical,digitalSignature
extendedKeyUsage = critical,codeSigning
P
  /usr/bin/openssl rand -hex 24 > "$llave.clave"
  /usr/bin/openssl req -x509 -newkey rsa:3072 -sha256 -nodes -days 10950 -config "$tmp/cert.conf" \
    -keyout "$tmp/llave.pem" -out "$tmp/cert.pem" 2>/dev/null
  /usr/bin/openssl pkcs12 -export -name "T4 Code" -inkey "$tmp/llave.pem" -in "$tmp/cert.pem" \
    -passout "file:$llave.clave" -out "$llave.p12"
  ;;
firmar)
  app=$3
  clave=$(cat "$llave.clave")
  security create-keychain -p "$clave" "$tmp/t4.keychain"
  security unlock-keychain -p "$clave" "$tmp/t4.keychain"
  security import "$llave.p12" -k "$tmp/t4.keychain" -P "$clave" -T /usr/bin/codesign >/dev/null
  security set-key-partition-list -S apple-tool:,apple: -s -k "$clave" "$tmp/t4.keychain" >/dev/null 2>&1
  huella=$(security find-certificate -Z "$tmp/t4.keychain" | sed -n 's/^SHA-1 hash: //p')
  [ "${#huella}" -eq 40 ]
  codesign --force --sign "$huella" --keychain "$tmp/t4.keychain" --timestamp=none \
    -r="designated => identifier \"local.t4\" and certificate leaf = H\"$huella\"" "$app"
  ;;
*) echo "uso: firma-mac.sh crear LLAVE | firmar LLAVE T4.app" >&2; exit 2 ;;
esac
