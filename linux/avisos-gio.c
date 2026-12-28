// Se carga sólo si hay una preferencia activa. Todas las llamadas al bus son
// asíncronas y se despachan en un contexto propio, sin abrir GTK ni otra ventana.
#include <gio/gio.h>
#include <gdk-pixbuf/gdk-pixbuf.h>
#include <dlfcn.h>
#include <unistd.h>
#include "../src/avisos.h"

#define NOTIF "org.freedesktop.Notifications"
#define RUTA "/org/freedesktop/Notifications"
#define ITEM "org.kde.StatusNotifierItem"
#define PANEL "org.kde.StatusNotifierWatcher"
#define MENU "com.canonical.dbusmenu"
#define TIEMPO 1200

static GMainContext *contexto;
static GDBusConnection *bus;
static int modo, accion;
static char *toque;
static gboolean con_acciones, con_marcado, consultando;
static gint64 revisar;
static guint generacion, registro, menu, nombre, generacion_avisos;
static gboolean disponible, registrado, propio;
static GVariant *imagen;
static char servicio[96];

static void llamar(const char *destino, const char *ruta, const char *interfaz, const char *metodo,
                   GVariant *args, const char *respuesta, GAsyncReadyCallback fin, gpointer dato) {
    g_dbus_connection_call(bus, destino, ruta, interfaz, metodo, args, G_VARIANT_TYPE(respuesta),
        G_DBUS_CALL_FLAGS_NO_AUTO_START, TIEMPO, NULL, fin, dato);
}

// Guardar la asociación sólo en memoria. Si Blood retira un aviso antes de
// recibir el número del demonio, cerrarlo en cuanto llegue la respuesta.
typedef struct { guint id, generacion; char *clave; } Aviso;
static GSList *avisos;

static void retirar(Aviso *a, gboolean cerrar) {
    avisos = g_slist_remove(avisos, a);
    if (cerrar && a->id)
        llamar(NOTIF, RUTA, NOTIF, "CloseNotification", g_variant_new("(u)", a->id), "()", NULL, NULL);
    g_clear_pointer(&a->clave, g_free);
    if (a->id) g_free(a);
}

static void publicado(GObject *obj, GAsyncResult *res, gpointer dato) {
    Aviso *a = dato;
    g_autoptr(GVariant) v = g_dbus_connection_call_finish(G_DBUS_CONNECTION(obj), res, NULL);
    if (v) g_variant_get(v, "(u)", &a->id);
    if (!a->id) { retirar(a, FALSE); g_free(a); }
    else if (!a->clave) retirar(a, bus && a->generacion == generacion_avisos);
}

static void senal(GDBusConnection *c, const char *origen, const char *ruta, const char *interfaz,
                  const char *evento, GVariant *args, gpointer dato) {
    (void)c; (void)origen; (void)ruta; (void)interfaz; (void)dato;
    guint id;
    const char *op = NULL;
    if (g_str_equal(evento, "ActionInvoked") && g_variant_is_of_type(args, G_VARIANT_TYPE("(us)")))
        g_variant_get(args, "(u&s)", &id, &op);
    else if (g_str_equal(evento, "NotificationClosed") && g_variant_is_of_type(args, G_VARIANT_TYPE("(uu)")))
        g_variant_get_child(args, 0, "u", &id);
    else return;
    if (!id) return;
    for (GSList *l = avisos; l; l = l->next) {
        Aviso *a = l->data;
        if (a->id != id) continue;
        if (!op) retirar(a, FALSE);
        else if (g_str_equal(op, "default") && (modo & T4_AVISOS)) {
            g_free(toque);
            toque = g_strdup(a->clave);
            retirar(a, TRUE);
        }
        return;
    }
}

static void capacidades(GObject *obj, GAsyncResult *res, gpointer dato) {
    g_autoptr(GVariant) v = g_dbus_connection_call_finish(G_DBUS_CONNECTION(obj), res, NULL);
    if (GPOINTER_TO_UINT(dato) != generacion_avisos || !v || !(modo & T4_AVISOS)) return;
    g_autoptr(GVariant) lista = g_variant_get_child_value(v, 0);
    GVariantIter it;
    const char *s;
    g_variant_iter_init(&it, lista);
    while (g_variant_iter_loop(&it, "&s", &s)) {
        if (g_str_equal(s, "actions")) con_acciones = TRUE;
        if (g_str_equal(s, "body-markup")) con_marcado = TRUE;
    }
}

