#include "prueba.h"
#include "../voz/capa.c"

void simular_capa(gboolean si) { activa = si; }

void probar_flotante(GtkWidget *ventana) {
    GtkWindow *w = GTK_WINDOW(ventana);
    assert(!gtk_window_get_decorated(w));
    assert(gtk_window_get_skip_taskbar_hint(w));
    assert(gtk_window_get_skip_pager_hint(w));
    GdkWindowState estado = gdk_window_get_state(gtk_widget_get_window(ventana));
    assert(estado & GDK_WINDOW_STATE_ABOVE);
    assert(estado & GDK_WINDOW_STATE_STICKY);
}

static void pulsar_entrada(GtkWidget *entrada) {
    GdkDisplay *display = gtk_widget_get_display(entrada);
    GdkEvent *e = gdk_event_new(GDK_BUTTON_PRESS);
    e->button.window = g_object_ref(gtk_widget_get_window(entrada));
    e->button.button = 1;
    gdk_event_set_device(e, gdk_seat_get_pointer(gdk_display_get_default_seat(display)));
    gtk_widget_event(entrada, e);
    e->type = GDK_BUTTON_RELEASE;
    gtk_widget_event(entrada, e);
    gdk_event_free(e);
    assert(gtk_window_get_accept_focus(GTK_WINDOW(voz.barra)));
    assert(gtk_window_get_focus(GTK_WINDOW(voz.barra)) == entrada);
}

// Simular sólo la escritura de márgenes. El cálculo usa el monitor de Xvfb.
static int margenes[4], anclas;
static void guardar_margen(GtkWindow *w, int lado, int valor) {
    (void)w;
    margenes[lado] = valor;
}

static void anclar(GtkWindow *w, int lado, gboolean si) {
    (void)w;
    assert(lado == IZQUIERDA && si);
    anclas++;
}

static void probar_arrastre(GtkWindow *w) {
    int ancho = gtk_widget_get_allocated_width(GTK_WIDGET(w));
    int alto = gtk_widget_get_allocated_height(GTK_WIDGET(w));
    activa = TRUE;
    capa.set_margin = guardar_margen;
    capa.set_anchor = anclar;
    asa.arriba = 20;
    GdkEventButton inicio = {.type = GDK_BUTTON_PRESS, .button = 1, .x = 10, .y = 5};
    GdkEventMotion paso = {.state = GDK_BUTTON1_MASK, .x = 45, .y = 20};
    assert(pulsar(NULL, &inicio, w) && mover(NULL, &paso, w));
    assert(margenes[IZQUIERDA] == (1440 - ancho) / 2 + 35 && margenes[ARRIBA] == 35);
    paso.x = -2000;
    paso.y = 2000;
    assert(mover(NULL, &paso, w));
    assert(anclas == 1 && margenes[IZQUIERDA] == 0 && margenes[ARRIBA] == 900 - alto);
    soltar(NULL, &inicio, NULL);
    assert(!mover(NULL, &paso, w));
    // Una respuesta nueva puede agrandar la barra más allá del borde inferior.
    asa.arriba += 100;
    ajustar(w);
    assert(margenes[ARRIBA] == 900 - alto);
    assert(margen(20, 100, 180) == 0);
    activa = FALSE;
}

void probar_capa(GtkWidget *entrada) {
    assert(!activa && !disponible());
    assert(!cargar("/no-existe/libgtk-layer-shell.so.0"));
    assert(!cargar("libm.so.6")); // Biblioteca sin los símbolos de layer-shell.
    probar_flotante(voz.barra);
    GtkWindow *w = GTK_WINDOW(voz.barra);
    assert(gtk_window_get_type_hint(w) == GDK_WINDOW_TYPE_HINT_UTILITY);
    assert(!gtk_window_get_focus_on_map(w));
    assert(!gtk_window_get_accept_focus(w));
    pulsar_entrada(entrada);
    gboolean atendido;
    GdkEvent e = {.key = {.type = GDK_KEY_PRESS, .keyval = GDK_KEY_Escape}};
    g_signal_emit_by_name(w, "key-press-event", &e, &atendido);
    assert(atendido && !gtk_window_get_accept_focus(w));
    pulsar_entrada(entrada);
    e.focus_change = (GdkEventFocus){.type = GDK_FOCUS_CHANGE, .in = FALSE};
    g_signal_emit_by_name(w, "focus-out-event", &e, &atendido);
    assert(!gtk_window_get_accept_focus(w));
    pulsar_entrada(entrada);
    g_signal_emit_by_name(entrada, "activate");
    assert(!gtk_window_get_accept_focus(w));
    probar_arrastre(w);
    puts("OK · barra flotante X11, foco sólo al escribir y márgenes de arrastre");
}
