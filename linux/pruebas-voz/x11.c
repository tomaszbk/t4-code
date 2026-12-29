#include "prueba.h"
#include "../voz/x11.c"

static Campos simulado;
void revisar_campos(Cliente cliente, Resultado resultado, void *datos) {
    assert(cliente.ancho == 2000 && cliente.alto == 800);
    resultado(simulado, datos);
}

static void verificar_foto(Window id, gboolean disponible, unsigned rgb) {
    json_object *j = leer_evento("foto");
    assert(json_object_get_int64(json_object_object_get(j, "barra")) == (int64_t)x11_barra());
    assert(json_object_get_int64(json_object_object_get(j, "ventana")) == (disponible ? (int64_t)id : 0));
    json_object *ruta = json_object_object_get(j, "ruta");
    assert((ruta != NULL) == disponible);
    if (!disponible) return;
    assert(json_object_get_int(json_object_object_get(j, "ancho")) == 2000);
    assert(json_object_get_int(json_object_object_get(j, "alto")) == 800);
    cairo_surface_t *p = cairo_image_surface_create_from_png(json_object_get_string(ruta));
    assert(cairo_image_surface_get_width(p) == 1600 && cairo_image_surface_get_height(p) == 640);
    uint32_t *px = (uint32_t *)cairo_image_surface_get_data(p);
    assert((px[200 * 1600 + 200] & 0xffffff) == rgb);
    cairo_surface_destroy(p);
}

static void probar_marco(Display *x, Window raiz) {
    Window marco = XCreateSimpleWindow(x, raiz, 10, 20, 402, 326, 0, 0, 0);
    Window cliente = XCreateSimpleWindow(x, marco, 1, 22, 400, 300, 0, 0, 0);
    Atom bordes = XInternAtom(x, "_NET_FRAME_EXTENTS", False);
    unsigned long lados[] = {1, 1, 22, 4};
    XChangeProperty(x, cliente, bordes, XA_CARDINAL, 32, PropModeReplace, (unsigned char *)lados, 4);
    XSync(x, False);
    RectX11 interior = {11, 42, 400, 300};
    RectX11 exterior = marco_x11(XGetXCBConnection(x), cliente, interior);
    assert(exterior.x == 10 && exterior.y == 20 && exterior.ancho == 402 && exterior.alto == 326);
    // Si sólo la propiedad dice que el borde es distinto, conservar el área del cliente.
    lados[2] = 23;
    XChangeProperty(x, cliente, bordes, XA_CARDINAL, 32, PropModeReplace, (unsigned char *)lados, 4);
    XSync(x, False);
    exterior = marco_x11(XGetXCBConnection(x), cliente, interior);
    assert(exterior.y == 42 && exterior.alto == 300);
    XDestroyWindow(x, marco);
}

void probar_x11(void) {
    Display *x = display();
    Window raiz = DefaultRootWindow(x);
    probar_marco(x, raiz);
    Window w = XCreateSimpleWindow(x, raiz, 0, 0, 2000, 800, 0, 0, 0x112233);
    XStoreName(x, w, "Synthetic");
    XMapWindow(x, w);
    Window ids[] = {w, x11_barra()};
    XChangeProperty(x, raiz, XInternAtom(x, "_NET_CLIENT_LIST_STACKING", False), XA_WINDOW, 32,
                    PropModeReplace, (unsigned char *)ids, 2);
    XSync(x, False);
    simulado = VERIFICADO;
    pulsar_video();
    assert(fuente.selector);
    gtk_dialog_response(GTK_DIALOG(fuente.selector), GTK_RESPONSE_ACCEPT);
    leer_evento("pantalla");
    assert(video_grabando());
    procesar(310);
    XSetWindowBackground(x, w, 0x445566);
    XClearWindow(x, w);
    procesar(350);
    pulsar_video();
    comprobar_video(600);
    assert(voz.compartiendo && !voz.fin);
    foto("", ahora());
    verificar_foto(w, TRUE, 0x445566);
    dejar_pantalla(FALSE);
    leer_evento("pantalla");
    XSetWindowBackground(x, w, 0x112233);
    XClearWindow(x, w);
    pulsar_captura(TRUE);
    assert(fuente.selector);
    gtk_dialog_response(GTK_DIALOG(fuente.selector), GTK_RESPONSE_ACCEPT);
    leer_evento("pantalla");
    iniciar_trazo();
    anotar_cerrar(FALSE);
    dejar_pantalla(FALSE);
    leer_evento("pantalla");
    pulsar_captura(FALSE);
    assert(fuente.selector);
    gtk_dialog_response(GTK_DIALOG(fuente.selector), GTK_RESPONSE_ACCEPT);
    leer_evento("pantalla");
    verificar_foto(w, TRUE, 0x112233);
    dejar_pantalla(FALSE);
    leer_evento("pantalla");
    compartir();
    assert(fuente.selector && fuente.opciones->len == 1);
    gtk_dialog_response(GTK_DIALOG(fuente.selector), GTK_RESPONSE_ACCEPT);
    assert(json_object_get_boolean(json_object_object_get(leer_evento("pantalla"), "si")));
    int64_t ms = ahora();
    XSetWindowBackground(x, w, 0x556677);
    XClearWindow(x, w);
    Window otra = XCreateSimpleWindow(x, raiz, 120, 120, 600, 400, 0, 0, 0xffffff);
    XMapRaised(x, otra);
    XSync(x, False);
    g_usleep(3000);
    x11_capturar(NULL);
    foto("antes", ms);
    verificar_foto(w, TRUE, 0x112233);
    foto("duplicada", ms);
    verificar_foto(w, FALSE, 0);
    assert(!voz.control);
    foto("ff-guia", ms);
    verificar_foto(w, TRUE, 0x556677);
    probar_tinta();
    simulado = INCIERTO;
    foto("ff-dudoso", ms);
    verificar_foto(w, FALSE, 0);
    leer_evento("error");
    // La revisión de campos sólo se hace para control. Una ventana
    // sensible bloquea esa foto; perder la ventana sí termina la captura.
    simulado = SENSIBLE;
    foto("ff-sensible", ms);
    verificar_foto(w, FALSE, 0);
    leer_evento("error");
    assert(voz.compartiendo);
    XUnmapWindow(x, w);
    XSync(x, False);
    x11_capturar(NULL);
    leer_evento("pantalla");
    leer_evento("error");
    foto("sin-historial", ms);
    verificar_foto(w, FALSE, 0);
    XDestroyWindow(x, otra);
    XDestroyWindow(x, w);
    puts("OK · XComposite, oclusión, historial, PNG reducido, guía, campos sensibles");
}
