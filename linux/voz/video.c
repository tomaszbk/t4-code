// Un solo clip en vuelo, incluso mientras FFmpeg mueve el índice del MP4.
// GTK conserva el cuadro más reciente y como máximo una escritura asíncrona.
#include "voz.h"
#include <signal.h>
#include <sys/stat.h>
#include <unistd.h>

enum { PASO = 100, TOPE = 45000000, MAXIMO = 50000000 };
static struct {
    GSubprocess *proceso;
    cairo_surface_t *fuente, *salida;
    char *ruta;
    guint reloj, plazo;
    int64_t inicio, enviados, objetivo;
    gboolean webm, escribiendo, cerrando, cancelar, esperando, tubo_cerrado;
} clip;

gboolean video_pendiente(void) { return clip.proceso != NULL; }
gboolean video_grabando(void) { return video_pendiente() && !clip.cerrando; }

static void enviar_cuadro(void);

static void limpiar(const char *fallo) {
    if (clip.reloj) g_source_remove(clip.reloj);
    if (clip.plazo) g_source_remove(clip.plazo);
    if (clip.ruta && (fallo || clip.cancelar)) unlink(clip.ruta);
    if (clip.fuente) cairo_surface_destroy(clip.fuente);
    if (clip.salida) cairo_surface_destroy(clip.salida);
    g_free(clip.ruta);
    g_clear_object(&clip.proceso);
    gboolean cancelar = clip.cancelar;
    memset(&clip, 0, sizeof clip);
    if (cancelar) return;
    if (fallo) error(fallo);
    barra_video();
    if (voz.fin) emitir(evento("fin"));
}

static void terminado(GObject *obj, GAsyncResult *r, void *datos) {
    (void)datos;
    struct stat st;
    if (!g_subprocess_wait_check_finish(G_SUBPROCESS(obj), r, NULL) || !clip.enviados ||
        stat(clip.ruta, &st) || st.st_size <= 0 || st.st_size > MAXIMO) {
        limpiar("Could not save the video. Check FFmpeg and available disk space.");
        return;
    }
    if (!clip.cancelar) {
        json_object *j = evento("video");
        json_object_object_add(j, "ruta", json_object_new_string(clip.ruta));
        json_object_object_add(j, "duracionMs", json_object_new_int64(clip.enviados * PASO));
        json_object_object_add(j, "mime", json_object_new_string(clip.webm ? "video/webm" : "video/mp4"));
        emitir(j);
    }
    limpiar(NULL);
}

static gboolean vencio(void *datos) {
    (void)datos;
    clip.plazo = 0;
    g_subprocess_force_exit(clip.proceso);
    return G_SOURCE_REMOVE;
}

// Un cuadro ocupa muchos búferes del tubo. Incluso si el descriptor es
// bloqueante, sólo el trabajador espera a que el hijo vuelva a leer.
static void escribir(GTask *tarea, void *obj, void *datos, GCancellable *cancelar) {
    cairo_surface_t *superficie = datos;
    size_t n = (size_t)cairo_image_surface_get_stride(superficie) * cairo_image_surface_get_height(superficie);
    gboolean ok = g_output_stream_write_all(G_OUTPUT_STREAM(obj), cairo_image_surface_get_data(superficie),
                                             n, NULL, cancelar, NULL);
    g_task_return_boolean(tarea, ok);
}

static void escrito(GObject *obj, GAsyncResult *r, void *datos) {
    (void)obj; (void)datos;
    clip.escribiendo = FALSE;
    if (!clip.cerrando && clip.plazo) { g_source_remove(clip.plazo); clip.plazo = 0; }
    if (g_task_propagate_boolean(G_TASK(r), NULL)) clip.enviados++;
    else {
        clip.tubo_cerrado = TRUE;
        // Puede haber terminado por -fs. Sólo aceptar una salida exitosa.
        clip.objetivo = clip.enviados;
        if (!clip.cerrando) { video_detener(FALSE); return; }
    }
    enviar_cuadro();
}

static void enviar_cuadro(void) {
    if (clip.escribiendo || clip.esperando || !clip.salida) return;
    GOutputStream *tubo = g_subprocess_get_stdin_pipe(clip.proceso);
    if (clip.cancelar || clip.enviados >= clip.objetivo) {
        if (clip.cerrando) {
            clip.esperando = TRUE;
            g_output_stream_close_async(tubo, G_PRIORITY_DEFAULT, NULL, NULL, NULL);
            g_subprocess_wait_check_async(clip.proceso, NULL, terminado, NULL);
        }
        return;
    }
    int w = cairo_image_surface_get_width(clip.salida), h = cairo_image_surface_get_height(clip.salida);
    int x = cairo_image_surface_get_width(clip.fuente), y = cairo_image_surface_get_height(clip.fuente);
    double escala = MIN((double)w / x, (double)h / y);
    cairo_t *cr = cairo_create(clip.salida);
    cairo_set_source_rgb(cr, 0, 0, 0);
    cairo_paint(cr);
    cairo_translate(cr, (w - x * escala) / 2, (h - y * escala) / 2);
    cairo_scale(cr, escala, escala);
    cairo_set_source_surface(cr, clip.fuente, 0, 0);
    cairo_paint(cr);
    cairo_destroy(cr);
    cairo_surface_flush(clip.salida);
    clip.escribiendo = TRUE;
    if (!clip.cerrando) clip.plazo = g_timeout_add(5000, vencio, NULL);
    g_autoptr(GTask) tarea = g_task_new(tubo, NULL, escrito, NULL);
    // La superficie no se reutiliza ni se libera hasta que vuelva escrito().
    g_task_set_task_data(tarea, clip.salida, NULL);
    g_task_run_in_thread(tarea, escribir);
}

