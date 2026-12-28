// Freefall en X11. Usar una conexión XCB propia para no consumir eventos de
// la ventana de Blood. XInput2 sólo observa, AT-SPI invoca el botón validado.
// En Wayland no hay identidad ni posición global verificable con este canal.
#define _GNU_SOURCE
#include <dlfcn.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>
#include <xcb/xcb.h>
#include <xcb/xinput.h>
#include <xcb/shape.h>
#include <at-spi-2.0/atspi/atspi-constants.h>
#include "../src/freefall.h"
#include "voz/marco.h"

typedef RectX11 Rect;
static xcb_connection_t *conexion;
static xcb_screen_t *pantalla;
static xcb_atom_t activo, proceso;
static uint8_t extension, teclaEsc;
static uint32_t pid;
static Rect ventana, exterior, barra, marcoBoton;
static void *ventanaAT, *botonAT;
static bool control;

// Extensiones opcionales en ejecución. No arrastrar GTK al proceso de T4.
static typeof(xcb_shape_rectangles_checked) *forma;
static typeof(xcb_input_xi_select_events_checked) *eventos;
static typeof(xcb_input_xi_query_version) *version;
static typeof(xcb_input_xi_query_version_reply) *respuesta;
static xcb_extension_t *xi;
static void (*soltar)(void *), (*liberar)(void *), (*limpiar)(void *);
static void (*plazo)(int, int);
static int (*iniciar)(void), (*iniciado)(void);
static void *(*escritorio)(int), *(*hijo)(void *, int, void *), *(*padre)(void *, void *);
static int (*cantidad)(void *, void *);
static unsigned (*id_proceso)(void *, void *);
static AtspiRole (*rol)(void *, void *);
static void *(*componente)(void *), *(*accion)(void *), *(*estado)(void *);
static int (*tiene)(void *, AtspiStateType);
static void *(*en_punto)(void *, int, int, AtspiCoordType, void *);
static Rect *(*extension_de)(void *, AtspiCoordType, void *);
static char *(*nombre)(void *, void *), *(*verbo)(void *, int, void *);
static int (*acciones)(void *, void *), (*apretar)(void *, int, void *);

static uint64_t ff_ahora(void) {
    struct timespec t;
    clock_gettime(CLOCK_BOOTTIME, &t);
    return (uint64_t)t.tv_sec * 1000 + t.tv_nsec / 1000000;
}

static bool cargar_at(void) {
    static void *lib;
    void *(*bus)(void);
    if (!lib) lib = dlopen("libatspi.so.0", RTLD_NOW | RTLD_LOCAL);
    if (!lib) return false;
#define CARGAR(f, s) if (!(f = dlsym(lib, #s))) return false
    CARGAR(soltar, g_object_unref);
    CARGAR(liberar, g_free);
    CARGAR(plazo, atspi_set_timeout);
    CARGAR(iniciar, atspi_init);
    CARGAR(bus, atspi_get_a11y_bus);
    CARGAR(iniciado, atspi_is_initialized);
    CARGAR(escritorio, atspi_get_desktop);
    CARGAR(limpiar, atspi_accessible_clear_cache);
    CARGAR(hijo, atspi_accessible_get_child_at_index);
    CARGAR(padre, atspi_accessible_get_parent);
    CARGAR(cantidad, atspi_accessible_get_child_count);
    CARGAR(id_proceso, atspi_accessible_get_process_id);
    CARGAR(rol, atspi_accessible_get_role);
    CARGAR(componente, atspi_accessible_get_component_iface);
    CARGAR(accion, atspi_accessible_get_action_iface);
    CARGAR(estado, atspi_accessible_get_state_set);
    CARGAR(tiene, atspi_state_set_contains);
    CARGAR(en_punto, atspi_component_get_accessible_at_point);
    CARGAR(extension_de, atspi_component_get_extents);
    CARGAR(nombre, atspi_accessible_get_name);
    CARGAR(verbo, atspi_action_get_action_name);
    CARGAR(acciones, atspi_action_get_n_actions);
    CARGAR(apretar, atspi_action_do_action);
#undef CARGAR
    if (!bus()) return false;
    plazo(80, 250);
    if (!iniciado() && iniciar() != 0) return false;
    return iniciado() && bus();
}

