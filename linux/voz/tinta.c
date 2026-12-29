// Marcar una copia inmóvil de la ventana. Así el trazo y su destino siguen
// juntos aunque cambie el contenido debajo o el compositor mueva la barra.
#include "voz.h"
#include <math.h>

enum { LAPIZ, FLECHA, CAJA, MAX_PUNTOS = 8192, MAX_TRAZOS = 128 };
typedef struct { double x, y; } Punto;
typedef struct { int tipo; GArray *puntos; } Trazo;
static struct {
    GtkWidget *ventana, *area;
    Cuadro fondo;
    GPtrArray *trazos;
    Trazo *actual;
    int tipo;
    double escala, x, y;
    guint reloj;
} tinta;

static void liberar(void *p) {
    Trazo *t = p;
    g_array_unref(t->puntos);
    g_free(t);
}

static void pintar(cairo_t *cr, Trazo *t) {
    Punto *p = (Punto *)t->puntos->data;
    Punto fin = p[t->puntos->len - 1];
    double dx = fin.x - p->x, dy = fin.y - p->y;
    cairo_move_to(cr, p->x, p->y);
    if (t->tipo == CAJA) cairo_rectangle(cr, p->x, p->y, dx, dy);
    else if (t->tipo == FLECHA) {
        cairo_line_to(cr, fin.x, fin.y);
        double a = atan2(dy, dx), lado = MIN(22., hypot(dx, dy) * .45);
        for (int s = -1; s <= 1; s += 2) {
            cairo_move_to(cr, fin.x, fin.y);
            cairo_line_to(cr, fin.x - lado * cos(a + s * .52), fin.y - lado * sin(a + s * .52));
        }
    } else {
        for (unsigned i = 0; i < t->puntos->len; i++) cairo_line_to(cr, p[i].x, p[i].y);
    }
    cairo_set_line_cap(cr, CAIRO_LINE_CAP_ROUND);
    cairo_set_line_join(cr, CAIRO_LINE_JOIN_ROUND);
    cairo_set_line_width(cr, 6);
    cairo_set_source_rgba(cr, 1, 1, 1, .85);
    cairo_stroke_preserve(cr);
    cairo_set_line_width(cr, 3.5);
    cairo_set_source_rgb(cr, .95, .09, .19);
    cairo_stroke(cr);
}

static void componer(cairo_t *cr) {
    cairo_set_source_surface(cr, tinta.fondo.imagen, 0, 0);
    cairo_paint(cr);
    for (unsigned i = 0; i < tinta.trazos->len; i++) pintar(cr, tinta.trazos->pdata[i]);
    if (tinta.actual) pintar(cr, tinta.actual);
}

static gboolean dibujar(GtkWidget *area, cairo_t *cr, void *d) {
    (void)d;
    double ancho = gtk_widget_get_allocated_width(area), alto = gtk_widget_get_allocated_height(area);
    int w = cairo_image_surface_get_width(tinta.fondo.imagen), h = cairo_image_surface_get_height(tinta.fondo.imagen);
    tinta.escala = MIN(ancho / w, alto / h);
    tinta.x = (ancho - w * tinta.escala) / 2;
    tinta.y = (alto - h * tinta.escala) / 2;
    cairo_translate(cr, tinta.x, tinta.y);
    cairo_scale(cr, tinta.escala, tinta.escala);
    cairo_rectangle(cr, 0, 0, w, h);
    cairo_clip(cr);
    componer(cr);
    return TRUE;
}

