// La ventana en Wayland, sin la barra de título del escritorio: T4 dibuja los botones, y acá se hace lo que hacía la
// barra. Mover desde el encabezado, agrandar con doble clic, el menú con el botón derecho y estirar desde los bordes.
//
// Blood siempre le pide la barra al escritorio y no presta sus objetos de Wayland. Todos pasan por
// `wl_proxy_add_listener`, que es una función común: esta queda adelante de la de la biblioteca, anota los que hacen
// falta y le deja el resto. En X11 la barra la sigue poniendo el escritorio; acá solo se reciben archivos arrastrados.
#ifndef _GNU_SOURCE
#define _GNU_SOURCE
#endif
#include <dlfcn.h>
#include <errno.h>
#include <fcntl.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>
#include <wayland-client.h>
#include <xcb/xcb.h>

int32_t t4_mac_semaforo(void);
int32_t t4_mac_pantalla_completa(void);
int32_t t4_mac_botones(void);
int32_t t4_mac_turno(int32_t ancho, int32_t alto, int32_t libre);
int32_t t4_mac_pedir(int32_t que);
int32_t t4_mac_carpeta(int32_t accion, const uint8_t *en, uint64_t largo, uint8_t *sale, uint64_t entra);
uint64_t t4_mac_por_adjuntar(const uint8_t *en, uint64_t largo, uint8_t *sale, uint64_t entra);
int32_t t4_mac_copiar_archivo(const uint8_t *ruta, uint64_t largo, int32_t descargado);
uint64_t t4_mac_soltado(uint8_t *sale, uint64_t entra);
int32_t t4_mac_arrastran(void);
uint64_t t4_mac_derecho(void);

// Los números de los pedidos en los protocolos xdg-shell y xdg-decoration.
enum { TOP_MENU = 4, TOP_MOVER = 5, TOP_ESTIRAR = 6, TOP_AGRANDAR = 9, TOP_ACHICAR = 10, TOP_MINIMIZAR = 13, DECO_MODO = 1 };
enum { ARRIBA = 1, ABAJO = 2, IZQUIERDA = 4, DERECHA = 8 };
enum { BOTON_IZQUIERDO = 0x110, BOTON_DERECHO = 0x111 };
// `ALTO_ENCABEZADO` de pantalla.blood, y cuánto del borde sirve para estirar.
#define ENCABEZADO 52.0
#define BORDE 5.0
#define ESQUINA 14.0

typedef void (*Oyente)(void);

static struct wl_proxy *ventana, *asiento;
static bool agrandada, completa, libre;
static double ancho, alto, x, y;
static wl_fixed_t ultimo_fx, ultimo_fy;
// Un botón apretado en el encabezado, que todavía puede ser un clic.
static bool apretado;
static uint32_t serie, clic_en;
static double apretado_x, apretado_y, clic_x, clic_y;

static const struct wl_pointer_listener *puntero_de_blood;
static struct wl_pointer_listener puntero;
static void (*configurar_de_blood)(void *, struct wl_proxy *, int32_t, int32_t, struct wl_array *);

static void pedir(uint32_t que) { wl_proxy_marshal_flags(ventana, que, NULL, wl_proxy_get_version(ventana), 0); }

static void alternar_tamano(void) { pedir(agrandada ? TOP_ACHICAR : TOP_AGRANDAR); }

static uint32_t borde_en(double px, double py) {
    if (!ventana || agrandada || completa || ancho <= 0 || alto <= 0 || px < 0 || py < 0 || px > ancho || py > alto) return 0;
    bool cerca = px < BORDE || py < BORDE || px >= ancho - BORDE || py >= alto - BORDE;
    if (!cerca) return 0;
    uint32_t b = 0;
    if (px < ESQUINA && (px < BORDE || py < ESQUINA || py >= alto - ESQUINA)) b |= IZQUIERDA;
    else if (px >= ancho - ESQUINA && (px >= ancho - BORDE || py < ESQUINA || py >= alto - ESQUINA)) b |= DERECHA;
    if (py < ESQUINA && (py < BORDE || b)) b |= ARRIBA;
    else if (py >= alto - ESQUINA && (py >= alto - BORDE || b)) b |= ABAJO;
    return b;
}

