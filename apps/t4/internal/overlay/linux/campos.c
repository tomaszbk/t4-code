// Revisar roles y atributos de accesibilidad, sin leer el contenido de los
// campos. Un árbol incompleto, inaccesible o ambiguo no habilita el control.
#include "voz.h"
#include <atspi/atspi.h>

typedef struct {
    Cliente cliente;
    Resultado responder;
    void *datos;
    int nodos;
    gint64 plazo;
} Revision;

// Algunas versiones de AT-SPI marcan la biblioteca como iniciada aunque no
// haya bus. Pedirles el escritorio en ese estado aborta el proceso de GTK.
static gboolean inicio, acceso;

static gboolean privado(AtspiAccessible *a) {
    GHashTable *attrs = atspi_accessible_get_attributes(a, NULL);
    if (!attrs) return FALSE;
    gboolean si = FALSE;
    const char *claves[] = {"text-input-type", "input-type", "type", "autocomplete", "html-autocomplete"};
    for (size_t i = 0; i < G_N_ELEMENTS(claves); i++) {
        const char *v = g_hash_table_lookup(attrs, claves[i]);
        if (v && (strstr(v, "password") || strstr(v, "one-time-code") || strstr(v, "cc-") || strstr(v, "credit-card")))
            si = TRUE;
    }
    g_hash_table_unref(attrs);
    return si;
}

// GTK publica una ventana auxiliar de 1×1 en la esquina "sin posición"
// de AT-SPI. Sólo omitir esa hoja no dibujada. Un rol desconocido visible,
// editable o con hijos sigue impidiendo la captura para controlar.
static gboolean auxiliar_oculto(AtspiAccessible *a) {
    g_autoptr(GError) error = NULL;
    if (atspi_accessible_get_child_count(a, &error) != 0 || error) return FALSE;
    AtspiStateSet *estados = atspi_accessible_get_state_set(a);
    if (!estados) return FALSE;
    gboolean oculto = !atspi_state_set_contains(estados, ATSPI_STATE_VISIBLE) &&
        !atspi_state_set_contains(estados, ATSPI_STATE_SHOWING) &&
        !atspi_state_set_contains(estados, ATSPI_STATE_EDITABLE) &&
        !atspi_state_set_contains(estados, ATSPI_STATE_FOCUSED) &&
        !atspi_state_set_contains(estados, ATSPI_STATE_DEFUNCT);
    g_object_unref(estados);
    if (!oculto) return FALSE;
    AtspiComponent *componente = atspi_accessible_get_component_iface(a);
    if (!componente) return FALSE;
    AtspiRect *rect = atspi_component_get_extents(componente, ATSPI_COORD_TYPE_SCREEN, &error);
    g_object_unref(componente);
    gboolean auxiliar = !error && rect && rect->x == G_MININT && rect->y == G_MININT &&
        rect->width == 1 && rect->height == 1;
    g_free(rect);
    return auxiliar;
}

static Campos inspeccionar(Revision *r, AtspiAccessible *a, int nivel) {
    if (++r->nodos > 1500 || nivel > 60 || g_get_monotonic_time() > r->plazo) return INCIERTO;
    AtspiRole rol = atspi_accessible_get_role(a, NULL);
    if (rol == ATSPI_ROLE_PASSWORD_TEXT) return SENSIBLE;
    if (rol == ATSPI_ROLE_INVALID) return INCIERTO;
    if (rol == ATSPI_ROLE_UNKNOWN) return nivel == 1 && auxiliar_oculto(a) ? VERIFICADO : INCIERTO;
    if ((rol == ATSPI_ROLE_ENTRY || rol == ATSPI_ROLE_TEXT || rol == ATSPI_ROLE_SPIN_BUTTON) && privado(a))
        return SENSIBLE;
    int n = atspi_accessible_get_child_count(a, NULL);
    if (n < 0 || n > 1500 || (!nivel && !n)) return INCIERTO;
    Campos estado = VERIFICADO;
    for (int i = 0; i < n; i++) {
        if (g_get_monotonic_time() > r->plazo) return INCIERTO;
        AtspiAccessible *hijo = atspi_accessible_get_child_at_index(a, i, NULL);
        if (!hijo) { estado = INCIERTO; continue; }
        Campos c = inspeccionar(r, hijo, nivel + 1);
        g_object_unref(hijo);
        if (c == SENSIBLE) return SENSIBLE;
        if (c == INCIERTO) estado = INCIERTO;
    }
    return estado;
}

static gboolean coincide(Cliente c, AtspiAccessible *a) {
    AtspiComponent *componente = atspi_accessible_get_component_iface(a);
    if (!componente) return FALSE;
    AtspiRect *rect = atspi_component_get_extents(componente, ATSPI_COORD_TYPE_SCREEN, NULL);
    g_object_unref(componente);
    if (!rect) return FALSE;
    gboolean si = (c.x == rect->x && c.y == rect->y && c.ancho == rect->width && c.alto == rect->height) ||
        (c.marco.x == rect->x && c.marco.y == rect->y && c.marco.ancho == rect->width && c.marco.alto == rect->height);
    g_free(rect);
    return si;
}

static Campos buscar(Revision *r) {
    if (!r->cliente.pid) return INCIERTO;
    AtspiAccessible *escritorio = atspi_get_desktop(0);
    if (!escritorio) return INCIERTO;
    r->plazo = g_get_monotonic_time() + 350000;
    AtspiAccessible *encontrada = NULL;
    int n = atspi_accessible_get_child_count(escritorio, NULL);
    for (int i = 0; i < n && i < 256 && g_get_monotonic_time() <= r->plazo; i++) {
        AtspiAccessible *app = atspi_accessible_get_child_at_index(escritorio, i, NULL);
        if (!app) continue;
        if (atspi_accessible_get_process_id(app, NULL) == r->cliente.pid) {
            int m = atspi_accessible_get_child_count(app, NULL);
            for (int k = 0; k < m && k < 128; k++) {
                AtspiAccessible *v = atspi_accessible_get_child_at_index(app, k, NULL);
                if (!v) continue;
                if (coincide(r->cliente, v)) {
                    if (encontrada) {
                        g_object_unref(v);
                        g_clear_object(&encontrada);
                        break;
                    }
                    encontrada = v;
                } else g_object_unref(v);
            }
            g_object_unref(app);
            break;
        }
        g_object_unref(app);
    }
    g_object_unref(escritorio);
    if (!encontrada) return INCIERTO;
    atspi_accessible_clear_cache(encontrada);
    Campos c = inspeccionar(r, encontrada, 0);
    g_object_unref(encontrada);
    return c;
}

static gboolean verificar(void *dato) {
    Revision *r = dato;
    // libatspi y el puente de GTK usan el mismo bus. Pasar sus fuentes a otro
    // contexto mientras GTK recibe eventos puede liberar una fuente en uso.
    // La barra ya está aislada en un proceso, con plazos por consulta y árbol.
    if (!inicio) {
        inicio = TRUE;
        if (atspi_get_a11y_bus()) {
            atspi_set_timeout(60, 150);
            acceso = atspi_is_initialized() || atspi_init() == 0;
        }
    }
    Campos estado = acceso && atspi_is_initialized() && atspi_get_a11y_bus() ? buscar(r) : INCIERTO;
    r->responder(estado, r->datos);
    g_free(r);
    return G_SOURCE_REMOVE;
}

void revisar_campos(Cliente cliente, Resultado resultado, void *datos) {
    Revision *r = g_new0(Revision, 1);
    r->cliente = cliente;
    r->responder = resultado;
    r->datos = datos;
    g_idle_add(verificar, r);
}
