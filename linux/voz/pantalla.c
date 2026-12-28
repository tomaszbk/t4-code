// La ventana elegida es la única fuente. Conservar en memoria los instantes
// anteriores a la transcripción y escribir solo las fotos pedidas.
#include "voz.h"
#include <gdk/gdkx.h>
#include <string.h>

typedef struct {
    GBytes *png;
    int64_t desde, hasta;
    unsigned long ventana;
    int ancho, alto;
    gboolean usada;
} Foto;

enum { FOTOS = 180, MEMORIA = 64 * 1024 * 1024 };
static Foto historial[FOTOS];
static unsigned total;
static size_t bytes;
static Cuadro ultimo;
static int64_t limite;

cairo_surface_t *lienzo(int ancho, int alto) {
    double escala = MIN(1., 1600. / MAX(ancho, alto));
    return cairo_image_surface_create(CAIRO_FORMAT_RGB24, MAX(1, (int)(ancho * escala)), MAX(1, (int)(alto * escala)));
}

static void quitar_primera(void) {
    bytes -= g_bytes_get_size(historial[0].png);
    g_bytes_unref(historial[0].png);
    memmove(historial, historial + 1, --total * sizeof *historial);
}

static GBytes *comprimir(Cuadro c) {
    GdkPixbuf *p = gdk_pixbuf_get_from_surface(c.imagen, 0, 0, cairo_image_surface_get_width(c.imagen),
                                              cairo_image_surface_get_height(c.imagen));
    if (!p) return NULL;
    char *datos = NULL;
    size_t n = 0;
    gboolean ok = gdk_pixbuf_save_to_buffer(p, &datos, &n, "png", NULL, "compression", "1", NULL);
    g_object_unref(p);
    return ok ? g_bytes_new_take(datos, n) : NULL;
}

static Foto *agregar(Cuadro c, GBytes *png) {
    if (total) {
        Foto *anterior = &historial[total - 1];
        if (anterior->ventana == c.ventana && anterior->ancho == c.ancho && anterior->alto == c.alto &&
            g_bytes_equal(anterior->png, png)) {
            anterior->hasta = c.ms;
            g_bytes_unref(png);
            return anterior;
        }
    }
    size_t n = g_bytes_get_size(png);
    while (total && (total >= FOTOS || bytes + n > MEMORIA || historial[0].hasta + 90000 < c.ms)) quitar_primera();
    bytes += n;
    Foto *f = &historial[total++];
    *f = (Foto){png, c.ms, c.ms, c.ventana, c.ancho, c.alto, FALSE};
    return f;
}

void recibir(Cuadro cuadro, const char *nombre, const char *aviso) {
    if (voz.fin || voz.pausa) { cairo_surface_destroy(cuadro.imagen); return; }
    GBytes *png = comprimir(cuadro);
    if (!png) {
        cairo_surface_destroy(cuadro.imagen);
        falla_pantalla("Could not encode this window.");
        return;
    }
    if (ultimo.imagen) cairo_surface_destroy(ultimo.imagen);
    ultimo = cuadro;
    agregar(cuadro, png);
    if (!voz.compartiendo) {
        voz.compartiendo = TRUE;
        si_no("pantalla", TRUE);
    }
    barra_pantalla(nombre, aviso);
}

Cuadro ultimo_cuadro(void) {
    Cuadro c = ultimo;
    if (c.imagen) cairo_surface_reference(c.imagen);
    return c;
}

void dejar_pantalla(gboolean conservar) {
    anotar_cerrar(conservar);
    x11_cerrar();
    portal_cerrar();
    if (ultimo.imagen) cairo_surface_destroy(ultimo.imagen);
    ultimo = (Cuadro){0};
    if (!conservar) while (total) quitar_primera();
    if (voz.compartiendo) {
        limite = ahora();
        voz.compartiendo = FALSE;
        json_object *j = evento("pantalla");
        json_object_object_add(j, "si", json_object_new_boolean(FALSE));
        json_object_object_add(j, "alTerminar", json_object_new_boolean(conservar && !voz.pausa));
        emitir(j);
    }
    barra_pantalla(NULL, NULL);
}