// Sonido sin notificación. libcanberra es opcional y usa el tema del escritorio.
static void sonar(void) {
    static void *lib, *audio;
    static int (*crear)(void **);
    static int (*reproducir)(void *, uint32_t, ...);
    if (!lib) {
        lib = dlopen("libcanberra.so.0", RTLD_NOW | RTLD_LOCAL);
        if (!lib) return;
        crear = dlsym(lib, "ca_context_create");
        reproducir = dlsym(lib, "ca_context_play");
    }
    if (!crear || !reproducir || (!audio && crear(&audio) < 0)) return;
    reproducir(audio, 1, "event.id", "message", "application.name", "T4", NULL);
}

void t4_aviso(const uint8_t *clave, uint64_t n, const uint8_t *titulo, uint64_t ancho, const uint8_t *texto, uint64_t largo, int32_t sonido) {
    if (!n) { if (sonido && (modo & T4_SONIDO)) sonar(); return; }
    if (!bus || n > 128) return;
    g_autofree char *id = g_strndup((const char *)clave, n);
    if (!ancho) {
        for (GSList *l = avisos; l; l = l->next) {
            Aviso *a = l->data;
            if (g_str_equal(a->clave, id)) { retirar(a, TRUE); break; }
        }
        return;
    }
    if (!con_acciones || !(modo & T4_AVISOS)) return;
    g_autofree char *cabeza = g_strndup((const char *)titulo, ancho);
    // El título de un hilo puede traer < o &.
    g_autofree char *cuerpo = con_marcado ? g_markup_escape_text((const char *)texto, (gssize)largo) : g_strndup((const char *)texto, largo);
    const char *acciones[] = { "default", "Open T4", NULL };
    GVariantBuilder pistas;
    g_variant_builder_init(&pistas, G_VARIANT_TYPE_VARDICT);
    if (sonido && (modo & T4_SONIDO))
        g_variant_builder_add(&pistas, "{sv}", "sound-name", g_variant_new_string("message"));
    else g_variant_builder_add(&pistas, "{sv}", "suppress-sound", g_variant_new_boolean(TRUE));
    Aviso *a = g_new0(Aviso, 1);
    a->generacion = generacion_avisos;
    a->clave = g_steal_pointer(&id);
    avisos = g_slist_prepend(avisos, a);
    g_main_context_push_thread_default(contexto);
    llamar(NOTIF, RUTA, NOTIF, "Notify", g_variant_new("(susss^asa{sv}i)", "T4", 0u, "t4", cabeza,
        cuerpo, acciones, &pistas, -1), "(u)", publicado, a);
    g_main_context_pop_thread_default(contexto);
}

uint64_t t4_toque(uint8_t *sale, uint64_t espacio) {
    size_t n = toque ? strlen(toque) : 0;
    if (n > espacio) n = 0;
    if (n) memcpy(sale, toque, n);
    g_clear_pointer(&toque, g_free);
    return n;
}

// StatusNotifierItem y su menú estático. El panel obtiene los píxeles incluso
// en una copia portátil que todavía no tiene entrada en el lanzador.
static const char xml[] =
    "<node><interface name='" ITEM "'>"
    "<property name='Category' type='s' access='read'/><property name='Id' type='s' access='read'/>"
    "<property name='Title' type='s' access='read'/><property name='Status' type='s' access='read'/>"
    "<property name='IconName' type='s' access='read'/><property name='IconPixmap' type='a(iiay)' access='read'/>"
    "<property name='ItemIsMenu' type='b' access='read'/><property name='Menu' type='o' access='read'/>"
    "<method name='Activate'><arg type='i'/><arg type='i'/></method>"
    "<method name='ContextMenu'><arg type='i'/><arg type='i'/></method></interface>"
    "<interface name='" MENU "'>"
    "<property name='Version' type='u' access='read'/><property name='Status' type='s' access='read'/>"
    "<method name='GetLayout'><arg type='i'/><arg type='i'/><arg type='as'/>"
    "<arg type='u' direction='out'/><arg type='(ia{sv}av)' direction='out'/></method>"
    "<method name='AboutToShow'><arg type='i'/><arg type='b' direction='out'/></method>"
    "<method name='Event'><arg type='i'/><arg type='s'/><arg type='v'/><arg type='u'/></method>"
    "</interface></node>";

