// Estado de una sola sesión. La interfaz y los eventos se atienden en el hilo GTK.
#pragma once
#include <gtk/gtk.h>
#include <json-c/json.h>
#include <gst/app/gstappsink.h>
#include <stdint.h>
#include "marco.h"

typedef struct {
    GtkWidget *barra;
    gboolean dictado, reunion, pausa, fin, compartiendo, control;
    int64_t inicio;
} Sesion;
extern Sesion voz;
int elegir_archivos(const char *carpeta_inicial);

typedef struct {
    cairo_surface_t *imagen;
    int ancho, alto; // tamaño original, antes de ajustar el PNG
    unsigned long ventana;
    int64_t ms;
} Cuadro;

int64_t ahora(void);
json_object *evento(const char *tipo);
void emitir(json_object *j);
void si_no(const char *tipo, gboolean si);
void error(const char *mensaje);
char *guardar(const char *extension, const void *bytes, size_t n);
void micro_estado(const char *mensaje);
void nivel(double amplitud);
void barra_pantalla(const char *fuente, const char *advertencia);
void mostrar_barra(void);
void barra_video(void);
void video_iniciar(void);
void video_detener(gboolean cancelar);
gboolean video_pendiente(void);
gboolean video_grabando(void);
void portal_ritmo(void);
void x11_ritmo(void);
gboolean capa_activa(void);
void capa_barra(GtkWindow *w, GtkWidget *control, GtkWidget *entrada);
void capa_soltar_foco(GtkWindow *w);
void capa_dibujo(GtkWindow *w, GtkWindow *barra);
void barra_control(gboolean activar);
void micro_abrir(void);
void micro_cerrar(gboolean enviar);
void finalizar(void);
void compartir(void);
void compartir_para(void (*accion)(void));
void dejar_pantalla(gboolean conservar);
void falla_pantalla(const char *mensaje);
void recibir(Cuadro cuadro, const char *nombre, const char *aviso);
void foto(const char *pedido, int64_t ms);
void anotar(void);
Cuadro ultimo_cuadro(void);
void anotar_cerrar(gboolean enviar);
void guardar_dibujo(Cuadro cuadro);
cairo_surface_t *lienzo(int ancho, int alto);
void x11_elegir(void);
void x11_cerrar(void);
void x11_capturar(const char *pedido);
unsigned long x11_barra(void);
void portal_abrir(void);
void portal_cerrar(void);
void foto_control(const char *pedido, Cuadro cuadro);

typedef enum { INCIERTO, SENSIBLE, VERIFICADO } Campos;
typedef struct { unsigned pid; int x, y, ancho, alto; RectX11 marco; } Cliente;
typedef void (*Resultado)(Campos resultado, void *datos);
void revisar_campos(Cliente cliente, Resultado resultado, void *datos);
