// La ventana de Blood no es de GTK. El visor dibuja fuera de pantalla y
// le entrega a Blood una textura solo cuando cambia, sin abrir un navegador.
// El auxiliar es opcional. Un fallo deja disponible «Open in browser».
#define _GNU_SOURCE
#include "html-canal.h"
#include <limits.h>
#include <signal.h>
#include <spawn.h>
#include <stdlib.h>
#include <string.h>
#include <sys/wait.h>
#include <time.h>

int32_t t4_mac_html_disponible(void);
void t4_mac_html_documento(const uint8_t *, uint64_t);
void t4_mac_html_plano(const uint8_t *, uint64_t);
float t4_mac_html_rueda(void);
uint64_t t4_mac_html_fallo(void);
uint64_t t4_mac_html_medida(void);
uint64_t t4_mac_html_pixeles(uint8_t *, uint64_t);

static int canal = -1, imagen = -1;
static pid_t hijo;
static char auxiliar[PATH_MAX];
static Paquete listo;
static bool roto;
static float rueda;
static uint64_t espera;

static uint64_t ms(void) {
    struct timespec t;
    clock_gettime(CLOCK_MONOTONIC, &t);
    return 1000 * (uint64_t)t.tv_sec + (uint64_t)t.tv_nsec / 1000000;
}

static void cerrar(void) {
    if (imagen >= 0) close(imagen);
    if (canal >= 0) close(canal);
    imagen = canal = -1;
    rueda = 0;
    espera = 0;
    if (hijo > 0) {
        // El cierre del canal sale del bucle de GTK. Darle un cuadro para
        // retirar sus páginas, incluso cuando la ventana principal se va.
        pid_t r = 0;
        for (int i = 0; i < 16 && !r; ++i) {
            do r = waitpid(hijo, NULL, WNOHANG); while (r < 0 && errno == EINTR);
            if (!r) usleep(1000);
        }
        if (!r) {
            kill(hijo, SIGKILL);
            while (waitpid(hijo, NULL, 0) < 0 && errno == EINTR) {}
        }
        hijo = 0;
    }
}

static void fallo(void) { cerrar(); roto = true; }

int32_t t4_mac_html_disponible(void) {
    ssize_t n = readlink("/proc/self/exe", auxiliar, sizeof auxiliar - 1);
    if (n <= 0 || n == sizeof auxiliar - 1) return 0;
    auxiliar[n] = 0;
    char *fin = strrchr(auxiliar, '/');
    if (!fin || (size_t)(fin - auxiliar) + sizeof "/lib/t4-html" > sizeof auxiliar) return 0;
    strcpy(fin, "/lib/t4-html");
    return access(auxiliar, X_OK) == 0 ? 2 : 0;
}

static bool iniciar(void) {
    if (canal >= 0) return true;
    if (roto || !*auxiliar) return false;
    int par[2];
    if (socketpair(AF_UNIX, SOCK_SEQPACKET | SOCK_CLOEXEC, 0, par)) return false;
    posix_spawn_file_actions_t a;
    int r = posix_spawn_file_actions_init(&a);
    if (r == 0) {
        r = posix_spawn_file_actions_adddup2(&a, par[1], CANAL_HTML);
        if (!r) r = posix_spawn_file_actions_addclosefrom_np(&a, CANAL_HTML + 1);
        char *argv[] = {auxiliar, NULL};
        pid_t pid;
        if (!r) r = posix_spawn(&pid, auxiliar, &a, NULL, argv, environ);
        if (!r) hijo = pid;
        posix_spawn_file_actions_destroy(&a);
    }
    close(par[1]);
    if (r) { close(par[0]); return false; }
    canal = par[0];
    // El plazo para cada documento lo lleva el visor mientras está visible.
    espera = ms() + 20000;
    return true;
}

void t4_mac_html_documento(const uint8_t *datos, uint64_t largo) {
    if (!datos || largo < 3 || largo > HTML_MAX + 21) return fallo();
    uint64_t clave = 0;
    size_t i = 0;
    for (; i < largo && datos[i] >= '0' && datos[i] <= '9'; i++) {
        unsigned digito = datos[i] - '0';
        if (clave > (UINT64_MAX - digito) / 10) return fallo();
        clave = 10 * clave + digito;
    }
    if (!clave || i + 1 >= largo || datos[i++] != '\n' || largo - i > HTML_MAX || !iniciar()) return fallo();
    Paquete p = {.tipo = DOCUMENTO, .clave = clave, .largo = (uint32_t)(largo - i)};
    int fd = memoria_html(p.largo);
    if (fd < 0) return fallo();
    bool ok = pwrite(fd, datos + i, p.largo, 0) == p.largo && mandar_html(canal, p, NULL, fd);
    close(fd);
    if (!ok) fallo();
}

void t4_mac_html_plano(const uint8_t *datos, uint64_t largo) {
    if (largo == 2 && datos && !memcmp(datos, "[]", 2)) { cerrar(); return; }
    if (canal < 0 || !largo || !datos) return;
    Paquete p = {.tipo = datos[0] == '{' ? ENTRADA : PLANO, .largo = (uint32_t)largo};
    if (largo > DATOS_MAX || !mandar_html(canal, p, datos, -1)) fallo();
}

float t4_mac_html_rueda(void) {
    float r = rueda;
    rueda = 0;
    return r;
}

uint64_t t4_mac_html_fallo(void) {
    for (int i = 0; canal >= 0 && imagen < 0 && i < 16; i++) {
        Paquete p;
        int fd;
        int r = recibir_html(canal, &p, NULL, &fd);
        if (!r) break;
        if (r < 0) { fallo(); break; }
        if (fd >= 0) {
            if (p.tipo == CUADRO && p.clave && p.ancho > 0 && p.ancho <= 4096 && p.alto > 0 && p.alto <= 2048 &&
                p.largo == (uint32_t)p.ancho * p.alto * 4) {
                imagen = fd;
                listo = p;
                break;
            }
            close(fd);
        } else if (p.tipo == INICIADO && espera) {
            espera = 0;
            continue;
        } else if (p.tipo == FALLO && p.clave) {
            return p.clave;
        } else if (p.tipo == RUEDA && p.ancho >= -64000 && p.ancho <= 64000) {
            rueda += p.ancho / 16.f;
            continue;
        }
        fallo();
        break;
    }
    if (espera && ms() >= espera) fallo();
    if (!roto) return 0;
    roto = false;
    return UINT64_MAX;
}

uint64_t t4_mac_html_medida(void) {
    return imagen < 0 ? 0 : ((uint64_t)listo.ancho << 32) | (uint32_t)listo.alto;
}

uint64_t t4_mac_html_pixeles(uint8_t *salida, uint64_t n) {
    if (imagen < 0) return 0;
    bool ok = salida && n == listo.largo && pread(imagen, salida, n, 0) == (ssize_t)n;
    close(imagen);
    imagen = -1;
    if (!mandar_html(canal, (Paquete){.tipo = RECIBIDO, .clave = listo.clave}, NULL, -1)) fallo();
    return ok ? listo.clave : 0;
}