static GVariant *propiedad(GDBusConnection *c, const char *de, const char *ruta, const char *interfaz,
                           const char *clave, GError **error, gpointer dato) {
    (void)c; (void)de; (void)ruta; (void)error; (void)dato;
    if (g_str_equal(interfaz, MENU))
        return g_str_equal(clave, "Version") ? g_variant_new_uint32(3) : g_variant_new_string("normal");
    if (g_str_equal(clave, "Category")) return g_variant_new_string("ApplicationStatus");
    if (g_str_equal(clave, "Status")) return g_variant_new_string("Active");
    if (g_str_equal(clave, "ItemIsMenu")) return g_variant_new_boolean(FALSE);
    if (g_str_equal(clave, "Menu")) return g_variant_new_object_path("/Menu");
    if (g_str_equal(clave, "IconPixmap")) return g_variant_ref(imagen);
    if (g_str_equal(clave, "IconName")) return g_variant_new_string("");
    return g_variant_new_string("T4");
}

static GVariant *fila(int id) {
    GVariantBuilder props, hijos;
    g_variant_builder_init(&props, G_VARIANT_TYPE_VARDICT);
    g_variant_builder_init(&hijos, G_VARIANT_TYPE("av"));
    if (!id) {
        g_variant_builder_add(&props, "{sv}", "children-display", g_variant_new_string("submenu"));
        for (int i = 1; i <= 2; i++) g_variant_builder_add(&hijos, "v", fila(i));
    } else g_variant_builder_add(&props, "{sv}", "label", g_variant_new_string(id == 1 ? "Open T4" : "Quit T4"));
    return g_variant_new("(ia{sv}av)", id, &props, &hijos);
}

static void recibir(GDBusConnection *c, const char *de, const char *ruta, const char *interfaz,
                    const char *metodo, GVariant *args, GDBusMethodInvocation *inv, gpointer dato) {
    (void)c; (void)de; (void)ruta; (void)interfaz; (void)dato;
    GVariant *r = NULL;
    if (g_str_equal(metodo, "GetLayout")) {
        int id;
        g_variant_get_child(args, 0, "i", &id);
        r = g_variant_new("(u@(ia{sv}av))", 1u, fila(id));
    } else if (g_str_equal(metodo, "AboutToShow")) r = g_variant_new("(b)", FALSE);
    else if (g_str_equal(metodo, "Event")) {
        int id;
        const char *evento;
        g_variant_get_child(args, 0, "i", &id);
        g_variant_get_child(args, 1, "&s", &evento);
        if (g_str_equal(evento, "clicked") && (id == 1 || id == 2)) accion = id == 1 ? T4_ABRIR : T4_SALIR;
    } else accion = T4_ABRIR;
    g_dbus_method_invocation_return_value(inv, r);
}

static GVariant *icono(void) {
    g_autofree char *exe = g_file_read_link("/proc/self/exe", NULL);
    if (!exe) return NULL;
    g_autofree char *dir = g_path_get_dirname(exe);
    g_autofree char *ruta = g_build_filename(dir, "t4.png", NULL);
    g_autoptr(GdkPixbuf) p = gdk_pixbuf_new_from_file_at_scale(ruta, 24, 24, FALSE, NULL);
    if (!p || gdk_pixbuf_get_width(p) != 24 || gdk_pixbuf_get_height(p) != 24) return NULL;
    guint8 argb[24 * 24 * 4];
    int canales = gdk_pixbuf_get_n_channels(p);
    for (int y = 0; y < 24; y++) {
        const guint8 *src = gdk_pixbuf_read_pixels(p) + y * gdk_pixbuf_get_rowstride(p);
        for (int x = 0; x < 24; x++, src += canales) {
            guint8 *dest = argb + (y * 24 + x) * 4;
            dest[0] = canales == 4 ? src[3] : 255;
            memcpy(dest + 1, src, 3);
        }
    }
    GVariant *datos = g_variant_new_fixed_array(G_VARIANT_TYPE_BYTE, argb, sizeof argb, 1);
    GVariant *par = g_variant_new("(ii@ay)", 24, 24, datos);
    return g_variant_ref_sink(g_variant_new_array(G_VARIANT_TYPE("(iiay)"), &par, 1));
}

