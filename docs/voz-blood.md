# Hex y Freefall en T4

El lápiz junto al clip abre una sesión para **hablar, anotar, consultar y dibujar**. Se usa desde la misma instalación de T4 en macOS y Linux. El micrófono a la izquierda de **Send** sirve para dictado literal. En Android, el micrófono usa el reconocimiento del teléfono, lo dicho entra en el cursor y el botón **+** permite agregar una foto al mensaje o a una pregunta.

## Probar una sesión

1. Abrí el hilo en el que querés dejar la propuesta. Pulsá el lápiz, **⌘⇧A** en Mac o **Ctrl+Shift+A** en Linux. Elegí **Start** para usar el micrófono o **Mic off** para escribir. Podés trabajar sin compartir pantalla.
2. Para dibujar, abrí las herramientas desde la flecha diagonal de la barra de notas. Elegí **Share window** y seleccioná la ventana que querés mostrar. Con **Draw** se congela una imagen para marcar con lápiz, flecha o recuadro. La captura se confirma 1,5 segundos después del último trazo.
3. Decí «Anotá que acá quiero un botón más grande». La nota y la marca se quedan en la sesión. Podés decir «deshacé la última nota».
4. Preguntá «¿Cómo lo resuelve T3?» y después «¿Y en el celular?». La barra muestra la apertura del lateral, la espera, la consulta a Astra y la respuesta a medida que llega. Podés seguir anotando. «Usá esa solución» agrega la última respuesta a las notas.
5. Decí «Listo», tocá el tilde en T4 o pulsá **Done** en la barra flotante. Revisá las frases y las imágenes. **Add to draft** las agrega al borrador del hilo de origen, incluso si cambiaste de hilo. Las imágenes se pueden empezar a subir al equipo de destino al agregar el borrador. El envío del mensaje se hace por separado.

Para incluir una pregunta en una nota, empezá la frase con «anotá». T4 distingue las intenciones con reglas locales en español e inglés.

## Dictar al borrador

Tocá el micrófono o usá **⌘⇧D** en Mac o **Ctrl+Shift+D** en Linux. La onda y el tiempo aparecen en la misma fila. El cuadro para escribir conserva el tamaño y la posición. Mientras grabás, incluso las preguntas y las órdenes se transcriben literalmente.

Tocá el cuadrado rojo o repetí el atajo para sumar la transcripción al borrador de origen. **Esc** descarta la grabación sin borrar lo que escribiste. El mensaje queda para que lo envíes cuando quieras.

Si el dictado falla, T4 muestra el motivo. **Retry** vuelve a intentar la transcripción de la toma guardada. Si macOS bloqueó el micrófono, **Open Settings** abre el panel de permisos.

Si salís de T4 mientras grabás, aparece una barra compacta para controlar la sesión. Al volver al editor, los controles regresan a su lugar.

## Qué se comparte y cuándo

