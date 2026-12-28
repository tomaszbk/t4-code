// Un escritorio sin AT-SPI permite anotar con aviso, pero no controlar.
#include "../voz/voz.h"

static GMainLoop *bucle;
static int terminadas;

static void revisar(Campos resultado, void *dato) {
    (void)dato;
    g_assert_cmpint(resultado, ==, INCIERTO);
    if (++terminadas == 2) g_main_loop_quit(bucle);
}

static gboolean vencer(void *dato) {
    (void)dato;
    g_main_loop_quit(bucle);
    return G_SOURCE_REMOVE;
}

int main(void) {
    bucle = g_main_loop_new(NULL, FALSE);
    g_timeout_add_seconds(4, vencer, NULL);
    for (int i = 0; i < 2; i++) revisar_campos((Cliente){ .pid = 1 }, revisar, NULL);
    g_main_loop_run(bucle);
    g_assert_cmpint(terminadas, ==, 2);
    g_main_loop_unref(bucle);
    g_print("OK: sin bus de accesibilidad no se habilita el control\n");
    return 0;
}