static void inscripto(GObject *obj, GAsyncResult *res, gpointer dato) {
    g_autoptr(GVariant) v = g_dbus_connection_call_finish(G_DBUS_CONNECTION(obj), res, NULL);
    if (GPOINTER_TO_UINT(dato) != generacion) return;
    consultando = FALSE;
    registrado = disponible = v != NULL && propio;
}

// Puede haber un watcher sin nadie que muestre los iconos. Comprobar las
// dos cosas y volver a consultar para detectar la pérdida del panel.
static void hay_panel(GObject *obj, GAsyncResult *res, gpointer dato) {
    g_autoptr(GVariant) v = g_dbus_connection_call_finish(G_DBUS_CONNECTION(obj), res, NULL);
    if (GPOINTER_TO_UINT(dato) != generacion) return;
    g_autoptr(GVariant) valor = NULL;
    if (v) g_variant_get(v, "(v)", &valor);
    gboolean hay = propio && valor && g_variant_is_of_type(valor, G_VARIANT_TYPE_BOOLEAN) && g_variant_get_boolean(valor);
    if (hay && !registrado) {
        llamar(PANEL, "/StatusNotifierWatcher", PANEL, "RegisterStatusNotifierItem",
               g_variant_new("(s)", servicio), "()", inscripto, dato);
        return;
    }
    consultando = FALSE;
    if (!hay) registrado = disponible = FALSE;
}

static void adquirido(GDBusConnection *c, const char *n, gpointer dato) {
    (void)c; (void)n; (void)dato;
    propio = TRUE;
    revisar = 0;
}

static void perdido(GDBusConnection *c, const char *n, gpointer dato) {
    (void)c; (void)n; (void)dato;
    propio = registrado = disponible = FALSE;
}

static void quitar(void) {
    generacion++;
    propio = registrado = disponible = consultando = FALSE;
    if (nombre) g_bus_unown_name(nombre);
    if (registro) g_dbus_connection_unregister_object(bus, registro);
    if (menu) g_dbus_connection_unregister_object(bus, menu);
    registro = menu = nombre = 0;
    g_clear_pointer(&imagen, g_variant_unref);
}

static void preparar(void) {
    static const GDBusInterfaceVTable tabla = { .method_call = recibir, .get_property = propiedad };
    g_autoptr(GDBusNodeInfo) nodo = g_dbus_node_info_new_for_xml(xml, NULL);
    if (!nodo || !(imagen = icono())) return;
    registro = g_dbus_connection_register_object(bus, "/StatusNotifierItem", nodo->interfaces[0], &tabla, NULL, NULL, NULL);
    menu = g_dbus_connection_register_object(bus, "/Menu", nodo->interfaces[1], &tabla, NULL, NULL, NULL);
    if (!registro || !menu) { quitar(); return; }
    g_snprintf(servicio, sizeof servicio, ITEM "-%d-1", (int)getpid());
    nombre = g_bus_own_name_on_connection(bus, servicio, G_BUS_NAME_OWNER_FLAGS_DO_NOT_QUEUE,
                                        adquirido, perdido, NULL, NULL);
}

static guint observar, notificaciones, demonio;
static gboolean conectando;
static void servidor_de_avisos(GDBusConnection *c, const char *n, const char *dueno, gpointer dato) {
    (void)n; (void)dato;
    notificaciones = g_dbus_connection_signal_subscribe(c, dueno, NOTIF, NULL, RUTA, NULL,
        G_DBUS_SIGNAL_FLAGS_NONE, senal, NULL, NULL);
    llamar(NOTIF, RUTA, NOTIF, "GetCapabilities", NULL, "(as)", capacidades, GUINT_TO_POINTER(generacion_avisos));
}