static void entrar(void *d, struct wl_pointer *p, uint32_t s, struct wl_surface *sf, wl_fixed_t px, wl_fixed_t py) {
    ultimo_fx = px;
    ultimo_fy = py;
    x = wl_fixed_to_double(px);
    y = wl_fixed_to_double(py);
    puntero_de_blood->enter(d, p, s, sf, px, py);
}

static void salir(void *d, struct wl_pointer *p, uint32_t s, struct wl_surface *sf) {
    apretado = false;
    x = y = -1;
    puntero_de_blood->leave(d, p, s, sf);
}

static void moverse(void *d, struct wl_pointer *p, uint32_t t, wl_fixed_t px, wl_fixed_t py) {
    ultimo_fx = px;
    ultimo_fy = py;
    x = wl_fixed_to_double(px);
    y = wl_fixed_to_double(py);
    double dx = x - apretado_x, dy = y - apretado_y;
    if (apretado && dx * dx + dy * dy > 16) {
        apretado = false;
        // El escritorio se queda con el mouse y no avisa cuándo se suelta: para la app se suelta ahora.
        puntero_de_blood->button(d, p, serie, t, BOTON_IZQUIERDO, WL_POINTER_BUTTON_STATE_RELEASED);
        wl_proxy_marshal_flags(ventana, TOP_MOVER, NULL, wl_proxy_get_version(ventana), 0, asiento, serie);
        return;
    }
    puntero_de_blood->motion(d, p, t, px, py);
}

static uint64_t clic_derecho;

static uint64_t empaquetar_derecho(double px, double py, bool ya_escena) {
    if (px < 0.0) px = 0.0;
    if (py < 0.0) py = 0.0;
    uint64_t x16 = (uint64_t)(px * 16.0 + 0.5);
    uint64_t y16 = (uint64_t)(py * 16.0 + 0.5);
    if (x16 > 0x3fffffffULL) x16 = 0x3fffffffULL;
    if (y16 > 0xffffffffULL) y16 = 0xffffffffULL;
    return (1ULL << 63) | (ya_escena ? (1ULL << 62) : 0ULL) | (x16 << 32) | y16;
}

uint64_t t4_mac_derecho(void) {
    uint64_t d = clic_derecho;
    clic_derecho = 0;
    return d;
}

static void tocar(void *d, struct wl_pointer *p, uint32_t s, uint32_t t, uint32_t boton, uint32_t estado) {
    bool baja = estado == WL_POINTER_BUTTON_STATE_PRESSED;
    if (!baja && boton == BOTON_IZQUIERDO) apretado = false;
    bool menu_barra = baja && boton == BOTON_DERECHO && ventana && asiento && libre && !completa && y >= 0 && y < ENCABEZADO;
    if (baja && ventana && asiento) {
        uint32_t version = wl_proxy_get_version(ventana), borde = borde_en(x, y);
        if (boton == BOTON_IZQUIERDO && borde) {
            wl_proxy_marshal_flags(ventana, TOP_ESTIRAR, NULL, version, 0, asiento, s, borde);
            return;
        }
        if (libre && !completa && y >= 0 && y < ENCABEZADO) {
            if (boton == BOTON_DERECHO) {
                wl_proxy_marshal_flags(ventana, TOP_MENU, NULL, version, 0, asiento, s, (int32_t)x, (int32_t)y);
            } else if (boton == BOTON_IZQUIERDO) {
                double dx = x - clic_x, dy = y - clic_y;
                if (clic_en && t - clic_en < 400 && dx * dx + dy * dy < 25) {
                    clic_en = 0;
                    alternar_tamano();
                } else {
                    apretado = true;
                    serie = s;
                    clic_en = t;
                    apretado_x = clic_x = x;
                    apretado_y = clic_y = y;
                }
            }
        }
    }
    // Blood 0.0.28 ignora BOTON_DERECHO en Wayland. Se anota el punto y se avisa el movimiento para despertar el bucle.
    if (baja && boton == BOTON_DERECHO && !menu_barra && x >= 0 && y >= 0) {
        clic_derecho = empaquetar_derecho(x, y, false);
        puntero_de_blood->motion(d, p, t, ultimo_fx, ultimo_fy);
    }
    puntero_de_blood->button(d, p, s, t, boton, estado);
}

