// Barra de voz de T4. Sin servidor y sin archivos de intercambio de órdenes:
// el único interlocutor es el extremo del socket que conserva Blood.
#define _GNU_SOURCE
#include "voz.h"
#include <glib-unix.h>
#include <gdk/gdkx.h>
#include <errno.h>
#include <fcntl.h>
#include <string.h>
#include <sys/prctl.h>
#include <sys/socket.h>
#include <sys/stat.h>
#include <unistd.h>

enum { CANAL = 3, MAX_ORDEN = 131072 };
Sesion voz;
static char *sesion, *carpeta, *solicitud;
static int directorio = -1;
static unsigned archivo;
static GtkWidget *grabar;
static GtkWidget *micro, *medidor, *agente, *notas, *mensaje, *respuesta, *scroll;
static GtkWidget *entrada, *escribir, *pausa, *listo, *pantalla, *camara, *lapiz, *control;
static GtkWidget *confirmacion, *pregunta, *fuente, *advertencia, *acciones;
static guint ocultar;
static gboolean siguiendo;
static gboolean terminado, micro_disponible, sin_micro;
static gboolean integrada;
static int64_t ultimo_nivel;

int64_t ahora(void) { return MAX(0, g_get_monotonic_time() / 1000 - voz.inicio); }

json_object *evento(const char *tipo) {
    json_object *j = json_object_new_object();
    json_object_object_add(j, "tipo", json_object_new_string(tipo));
    json_object_object_add(j, "sesion", json_object_new_string(sesion));
    json_object_object_add(j, "ms", json_object_new_int64(ahora()));
    return j;
}

void emitir(json_object *j) {
    const char *s = json_object_to_json_string_ext(j, JSON_C_TO_STRING_PLAIN);
    size_t n = strlen(s);
    // El búfer del socket acota los eventos. Si Blood dejó de leer, dejar
    // de grabar en vez de seguir creando archivos que nadie puede revisar.
    if (n > 65536 || send(CANAL, s, n, MSG_NOSIGNAL) != (ssize_t)n) _exit(1);
    json_object_put(j);
}

void si_no(const char *tipo, gboolean si) {
    json_object *j = evento(tipo);
    json_object_object_add(j, "si", json_object_new_boolean(si));
    emitir(j);
}

static void con_texto(const char *tipo, const char *texto) {
    json_object *j = evento(tipo);
    json_object_object_add(j, "texto", json_object_new_string(texto));
    emitir(j);
}

static gboolean ocultar_aviso(void *datos) {
    (void)datos;
    gtk_widget_hide(mensaje);
    ocultar = 0;
    return G_SOURCE_REMOVE;
}

void error(const char *texto) {
    con_texto("error", texto);
    gtk_label_set_text(GTK_LABEL(mensaje), texto);
    gtk_widget_show(mensaje);
    if (ocultar) g_source_remove(ocultar);
    ocultar = g_timeout_add_seconds(8, ocultar_aviso, NULL);
}

static void fatal(const char *texto) {
    con_texto("fatal", texto);
    // Blood cerrará el canal al recibir el evento. No generar otro fatal por EOF.
    terminado = TRUE;
}

// Archivos nuevos directamente en la carpeta privada. Una colisión nunca
// pisa un adjunto anterior. La ruta se emite recién después del cierre.
char *guardar(const char *extension, const void *bytes, size_t n) {
    char nombre[64];
    int fd;
    do {
        snprintf(nombre, sizeof nombre, "voz-%08u.%s", ++archivo, extension);
        fd = openat(directorio, nombre, O_WRONLY | O_CLOEXEC | O_NOFOLLOW | O_CREAT | O_EXCL, 0600);
    } while (fd < 0 && errno == EEXIST);
    if (fd >= 0) {
        while (n) {
            ssize_t k = write(fd, bytes, n);
            if (k < 0 && errno == EINTR) continue;
            if (k <= 0) break;
            n -= k;
            bytes = (const uint8_t *)bytes + k;
        }
        if (close(fd) == 0 && !n) return g_build_filename(carpeta, nombre, NULL);
        unlinkat(directorio, nombre, 0);
    }
    error("Could not save the recording. Check available disk space.");
    return NULL;
}

static const char *texto(json_object *j, const char *clave) {
    json_object *v = json_object_object_get(j, clave);
    return json_object_is_type(v, json_type_string) ? json_object_get_string(v) : "";
}

