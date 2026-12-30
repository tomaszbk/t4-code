// clang -std=c23 -Wall -Wextra -Werror -fsanitize=address,undefined linux/pruebas-soltar.c -o build/pruebas-soltar && build/pruebas-soltar
// Suelta archivos sobre la ventana sin escritorio: Wayland, XCB y las funciones de Blood son las de acá abajo.
#define _GNU_SOURCE
#include <dlfcn.h>
#define dlsym(donde, nombre) buscar(nombre)
static void *buscar(const char *nombre);
#include "ventana.c"
#include <assert.h>
#include <stdarg.h>
#include <stdio.h>

// --- Wayland ---
struct wl_proxy { const char *clase; };
const struct wl_interface wl_data_offer_interface = { .name = "wl_data_offer" };
static const char *aceptado = "nada";
static int pedido = -1, salidas, entradas;

const char *wl_proxy_get_class(struct wl_proxy *p) { return p->clase; }
uint32_t wl_proxy_get_version(struct wl_proxy *p) { (void)p; return 2; }
struct wl_proxy *wl_proxy_marshal_flags(struct wl_proxy *p, uint32_t que, const struct wl_interface *i, uint32_t v, uint32_t f, ...) {
    (void)p, (void)i, (void)v, (void)f;
    va_list a;
    va_start(a, f);
    if (que == WL_DATA_OFFER_ACCEPT) { (void)va_arg(a, uint32_t); aceptado = va_arg(a, const char *); }
    if (que == WL_DATA_OFFER_RECEIVE) {
        assert(!strcmp(va_arg(a, const char *), LISTA));
        pedido = dup(va_arg(a, int));
    }
    va_end(a);
    return NULL;
}

static Oyente *puestos;
static int poner(struct wl_proxy *p, Oyente *o, void *d) { (void)p, (void)d; puestos = o; return 0; }
static void b_oferta(void *d, struct wl_data_offer *o, const char *t) { (void)d, (void)o, (void)t; }
static void b_entra(void *d, struct wl_data_device *a, uint32_t s, struct wl_surface *f, wl_fixed_t x_, wl_fixed_t y_, struct wl_data_offer *o) {
    (void)d, (void)a, (void)f, (void)x_, (void)y_;
    entradas++;
    if (o) wl_data_offer_accept(o, s, NULL);
}
static void b_sale(void *d, struct wl_data_device *a) { (void)d, (void)a; salidas++; }
static void b_suelta(void *d, struct wl_data_device *a) { (void)d, (void)a; }

// --- X11 ---
static xcb_generic_event_t *siguiente;
static xcb_client_message_event_t dicho;
static struct { xcb_get_property_reply_t r; char datos[64]; } propiedad;
static int convertidas;
static uint32_t anunciada;