static bool correcto(xcb_void_cookie_t pedido) {
    xcb_generic_error_t *e = xcb_request_check(conexion, pedido);
    if (e) { free(e); return false; }
    return !xcb_connection_has_error(conexion);
}

static bool escuchar(void) {
    static void *lib;
    if (!lib) lib = dlopen("libxcb-xinput.so.0", RTLD_NOW | RTLD_LOCAL);
    if (!lib || !(xi = dlsym(lib, "xcb_input_id")) ||
        !(eventos = dlsym(lib, "xcb_input_xi_select_events_checked")) ||
        !(version = dlsym(lib, "xcb_input_xi_query_version")) ||
        !(respuesta = dlsym(lib, "xcb_input_xi_query_version_reply"))) return false;
    const xcb_query_extension_reply_t *ext = xcb_get_extension_data(conexion, xi);
    if (!ext || !ext->present) return false;
    extension = ext->major_opcode;
    xcb_input_xi_query_version_reply_t *v = respuesta(conexion, version(conexion, 2, 2), NULL);
    bool ok = v && v->major_version == 2 && v->minor_version >= 2;
    free(v);
    if (!ok) return false;
    // Obtener el código de Escape del mapa actual. Si cambia se corta la orden.
    const xcb_setup_t *s = xcb_get_setup(conexion);
    int n = 1 + s->max_keycode - s->min_keycode;
    if (n < 1 || n > 255) return false;
    xcb_get_keyboard_mapping_reply_t *m = xcb_get_keyboard_mapping_reply(conexion,
        xcb_get_keyboard_mapping(conexion, s->min_keycode, n), NULL);
    if (!m || !m->keysyms_per_keycode) { free(m); return false; }
    xcb_keysym_t *teclas = xcb_get_keyboard_mapping_keysyms(m);
    for (int i = 0; i < n; i++) {
        if (teclas[i * m->keysyms_per_keycode] == 0xff1b) { teclaEsc = s->min_keycode + i; break; }
    }
    free(m);
    if (!teclaEsc) return false;
    struct { xcb_input_event_mask_t cabecera; uint32_t mascara; } solicitud = {
        { XCB_INPUT_DEVICE_ALL_MASTER, 1 },
        XCB_INPUT_XI_EVENT_MASK_RAW_KEY_PRESS | XCB_INPUT_XI_EVENT_MASK_RAW_BUTTON_PRESS |
        XCB_INPUT_XI_EVENT_MASK_RAW_MOTION | XCB_INPUT_XI_EVENT_MASK_RAW_TOUCH_BEGIN
    };
    return correcto(eventos(conexion, pantalla->root, 1, &solicitud.cabecera));
}

static xcb_atom_t atomo(const char *s) {
    xcb_intern_atom_reply_t *r = xcb_intern_atom_reply(conexion, xcb_intern_atom(conexion, 1, strlen(s), s), NULL);
    xcb_atom_t a = r ? r->atom : XCB_NONE;
    free(r);
    return a;
}

static uint32_t leer(xcb_window_t w, xcb_atom_t a, xcb_atom_t tipo) {
    if (!a) return 0;
    xcb_get_property_reply_t *r = xcb_get_property_reply(conexion, xcb_get_property(conexion, 0, w, a, tipo, 0, 1), NULL);
    uint32_t valor = 0;
    if (r && r->format == 32 && r->type == tipo && r->value_len == 1 && !r->bytes_after)
        memcpy(&valor, xcb_get_property_value(r), sizeof valor);
    free(r);
    return valor;
}

static int ff_abrir(bool actuar) {
    const char *sesion = getenv("XDG_SESSION_TYPE");
    if (getenv("WAYLAND_DISPLAY") || (sesion && strcmp(sesion, "x11")) || !getenv("DISPLAY")) return FF_WAYLAND;
    int numero = 0;
    conexion = xcb_connect(NULL, &numero);
    if (!conexion || xcb_connection_has_error(conexion)) return FF_VENTANA;
    xcb_screen_iterator_t i = xcb_setup_roots_iterator(xcb_get_setup(conexion));
    while (i.rem && numero-- > 0) xcb_screen_next(&i);
    if (!i.rem) return FF_VENTANA;
    pantalla = i.data;
    activo = atomo("_NET_ACTIVE_WINDOW");
    proceso = atomo("_NET_WM_PID");
    control = actuar;
    bool vigila = escuchar();
    if (actuar) {
        if (!activo || !proceso || !vigila) return FF_MONITOR;
        if (!cargar_at()) return FF_ACCESO;
    }
    return FF_OK;
}

