// Marcar una copia inmóvil de la ventana. Así el trazo y su destino siguen
// juntos aunque cambie el contenido debajo o el compositor mueva la barra.
#include "voz.h"
#include <math.h>

enum { LAPIZ, FLECHA, CAJA, MAX_PUNTOS = 8192, MAX_TRAZOS = 128 };
typedef struct { double x, y; } Punto;
typedef struct { int tipo, color; GArray *puntos; } Trazo;
enum { COLORES = 5 };
static const double paleta[COLORES][3] = {
    {1, .21, .25}, {1, .69, .13}, {.17, .77, .49}, {.23, .55, 1}, {1, 1, 1}
};
static const char *const nombres_color[COLORES] = {"Red", "Amber", "Green", "Blue", "White"};
static int color; // Se conserva entre un dibujo y el siguiente.
static struct {
    GtkWidget *ventana, *area, *tipos[3], *colores[COLORES];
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
    double halo = t->color == COLORES - 1 ? 0 : 1;
    cairo_set_source_rgba(cr, halo, halo, halo, halo ? .85 : .5);
    cairo_stroke_preserve(cr);
    cairo_set_line_width(cr, 3.5);
    const double *c = paleta[t->color];
    cairo_set_source_rgb(cr, c[0], c[1], c[2]);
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

static void borrar(void) {
    esperar();
    g_ptr_array_set_size(tinta.trazos, 0);
    gtk_widget_queue_draw(tinta.area);
}

static void elegir_color(int i) {
    esperar();
    color = i;
    for (int k = 0; k < COLORES; k++) gtk_widget_queue_draw(tinta.colores[k]);
}
static void pulsar_color(GtkButton *b, void *i) { (void)b; elegir_color(GPOINTER_TO_INT(i)); }

static gboolean muestra(GtkWidget *w, cairo_t *cr, void *d) {
    int i = GPOINTER_TO_INT(d);
    cairo_translate(cr, gtk_widget_get_allocated_width(w) / 2., gtk_widget_get_allocated_height(w) / 2.);
    cairo_arc(cr, 0, 0, 6, 0, 2 * G_PI);
    cairo_set_source_rgb(cr, paleta[i][0], paleta[i][1], paleta[i][2]);
    cairo_fill(cr);
    if (i == color) {
        cairo_arc(cr, 0, 0, 8.5, 0, 2 * G_PI);
        cairo_set_source_rgb(cr, .91, .92, .95);
        cairo_set_line_width(cr, 1.5);
        cairo_stroke(cr);
    }
    return TRUE;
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
        tinta.actual->color = color;
        // Con el lápiz elegido, Mayúsculas encuadra y Alt traza una flecha.
        if (tinta.tipo == LAPIZ) {
            if (e->button.state & GDK_SHIFT_MASK) tinta.actual->tipo = CAJA;
            else if (e->button.state & GDK_MOD1_MASK) tinta.actual->tipo = FLECHA;
        }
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
    guint k = gdk_keyval_to_lower(e->keyval);
    if (e->keyval == GDK_KEY_Escape) cancelar();
    else if (e->keyval == GDK_KEY_z && (e->state & GDK_CONTROL_MASK)) deshacer();
    else if (e->keyval == GDK_KEY_Return) adjuntar();
    else if (e->state & (GDK_CONTROL_MASK | GDK_MOD1_MASK)) return FALSE;
    else if (k == GDK_KEY_p) gtk_toggle_button_set_active(GTK_TOGGLE_BUTTON(tinta.tipos[LAPIZ]), TRUE);
    else if (k == GDK_KEY_r) gtk_toggle_button_set_active(GTK_TOGGLE_BUTTON(tinta.tipos[CAJA]), TRUE);
    else if (k == GDK_KEY_a) gtk_toggle_button_set_active(GTK_TOGGLE_BUTTON(tinta.tipos[FLECHA]), TRUE);
    else if (k >= GDK_KEY_1 && k < GDK_KEY_1 + COLORES) elegir_color((int)(k - GDK_KEY_1));
    else if (k == GDK_KEY_BackSpace || k == GDK_KEY_Delete) borrar();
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
    const char *nombres[] = {"Pen", "Frame", "Arrow", "Undo", "Clear", "Cancel", "Capture", "Done"};
    const char *ayudas[] = {"Draw freehand (P). Hold Shift to frame, Alt for an arrow", "Frame an area (R)", "Draw an arrow (A)",
        "Undo last stroke (Ctrl+Z)", "Clear drawing (Delete)", "Discard drawing (Esc)", "Attach now (Return)", "Finish and add to draft"};
    const int tipos[] = {LAPIZ, CAJA, FLECHA};
    GCallback funciones[] = {G_CALLBACK(deshacer), G_CALLBACK(borrar), G_CALLBACK(cancelar), G_CALLBACK(adjuntar), G_CALLBACK(finalizar)};
    GtkRadioButton *grupo = NULL;
    for (unsigned i = 0; i < G_N_ELEMENTS(nombres); i++) {
        GtkWidget *b;
        if (i < G_N_ELEMENTS(tipos)) {
            b = gtk_radio_button_new_with_label_from_widget(grupo, nombres[i]);
            grupo = GTK_RADIO_BUTTON(b);
            gtk_toggle_button_set_mode(GTK_TOGGLE_BUTTON(b), FALSE);
            tinta.tipos[tipos[i]] = b;
            g_signal_connect(b, "toggled", G_CALLBACK(herramienta), GINT_TO_POINTER(tipos[i]));
        } else {
            b = gtk_button_new_with_label(nombres[i]);
            if (i == 6) gtk_widget_set_name(b, "primario");
            g_signal_connect(b, "clicked", funciones[i - 3], NULL);
        }
        gtk_widget_set_tooltip_text(b, ayudas[i]);
        gtk_box_pack_start(GTK_BOX(fila), b, FALSE, FALSE, 0);
        if (i + 1 == G_N_ELEMENTS(tipos)) for (int k = 0; k < COLORES; k++) {
            GtkWidget *c = gtk_button_new(), *punto = gtk_drawing_area_new();
            gtk_widget_set_size_request(punto, 20, 20);
            gtk_container_add(GTK_CONTAINER(c), punto);
            g_autofree char *ayuda = g_strdup_printf("%s ink (%d)", nombres_color[k], k + 1);
            gtk_widget_set_tooltip_text(c, ayuda);
            g_signal_connect(punto, "draw", G_CALLBACK(muestra), GINT_TO_POINTER(k));
            g_signal_connect(c, "clicked", G_CALLBACK(pulsar_color), GINT_TO_POINTER(k));
            tinta.colores[k] = punto;
            gtk_box_pack_start(GTK_BOX(fila), c, FALSE, FALSE, 0);
        }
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