static GtkWidget *fila(GtkWidget *padre, int espacio) {
    GtkWidget *w = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, espacio);
    gtk_box_pack_start(GTK_BOX(padre), w, FALSE, FALSE, 0);
    return w;
}

static GtkWidget *etiqueta(GtkWidget *caja, const char *nombre, const char *s, int ancho) {
    GtkWidget *w = gtk_label_new(s);
    gtk_widget_set_name(w, nombre);
    gtk_label_set_xalign(GTK_LABEL(w), 0);
    if (ancho) {
        gtk_label_set_ellipsize(GTK_LABEL(w), PANGO_ELLIPSIZE_END);
        gtk_label_set_max_width_chars(GTK_LABEL(w), ancho);
    } else {
        gtk_label_set_line_wrap(GTK_LABEL(w), TRUE);
        gtk_label_set_line_wrap_mode(GTK_LABEL(w), PANGO_WRAP_WORD_CHAR);
        gtk_label_set_max_width_chars(GTK_LABEL(w), 62);
    }
    gtk_box_pack_start(GTK_BOX(caja), w, ancho > 0, TRUE, 0);
    return w;
}

static GtkWidget *boton(GtkWidget *caja, const char *et, const char *ayuda, GCallback accion) {
    GtkWidget *w = gtk_button_new_with_label(et);
    gtk_widget_set_tooltip_text(w, ayuda);
    g_signal_connect(w, "clicked", accion, NULL);
    gtk_box_pack_start(GTK_BOX(caja), w, FALSE, FALSE, 0);
    return w;
}

void nivel(double amplitud) {
    gtk_level_bar_set_value(GTK_LEVEL_BAR(medidor), amplitud);
    int64_t ms = ahora();
    if (!integrada || !micro_disponible || voz.pausa || voz.fin || ms - ultimo_nivel < 75) return;
    ultimo_nivel = ms;
    json_object *j = evento("nivel");
    json_object_object_add(j, "valor", json_object_new_int((int)(16 * CLAMP(amplitud, 0, 1) + 0.5)));
    const char *s = json_object_to_json_string_ext(j, JSON_C_TO_STRING_PLAIN);
    // Una muestra del medidor puede perderse sin afectar audio, notas ni aprobaciones.
    (void)send(CANAL, s, strlen(s), MSG_NOSIGNAL | MSG_DONTWAIT);
    json_object_put(j);
}

void micro_estado(const char *s) {
    micro_disponible = strcmp(s, "Listening") == 0;
    gtk_widget_set_name(micro, micro_disponible ? "micro" : "inactivo");
    gtk_label_set_text(GTK_LABEL(micro), s);
}

void mostrar_barra(void) {
    gtk_widget_show(voz.barra);
}

void barra_control(gboolean activar) {
    voz.control = activar;
    if (!control) return;
    gtk_widget_set_name(control, activar ? "activo" : "control");
    gtk_button_set_label(GTK_BUTTON(control), activar ? "Control on" : "Control off");
}

void barra_pantalla(const char *nombre, const char *aviso) {
    if (!pantalla) return;
    gtk_button_set_label(GTK_BUTTON(pantalla), voz.compartiendo ? "Stop sharing" : "Share screen");
    gtk_widget_set_name(pantalla, voz.compartiendo ? "activo" : "compartir");
    gboolean disponible = voz.compartiendo || !nombre;
    gtk_widget_set_sensitive(pantalla, disponible);
    gtk_widget_set_sensitive(camara, disponible);
    if (grabar) gtk_widget_set_sensitive(grabar, disponible && (video_grabando() || !video_pendiente()));
    gtk_widget_set_sensitive(lapiz, disponible);
    gtk_widget_set_sensitive(control, voz.compartiendo && (!aviso || voz.control));
    gtk_widget_set_tooltip_text(control, !voz.compartiendo ? "Share a window first" :
        aviso && !voz.control ? "Cannot verify this window" : "Request or stop desktop control");
    gtk_label_set_text(GTK_LABEL(fuente), nombre ? nombre : "");
    gtk_widget_set_tooltip_text(fuente, nombre);
    gtk_widget_set_visible(fuente, nombre && *nombre);
    gtk_label_set_text(GTK_LABEL(advertencia), aviso ? aviso : "");
    gtk_widget_set_visible(advertencia, aviso && *aviso);
}