static xcb_generic_event_t *sacar(xcb_connection_t *c) { (void)c; xcb_generic_event_t *e = siguiente; siguiente = NULL; return e; }
const xcb_setup_t *xcb_get_setup(xcb_connection_t *c) {
    static const xcb_setup_t s = { .resource_id_base = 0, .resource_id_mask = 0xff };
    (void)c;
    return &s;
}
xcb_intern_atom_cookie_t xcb_intern_atom(xcb_connection_t *c, uint8_t s, uint16_t n, const char *t) {
    (void)c, (void)s;
    for (unsigned i = 0; i < CUANTOS; i++) if (strlen(NOMBRES[i]) == n && !strcmp(NOMBRES[i], t)) return (xcb_intern_atom_cookie_t){ 100 + i };
    abort();
}
xcb_intern_atom_reply_t *xcb_intern_atom_reply(xcb_connection_t *c, xcb_intern_atom_cookie_t k, xcb_generic_error_t **e) {
    (void)c, (void)e;
    xcb_intern_atom_reply_t *r = calloc(1, sizeof *r);
    r->atom = k.sequence;
    return r;
}
xcb_void_cookie_t xcb_change_property(xcb_connection_t *c, uint8_t m, xcb_window_t w, xcb_atom_t p, xcb_atom_t t, uint8_t f, uint32_t n, const void *d) {
    (void)c, (void)m, (void)t, (void)f, (void)n;
    assert(p == atomos[AWARE] && *(const uint32_t *)d == 5);
    anunciada = w;
    return (xcb_void_cookie_t){ 0 };
}
int xcb_flush(xcb_connection_t *c) { (void)c; return 1; }
xcb_void_cookie_t xcb_send_event(xcb_connection_t *c, uint8_t p, xcb_window_t w, uint32_t m, const char *e) {
    (void)c, (void)p, (void)w, (void)m;
    memcpy(&dicho, e, sizeof dicho);
    return (xcb_void_cookie_t){ 0 };
}
xcb_get_property_cookie_t xcb_get_property(xcb_connection_t *c, uint8_t b, xcb_window_t w, xcb_atom_t p, xcb_atom_t t, uint32_t o, uint32_t n) {
    (void)c, (void)b, (void)w, (void)p, (void)t, (void)o, (void)n;
    return (xcb_get_property_cookie_t){ 0 };
}
xcb_get_property_reply_t *xcb_get_property_reply(xcb_connection_t *c, xcb_get_property_cookie_t k, xcb_generic_error_t **e) {
    (void)c, (void)k, (void)e;
    void *r = malloc(sizeof propiedad);
    return memcpy(r, &propiedad, sizeof propiedad);
}
void *xcb_get_property_value(const xcb_get_property_reply_t *r) { return (void *)(r + 1); }
int xcb_get_property_value_length(const xcb_get_property_reply_t *r) { return (int)(r->value_len * (r->format / 8)); }
xcb_void_cookie_t xcb_convert_selection(xcb_connection_t *c, xcb_window_t w, xcb_atom_t s, xcb_atom_t t, xcb_atom_t p, xcb_timestamp_t h) {
    (void)c;
    assert(w == 7 && s == atomos[SELECCION] && t == atomos[URIS] && p == atomos[DESTINO] && h == 99);
    convertidas++;
    return (xcb_void_cookie_t){ 0 };
}

static void *buscar(const char *nombre) {
    void *f;
    int (*w)(struct wl_proxy *, Oyente *, void *) = poner;
    xcb_generic_event_t *(*x_)(xcb_connection_t *) = sacar;
    if (!strcmp(nombre, "wl_proxy_add_listener")) memcpy(&f, &w, sizeof f); else memcpy(&f, &x_, sizeof f);
    return f;
}

static void mensaje(int que, uint32_t a, uint32_t b, uint32_t c, uint32_t d) {
    xcb_client_message_event_t m = { .response_type = XCB_CLIENT_MESSAGE | 0x80, .format = 32, .window = 7, .type = atomos[que] };
    m.data.data32[0] = a, m.data.data32[1] = b, m.data.data32[2] = c, m.data.data32[3] = d;
    dicho = (xcb_client_message_event_t){ 0 };
    siguiente = (xcb_generic_event_t *)&m;
    assert(xcb_poll_for_event(NULL) == (xcb_generic_event_t *)&m);
}

