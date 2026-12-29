#define _GNU_SOURCE
#include "prueba.h"
#define main barra_main
#include "../voz/barra.c"
#undef main

// El enlace de esta prueba redirige solo la fuente de GStreamer. El
// cortador se ejercita desde afuera, por sus eventos y archivos de salida.
#include <gst/app/gstappsrc.h>
static GstAppSrc *generador;
GstElement *__real_gst_parse_launch(const char *, GError **);
GstElement *__wrap_gst_parse_launch(const char *cadena, GError **err) {
    assert(g_str_has_prefix(cadena, "pulsesrc "));
    const char *resto = strchr(cadena, '!');
    assert(resto);
    g_autofree char *s = g_strconcat("appsrc name=generador is-live=true format=time "
        "caps=audio/x-raw,format=S16LE,layout=interleaved,channels=1,rate=16000 ", resto, NULL);
    GstElement *tubo = __real_gst_parse_launch(s, err);
    assert(tubo);
    gst_clear_object(&generador);
    generador = GST_APP_SRC(gst_bin_get_by_name(GST_BIN(tubo), "generador"));
    return tubo;
}

static void sonido(gboolean hablar, int cantidad) {
    while (cantidad > 0) {
        int n = MIN(cantidad, 8000);
        GstBuffer *b = gst_buffer_new_allocate(NULL, n * 2, NULL);
        GstMapInfo m;
        assert(gst_buffer_map(b, &m, GST_MAP_WRITE));
        int16_t *p = (int16_t *)m.data;
        for (int i = 0; i < n; i++) p[i] = hablar ? ((i / 20) % 2 ? -1200 : 1200) : 0;
        gst_buffer_unmap(b, &m);
        assert(gst_app_src_push_buffer(generador, b) == GST_FLOW_OK);
        cantidad -= n;
    }
    procesar(100);
}

static int lector;
static int64_t ultimo_ms;
static json_object *anterior;
json_object *leer_evento(const char *tipo) {
    char s[65537];
    ssize_t n = recv(lector, s, 65536, 0);
    if (n <= 0) fprintf(stderr, "Falta evento %s\n", tipo);
    assert(n > 0);
    s[n] = 0;
    if (anterior) json_object_put(anterior);
    anterior = json_tokener_parse(s);
    if (strcmp(texto(anterior, "tipo"), tipo)) fprintf(stderr, "Se esperaba %s, llegó %s\n", tipo, s);
    assert(!strcmp(texto(anterior, "tipo"), tipo));
    assert(!strcmp(texto(anterior, "sesion"), "prueba"));
    int64_t ms = json_object_get_int64(json_object_object_get(anterior, "ms"));
    assert(ms >= ultimo_ms);
    ultimo_ms = ms;
    return anterior;
}

void sin_evento(void) {
    char s[65537] = {0};
    ssize_t n = recv(lector, s, 65536, 0);
    if (n >= 0) fprintf(stderr, "Evento inesperado %s\n", s);
    assert(n < 0 && errno == EAGAIN);
}

static void enviar(const char *s) {
    json_object *j = json_tokener_parse(s);
    assert(j);
    orden(j);
    json_object_put(j);
}

void procesar(int milisegundos) {
    int64_t fin = ahora() + milisegundos;
    do {
        while (g_main_context_iteration(NULL, FALSE)) {}
        g_usleep(2000);
    } while (ahora() < fin);
}

static size_t tamano_audio(void) {
    json_object *j = leer_evento("audio");
    assert(json_object_is_type(json_object_object_get(j, "desde"), json_type_int));
    assert(json_object_get_int64(json_object_object_get(j, "desde")) >= 0);
    struct stat st;
    const char *ruta = texto(j, "ruta");
    assert(g_str_has_prefix(ruta, carpeta) && g_str_has_suffix(ruta, ".pcm"));
    assert(!stat(ruta, &st) && (st.st_mode & 0777) == 0600);
    assert(st.st_size <= 320000 && st.st_size > 0 && !(st.st_size % 2));
    return st.st_size;
}

static void probar_audio(void) {
    micro_abrir();
    sonido(FALSE, 32000);
    leer_evento("listoMicro");
    sin_evento();
    sonido(TRUE, 16000);
    sonido(FALSE, 32000);
    size_t n = tamano_audio();
    assert(n >= 32000 && n < 64000);
    sin_evento();
    sonido(TRUE, 176137);
    assert(tamano_audio() <= 320000);
    micro_cerrar(TRUE);
    assert(tamano_audio() >= 32000);
    sin_evento();
    puts("OK · PCM16, silencio, ataque, marcas, 10 segundos, último bloque parcial");
}

