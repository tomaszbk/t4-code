// WebKit dibuja en ventanas de GTK fuera de pantalla. Solo el proceso del chat
// conoce T3 y la URL firmada. El visor recibe un documento y una clave local.
#define _GNU_SOURCE
#include "html-canal.h"
#include <glib-unix.h>
#include <json-c/json.h>
#include <math.h>
#include <string.h>
#include <webkit2/webkit2.h>

enum { MAX_VISTAS = 8 };
typedef struct {
    uint64_t clave;
    GBytes *datos;
    char *url;
    GtkWidget *ventana, *web;
    int w, h;
    bool conservar, cargada, fallo, pulsado, cambio, pendiente;
    guint captura, plazo;
    gint64 proxima;
    GdkPixbuf *ultimo;
} Vista;

// Los documentos del próximo plano pueden llegar antes de retirar los del anterior.
static Vista vistas[2 * MAX_VISTAS];
static WebKitWebContext *contexto;

static Vista *buscar(uint64_t clave) {
    for (size_t i = 0; i < G_N_ELEMENTS(vistas); i++)
        if (vistas[i].clave == clave) return &vistas[i];
    return NULL;
}

static void avisar(int tipo, uint64_t clave, int valor) {
    Paquete p = {.tipo = tipo, .clave = clave, .ancho = valor};
    if (!mandar_html(CANAL_HTML, p, NULL, -1)) gtk_main_quit();
}

static void fallar(Vista *v) {
    if (v->fallo) return;
    v->fallo = true;
    g_clear_handle_id(&v->plazo, g_source_remove);
    if (v->ventana) gtk_widget_hide(v->ventana);
    avisar(FALLO, v->clave, 0);
}

static gboolean sin_cuadro(gpointer dato) {
    Vista *v = dato;
    v->plazo = 0;
    fallar(v);
    return G_SOURCE_REMOVE;
}

static void retirar(Vista *v) {
    g_clear_handle_id(&v->plazo, g_source_remove);
    if (v->captura) g_source_remove(v->captura);
    if (v->web) {
        g_object_set_data(G_OBJECT(v->web), "vista", NULL);
        g_signal_handlers_disconnect_by_data(v->web, v);
        gtk_widget_destroy(v->ventana);
    }
    g_clear_pointer(&v->datos, g_bytes_unref);
    g_clear_object(&v->ultimo);
    g_free(v->url);
    *v = (Vista){0};
}

static const char politica[] =
    "sandbox allow-scripts; default-src 'none'; base-uri 'none'; form-action 'none'; "
    "script-src 'unsafe-inline'; style-src 'unsafe-inline'; img-src data: blob:; "
    "media-src data: blob:; font-src data:; frame-src 'none'; connect-src 'none'; worker-src 'none'";

static void servir(WebKitURISchemeRequest *pedido, gpointer dato) {
    (void)dato;
    WebKitWebView *web = webkit_uri_scheme_request_get_web_view(pedido);
    Vista *v = web ? g_object_get_data(G_OBJECT(web), "vista") : NULL;
    if (!v || !v->datos || g_strcmp0(webkit_uri_scheme_request_get_uri(pedido), v->url)) {
        g_autoptr(GError) error = g_error_new_literal(G_IO_ERROR, G_IO_ERROR_PERMISSION_DENIED, "Sin acceso");
        webkit_uri_scheme_request_finish_error(pedido, error);
        return;
    }
    g_autoptr(GInputStream) entrada = g_memory_input_stream_new_from_bytes(v->datos);
    WebKitURISchemeResponse *r = webkit_uri_scheme_response_new(entrada, g_bytes_get_size(v->datos));
    g_clear_pointer(&v->datos, g_bytes_unref);
    SoupMessageHeaders *campos = soup_message_headers_new(SOUP_MESSAGE_HEADERS_RESPONSE);
    soup_message_headers_append(campos, "Content-Type", "text/html; charset=utf-8");
    soup_message_headers_append(campos, "Content-Security-Policy", politica);
    soup_message_headers_append(campos, "Referrer-Policy", "no-referrer");
    soup_message_headers_append(campos, "Cache-Control", "no-store");
    soup_message_headers_append(campos, "X-DNS-Prefetch-Control", "off");
    webkit_uri_scheme_response_set_status(r, 200, NULL);
    webkit_uri_scheme_response_set_content_type(r, "text/html; charset=utf-8");
    webkit_uri_scheme_response_set_http_headers(r, campos); // WebKit se queda con los campos.
    webkit_uri_scheme_request_finish_with_response(pedido, r);
    g_object_unref(r);
}