static gboolean icono_video(GtkWidget *w, cairo_t *cr, void *datos) {
    (void)datos;
    cairo_translate(cr, gtk_widget_get_allocated_width(w) / 2., gtk_widget_get_allocated_height(w) / 2.);
    if (video_grabando()) {
        cairo_set_source_rgb(cr, 1, .38, .40);
        cairo_rectangle(cr, -5, -5, 10, 10);
    } else {
        cairo_set_source_rgb(cr, .91, .92, .95);
        cairo_set_line_width(cr, 1.5);
        cairo_arc(cr, 0, 0, 7, 0, 2 * G_PI);
        cairo_stroke(cr);
        cairo_arc(cr, 0, 0, 4, 0, 2 * G_PI);
    }
    cairo_fill(cr);
    return TRUE;
}

static void alternar_video(void) {
    if (video_grabando()) video_detener(FALSE);
    else if (!video_pendiente()) {
        g_autofree char *ffmpeg = g_find_program_in_path("ffmpeg");
        if (ffmpeg) compartir_para(video_iniciar);
        else error("Install FFmpeg to record your screen.");
    }
}

void barra_video(void) {
    if (!grabar) return;
    gboolean activo = video_grabando();
    const char *ayuda = activo ? "Stop recording" : video_pendiente() ? "Saving video…" : "Record screen";
    gtk_widget_set_name(grabar, activo ? "grabando" : "video");
    gtk_widget_set_tooltip_text(grabar, ayuda);
    atk_object_set_name(gtk_widget_get_accessible(grabar), ayuda);
    gtk_widget_set_sensitive(grabar, gtk_widget_get_sensitive(pantalla) && (activo || !video_pendiente()));
    gtk_widget_queue_draw(grabar);
    portal_ritmo();
    x11_ritmo();
}

static void resolver(gboolean aceptar) {
    if (!solicitud) return;
    json_object *j = evento("confirmado");
    json_object_object_add(j, "si", json_object_new_boolean(aceptar));
    json_object_object_add(j, "pedido", json_object_new_string(solicitud));
    g_clear_pointer(&solicitud, g_free);
    gtk_widget_hide(confirmacion);
    emitir(j);
}

static void aprobar(void) { resolver(TRUE); }
static void rechazar(void) { resolver(FALSE); }
static void parar(void) { rechazar(); emitir(evento("parar")); }
static void pedir_control(void) { si_no("control", !voz.control); }
static void capturar(void) { foto("", ahora()); }
static void elegir_captura(void) { compartir_para(capturar); }
static void elegir_dibujo(void) { compartir_para(anotar); }

static void nota(void) {
    capa_soltar_foco(GTK_WINDOW(voz.barra));
    g_autofree char *s = g_strdup(gtk_entry_get_text(GTK_ENTRY(entrada)));
    if (*g_strstrip(s)) {
        con_texto("nota", s);
        gtk_entry_set_text(GTK_ENTRY(entrada), "");
    }
}

static void pausar(gboolean si) {
    if (voz.fin || voz.pausa == si) return;
    voz.pausa = si;
    if (si) {
        rechazar();
        micro_cerrar(TRUE);
        micro_estado("Paused");
        // Cerrar la fuente también en el servidor. Reanudar no da permiso
        // para empezar una nueva captura a espaldas de la persona.
        dejar_pantalla(TRUE);
    } else if (sin_micro) micro_estado("Mic off");
    else micro_abrir();
    gtk_widget_set_sensitive(acciones, !si);
    gtk_button_set_label(GTK_BUTTON(pausa), si ? "Resume" : "Pause");
    si_no("pausa", si);
}

static void alternar(void) { pausar(!voz.pausa); }

void finalizar(void) {
    if (voz.fin) return;
    nota();
    rechazar();
    micro_cerrar(TRUE);
    dejar_pantalla(TRUE);
    voz.fin = TRUE;
    micro_estado("Finishing…");
    gtk_widget_set_sensitive(escribir, FALSE);
    gtk_widget_set_sensitive(acciones, FALSE);
    gtk_widget_set_sensitive(pausa, FALSE);
    gtk_widget_set_sensitive(listo, FALSE);
    if (!video_pendiente()) emitir(evento("fin"));
}

static void cancelar(void) {
    if (terminado) return;
    terminado = TRUE;
    rechazar();
    video_detener(TRUE);
    micro_cerrar(FALSE);
    dejar_pantalla(FALSE);
    gtk_widget_hide(voz.barra);
    emitir(evento("cancelar"));
}

