// Elegir un cliente de la lista del gestor. El pixmap de XComposite contiene
// solo ese cliente, incluso cuando otra ventana o la barra tapa una parte.
#include "voz.h"
#include <cairo-xlib.h>
#include <gdk/gdkx.h>
#include <X11/Xatom.h>
#include <X11/Xlib-xcb.h>
#include <X11/extensions/Xcomposite.h>
#include <unistd.h>

typedef struct {
    Window id;
    unsigned pid;
    char *titulo;
} Opcion;
typedef struct {
    Cuadro cuadro;
    Cliente cliente;
    char *pedido;
    guint intento;
} Lectura;
static struct {
    GtkWidget *selector, *lista;
    GArray *opciones;
    Window id;
    unsigned pid;
    char *titulo, *pendiente;
    guint reloj;
} fuente;
static guint intento;
static gboolean ocupado;

static Display *display(void) { return GDK_DISPLAY_XDISPLAY(gdk_display_get_default()); }

unsigned long x11_barra(void) {
    if (!voz.barra || !GDK_IS_X11_DISPLAY(gdk_display_get_default())) return 0;
    GdkWindow *w = gtk_widget_get_window(voz.barra);
    return w ? GDK_WINDOW_XID(w) : 0;
}

static void *propiedad(Window id, const char *clave, Atom tipo, int formato, unsigned long *n) {
    Atom real;
    int bits;
    unsigned long resto;
    unsigned char *p = NULL;
    if (XGetWindowProperty(display(), id, XInternAtom(display(), clave, False), 0, 4096, False, tipo,
                           &real, &bits, n, &resto, &p) == Success && real == tipo && bits == formato && !resto)
        return p;
    if (p) XFree(p);
    return NULL;
}

static unsigned proceso(Window id) {
    unsigned long n;
    unsigned long *p = propiedad(id, "_NET_WM_PID", XA_CARDINAL, 32, &n);
    unsigned pid = p && n == 1 ? p[0] : 0;
    if (p) XFree(p);
    return pid;
}

static char *nombre(Window id) {
    unsigned long n;
    char *titulo = propiedad(id, "_NET_WM_NAME", XInternAtom(display(), "UTF8_STRING", False), 8, &n);
    if (!titulo) titulo = propiedad(id, "WM_NAME", XA_STRING, 8, &n);
    if (!titulo) return NULL;
    char *limpio = g_utf8_make_valid(titulo, n);
    XFree(titulo);
    g_strdelimit(limpio, "\t\r\n", ' ');
    return limpio;
}

static gboolean permitido(Window id, XWindowAttributes *a) {
    return id && id != DefaultRootWindow(display()) && id != x11_barra() &&
        XGetWindowAttributes(display(), id, a) && a->map_state == IsViewable && a->class == InputOutput &&
        !a->override_redirect && a->width > 0 && a->height > 0;
}

static void cerrar_selector(void) {
    if (!fuente.selector) return;
    gtk_widget_destroy(fuente.selector);
    fuente.selector = fuente.lista = NULL;
    for (unsigned i = 0; i < fuente.opciones->len; i++) g_free(g_array_index(fuente.opciones, Opcion, i).titulo);
    g_clear_pointer(&fuente.opciones, g_array_unref);
}

void x11_cerrar(void) {
    intento++;
    cerrar_selector();
    if (fuente.reloj) g_source_remove(fuente.reloj);
    if (fuente.id) {
        GdkDisplay *d = gdk_display_get_default();
        gdk_x11_display_error_trap_push(d);
        XCompositeUnredirectWindow(display(), fuente.id, CompositeRedirectAutomatic);
        XSelectInput(display(), fuente.id, NoEventMask);
        gdk_x11_display_error_trap_pop_ignored(d);
    }
    if (fuente.pendiente) foto_control(fuente.pendiente, (Cuadro){0});
    g_free(fuente.pendiente);
    g_free(fuente.titulo);
    memset(&fuente, 0, sizeof fuente);
}

