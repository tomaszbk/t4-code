// El módulo opcional usa GIO. El ejecutable de Blood no necesita enlazarlo,
// y sin él mantiene el cierre habitual. Se busca sólo junto al ejecutable.
#define _GNU_SOURCE
#include <dlfcn.h>
#include <limits.h>
#include <string.h>
#include <unistd.h>
#include "../src/avisos.h"

static int32_t (*estado)(int32_t);
static void (*aviso)(const uint8_t *, uint64_t, const uint8_t *, uint64_t, const uint8_t *, uint64_t, int32_t);
static uint64_t (*toque)(uint8_t *, uint64_t);

static void cargar(void) {
    char ruta[PATH_MAX];
    ssize_t n = readlink("/proc/self/exe", ruta, sizeof ruta - 1);
    if (n < 1 || (size_t)n >= sizeof ruta - 1) return;
    ruta[n] = 0;
    char *fin = strrchr(ruta, '/');
    if (!fin || (size_t)(fin - ruta) + sizeof "/lib/t4-avisos.so" > sizeof ruta) return;
    strcpy(fin, "/lib/t4-avisos.so");
    void *lib = dlopen(ruta, RTLD_NOW | RTLD_LOCAL);
    if (!lib) return;
    estado = dlsym(lib, "t4_estado");
    aviso = dlsym(lib, "t4_aviso");
    toque = dlsym(lib, "t4_toque");
    if (!estado || !aviso || !toque) {
        estado = NULL;
        aviso = NULL;
        toque = NULL;
        dlclose(lib);
    }
}

int32_t t4_mac_escritorio(int32_t modo) {
    static int intento;
    if (modo > 0 && !intento) { cargar(); intento = 1; }
    if (estado) return estado(modo);
    return modo > 0 && (modo & T4_AVISOS) ? T4_SIN_AVISOS : 0;
}

void t4_mac_aviso(const uint8_t *clave, uint64_t n, const uint8_t *titulo, uint64_t ancho, const uint8_t *texto, uint64_t largo, int32_t sonido) {
    if (aviso) aviso(clave, n, titulo, ancho, texto, largo, sonido);
}

uint64_t t4_mac_toque_aviso(uint8_t *sale, uint64_t espacio) { return toque ? toque(sale, espacio) : 0; }