static void configurar(void *d, struct wl_proxy *t, int32_t w, int32_t h, struct wl_array *estados) {
    agrandada = completa = false;
    const uint32_t *e;
    wl_array_for_each(e, estados) {
        if (*e == 1) agrandada = true;
        if (*e == 2) completa = true;
    }
    configurar_de_blood(d, t, w, h, estados);
}

static void sin_uso(void) {}

// El escritorio avisa quién dibuja la barra antes del primer cuadro: si dijo que él, se le pide que no.
static void quien_dibuja(void *d, struct wl_proxy *deco, uint32_t modo) {
    (void)d;
    if (modo != 1) wl_proxy_marshal_flags(deco, DECO_MODO, NULL, wl_proxy_get_version(deco), 0, 1u);
}

// --- Soltar archivos sobre la ventana ---
//
// Blood rechaza todos los arrastres (anomalyco/blood#166). En Wayland se acepta, después de que él dice que no, lo que
// trae archivos. En X11 Blood ignora esos mensajes: se los mira cuando los pide. Ver docs/parches-blood.md.

static const char LISTA[] = "text/uri-list";
enum { TOPE_LISTA = 1 << 20 };

// La `text/uri-list` que se está leyendo o que ya llegó entera.
static char lista[TOPE_LISTA];
static size_t largo_lista;
static bool lista_entera;
// Hay archivos que se pueden soltar arriba de la ventana.
static bool arrastran;

static struct wl_data_offer *oferta, *arrastre;
static bool oferta_con_archivos;
static struct wl_data_device *aparato;
static void *datos_del_aparato;
static int tubo = -1;
static const struct wl_data_device_listener *aparato_de_blood;
static const struct wl_data_offer_listener *oferta_de_blood;
static struct wl_data_device_listener oye_aparato;
static struct wl_data_offer_listener oye_oferta;

static void cerrar_tubo(void) {
    if (tubo >= 0) close(tubo);
    tubo = -1;
}

static void ofrecer(void *d, struct wl_data_offer *o, const char *tipo) {
    if (o == oferta && strcmp(tipo, LISTA) == 0) oferta_con_archivos = true;
    oferta_de_blood->offer(d, o, tipo);
}

static void entra_arrastre(void *d, struct wl_data_device *a, uint32_t s, struct wl_surface *sf, wl_fixed_t px, wl_fixed_t py, struct wl_data_offer *o) {
    cerrar_tubo();
    aparato_de_blood->enter(d, a, s, sf, px, py, o);
    arrastre = o && o == oferta && oferta_con_archivos ? o : NULL;
    arrastran = arrastre != NULL;
    if (arrastre) wl_data_offer_accept(arrastre, s, LISTA);
}

static void sale_arrastre(void *d, struct wl_data_device *a) {
    // Algunos escritorios avisan que salió después de soltar. Lo que ya está en el tubo se lee igual.
    arrastre = NULL;
    arrastran = false;
    aparato_de_blood->leave(d, a);
}

static void suelta_arrastre(void *d, struct wl_data_device *a) {
    arrastran = false;
    aparato_de_blood->drop(d, a);
    int t[2];
    if (!arrastre || pipe2(t, O_CLOEXEC | O_NONBLOCK) != 0) return;
    // El otro programa escribe como en cualquier tubo; solo esta punta no espera.
    (void)fcntl(t[1], F_SETFL, 0);
    wl_data_offer_receive(arrastre, LISTA, t[1]);
    close(t[1]);
    cerrar_tubo();
    tubo = t[0];
    largo_lista = 0;
    lista_entera = false;
    aparato = a;
    datos_del_aparato = d;
}

// Blood manda el pedido en su próxima vuelta, así que se lee de a poco y sin esperar.
static void leer_tubo(void) {
    while (tubo >= 0) {
        ssize_t n = read(tubo, lista + largo_lista, sizeof lista - largo_lista);
        if (n < 0 && errno == EINTR) continue;
        if (n < 0 && errno == EAGAIN) return;
        if (n > 0) largo_lista += (size_t)n;
        if (n > 0 && largo_lista < sizeof lista) continue;
        lista_entera = n == 0 && largo_lista > 0;
        cerrar_tubo();
        // Al que mandó los archivos se le avisa que ya está destruyendo la oferta, y de eso se ocupa Blood.
        if (arrastre) sale_arrastre(datos_del_aparato, aparato);
    }
}

