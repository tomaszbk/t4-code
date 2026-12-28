// Prueba del mismo adaptador que compilan mac/freefall.m y linux/freefall.c.
// Los únicos dispositivos son estas funciones. Nunca se conecta al escritorio.
#include <assert.h>
#include "freefall.h"

static uint64_t reloj = 1;
static int permiso = FF_OK, monitor = FF_OK, destino = FF_OK;
static int apretados, guias, cierres, lecturas;
static bool interrumpe, en_control, aplica;
static const char *etiqueta = "Zoom In";

static uint64_t ff_ahora(void) { return reloj; }
static int ff_abrir(bool control) { en_control = control; return control ? permiso : FF_OK; }
static void ff_cerrar(void) { en_control = false; cierres++; }
static int ff_entrada(void) { return monitor; }
static int ff_ventana(bool inicial, bool punto) {
    assert(!(inicial && punto));
    assert(ff.ventana == 123 && ff.ancho == 800 && ff.alto == 600 && ff.barra == 77);
    return destino;
}
static int ff_mostrar(void) { guias++; return FF_OK; }
static int ff_identificar(bool final) {
    assert(en_control);
    lecturas++;
    if (final && interrumpe) ff_intervenir(false, false, false);
    return ff_boton(etiqueta);
}
static int ff_apretar(void) {
    assert(aplica && en_control && ff.clic && ff.fase == FF_APRETAR);
    apretados++;
    return FF_OK;
}

static int orden(int op) { return t4_mac_freefall(op, 123, 800, 600, 77, 400, 300); }
static void inicio(void) {
    assert(orden(FF_HABILITAR) == FF_OK);
    assert(orden(FF_CONTROL) == FF_OK);
}
static void propone(void) {
    inicio();
    assert(orden(FF_REVISAR) == 12);
    ff_intervenir(false, true, false); // Acercarse a la barra.
    assert(orden(FF_VIGILAR) == FF_OK);
}

int main(void) {
    assert(orden(FF_APRETAR) == FF_PROTEGIDO);
    assert(orden(FF_CONTROL) == FF_PROTEGIDO);
    permiso = FF_PERMISO;
    assert(orden(FF_HABILITAR) == FF_PERMISO);
    assert(orden(FF_GUIA) == FF_OK && !en_control);
    assert(orden(FF_REVISAR) == FF_PROTEGIDO && !lecturas);
    assert(orden(FF_GUIA) == FF_OK);
    assert(orden(FF_PUNTO) == FF_OK && guias == 1);
    reloj += 3500;
    assert(orden(FF_VIGILAR) == FF_FIN && !ff.fase);
    permiso = FF_OK;
    assert(orden(FF_HABILITAR) == FF_OK);
    ff_intervenir(true, false, false);
    reloj += 1000;
    ff_intervenir(true, false, false);
    assert(orden(FF_VIGILAR) == FF_ESCAPE);
    inicio();
    ff_intervenir(true, false, false);
    reloj += 1001;
    assert(orden(FF_VIGILAR) == FF_PERSONA);
    inicio();
    ff_intervenir(false, true, false);
    assert(orden(FF_REVISAR) == FF_PERSONA);
    inicio();
    assert(t4_mac_freefall(FF_REVISAR, 123, 800, 600, 77, 800, 300) == FF_CAMBIO);
    inicio();
    assert(t4_mac_freefall(FF_REVISAR, 123, 800, 600, 77, -1, 300) == FF_CAMBIO);
    inicio();
    assert(t4_mac_freefall(FF_REVISAR, 124, 800, 600, 77, 400, 300) == FF_CAMBIO);
    inicio();
    assert(t4_mac_freefall(FF_REVISAR, 123, 800, 601, 77, 400, 300) == FF_CAMBIO);
    const char *const bloqueados[] = {NULL, "", "Send", "Pay", "Delete", "Confirm", "Password",
        "Run", "Allow", "Close", "Play; send", "Back\n", "Pagar", "Comprar", "Continuar"};
    for (unsigned i = 0; i < sizeof bloqueados / sizeof *bloqueados; i++) {
        inicio();
        etiqueta = bloqueados[i];
        assert(orden(FF_REVISAR) == FF_PROTEGIDO);
    }
    etiqueta = "Acercar";
    propone();
    assert(orden(FF_APRETAR) == FF_FALTA_CLIC);
    propone();
    ff_intervenir(false, false, false);
    assert(orden(FF_APRETAR) == FF_PERSONA);
    propone();
    ff_intervenir(false, false, true);
    assert(t4_mac_freefall(FF_APRETAR, 123, 800, 600, 77, 400, 301) == FF_CAMBIO);
    propone();
    ff_intervenir(false, false, true);
    etiqueta = "Play";
    assert(orden(FF_APRETAR) == FF_CAMBIO);
    etiqueta = "Zoom In";
    propone();
    ff_intervenir(false, false, true);
    destino = FF_CAMBIO;
    assert(orden(FF_APRETAR) == FF_CAMBIO);
    destino = FF_OK;
    propone();
    ff_intervenir(false, false, true);
    interrumpe = true;
    assert(orden(FF_APRETAR) == FF_PERSONA);
    interrumpe = false;
    propone();
    ff_intervenir(false, false, true);
    monitor = FF_MONITOR;
    assert(orden(FF_APRETAR) == FF_MONITOR);
    monitor = FF_OK;
    propone();
    ff_intervenir(false, false, true);
    reloj += 15000;
    assert(orden(FF_APRETAR) == FF_VENCIDO);
    propone();
    ff_intervenir(false, false, true);
    assert(orden(FF_PARAR) == FF_OK);
    assert(orden(FF_APRETAR) == FF_PROTEGIDO && !apretados);
    propone();
    ff_intervenir(false, false, true);
    aplica = true;
    assert(orden(FF_APRETAR) == FF_OK && apretados == 1 && !ff.fase && !en_control);
    assert(orden(FF_APRETAR) == FF_PROTEGIDO && apretados == 1);
    assert(cierres > 0);
    return 0;
}
