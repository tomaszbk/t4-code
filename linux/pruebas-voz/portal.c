#include "prueba.h"
#include "../voz/portal.c"

static gboolean probar(unsigned tipo, int cantidad, guint nodo) {
    GVariantBuilder b, lista;
    g_variant_builder_init(&lista, G_VARIANT_TYPE("a(ua{sv})"));
    for (int i = 0; i < cantidad; i++) {
        g_variant_builder_init(&b, G_VARIANT_TYPE_VARDICT);
        if (tipo) g_variant_builder_add(&b, "{sv}", "source_type", g_variant_new_uint32(tipo));
        g_variant_builder_add(&lista, "(ua{sv})", nodo, &b);
    }
    g_variant_builder_init(&b, G_VARIANT_TYPE_VARDICT);
    g_variant_builder_add(&b, "{sv}", "streams", g_variant_builder_end(&lista));
    g_autoptr(GVariant) v = g_variant_ref_sink(g_variant_builder_end(&b));
    return validar_fuente(v);
}

void probar_portal(void) {
    assert(probar(1, 1, 123) && probar(2, 1, 123) && probar(0, 1, 123));
    assert(!probar(4, 1, 123) && !probar(2, 2, 123) && !probar(0, 1, 0));
    assert(probar(1, 1, 123));
    GstBuffer *b = gst_buffer_new_allocate(NULL, 64 * 32 * 4, NULL);
    gst_buffer_memset(b, 0, 0x40, gst_buffer_get_size(b));
    GstVideoCropMeta *recorte = gst_buffer_add_video_crop_meta(b);
    recorte->x = 4; recorte->y = 4;
    recorte->width = 48; recorte->height = 24;
    GstCaps *caps = gst_caps_from_string("video/x-raw,format=BGRx,width=64,height=32,framerate=1/1");
    GstSample *s = gst_sample_new(b, caps, NULL, NULL);
    assert(cuadro(s));
    gst_sample_unref(s);
    gst_caps_unref(caps);
    gst_buffer_unref(b);
    leer_evento("pantalla");
    // KWin no vuelve a entregar nada mientras no cambien los píxeles.
    pulsar_video();
    procesar(1050);
    pulsar_video();
    comprobar_video(1000);
    assert(voz.compartiendo && !voz.fin);
    foto("ff-portal", ahora());
    assert(!json_object_object_get(leer_evento("foto"), "ruta"));
    // Diez segundos sin cambios ni keepalive. La misma imagen puede
    // acompañar dos frases separadas, pero no dos palabras consecutivas.
    int64_t inicio = ahora();
    voz.inicio -= 10000;
    foto("quieta", inicio + 10000);
    assert(json_object_object_get(leer_evento("foto"), "ruta"));
    foto("repetida", inicio + 9900);
    assert(!json_object_object_get(leer_evento("foto"), "ruta"));
    foto("otra-frase", inicio + 5000);
    assert(json_object_object_get(leer_evento("foto"), "ruta"));
    foto("", ahora());
    json_object *foto_manual = leer_evento("foto");
    assert(json_object_object_get(foto_manual, "ruta"));
    assert(json_object_get_int(json_object_object_get(foto_manual, "ancho")) == 48);
    assert(json_object_get_int(json_object_object_get(foto_manual, "alto")) == 24);
    voz.inicio -= 10000;
    dejar_pantalla(TRUE);
    leer_evento("pantalla");
    foto("ultima", inicio + 19000);
    assert(json_object_object_get(leer_evento("foto"), "ruta"));
    foto("fuera", ahora() + 1);
    assert(!json_object_object_get(leer_evento("foto"), "ruta"));
    dejar_pantalla(FALSE);
    puts("OK · portal, pantalla o ventana, cuadro estático, duplicados y límites");
}

// Portal efímero en un bus sin servicios activables. Intenta devolver un
// tipo no solicitado. No debe abrirse PipeWire.
static const char xml[] =
    "<node><interface name='" CAPTURA "'>"
    "<property name='AvailableSourceTypes' type='u' access='read'/>"
    "<property name='AvailableCursorModes' type='u' access='read'/>"
    "<method name='CreateSession'><arg type='a{sv}'/><arg type='o' direction='out'/></method>"
    "<method name='SelectSources'><arg type='o'/><arg type='a{sv}'/><arg type='o' direction='out'/></method>"
    "<method name='Start'><arg type='o'/><arg type='s'/><arg type='a{sv}'/><arg type='o' direction='out'/></method>"
    "</interface><interface name='" SESION "'><method name='Close'/></interface></node>";
static int llamadas;
static guint disponibles;
static gboolean cierre_solicitado;
static GVariant *valor(GDBusConnection *c, const char *de, const char *ruta, const char *iface, const char *clave,
                       GError **err, void *datos) {
    (void)c; (void)de; (void)ruta; (void)iface; (void)err; (void)datos;
    return g_variant_new_uint32(!strcmp(clave, "AvailableSourceTypes") ? disponibles : 3);
}

