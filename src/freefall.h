// Contrato del adaptador nativo. Se compila una vez por plataforma. Sólo el
// bucle de la ventana consume órdenes y eventos. No hay hilos de ejecución
// diferida, teclas retenidas ni inyección de texto o de clics por coordenadas.
#ifndef T4_FREEFALL_H
#define T4_FREEFALL_H

#include <stdint.h>
#include <stdbool.h>
#include <strings.h>
#include <time.h>

enum {
    FF_HABILITAR = 1, FF_CONTROL, FF_GUIA, FF_PUNTO, FF_REVISAR, FF_APRETAR, FF_PARAR, FF_VIGILAR
};

enum {
    FF_OK = 1, FF_FIN = 2, FF_PERMISO = -1, FF_CAMBIO = -2, FF_PROTEGIDO = -3,
    FF_ESCAPE = -4, FF_PERSONA = -5, FF_VENCIDO = -6, FF_FALTA_CLIC = -7,
    FF_WAYLAND = -8, FF_ACCESO = -9, FF_MONITOR = -10, FF_VENTANA = -11, FF_DIBUJO = -12, FF_INCIERTO = -13
};

static struct {
    int fase, fallo, boton;
    uint32_t ventana, barra;
    int ancho, alto, x, y;
    uint64_t vence, escape, revisar;
    bool clic;
} ff;

static uint64_t ff_ahora(void);
static int ff_abrir(bool control);
static void ff_cerrar(void);
static int ff_entrada(void);
static int ff_ventana(bool inicial, bool punto);
static int ff_mostrar(void);
static int ff_identificar(bool final);
static int ff_apretar(void);

// El nombre debe coincidir entero y provenir del botón nativo. No se consulta
// el valor del campo enfocado. Sólo nombres de controles de presentación.
// Los códigos desde 10 coinciden con FF_BOTONES de freefall.blood.
static int ff_boton(const char *s) {
    static const char *const nombres[][4] = {
        {"Back", "Atrás", "Go back", "Volver"}, {"Forward", "Adelante", "Go forward", "Avanzar"},
        {"Zoom in", "Acercar", "Ampliar", "Aumentar zoom"}, {"Zoom out", "Alejar", "Reducir", "Disminuir zoom"},
        {"Actual size", "Tamaño real"}, {"Show sidebar", "Mostrar barra lateral", "Mostrar la barra lateral"},
        {"Hide sidebar", "Ocultar barra lateral", "Ocultar la barra lateral"}, {"Find", "Buscar", "Find in page"},
        {"Play", "Reproducir"}, {"Pause", "Pausar", "Pausa"}, {"List view", "Vista de lista", "As list", "Como lista"},
        {"Icon view", "Vista de iconos", "As icons", "Como iconos"}, {"Column view", "Vista de columnas", "As columns", "Como columnas"},
        {"Gallery view", "Vista de galería", "As gallery", "Como galería"}, {"Previous page", "Página anterior"},
        {"Next page", "Página siguiente"}, {"Fit to window", "Ajustar a la ventana"}, {"Fit to width", "Ajustar al ancho"}
    };
    if (s) for (unsigned i = 0; i < sizeof nombres / sizeof *nombres; i++)
        for (unsigned j = 0; j < 4 && nombres[i][j]; j++)
            if (!strcasecmp(nombres[i][j], s)) return 10 + (int)i;
    return FF_PROTEGIDO;
}

// Mientras se escribe la petición, Esc sigue disponible. Al empezar a buscar
// el objetivo cualquier intervención cancela. Para aprobar se permite acercar
// el puntero y un solo clic izquierdo sobre la barra. La decisión sólo llega
// por el evento confirmado del botón con el id que verifica Blood.
static void ff_intervenir(bool escape, bool movimiento, bool barra) {
    if (ff.fallo || !ff.fase) return;
    if (escape) {
        uint64_t t = ff_ahora();
        if (ff.escape && t >= ff.escape && t - ff.escape <= 1000) ff.fallo = FF_ESCAPE;
        else ff.escape = t;
        return;
    }
    if (ff.fase == FF_HABILITAR) return;
    if (ff.fase == FF_REVISAR && !ff.clic) {
        if (movimiento) return;
        if (barra) { ff.clic = true; return; }
    }
    ff.fallo = FF_PERSONA;
}

