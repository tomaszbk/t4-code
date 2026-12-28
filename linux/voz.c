// Puente de Blood con t4-voz. GTK tiene su propio proceso para no mezclar sus
// ventanas con las de ui ni pasar por el interceptor Wayland de ventana.c.
// Un socket y un proceso por sesión: no se reciclan eventos ni permisos.
#define _GNU_SOURCE
#include <dlfcn.h>
#include <errno.h>
#include <limits.h>
#include <pthread.h>
#include <signal.h>
#include <spawn.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/socket.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>

int32_t t4_mac_voz_orden(const uint8_t *, uint64_t);
uint64_t t4_mac_voz_evento(uint8_t *, uint64_t);

enum { MAX_ORDEN = 131072, CANAL = 3 };
static int canal = -1;
static pid_t hijo;
static char sesion[257], aviso[512];
static uint64_t inicio;
static uint8_t estado[MAX_ORDEN];
static size_t pendiente;

static uint64_t reloj(void) {
    struct timespec t;
    clock_gettime(CLOCK_MONOTONIC, &t);
    return (uint64_t)t.tv_sec * 1000 + t.tv_nsec / 1000000;
}

static int fallo(const char *tipo, const char *texto) {
    if (aviso[0] && strstr(aviso, "\"tipo\":\"fatal\"")) return 0;
    snprintf(aviso, sizeof aviso, "{\"sesion\":\"%s\",\"ms\":%llu,\"tipo\":\"%s\",\"texto\":\"%s\"}",
             sesion, (unsigned long long)(reloj() - inicio), tipo, texto);
    return 0;
}

static void *recoger(void *dato) {
    while (waitpid((pid_t)(intptr_t)dato, NULL, 0) < 0 && errno == EINTR) {}
    return NULL;
}

static void cerrar(void) {
    pendiente = 0;
    if (canal == -1) return;
    close(canal);
    canal = -1;
    // No esperar al portal ni al servidor de sonido durante el cierre.
    if (waitpid(hijo, NULL, WNOHANG) == 0) {
        kill(hijo, SIGTERM);
        pthread_t hilo;
        if (!pthread_create(&hilo, NULL, recoger, (void *)(intptr_t)hijo)) pthread_detach(hilo);
    }
}

static int abrir(void) {
    char ruta[PATH_MAX], tiempo[32];
    ssize_t n = readlink("/proc/self/exe", ruta, sizeof ruta - 1);
    if (n < 1 || (size_t)n >= sizeof ruta - 1) return 0;
    ruta[n] = 0;
    char *nombre = strrchr(ruta, '/');
    if (!nombre || (size_t)(nombre - ruta) + sizeof "/lib/t4-voz" > sizeof ruta) return 0;
    strcpy(nombre, "/lib/t4-voz");
    snprintf(tiempo, sizeof tiempo, "%llu", (unsigned long long)inicio);
    char *args[] = {ruta, tiempo, NULL};
    int par[2];
    if (socketpair(AF_UNIX, SOCK_SEQPACKET | SOCK_CLOEXEC | SOCK_NONBLOCK, 0, par)) return 0;
    posix_spawn_file_actions_t acciones;
    int error = posix_spawn_file_actions_init(&acciones);
    if (!error) {
        error = posix_spawn_file_actions_addclose(&acciones, par[0]) ||
                posix_spawn_file_actions_adddup2(&acciones, par[1], CANAL) ||
                posix_spawn_file_actions_addclosefrom_np(&acciones, CANAL + 1) ||
                posix_spawn(&hijo, ruta, &acciones, NULL, args, environ);
        posix_spawn_file_actions_destroy(&acciones);
    }
    close(par[1]);
    if (error) { close(par[0]); return 0; }
    canal = par[0];
    return 1;
}

// Solo se lee el sobre aquí. Se reenvía el JSON original sin convertir el contenido.
static void *(*nuevo)(void);
static void (*liberar)(void *);
static void *(*leer)(void *, const char *, int);
static size_t (*fin)(void *);
static void (*flags)(void *, int);
static void *(*campo)(const void *, const char *);
static const char *(*cadena)(void *);
static int (*largo)(const void *);
static int (*tipo_de)(const void *);
static int (*soltar)(void *);

