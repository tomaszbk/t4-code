#include "prueba.h"
#include "../voz/tinta.c"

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
    for (int i = 0; i < 3; i++) {
        unsigned char *fila = cairo_image_surface_get_data(p) + (i + 1) * 30 * cairo_image_surface_get_stride(p);
        assert(fila[30 * 4 + 2] > 220 && fila[30 * 4 + 1] < 60);
    }
    cairo_surface_destroy(p);
    puts("OK · lápiz, flecha y caja sobre la misma imagen, foto automática del dibujo");
}
