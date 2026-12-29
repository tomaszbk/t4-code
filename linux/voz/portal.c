// Una pantalla o ventana elegida en Wayland. Solo se usa el descriptor
// concedido por el portal, nunca la conexión general de PipeWire.
#include "voz.h"
#include <gio/gunixfdlist.h>
#include <gst/video/video.h>
#include <unistd.h>

#define SERVICIO "org.freedesktop.portal.Desktop"
#define ESCRITORIO "/org/freedesktop/portal/desktop"
#define CAPTURA "org.freedesktop.portal.ScreenCast"
#define PETICION "org.freedesktop.portal.Request"
#define SESION "org.freedesktop.portal.Session"

enum { CREAR, ELEGIR, INICIAR };
enum { MONITOR = 1, VENTANA = 2 };
static struct {
    GDBusProxy *proxy;
    GDBusConnection *bus;
    char *sesion, *peticion;
    guint respuesta, cierre, reloj, vencimiento, etapa;
    GstElement *tubo;
    GstAppSink *salida;
    int fd;
    guint nodo, tipo;
    guint64 serie;
    gboolean oculta, eligiendo;
    int64_t inicio;
} portal = {.fd = -1};
static guint intento;

static void cerrar_objeto(const char *ruta, const char *interfaz) {
    if (ruta) g_dbus_connection_call(portal.bus, SERVICIO, ruta, interfaz, "Close", NULL,
                                     NULL, G_DBUS_CALL_FLAGS_NONE, 2000, NULL, NULL, NULL);
}

static void mostrar(void) {
    if (portal.oculta) mostrar_barra();
    portal.oculta = FALSE;
}

void portal_cerrar(void) {
    intento++;
    if (portal.vencimiento) g_source_remove(portal.vencimiento);
    if (portal.reloj) g_source_remove(portal.reloj);
    if (portal.respuesta) g_dbus_connection_signal_unsubscribe(portal.bus, portal.respuesta);
    if (portal.cierre) g_dbus_connection_signal_unsubscribe(portal.bus, portal.cierre);
    cerrar_objeto(portal.peticion, PETICION);
    cerrar_objeto(portal.sesion, SESION);
    if (portal.tubo) gst_element_set_state(portal.tubo, GST_STATE_NULL);
    gst_clear_object(&portal.salida);
    gst_clear_object(&portal.tubo);
    if (portal.fd >= 0) close(portal.fd);
    g_free(portal.peticion);
    g_free(portal.sesion);
    g_clear_object(&portal.proxy);
    mostrar();
    memset(&portal, 0, sizeof portal);
    portal.fd = -1;
}

static gboolean cuadro(GstSample *s) {
    GstVideoInfo info;
    GstVideoFrame frame;
    if (!gst_video_info_from_caps(&info, gst_sample_get_caps(s)) ||
        !gst_video_frame_map(&frame, &info, gst_sample_get_buffer(s), GST_MAP_READ)) return FALSE;
    int ancho = GST_VIDEO_FRAME_WIDTH(&frame), alto = GST_VIDEO_FRAME_HEIGHT(&frame);
    int paso = GST_VIDEO_FRAME_PLANE_STRIDE(&frame, 0);
    uint8_t *datos = GST_VIDEO_FRAME_PLANE_DATA(&frame, 0);
    // Un compositor puede entregar un búfer más grande con una región
    // visible. Ni el filtro de escalado debe leer los píxeles de afuera.
    GstVideoCropMeta *recorte = gst_buffer_get_video_crop_meta(gst_sample_get_buffer(s));
    if (recorte) {
        if (paso <= 0 || !recorte->width || !recorte->height ||
            (uint64_t)recorte->x + recorte->width > (unsigned)ancho ||
            (uint64_t)recorte->y + recorte->height > (unsigned)alto) {
            gst_video_frame_unmap(&frame);
            return FALSE;
        }
        datos += (size_t)recorte->y * paso + (size_t)recorte->x * 4;
        ancho = recorte->width;
        alto = recorte->height;
    }
    cairo_surface_t *origen = cairo_image_surface_create_for_data(datos, CAIRO_FORMAT_RGB24, ancho, alto, paso);
    Cuadro c = {lienzo(ancho, alto), ancho, alto, 0, ahora()};
    cairo_t *cr = cairo_create(c.imagen);
    cairo_scale(cr, (double)cairo_image_surface_get_width(c.imagen) / ancho,
                    (double)cairo_image_surface_get_height(c.imagen) / alto);
    cairo_set_source_surface(cr, origen, 0, 0);
    cairo_paint(cr);
    gboolean ok = cairo_status(cr) == CAIRO_STATUS_SUCCESS;
    cairo_destroy(cr);
    cairo_surface_destroy(origen);
    gst_video_frame_unmap(&frame);
    if (!ok) { cairo_surface_destroy(c.imagen); return FALSE; }
    const char *nombre = portal.tipo == MONITOR ? "Sharing one screen" :
                         portal.tipo == VENTANA ? "Sharing one window" : "Sharing via desktop portal";
    recibir(c, nombre,
            "Private fields cannot be verified. Keep sensitive content out of view. Control unavailable.");
    return TRUE;
}

