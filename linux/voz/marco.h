// El área que captura XComposite es la del cliente. Algunas aplicaciones
// publican por AT-SPI el marco que dibuja el gestor de ventanas alrededor.
#pragma once

#include <stdint.h>
#include <stdlib.h>
#include <string.h>
#include <xcb/xcb.h>

typedef struct { int x, y, ancho, alto; } RectX11;

// Aceptar exclusivamente el área real de la ventana o el rectángulo exacto de
// su marco. No ampliar por tolerancia ni usar para apuntar al borde del gestor.
static inline RectX11 marco_x11(xcb_connection_t *x, xcb_window_t id, RectX11 cliente) {
    if (!x) return cliente;
    xcb_query_tree_reply_t *arbol = xcb_query_tree_reply(x, xcb_query_tree(x, id), NULL);
    if (!arbol) return cliente;
    xcb_window_t marco = arbol->parent, raiz = arbol->root;
    free(arbol);
    if (marco == raiz || !marco) return cliente;
    const char propiedad[] = "_NET_FRAME_EXTENTS";
    xcb_intern_atom_reply_t *a = xcb_intern_atom_reply(x, xcb_intern_atom(x, 1, sizeof propiedad - 1, propiedad), NULL);
    if (!a) return cliente;
    xcb_atom_t atomo = a->atom;
    free(a);
    if (!atomo) return cliente;
    xcb_get_property_reply_t *r = xcb_get_property_reply(x,
        xcb_get_property(x, 0, id, atomo, XCB_ATOM_CARDINAL, 0, 4), NULL);
    if (!r) return cliente;
    uint32_t lados[4];
    int completo = r->type == XCB_ATOM_CARDINAL && r->format == 32 && r->value_len == 4 && !r->bytes_after;
    if (completo) memcpy(lados, xcb_get_property_value(r), sizeof lados);
    free(r);
    if (!completo) return cliente;
    for (int i = 0; i < 4; ++i) if (lados[i] > 256) return cliente;
    RectX11 esperado = {cliente.x - (int)lados[0], cliente.y - (int)lados[2],
        cliente.ancho + (int)(lados[0] + lados[1]), cliente.alto + (int)(lados[2] + lados[3])};
    xcb_query_tree_cookie_t t = xcb_query_tree(x, marco);
    xcb_get_geometry_cookie_t g = xcb_get_geometry(x, marco);
    arbol = xcb_query_tree_reply(x, t, NULL);
    xcb_get_geometry_reply_t *v = xcb_get_geometry_reply(x, g, NULL);
    int coincide = arbol && arbol->parent == raiz && v && v->root == raiz && v->border_width == 0 &&
        v->x == esperado.x && v->y == esperado.y && v->width == esperado.ancho && v->height == esperado.alto;
    free(arbol);
    free(v);
    return coincide ? esperado : cliente;
}