static gboolean cerrar_ventana(GtkWidget *w, GdkEvent *e, void *d) {
    (void)w; (void)e; (void)d;
    cancelar();
    return TRUE;
}

static void estilos(void) {
    static const char css[] =
        "#voz, #tinta, #selector, #selector > box { background: #181a1f; color: #dfe2e8; }"
        "label#aviso-tinta { background: #181a1f; border-radius: 8px; padding: 5px 9px; }"
        "#tarjeta { padding: 8px 10px; border: 1px solid #262830; }"
        "label, button, entry { font-family: \"Inter\", sans-serif; }"
        "label { color: #dfe2e8; font-size: 13px; }"
        "label#fuente { font-weight: 600; }"
        "label#marca, label#notas { color: #a3aab9; font-weight: 600; font-size: 12px; }"
        "label#micro { color: #7fe1ba; } label#agente { color: #adbdff; }"
        "label#inactivo { color: #b0b6c2; }"
        "button label { color: inherit; font-weight: inherit; }"
        "label#aviso { color: #ffcd8e; }"
        "button, entry { border: 1px solid #3b404a; border-radius: 8px; color: #e8eaf1;"
        " background: #272b33; padding: 5px 9px; min-height: 20px; min-width: 0;"
        " font-weight: 500; font-size: 13px; box-shadow: none; text-shadow: none; }"
        "entry { background: #121419; caret-color: #eff3ff; }"
        "entry:focus, button:focus { border-color: #a0adff; }"
        "button:hover,button:checked { background: #404654; }"
        "button#primario { background: #346bf1; color: white; font-weight: 600; }"
        "button#primario:hover { background: #4277ff; }"
        "button#primario:disabled { background: #444c66; color: #f2f5ff; }"
        "button#grabando { background: #51292e; border-color: #a44852; }"
        "button#activo { background: #20483c; color: #a1f9d8; }"
        "button#peligro { color: #ffadb4; } button:disabled { opacity: 0.4; }"
        "levelbar trough { padding: 0; background: #343b45; border: none; }"
        "levelbar block { min-height: 5px; border: none; }"
        "levelbar block.filled { background: #70dcb2; }"
        "levelbar block.empty { background: #343b45; }"
        "viewport { background: transparent; }";
    GtkCssProvider *proveedor = gtk_css_provider_new();
    gtk_css_provider_load_from_data(proveedor, css, -1, NULL);
    gtk_style_context_add_provider_for_screen(gdk_screen_get_default(), GTK_STYLE_PROVIDER(proveedor),
                                               GTK_STYLE_PROVIDER_PRIORITY_APPLICATION);
    g_object_unref(proveedor);
}

// Seguir el texto nuevo mientras se esté leyendo al final. Si la persona
// subió para revisar una respuesta, conservar el punto de lectura.
static void seguir(GtkAdjustment *a, void *datos) {
    (void)datos;
    if (siguiendo) gtk_adjustment_set_value(a, gtk_adjustment_get_upper(a) - gtk_adjustment_get_page_size(a));
}

// En X11 las coordenadas del escritorio incluyen el origen del monitor.
static void reubicar_barra(GdkScreen *pantalla_anterior, GtkWindow *w) {
    (void)pantalla_anterior;
    GdkWindow *ventana = gtk_widget_get_window(GTK_WIDGET(w));
    if (!ventana) return;
    GdkMonitor *monitor = gdk_display_get_monitor_at_window(gdk_window_get_display(ventana), ventana);
    if (!monitor) return;
    GdkRectangle r;
    gdk_monitor_get_workarea(monitor, &r);
    int x, y, ancho, alto;
    gtk_window_get_position(w, &x, &y);
    gtk_window_get_size(w, &ancho, &alto);
    int nuevo_x = CLAMP(x, r.x, r.x + MAX(0, r.width - ancho));
    int nuevo_y = CLAMP(y, r.y, r.y + MAX(0, r.height - alto));
    if (nuevo_x != x || nuevo_y != y) gtk_window_move(w, nuevo_x, nuevo_y);
}