static void puntero(cairo_t *cr, Window cliente, int ancho, int alto) {
    Window raiz, hijo;
    int rx, ry, x, y;
    unsigned mascara;
    if (!XQueryPointer(display(), cliente, &raiz, &hijo, &rx, &ry, &x, &y, &mascara) ||
        x < 0 || x >= ancho || y < 0 || y >= alto) return;
    // No marcar un punto si se estaba señalando otra ventana por encima.
    Window padre = raiz;
    for (int i = 0; i < 32 && padre != cliente; i++) {
        int px, py;
        if (!XTranslateCoordinates(display(), raiz, padre, rx, ry, &px, &py, &hijo) || !hijo) return;
        padre = hijo;
    }
    if (padre != cliente) return;
    cairo_arc(cr, x, y, 11, 0, 2 * G_PI);
    cairo_set_line_width(cr, 5);
    cairo_set_source_rgb(cr, 1, 1, 1);
    cairo_stroke_preserve(cr);
    cairo_set_line_width(cr, 3);
    cairo_set_source_rgb(cr, .95, .1, .2);
    cairo_stroke(cr);
}

static gboolean vigente(void) {
    XEvent e;
    return !XCheckTypedWindowEvent(display(), fuente.id, DestroyNotify, &e) &&
           !XCheckTypedWindowEvent(display(), fuente.id, UnmapNotify, &e);
}

static GdkFilterReturn vigilar(GdkXEvent *xevent, GdkEvent *e, void *datos) {
    (void)e; (void)datos;
    XEvent *x = xevent;
    if (fuente.id && x->xany.window == fuente.id && (x->type == DestroyNotify || x->type == UnmapNotify))
        falla_pantalla("The shared window was closed or minimized.");
    return GDK_FILTER_CONTINUE;
}

static Cuadro capturar(Cliente *cliente, gboolean marcar) {
    GdkDisplay *d = gdk_display_get_default();
    Display *x = display();
    Window id = fuente.id;
    XWindowAttributes a;
    gdk_x11_display_error_trap_push(d);
    Cuadro c = {0};
    if (vigente() && permitido(id, &a) && proceso(id) == fuente.pid) {
        Window hijo;
        cliente->pid = fuente.pid;
        cliente->ancho = a.width;
        cliente->alto = a.height;
        XTranslateCoordinates(x, id, a.root, 0, 0, &cliente->x, &cliente->y, &hijo);
        cliente->marco = marco_x11(XGetXCBConnection(x), id, (RectX11){cliente->x, cliente->y, a.width, a.height});
        Pixmap p = XCompositeNameWindowPixmap(x, id);
        int ox, oy;
        unsigned w, h, borde, profundidad;
        if (p && XGetGeometry(x, p, &hijo, &ox, &oy, &w, &h, &borde, &profundidad) &&
            w == (unsigned)(a.width + 2 * a.border_width) && h == (unsigned)(a.height + 2 * a.border_width)) {
            cairo_surface_t *pixmap = cairo_xlib_surface_create(x, p, a.visual, w, h);
            c = (Cuadro){lienzo(a.width, a.height), a.width, a.height, id, ahora()};
            cairo_t *cr = cairo_create(c.imagen);
            cairo_scale(cr, (double)cairo_image_surface_get_width(c.imagen) / a.width,
                            (double)cairo_image_surface_get_height(c.imagen) / a.height);
            cairo_set_source_surface(cr, pixmap, -a.border_width, -a.border_width);
            cairo_paint(cr);
            if (marcar) puntero(cr, id, a.width, a.height);
            if (cairo_status(cr) != CAIRO_STATUS_SUCCESS) {
                cairo_surface_destroy(c.imagen);
                c.imagen = NULL;
            }
            cairo_destroy(cr);
            cairo_surface_destroy(pixmap);
        }
        if (p) XFreePixmap(x, p);
    }
    if (gdk_x11_display_error_trap_pop(d) || !vigente()) {
        if (c.imagen) cairo_surface_destroy(c.imagen);
        c.imagen = NULL;
    }
    return c;
}

