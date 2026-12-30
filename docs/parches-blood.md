# Parches para Blood

Lo que T4 agrega porque Blood 0.0.28 todavía no lo trae. Las versiones completas, para proponer en Blood, están en
[blood-platform](https://github.com/tomaszbk/blood-platform). Acá va solo lo que T4 usa. Nada de esto cambia los paquetes
instalados ni `~/.cache/blood`.

## Activos

| Issue | Qué resuelve | Cómo | Archivos |
| --- | --- | --- | --- |
| [#8431](https://github.com/anomalyco/blood/issues/8431) | Al recrearse la Actividad, la app nueva abría la base antes de que cerrara la anterior. | `tools/android.sh` aplica el parche a la copia de `BloodView.java` en `build/android`. | `parches/ui-android-gestos.patch`, `tools/android.sh` |
| [#8432](https://github.com/anomalyco/blood/issues/8432) | Avisa del dedo apoyado (`EV_LONG_PRESS`) y del deslizamiento (`EV_SWIPE`). | El mismo parche. | Los de arriba, `android/src/puente.blood` (`EV_LONG_PRESS`, `EV_SWIPE`, `apretado`, `capturado`), `src/movil.blood` (`al_mantener`, `al_deslizar`) |
| Cursiva Markdown | Blood no ofrece caras de sistema en cursiva. Los dos espacios siguientes a Menlo se resuelven con Android `Typeface.create`, pesos 400 y 600, al medir y al pintar. | Se aplica sobre la copia de `host/text_android.c`. | `parches/ui-android-cursiva.patch`, `tools/android.sh`, `src/escritura.blood` |
| [#166](https://github.com/anomalyco/blood/issues/166) | Soltar archivos sobre la ventana. | Código propio de T4, sin tocar `ui`. En macOS le agrega métodos al delegado de la ventana. En Linux escucha los arrastres de Wayland y de X11. | `mac/ventana.m`, `mac/html.m` (`unregisterDraggedTypes`), `linux/ventana.c`, `src/main.blood` (`Mac.soltado`) |
| [#5747](https://github.com/anomalyco/blood/issues/5747) | `open_rw` falla con `Busy` si otra conexión está cerrando. | Reintenta hasta medio segundo. | `src/almacen.blood` (`Almacen.abrir`) |
| [#3268](https://github.com/anomalyco/blood/issues/3268) | Blood no aloja una vista web adentro de su pantalla. | Se pone encima una vista del sistema, que tapa lo que dibuja la app. | `mac/html.m`, `HtmlVivo.java` de Android, `src/html.blood` |
| [#420](https://github.com/anomalyco/blood/issues/420) | En Linux no se puede mostrar una textura ajena. | Se copian los píxeles de WebKitGTK a una imagen. | `linux/html.c`, `linux/html-visor.c`, `src/html.blood` (`poner_html`), `src/main.blood` (`actualizar_html`) |

## Revisión con Blood 0.0.28

- Los dos parches de Android siguen aplicando sin tolerancia. El nuevo `blood_ui_field_offsets` viene en
  `host/native_activity.c`, que ya se compila junto con los encabezados de la misma versión de `ui`.
- En Linux no cambió el cálculo de la escala fraccionaria ni la numeración de las fuentes propias.
  `FACE_USER` sigue en 16, las cursivas en 17 y 18, y las cuatro caras de Inter en 20 a 23.
- `bsqlite.Database.open_rw` sigue sin esperar cuando la base está ocupada. Se conserva el reintento de T4.
- Android usa `271` para `EV_EDITOR_TAP` y `272` para `EV_DISPLAY_RATE`. Los gestos de T4 ahora viajan por
  `EV_EXTERNAL` con códigos propios 80 y 81. El parche usa `awaitUntil` de Blood para esperar el cierre anterior.
- `Surface.next_wake_delay_ns` informa cuándo vence un temporizador de la escena. El paso de 100 ms de
  `Actividad` también reintenta abrir la base, sondea proveedores y avanza las animaciones de T4.
  Sigue siendo necesario aunque la escena no tenga temporizadores.
- `View.on_right_click` envía un mensaje fijo. Los menús de hilos y linaje necesitan las coordenadas del clic
  y también se abren con Ctrl + clic en macOS. Por eso siguen usando `on_input`.

## Por qué no se parchea `ui`

Blood 0.0.28 no tiene un campo para parches en `package.blood`. Reemplazar `ui` con `.Path` exige un `workspace.blood` con
copias de `ui` y de los paquetes de los que depende, unos 10 MB, y `blood test` dejaría de andar sin un paso previo. Para recibir
archivos alcanza con el C y el Objective-C que T4 ya compila. Por eso no se usa `03-ui-desktop-file-drop.patch`.

En Android los `.java` se copian a `build/` de todos modos. El parche adapta la parte de `BloodView.java` de
`02-ui-android-lifecycle-gestures.patch`. Se aplica sin tolerancia: si no coincide con el Blood instalado, el script se
corta.

## Sacarlos

Al subir `toolchain`, mirá si cada issue salió en esa versión.

- **#8431 y #8432.** Borrá `parches/ui-android-gestos.patch` y las líneas de `patch` en `tools/android.sh`. En
  `android/src/puente.blood` pasá los gestos de `de_java` a `atender` y usá los eventos de `ui.android` en lugar de los
  dos códigos propios. Si cambian los datos del deslizamiento, ajustá `al_deslizar`. Si sale uno solo, rehacé el parche
  con lo que falta.
- **Cursiva Markdown.** Cuando Blood ofrezca las dos variantes, usalas en `src/escritura.blood`, quitá el registro de
  fuentes en `src/main.blood` y `src/fotos_tests.blood`, y sacá `parches/ui-android-cursiva.patch` y su aplicación en `tools/android.sh`.
- **#166.** Borrá la sección «Soltar archivos sobre la ventana» de `mac/ventana.m` y de `linux/ventana.c`, la llamada a
  `recibir_archivos`, los casos `wl_data_offer` y `wl_data_device` de `wl_proxy_add_listener`, `mac/ventana_pruebas.m` y
  `linux/pruebas-soltar.c`. En `src/main.blood` cambiá `Mac.soltado` por lo que ofrezca Blood y mandá las rutas al mismo
  mensaje, `.Soltar`. Dejá `unregisterDraggedTypes`, para que la vista web no se quede con los archivos.
- **#5747.** En `src/almacen.blood`, borrá `INTENTOS`, `ENTRE_INTENTOS_MS` y el ciclo de `Almacen.abrir`, que pasa a hacer lo de
  `abrir_ya`. Antes comprobá que `open_rw` espere por su cuenta.
- **#3268.** Pasá las vistas de `mac/html.m` y `HtmlVivo.java` al lugar que dé Blood, y borrá de `src/html.blood` el cálculo
  de lo que queda tapado.
- **#420.** Cambiá la copia de `poner_html` y `actualizar_html` por la textura compartida, y borrá `en_texturas`.

Después corré `blood lint src`, `blood test --all-errors`, `tools/android.sh`, y las pruebas nativas mientras existan. El comando
está en el primer renglón de `mac/ventana_pruebas.m` y de `linux/pruebas-soltar.c`.