static int cargar(void) {
    static void *lib;
    if (!lib) lib = dlopen("libjson-c.so.5", RTLD_LOCAL | RTLD_NOW);
    if (!lib) return 0;
    if (!nuevo) {
#define SIMBOLO(f, n) f = dlsym(lib, #n)
        SIMBOLO(nuevo, json_tokener_new);
        SIMBOLO(liberar, json_tokener_free);
        SIMBOLO(leer, json_tokener_parse_ex);
        SIMBOLO(fin, json_tokener_get_parse_end);
        SIMBOLO(flags, json_tokener_set_flags);
        SIMBOLO(campo, json_object_object_get);
        SIMBOLO(cadena, json_object_get_string);
        SIMBOLO(largo, json_object_get_string_len);
        SIMBOLO(tipo_de, json_object_get_type);
        SIMBOLO(soltar, json_object_put);
#undef SIMBOLO
    }
    return nuevo && liberar && leer && fin && flags && campo && cadena && largo && tipo_de && soltar;
}

static const char *texto(void *j, const char *clave) {
    void *v = campo(j, clave);
    if (!v || tipo_de(v) != 6) return NULL; // json_type_string
    const char *s = cadena(v);
    return s && (int)strlen(s) == largo(v) ? s : NULL;
}

static int enviar(const uint8_t *datos, size_t n, void *j) {
    const char *tipo = texto(j, "tipo");
    if (!tipo) return fallo("error", "Missing voice command.");
    if (!strcmp(tipo, "cerrar")) {
        cerrar();
        aviso[0] = sesion[0] = 0;
        return 1;
    }
    int apertura = !strcmp(tipo, "abrir");
    int cambio = !strcmp(tipo, "estado");
    if (apertura) {
        const char *id = texto(j, "sesion"), *dir = texto(j, "carpeta");
        if (!id || !*id || strlen(id) >= sizeof sesion ||
            id[strspn(id, "0123456789abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ-")])
            return fallo("fatal", "Invalid voice session.");
        cerrar();
        inicio = reloj();
        aviso[0] = 0;
        strcpy(sesion, id);
        if (!dir || *dir != '/' || strlen(dir) >= PATH_MAX || tipo_de(campo(j, "dictado")) != 1)
            return fallo("fatal", "Invalid voice session settings.");
        if (!abrir()) return fallo("fatal", "Cannot launch t4-voz. Check the T4 installation.");
    } else if (canal < 0) {
        return fallo("error", "No open voice session.");
    } else if (!(cambio || !strcmp(tipo, "terminar") || !strcmp(tipo, "confirmar") || !strcmp(tipo, "pausa") || !strcmp(tipo, "foto"))) {
        return fallo("error", "Unknown voice command.");
    }
    if (cambio) pendiente = 0;
    if (send(canal, datos, n, MSG_NOSIGNAL) == (ssize_t)n) return 1;
    if (errno == EAGAIN && !apertura) {
        // Con una respuesta en curso solo importa el estado más reciente.
        if (!cambio) return fallo("error", "Voice commands are backed up. Try again.");
        memcpy(estado, datos, pendiente = n);
        return 1;
    }
    cerrar();
    return fallo("fatal", "The voice bar stopped responding.");
}

int32_t t4_mac_voz_orden(const uint8_t *datos, uint64_t n) {
    if (!inicio) inicio = reloj();
    if (!datos || !n || n > MAX_ORDEN) return fallo("error", "Invalid voice command size.");
    if (!cargar()) return fallo("fatal", "Voice requires libjson-c.so.5.");
    void *parser = nuevo();
    if (!parser) return fallo("fatal", "Cannot start voice.");
    flags(parser, 1 | 16); // JSON_TOKENER_STRICT | JSON_TOKENER_VALIDATE_UTF8
    void *j = leer(parser, (const char *)datos, (int)n);
    int ok = j && tipo_de(j) == 4 && fin(parser) == n
        ? enviar(datos, n, j) : fallo("error", "Invalid voice command.");
    if (j) soltar(j);
    liberar(parser);
    return ok;
}

uint64_t t4_mac_voz_evento(uint8_t *out, uint64_t cap) {
    if (!out || !cap) return 0;
    if (canal >= 0 && !aviso[0]) {
        if (pendiente && send(canal, estado, pendiente, MSG_NOSIGNAL) == (ssize_t)pendiente) pendiente = 0;
        ssize_t n = recv(canal, out, cap, MSG_PEEK | MSG_TRUNC);
        if (n > 0) {
            if ((uint64_t)n > cap) return 0;
            n = recv(canal, out, cap, 0);
            if (n > 0) return (uint64_t)n;
        }
        if (n < 0 && (errno == EAGAIN || errno == EINTR)) return 0;
        cerrar();
        fallo("fatal", "The voice bar closed unexpectedly. Check its desktop dependencies.");
    }
    size_t n = strlen(aviso);
    if (n > cap) return 0;
    memcpy(out, aviso, n);
    aviso[0] = 0;
    return n;
}