static void ff_cerrar(void) {
    if (botonAT) soltar(botonAT);
    if (ventanaAT) soltar(ventanaAT);
    botonAT = ventanaAT = NULL;
    if (conexion) xcb_disconnect(conexion); // Destruye también la guía y la selección de eventos.
    conexion = NULL;
    pantalla = NULL;
    teclaEsc = extension = 0;
    barra = (Rect){0};
    control = false;
}

static bool igual(Rect a, Rect b) {
    return a.x == b.x && a.y == b.y && a.ancho == b.ancho && a.alto == b.alto;
}

static bool dentro(Rect r, int x, int y) {
    return x >= r.x && y >= r.y && (int64_t)x < (int64_t)r.x + r.ancho && (int64_t)y < (int64_t)r.y + r.alto;
}

static bool medir(xcb_window_t w, Rect *r) {
    xcb_get_geometry_reply_t *g = xcb_get_geometry_reply(conexion, xcb_get_geometry(conexion, w), NULL);
    xcb_translate_coordinates_reply_t *p = xcb_translate_coordinates_reply(conexion,
        xcb_translate_coordinates(conexion, w, pantalla->root, 0, 0), NULL);
    xcb_get_window_attributes_reply_t *a = xcb_get_window_attributes_reply(conexion,
        xcb_get_window_attributes(conexion, w), NULL);
    bool ok = g && g->root == pantalla->root && p && p->same_screen && a && a->map_state == XCB_MAP_STATE_VIEWABLE;
    if (ok) *r = (Rect){p->dst_x, p->dst_y, g->width, g->height};
    free(a);
    free(g);
    free(p);
    return ok;
}

static bool en_barra(void) {
    xcb_query_pointer_reply_t *p = xcb_query_pointer_reply(conexion, xcb_query_pointer(conexion, pantalla->root), NULL);
    bool dentro_barra = p && p->same_screen && dentro(barra, p->root_x, p->root_y);
    free(p);
    return dentro_barra;
}

static int ff_entrada(void) {
    if (!conexion || xcb_connection_has_error(conexion)) return FF_MONITOR;
    // La ida y vuelta también deja en la cola la entrada anterior a esta comprobación.
    xcb_get_input_focus_reply_t *foco = xcb_get_input_focus_reply(conexion, xcb_get_input_focus(conexion), NULL);
    if (!foco) return FF_MONITOR;
    free(foco);
    for (int i = 0; i < 4096; i++) {
        xcb_generic_event_t *e = xcb_poll_for_event(conexion);
        if (!e) {
            if (ff.fase == FF_REVISAR && !ff.clic && !medir(ff.barra, &barra)) return FF_FALTA_CLIC;
            return xcb_connection_has_error(conexion) ? FF_MONITOR : FF_OK;
        }
        int tipo = e->response_type & 127;
        if (tipo == XCB_GE_GENERIC && extension) {
            xcb_input_raw_key_press_event_t *raw = (void *)e;
            if (raw->extension == extension) {
                bool esc = raw->event_type == XCB_INPUT_RAW_KEY_PRESS && raw->detail == teclaEsc;
                bool clic = raw->event_type == XCB_INPUT_RAW_BUTTON_PRESS && raw->detail == 1 &&
                    ff.fase == FF_REVISAR && en_barra();
                ff_intervenir(esc, raw->event_type == XCB_INPUT_RAW_MOTION, clic);
            }
        } else if (tipo == XCB_MAPPING_NOTIFY || !tipo) ff.fallo = FF_MONITOR;
        else if (tipo == XCB_CONFIGURE_NOTIFY || tipo == XCB_UNMAP_NOTIFY || tipo == XCB_REPARENT_NOTIFY ||
                 tipo == XCB_DESTROY_NOTIFY) ff.fallo = FF_CAMBIO;
        free(e);
    }
    return FF_MONITOR;
}