static gboolean decidir(WebKitWebView *web, WebKitPolicyDecision *d, WebKitPolicyDecisionType tipo, Vista *v) {
    (void)web;
    bool permitir = false;
    if (tipo == WEBKIT_POLICY_DECISION_TYPE_NAVIGATION_ACTION && v->datos) {
        WebKitNavigationAction *a = webkit_navigation_policy_decision_get_navigation_action(WEBKIT_NAVIGATION_POLICY_DECISION(d));
        permitir = !g_strcmp0(webkit_uri_request_get_uri(webkit_navigation_action_get_request(a)), v->url);
    } else if (tipo == WEBKIT_POLICY_DECISION_TYPE_RESPONSE) {
        WebKitResponsePolicyDecision *r = WEBKIT_RESPONSE_POLICY_DECISION(d);
        permitir = webkit_response_policy_decision_is_main_frame_main_resource(r) &&
            !g_strcmp0(webkit_uri_response_get_uri(webkit_response_policy_decision_get_response(r)), v->url);
    }
    if (permitir) webkit_policy_decision_use(d);
    else webkit_policy_decision_ignore(d);
    return TRUE;
}

static gboolean sin_permiso(WebKitWebView *web, WebKitPermissionRequest *pedido, gpointer dato) {
    (void)web; (void)dato;
    webkit_permission_request_deny(pedido);
    return TRUE;
}

static gboolean sin_archivos(WebKitWebView *web, WebKitFileChooserRequest *pedido, gpointer dato) {
    (void)web; (void)dato;
    webkit_file_chooser_request_cancel(pedido);
    return TRUE;
}

static gboolean sin_selector(WebKitWebView *web, WebKitColorChooserRequest *pedido, gpointer dato) {
    (void)web; (void)dato;
    webkit_color_chooser_request_cancel(pedido);
    return TRUE;
}

static void sin_descarga(WebKitWebContext *ctx, WebKitDownload *descarga, gpointer dato) {
    (void)ctx; (void)dato;
    webkit_download_cancel(descarga);
}

static gboolean sin_dialogo(WebKitWebView *web, gpointer pedido, gpointer dato) {
    (void)web; (void)pedido; (void)dato;
    return TRUE;
}

static gboolean error_carga(WebKitWebView *web, WebKitLoadEvent etapa, const char *url, GError *error, Vista *v) {
    (void)web; (void)etapa; (void)url;
    if (!g_error_matches(error, WEBKIT_NETWORK_ERROR, WEBKIT_NETWORK_ERROR_CANCELLED) &&
        !g_error_matches(error, WEBKIT_POLICY_ERROR, WEBKIT_POLICY_ERROR_FRAME_LOAD_INTERRUPTED_BY_POLICY_CHANGE))
        fallar(v);
    return TRUE;
}

static void terminado(WebKitWebView *web, WebKitWebProcessTerminationReason motivo, Vista *v) {
    (void)web; (void)motivo;
    fallar(v);
}

static void carga(WebKitWebView *web, WebKitLoadEvent etapa, Vista *v) {
    if (etapa == WEBKIT_LOAD_FINISHED && !v->fallo) {
        v->cargada = true;
        gtk_widget_queue_draw(GTK_WIDGET(web));
    }
}

static bool enviar(Vista *v, GdkPixbuf *foto) {
    size_t fila = 4 * v->w;
    Paquete p = {.tipo = CUADRO, .clave = v->clave, .ancho = v->w, .alto = v->h, .largo = fila * v->h};
    int fd = memoria_html(p.largo);
    if (fd < 0) return false;
    guint8 *rgba = mmap(NULL, p.largo, PROT_WRITE, MAP_SHARED, fd, 0);
    bool ok = rgba != MAP_FAILED;
    if (ok) {
        const guint8 *pixeles = gdk_pixbuf_read_pixels(foto);
        int salto = gdk_pixbuf_get_rowstride(foto);
        for (int y = 0; y < v->h; y++) memcpy(rgba + y * fila, pixeles + y * salto, fila);
        // El canal sella la memoria contra escritura antes de pasarla al chat.
        ok = !munmap(rgba, p.largo) && mandar_html(CANAL_HTML, p, NULL, fd);
    }
    close(fd);
    return ok;
}

