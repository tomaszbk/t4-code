// Una barra por proceso. GTK y la biblioteca opcional viven hasta cerrar la sesión.
#include "voz.h"
#include <dlfcn.h>
#include <gdk/gdkx.h>
#include <math.h>

// ABI de gtk-layer-shell.h. No se necesitan sus encabezados para compilar.
enum { IZQUIERDA = 0, DERECHA = 1, ARRIBA = 2, ABAJO = 3 };
enum { SUPERPUESTA = 3, EXCLUSIVO = 1, A_PEDIDO = 2 };
static struct {
    gboolean (*is_supported)(void);
    guint (*get_protocol_version)(void);
    void (*init_for_window)(GtkWindow *);
    void (*set_layer)(GtkWindow *, int);
    void (*set_namespace)(GtkWindow *, const char *);
    void (*set_anchor)(GtkWindow *, int, gboolean);
    void (*set_margin)(GtkWindow *, int, int);
    void (*set_exclusive_zone)(GtkWindow *, int);
    void (*set_keyboard_mode)(GtkWindow *, int);
    void (*set_monitor)(GtkWindow *, GdkMonitor *);
} capa;
static gboolean activa;

gboolean capa_activa(void) { return activa; }

static gboolean cargar(const char *ruta) {
    void *lib = dlopen(ruta, RTLD_NOW | RTLD_LOCAL);
    if (!lib) return FALSE;
#define SIMBOLO(f) if (!(capa.f = dlsym(lib, "gtk_layer_" #f))) goto incompleta
    SIMBOLO(is_supported);
    SIMBOLO(get_protocol_version);
    SIMBOLO(init_for_window);
    SIMBOLO(set_layer);
    SIMBOLO(set_namespace);
    SIMBOLO(set_anchor);
    SIMBOLO(set_margin);
    SIMBOLO(set_exclusive_zone);
    SIMBOLO(set_keyboard_mode);
    SIMBOLO(set_monitor);
#undef SIMBOLO
    return TRUE;
incompleta:
    dlclose(lib);
    return FALSE;
}

static gboolean disponible(void) {
    if (GDK_IS_X11_DISPLAY(gdk_display_get_default())) return FALSE;
    const char *nombre = "libgtk-layer-shell.so.0";
    g_autofree char *exe = g_file_read_link("/proc/self/exe", NULL);
    g_autofree char *dir = exe ? g_path_get_dirname(exe) : NULL;
    g_autofree char *ruta = dir ? g_build_filename(dir, nombre, NULL) : NULL;
    if ((!ruta || !cargar(ruta)) && !cargar(nombre)) return FALSE;
    // Antes de la versión 4 no hay teclado a pedido para escribir notas.
    return capa.is_supported() && capa.get_protocol_version() >= 4;
}

static void flotante(GtkWindow *w) {
    gtk_window_set_keep_above(w, TRUE);
    gtk_window_stick(w);
    gtk_window_set_skip_taskbar_hint(w, TRUE);
    gtk_window_set_skip_pager_hint(w, TRUE);
}

static gboolean escribir(GtkWidget *entrada, GdkEventButton *e, GtkWindow *w) {
    if (e->button == 1 && e->type == GDK_BUTTON_PRESS) {
        gtk_window_set_accept_focus(w, TRUE);
        gtk_widget_grab_focus(entrada);
        gtk_window_present_with_time(w, e->time);
    }
    return FALSE; // GtkEntry coloca el cursor donde se pulsó.
}

void capa_soltar_foco(GtkWindow *w) {
    if (activa || !gtk_window_get_accept_focus(w)) return;
    gtk_window_set_accept_focus(w, FALSE);
    gtk_window_set_focus(w, NULL);
}

static gboolean salir(GtkWidget *w, GdkEvent *e, void *datos) {
    (void)datos;
    if (e->type == GDK_KEY_PRESS && e->key.keyval != GDK_KEY_Escape) return FALSE;
    capa_soltar_foco(GTK_WINDOW(w));
    return e->type == GDK_KEY_PRESS;
}

// Los márgenes son relativos al área útil del monitor, en coordenadas lógicas.
// Sin ancla izquierda, el compositor centra la barra incluso si cambia de ancho.
static struct {
    gboolean anclada, moviendo;
    double x, y;
    int izquierda, arriba;
} asa;

static int margen(int valor, int espacio, int tamano) {
    return CLAMP(valor, 0, MAX(0, espacio - tamano));
}

static GdkMonitor *monitor_de(GtkWindow *w) {
    GdkWindow *ventana = gtk_widget_get_window(GTK_WIDGET(w));
    return ventana ? gdk_display_get_monitor_at_window(gdk_window_get_display(ventana), ventana) : NULL;
}