void video_detener(gboolean cancelar) {
    if (!video_pendiente()) return;
    if (cancelar) {
        clip.cancelar = TRUE;
        if (clip.ruta) unlink(clip.ruta);
        g_subprocess_force_exit(clip.proceso);
    }
    if (clip.cerrando) return;
    clip.cerrando = TRUE;
    if (!clip.tubo_cerrado && !cancelar)
        clip.objetivo = MAX(clip.objetivo, (ahora() - clip.inicio + PASO - 1) / PASO);
    g_source_remove(clip.reloj);
    clip.reloj = 0;
    if (clip.plazo) g_source_remove(clip.plazo);
    clip.plazo = g_timeout_add(8000, vencio, NULL);
    barra_video();
    enviar_cuadro();
}

// PipeWire puede pasar minutos sin notificar cambios. El reloj del clip
// sigue avanzando y compensa el retraso del bucle sin acumular superficies.
static gboolean pulso(void *datos) {
    (void)datos;
    struct stat st;
    if (clip.ruta && !stat(clip.ruta, &st) && st.st_size >= TOPE) {
        video_detener(FALSE);
        return G_SOURCE_REMOVE;
    }
    Cuadro c = ultimo_cuadro();
    if (c.imagen) {
        cairo_surface_destroy(clip.fuente);
        clip.fuente = c.imagen;
    }
    clip.objetivo = (ahora() - clip.inicio) / PASO + 1;
    enviar_cuadro();
    return G_SOURCE_CONTINUE;
}

static void codificadores(GObject *obj, GAsyncResult *r, void *datos) {
    (void)datos;
    g_autofree char *lista = NULL;
    if (!g_subprocess_communicate_utf8_finish(G_SUBPROCESS(obj), r, &lista, NULL, NULL) ||
        !lista || !g_subprocess_get_successful(G_SUBPROCESS(obj)) || clip.cancelar || (!strstr(lista, " libx264 ") && !strstr(lista, " libvpx "))) {
        limpiar("Screen recording requires FFmpeg with libx264 or libvpx.");
        return;
    }
    if (!clip.cerrando && clip.plazo) { g_source_remove(clip.plazo); clip.plazo = 0; }
    clip.webm = !strstr(lista, " libx264 ");
    int x = cairo_image_surface_get_width(clip.fuente), y = cairo_image_surface_get_height(clip.fuente);
    double escala = MIN(1., 1280. / MAX(x, y));
    int w = MAX(2, (int)(x * escala) & ~1), h = MAX(2, (int)(y * escala) & ~1);
    clip.salida = cairo_image_surface_create(CAIRO_FORMAT_RGB24, w, h);
    if (cairo_surface_status(clip.salida)) { limpiar("Could not allocate video frames."); return; }
    g_autofree char *tam = g_strdup_printf("%dx%d", w, h);
    clip.ruta = guardar(clip.webm ? "webm" : "mp4", NULL, 0);
    if (!clip.ruta) { limpiar(NULL); return; }
    const char *args[] = {
        "ffmpeg", "-nostdin", "-hide_banner", "-loglevel", "error", "-y",
        "-f", "rawvideo", "-pix_fmt", "bgr0", "-s", tam, "-r", "10", "-i", "pipe:0",
        "-an", "-pix_fmt", "yuv420p", "-threads", "3", "-fs", "46000000",
        "-c:v", clip.webm ? "libvpx" : "libx264",
        clip.webm ? "-deadline" : "-preset", clip.webm ? "realtime" : "veryfast",
        "-crf", clip.webm ? "30" : "26", "-maxrate", "850k", "-bufsize", "1700k",
        clip.webm ? "-b:v" : "-movflags", clip.webm ? "450k" : "+faststart", clip.ruta, NULL
    };
    g_clear_object(&clip.proceso);
    clip.proceso = g_subprocess_newv(args, G_SUBPROCESS_FLAGS_STDIN_PIPE, NULL);
    if (!clip.proceso) { limpiar("Could not start FFmpeg."); return; }
    enviar_cuadro();
}

void video_iniciar(void) {
    if (!voz.compartiendo || voz.fin || voz.pausa || voz.dictado || voz.reunion || video_pendiente()) return;
    Cuadro c = ultimo_cuadro();
    if (!c.imagen) return;
    // Sólo este auxiliar escribe al tubo. EPIPE debe llegar como error de GIO.
    signal(SIGPIPE, SIG_IGN);
    clip.fuente = c.imagen;
    clip.proceso = g_subprocess_new(G_SUBPROCESS_FLAGS_STDOUT_PIPE, NULL,
                                    "ffmpeg", "-hide_banner", "-encoders", NULL);
    if (!clip.proceso) { limpiar("Install FFmpeg to record your screen."); return; }
    clip.inicio = ahora();
    clip.objetivo = 1;
    clip.reloj = g_timeout_add(PASO, pulso, NULL);
    clip.plazo = g_timeout_add(4000, vencio, NULL);
    g_subprocess_communicate_utf8_async(clip.proceso, NULL, NULL, codificadores, NULL);
    barra_video();
}