// Los mensajes de XDND, en el orden de `NOMBRES`.
enum { AWARE, ENTER, POSITION, STATUS, LEAVE, DROP, FINISHED, SELECCION, COPIAR, TIPOS, URIS, DESTINO, CUANTOS };
static const char *const NOMBRES[CUANTOS] = {
    "XdndAware", "XdndEnter", "XdndPosition", "XdndStatus", "XdndLeave", "XdndDrop", "XdndFinished",
    "XdndSelection", "XdndActionCopy", "XdndTypeList", "text/uri-list", "T4_SOLTADO",
};
static xcb_atom_t atomos[CUANTOS];
static xcb_window_t ventana_x11, origen_x11;
static uint16_t x11_ancho, x11_alto;

static void anunciarse(xcb_connection_t *c, xcb_window_t w) {
    if (!atomos[AWARE]) {
        xcb_intern_atom_cookie_t pedidos[CUANTOS];
        for (int i = 0; i < CUANTOS; i++) pedidos[i] = xcb_intern_atom(c, 0, (uint16_t)strlen(NOMBRES[i]), NOMBRES[i]);
        for (int i = 0; i < CUANTOS; i++) {
            xcb_intern_atom_reply_t *r = xcb_intern_atom_reply(c, pedidos[i], NULL);
            atomos[i] = r ? r->atom : XCB_ATOM_NONE;
            free(r);
        }
        for (int i = 0; i < CUANTOS; i++) if (!atomos[i]) { atomos[AWARE] = XCB_ATOM_NONE; return; }
    }
    ventana_x11 = w;
    uint32_t version = 5;
    xcb_change_property(c, XCB_PROP_MODE_REPLACE, w, atomos[AWARE], XCB_ATOM_ATOM, 32, 1, &version);
    xcb_flush(c);
}

static void contestar(xcb_connection_t *c, xcb_window_t a, int que, bool si) {
    xcb_client_message_event_t m = { .response_type = XCB_CLIENT_MESSAGE, .format = 32, .window = a, .type = atomos[que] };
    m.data.data32[0] = ventana_x11;
    m.data.data32[1] = si;
    m.data.data32[que == STATUS ? 4 : 2] = si ? atomos[COPIAR] : XCB_ATOM_NONE;
    xcb_send_event(c, 0, a, XCB_EVENT_MASK_NO_EVENT, (const char *)&m);
    xcb_flush(c);
}

// El mensaje nombra hasta tres formatos. Si hay más, están en la ventana de donde vienen.
static bool trae_archivos(xcb_connection_t *c, const uint32_t *d) {
    for (int i = 2; i < 5; i++) if (d[i] == atomos[URIS]) return true;
    if (!(d[1] & 1)) return false;
    xcb_get_property_reply_t *r = xcb_get_property_reply(c, xcb_get_property(c, 0, d[0], atomos[TIPOS], XCB_ATOM_ATOM, 0, 1024), NULL);
    int n = r && r->format == 32 ? xcb_get_property_value_length(r) / 4 : 0;
    bool hay = false;
    for (int i = 0; i < n; i++) hay = hay || ((const xcb_atom_t *)xcb_get_property_value(r))[i] == atomos[URIS];
    free(r);
    return hay;
}

