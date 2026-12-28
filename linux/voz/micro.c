// GStreamer entrega el mismo PCM16 que AVFoundation al cortador de T4.
#include "voz.h"
#include "../../src/voz_pcm.h"

static T4FrasePCM audio, remoto;
static GstElement *monitor;
static GstAppSink *sistema;
static gboolean hay_sistema;
static gboolean listo;
static GstElement *tubo;
static GstAppSink *salida;
static guint reloj;
static int64_t ultima_muestra;

static void entregar(void *ctx, const int16_t *pcm, size_t n, int64_t desde) {

    char *ruta = guardar("pcm", pcm, n * sizeof(int16_t));
    if (ruta) {
        json_object *j = evento("audio");
        if (ctx) json_object_object_add(j, "canal", json_object_new_string("sistema"));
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

static void vaciar(GstAppSink *canal, GstElement *fuente) {
    // El appsink es la única cola entre el servidor de audio y este hilo.
    for (int i = 0; i < 100; i++) {
        GstSample *s = gst_app_sink_try_pull_sample(canal, 0);
        if (!s) return;
        GstBuffer *b = gst_sample_get_buffer(s);
        GstMapInfo m;
        if (gst_buffer_map(b, &m, GST_MAP_READ)) {
            int64_t ms = ahora() - (int64_t)m.size / 32;
            if (GST_BUFFER_PTS_IS_VALID(b)) {
                GstClock *clock = gst_element_get_clock(fuente);
                if (clock) {
                    GstClockTime t = gst_clock_get_time(clock);
                    GstClockTime marca = gst_element_get_base_time(fuente) + GST_BUFFER_PTS(b);
                    if (marca <= t) ms = ahora() - (int64_t)((t - marca) / GST_MSECOND);
                    gst_object_unref(clock);
                }
            }
            if (canal == sistema) {
                if (!hay_sistema) { emitir(evento("listoSistema")); hay_sistema = TRUE; }
                t4_pcm_recibir(&remoto, (const int16_t *)m.data, m.size / 2, MAX(0,ms)*T4_VOZ_MS, &remoto, entregar);
            } else muestras((const int16_t *)m.data, m.size / 2, ms);
            gst_buffer_unmap(b, &m);
        }
        gst_sample_unref(s);
    }
}

void micro_cerrar(gboolean enviar) {
    if (monitor) {
        gst_element_set_state(monitor, GST_STATE_PAUSED);
        if (sistema && enviar) vaciar(sistema, monitor);
        gst_element_set_state(monitor, GST_STATE_NULL);
        gst_clear_object(&sistema);
        gst_clear_object(&monitor);
        if (enviar) t4_pcm_vaciar(&remoto, &remoto, entregar);
        memset(&remoto, 0, sizeof remoto);
        hay_sistema = FALSE;
    }
    if (reloj) g_source_remove(reloj);
    reloj = 0;
    if (tubo) {
        gst_element_set_state(tubo, GST_STATE_PAUSED);
        if (salida && enviar) vaciar(salida, tubo);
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
    vaciar(salida, tubo);
    if (sistema) {
        vaciar(sistema, monitor);
        GstBus *b = gst_element_get_bus(monitor);
        GstMessage *m = gst_bus_pop_filtered(b, GST_MESSAGE_ERROR | GST_MESSAGE_EOS);
        gst_object_unref(b);
        if (m) {
            gst_message_unref(m);
            error("System audio stopped. Check PulseAudio or PipeWire.");
            gst_element_set_state(monitor, GST_STATE_NULL);
            gst_clear_object(&sistema);
        }
    }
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
    if (voz.reunion) {
        monitor = gst_parse_launch(
            "pulsesrc device=@DEFAULT_MONITOR@ client-name=T4 blocksize=640 ! "
            "audioconvert ! audioresample ! audio/x-raw,format=S16LE,channels=1,rate=16000 ! "
            "appsink name=out sync=false max-buffers=100 drop=true wait-on-eos=false", &err);
        if (!err && monitor) sistema = GST_APP_SINK(gst_bin_get_by_name(GST_BIN(monitor), "out"));
        if (!sistema || gst_element_set_state(monitor, GST_STATE_PLAYING) == GST_STATE_CHANGE_FAILURE) {
            if (monitor) gst_element_set_state(monitor, GST_STATE_NULL);
            gst_clear_object(&sistema);
            gst_clear_object(&monitor);
            g_clear_error(&err);
            error("System audio monitor is unavailable.");
        }
    }
    if (gst_element_set_state(tubo, GST_STATE_PLAYING) == GST_STATE_CHANGE_FAILURE) sin_audio();
    else reloj = g_timeout_add(20, leer_micro, NULL);
}