static void metodo(GDBusConnection *c, const char *de, const char *ruta, const char *iface, const char *nombre,
                   GVariant *v, GDBusMethodInvocation *inv, void *datos) {
    (void)ruta; (void)iface; (void)datos;
    if (!strcmp(nombre, "Close")) {
        cierre_solicitado = TRUE;
        g_dbus_method_invocation_return_value(inv, NULL);
        return;
    }
    const char *token;
    g_autoptr(GVariant) opciones = g_variant_get_child_value(v, g_variant_n_children(v) - 1);
    assert(g_variant_lookup(opciones, "handle_token", "&s", &token));
    g_autofree char *emisor = g_strdup(de + 1);
    g_strdelimit(emisor, ".", '_');
    g_autofree char *obj = g_strdup_printf(ESCRITORIO "/request/%s/%s", emisor, token);
    GVariantBuilder b;
    g_variant_builder_init(&b, G_VARIANT_TYPE_VARDICT);
    if (!strcmp(nombre, "CreateSession")) {
        assert(llamadas++ == 0);
        g_variant_builder_add(&b, "{sv}", "session_handle", g_variant_new_string("/prueba"));
    } else if (!strcmp(nombre, "SelectSources")) {
        assert(llamadas++ == 1);
        guint tipos, cursor;
        gboolean varias;
        assert(g_variant_lookup(opciones, "types", "u", &tipos) && tipos == (disponibles & 3));
        assert(g_variant_lookup(opciones, "multiple", "b", &varias) && !varias);
        assert(g_variant_lookup(opciones, "cursor_mode", "u", &cursor) && cursor == 2);
    } else {
        assert(!strcmp(nombre, "Start") && llamadas++ == 2 && gtk_widget_get_visible(voz.barra) == capa_activa());
        GVariantBuilder lista, props;
        g_variant_builder_init(&lista, G_VARIANT_TYPE("a(ua{sv})"));
        g_variant_builder_init(&props, G_VARIANT_TYPE_VARDICT);
        g_variant_builder_add(&props, "{sv}", "source_type", g_variant_new_uint32(4));
        g_variant_builder_add(&lista, "(ua{sv})", 99u, &props);
        g_variant_builder_add(&b, "{sv}", "streams", g_variant_builder_end(&lista));
    }
    g_dbus_method_invocation_return_value(inv, g_variant_new("(o)", obj));
    assert(g_dbus_connection_emit_signal(c, de, obj, PETICION, "Response", g_variant_new("(ua{sv})", 0u, &b), NULL));
}

void probar_dbus(void) {
    assert(!g_strcmp0(g_getenv("T4_BUS_AISLADO"), "1"));
    g_autoptr(GDBusConnection) c = g_bus_get_sync(G_BUS_TYPE_SESSION, NULL, NULL);
    assert(c);
    g_autoptr(GVariant) res = g_dbus_connection_call_sync(c, "org.freedesktop.DBus", "/org/freedesktop/DBus",
        "org.freedesktop.DBus", "RequestName", g_variant_new("(su)", SERVICIO, 4u), G_VARIANT_TYPE("(u)"),
        G_DBUS_CALL_FLAGS_NONE, 3000, NULL, NULL);
    guint codigo;
    assert(res);
    g_variant_get(res, "(u)", &codigo);
    assert(codigo == 1);
    g_autoptr(GDBusNodeInfo) info = g_dbus_node_info_new_for_xml(xml, NULL);
    GDBusInterfaceVTable vt = {.method_call = metodo, .get_property = valor};
    guint id = g_dbus_connection_register_object(c, ESCRITORIO, info->interfaces[0], &vt, NULL, NULL, NULL);
    guint cierre = g_dbus_connection_register_object(c, "/prueba", info->interfaces[1], &vt, NULL, NULL, NULL);
    assert(id && cierre);
    const guint tipos[] = {1, 2, 7};
    for (unsigned k = 0; k < G_N_ELEMENTS(tipos); k++) {
        disponibles = tipos[k];
        llamadas = 0;
        cierre_solicitado = FALSE;
        simular_capa(disponibles == 7);
        portal_abrir();
        for (int i = 0; i < 150 && portal.eligiendo; i++) procesar(20);
        assert(llamadas == 3 && !portal.eligiendo && !portal.tubo && !voz.compartiendo && gtk_widget_get_visible(voz.barra));
        leer_evento("error");
        for (int i = 0; i < 20 && !cierre_solicitado; i++) procesar(10);
        assert(cierre_solicitado);
        simular_capa(FALSE);
    }
    g_dbus_connection_unregister_object(c, cierre);
    g_dbus_connection_unregister_object(c, id);
    puts("OK · negociación ScreenCast sobre D-Bus privado sin servicios del escritorio");
}
