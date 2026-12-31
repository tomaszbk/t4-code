// AppKit puede conservar la posición de antes del zoom en un monitor retirado.
// Aplicar sólo al cambiar la disposición, sin estorbar cuando se arrastra una ventana.
#pragma once
#import <AppKit/AppKit.h>

static inline NSRect t4_en_pantalla(NSRect r, NSRect zona, NSSize minimo) {
    if (NSIsEmptyRect(zona) || NSIsEmptyRect(r) || NSContainsRect(zona, r)) return r;
    r.size.width = MAX(minimo.width, MIN(r.size.width, zona.size.width));
    r.size.height = MAX(minimo.height, MIN(r.size.height, zona.size.height));
    r.origin.x = MAX(NSMinX(zona), MIN(r.origin.x, NSMaxX(zona) - r.size.width));
    // Si no entra ni el mínimo, que se puedan alcanzar el título y el botón de cierre.
    r.origin.y = MIN(NSMaxY(zona) - r.size.height, MAX(r.origin.y, NSMinY(zona)));
    return r;
}