void anotar_cerrar(gboolean enviar) {
    if (!tinta.ventana) return;
    if (tinta.reloj) g_source_remove(tinta.reloj);
    if (enviar && (tinta.trazos->len || tinta.actual)) {
        Cuadro c = tinta.fondo;
        c.imagen = lienzo(c.ancho, c.alto);
        c.ms = ahora();
        cairo_t *cr = cairo_create(c.imagen);
        componer(cr);
        cairo_destroy(cr);
        guardar_dibujo(c);
        cairo_surface_destroy(c.imagen);
    }
    gtk_widget_destroy(tinta.ventana);
    cairo_surface_destroy(tinta.fondo.imagen);
    if (tinta.actual) liberar(tinta.actual);
    g_ptr_array_unref(tinta.trazos);
    memset(&tinta, 0, sizeof tinta);
}

static void adjuntar(void) {
    if (!tinta.trazos->len && !tinta.actual) guardar_dibujo(tinta.fondo);
    anotar_cerrar(TRUE);
}
static void cancelar(void) { anotar_cerrar(FALSE); }
static gboolean terminado(void *d) { (void)d; tinta.reloj = 0; adjuntar(); return G_SOURCE_REMOVE; }

static void esperar(void) {
    if (tinta.reloj) g_source_remove(tinta.reloj);
    tinta.reloj = 0;
}

static void deshacer(void) {
    esperar();
    if (tinta.trazos->len) g_ptr_array_remove_index(tinta.trazos, tinta.trazos->len - 1);
    gtk_widget_queue_draw(tinta.area);
}

static gboolean trazar(GtkWidget *w, GdkEvent *e, void *d) {
    (void)d;
    double x, y;
    if (!tinta.escala || !gdk_event_get_coords(e, &x, &y)) return FALSE;
    x = (x - tinta.x) / tinta.escala;
    y = (y - tinta.y) / tinta.escala;
    int ancho = cairo_image_surface_get_width(tinta.fondo.imagen), alto = cairo_image_surface_get_height(tinta.fondo.imagen);
    if (e->type == GDK_BUTTON_PRESS) {
        if (tinta.actual || e->button.button != 1 || tinta.trazos->len >= MAX_TRAZOS ||
            x < 0 || y < 0 || x >= ancho || y >= alto) return FALSE;
        esperar();
        tinta.actual = g_new0(Trazo, 1);
        tinta.actual->puntos = g_array_new(FALSE, FALSE, sizeof(Punto));
        tinta.actual->tipo = tinta.tipo;
    }
    if (!tinta.actual) return FALSE;
    Punto p = {CLAMP(x, 0, ancho - 1), CLAMP(y, 0, alto - 1)};
    GArray *puntos = tinta.actual->puntos;
    if (tinta.actual->tipo != LAPIZ && puntos->len > 1) g_array_set_size(puntos, 1);
    if (puntos->len < MAX_PUNTOS) g_array_append_val(puntos, p);
    if (e->type == GDK_BUTTON_RELEASE) {
        g_ptr_array_add(tinta.trazos, tinta.actual);
        tinta.actual = NULL;
        tinta.reloj = g_timeout_add(1500, terminado, NULL);
    }
    gtk_widget_queue_draw(w);
    return TRUE;
}

static void herramienta(GtkToggleButton *b, void *i) {
    if (gtk_toggle_button_get_active(b)) { esperar(); tinta.tipo = GPOINTER_TO_INT(i); }
}

static gboolean tecla(GtkWidget *w, GdkEventKey *e, void *d) {
    (void)w; (void)d;
    if (e->keyval == GDK_KEY_Escape) cancelar();
    else if (e->keyval == GDK_KEY_z && (e->state & GDK_CONTROL_MASK)) deshacer();
    else if (e->keyval == GDK_KEY_Return) adjuntar();
    else return FALSE;
    return TRUE;
}

static gboolean cerrar(GtkWidget *w, GdkEvent *e, void *d) {
    (void)w; (void)e; (void)d;
    cancelar();
    return TRUE;
}