static void mirar_x11(xcb_connection_t *c, const xcb_generic_event_t *e) {
    int tipo = e->response_type & 0x7f;
    if (tipo == XCB_CONFIGURE_NOTIFY) {
        const xcb_configure_notify_event_t *cfg = (const void *)e;
        if (ventana_x11 && cfg->window == ventana_x11) { x11_ancho = cfg->width; x11_alto = cfg->height; }
    } else if (tipo == XCB_BUTTON_PRESS) {
        const xcb_button_press_event_t *bp = (const void *)e;
        if (ventana_x11 && bp->event == ventana_x11 && bp->detail == 3 && bp->event_x >= 0 && bp->event_y >= 0) {
            if (x11_ancho > 0 && x11_alto > 0 && ancho > 0 && alto > 0) {
                clic_derecho = empaquetar_derecho((double)bp->event_x * ancho / (double)x11_ancho, (double)bp->event_y * alto / (double)x11_alto, true);
            } else {
                clic_derecho = empaquetar_derecho((double)bp->event_x, (double)bp->event_y, false);
            }
        }
    } else if (tipo == XCB_MAP_NOTIFY) {
        const xcb_map_notify_event_t *m = (const void *)e;
        // Freefall escucha con otra conexión la ventana de otro programa. La de T4 lleva el número de esta.
        const xcb_setup_t *s = xcb_get_setup(c);
        bool propia = (m->window & ~s->resource_id_mask) == s->resource_id_base;
        if (!ventana_x11 && propia && m->event == m->window && !m->override_redirect) anunciarse(c, m->window);
    } else if (tipo == XCB_CLIENT_MESSAGE) {
        const xcb_client_message_event_t *m = (const void *)e;
        const uint32_t *d = m->data.data32;
        if (!ventana_x11 || m->window != ventana_x11 || m->format != 32) return;
        if (m->type == atomos[ENTER]) {
            origen_x11 = trae_archivos(c, d) ? d[0] : XCB_WINDOW_NONE;
            arrastran = origen_x11 != XCB_WINDOW_NONE;
        } else if (m->type == atomos[DROP] || m->type == atomos[LEAVE]) arrastran = false;
        if (m->type == atomos[POSITION]) contestar(c, d[0], STATUS, d[0] == origen_x11);
        else if (m->type == atomos[LEAVE] && d[0] == origen_x11) origen_x11 = XCB_WINDOW_NONE;
        else if (m->type == atomos[DROP] && d[0] != origen_x11) contestar(c, d[0], FINISHED, false);
        else if (m->type == atomos[DROP]) {
            xcb_convert_selection(c, ventana_x11, atomos[SELECCION], atomos[URIS], atomos[DESTINO], d[2]);
            xcb_flush(c);
        }
    } else if (tipo == XCB_SELECTION_NOTIFY && origen_x11) {
        const xcb_selection_notify_event_t *s = (const void *)e;
        if (s->selection != atomos[SELECCION] || s->requestor != ventana_x11) return;
        xcb_get_property_reply_t *r = !s->property ? NULL
            : xcb_get_property_reply(c, xcb_get_property(c, 1, ventana_x11, s->property, atomos[URIS], 0, TOPE_LISTA / 4), NULL);
        // Una lista de más de cientos de kilobytes llega en partes (INCR), con otro tipo: se rechaza.
        int n = r && r->format == 8 && !r->bytes_after ? xcb_get_property_value_length(r) : 0;
        lista_entera = n > 0 && n <= TOPE_LISTA;
        if (lista_entera) memcpy(lista, xcb_get_property_value(r), largo_lista = (size_t)n);
        free(r);
        contestar(c, origen_x11, FINISHED, lista_entera);
        origen_x11 = XCB_WINDOW_NONE;
    }
}

xcb_generic_event_t *xcb_poll_for_event(xcb_connection_t *c) {
    static xcb_generic_event_t *(*la_de_xcb)(xcb_connection_t *);
    if (!la_de_xcb) {
        void *f = dlsym(RTLD_NEXT, "xcb_poll_for_event");
        if (!f) abort();
        memcpy(&la_de_xcb, &f, sizeof f);
    }
    xcb_generic_event_t *e = la_de_xcb(c);
    if (e) mirar_x11(c, e);
    return e;
}

int32_t t4_mac_arrastran(void) { return arrastran; }

// Si no entra todo, van los primeros renglones enteros.
uint64_t t4_mac_soltado(uint8_t *sale, uint64_t entra) {
    leer_tubo();
    if (!lista_entera) return 0;
    lista_entera = false;
    size_t n = largo_lista;
    if (n > entra) for (n = entra; n && lista[n - 1] != '\n';) n--;
    memcpy(sale, lista, n);
    return n;
}