static void ubicar(GtkWindow *w, int dx, int dy) {
    GdkMonitor *monitor = monitor_de(w);
    if (!monitor) return;
    GdkRectangle r;
    gdk_monitor_get_workarea(monitor, &r);
    int ancho = gtk_widget_get_allocated_width(GTK_WIDGET(w));
    int alto = gtk_widget_get_allocated_height(GTK_WIDGET(w));
    int x = asa.anclada ? asa.izquierda : (r.width - ancho) / 2;
    asa.izquierda = margen(x + dx, r.width, ancho);
    asa.arriba = margen(asa.arriba + dy, r.height, alto);
    capa.set_margin(w, IZQUIERDA, asa.izquierda);
    capa.set_margin(w, ARRIBA, asa.arriba);
    if (!asa.anclada) capa.set_anchor(w, IZQUIERDA, TRUE);
    asa.anclada = TRUE;
}

static gboolean pulsar(GtkWidget *control, GdkEventButton *e, GtkWindow *w) {
    (void)control;
    if (e->button != 1 || e->type != GDK_BUTTON_PRESS) return FALSE;
    if (!activa) {
        gtk_window_begin_move_drag(w, 1, e->x_root, e->y_root, e->time);
        return TRUE;
    }
    asa.moviendo = TRUE;
    asa.x = e->x;
    asa.y = e->y;
    return TRUE;
}

static gboolean mover(GtkWidget *control, GdkEventMotion *e, GtkWindow *w) {
    (void)control;
    if (!asa.moviendo || !(e->state & GDK_BUTTON1_MASK)) return FALSE;
    // Wayland no expone la posición global. El puntero se mide desde la
    // superficie ya desplazada, siempre respecto del punto de agarre inicial.
    ubicar(w, lround(e->x - asa.x), lround(e->y - asa.y));
    return TRUE;
}

static gboolean soltar(GtkWidget *control, GdkEventButton *e, void *datos) {
    (void)control; (void)datos;
    if (e->button == 1) asa.moviendo = FALSE;
    return FALSE;
}

static void ajustar(GtkWindow *w) {
    if (asa.anclada) ubicar(w, 0, 0);
}

void capa_barra(GtkWindow *w, GtkWidget *control, GtkWidget *entrada) {
    gtk_window_set_decorated(w, FALSE);
    gtk_window_set_focus_on_map(w, FALSE);
    g_signal_connect(control, "button-press-event", G_CALLBACK(pulsar), w);
    activa = disponible();
    if (!activa) {
        flotante(w);
        gtk_window_set_type_hint(w, GDK_WINDOW_TYPE_HINT_UTILITY);
        gtk_window_set_accept_focus(w, FALSE);
        g_signal_connect(entrada, "button-press-event", G_CALLBACK(escribir), w);
        g_signal_connect(w, "focus-out-event", G_CALLBACK(salir), NULL);
        g_signal_connect(w, "key-press-event", G_CALLBACK(salir), NULL);
        return;
    }
    capa.init_for_window(w);
    capa.set_namespace(w, "t4-annotate");
    capa.set_layer(w, SUPERPUESTA);
    capa.set_exclusive_zone(w, 0);
    capa.set_keyboard_mode(w, A_PEDIDO);
    capa.set_anchor(w, ARRIBA, TRUE);
    asa.arriba = 20;
    capa.set_margin(w, ARRIBA, asa.arriba);
    gtk_widget_add_events(control, GDK_BUTTON1_MOTION_MASK | GDK_BUTTON_RELEASE_MASK);
    g_signal_connect(control, "motion-notify-event", G_CALLBACK(mover), w);
    g_signal_connect(control, "button-release-event", G_CALLBACK(soltar), NULL);
    g_signal_connect_swapped(w, "size-allocate", G_CALLBACK(ajustar), w);
    g_signal_connect_object(gtk_window_get_screen(w), "monitors-changed", G_CALLBACK(ajustar), w, G_CONNECT_SWAPPED);
}

void capa_dibujo(GtkWindow *w, GtkWindow *barra) {
    GdkMonitor *monitor = monitor_de(barra);
    gtk_window_set_decorated(w, FALSE);
    if (activa) {
        capa.init_for_window(w);
        capa.set_namespace(w, "t4-annotate-draw");
        capa.set_layer(w, SUPERPUESTA);
        capa.set_monitor(w, monitor);
        capa.set_exclusive_zone(w, -1);
        capa.set_keyboard_mode(w, EXCLUSIVO);
        for (int lado = IZQUIERDA; lado <= ABAJO; lado++) capa.set_anchor(w, lado, TRUE);
        return;
    }
    flotante(w);
    gtk_window_set_transient_for(w, barra);
    gtk_window_set_modal(w, TRUE);
    if (monitor) {
        GdkRectangle r;
        gdk_monitor_get_geometry(monitor, &r);
        gtk_window_set_default_size(w, r.width, r.height);
        gtk_window_move(w, r.x, r.y);
    }
    gtk_window_fullscreen(w);
}