void anotar(void) {
    if (tinta.ventana || !voz.compartiendo || voz.pausa || voz.fin) return;
    tinta.fondo = ultimo_cuadro();
    if (!tinta.fondo.imagen) return;
    tinta.trazos = g_ptr_array_new_with_free_func(liberar);
    tinta.ventana = gtk_window_new(GTK_WINDOW_TOPLEVEL);
    GtkWindow *w = GTK_WINDOW(tinta.ventana);
    gtk_window_set_title(w, "Draw on capture");
    gtk_widget_set_name(tinta.ventana, "tinta");
    capa_dibujo(w, GTK_WINDOW(voz.barra));
    g_signal_connect(w, "delete-event", G_CALLBACK(cerrar), NULL);
    g_signal_connect(w, "key-press-event", G_CALLBACK(tecla), NULL);
    GtkWidget *caja = gtk_overlay_new();
    gtk_container_add(GTK_CONTAINER(w), caja);
    GtkWidget *fila = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 5);
    gtk_container_set_border_width(GTK_CONTAINER(fila), 8);
    gtk_widget_set_halign(fila, GTK_ALIGN_CENTER);
    gtk_widget_set_valign(fila, GTK_ALIGN_START);
    gtk_overlay_add_overlay(GTK_OVERLAY(caja), fila);
    const char *nombres[] = {"Pen", "Arrow", "Box", "Undo", "Cancel", "Capture", "Done"};
    GCallback funciones[] = {G_CALLBACK(deshacer), G_CALLBACK(cancelar), G_CALLBACK(adjuntar), G_CALLBACK(finalizar)};
    GtkRadioButton *grupo = NULL;
    for (unsigned i = 0; i < G_N_ELEMENTS(nombres); i++) {
        GtkWidget *b;
        if (i <= CAJA) {
            b = gtk_radio_button_new_with_label_from_widget(grupo, nombres[i]);
            grupo = GTK_RADIO_BUTTON(b);
            gtk_toggle_button_set_mode(GTK_TOGGLE_BUTTON(b), FALSE);
            g_signal_connect(b, "toggled", G_CALLBACK(herramienta), GINT_TO_POINTER(i));
        } else {
            b = gtk_button_new_with_label(nombres[i]);
            if (i == 5) gtk_widget_set_name(b, "primario");
            g_signal_connect(b, "clicked", funciones[i - 3], NULL);
        }
        gtk_box_pack_start(GTK_BOX(fila), b, FALSE, FALSE, 0);
    }
    tinta.area = gtk_drawing_area_new();
    gtk_widget_add_events(tinta.area, GDK_BUTTON_PRESS_MASK | GDK_BUTTON_RELEASE_MASK | GDK_BUTTON1_MOTION_MASK);
    gtk_container_add(GTK_CONTAINER(caja), tinta.area);
    g_signal_connect(tinta.area, "draw", G_CALLBACK(dibujar), NULL);
    g_signal_connect(tinta.area, "button-press-event", G_CALLBACK(trazar), NULL);
    g_signal_connect(tinta.area, "motion-notify-event", G_CALLBACK(trazar), NULL);
    g_signal_connect(tinta.area, "button-release-event", G_CALLBACK(trazar), NULL);
    GtkWidget *aviso = gtk_label_new("Captures 1.5 seconds after your last stroke  ·  Esc to cancel");
    gtk_widget_set_name(aviso, "aviso-tinta");
    gtk_widget_set_halign(aviso, GTK_ALIGN_CENTER);
    gtk_widget_set_valign(aviso, GTK_ALIGN_END);
    gtk_widget_set_margin_bottom(aviso, 8);
    gtk_overlay_add_overlay(GTK_OVERLAY(caja), aviso);
    gtk_overlay_set_overlay_pass_through(GTK_OVERLAY(caja), aviso, TRUE);
    gtk_widget_show_all(tinta.ventana);
    GdkCursor *cursor = gdk_cursor_new_from_name(gdk_display_get_default(), "crosshair");
    gdk_window_set_cursor(gtk_widget_get_window(tinta.area), cursor);
    g_clear_object(&cursor);
}
