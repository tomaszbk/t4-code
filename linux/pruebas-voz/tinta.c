#include "prueba.h"
#include "../voz/tinta.c"

void pulsar_en_dibujo(const char *etiqueta) {
    GtkWidget *caja = gtk_bin_get_child(GTK_BIN(tinta.ventana));
    g_autoptr(GList) capas = gtk_container_get_children(GTK_CONTAINER(caja));
    for (GList *c = capas; c; c = c->next) {
        if (!GTK_IS_BOX(c->data)) continue;
        g_autoptr(GList) botones = gtk_container_get_children(GTK_CONTAINER(c->data));
        for (GList *b = botones; b; b = b->next) {
            GtkButton *boton = GTK_BUTTON(b->data);
            if (!g_strcmp0(gtk_button_get_label(boton), etiqueta)) {
                gtk_button_clicked(boton);
                assert(!tinta.ventana);
                return;
            }
        }
    }
    assert(FALSE);
}

void iniciar_trazo(void) {
    procesar(100);
    assert(tinta.ventana && tinta.escala > 0);
    GdkEvent e = {.button = {.type = GDK_BUTTON_PRESS, .button = 1,
        .x = tinta.x + 10 * tinta.escala, .y = tinta.y + 10 * tinta.escala}};
    assert(trazar(tinta.area, &e, NULL));
}

void probar_tinta(void) {
    anotar();
    procesar(100);
    assert(tinta.ventana && tinta.escala > 0);
    probar_flotante(tinta.ventana);
    for (int i = 0; i < 3; i++) {
        tinta.tipo = i;
        GdkEvent e = {.button = {.type = GDK_BUTTON_PRESS, .button = 1,
            .x = tinta.x + 30 * tinta.escala, .y = tinta.y + (i + 1) * 30 * tinta.escala}};
        assert(trazar(tinta.area, &e, NULL));
        e.button.type = GDK_BUTTON_RELEASE;
        e.button.x += 60 * tinta.escala;
        e.button.y += 15 * tinta.escala;
        assert(trazar(tinta.area, &e, NULL));
    }
    assert(tinta.trazos->len == 3);
    procesar(1600);
    assert(!tinta.ventana);
    json_object *j = leer_evento("foto");
    const char *ruta = json_object_get_string(json_object_object_get(j, "ruta"));
    cairo_surface_t *p = cairo_image_surface_create_from_png(ruta);
    assert(cairo_surface_status(p) == CAIRO_STATUS_SUCCESS);
    assert(cairo_image_surface_get_width(p) == 1600 && cairo_image_surface_get_height(p) == 640);
    for (int i = 0; i < 3; i++) {
        unsigned char *fila = cairo_image_surface_get_data(p) + (i + 1) * 30 * cairo_image_surface_get_stride(p);
        assert(fila[30 * 4 + 2] > 220 && fila[30 * 4 + 1] < 60);
    }
    cairo_surface_destroy(p);
    anotar();
    iniciar_trazo();
    GdkEventKey enter = {.keyval = GDK_KEY_Return};
    assert(tecla(tinta.ventana, &enter, NULL) && !tinta.ventana);
    assert(json_object_object_get(leer_evento("foto"), "ruta"));
    anotar();
    iniciar_trazo();
    pulsar_en_dibujo("Capture");
    assert(json_object_object_get(leer_evento("foto"), "ruta"));
    puts("OK · lápiz, flecha y caja, foto automática, Enter y Capture");
}
