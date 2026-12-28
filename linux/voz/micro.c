// GStreamer entrega el mismo PCM16 que AVFoundation al cortador de T4.
#include "voz.h"
#include "../../src/voz_pcm.h"

static T4FrasePCM audio;
static gboolean listo;
static GstElement *tubo;
static GstAppSink *salida;
static guint reloj;
static int64_t ultima_muestra;

static void entregar(void *ctx, const int16_t *pcm, size_t n, int64_t desde) {
    (void)ctx;
    char *ruta = guardar("pcm", pcm, n * sizeof(int16_t));
    if (ruta) {
        json_object *j = evento("audio");
        json_object_object_add(j, "desde", json_object_new_int64(desde));
        json_object_object_add(j, "ruta", json_object_new_string(ruta));
        emitir(j);
        g_free(ruta);
    }
}

static void muestras(const int16_t *pcm, size_t n, int64_t ms) {
    if (!n) return;
    ultima_muestra = ahora();
    if (!listo) {
        listo = TRUE;
        micro_estado("Listening");
        emitir(evento("listoMicro"));
    }
    t4_pcm_recibir(&audio, pcm, n, MAX(0, ms) * T4_VOZ_MS, NULL, entregar);
    nivel(audio.nivel);
}

static void vaciar(void) {
    // El appsink es la única cola entre el servidor de audio y este hilo.
    for (int i = 0; i < 100; i++) {
        GstSample *s = gst_app_sink_try_pull_sample(salida, 0);
        if (!s) return;
        GstBuffer *b = gst_sample_get_buffer(s);
        GstMapInfo m;
        if (gst_buffer_map(b, &m, GST_MAP_READ)) {
            int64_t ms = ahora() - (int64_t)m.size / 32;
            if (GST_BUFFER_PTS_IS_VALID(b)) {
                GstClock *clock = gst_element_get_clock(tubo);
                if (clock) {
                    GstClockTime t = gst_clock_get_time(clock);
                    GstClockTime marca = gst_element_get_base_time(tubo) + GST_BUFFER_PTS(b);
                    if (marca <= t) ms = ahora() - (int64_t)((t - marca) / GST_MSECOND);
                    gst_object_unref(clock);
                }
            }
            muestras((const int16_t *)m.data, m.size / 2, ms);
            gst_buffer_unmap(b, &m);
        }
        gst_sample_unref(s);
    }
}

void micro_cerrar(gboolean enviar) {
    if (reloj) g_source_remove(reloj);
    reloj = 0;
    if (tubo) {
        gst_element_set_state(tubo, GST_STATE_PAUSED);
        if (salida && enviar) vaciar();
        gst_element_set_state(tubo, GST_STATE_NULL);
        gst_clear_object(&salida);
        gst_clear_object(&tubo);
    }
    if (enviar) t4_pcm_vaciar(&audio, NULL, entregar);
    listo = FALSE;
    memset(&audio, 0, sizeof audio);
    nivel(0);
}

static void sin_audio(void) {
    micro_cerrar(TRUE);
    micro_estado("Mic unavailable");
    error("Cannot read the microphone. Check your input, then pause and resume to retry. You can still type.");
}

static gboolean leer_micro(void *datos) {
    (void)datos;
    vaciar();
    GstBus *bus = gst_element_get_bus(tubo);
    GstMessage *m = gst_bus_pop_filtered(bus, GST_MESSAGE_ERROR | GST_MESSAGE_EOS);
    gst_object_unref(bus);
    if (!m && ahora() - ultima_muestra < 8000) return G_SOURCE_CONTINUE;
    if (m) gst_message_unref(m);
    reloj = 0;
    sin_audio();
    return G_SOURCE_REMOVE;
}

void micro_abrir(void) {
    micro_estado("Starting mic…");
    ultima_muestra = ahora();
    GError *err = NULL;
    tubo = gst_parse_launch(
        "pulsesrc client-name=T4 blocksize=640 buffer-time=100000 latency-time=20000 ! "
        "audioconvert ! audioresample ! audio/x-raw,format=S16LE,channels=1,rate=16000 ! "
        "appsink name=pcm sync=false max-buffers=100 drop=true wait-on-eos=false", &err);
    if (err || !tubo) {
        g_clear_error(&err);
        gst_clear_object(&tubo);
        sin_audio();
        return;
    }
    salida = GST_APP_SINK(gst_bin_get_by_name(GST_BIN(tubo), "pcm"));
    if (gst_element_set_state(tubo, GST_STATE_PLAYING) == GST_STATE_CHANGE_FAILURE) sin_audio();
    else reloj = g_timeout_add(20, leer_micro, NULL);
}
