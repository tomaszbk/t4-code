# Paridad funcional con T3

Revisión del 26 de diciembre de 2026 contra [T3 Code](https://github.com/pingdotgg/t3code/commit/dbef48a3e1fc7131aa392d6d28ee41c893c43bef). Esta lista describe funciones y límites verificables de T4. La disponibilidad depende de lo que anuncia cada servidor y de los permisos de la sesión.

## Qué probar primero

| Flujo | Comportamiento esperado |
| --- | --- |
| Foto desde Android | Abrí un chat, tocá **+ → Take Photo or Video → Take Photo** y confirmá la foto. En un servidor que solo recibe imágenes, **Take Photo** aparece directamente en el menú. |
| Responder una pregunta | El **+** y el micrófono de la respuesta libre tienen destino propio. Si la pregunta desaparece, la selección se descarta. Una foto del mensaje principal nunca pasa a la respuesta por accidente. |
| Dictado en escritorio | El micrófono se convierte en un cuadrado rojo. La onda y el tiempo se muestran al lado. **Esc** descarta y el cuadrado termina el dictado. |
| Dictado en Android | Al parar, lo dicho entra en el cursor. **Send** mientras hablás termina el dictado y manda todo junto. Si el borrador donde empezaste ya no lo puede recibir, el texto queda a la vista para copiarlo. |
| Modelo y razonamiento | En escritorio, cada modelo lleva el ícono de su proveedor. **Effort** y los permisos comparten la columna derecha. Un rayo junto al modelo indica que **Fast** está activo. Los modelos anteriores aparecen al buscarlos. En el celular el razonamiento tiene su botón. |
| Citas en escritorio | Seleccioná texto y elegí **Cite**. Podés escribir o dictar en el comentario. **Save** o Enter agrega la cita en azul al borrador. **Send** o Cmd/Ctrl+Enter guarda y envía. El lápiz abre el editor y el tacho elimina esa cita. |
| Cambio de proveedor | **Context handoff** muestra los proveedores y modelos que registró T3. La fila queda visible al plegar el trabajo del turno. |
| Nueva sesión | Buscá un proyecto por nombre, ruta o equipo. Enter elige el primer resultado y Esc cierra la lista. El filtro de hilos sigue igual. |
| Mensajes en cola | En escritorio esperan al final del chat, con **Send now**, editar y sacar. En el celular se abren desde **N queued**, arriba del mensaje: tocar uno lo edita y mantenerlo apretado muestra mover y sacar. |
| Clonar en otra computadora | En **Clone … to …**, **Copy ignored files** lista lo que git ignora y deja tildados `.env`, `.env.*`, `.envrc` y `.dev.vars` de hasta 1 MiB. **Clone** espera esa lista y, si vino cortada, el buscador pregunta por el resto. Se leen antes de clonar y se escriben al terminar, con el envío retenido hasta entonces. Su contenido nunca se guarda en esta computadora. En Kai se buscan por el nombre, hasta tres carpetas de hondo, y se avisa si quedaron carpetas sin mirar. |
| Acciones en la lista | Al pasar el mouse por un hilo aparecen **Snooze** y **Settle**, o sus acciones inversas según el estado del hilo. Abrir y cerrar una sección respeta la preferencia de movimiento reducido. |
| Detalles del hilo | Junto al botón del panel derecho están los accesos a archivos, chat lateral, terminal y búsqueda según lo que admita el hilo. **New side chat** conserva el borrador del padre. |
| Agentes | La duración de la derecha corre desde el inicio y se detiene al terminar. El punto azul indica actividad, el verde indica éxito y el rojo indica un error. |
| Control de versiones | Tocá la carpeta local para abrirla en Finder o en el gestor de archivos de Linux. El menú de ramas permite filtrar y crear. La lista de cambios empieza plegada. **Revert** abre un diálogo con el archivo o la cantidad total y la rama. **Cancel**, **Esc** y un clic afuera cancelan la operación. En Git, las rutas afectadas quedan en un stash. En Kai se descartan las modificaciones y los archivos nuevos que confirmaste. |
| Inspeccionar una imagen | Abrí la miniatura. Un clic acerca la zona elegida y otro vuelve al encuadre completo. Arrastrá para explorarla. El lápiz permite marcar y adjuntar una copia PNG al borrador. El original queda intacto. |
| Borrador con voz y dibujo | Desde el lápiz en macOS o Linux, anotá, preguntá y revisá el resultado. La [guía de la barra](voz-blood.md) explica qué información recibe cada modelo. |
| Adjuntar desde escritorio | El clip ofrece archivos. **Folder…** aparece si T4 verificó que el proyecto corre en esta computadora. Agrega la referencia de la carpeta. El selector de respuestas libres sigue las capacidades del servidor. |
| Arrastrar archivos | En macOS y Linux, soltá archivos o imágenes en cualquier lugar de la ventana. Van al mensaje o, si hay una pregunta abierta, a la respuesta, con los mismos límites que el clip. Una carpeta de un proyecto local se agrega como referencia. |
| Acciones de un hilo en el celular | Mantené apretado un hilo de la lista: el menú aparece con el dedo todavía apoyado, y levantarlo no abre el hilo. |
| Copiar un archivo desde el chat | En escritorio, **Copy file** permite pegar el archivo en Finder o en el gestor de archivos de Linux. Si es remoto, T4 descarga hasta 64 MiB y conserva el archivo hasta la siguiente copia exitosa. En Linux se necesita [soporte del portapapeles](../linux/README.md). |
| Valor privado | En un hilo abierto con permiso para operar, **Secret…** en escritorio, **Add Secret** en Android o `/secret` abren un campo protegido si T3 admite `pastedSecretFiles`. Elegí un nombre público. La confirmación entrega el valor al equipo del hilo mediante `secrets.storePasted`. El mensaje incluye el nombre y la ruta del archivo que puede leer el agente. Usá ese campo desde el principio, porque el texto del compositor normal se guarda como borrador. |
| Buscar un ajuste | Desde **Settings**, escribí «estado comprobar», «actualizaciones automáticas» o «compact idle threads» y abrí **Providers**. En **Advanced**, los controles corresponden al equipo seleccionado. Una política o una versión anterior de T3 puede limitar las opciones disponibles. |

## Otros recorridos incorporados

| Área | Cobertura |
| --- | --- |
| Conversaciones | Citas y menciones, selección de texto, saltos entre respuestas, últimas respuestas largas de agentes, fórmulas multilínea y búsqueda en conversaciones de equipos conectados. |
| Preguntas | Edición de respuestas libres o precargadas, mínimos de selección, preguntas opcionales, archivos y recuperación de respuestas sin cruzar dos solicitudes con el mismo identificador. |
| Envío | Cola, guía durante una ejecución, interrupción, edición sin pisar el borrador, recuperación de entregas pendientes y atajos. En Android, conservación local de mensajes e inicios de hilo compatibles al perder la señal. |
| Organización | Grupos de hilos, proyectos, recuperación de borradores y conversaciones laterales. Comandos locales como `/side`, `/fork`, `/clear` y `/usage-limits` cuando corresponde. |
| Varios equipos | Acceso y emparejamiento, pedidos para continuar un hilo o vincular otra máquina, enlaces locales del proyecto y permisos por equipo. El cliente distingue el equipo del hilo de aquel donde se abrió T4. |
| Herramientas | Terminal del hilo en Android, sesiones y scripts, ajustes MCP por proyecto, archivos enlazados y vistas interactivas de `html_render`. La implementación usa WebKit en macOS, WebKitGTK en Linux y WebView en Android. |
| Cuentas | Gestión de proveedores y modelos, permisos de lectura del uso, fuentes de cuotas, actualización de saldos y desglose de costos. Algunos flujos de inicio de sesión o instalación terminan en la computadora anfitriona. |
| Automatizaciones | Listado, alta, edición, ejecución manual, estado y controles según las capacidades del equipo. La zona horaria corresponde al servidor de la tarea. |
| Avisos | Notificaciones por hilo, acciones para volver al chat y controles de pausa. En escritorio hay opciones de sonido, avisos y permanencia en la bandeja. |

## Límites conocidos

- **Alcance del port.** La barra de Hex y Freefall se ejecuta en macOS y Linux. En Android hay dictado local, cámara y control remoto del equipo del hilo mediante T3. La terminal de Android ejecuta comandos en ese equipo. T4 no ofrece control de otras apps del teléfono.
- **Servidor y modelos.** El modo local de voz requiere T3 y Parakeet Ultra. Las consultas requieren que el catálogo ofrezca Astra con las opciones solicitadas. La guía visual usa una sesión de Codex local y está limitada a ventanas verificables. En Wayland, la captura autorizada por el portal sirve para anotaciones.
- **Interfaz.** El selector, el pegado y el arrastre admiten carpetas locales verificadas. Al arrastrar no se marca dónde van a caer los archivos: solo cambia el cursor. La representación nativa de fórmulas no implementa todo KaTeX.
- **Diferencias a la vista.** El borde de un mensaje en cola es continuo, y en T3 es punteado. En el celular, deslizar un hilo hacia la izquierda abre el menú con sus acciones; en T3 la fila acompaña al dedo y los botones quedan detrás. El selector no tiene favoritos. Una página de `html_render` se abre aparte con el botón de abajo, porque en la Mac la vista del sistema taparía uno flotante. La fecha de una tarea única se escribe a mano. MCP no ofrece iniciar sesión.
- **Fuera de esta revisión.** Quedan fuera Wrapped, Connect, la integración de PR e issues, el visor de diffs y la compatibilidad con Android 11. Tampoco se portaron los ajustes experimentales de la aplicación independiente de Hex ni sus funciones de reuniones.

## Verificación repetible

Desde la raíz de T4, con Blood 0.0.26 y los paquetes del proyecto disponibles, ejecutá `blood lint src` y `blood test --all-errors`. En Linux seguí las [indicaciones de compilación](../linux/README.md). En Android usá el [servidor de prueba](../android/README.md) en un emulador descartable. Los ensayos con servidores o proveedores simulados verifican el contrato y la interfaz. Para comprobar la respuesta de un proveedor concreto hacen falta una cuenta habilitada, los modelos correspondientes y una consulta real.

La [revisión de origen](../tools/revisar-ports.sh) registra por separado los puntos de comparación de T3, Hex y Freefall. Los cambios y pruebas de los tres se mantienen en este repositorio.