static void sin_servidor(GDBusConnection *c, const char *n, gpointer dato) {
    (void)n; (void)dato;
    // Los números que entrega un daemon no identifican sus avisos después de un reinicio.
    generacion_avisos++;
    if (notificaciones) g_dbus_connection_signal_unsubscribe(c, notificaciones);
    notificaciones = 0;
    con_acciones = con_marcado = FALSE;
    while (avisos) retirar(avisos->data, FALSE);
}

static void panel_cambio(GDBusConnection *c, const char *n, gpointer dato) {
    (void)c; (void)n; (void)dato;
    generacion++;
    disponible = registrado = consultando = FALSE;
    revisar = 0;
}

static void conectado(GObject *obj, GAsyncResult *res, gpointer dato) {
    (void)obj; (void)dato;
    conectando = FALSE;
    bus = g_bus_get_finish(res, NULL);
    if (!bus) return;
    g_dbus_connection_set_exit_on_close(bus, FALSE);
    observar = g_bus_watch_name_on_connection(bus, PANEL, G_BUS_NAME_WATCHER_FLAGS_NONE,
        NULL, panel_cambio, NULL, NULL);
    revisar = 0;
}

static void desconectar(void) {
    quitar();
    if (observar) g_bus_unwatch_name(observar);
    if (demonio) g_bus_unwatch_name(demonio);
    observar = demonio = 0;
    sin_servidor(bus, NULL, NULL);
    g_clear_object(&bus);
}

int32_t t4_estado(int32_t nuevo) {
    if (!contexto) contexto = g_main_context_new();
    g_main_context_push_thread_default(contexto);
    if (nuevo != modo) revisar = 0;
    modo = nuevo == T4_FIN ? 0 : nuevo;
    for (int i = 0; i < 16 && g_main_context_iteration(contexto, FALSE); i++) {}
    if (bus && g_dbus_connection_is_closed(bus)) desconectar();
    if (demonio && !(modo & T4_AVISOS)) {
        while (avisos) retirar(avisos->data, TRUE);
        g_bus_unwatch_name(demonio);
        demonio = 0;
        if (notificaciones) g_dbus_connection_signal_unsubscribe(bus, notificaciones);
        notificaciones = 0;
        con_acciones = con_marcado = FALSE;
    }
    if (bus && nuevo == T4_FIN) desconectar();
    if (nombre && !(modo & T4_BANDEJA)) quitar();
    if (!(modo & T4_AVISOS)) g_clear_pointer(&toque, g_free);
    gint64 ahora = g_get_monotonic_time();
    if ((modo & (T4_BANDEJA | T4_AVISOS)) && ahora >= revisar) {
        revisar = ahora + 2 * G_TIME_SPAN_SECOND;
        if (!bus && !conectando) {
            conectando = TRUE;
            g_bus_get(G_BUS_TYPE_SESSION, NULL, conectado, NULL);
        }
        if (bus && (modo & T4_BANDEJA)) {
            if (!nombre) preparar();
            if (propio && !consultando) {
                consultando = TRUE;
                llamar(PANEL, "/StatusNotifierWatcher", "org.freedesktop.DBus.Properties", "Get",
                    g_variant_new("(ss)", PANEL, "IsStatusNotifierHostRegistered"), "(v)", hay_panel, GUINT_TO_POINTER(generacion));
            }
        }
        if (bus && (modo & T4_AVISOS) && !demonio)
            demonio = g_bus_watch_name_on_connection(bus, NOTIF, G_BUS_NAME_WATCHER_FLAGS_AUTO_START,
                servidor_de_avisos, sin_servidor, NULL, NULL);
    }
    int estado = accion | (disponible ? T4_ICONO : 0) | (toque ? T4_TOQUE : 0) |
        ((modo & T4_AVISOS) && !con_acciones ? T4_SIN_AVISOS : 0);
    accion = 0;
    g_main_context_pop_thread_default(contexto);
    return estado;
}