int main(void) {
    static const char archivos[] = "file:///tmp/a%20b\r\nfile:///tmp/c\r\n";
    uint8_t sale[128];

    // Wayland: Blood dice que no y T4 que sí, solo si hay archivos.
    struct wl_data_device_listener suyo = { .enter = b_entra, .leave = b_sale, .drop = b_suelta };
    struct wl_data_offer_listener de_oferta = { .offer = b_oferta };
    struct wl_proxy a = { "wl_data_device" }, o = { "wl_data_offer" };
    wl_proxy_add_listener(&a, (Oyente *)(void *)&suyo, NULL);
    const struct wl_data_device_listener *ap = (const void *)puestos;
    struct wl_data_device *ad = (void *)&a;
    struct wl_data_offer *of = (void *)&o;
    for (int con = 0; con < 2; con++) {
        wl_proxy_add_listener(&o, (Oyente *)(void *)&de_oferta, NULL);
        const struct wl_data_offer_listener *ol = (const void *)puestos;
        ol->offer(NULL, of, "text/plain");
        if (con) ol->offer(NULL, of, LISTA);
        ap->enter(NULL, ad, 3, NULL, 0, 0, of);
        assert(entradas == con + 1 && (con ? aceptado && !strcmp(aceptado, LISTA) : !aceptado));
        assert(t4_mac_arrastran() == con);
        ap->drop(NULL, ad);
        assert((pedido >= 0) == con && !t4_mac_arrastran());
        if (!con) ap->leave(NULL, ad);
    }
    assert(salidas == 1 && !t4_mac_soltado(sale, sizeof sale));
    // Llega en dos partes, y recién al final se entrega y se suelta la oferta.
    assert(write(pedido, archivos, 10) == 10 && !t4_mac_soltado(sale, sizeof sale) && salidas == 1);
    assert(write(pedido, archivos + 10, sizeof archivos - 11) > 0 && !close(pedido));
    assert(t4_mac_soltado(sale, sizeof sale) == sizeof archivos - 1 && !memcmp(sale, archivos, sizeof archivos - 1));
    assert(salidas == 2 && tubo < 0 && !t4_mac_soltado(sale, sizeof sale));
    // Hay escritorios que avisan que salió antes de que termine de llegar.
    pedido = -1;
    ap->enter(NULL, ad, 4, NULL, 0, 0, of);
    ap->drop(NULL, ad);
    ap->leave(NULL, ad);
    assert(write(pedido, archivos, sizeof archivos - 1) > 0 && !close(pedido));
    assert(t4_mac_soltado(sale, 20) == 19 && salidas == 3);
    // Uno que no manda nada, y otro que entra antes de que conteste.
    ap->enter(NULL, ad, 5, NULL, 0, 0, of);
    ap->drop(NULL, ad);
    int viejo = pedido;
    ap->enter(NULL, ad, 6, NULL, 0, 0, NULL);
    assert(tubo < 0 && !close(viejo) && !t4_mac_soltado(sale, sizeof sale));

    // X11.
    // La primera es de otro programa.
    for (int i = 0; i < 2; i++) {
        uint32_t v = i ? 7 : 0x107;
        xcb_map_notify_event_t mapa = { .response_type = XCB_MAP_NOTIFY, .event = v, .window = v };
        siguiente = (xcb_generic_event_t *)&mapa;
        xcb_poll_for_event(NULL);
        assert(anunciada == (i ? 7u : 0u));
    }
    mensaje(ENTER, 50, 5u << 24, 1, 2);
    mensaje(POSITION, 50, 0, 0, 0);
    assert(dicho.type == atomos[STATUS] && dicho.data.data32[1] == 0);
    mensaje(DROP, 50, 0, 99, 0);
    assert(dicho.type == atomos[FINISHED] && !dicho.data.data32[1] && !convertidas);
    // Con más de tres formatos la lista está en la ventana de origen.
    propiedad.r.format = 32, propiedad.r.value_len = 2;
    memcpy(propiedad.datos, (uint32_t[]){ 1, atomos[URIS] }, 8);
    mensaje(ENTER, 50, 5u << 24 | 1, 1, 2);
    mensaje(POSITION, 50, 0, 0, 0);
    assert(dicho.data.data32[0] == 7 && dicho.data.data32[1] == 1 && dicho.data.data32[4] == atomos[COPIAR]);
    assert(t4_mac_arrastran());
    mensaje(DROP, 50, 0, 99, 0);
    assert(convertidas == 1 && !t4_mac_arrastran());
    propiedad.r.format = 8, propiedad.r.value_len = sizeof archivos - 1;
    memcpy(propiedad.datos, archivos, sizeof archivos);
    xcb_selection_notify_event_t s = { .response_type = XCB_SELECTION_NOTIFY, .requestor = 7, .selection = atomos[SELECCION], .property = atomos[DESTINO] };
    siguiente = (xcb_generic_event_t *)&s;
    xcb_poll_for_event(NULL);
    assert(dicho.type == atomos[FINISHED] && dicho.data.data32[1] == 1 && dicho.data.data32[2] == atomos[COPIAR]);
    assert(t4_mac_soltado(sale, sizeof sale) == sizeof archivos - 1 && !memcmp(sale, archivos, sizeof archivos - 1));
    // Irse sin soltar, y una lista que no se pudo leer.
    mensaje(ENTER, 50, 5u << 24, atomos[URIS], 0);
    assert(t4_mac_arrastran());
    mensaje(LEAVE, 50, 0, 0, 0);
    assert(!origen_x11 && !t4_mac_arrastran());
    mensaje(ENTER, 50, 5u << 24, atomos[URIS], 0);
    s.property = XCB_ATOM_NONE;
    siguiente = (xcb_generic_event_t *)&s;
    xcb_poll_for_event(NULL);
    assert(dicho.type == atomos[FINISHED] && !dicho.data.data32[1] && !t4_mac_soltado(sale, sizeof sale));
    puts("OK");
}