static gboolean misma_ventana(Cliente c) {
    GdkDisplay *d = gdk_display_get_default();
    gdk_x11_display_error_trap_push(d);
    XWindowAttributes a;
    Window hijo;
    int x, y;
    gboolean misma = vigente() && permitido(fuente.id, &a) && a.width == c.ancho && a.height == c.alto &&
        proceso(fuente.id) == c.pid &&
        XTranslateCoordinates(display(), fuente.id, a.root, 0, 0, &x, &y, &hijo) && x == c.x && y == c.y;
    if (misma) {
        RectX11 r = marco_x11(XGetXCBConnection(display()), fuente.id, (RectX11){x, y, a.width, a.height});
        misma = r.x == c.marco.x && r.y == c.marco.y && r.ancho == c.marco.ancho && r.alto == c.marco.alto;
    }
    return !gdk_x11_display_error_trap_pop(d) && misma;
}

static void revisado(Campos estado, void *datos) {
    Lectura *l = datos;
    ocupado = FALSE;
    gboolean actual = intento == l->intento && fuente.id == l->cuadro.ventana;
    if (actual && estado == VERIFICADO && !voz.pausa && !voz.fin &&
        ahora() - l->cuadro.ms < 1000 && misma_ventana(l->cliente)) {
        foto_control(l->pedido, l->cuadro);
        l->cuadro.imagen = NULL;
    } else {
        foto_control(l->pedido, (Cuadro){0});
        if (actual) error("Control blocked. Could not verify the window and its private fields.");
    }
    if (l->cuadro.imagen) cairo_surface_destroy(l->cuadro.imagen);
    g_free(l->pedido);
    g_free(l);
    g_autofree char *pedido = g_steal_pointer(&fuente.pendiente);
    if (pedido) x11_capturar(pedido);
}

void x11_capturar(const char *pedido) {
    if (ocupado) {
        if (pedido && !fuente.pendiente) fuente.pendiente = g_strdup(pedido);
        else if (pedido) foto_control(pedido, (Cuadro){0});
        return;
    }
    Cliente cliente = {0};
    Cuadro c = capturar(&cliente, pedido == NULL);
    if (!c.imagen) {
        if (pedido) foto_control(pedido, (Cuadro){0});
        falla_pantalla("Cannot read the selected window. Choose a visible window to try again.");
        return;
    }
    // Las fotos de las notas quedan en el borrador. Solo se revisa la que sale hacia un modelo.
    if (!pedido) { recibir(c, fuente.titulo, NULL); return; }
    Lectura *l = g_new0(Lectura, 1);
    *l = (Lectura){c, cliente, g_strdup(pedido), intento};
    ocupado = TRUE;
    revisar_campos(cliente, revisado, l);
}

static gboolean actualizar(void *datos) {
    (void)datos;
    x11_capturar(NULL);
    return G_SOURCE_CONTINUE;
}

void x11_ritmo(void) {
    if (!fuente.id) return;
    if (fuente.reloj) g_source_remove(fuente.reloj);
    fuente.reloj = g_timeout_add(video_grabando() ? 100 : 450, actualizar, NULL);
}