static gboolean leer(void *datos) {
    (void)datos;
    GstBus *bus = gst_element_get_bus(portal.tubo);
    GstMessage *m = gst_bus_pop_filtered(bus, GST_MESSAGE_ERROR | GST_MESSAGE_EOS);
    gst_object_unref(bus);
    if (m) {
        gst_message_unref(m);
        falla_pantalla("Screen sharing ended.");
        return G_SOURCE_REMOVE;
    }
    GstSample *s = gst_app_sink_try_pull_sample(portal.salida, 0);
    if (s) {
        gboolean ok = cuadro(s);
        gst_sample_unref(s);
        if (!ok) {
            falla_pantalla("Could not read the shared source.");
            return G_SOURCE_REMOVE;
        }
    } else if (!voz.compartiendo && ahora() - portal.inicio > 10000) {
        falla_pantalla("No frames received from the shared source.");
        return G_SOURCE_REMOVE;
    }
    return G_SOURCE_CONTINUE;
}

void portal_ritmo(void) {
    if (!portal.tubo) return;
    if (portal.reloj) g_source_remove(portal.reloj);
    portal.reloj = g_timeout_add(video_grabando() ? 100 : 400, leer, NULL);
}

static void remoto(GObject *obj, GAsyncResult *r, void *dato) {
    g_autoptr(GUnixFDList) fds = NULL;
    g_autoptr(GVariant) v = g_dbus_proxy_call_with_unix_fd_list_finish(G_DBUS_PROXY(obj), &fds, r, NULL);
    if (GPOINTER_TO_UINT(dato) != intento) return;
    gint indice = -1;
    if (v && fds) g_variant_get(v, "(h)", &indice);
    if (indice < 0 || indice >= g_unix_fd_list_get_length(fds) ||
        (portal.fd = g_unix_fd_list_get(fds, indice, NULL)) < 0) {
        falla_pantalla("The portal did not provide access to the selected source.");
        return;
    }
    GError *err = NULL;
    // Cairo necesita píxeles accesibles por CPU. Negociar memoria de sistema
    // antes de convertir, sin exigir que el compositor produzca BGRx.
    portal.tubo = gst_parse_launch("pipewiresrc name=fuente ! video/x-raw ! videoconvert ! video/x-raw,format=BGRx ! "
                                    "appsink name=ventana sync=false max-buffers=1 drop=true wait-on-eos=false", &err);
    if (err || !portal.tubo) {
        g_clear_error(&err);
        falla_pantalla("Install the PipeWire plugin for GStreamer to share your screen.");
        return;
    }
    GstElement *fuente = gst_bin_get_by_name(GST_BIN(portal.tubo), "fuente");
    portal.salida = GST_APP_SINK(gst_bin_get_by_name(GST_BIN(portal.tubo), "ventana"));
    gboolean serial = portal.serie && g_object_class_find_property(G_OBJECT_GET_CLASS(fuente), "target-object");
    g_autofree char *destino = g_strdup_printf("%" G_GUINT64_FORMAT, serial ? portal.serie : portal.nodo);
    g_object_set(fuente, "fd", portal.fd, serial ? "target-object" : "path", destino, NULL);
    // El historial conserva el último cuadro sin pedir copias periódicas.
    if (g_object_class_find_property(G_OBJECT_GET_CLASS(fuente), "on-disconnect"))
        gst_util_set_object_arg(G_OBJECT(fuente), "on-disconnect", "eos");
    gst_object_unref(fuente);
    if (gst_element_set_state(portal.tubo, GST_STATE_PLAYING) == GST_STATE_CHANGE_FAILURE) {
        falla_pantalla("Cannot start the PipeWire video stream.");
        return;
    }
    portal.inicio = ahora();
    portal.eligiendo = FALSE;
    portal_ritmo();
    mostrar();
}