static void crear_barra(void) {
    estilos();
    voz.barra = gtk_window_new(GTK_WINDOW_TOPLEVEL);
    GtkWindow *w = GTK_WINDOW(voz.barra);
    gtk_widget_set_name(voz.barra, "voz");
    gtk_window_set_title(w, "T4 Voice");
    gtk_window_set_resizable(w, FALSE);
    if (GDK_IS_X11_DISPLAY(gdk_display_get_default())) {
        g_signal_connect_object(gtk_window_get_screen(w), "monitors-changed", G_CALLBACK(reubicar_barra), w, 0);
        GdkMonitor *monitor = gdk_display_get_primary_monitor(gdk_display_get_default());
        if (!monitor) monitor = gdk_display_get_monitor(gdk_display_get_default(), 0);
        if (monitor) {
            GdkRectangle r;
            gdk_monitor_get_workarea(monitor, &r);
            gtk_window_move(w, r.x + MAX(0, (r.width - 502) / 2), r.y + 28);
        }
    }
    g_signal_connect(w, "delete-event", G_CALLBACK(cerrar_ventana), NULL);
    GtkWidget *caja = gtk_box_new(GTK_ORIENTATION_VERTICAL, 8);
    gtk_container_add(GTK_CONTAINER(w), caja);
    gtk_widget_set_name(caja, "tarjeta");
    gtk_widget_set_size_request(caja, 502, -1);
    GtkWidget *asa = gtk_event_box_new();
    gtk_event_box_set_visible_window(GTK_EVENT_BOX(asa), FALSE);
    gtk_box_pack_start(GTK_BOX(caja), asa, FALSE, FALSE, 0);
    gtk_widget_set_tooltip_text(asa, "Drag to move");
    GtkWidget *cabecera = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 10);
    gtk_container_add(GTK_CONTAINER(asa), cabecera);
    etiqueta(cabecera, "marca", "⠿", 0);
    GtkWidget *estado = cabecera;
    medidor = gtk_level_bar_new_for_interval(0, 1);
    gtk_widget_set_size_request(medidor, 42, -1);
    gtk_widget_set_valign(medidor, GTK_ALIGN_CENTER);
    gtk_box_pack_start(GTK_BOX(estado), medidor, FALSE, FALSE, 0);
    micro = etiqueta(estado, "micro", "Starting mic…", 22);
    agente = etiqueta(estado, "agente", "", 35);
    gtk_label_set_xalign(GTK_LABEL(agente), 1);
    notas = etiqueta(cabecera, "notas", "", 0);
    scroll = gtk_scrolled_window_new(NULL, NULL);
    gtk_scrolled_window_set_policy(GTK_SCROLLED_WINDOW(scroll), GTK_POLICY_NEVER, GTK_POLICY_AUTOMATIC);
    g_signal_connect(gtk_scrolled_window_get_vadjustment(GTK_SCROLLED_WINDOW(scroll)), "changed",
                     G_CALLBACK(seguir), NULL);
    gtk_scrolled_window_set_min_content_height(GTK_SCROLLED_WINDOW(scroll), 20);
    gtk_scrolled_window_set_propagate_natural_height(GTK_SCROLLED_WINDOW(scroll), TRUE);
    gtk_scrolled_window_set_max_content_height(GTK_SCROLLED_WINDOW(scroll), 138);
    gtk_box_pack_start(GTK_BOX(caja), scroll, FALSE, FALSE, 0);
    GtkWidget *contenido = gtk_box_new(GTK_ORIENTATION_VERTICAL, 0);
    gtk_container_add(GTK_CONTAINER(scroll), contenido);
    respuesta = etiqueta(contenido, "respuesta", "", 0);
    gtk_label_set_selectable(GTK_LABEL(respuesta), TRUE);
    mensaje = etiqueta(caja, "aviso", "", 0);
    confirmacion = gtk_box_new(GTK_ORIENTATION_VERTICAL, 7);
    gtk_box_pack_start(GTK_BOX(caja), confirmacion, FALSE, FALSE, 0);
    pregunta = etiqueta(confirmacion, "aviso", "", 0);
    GtkWidget *opciones = fila(confirmacion, 6);
    boton(opciones, "Cancel", "Decline this action", G_CALLBACK(rechazar));
    gtk_widget_set_name(boton(opciones, "Approve", "Approve this action once", G_CALLBACK(aprobar)), "primario");
    acciones = fila(caja, 6);
    if (!voz.dictado) {
        pantalla = boton(acciones, "Share screen", "Choose what to share", G_CALLBACK(compartir));
        if (!voz.reunion) {
            grabar = gtk_button_new();
            GtkWidget *icono = gtk_drawing_area_new();
            gtk_widget_set_size_request(icono, 18, 18);
            g_signal_connect(icono, "draw", G_CALLBACK(icono_video), NULL);
            gtk_container_add(GTK_CONTAINER(grabar), icono);
            g_signal_connect(grabar, "clicked", G_CALLBACK(alternar_video), NULL);
            gtk_box_pack_start(GTK_BOX(acciones), grabar, FALSE, FALSE, 0);
            barra_video();
        }
        camara = boton(acciones, "Capture", "Share and attach a screenshot", G_CALLBACK(elegir_captura));
        lapiz = boton(acciones, "Draw", "Share and mark a screenshot with a pen, arrow or box", G_CALLBACK(elegir_dibujo));
        control = boton(acciones, "Control off", "Request or stop desktop control", G_CALLBACK(pedir_control));
        fuente = etiqueta(caja, "fuente", "", 52);
        advertencia = etiqueta(caja, "aviso", "", 0);
    }
    escribir = fila(caja, 6);
    entrada = gtk_entry_new();
    gtk_entry_set_max_length(GTK_ENTRY(entrada), 4096);
    gtk_entry_set_placeholder_text(GTK_ENTRY(entrada), voz.dictado ? "Type instead…" : "Type a note or ask a question…");
    g_signal_connect(entrada, "activate", G_CALLBACK(nota), NULL);
    gtk_box_pack_start(GTK_BOX(escribir), entrada, TRUE, TRUE, 0);
    boton(escribir, "Add", "Add typed text", G_CALLBACK(nota));
    GtkWidget *pie = fila(caja, 6);
    pausa = boton(pie, "Pause", "Pause recording and stop sharing", G_CALLBACK(alternar));
    boton(pie, "Stop", "Stop the current request or action", G_CALLBACK(parar));
    gtk_box_pack_start(GTK_BOX(pie), gtk_label_new(NULL), TRUE, TRUE, 0);
    gtk_widget_set_name(boton(pie, "Cancel", "Discard this session", G_CALLBACK(cancelar)), "peligro");
    listo = boton(pie, "Done", "Finish and add to draft", G_CALLBACK(finalizar));
    gtk_widget_set_name(listo, "primario");
    capa_barra(w, asa, entrada);
    gtk_widget_show_all(caja);
    gtk_widget_hide(mensaje);
    gtk_widget_hide(confirmacion);
    gtk_widget_hide(scroll);
    if (voz.dictado) { gtk_widget_hide(acciones); gtk_widget_hide(escribir); }
    barra_pantalla(NULL, NULL);
    if (!integrada) gtk_widget_show(voz.barra);
}