int wl_proxy_add_listener(struct wl_proxy *proxy, Oyente *oyentes, void *datos) {
    static int (*la_de_wayland)(struct wl_proxy *, Oyente *, void *);
    static Oyente de_ventana[4], de_barra[1];
    if (!la_de_wayland) {
        void *f = dlsym(RTLD_NEXT, "wl_proxy_add_listener");
        if (!f) abort();
        memcpy(&la_de_wayland, &f, sizeof f);
    }
    const char *clase = wl_proxy_get_class(proxy);
    if (strcmp(clase, "wl_seat") == 0) {
        asiento = proxy;
    } else if (strcmp(clase, "xdg_toplevel") == 0) {
        ventana = proxy;
        agrandada = completa = apretado = false;
        memcpy(&configurar_de_blood, &oyentes[0], sizeof oyentes[0]);
        de_ventana[0] = (Oyente)configurar;
        de_ventana[1] = oyentes[1];
        de_ventana[2] = de_ventana[3] = sin_uso;
        oyentes = de_ventana;
    } else if (strcmp(clase, "zxdg_toplevel_decoration_v1") == 0) {
        de_barra[0] = (Oyente)quien_dibuja;
        oyentes = de_barra;
    } else if (strcmp(clase, "wl_pointer") == 0) {
        puntero_de_blood = (const struct wl_pointer_listener *)(const void *)oyentes;
        puntero = *puntero_de_blood;
        puntero.enter = entrar;
        puntero.leave = salir;
        puntero.motion = moverse;
        puntero.button = tocar;
        oyentes = (Oyente *)(void *)&puntero;
    } else if (strcmp(clase, "wl_data_offer") == 0) {
        oferta = (struct wl_data_offer *)proxy;
        oferta_con_archivos = false;
        oferta_de_blood = (const struct wl_data_offer_listener *)(const void *)oyentes;
        oye_oferta = *oferta_de_blood;
        oye_oferta.offer = ofrecer;
        oyentes = (Oyente *)(void *)&oye_oferta;
    } else if (strcmp(clase, "wl_data_device") == 0) {
        aparato_de_blood = (const struct wl_data_device_listener *)(const void *)oyentes;
        oye_aparato = *aparato_de_blood;
        oye_aparato.enter = entra_arrastre;
        oye_aparato.leave = sale_arrastre;
        oye_aparato.drop = suelta_arrastre;
        oyentes = (Oyente *)(void *)&oye_aparato;
    }
    return la_de_wayland(proxy, oyentes, datos);
}

int32_t t4_mac_semaforo(void) { return 0; }

int32_t t4_mac_pantalla_completa(void) { return completa; }

// Antes de abrir la ventana, como elige Blood; después, lo que abrió.
int32_t t4_mac_botones(void) {
    const char *w = getenv("WAYLAND_DISPLAY");
    return ventana != NULL || (w && w[0]);
}

int32_t t4_mac_turno(int32_t w, int32_t h, int32_t l) {
    ancho = w;
    alto = h;
    libre = l != 0;
    if (!ventana) return 0;
    uint32_t b = borde_en(x, y);
    return 1 | (agrandada ? 2 : 0) | (b & (IZQUIERDA | DERECHA) ? 4 : b ? 8 : 0);
}

int32_t t4_mac_pedir(int32_t que) {
    if (!ventana) return 0;
    if (que == 1) alternar_tamano();
    else pedir(TOP_MINIMIZAR);
    return 1;
}

// En Linux se usa wl-clipboard o xclip, tanto al copiar como al pegar: ver sistema.blood.
int32_t t4_mac_copiar_archivo(const uint8_t *ruta, uint64_t largo, int32_t descargado) {
    (void)ruta, (void)largo, (void)descargado;
    return 0;
}

// En Linux se elige la carpeta en el proceso de GTK.
int32_t t4_mac_carpeta(int32_t accion, const uint8_t *en, uint64_t largo, uint8_t *sale, uint64_t entra) {
    (void)accion, (void)en, (void)largo, (void)sale, (void)entra;
    return -1;
}

uint64_t t4_mac_por_adjuntar(const uint8_t *en, uint64_t largo, uint8_t *sale, uint64_t entra) {
    (void)en, (void)largo, (void)sale, (void)entra;
    return 0;
}
