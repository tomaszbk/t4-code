# T4 en Android

`tools/android.sh` arma `build/T4.apk`. La pantalla, el teclado y el Atrás los pone `ui.android`, el
paquete de Blood, en la versión que fija `package.lock`. Acá no hay ninguna copia de Blood: el script saca del paquete
lo que está en C y Java y lo compila junto con la app, porque un paquete no puede nombrar archivos de otro. Sobre esa
copia aplica [un parche](../docs/parches-blood.md) para el cierre y los gestos. Dónde está
el paquete lo dice `blood pkg info`: desde la v0.0.23, en la caché del usuario.

En `java/` está lo que `ui` no trae: elegir archivos, instalar una versión, leer el QR de `t3 pair` (`Escaner`, con la
cámara, y `LectorQr`, que lo lee) y seguir conectada mientras trabaja un agente (`Espera`). El QR lo decodifica ZXing:
el script lo baja una vez a `build/`, revisa que sea exactamente el que espera y mete en el APK solo esa parte.

## Teclado físico

En la lista o en un chat, **Ctrl+1** a **Ctrl+9** abren los primeros nueve hilos de la barra según
el proyecto, la búsqueda y las secciones desplegadas. Mantené **Ctrl** para ver los números en la
lista. Si el tercer hilo pasa al primer lugar, **Ctrl+3** sigue abriendo ese hilo. Si la fila deja
de estar visible, el número queda sin acción. Al soltar Ctrl o perder el foco de la ventana se
descarta el orden guardado.

Con el cursor en el mensaje, **Ctrl+Enter** envía el borrador. Si hay un turno en curso y están
disponibles **Steer** y **Queue**, usa la alternativa al envío principal.
**Enter** sin Ctrl agrega un renglón, también en el teclado en pantalla. Los atajos quedan
desactivados en diálogos y menús. La terminal recibe sus propias teclas.

Las pruebas de selección y envío están en `src/teclado_movil_tests.blood`. Desde la raíz del proyecto
podés probar la repetición de teclas y la pérdida de foco con Java 17 y el SDK de Android.

```sh
jar="$ANDROID_HOME/platforms/android-35/android.jar"
mkdir -p build/teclado-fisico/pruebas
javac --release 17 -classpath "$jar" -d build/teclado-fisico/pruebas android/java/local/t4/blood/TecladoFisico.java android/pruebas/TecladoFisicoPrueba.java
java -cp build/teclado-fisico/pruebas local.t4.blood.TecladoFisicoPrueba
```

## Avisos por hilo

En **Settings → General → Thread alerts → Manage** se abre la configuración de Android. Si T4 aún no puede
mostrar avisos, ahí se le da permiso. Después se puede silenciar el canal **Thread alerts** y conservar
**Work in progress**, el aviso fijo del servicio.

Las alertas se generan con los cambios que recibe T4 mientras está conectada, también con la pantalla
bloqueada si sigue activo el servicio. Con la app terminada no hay recepción remota. Al tocar un aviso
ya publicado, T4 puede arrancar en frío y abrir el hilo en el equipo correspondiente. El aviso no incluye
el título, la pregunta ni el contenido de la conversación.

Las pruebas de lógica están en `src/avisos_movil_tests.blood`. Para probar por separado el registro de
eventos y destinos desde la raíz, sin una cuenta ni un dispositivo, usá Java 17.

```sh
mkdir -p build/avisos-movil/pruebas
javac --release 17 -d build/avisos-movil/pruebas android/java/local/t4/blood/RegistroAvisos.java android/pruebas/RegistroAvisosPrueba.java
java -cp build/avisos-movil/pruebas local.t4.blood.RegistroAvisosPrueba
```

## Probar los adjuntos

Usá un emulador descartable con una instalación nueva, `adb` en el PATH y `uv`. El servidor solo escucha en localhost.
El script rechaza una instalación con datos previos y deja en el emulador un equipo de prueba que dura hasta Ctrl+C.

```sh
tools/android.sh --dev
adb -s emulator-5554 install build/T4.apk
uv run android/pruebas/servidor_adjuntos.py emulator-5554 --fallar-primera
```

Abrí «Prueba de adjuntos». Desde el + de la respuesta elegí un documento, reintentá la subida que devuelve 413 y
agregá una foto de la galería. Desde el + del mensaje tomá una foto y grabá un video. Mandá la respuesta y el mensaje.
El servidor valida los bytes, el MIME y las referencias a las subidas. Debe imprimir `OK runtime-request.respond`
con el documento y la imagen, y `OK message.dispatch` con la captura y el video. También podés pegar una imagen
desde el teclado en cada campo. Con `--solo-fotos` probás un servidor sin documentos ni video y con `--texto-inicial`
una pregunta de varias líneas.

Para comprobar solo las opciones del menú, pasá a `python3 android/pruebas/adjuntos.py emulator-5554 120 2206`
las coordenadas del + en píxeles. Repetí con el teclado abierto y la pantalla horizontal, ajustando las coordenadas.
Si el servidor se inició con `--solo-fotos`, agregá esa opción también al comando del menú.

Para probar el campo privado, agregá `--campo-privado` al servidor y a la prueba del menú del mensaje.
En el menú de una **respuesta** omití ese parámetro. En **+ → Add Secret** ingresá el ejemplo ficticio
`prueba4242` y el nombre público `DEMO`. El servidor de prueba solo acepta ese ejemplo, devuelve una ruta
simulada y comprueba que al chat llegue la referencia. No ingreses datos reales en este servidor.

## Sin señal

En un emulador ya conectado, dejá que T4 guarde el primer estado. La consola del servidor imprime los dos
comandos `adb reverse` correspondientes a esa sesión. Cerrá la app, quitá la redirección y volvé a abrirla.
En el hilo guardado elegí **+ → Take Photo or Video → Take Photo**. Mandá el mensaje, salí al inicio de Android
y cerrá el proceso. Al reiniciar sin señal el mensaje debe seguir pendiente. Restaurá la redirección.
El servidor debe registrar una sola subida y un solo `message.dispatch`. Si la sesión perdió permisos o cambió
el modelo, revisá el aviso en la cola antes de reintentar.

## Dictado, terminal y configuración

El micrófono del compositor y de las preguntas usa el reconocimiento de voz en el dispositivo si está disponible.
Podés revisar la transcripción y descartarla o agregarla al campo original. El teclado de la terminal interactúa
con la sesión del equipo que aloja el hilo. No abre una consola local del teléfono.

En **Settings**, buscá «actualizaciones automáticas», «Status checks» o «Compact idle threads». El resultado
abre **Providers** y desplaza el control a la vista si el servidor lo ofrece. Atrás vuelve a la misma búsqueda.
La [matriz de paridad](../docs/paridad-t3.md) resume los demás recorridos.