static void abrir(json_object *j) {
    sesion = g_strdup(texto(j, "sesion"));
    carpeta = g_strdup(texto(j, "carpeta"));
    voz.dictado = json_object_get_boolean(json_object_object_get(j, "dictado"));
    voz.reunion = json_object_get_boolean(json_object_object_get(j, "reunion"));
    if (mkdir(carpeta, 0700) && errno != EEXIST) {
        fatal("Cannot create the private recording folder.");
        return;
    }
    directorio = open(carpeta, O_DIRECTORY | O_CLOEXEC | O_NOFOLLOW | O_RDONLY);
    struct stat st;
    if (directorio < 0 || fstat(directorio, &st) || st.st_uid != geteuid() || (st.st_mode & 0077)) {
        fatal("Voice needs a private recording folder.");
        return;
    }
    if (!gtk_init_check(NULL, NULL)) { fatal("Cannot open a desktop window for T4 Voice."); return; }
    if (!gst_init_check(NULL, NULL, NULL)) { fatal("Cannot initialize GStreamer."); return; }
    integrada = json_object_get_boolean(json_object_object_get(j, "integrada"));
    crear_barra();
    sin_micro = json_object_get_boolean(json_object_object_get(j, "sinMicro"));
    if (sin_micro) micro_estado("Mic off");
    else micro_abrir();
}

