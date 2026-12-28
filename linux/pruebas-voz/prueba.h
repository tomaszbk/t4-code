#pragma once
#include "../voz/voz.h"
#include <assert.h>

void procesar(int milisegundos);
json_object *leer_evento(const char *tipo);
void sin_evento(void);
void probar_portal(void);
void probar_dbus(void);
void probar_x11(void);
void probar_tinta(void);
void probar_flotante(GtkWidget *ventana);
void probar_capa(GtkWidget *entrada);