void falla_pantalla(const char *mensaje) {
    dejar_pantalla(FALSE);
    if (mensaje) error(mensaje);
}

static gboolean wayland(void) {
    // En Wayland, aunque GTK esté sobre XWayland, la elección es del portal.
    const char *w = g_getenv("WAYLAND_DISPLAY");
    return !GDK_IS_X11_DISPLAY(gdk_display_get_default()) || (w && *w) ||
           !g_strcmp0(g_getenv("XDG_SESSION_TYPE"), "wayland");
}

void compartir(void) {
    if (voz.compartiendo) { dejar_pantalla(FALSE); return; }
    if (voz.pausa || voz.dictado || voz.fin) return;
    if (wayland()) portal_abrir();
    else x11_elegir();
}

static void enviar(const char *pedido, Foto *f) {
    json_object *j = evento("foto");
    json_object_object_add(j, "pedido", json_object_new_string(pedido));
    if (f) {
        size_t n;
        const void *datos = g_bytes_get_data(f->png, &n);
        char *ruta = guardar("png", datos, n);
        if (ruta) {
            json_object_object_add(j, "ruta", json_object_new_string(ruta));
            f->usada = TRUE;
            g_free(ruta);
        } else f = NULL;
    }
    json_object_object_add(j, "ventana", json_object_new_int64(f ? f->ventana : 0));
    json_object_object_add(j, "ancho", json_object_new_int(f ? f->ancho : 0));
    json_object_object_add(j, "alto", json_object_new_int(f ? f->alto : 0));
    json_object_object_add(j, "barra", json_object_new_int64(x11_barra()));
    emitir(j);
}

void foto_control(const char *pedido, Cuadro cuadro) {
    if (!cuadro.imagen) { enviar(pedido, NULL); return; }
    GBytes *png = comprimir(cuadro);
    cairo_surface_destroy(cuadro.imagen);
    Foto f = {.png = png, .ventana = cuadro.ventana, .ancho = cuadro.ancho, .alto = cuadro.alto};
    enviar(pedido, png ? &f : NULL);
    if (png) g_bytes_unref(png);
}

void guardar_dibujo(Cuadro cuadro) {
    GBytes *png = comprimir(cuadro);
    if (png) enviar("", agregar(cuadro, png));
    else error("Could not save the drawing.");
}

void foto(const char *pedido, int64_t ms) {
    if (g_str_has_prefix(pedido, "ff-")) {
        // Una orden de control no reutiliza ni el historial ni las marcas.
        if (voz.compartiendo && !voz.pausa && !voz.fin && ultimo.ventana && !wayland())
            x11_capturar(pedido);
        else enviar(pedido, NULL);
        return;
    }
    if (!*pedido) {
        if (voz.compartiendo && total && !voz.pausa && !voz.fin) enviar("", &historial[total - 1]);
        else enviar("", NULL);
        return;
    }
    Foto *cerca = NULL;
    if (total && ms >= historial[0].desde && ms <= (voz.compartiendo ? ahora() : limite)) {
        for (unsigned i = total; i > 0; i--) {
            Foto *f = &historial[i - 1];
            if (ms < f->desde) continue;
            // Nunca tomar una ventana que cambió después de la frase.
            if (ms - f->hasta <= 1500 && !f->usada) {
                cerca = f;
                for (unsigned k = 0; k < total; k++) {
                    Foto *otra = &historial[k];
                    if (otra->usada && otra->hasta + 2500 >= ms && otra->desde <= ms + 2500 &&
                        g_bytes_equal(f->png, otra->png)) cerca = NULL;
                }
            }
            break;
        }
    }
    enviar(pedido, cerca);
}