static gboolean capturar(gpointer dato) {
    Vista *v = dato;
    v->captura = 0;
    if (!v->w || v->fallo) return G_SOURCE_REMOVE;
    v->cambio = false;
    v->proxima = g_get_monotonic_time() + G_USEC_PER_SEC / 24;
    g_autoptr(GdkPixbuf) foto = gtk_offscreen_window_get_pixbuf(GTK_OFFSCREEN_WINDOW(v->ventana));
    if (!foto) { fallar(v); return G_SOURCE_REMOVE; }
    // Al redimensionar todavía puede estar el dibujo del plano anterior.
    if (gdk_pixbuf_get_width(foto) != v->w || gdk_pixbuf_get_height(foto) != v->h) return G_SOURCE_REMOVE;
    if (!gdk_pixbuf_get_has_alpha(foto)) {
        GdkPixbuf *rgba = gdk_pixbuf_add_alpha(foto, FALSE, 0, 0, 0);
        if (!rgba) { fallar(v); return G_SOURCE_REMOVE; }
        g_object_unref(foto);
        foto = rgba;
    }
    if (v->ultimo && gdk_pixbuf_get_width(v->ultimo) == v->w && gdk_pixbuf_get_height(v->ultimo) == v->h &&
        gdk_pixbuf_get_rowstride(v->ultimo) == gdk_pixbuf_get_rowstride(foto) &&
        !memcmp(gdk_pixbuf_read_pixels(v->ultimo), gdk_pixbuf_read_pixels(foto), gdk_pixbuf_get_byte_length(foto)))
        return G_SOURCE_REMOVE;
    if (enviar(v, foto)) {
        g_clear_handle_id(&v->plazo, g_source_remove);
        v->pendiente = true;
        g_set_object(&v->ultimo, foto);
    } else fallar(v);
    return G_SOURCE_REMOVE;
}

// Los repintados se agrupan hasta que el chat retire el cuadro anterior.
static void programar(Vista *v) {
    if (!v->w || !v->cargada || v->fallo || !v->cambio || v->captura || v->pendiente) return;
    gint64 espera = v->proxima - g_get_monotonic_time();
    v->captura = g_timeout_add(MAX(1, (espera + 999) / 1000), capturar, v);
}

static gboolean dibujo(GtkWidget *web, cairo_t *cr, Vista *v) {
    (void)web; (void)cr;
    v->cambio = true;
    programar(v);
    return FALSE;
}

// El resultado sigue en puntos hasta salir del mundo aislado. Al canal solo
// vuelve la parte del movimiento original que no entró en ningún contenedor.
static void resto(GObject *obj, GAsyncResult *res, gpointer dato) {
    g_autoptr(JSCValue) r = webkit_web_view_call_async_javascript_function_finish(WEBKIT_WEB_VIEW(obj), res, NULL);
    Vista *v = g_object_get_data(obj, "vista");
    if (!v || !v->w || v->fallo) return;
    int dy = GPOINTER_TO_INT(dato);
    double d = r && jsc_value_is_number(r) ? jsc_value_to_double(r) * 16 : dy;
    if (!isfinite(d)) d = dy;
    int sobra = lround(CLAMP(d, MIN(0, dy), MAX(0, dy)));
    if (sobra) avisar(RUEDA, v->clave, sobra);
}

static void desplazar(Vista *v, int x, int y, int dy) {
    if (!dy) return;
    static const char script[] =
        "let n=document.elementFromPoint(x,y), root=document.scrollingElement;"
        "while(n && n!==root){"
        " if(n.scrollHeight>n.clientHeight && /^(auto|scroll|overlay)$/.test(getComputedStyle(n).overflowY)){"
        "  let a=n.scrollTop;n.scrollTop=a+d;d-=n.scrollTop-a;}"
        " n=n.parentElement;}"
        "if(root){let a=root.scrollTop;root.scrollTop=a+d;d-=root.scrollTop-a;}return d;";
    g_autoptr(GVariant) args = g_variant_ref_sink(g_variant_new_parsed(
        "{'x': <%i>, 'y': <%i>, 'd': <%d>}", x, y, dy / 16.0));
    webkit_web_view_call_async_javascript_function(WEBKIT_WEB_VIEW(v->web), script, -1, args,
        "t4-rueda", NULL, NULL, resto, GINT_TO_POINTER(dy));
}

static GdkEvent *evento(Vista *v, GdkEventType tipo) {
    GdkEvent *e = gdk_event_new(tipo);
    e->any.window = g_object_ref(gtk_widget_get_window(v->web));
    GdkSeat *s = gdk_display_get_default_seat(gtk_widget_get_display(v->web));
    bool teclado = tipo == GDK_KEY_PRESS || tipo == GDK_KEY_RELEASE || tipo == GDK_FOCUS_CHANGE;
    gdk_event_set_device(e, teclado ? gdk_seat_get_keyboard(s) : gdk_seat_get_pointer(s));
    return e;
}

