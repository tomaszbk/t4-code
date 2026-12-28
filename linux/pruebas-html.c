// Prueba del mismo canal que usa Blood, con una página local sin servidores.
#include "html.c"
#include <assert.h>
#include <stdio.h>

static void plano(const char *s) { t4_mac_html_plano((const uint8_t *)s, strlen(s)); }
static void documento(const char *s) { t4_mac_html_documento((const uint8_t *)s, strlen(s)); }

static void verificar(unsigned w, unsigned h, unsigned fondo) {
    unsigned visto = 0;
    for (unsigned i = 0; i < 600; ++i) {
        uint64_t error = t4_mac_html_fallo();
        if (error) fprintf(stderr, "fallo del visor %llu\n", (unsigned long long)error);
        assert(!error);
        uint64_t medida = t4_mac_html_medida();
        if (medida) {
            uint32_t ancho = medida >> 32, alto = medida;
            size_t n = (size_t)ancho * alto * 4;
            assert(ancho && alto && n <= AREA_MAX * 4);
            uint8_t *imagen = malloc(n);
            assert(imagen && t4_mac_html_pixeles(imagen, n) == 11);
            visto = (imagen[0] << 16) | (imagen[1] << 8) | imagen[2];
            free(imagen);
            if (ancho == w && alto == h && visto == fondo) return;
        }
        usleep(10000);
    }
    fprintf(stderr, "último color #%06x, se esperaba #%06x\n", visto, fondo);
    assert(false);
}

int main(void) {
    assert(t4_mac_html_disponible() == 2);
    const char *normal = "[{\"clave\":11,\"oscuro\":false,\"w\":465,\"h\":252}]";
    documento("11\n<!doctype html><body style='background:#f00000'>"
        "<button style='width:110px;height:70px' onclick='document.body.style.background=\"#cc055e\"'>Cambiar</button>"
        "<script>if(self.origin==='null' && !document.referrer && !window.opener)document.body.style.background='#0a93e1'</script>");
    plano(normal);
    verificar(465, 252, 0x0a93e1);
    plano("{\"clave\":11,\"tipo\":\"pulsar\",\"x\":45,\"y\":42}");
    plano("{\"clave\":11,\"tipo\":\"soltar\",\"x\":45,\"y\":42}");
    verificar(465, 252, 0xcc055e);
    plano("[{\"clave\":11,\"w\":0,\"h\":0}]");
    plano("[{\"clave\":11,\"w\":402,\"h\":185}]");
    verificar(402, 185, 0xcc055e);
    plano("{\"clave\":11,\"tipo\":\"rueda\",\"x\":30,\"y\":28,\"dy\":800}");
    float resto = 0;
    for (int i = 0; i < 160 && !resto; ++i) {
        assert(!t4_mac_html_fallo());
        if (t4_mac_html_medida()) assert(t4_mac_html_pixeles(NULL, 0) == 0);
        resto = t4_mac_html_rueda();
        usleep(10000);
    }
    assert(resto == 50);
    plano("[]");
    assert(canal < 0 && hijo == 0 && imagen < 0);
    documento("12\n<body>cerrar</body>");
    assert(hijo > 0 && kill(hijo, SIGTERM) == 0);
    for (int i = 0; i < 200 && !t4_mac_html_fallo(); ++i) usleep(10000);
    assert(canal < 0);
    documento("11\n<style>body{background:#1c126a}</style>");
    plano(normal);
    verificar(465, 252, 0x1c126a);
    plano("[]");
    puts("OK · origen opaco, clic, ocultar, redimensionar, rueda y reiniciar");
}