static bool admitida(void) {
    static const char *const nombres[] = {
        "Nautilus", "org.gnome.Nautilus", "Thunar", "Dolphin", "org.kde.dolphin", "Nemo", "Caja",
        "Evince", "org.gnome.Evince", "Papers", "org.gnome.Papers", "Okular", "org.kde.okular", "Atril",
        "Loupe", "org.gnome.Loupe", "Eog", "Gwenview", "VLC", "Totem", "org.gnome.Totem", "Rhythmbox"
    };
    xcb_get_property_reply_t *r = xcb_get_property_reply(conexion, xcb_get_property(conexion, 0, ff.ventana,
        XCB_ATOM_WM_CLASS, XCB_ATOM_STRING, 0, 256), NULL);
    bool ok = false;
    if (r && r->format == 8 && !r->bytes_after) {
        const char *s = xcb_get_property_value(r);
        size_t n = r->value_len, inicio = strnlen(s, n) + 1;
        if (inicio < n && strnlen(s + inicio, n - inicio) + inicio + 1 == n)
            for (size_t i = 0; i < sizeof nombres / sizeof *nombres; i++)
                if (!strcasecmp(nombres[i], s + inicio)) { ok = true; break; }
    }
    free(r);
    return ok;
}

// Recorrer el apilado real, incluidas ventanas sin gestor y decoraciones.
static bool descubierto(int x, int y) {
    if (x < 0 || y < 0 || x >= pantalla->width_in_pixels || y >= pantalla->height_in_pixels ||
        x > INT16_MAX || y > INT16_MAX) return false;
    xcb_window_t actual = pantalla->root;
    for (int i = 0; i < 12 && actual; i++) {
        xcb_translate_coordinates_reply_t *p = xcb_translate_coordinates_reply(conexion,
            xcb_translate_coordinates(conexion, pantalla->root, actual, x, y), NULL);
        actual = p && p->same_screen ? p->child : 0;
        free(p);
        if (actual == ff.ventana) return true;
    }
    return false;
}

static bool coincide_ventana(void *a) {
    void *c = componente(a);
    if (!c) return false;
    Rect *t = extension_de(c, ATSPI_COORD_TYPE_SCREEN, NULL);
    bool ok = t && (igual(*t, ventana) || igual(*t, exterior));
    liberar(t);
    soltar(c);
    return ok;
}

static bool visible(void *a, bool boton) {
    void *s = estado(a);
    if (!s) return false;
    bool si = !tiene(s, ATSPI_STATE_DEFUNCT) && !tiene(s, ATSPI_STATE_MODAL) && !tiene(s, ATSPI_STATE_EDITABLE) &&
        tiene(s, ATSPI_STATE_SHOWING) && tiene(s, ATSPI_STATE_VISIBLE) &&
        (!boton || (tiene(s, ATSPI_STATE_ENABLED) && tiene(s, ATSPI_STATE_SENSITIVE)));
    soltar(s);
    return si;
}

static void *buscar_ventana(void) {
    void *raiz = escritorio(0);
    if (!raiz) return NULL;
    uint64_t limite = ff_ahora() + 250;
    void *unica = NULL;
    int n = cantidad(raiz, NULL);
    for (int i = 0; i < n && i < 256 && ff_ahora() < limite; i++) {
        void *app = hijo(raiz, i, NULL);
        if (!app) continue;
        if (id_proceso(app, NULL) == pid) {
            int m = cantidad(app, NULL);
            bool fallo = m <= 0 || m > 128;
            for (int j = 0; j < m && !fallo && ff_ahora() < limite; j++) {
                void *v = hijo(app, j, NULL);
                if (!v) { fallo = true; break; }
                limpiar(v);
                if (rol(v, NULL) == ATSPI_ROLE_FRAME && visible(v, false) && coincide_ventana(v)) {
                    if (unica) { fallo = true; soltar(v); }
                    else unica = v;
                } else soltar(v);
            }
            if (unica && (fallo || ff_ahora() >= limite)) { soltar(unica); unica = NULL; }
            soltar(app);
            break;
        }
        soltar(app);
    }
    soltar(raiz);
    return unica;
}