static int ff_guardia(bool sondeo) {
    int e = ff_entrada();
    if (e != FF_OK) return e;
    if (ff.fallo) return ff.fallo;
    uint64_t t = ff_ahora();
    if (ff.escape && (!sondeo || t < ff.escape || t - ff.escape > 1000)) return FF_PERSONA;
    if (t >= ff.vence) return ff.fase == FF_PUNTO ? FF_FIN : FF_VENCIDO;
    return FF_OK;
}

static int ff_detener(int causa) {
    ff_cerrar();
    ff = (typeof(ff)){0};
    return causa;
}

int32_t t4_mac_freefall(int32_t op, uint64_t ventana, uint64_t ancho, uint64_t alto, uint64_t barra, int32_t x, int32_t y);

int32_t t4_mac_freefall(int32_t op, uint64_t ventana, uint64_t ancho, uint64_t alto, uint64_t barra, int32_t x, int32_t y) {
    int e;
    if (op == FF_PARAR) return ff_detener(FF_OK);
    if (op == FF_HABILITAR) {
        ff_detener(FF_OK);
        e = ff_abrir(true);
        if (e != FF_OK) return ff_detener(e);
        ff.fase = FF_HABILITAR;
        ff.vence = ff_ahora() + 60000;
        return FF_OK;
    }
    if (op == FF_GUIA) {
        ff_detener(FF_OK);
        e = ff_abrir(false);
        if (e != FF_OK) return ff_detener(e);
    } else {
        if (!ff.fase) return ff_detener(FF_PROTEGIDO);
        e = ff_guardia(op == FF_VIGILAR);
        if (e != FF_OK) return ff_detener(e);
    }
    if (op == FF_VIGILAR) {
        if (ff.fase != FF_HABILITAR && ff_ahora() >= ff.revisar) {
            ff.revisar = ff_ahora() + 250;
            e = ff_ventana(false, false);
            if (e != FF_OK) return ff_detener(e);
        }
        return FF_OK;
    }
    if (op == FF_GUIA || op == FF_CONTROL) {
        if ((op == FF_CONTROL && (ff.fase != FF_HABILITAR || !barra)) ||
            !ventana || ventana > UINT32_MAX || barra > UINT32_MAX || ventana == barra ||
            !ancho || ancho > 32768 || !alto || alto > 32768) return ff_detener(FF_VENTANA);
        ff.fase = op;
        ff.ventana = (uint32_t)ventana;
        ff.barra = (uint32_t)barra;
        ff.ancho = (int)ancho;
        ff.alto = (int)alto;
        ff.vence = ff_ahora() + 45000;
        e = ff_ventana(true, false);
        if (e != FF_OK) return ff_detener(e);
        return FF_OK;
    }
    if (ventana != ff.ventana || barra != ff.barra || ancho != (unsigned)ff.ancho || alto != (unsigned)ff.alto ||
        x < 0 || y < 0 || x >= ff.ancho || y >= ff.alto) return ff_detener(FF_CAMBIO);
    if (op == FF_APRETAR) {
        if (ff.fase != FF_REVISAR || !ff.clic) return ff_detener(FF_FALTA_CLIC);
        if (ff.x != x || ff.y != y) return ff_detener(FF_CAMBIO);
        e = ff_ventana(false, true);
        if (e != FF_OK) return ff_detener(e);
        if (ff_identificar(true) != ff.boton) return ff_detener(FF_CAMBIO);
        // Releer la entrada tras las consultas de accesibilidad, que pueden tardar.
        e = ff_guardia(false);
        if (e != FF_OK) return ff_detener(e);
        ff.fase = FF_APRETAR;
        return ff_detener(ff_apretar());
    }
    if (!((op == FF_PUNTO && (ff.fase == FF_GUIA || ff.fase == FF_CONTROL)) ||
          (op == FF_REVISAR && ff.fase == FF_CONTROL))) return ff_detener(FF_PROTEGIDO);
    ff.x = x;
    ff.y = y;
    e = ff_ventana(false, true);
    if (e != FF_OK) return ff_detener(e);
    if (op == FF_PUNTO) {
        e = ff_mostrar();
        if (e != FF_OK) return ff_detener(e);
        ff.fase = FF_PUNTO;
        ff.vence = ff_ahora() + 3500;
        return FF_OK;
    }
    int boton = ff_identificar(false);
    if (boton < 10) return ff_detener(boton);
    e = ff_guardia(false);
    if (e != FF_OK) return ff_detener(e);
    ff.boton = boton;
    ff.fase = FF_REVISAR;
    ff.vence = ff_ahora() + 15000;
    return boton;
}

#endif