void pulsar_captura(gboolean dibujo) {
    assert(!voz.compartiendo && gtk_widget_is_sensitive(camara) && gtk_widget_is_sensitive(lapiz));
    assert(!strcmp(gtk_button_get_label(GTK_BUTTON(pantalla)), "Share screen"));
    gtk_button_clicked(GTK_BUTTON(dibujo ? lapiz : camara));
}

static void probar_barra(void) {
    enviar("{\"tipo\":\"estado\",\"integrada\":true}");
    assert(!gtk_widget_get_visible(voz.barra));
    enviar("{\"tipo\":\"estado\",\"integrada\":false}");
    assert(gtk_widget_get_visible(voz.barra));
    enviar("{\"tipo\":\"estado\",\"micro\":\"Listening\",\"agente\":\"Asking agent…\",\"control\":true,"
           "\"respuesta\":\"The notes are saved locally. You can review them before sending.\",\"notas\":3}");
    assert(!strcmp(gtk_label_get_text(GTK_LABEL(micro)), "Mic off"));
    assert(!strcmp(gtk_label_get_text(GTK_LABEL(agente)), "Asking agent…"));
    assert(!strcmp(gtk_label_get_text(GTK_LABEL(notas)), "3 notes"));
    assert(gtk_widget_get_visible(scroll));
    gtk_entry_set_text(GTK_ENTRY(entrada), "  ¿Y en Linux?  ");
    g_signal_emit_by_name(entrada, "activate");
    assert(!strcmp(texto(leer_evento("nota"), "texto"), "¿Y en Linux?"));
    pedir_control();
    assert(!json_object_get_boolean(json_object_object_get(leer_evento("control"), "si")));
    enviar("{\"tipo\":\"confirmar\",\"texto\":\"Zoom in?\",\"pedido\":\"ff-1\"}");
    assert(gtk_widget_get_visible(confirmacion));
    enviar("{\"tipo\":\"confirmar\",\"texto\":\"\",\"pedido\":\"\"}");
    assert(!gtk_widget_get_visible(confirmacion));
    aprobar();
    sin_evento();
    enviar("{\"tipo\":\"confirmar\",\"texto\":\"Zoom in?\",\"pedido\":\"ff-2\"}");
    aprobar();
    aprobar();
    json_object *j = leer_evento("confirmado");
    assert(!strcmp(texto(j, "pedido"), "ff-2") && json_object_get_boolean(json_object_object_get(j, "si")));
    sin_evento();
    enviar("{\"tipo\":\"confirmar\",\"texto\":\"Zoom in?\",\"pedido\":\"ff-3\"}");
    parar();
    j = leer_evento("confirmado");
    assert(!strcmp(texto(j, "pedido"), "ff-3") && !json_object_get_boolean(json_object_object_get(j, "si")));
    leer_evento("parar");
    barra_control(FALSE);
    procesar(100);
    int w = gtk_widget_get_allocated_width(voz.barra), h = gtk_widget_get_allocated_height(voz.barra);
    assert(w <= 760 && h < 480);
    GtkWindow *panel = GTK_WINDOW(voz.barra);
    gtk_window_move(panel, 2700, -400);
    procesar(80);
    reubicar_barra(gtk_window_get_screen(panel), panel);
    procesar(80);
    int bx, by;
    gtk_window_get_position(panel, &bx, &by);
    assert(bx >= 0 && by >= 0 && bx + w <= 1440 && by + h <= 900);
    cairo_surface_t *superficie = lienzo(w, h);
    cairo_t *cr = cairo_create(superficie);
    gtk_widget_draw(voz.barra, cr);
    cairo_destroy(cr);
    cairo_surface_write_to_png(superficie, "barra.png");
    cairo_surface_destroy(superficie);
    puts("OK · entrada, respuesta, control, aprobación única, cancelación y Stop");
}

void pulsar_video(void) {
    assert(gtk_widget_is_sensitive(grabar));
    gtk_button_clicked(GTK_BUTTON(grabar));
}