static int ff_ventana(bool inicial, bool punto) {
    Rect r;
    if (!medir(ff.ventana, &r) || r.ancho != ff.ancho || r.alto != ff.alto) return FF_CAMBIO;
    uint32_t propietario = leer(ff.ventana, proceso, XCB_ATOM_CARDINAL);
    if (inicial) {
        ventana = r;
        pid = propietario;
        uint32_t mascara = XCB_EVENT_MASK_STRUCTURE_NOTIFY;
        if (!correcto(xcb_change_window_attributes_checked(conexion, ff.ventana, XCB_CW_EVENT_MASK, &mascara)))
            return FF_CAMBIO;
    }
    if (!igual(r, ventana) || pid != propietario) return FF_CAMBIO;
    if (punto && !descubierto(r.x + ff.x, r.y + ff.y)) return FF_CAMBIO;
    if (control) {
        uint32_t actual = leer(pantalla->root, activo, XCB_ATOM_WINDOW);
        if (actual != ff.ventana && actual != ff.barra) return FF_VENTANA;
        if (!pid || pid == (uint32_t)getpid() || !admitida()) return FF_PROTEGIDO;
        Rect marco = marco_x11(conexion, ff.ventana, r);
        if (inicial) exterior = marco;
        else if (!igual(exterior, marco)) return FF_CAMBIO;
        if (inicial) {
            if (!medir(ff.barra, &barra)) return FF_FALTA_CLIC;
            ventanaAT = buscar_ventana();
            if (!ventanaAT) return FF_ACCESO;
        }
    }
    return FF_OK;
}

// La ruta sólo puede contener agrupaciones nativas. Quedan fuera documentos
// web, diálogos, terminales y campos editables aunque tengan botones homónimos.
static bool ruta_valida(void *a) {
    void *p = padre(a, NULL);
    for (int i = 0; p && i < 16; i++) {
        if (p == ventanaAT) { soltar(p); return true; }
        limpiar(p);
        AtspiRole r = rol(p, NULL);
        if (r != ATSPI_ROLE_PANEL && r != ATSPI_ROLE_TOOL_BAR && r != ATSPI_ROLE_FILLER &&
            r != ATSPI_ROLE_SPLIT_PANE && r != ATSPI_ROLE_ROOT_PANE && r != ATSPI_ROLE_SCROLL_PANE &&
            r != ATSPI_ROLE_GROUPING && r != ATSPI_ROLE_LAYERED_PANE) break;
        void *siguiente = padre(p, NULL);
        soltar(p);
        p = siguiente;
    }
    if (p) soltar(p);
    return false;
}

static void *buscar_boton(int x, int y) {
    void *actual = ventanaAT;
    uint64_t limite = ff_ahora() + 200;
    for (int i = 0; i < 16 && ff_ahora() < limite; i++) {
        void *c = componente(actual);
        if (!c) break;
        void *sig = en_punto(c, x, y, ATSPI_COORD_TYPE_SCREEN, NULL);
        soltar(c);
        if (!sig || sig == actual || sig == ventanaAT) {
            if (sig) soltar(sig);
            break;
        }
        if (actual != ventanaAT) soltar(actual);
        actual = sig;
        limpiar(actual);
        AtspiRole tipo = rol(actual, NULL);
        if (tipo == ATSPI_ROLE_PUSH_BUTTON) return actual;
        if (tipo == ATSPI_ROLE_LABEL || tipo == ATSPI_ROLE_IMAGE) {
            void *b = padre(actual, NULL);
            if (b) {
                limpiar(b);
                if (rol(b, NULL) == ATSPI_ROLE_PUSH_BUTTON) { soltar(actual); return b; }
                soltar(b);
            }
            break;
        }
    }
    if (actual != ventanaAT) soltar(actual);
    return NULL;
}

static bool un_clic(void *a) {
    if (acciones(a, NULL) != 1) return false;
    char *s = verbo(a, 0, NULL);
    bool ok = s && (!strcasecmp(s, "click") || !strcasecmp(s, "press") || !strcasecmp(s, "activate"));
    liberar(s);
    return ok;
}

