// Fixture sin sesión, daemon, permisos, sonido ni ventanas.
#include <gio/gio.h>
#include <assert.h>
#include <string.h>

static GVariant *ultima;
static void llamada(GDBusConnection *c, const gchar *destino, const gchar *ruta, const gchar *interfaz,
                    const gchar *metodo, GVariant *args, const GVariantType *tipo, GDBusCallFlags flags,
                    gint tiempo, GCancellable *cancelar, GAsyncReadyCallback fin, gpointer dato) {
    (void)c; (void)destino; (void)ruta; (void)interfaz; (void)tipo; (void)flags;
    (void)tiempo; (void)cancelar; (void)fin; (void)dato;
    assert(!strcmp(metodo, "Notify") || !strcmp(metodo, "CloseNotification"));
    g_clear_pointer(&ultima, g_variant_unref);
    ultima = g_variant_ref_sink(args);
}
static void contestar(GDBusMethodInvocation *inv, GVariant *r) {
    (void)inv;
    if (r) g_variant_unref(g_variant_ref_sink(r));
}
#define g_dbus_connection_call llamada
#define g_dbus_method_invocation_return_value contestar
#include "avisos-gio.c"

int main(void) {
    g_autoptr(GDBusNodeInfo) n = g_dbus_node_info_new_for_xml(xml, NULL);
    assert(n && g_dbus_node_info_lookup_interface(n, MENU) && g_dbus_node_info_lookup_interface(n, ITEM));
    g_autoptr(GVariant) raiz = g_variant_ref_sink(fila(0));
    assert(g_variant_is_of_type(raiz, G_VARIANT_TYPE("(ia{sv}av)")));
    g_autoptr(GVariant) hijos = g_variant_get_child_value(raiz, 2);
    assert(g_variant_n_children(hijos) == 2);
    for (int i = 1; i <= 2; i++) {
        g_autoptr(GVariant) ev = g_variant_ref_sink(g_variant_new("(isvu)", i, "clicked", g_variant_new_int32(0), 0u));
        recibir(NULL, NULL, NULL, MENU, "Event", ev, NULL, NULL);
        assert(accion == (i == 1 ? T4_ABRIR : T4_SALIR));
    }
    contexto = g_main_context_new();
    bus = (GDBusConnection *)&accion; // La llamada simulada nunca lo desreferencia.
    modo = T4_AVISOS | T4_SONIDO;
    const uint8_t *id = (const uint8_t *)"abc";
    const uint8_t *texto = (const uint8_t *)"Alert";
    t4_aviso(id, 3, texto, 5, texto, 5, 0);
    assert(!ultima);
    con_acciones = TRUE;
    for (int i = 0; i <= 1; i++) {
        t4_aviso(id, 3, texto, 5, texto, 5, i);
        assert(ultima && g_variant_is_of_type(ultima, G_VARIANT_TYPE("(susssasa{sv}i)")));
        g_autoptr(GVariant) pistas = g_variant_get_child_value(ultima, 6);
        gboolean sin_sonido = FALSE;
        assert(g_variant_lookup(pistas, "suppress-sound", "b", &sin_sonido) == !i);
        assert(sin_sonido == !i);
        g_autoptr(GVariant) botones = g_variant_get_child_value(ultima, 5);
        const char *boton;
        g_variant_get_child(botones, 0, "&s", &boton);
        assert(!strcmp(boton, "default"));
        ((Aviso *)avisos->data)->id = 12;
        if (i) {
            g_autoptr(GVariant) clic = g_variant_ref_sink(g_variant_new("(us)", 12u, "default"));
            senal(NULL, NULL, NULL, NULL, "ActionInvoked", clic, NULL);
            uint8_t sale[3];
            assert(t4_toque(sale, sizeof sale) == 3 && !memcmp(sale, id, 3));
            assert(!t4_toque(sale, sizeof sale));
        } else t4_aviso(id, 3, NULL, 0, NULL, 0, 0);
        assert(!avisos && g_variant_is_of_type(ultima, G_VARIANT_TYPE("(u)")));
    }
    g_clear_pointer(&ultima, g_variant_unref);
    g_main_context_unref(contexto);
    return 0;
}
