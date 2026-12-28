// Canal privado entre T4 y su visor de HTML. Los mensajes chicos viajan
// en un paquete cada uno. Los documentos y píxeles van por memoria anónima
// de solo lectura, sin rutas de archivo compartidas con las páginas.
#pragma once
#include <errno.h>
#include <fcntl.h>
#include <stdbool.h>
#include <stdint.h>
#include <sys/mman.h>
#include <sys/socket.h>
#include <sys/stat.h>
#include <unistd.h>

enum { CANAL_HTML = 3, HTML_MAX = 25 * 1024 * 1024, DATOS_MAX = 16384, AREA_MAX = 4096 * 2048 };
enum { DOCUMENTO = 1, PLANO, ENTRADA, RECIBIDO, CUADRO, FALLO, RUEDA, INICIADO };
typedef struct {
    uint64_t clave;
    int32_t tipo, ancho, alto;
    uint32_t largo;
} Paquete;
enum { FIJAR = F_SEAL_SEAL | F_SEAL_GROW | F_SEAL_SHRINK | F_SEAL_WRITE };

static inline int memoria_html(size_t bytes) {
    int fd = memfd_create("t4-vista", MFD_CLOEXEC | MFD_ALLOW_SEALING);
    if (fd >= 0 && ftruncate(fd, (off_t)bytes)) { close(fd); return -1; }
    return fd;
}

static inline bool mandar_html(int socket, Paquete p, const void *texto, int fd) {
    struct iovec partes[] = {{&p, sizeof p}, {(void *)texto, p.largo}};
    union { struct cmsghdr alinear; char bytes[CMSG_SPACE(sizeof(int))]; } control = {0};
    struct msghdr msg = {.msg_iov = partes, .msg_iovlen = texto ? 2 : 1};
    if (fd >= 0) {
        if (fcntl(fd, F_ADD_SEALS, FIJAR) < 0) return false;
        msg.msg_control = control.bytes;
        msg.msg_controllen = sizeof control.bytes;
        struct cmsghdr *c = CMSG_FIRSTHDR(&msg);
        c->cmsg_level = SOL_SOCKET;
        c->cmsg_type = SCM_RIGHTS;
        c->cmsg_len = CMSG_LEN(sizeof(int));
        __builtin_memcpy(CMSG_DATA(c), &fd, sizeof fd);
    }
    ssize_t n;
    do n = sendmsg(socket, &msg, MSG_NOSIGNAL | MSG_DONTWAIT); while (n < 0 && errno == EINTR);
    return n == (ssize_t)(sizeof p + (texto ? p.largo : 0));
}

// Devuelve 1 si hay un paquete, 0 si no llegó y -1 si hay que cerrar el canal.
static inline int recibir_html(int socket, Paquete *p, char *texto, int *fd) {
    struct iovec partes[] = {{p, sizeof *p}, {texto, DATOS_MAX}};
    union { struct cmsghdr alinear; char bytes[CMSG_SPACE(sizeof(int))]; } control = {0};
    struct msghdr msg = {.msg_iov = partes, .msg_iovlen = texto ? 2 : 1,
        .msg_control = control.bytes, .msg_controllen = sizeof control.bytes};
    ssize_t n;
    *fd = -1;
    do n = recvmsg(socket, &msg, MSG_DONTWAIT | MSG_CMSG_CLOEXEC); while (n < 0 && errno == EINTR);
    if (n < 0) return errno == EAGAIN ? 0 : -1;
    bool valido = n >= (ssize_t)sizeof *p && !(msg.msg_flags & (MSG_TRUNC | MSG_CTRUNC));
    for (struct cmsghdr *c = CMSG_FIRSTHDR(&msg); c; c = CMSG_NXTHDR(&msg, c)) {
        if (c->cmsg_type != SCM_RIGHTS || c->cmsg_level != SOL_SOCKET) { valido = false; continue; }
        size_t cantidad = (c->cmsg_len - CMSG_LEN(0)) / sizeof(int);
        for (size_t i = 0; i < cantidad; ++i) {
            int v;
            __builtin_memcpy(&v, CMSG_DATA(c) + i * sizeof v, sizeof v);
            if (*fd != -1) { close(v); valido = false; } else *fd = v;
        }
    }
    if (*fd >= 0) {
        struct stat st;
        valido = valido && n == (ssize_t)sizeof *p && fcntl(*fd, F_GET_SEALS) == FIJAR &&
                 fstat(*fd, &st) == 0 && st.st_size == (off_t)p->largo;
    } else {
        valido = valido && p->largo <= DATOS_MAX && n == (ssize_t)(sizeof *p + p->largo);
    }
    if (!valido) {
        if (*fd >= 0) close(*fd);
        *fd = -1;
        return -1;
    }
    return 1;
}