// Una ventana fuera de pantalla no recibe el foco del escritorio.
static void foco(Vista *v, bool entrar) {
    if (entrar) gtk_widget_grab_focus(v->web);
    else gtk_window_set_focus(GTK_WINDOW(v->ventana), NULL);
    if (gtk_widget_has_focus(v->web) == entrar) return;
    GdkEvent *e = evento(v, GDK_FOCUS_CHANGE);
    e->focus_change.in = entrar;
    gtk_widget_send_focus_change(v->web, e);
    gdk_event_free(e);
}

static void puntero(Vista *v, GdkEventType tipo, int x, int y, guint estado) {
    if (tipo == GDK_BUTTON_PRESS) foco(v, true);
    if (tipo == GDK_BUTTON_RELEASE && !v->pulsado) return;
    if (v->pulsado) estado |= GDK_BUTTON1_MASK;
    GdkEvent *e = evento(v, tipo);
    guint32 t = g_get_monotonic_time() / 1000;
    if (tipo == GDK_MOTION_NOTIFY) {
        e->motion.time = t;
        e->motion.state = estado;
        e->motion.x = e->motion.x_root = x;
        e->motion.y = e->motion.y_root = y;
    } else if (tipo == GDK_LEAVE_NOTIFY) {
        e->crossing.time = t;
        e->crossing.state = estado;
        e->crossing.x = e->crossing.y = -1;
        e->crossing.mode = GDK_CROSSING_NORMAL;
        e->crossing.detail = GDK_NOTIFY_NONLINEAR;
    } else {
        e->button.time = t;
        e->button.state = estado;
        e->button.button = 1;
        e->button.x = e->button.x_root = x;
        e->button.y = e->button.y_root = y;
        v->pulsado = tipo == GDK_BUTTON_PRESS;
    }
    gtk_widget_event(v->web, e);
    gdk_event_free(e);
}

static void desenfocar(Vista *v) {
    puntero(v, GDK_BUTTON_RELEASE, -1, -1, 0);
    puntero(v, GDK_LEAVE_NOTIFY, -1, -1, 0);
    foco(v, false);
}

static void tecla(Vista *v, const char *nombre, guint estado) {
    static const char *const nombres[] = {"Tab", "Enter", "BackSpace", "Delete", "Left", "Right",
        "Up", "Down", "Home", "End", "Page_Up", "Page_Down", "space", "Escape", NULL};
    if (!g_strv_contains(nombres, nombre)) return;
    guint valor = !strcmp(nombre, "Enter") ? GDK_KEY_Return : gdk_keyval_from_name(nombre);
    if (valor == GDK_KEY_Tab && estado) valor = GDK_KEY_ISO_Left_Tab;
    GdkKeymap *mapa = gdk_keymap_get_for_display(gtk_widget_get_display(v->web));
    g_autofree GdkKeymapKey *claves = NULL;
    int n = 0;
    gdk_keymap_get_entries_for_keyval(mapa, valor, &claves, &n);
    for (int i = 0; i < 2; i++) {
        GdkEvent *e = evento(v, i ? GDK_KEY_RELEASE : GDK_KEY_PRESS);
        e->key.time = g_get_monotonic_time() / 1000;
        e->key.state = estado;
        e->key.keyval = valor;
        if (n) {
            e->key.hardware_keycode = claves[0].keycode;
            e->key.group = claves[0].group;
        }
        e->key.string = g_strdup(!strcmp(nombre, "space") ? " " : valor == GDK_KEY_Return ? "\r" : "");
        e->key.length = strlen(e->key.string);
        gtk_widget_event(v->web, e);
        gdk_event_free(e);
    }
}

static uint64_t clave_de(json_object *j) { return json_object_get_uint64(json_object_object_get(j, "clave")); }
static int entero(json_object *j, const char *k) { return json_object_get_int(json_object_object_get(j, k)); }
static const char *cadena(json_object *j, const char *k) {
    json_object *s = json_object_object_get(j, k);
    return json_object_is_type(s, json_type_string) ? json_object_get_string(s) : "";
}