| Acción | Cómo la procesa T4 |
| --- | --- |
| Transcribir | El T3 de la computadora recibe audio por una conexión local verificada. Usa [Parakeet Ultra Q8_0](https://huggingface.co/handy-computer/parakeet-ultra-gguf). **Use Parakeet** selecciona ese modelo en T3 y autoriza la descarga de unos 740 MB si falta. |
| Guardar una marca | Si compartís una ventana, Hex ubica «acá» o «esto» con fragmentos del mismo audio en Parakeet local. Si está ocupado, estima el instante según la posición de la palabra. Como en Rune, prefiere el dibujo a mano más cercano a 2,5 s o menos y luego una captura automática a 3 s o menos. La imagen aparece junto a la palabra en el borrador. |
| Consultar | La primera pregunta abre un **side chat** de T3 con `thread.fork`, `sideChat: true` y `latest_stable`. El lateral se reutiliza durante la sesión. T4 selecciona **GPT‑6.3 Astra, Medium, Fast**, con permisos supervisados. |
| Dar contexto a la pregunta | T4 incluye hasta seis notas anteriores, recortadas a 2600 unidades UTF-16. El botón de imagen en la barra permite elegir el último dibujo de la ventana compartida para una sola pregunta. Volver a pulsarlo, pausar, cambiar de ventana o dibujar de nuevo borra esa elección. Las capturas automáticas se reservan para el borrador. |
| Pedir ayuda visual | Freefall envía la instrucción y una captura de la ventana compartida a **GPT‑6.1 Terra, Low, Fast**, en una sesión efímera del CLI de Codex local con cuenta de ChatGPT. Requiere acceso al modelo, imágenes y Fast. |
| Enviar el borrador | Se usan el modelo y los permisos elegidos en el hilo principal. El lateral y la consulta visual tienen sus propias opciones. |

Una sesión de notas sin preguntas ni guía visual no abre un lateral ni llama a Terra. El contexto heredado del hilo, los turnos siguientes, las imágenes y las respuestas pueden consumir tokens del proveedor. Para limitarlo, la barra no manda video continuo. Con **Mic off** podés usar las notas sin descargar un modelo de voz.

Las notas pendientes de revisión están en memoria. Cerrá la revisión con **Add to draft** para que entren en el sistema normal de borradores. **Discard** descarta la sesión local. No retira preguntas o imágenes que ya enviaste explícitamente a un proveedor. Si falla una consulta podés reintentarla o conservar la pregunta como nota. T4 no la redirige al chat principal.

El lateral usa el modo `approval-required` de Codex y una instrucción de lectura. Es un hilo real del servidor y puede pedir intervención. La opción `sideChat` por sí sola no impone permisos. Si el equipo no ofrece el modelo, los permisos o el modo Fast, la barra informa el problema.

## Pedir ayuda en la ventana elegida

- «Mostrame dónde está el zoom» pide orientación. T4 señala un punto. Antes de compartir, sacá de la ventana cualquier dato que no quieras mostrar.
- Para pedir una pulsación, activá **Control** y decí «Hacé clic en Zoom in». T4 contrasta la propuesta con el control que encuentra el sistema de accesibilidad y pide una confirmación física en la barra. Cada habilitación vale para una solicitud.
- **Pause** detiene la entrada y corta la compartición. **Stop** o dos pulsaciones de **Escape** interrumpen el control. Si cambia la ventana, interviene la persona o no se puede verificar el control, la acción se cancela.
- El alcance actual comprende 18 botones de navegación, reproducción, zoom y vista definidos en [Freefall](../src/freefall.blood). La barra no escribe texto en otras aplicaciones, no ejecuta comandos de shell y no encadena acciones autónomas.

macOS necesita los permisos de micrófono, grabación de pantalla y accesibilidad correspondientes a cada función. En Linux, X11 usa XComposite y AT-SPI. En Wayland se puede capturar una ventana mediante el portal si este confirma su tipo. La guía y el control quedan deshabilitados donde no se puede verificar la ventana y sus campos. Ver [dependencias de Linux](../linux/README.md).

## Implementación y mantenimiento

El código compartido vive acá. [Hex](../src/hex.blood) clasifica frases y organiza marcas. [Voz](../src/voz.blood), [el lateral](../src/voz_lateral.blood) y [el borrador](../src/voz_borrador.blood) coordinan la sesión. [Parakeet](../src/parakeet.blood) conecta con T3 y [Terra](../src/terra.blood) con Codex. Los adaptadores de [macOS](../mac) y [Linux](../linux) implementan permisos, micrófono, ventanas, dibujo y accesibilidad. Los avisos MIT de [Hex](../licencias/hex.txt) y [Freefall](../licencias/freefall.txt) viajan en los paquetes de escritorio.

Para la revisión semanal manual, corré [tools/revisar-ports.sh](../tools/revisar-ports.sh). Con `--sin-red` muestra los puntos de partida sin consultar GitHub. Si hay novedades, el script imprime enlaces a las diferencias de T3, Hex y Freefall. Revisá las partes portadas, adaptá los cambios pertinentes con sus pruebas y recién entonces actualizá las revisiones. El script no reemplaza archivos ni programa tareas.

Las pruebas de [Hex](../src/hex_tests.blood), [voz](../src/voz_tests.blood), [consultas](../src/voz_lateral_tests.blood), [Freefall](../src/freefall_tests.blood), [Parakeet](../src/parakeet_tests.blood) y [Terra](../src/terra_tests.blood) usan datos de ejemplo. Para comprobar los adaptadores existen pruebas nativas en el mismo repositorio.