static void actualizar(json_object *j) {
    json_object *acoplada = json_object_object_get(j, "integrada");
    if (acoplada && !voz.fin) {
        gboolean antes = integrada;
        integrada = json_object_get_boolean(acoplada);
        if (!integrada && antes) gtk_widget_show(voz.barra);
        if (integrada && !voz.compartiendo && !solicitud && !*gtk_entry_get_text(GTK_ENTRY(entrada)))
            gtk_widget_hide(voz.barra);
    }
    if (!voz.pausa && !voz.fin && micro_disponible && *texto(j, "micro"))
        gtk_label_set_text(GTK_LABEL(micro), texto(j, "micro"));
    gtk_label_set_text(GTK_LABEL(agente), texto(j, "agente"));
    gtk_widget_set_tooltip_text(agente, texto(j, "agente"));
    int n = json_object_get_int(json_object_object_get(j, "notas"));
    g_autofree char *s = g_strdup_printf("%d %s", n, n == 1 ? "note" : "notes");
    int fotos = json_object_get_int(json_object_object_get(j, "fotos"));
    g_autofree char *resumen = fotos ? g_strdup_printf("%s  ·  %d %s", s, fotos, fotos == 1 ? "capture" : "captures") : NULL;
    gtk_label_set_text(GTK_LABEL(notas), resumen ? resumen : s);
    gtk_widget_set_visible(notas, !voz.dictado && (n || fotos));
    barra_control(!voz.dictado && json_object_get_boolean(json_object_object_get(j, "control")));
    const char *r = texto(j, "respuesta");
    GtkAdjustment *a = gtk_scrolled_window_get_vadjustment(GTK_SCROLLED_WINDOW(scroll));
    siguiendo = gtk_adjustment_get_value(a) + gtk_adjustment_get_page_size(a) >= gtk_adjustment_get_upper(a) - 4;
    if (strcmp(gtk_label_get_text(GTK_LABEL(respuesta)), r)) gtk_label_set_text(GTK_LABEL(respuesta), r);
    gtk_widget_set_visible(scroll, !voz.dictado && !!*r);
}

static void orden(json_object *j) {
    const char *tipo = texto(j, "tipo"), *pedido = texto(j, "pedido");
    if (!sesion) {
        if (!strcmp(tipo, "abrir")) abrir(j);
        else _exit(1);
    } else if (!strcmp(tipo, "estado")) actualizar(j);
    else if (!strcmp(tipo, "foto")) foto(pedido, json_object_get_int64(json_object_object_get(j, "ms")));
    else if (!strcmp(tipo, "terminar")) finalizar();
    else if (!strcmp(tipo, "pausa")) pausar(json_object_get_boolean(json_object_object_get(j, "si")));
    else if (!strcmp(tipo, "confirmar")) {
        if (!*texto(j, "texto")) {
            g_clear_pointer(&solicitud, g_free);
            gtk_widget_hide(confirmacion);
            return;
        }
        rechazar();
        solicitud = g_strdup(pedido);
        if (voz.pausa || voz.fin || voz.dictado || !*texto(j, "texto")) { rechazar(); return; }
        gtk_label_set_text(GTK_LABEL(pregunta), texto(j, "texto"));
        gtk_widget_show(confirmacion);
        mostrar_barra();
    }
}

static gboolean leer(int fd, GIOCondition condicion, void *datos) {
    (void)datos;
    if (condicion & (G_IO_HUP | G_IO_ERR)) _exit(0);
    static char buf[MAX_ORDEN + 1];
    ssize_t n = recv(fd, buf, MAX_ORDEN, MSG_TRUNC);
    if (n < 0 && (errno == EAGAIN || errno == EINTR)) return G_SOURCE_CONTINUE;
    if (n <= 0 || n > MAX_ORDEN) _exit(1);
    if (!terminado) {
        buf[n] = 0;
        json_object *j = json_tokener_parse(buf);
        if (!j) _exit(1);
        orden(j);
        json_object_put(j);
    }
    return G_SOURCE_CONTINUE;
}

int main(int argc, char **argv) {
    if ((argc == 2 && !strcmp(argv[1], "--archivos")) || (argc == 3 && !strcmp(argv[1], "--carpeta"))) {
        if (prctl(PR_SET_PDEATHSIG, SIGTERM) || getppid() == 1) return 1;
        return elegir_archivos(argc == 3 ? argv[2] : NULL);
    }
    if (argc != 2 || !g_ascii_isdigit(argv[1][0])) return 1;
    if (prctl(PR_SET_PDEATHSIG, SIGTERM) || getppid() == 1) return 1;
    umask(0077);
    voz.inicio = g_ascii_strtoll(argv[1], NULL, 10);
    g_set_application_name("T4 Voice");
    g_unix_fd_add(CANAL, G_IO_IN | G_IO_HUP | G_IO_ERR, leer, NULL);
    g_main_loop_run(g_main_loop_new(NULL, FALSE));
    return 0;
}
