# T4 en Linux

`tools/linux.sh` arma `T4-linux-x86_64.tar.gz` (o `arm64`), igual para cualquier distribución. Adentro va una carpeta
`t4` con el programa, su `lib/libwgpu_native.so`, la barra `lib/t4-voz`, los íconos, los avisos y `install.sh`, que la pone en
`~/.local/opt/t4` y la suma al lanzador. También anda sin instalar.

## Para compilar

Blood 0.0.26, Clang 19 o más nuevo, lld, los paquetes de desarrollo de Wayland, XCB (con RandR), xkbcommon, FreeType, HarfBuzz y Fontconfig, y
[wgpu-native v29](https://github.com/gfx-rs/wgpu-native/releases). Copiá la carpeta `include/webgpu` del archivo
a `/usr/local/include/webgpu` y `lib/libwgpu_native.so` a `/usr/local/lib`. `tools/linux.sh` busca los encabezados
en `/usr/local/include/webgpu` o `/usr/include/webgpu`. Para usar la biblioteca sin instalarla, poné `T4_WGPU` en la
carpeta que contiene `lib/libwgpu_native.so` de la misma versión. Con `patchelf` el programa busca solo en su carpeta.

En Ubuntu 24.04 y Mint 22 la `clang` de siempre es la 18: instalá `clang-19` y `lld-19`, y corré
`BLOOD_CC=clang-19 tools/linux.sh`. Los paquetes de Blood y lo ya compilado quedan en `~/.cache/blood`, o donde diga
`BLOOD_CACHE_DIR`, y ya no en `.blood/`: esa carpeta, si quedó de antes, se puede borrar.

Para la barra y los adaptadores de escritorio, sumá `pkg-config libgtk-3-dev libjson-c-dev libgstreamer1.0-dev
libgstreamer-plugins-base1.0-dev libx11-dev libx11-xcb-dev libxcomposite-dev libxcb-xinput-dev libxcb-shape0-dev libatspi2.0-dev`.
`tools/linux.sh` arma también el auxiliar de voz. Si usás un binario de desarrollo, corré
`linux/voz-compilar.sh /ruta/al/directorio/del/binario/lib/t4-voz`. Blood y sus tests no necesitan enlazar con GTK,
GStreamer ni las bibliotecas de accesibilidad.

**La glibc.** Un programa compilado en una distribución nueva puede no arrancar en una más vieja. El script mira qué
versión pide y se niega si pasa de la 2.39, la de Ubuntu 24.04 y Mint 22. Si pasa, hay que compilarlo en una de esas.

## Para usarlo

Hace falta un driver de Vulkan y lo que trae cualquier escritorio: Wayland o X11, Fontconfig, FreeType y HarfBuzz.

- Los datos van a `$XDG_DATA_HOME/t4` (`~/.local/share/t4`).
- Las credenciales, al llavero del escritorio con `secret-tool`. Si no hay llavero, a `credenciales/`, adentro de los
  datos, que solo puede leer la persona.
- **Copy file** usa `wl-copy` de `wl-clipboard` en Wayland y `xclip` en X11. El gestor de archivos tiene que aceptar
  `text/uri-list`. Si el archivo es remoto, T4 conserva la descarga hasta la próxima copia exitosa en la aplicación.
- El tema sale del portal del escritorio con `gdbus`; sin portal, T4 arranca en oscuro.
- Se actualiza sola si la carpeta tiene solo lo de T4. La versión anterior queda para volver, en Settings.

## Avisos y bandeja

En **Settings → General** podés activar avisos y sonido por separado. **Only when needed** omite los
turnos completados. Los avisos dicen el motivo y el título del hilo, como en T3. Al tocarlos,
T4 abre el hilo en el equipo correspondiente. Hace falta un servicio de notificaciones que admita acciones.
El sonido sin aviso usa `libcanberra.so.0` si está disponible.

Con **Keep running in tray on close**, T4 sigue conectada si el panel admite StatusNotifierItem.
Usá **Open T4** para volver y **Quit T4** para salir. Sin panel se conserva el cierre habitual.
Si desaparece el panel, T4 vuelve a mostrar la ventana. Al salir se corta la conexión y dejan de llegar avisos.

El paquete incluye `lib/t4-avisos.so`. Para desarrollo se compila con la línea de GIO de `tools/linux.sh`
y se coloca `t4.png` junto al ejecutable. Se puede probar el menú y el intercambio de mensajes sin bus de sesión
con `cc linux/pruebas-avisos.c $(pkg-config --cflags --libs gio-2.0 gdk-pixbuf-2.0) -ldl -o build/pruebas-avisos`
y `G_DEBUG=fatal-warnings build/pruebas-avisos`.

## Voz, capturas y control

La barra usa GTK 3, json-c, AT-SPI y GStreamer. Para grabar, hacen falta los paquetes `gstreamer1.0-plugins-base`,
`gstreamer1.0-plugins-good` y `gstreamer1.0-pulseaudio`, con PulseAudio o la compatibilidad de PipeWire.
Si no se puede abrir el micrófono, se puede escribir en la misma barra. El modo de solo texto nunca abre el micrófono.

**Record screen** usa `ffmpeg` con libx264 (MP4) o libvpx (WebM). Elegí la fuente y volvé a tocar el botón para
guardar el clip sin cerrar las notas. El video es silencioso y la voz se transcribe por separado. Al llegar a unos
45 MB, pausar o dejar de compartir, se guarda el clip. **Done** agrega los clips y las capturas al borrador.

**Share screen** comparte la fuente elegida. En Wayland se necesitan `gstreamer1.0-pipewire`, PipeWire y un portal
`xdg-desktop-portal` que permita elegir ventanas e identificar su tipo. Se puede elegir una sola ventana o pantalla.
El compositor decide dónde queda la barra y si se mantiene adelante. En X11 se usa XComposite y la lista de ventanas
del gestor de escritorio. **Draw** abre una imagen fija para marcar con lápiz, flecha o recuadro. Se adjunta 1,5 segundos
después del último trazo. **Pause** detiene el micrófono y deja de compartir. Para volver a compartir elegí la ventana otra vez.

En X11, la guía y el control necesitan poder identificar la ventana y revisar sus campos con AT-SPI. Freefall carga
`libxcb-xinput.so.0`, `libxcb-shape.so.0` y `libatspi.so.0` en ejecución. Si faltan garantías de privacidad, la barra
avisa y no entrega fotos a Freefall. En Wayland el portal no permite comprobar la identidad y los campos de la ventana.
Antes de compartir, quitá de vista la información sensible.

Para probar sin usar el escritorio real, instalá `xvfb xauth dbus ffmpeg` y corré `BLOOD_CC=clang-19 linux/pruebas-voz/probar.sh`.
La prueba crea su propio escritorio virtual, bus de sesión y datos temporales. El audio y el video son sintéticos.

## Adjuntar archivos

El clip del compositor y de las preguntas ofrece **Files…** y, en proyectos del equipo local verificado,
**Folder…**. Podés elegir varios archivos o mencionar una carpeta sin subir su contenido. Si la única opción
disponible es adjuntar archivos, el clip abre el selector de GTK directamente.
Si cambiás de hilo o la pregunta deja de estar activa, T4 descarta la selección de ese destino.
La ventana usa el mismo auxiliar de escritorio que la barra, sin iniciar una sesión de voz.

También podés arrastrar archivos y carpetas hasta la ventana, en Wayland y en X11. No hace falta instalar nada.
`linux/pruebas-soltar.c` prueba los dos protocolos sin escritorio. El comando está en su primer renglón.

## HTML interactivo

Con `libwebkit2gtk-4.1-dev` (WebKitGTK 2.40 o posterior) y `libjson-c-dev`, el script incluye `lib/t4-html`.
En ejecución se necesita `libwebkit2gtk-4.1-0`. El auxiliar corre en un proceso separado y comparte los
píxeles con T4. Si falta el motor, el mensaje ofrece abrir el documento en el navegador.

Para probar clics, desplazamiento, tamaño, cierre y recuperación con una página local, usá un directorio temporal
y un servidor X de prueba. Hacen falta `xvfb`, `xauth` y `dbus-run-session`.

```sh
dir=$(mktemp -d)
mkdir -p "$dir/lib"
clang-19 -std=gnu17 -O2 -Wall -Wextra -Werror -fstack-protector-strong linux/html-visor.c \
    $(pkg-config --cflags --libs webkit2gtk-4.1 json-c) -lm -o "$dir/lib/t4-html"
clang-19 -std=c23 -Wall -Wextra -Werror -O1 linux/pruebas-html.c -o "$dir/pruebas-html"
xvfb-run -a -s "-screen 0 1300x800x24 -nolisten tcp" dbus-run-session -- "$dir/pruebas-html"
```

Más detalles en las guías de [voz y dibujo](../docs/voz-blood.md) y [paridad con T3](../docs/paridad-t3.md).