void comprobar_video(int minimo) {
    int64_t limite = ahora() + 10000;
    while (video_pendiente() && ahora() < limite) procesar(10);
    assert(!video_pendiente());
    json_object *j = leer_evento("video");
    const char *ruta = texto(j, "ruta");
    int ms = json_object_get_int(json_object_object_get(j, "duracionMs"));
    assert(ms >= minimo);
    struct stat st;
    assert(!stat(ruta, &st) && st.st_size > 0 && (st.st_mode & 0777) == 0600);
    char *args[] = {"ffprobe", "-v", "error", "-count_frames", "-show_streams", "-of", "json", (char *)ruta, NULL};
    g_autofree char *salida = NULL;
    int estado;
    assert(g_spawn_sync(NULL, args, NULL, G_SPAWN_SEARCH_PATH, NULL, NULL, &salida, NULL, &estado, NULL) && !estado);
    json_object *informe = json_tokener_parse(salida);
    json_object *pista = json_object_array_get_idx(json_object_object_get(informe, "streams"), 0);
    gboolean mp4 = !strcmp(texto(j, "mime"), "video/mp4");
    assert(mp4 || !strcmp(texto(j, "mime"), "video/webm"));
    assert(g_str_has_suffix(ruta, mp4 ? ".mp4" : ".webm"));
    assert(!strcmp(texto(pista, "codec_name"), mp4 ? "h264" : "vp8"));
    assert(!strcmp(texto(pista, "pix_fmt"), "yuv420p"));
    assert(!strcmp(texto(pista, "r_frame_rate"), "10/1"));
    assert(json_object_get_int(json_object_object_get(pista, "nb_read_frames")) * 100 == ms);
    int w = json_object_get_int(json_object_object_get(pista, "width"));
    int h = json_object_get_int(json_object_object_get(pista, "height"));
    assert(!(w % 2) && !(h % 2) && MAX(w, h) <= 1280);
    printf("OK · %s %dx%d, %d ms, %ld bytes, decodificado con ffprobe\n", texto(j, "mime"), w, h, ms, (long)st.st_size);
    json_object_put(informe);
}

static void probar_fin(void) {
    sin_micro = FALSE;
    micro_abrir();
    sonido(TRUE, 8130);
    leer_evento("listoMicro");
    pausar(TRUE);
    tamano_audio();
    leer_evento("pausa");
    procesar(50);
    sin_evento();
    pausar(FALSE);
    leer_evento("pausa");
    sonido(TRUE, 8130);
    leer_evento("listoMicro");
    int64_t ms = ahora();
    recibir((Cuadro){lienzo(80, 40), 80, 40, 0, ms}, "Synthetic", NULL);
    leer_evento("pantalla");
    pulsar_video();
    assert(video_grabando());
    anotar();
    iniciar_trazo();
    pulsar_en_dibujo("Done");
    tamano_audio();
    json_object *dibujo = leer_evento("foto");
    assert(!*texto(dibujo, "pedido") && *texto(dibujo, "ruta"));
    assert(json_object_get_boolean(json_object_object_get(leer_evento("pantalla"), "alTerminar")));
    comprobar_video(100);
    leer_evento("fin");
    enviar("{\"tipo\":\"terminar\"}");
    sin_evento();
    foto("tarde", ms);
    assert(*texto(leer_evento("foto"), "ruta"));
    foto("repetida", ms);
    assert(!*texto(leer_evento("foto"), "ruta"));
    procesar(100);
    sin_evento();
    puts("OK · GStreamer sintético, pausa, reanudación, audio antes de fin, foto tardía");
}

int main(void) {
    int par[2];
    assert(!socketpair(AF_UNIX, SOCK_SEQPACKET | SOCK_NONBLOCK, 0, par));
    assert(dup2(par[0], CANAL) == CANAL);
    lector = par[1];
    voz.inicio = g_get_monotonic_time() / 1000;
    g_autofree char *j = g_strdup_printf("{\"tipo\":\"abrir\",\"sesion\":\"prueba\",\"sinMicro\":true,"
        "\"carpeta\":\"%s/test\",\"titulo\":\"Voice annotations\",\"dictado\":false}", getenv("HOME"));
    enviar(j);
    assert(!terminado && !generador);
    procesar(50);
    probar_capa(entrada);
    probar_barra();
    probar_audio();
    probar_x11();
    probar_portal();
    probar_dbus();
    probar_fin();
    // Una sesión cancelada no deja un archivo a medio escribir ni un evento tardío.
    voz.fin = FALSE;
    recibir((Cuadro){lienzo(1281, 721), 1281, 721, 0, ahora()}, "Synthetic", NULL);
    leer_evento("pantalla");
    assert(g_file_set_contents("sin-lectura", "", 0, NULL));
    int64_t inicio = ahora();
    video_iniciar();
    procesar(350);
    assert(ahora() - inicio < 2000);
    assert(video_grabando());
    unsigned parcial = archivo;
    cancelar();
    leer_evento("pantalla");
    leer_evento("cancelar");
    procesar(500);
    assert(!video_pendiente());
    for (int i = 0; i < 2; i++) {
        g_autofree char *ruta = g_strdup_printf("%s/voz-%08u.%s", carpeta, parcial, i ? "mp4" : "webm");
        assert(!g_file_test(ruta, G_FILE_TEST_EXISTS));
    }
    sin_evento();
    puts("OK · cancelar elimina el clip en curso");
    gst_clear_object(&generador);
    return 0;
}