static void entrada(json_object *j) {
    Vista *v = buscar(clave_de(j));
    if (!v || !v->w || v->fallo || !v->cargada) return;
    const char *tipo = cadena(j, "tipo");
    int x = entero(j, "x"), y = entero(j, "y");
    guint estado = entero(j, "shift") ? GDK_SHIFT_MASK : 0;
    if (!strcmp(tipo, "pulsar")) puntero(v, GDK_BUTTON_PRESS, x, y, estado);
    else if (!strcmp(tipo, "soltar")) puntero(v, GDK_BUTTON_RELEASE, x, y, estado);
    else if (!strcmp(tipo, "mover")) puntero(v, GDK_MOTION_NOTIFY, x, y, estado);
    else if (!strcmp(tipo, "cancelar")) puntero(v, GDK_BUTTON_RELEASE, -1, -1, estado);
    else if (!strcmp(tipo, "salir")) puntero(v, GDK_LEAVE_NOTIFY, x, y, estado);
    else if (!strcmp(tipo, "desenfocar")) desenfocar(v);
    else if (!strcmp(tipo, "rueda")) {
        int dy = entero(j, "dy");
        desplazar(v, x, y, CLAMP(dy, -64000, 64000));
    } else if (!strcmp(tipo, "tecla")) tecla(v, cadena(j, "tecla"), estado);
    else if (!strcmp(tipo, "texto"))
        webkit_web_view_execute_editing_command_with_argument(WEBKIT_WEB_VIEW(v->web), "InsertText", cadena(j, "texto"));
}

static void abrir(Vista *v) {
    g_autofree char *id = g_uuid_string_random();
    v->url = g_strdup_printf("t4-html://%s/preview.html", id);
    v->ventana = gtk_offscreen_window_new();
    v->web = webkit_web_view_new_with_context(contexto);
    WebKitSettings *s = webkit_web_view_get_settings(WEBKIT_WEB_VIEW(v->web));
    webkit_settings_set_hardware_acceleration_policy(s, WEBKIT_HARDWARE_ACCELERATION_POLICY_NEVER);
    webkit_settings_set_javascript_can_open_windows_automatically(s, FALSE);
    webkit_settings_set_media_playback_requires_user_gesture(s, TRUE);
    webkit_settings_set_enable_fullscreen(s, FALSE);
    webkit_settings_set_enable_webrtc(s, FALSE);
    g_object_set_data(G_OBJECT(v->web), "vista", v);
    g_signal_connect(v->web, "decide-policy", G_CALLBACK(decidir), v);
    g_signal_connect(v->web, "permission-request", G_CALLBACK(sin_permiso), v);
    g_signal_connect(v->web, "run-file-chooser", G_CALLBACK(sin_archivos), v);
    g_signal_connect(v->web, "run-color-chooser", G_CALLBACK(sin_selector), v);
    g_signal_connect(v->web, "script-dialog", G_CALLBACK(sin_dialogo), v);
    g_signal_connect(v->web, "print", G_CALLBACK(sin_dialogo), v);
    g_signal_connect(v->web, "load-failed", G_CALLBACK(error_carga), v);
    g_signal_connect(v->web, "web-process-terminated", G_CALLBACK(terminado), v);
    g_signal_connect(v->web, "load-changed", G_CALLBACK(carga), v);
    g_signal_connect(v->web, "draw", G_CALLBACK(dibujo), v);
    gtk_container_add(GTK_CONTAINER(v->ventana), v->web);
}

static void acomodar(Vista *v, int w, int h) {
    if (v->fallo || (v->w == w && v->h == h)) return;
    if (w < 0 || h < 0 || w > 4096 || h > 2048) return fallar(v);
    if (!w || !h) {
        if (v->w) {
            g_clear_handle_id(&v->plazo, g_source_remove);
            desenfocar(v);
            gtk_widget_hide(v->ventana);
            v->w = v->h = 0;
        }
        return;
    }
    bool nueva = !v->web;
    if (nueva) abrir(v);
    v->w = w;
    v->h = h;
    gtk_widget_set_size_request(v->ventana, w, h);
    gtk_window_resize(GTK_WINDOW(v->ventana), w, h);
    gtk_widget_show_all(v->ventana);
    // Solo el primer cuadro tiene plazo. Cambiar de tamaño no lo renueva.
    if (!v->ultimo && !v->plazo) v->plazo = g_timeout_add(20000, sin_cuadro, v);
    if (nueva) webkit_web_view_load_uri(WEBKIT_WEB_VIEW(v->web), v->url);
    else gtk_widget_queue_draw(v->web);
}