static int ff_identificar(bool final) {
    if (!ventanaAT) return FF_ACCESO;
    limpiar(ventanaAT);
    if (!visible(ventanaAT, false) || !coincide_ventana(ventanaAT) ||
        rol(ventanaAT, NULL) != ATSPI_ROLE_FRAME || id_proceso(ventanaAT, NULL) != pid) return FF_CAMBIO;
    int x = ventana.x + ff.x, y = ventana.y + ff.y;
    void *b = buscar_boton(x, y);
    if (!b) return FF_PROTEGIDO;
    int resultado = FF_PROTEGIDO;
    if (id_proceso(b, NULL) == pid && visible(b, true) && ruta_valida(b)) {
        void *c = componente(b), *a = accion(b);
        Rect *r = c ? extension_de(c, ATSPI_COORD_TYPE_SCREEN, NULL) : NULL;
        char *s = nombre(b, NULL);
        if (a && un_clic(a) && r && dentro(*r, x, y) && dentro(ventana, r->x, r->y) &&
            (int64_t)r->x + r->ancho <= ventana.x + ventana.ancho && (int64_t)r->y + r->alto <= ventana.y + ventana.alto) {
            resultado = ff_boton(s);
            if (final) {
                if (botonAT != b || !igual(marcoBoton, *r)) resultado = FF_CAMBIO;
            } else if (resultado >= 10) {
                marcoBoton = *r;
                botonAT = b;
                b = NULL;
            }
        }
        if (c) soltar(c);
        if (a) soltar(a);
        liberar(s);
        liberar(r);
    }
    if (b) soltar(b);
    return resultado;
}

static int ff_apretar(void) {
    void *a = accion(botonAT);
    if (!a) return FF_CAMBIO;
    int r = un_clic(a) ? ff_ventana(false, true) : FF_CAMBIO;
    if (r == FF_OK) r = ff_guardia(false);
    if (r == FF_OK && !apretar(a, 0, NULL)) r = FF_INCIERTO;
    soltar(a);
    return r;
}

// La forma visible es un aro y la de entrada está vacía. Si el servidor no
// ofrece SHAPE, jamás mostrar una ventana opaca o que intercepte el ratón.
static int ff_mostrar(void) {
    static void *lib;
    if (!lib) lib = dlopen("libxcb-shape.so.0", RTLD_NOW | RTLD_LOCAL);
    if (!lib || !(forma = dlsym(lib, "xcb_shape_rectangles_checked"))) return FF_DIBUJO;
    typeof(xcb_shape_query_version) *version_forma = dlsym(lib, "xcb_shape_query_version");
    typeof(xcb_shape_query_version_reply) *respuesta_forma = dlsym(lib, "xcb_shape_query_version_reply");
    if (!version_forma || !respuesta_forma) return FF_DIBUJO;
    xcb_shape_query_version_reply_t *v = respuesta_forma(conexion, version_forma(conexion), NULL);
    bool entrada_vacia = v && v->major_version == 1 && v->minor_version >= 1;
    free(v);
    if (!entrada_vacia) return FF_DIBUJO;
    xcb_alloc_color_reply_t *color = xcb_alloc_color_reply(conexion,
        xcb_alloc_color(conexion, pantalla->default_colormap, 0x4747, 0xffff, 0xe0e0), NULL);
    if (!color) return FF_DIBUJO;
    uint32_t valores[] = {color->pixel, 1};
    free(color);
    xcb_window_t aro = xcb_generate_id(conexion);
    if (!correcto(xcb_create_window_checked(conexion, XCB_COPY_FROM_PARENT, aro, pantalla->root,
        ventana.x + ff.x - 22, ventana.y + ff.y - 22, 45, 45, 0, XCB_WINDOW_CLASS_INPUT_OUTPUT,
        pantalla->root_visual, XCB_CW_BACK_PIXEL | XCB_CW_OVERRIDE_REDIRECT, valores))) return FF_DIBUJO;
    xcb_rectangle_t filas[90];
    unsigned n = 0;
    for (int y = -22; y <= 22; y++) {
        int a = 22, b = 0;
        while (a * a + y * y > 22 * 22) a--;
        while (b * b + y * y < 16 * 16) b++;
        if (!b) filas[n++] = (xcb_rectangle_t){22 - a, y + 22, 2 * a + 1, 1};
        else {
            filas[n++] = (xcb_rectangle_t){22 - a, y + 22, a - b + 1, 1};
            filas[n++] = (xcb_rectangle_t){22 + b, y + 22, a - b + 1, 1};
        }
    }
    if (!correcto(forma(conexion, XCB_SHAPE_SO_SET, XCB_SHAPE_SK_INPUT, XCB_CLIP_ORDERING_UNSORTED, aro, 0, 0, 0, NULL)) ||
        !correcto(forma(conexion, XCB_SHAPE_SO_SET, XCB_SHAPE_SK_BOUNDING, XCB_CLIP_ORDERING_UNSORTED, aro, 0, 0, n, filas)) ||
        !correcto(xcb_map_window_checked(conexion, aro))) return FF_DIBUJO;
    return FF_OK;
}
