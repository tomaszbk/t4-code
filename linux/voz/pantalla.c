// Conservar en memoria los cuadros de la fuente elegida anteriores a la
// transcripción y escribir solo las fotos pedidas.
#include "voz.h"
#include <gdk/gdkx.h>
#include <string.h>

typedef struct {
    GBytes *png;
    int64_t desde, hasta;
    unsigned long ventana;
    int ancho, alto;
    int64_t usada_ms;
} Foto;

enum { FOTOS = 180, MEMORIA = 64 * 1024 * 1024 };
static Foto historial[FOTOS];
static unsigned total;
static size_t bytes;
static Cuadro ultimo;
static int64_t limite;
static gboolean falta_png;
static void (*al_compartir)(void);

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

static void agregar(Cuadro c, GBytes *png) {
    if (total) {
        Foto *anterior = &historial[total - 1];
        if (anterior->ventana == c.ventana && anterior->ancho == c.ancho && anterior->alto == c.alto &&
            g_bytes_equal(anterior->png, png)) {
            anterior->hasta = c.ms;
            g_bytes_unref(png);
            return;
        }
        // No vencer por antigüedad un cuadro que acaba de ser sustituido.
        if (!anterior->ventana) anterior->hasta = c.ms;
    }
    size_t n = g_bytes_get_size(png);
    while (total && (total >= FOTOS || bytes + n > MEMORIA || historial[0].hasta + 90000 < c.ms)) quitar_primera();
    bytes += n;
    Foto *f = &historial[total++];
    *f = (Foto){png, c.ms, c.ms, c.ventana, c.ancho, c.alto, -1};
}

// La frecuencia del video no debe multiplicar el trabajo de comprimir
// PNG en GTK ni reducir a unos segundos el historial de las notas.
static gboolean actualizar_historial(void) {
    if (!falta_png) return TRUE;
    GBytes *png = comprimir(ultimo);
    if (!png) return FALSE;
    agregar(ultimo, png);
    falta_png = FALSE;
    return TRUE;
}

void recibir(Cuadro cuadro, const char *nombre, const char *aviso) {
    if (voz.fin || voz.pausa) { cairo_surface_destroy(cuadro.imagen); return; }
    if (ultimo.imagen) cairo_surface_destroy(ultimo.imagen);
    ultimo = cuadro;
    falta_png = TRUE;
    if (video_grabando() && total && cuadro.ms - historial[total - 1].hasta < 350) return;
    if (!actualizar_historial()) {
        falla_pantalla("Could not encode this screenshot.");
        return;
    }
    if (!voz.compartiendo) {
        voz.compartiendo = TRUE;
        si_no("pantalla", TRUE);
    }
    barra_pantalla(nombre, aviso);
    if (al_compartir) {
        void (*accion)(void) = al_compartir;
        al_compartir = NULL;
        accion();
    }
}

Cuadro ultimo_cuadro(void) {
    Cuadro c = ultimo;
    if (c.imagen) cairo_surface_reference(c.imagen);
    return c;
}

void dejar_pantalla(gboolean conservar) {
    al_compartir = NULL;
    video_detener(FALSE);
    anotar_cerrar(conservar);
    if (conservar && !actualizar_historial()) error("Could not encode the last screenshot.");
    falta_png = FALSE;
    if (voz.compartiendo) limite = ahora();
    x11_cerrar();
    portal_cerrar();
    if (ultimo.imagen) cairo_surface_destroy(ultimo.imagen);
    ultimo = (Cuadro){0};
    if (!conservar) while (total) quitar_primera();
    if (voz.compartiendo) {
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
    compartir_para(NULL);
}

void compartir_para(void (*accion)(void)) {
    if (voz.pausa || voz.dictado || voz.fin) return;
    if (voz.compartiendo) {
        if (accion) accion();
        return;
    }
    dejar_pantalla(FALSE);
    al_compartir = accion;
    if (wayland()) portal_abrir();
    else x11_elegir();
}

static void enviar(const char *pedido, Foto *f, int64_t ms) {
    json_object *j = evento("foto");
    json_object_object_add(j, "pedido", json_object_new_string(pedido));
    if (f) {
        size_t n;
        const void *datos = g_bytes_get_data(f->png, &n);
        char *ruta = guardar("png", datos, n);
        if (ruta) {
            json_object_object_add(j, "ruta", json_object_new_string(ruta));
            f->usada_ms = ms;
            g_free(ruta);
        } else f = NULL;
    }
    json_object_object_add(j, "ventana", json_object_new_int64(f ? f->ventana : 0));
    json_object_object_add(j, "ancho", json_object_new_int(f ? f->ancho : 0));
    json_object_object_add(j, "alto", json_object_new_int(f ? f->alto : 0));
    json_object_object_add(j, "barra", json_object_new_int64(x11_barra()));
    emitir(j);
}

// Las imágenes de control y los dibujos no sustituyen el cuadro compartido.
static void enviar_cuadro(const char *pedido, Cuadro cuadro) {
    g_autoptr(GBytes) png = cuadro.imagen ? comprimir(cuadro) : NULL;
    Foto f = {.png = png, .ventana = cuadro.ventana, .ancho = cuadro.ancho, .alto = cuadro.alto};
    enviar(pedido, png ? &f : NULL, cuadro.ms);
}

void foto_control(const char *pedido, Cuadro cuadro) {
    enviar_cuadro(pedido, cuadro);
    if (cuadro.imagen) cairo_surface_destroy(cuadro.imagen);
}

void guardar_dibujo(Cuadro cuadro) { enviar_cuadro("", cuadro); }

void foto(const char *pedido, int64_t ms) {
    if (g_str_has_prefix(pedido, "ff-")) {
        // Una orden de control no reutiliza ni el historial ni las marcas.
        if (voz.compartiendo && !voz.pausa && !voz.fin && ultimo.ventana && !wayland())
            x11_capturar(pedido);
        else enviar(pedido, NULL, 0);
        return;
    }
    // El portal puede no emitir más cuadros después del último cambio.
    if (!actualizar_historial()) { enviar(pedido, NULL, 0); return; }
    if (!*pedido) {
        if (voz.compartiendo && total && !voz.pausa && !voz.fin) enviar("", &historial[total - 1], ms);
        else enviar("", NULL, 0);
        return;
    }
    Foto *cerca = NULL;
    if (total && ms >= historial[0].desde && ms <= (voz.compartiendo ? ahora() : limite)) {
        for (unsigned i = total; i > 0; i--) {
            Foto *f = &historial[i - 1];
            if (ms < f->desde) continue;
            // PipeWire puede no emitir nada durante minutos. En cambio
            // X11 se sondea periódicamente y sí tiene que renovar el cuadro.
            if (!f->ventana || ms - f->hasta <= 1500) {
                cerca = f;
                for (unsigned k = 0; k < total; k++) {
                    Foto *otra = &historial[k];
                    if (otra->usada_ms >= 0 && llabs(otra->usada_ms - ms) <= 2500 &&
                        g_bytes_equal(f->png, otra->png)) cerca = NULL;
                }
            }
            break;
        }
    }
    enviar(pedido, cerca, ms);
}