static void elegir(GtkDialog *dialogo, gint respuesta, void *datos) {
    (void)dialogo; (void)datos;
    int i = gtk_combo_box_get_active(GTK_COMBO_BOX(fuente.lista));
    if (respuesta != GTK_RESPONSE_ACCEPT || i < 0) { dejar_pantalla(FALSE); return; }
    Opcion o = g_array_index(fuente.opciones, Opcion, i);
    g_autofree char *titulo = g_strdup(o.titulo);
    cerrar_selector();
    GdkDisplay *d = gdk_display_get_default();
    gdk_x11_display_error_trap_push(d);
    XWindowAttributes a;
    g_autofree char *actual = nombre(o.id);
    gboolean valida = permitido(o.id, &a) && o.pid == proceso(o.id) && !g_strcmp0(actual, titulo);
    if (valida) {
        XSelectInput(display(), o.id, StructureNotifyMask);
        XCompositeRedirectWindow(display(), o.id, CompositeRedirectAutomatic);
    }
    if (gdk_x11_display_error_trap_pop(d) || !valida) {
        error("The selected window changed or cannot be shared. Select it again.");
        return;
    }
    fuente.id = o.id;
    fuente.pid = o.pid;
    fuente.titulo = g_strdup_printf("Sharing · %s", titulo);
    barra_pantalla("Checking window…", NULL);
    x11_ritmo();
    x11_capturar(NULL);
}

void x11_elegir(void) {
    if (fuente.selector || fuente.id) return;
    static gboolean vigilando;
    if (!vigilando) { gdk_window_add_filter(NULL, vigilar, NULL); vigilando = TRUE; }
    int mayor = 0, menor = 0;
    if (!XCompositeQueryVersion(display(), &mayor, &menor) || (!mayor && menor < 2)) {
        error("Window sharing requires XComposite.");
        return;
    }
    unsigned long n;
    Window *ids = propiedad(DefaultRootWindow(display()), "_NET_CLIENT_LIST_STACKING", XA_WINDOW, 32, &n);
    if (!ids) ids = propiedad(DefaultRootWindow(display()), "_NET_CLIENT_LIST", XA_WINDOW, 32, &n);
    if (!ids) { error("The window manager did not provide a list of windows."); return; }
    fuente.selector = gtk_dialog_new_with_buttons("Share a window", GTK_WINDOW(voz.barra),
        GTK_DIALOG_MODAL, "Cancel", GTK_RESPONSE_CANCEL, "Share", GTK_RESPONSE_ACCEPT, NULL);
    gtk_widget_set_name(fuente.selector, "selector");
    GtkWidget *caja = gtk_dialog_get_content_area(GTK_DIALOG(fuente.selector));
    gtk_container_set_border_width(GTK_CONTAINER(caja), 16);
    gtk_box_set_spacing(GTK_BOX(caja), 12);
    gtk_box_pack_start(GTK_BOX(caja), gtk_label_new("Only this window will be shared. Keep private information out of view."), FALSE, FALSE, 0);
    fuente.lista = gtk_combo_box_text_new();
    gtk_box_pack_start(GTK_BOX(caja), fuente.lista, FALSE, FALSE, 0);
    fuente.opciones = g_array_new(FALSE, FALSE, sizeof(Opcion));
    GdkDisplay *d = gdk_display_get_default();
    gdk_x11_display_error_trap_push(d);
    for (unsigned long i = n; i > 0; i--) {
        Window id = ids[i - 1];
        XWindowAttributes a;
        if (!permitido(id, &a)) continue;
        unsigned pid = proceso(id);
        if (pid == (unsigned)getpid()) continue;
        char *s = nombre(id);
        if (!s || !*s) { g_free(s); continue; }
        g_autofree char *corto = g_utf8_substring(s, 0, MIN(54, g_utf8_strlen(s, -1)));
        g_autofree char *et = g_strdup_printf("%s  ·  %d × %d", corto, a.width, a.height);
        gtk_combo_box_text_append_text(GTK_COMBO_BOX_TEXT(fuente.lista), et);
        Opcion o = {id, pid, s};
        g_array_append_val(fuente.opciones, o);
    }
    gdk_x11_display_error_trap_pop_ignored(d);
    XFree(ids);
    if (!fuente.opciones->len) {
        cerrar_selector();
        error("No visible windows to share.");
        return;
    }
    gtk_combo_box_set_active(GTK_COMBO_BOX(fuente.lista), 0);
    g_signal_connect(fuente.selector, "response", G_CALLBACK(elegir), NULL);
    gtk_widget_show_all(fuente.selector);
}