static void plano(json_object *lista) {
    static int oscuro = -1;
    size_t n = json_object_array_length(lista);
    for (size_t i = 0; i < n; i++) {
        json_object *m = json_object_array_get_idx(lista, i);
        uint64_t clave = clave_de(m);
        Vista *v = buscar(clave);
        if (clave && i < MAX_VISTAS && v) v->conservar = true;
        else if (clave) avisar(FALLO, clave, 0);
    }
    for (size_t i = 0; i < G_N_ELEMENTS(vistas); i++) {
        Vista *v = &vistas[i];
        if (v->clave && !v->conservar) retirar(v);
        v->conservar = false;
    }
    for (size_t i = 0; i < MIN(n, MAX_VISTAS); i++) {
        json_object *m = json_object_array_get_idx(lista, i);
        Vista *v = buscar(clave_de(m));
        if (!v || !v->clave) continue;
        int tema = entero(m, "oscuro");
        if (oscuro != tema) {
            oscuro = tema;
            g_object_set(gtk_settings_get_default(), "gtk-application-prefer-dark-theme", oscuro, NULL);
        }
        acomodar(v, entero(m, "w"), entero(m, "h"));
    }
}

static void documento(Paquete p, int fd) {
    Vista *v = buscar(0);
    if (!v || buscar(p.clave) || !p.largo || p.largo > HTML_MAX) return avisar(FALLO, p.clave, 0);
    v->clave = p.clave;
    g_autoptr(GMappedFile) archivo = g_mapped_file_new_from_fd(fd, FALSE, NULL);
    if (!archivo) return fallar(v);
    v->datos = g_mapped_file_get_bytes(archivo);
}

static gboolean recibir(gint canal, GIOCondition condicion, gpointer dato) {
    (void)dato;
    if (condicion & (G_IO_HUP | G_IO_ERR | G_IO_NVAL)) goto cerrar;
    Paquete p;
    char texto[DATOS_MAX + 1];
    int fd;
    int r = recibir_html(canal, &p, texto, &fd);
    if (r < 0) goto cerrar;
    if (!r) return G_SOURCE_CONTINUE;
    if (fd >= 0) {
        bool valido = p.tipo == DOCUMENTO && p.clave;
        if (valido) documento(p, fd);
        close(fd);
        if (!valido) goto cerrar;
    } else if (p.tipo == RECIBIDO && !p.largo && p.clave) {
        Vista *v = buscar(p.clave);
        if (v) {
            v->pendiente = false;
            programar(v);
        }
    } else {
        texto[p.largo] = 0;
        json_object *j = json_tokener_parse(texto);
        if (p.tipo == PLANO && json_object_is_type(j, json_type_array)) plano(j);
        else if (p.tipo == ENTRADA && json_object_is_type(j, json_type_object)) entrada(j);
        else { json_object_put(j); goto cerrar; }
        json_object_put(j);
    }
    return G_SOURCE_CONTINUE;
cerrar:
    gtk_main_quit();
    return G_SOURCE_REMOVE;
}

int main(int argc, char **argv) {
    if (fcntl(CANAL_HTML, F_SETFD, FD_CLOEXEC) < 0) return 1;
    g_setenv("GDK_SCALE", "1", TRUE);
    g_setenv("GDK_DPI_SCALE", "1", TRUE);
    g_unsetenv("WEBKIT_DISABLE_SANDBOX_THIS_IS_DANGEROUS");
    g_unsetenv("WEBKIT_INSPECTOR_SERVER");
    g_unsetenv("WEBKIT_INSPECTOR_HTTP_SERVER");
    if (!gtk_init_check(&argc, &argv)) return 1;
    contexto = webkit_web_context_new_ephemeral();
    webkit_web_context_set_sandbox_enabled(contexto, TRUE);
    if (!webkit_web_context_get_sandbox_enabled(contexto)) return 1;
    webkit_web_context_register_uri_scheme(contexto, "t4-html", servir, NULL, NULL);
    g_signal_connect(contexto, "download-started", G_CALLBACK(sin_descarga), NULL);
    g_unix_fd_add(CANAL_HTML, G_IO_IN | G_IO_HUP | G_IO_ERR | G_IO_NVAL, recibir, NULL);
    if (!mandar_html(CANAL_HTML, (Paquete){.tipo = INICIADO}, NULL, -1)) return 1;
    gtk_main();
    close(CANAL_HTML);
    for (size_t i = 0; i < G_N_ELEMENTS(vistas); i++) if (vistas[i].clave) retirar(&vistas[i]);
    g_object_unref(contexto);
    return 0;
}
