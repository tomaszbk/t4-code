#pragma once
#include "../voz/voz.h"
#include <assert.h>

void procesar(int milisegundos);
json_object *leer_evento(const char *tipo);
void sin_evento(void);
void probar_portal(void);
void probar_dbus(void);
void probar_x11(void);
void pulsar_video(void);
void comprobar_video(int minimo);
void probar_tinta(void);
void probar_flotante(GtkWidget *ventana);
void probar_capa(GtkWidget *entrada);
void pulsar_captura(gboolean dibujo);
void iniciar_trazo(void);
void simular_capa(gboolean si);
void pulsar_en_dibujo(const char *etiqueta);
