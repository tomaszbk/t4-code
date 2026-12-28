// El puente tal como lo consume Blood, sin bibliotecas adicionales de enlace.
#define _GNU_SOURCE
#include <assert.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include <stdlib.h>
#include <unistd.h>

int32_t t4_mac_voz_orden(const uint8_t *, uint64_t);
uint64_t t4_mac_voz_evento(uint8_t *, uint64_t);

static int orden(const char *s) { return t4_mac_voz_orden((const uint8_t *)s, strlen(s)); }

static void esperar(const char *tipo, const char *sesion) {
    uint8_t buf[65537];
    for (int i = 0; i < 800; i++) {
        uint64_t n = t4_mac_voz_evento(buf, sizeof buf - 1);
        if (n) {
            buf[n] = 0;
            fprintf(stderr, "%s\n", buf);
            assert(strstr((char *)buf, tipo));
            assert(strstr((char *)buf, sesion));
            assert(strstr((char *)buf, "\"ms\":"));
            return;
        }
        usleep(10000);
    }
    assert(0 && "Se agotó la espera de un evento");
}

int main(void) {
    char s[1024];
    assert(!orden("{mal}"));
    esperar("error", "");
    assert(!orden("{\"tipo\":\"abrir\",\"sesion\":\"a-b\",\"carpeta\":\"/tmp\",\"dictado\":false} basura"));
    esperar("error", "");
    assert(!orden("{\"tipo\":\"abrir\",\"sesion\":\"a-b\",\"carpeta\":\"relativa\",\"dictado\":false}"));
    esperar("fatal", "a-b");
    for (int i = 0; i < 2; i++) {
        const char *id = i ? "otra-2" : "sesion-1";
        snprintf(s, sizeof s,
            "{\"titulo\":\"áñ \\\"test\\\"\",\"sesion\":\"%s\",\"carpeta\":\"%s/%s\",\"dictado\":%s,\"sinMicro\":true,\"tipo\":\"abrir\"}X",
            id, getenv("HOME"), id, i ? "true" : "false");
        assert(t4_mac_voz_orden((uint8_t *)s, strlen(s) - 1));
        assert(orden("{\"tipo\":\"pausa\",\"si\":true}"));
        esperar("\"si\":true", id);
        assert(orden("{\"tipo\":\"pausa\",\"si\":false}"));
        esperar("\"si\":false", id);
        assert(orden("{\"tipo\":\"terminar\"}"));
        esperar("\"fin\"", id);
        assert(orden("{\"tipo\":\"foto\",\"pedido\":\"ff-sin-ventana\",\"ms\":2}"));
        esperar("\"ventana\":0", id);
        assert(orden("{\"tipo\":\"cerrar\"}"));
        assert(!t4_mac_voz_evento((uint8_t *)s, sizeof s));
    }
    puts("OK · puente sin enlaces extra, texto, pausa, terminar, foto tardía, reinicio");
    return 0;
}