static void cerrada(GDBusConnection *bus, const char *de, const char *ruta, const char *iface, const char *nombre,
                    GVariant *v, void *dato) {
    (void)bus; (void)de; (void)ruta; (void)iface; (void)nombre; (void)v;
    if (GPOINTER_TO_UINT(dato) == intento) falla_pantalla("Screen sharing ended.");
}

static void pedir(guint etapa);

static gboolean validar_fuente(GVariant *resultado) {
    g_autoptr(GVariant) streams = g_variant_lookup_value(resultado, "streams", G_VARIANT_TYPE("a(ua{sv})"));
    if (!streams || g_variant_n_children(streams) != 1) return FALSE;
    g_autoptr(GVariant) propiedades = NULL;
    g_variant_get_child(streams, 0, "(u@a{sv})", &portal.nodo, &propiedades);
    if (!portal.nodo) return FALSE;
    portal.serie = 0;
    g_variant_lookup(propiedades, "pipewire-serial", "t", &portal.serie);
    g_autoptr(GVariant) tipo = g_variant_lookup_value(propiedades, "source_type", NULL);
    if (tipo && !g_variant_is_of_type(tipo, G_VARIANT_TYPE_UINT32)) return FALSE;
    portal.tipo = tipo ? g_variant_get_uint32(tipo) : 0;
    return !tipo || portal.tipo == MONITOR || portal.tipo == VENTANA;
}

static void respuesta(GDBusConnection *bus, const char *de, const char *ruta, const char *iface, const char *nombre,
                      GVariant *v, void *dato) {
    (void)de; (void)iface; (void)nombre;
    if (GPOINTER_TO_UINT(dato) != intento || g_strcmp0(ruta, portal.peticion)) return;
    g_dbus_connection_signal_unsubscribe(bus, portal.respuesta);
    portal.respuesta = 0;
    g_clear_pointer(&portal.peticion, g_free);
    guint codigo;
    g_autoptr(GVariant) resultado = NULL;
    g_variant_get(v, "(u@a{sv})", &codigo, &resultado);
    if (codigo) { falla_pantalla(codigo == 1 ? NULL : "The portal declined screen sharing."); return; }
    if (portal.etapa == CREAR) {
        if (!g_variant_lookup(resultado, "session_handle", "s", &portal.sesion) ||
            !g_variant_is_object_path(portal.sesion)) {
            g_clear_pointer(&portal.sesion, g_free);
            falla_pantalla("Invalid sharing session.");
            return;
        }
        portal.cierre = g_dbus_connection_signal_subscribe(bus, SERVICIO, SESION, "Closed", portal.sesion, NULL,
            G_DBUS_SIGNAL_FLAGS_NONE, cerrada, dato, NULL);
        pedir(ELEGIR);
    } else if (portal.etapa == ELEGIR) pedir(INICIAR);
    else {
        if (!validar_fuente(resultado)) {
            falla_pantalla("Select a single screen or window to share.");
            return;
        }
        g_source_remove(portal.vencimiento);
        portal.vencimiento = 0;
        g_dbus_proxy_call_with_unix_fd_list(portal.proxy, "OpenPipeWireRemote",
            g_variant_new("(oa{sv})", portal.sesion, NULL), G_DBUS_CALL_FLAGS_NONE, 5000, NULL, NULL, remoto, dato);
    }
}

static void solicitado(GObject *obj, GAsyncResult *r, void *dato) {
    g_autoptr(GVariant) v = g_dbus_proxy_call_finish(G_DBUS_PROXY(obj), r, NULL);
    if (GPOINTER_TO_UINT(dato) != intento) return;
    // La señal Response puede adelantarse a la entrega de este resultado.
    if (!v) falla_pantalla("The desktop portal could not start screen sharing.");
}

static guint propiedad(const char *clave) {
    g_autoptr(GVariant) v = g_dbus_proxy_get_cached_property(portal.proxy, clave);
    return v ? g_variant_get_uint32(v) : 0;
}

static void pedir(guint etapa) {
    portal.etapa = etapa;
    g_autofree char *token = g_strdup_printf("t4_%08x_%08x", g_random_int(), g_random_int());
    g_autofree char *emisor = g_strdup(g_dbus_connection_get_unique_name(portal.bus) + 1);
    g_strdelimit(emisor, ".", '_');
    portal.peticion = g_strdup_printf(ESCRITORIO "/request/%s/%s", emisor, token);
    void *dato = GUINT_TO_POINTER(intento);
    portal.respuesta = g_dbus_connection_signal_subscribe(portal.bus, SERVICIO, PETICION, "Response",
        portal.peticion, NULL, G_DBUS_SIGNAL_FLAGS_NONE, respuesta, dato, NULL);
    GVariantBuilder b;
    g_variant_builder_init(&b, G_VARIANT_TYPE_VARDICT);
    g_variant_builder_add(&b, "{sv}", "handle_token", g_variant_new_string(token));
    GVariant *params;
    const char *metodo;
    if (etapa == CREAR) {
        metodo = "CreateSession";
        g_variant_builder_add(&b, "{sv}", "session_handle_token", g_variant_new_string(token));
        params = g_variant_new("(a{sv})", &b);
    } else if (etapa == ELEGIR) {
        metodo = "SelectSources";
        guint tipos = propiedad("AvailableSourceTypes") & (MONITOR | VENTANA);
        g_variant_builder_add(&b, "{sv}", "types", g_variant_new_uint32(tipos));
        g_variant_builder_add(&b, "{sv}", "multiple", g_variant_new_boolean(FALSE));
        if (propiedad("AvailableCursorModes") & 2)
            g_variant_builder_add(&b, "{sv}", "cursor_mode", g_variant_new_uint32(2));
        params = g_variant_new("(oa{sv})", portal.sesion, &b);
    } else {
        metodo = "Start";
        // Una capa no es una ventana elegible. Mantener su superficie
        // mapeada y ocultar solo la barra que usa una ventana normal.
        if (!capa_activa() && gtk_widget_get_visible(voz.barra)) {
            gtk_widget_hide(voz.barra);
            gdk_display_flush(gdk_display_get_default());
            portal.oculta = TRUE;
        }
        params = g_variant_new("(osa{sv})", portal.sesion, "", &b);
    }
    g_dbus_proxy_call(portal.proxy, metodo, params, G_DBUS_CALL_FLAGS_NONE, 5000, NULL, solicitado, dato);
}

static void listo(GObject *obj, GAsyncResult *r, void *dato) {
    (void)obj;
    GDBusProxy *p = g_dbus_proxy_new_for_bus_finish(r, NULL);
    if (GPOINTER_TO_UINT(dato) != intento) { g_clear_object(&p); return; }
    portal.proxy = p;
    if (!p || !(propiedad("AvailableSourceTypes") & (MONITOR | VENTANA))) {
        falla_pantalla("This desktop portal cannot share screens or windows.");
        return;
    }
    portal.bus = g_dbus_proxy_get_connection(p);
    pedir(CREAR);
}

static gboolean vencio(void *d) {
    (void)d;
    portal.vencimiento = 0;
    falla_pantalla("Screen selection timed out.");
    return G_SOURCE_REMOVE;
}

void portal_abrir(void) {
    if (portal.eligiendo || portal.tubo) return;
    portal.eligiendo = TRUE;
    portal.vencimiento = g_timeout_add_seconds(120, vencio, NULL);
    barra_pantalla("Select a screen or window in the desktop portal…", "Do not share passwords or other private information.");
    g_dbus_proxy_new_for_bus(G_BUS_TYPE_SESSION, G_DBUS_PROXY_FLAGS_NONE, NULL, SERVICIO, ESCRITORIO, CAPTURA,
                             NULL, listo, GUINT_TO_POINTER(intento));
}
