// El micrófono de ambos escritorios entrega PCM16 mono de 16 kHz. El corte se
// hace en el callback nativo, antes de guardar sonido o cruzar la frontera FFI.
// Se conserva sólo una frase en memoria y no se escriben archivos de silencio.
#ifndef T4_VOZ_PCM_H
#define T4_VOZ_PCM_H

#include <math.h>
#include <stdbool.h>
#include <stdint.h>
#include <string.h>

enum {
    T4_VOZ_MS = 16, T4_VOZ_PASO = 20 * T4_VOZ_MS, T4_VOZ_TOPE = 10000 * T4_VOZ_MS,
    T4_VOZ_ANTES = 180 * T4_VOZ_MS, T4_VOZ_COLA = 160 * T4_VOZ_MS,
    T4_VOZ_PAUSA = 600 * T4_VOZ_MS
};

typedef void (*T4EntregaPCM)(void *, const int16_t *, size_t, int64_t);

typedef struct {
    int16_t pcm[T4_VOZ_TOPE], bloque[T4_VOZ_PASO];
    size_t usadas, parcial, silencio;
    int64_t siguiente;
    double nivel;
    bool habla;
} T4FrasePCM;

static inline void t4_pcm_entregar(T4FrasePCM *a, void *ctx, T4EntregaPCM entregar) {
    if (a->habla) {
        int64_t inicio = a->siguiente - (int64_t)a->usadas;
        size_t n = a->usadas;
        if (a->silencio > T4_VOZ_COLA) n -= a->silencio - T4_VOZ_COLA;
        entregar(ctx, a->pcm, n, inicio < 0 ? 0 : inicio / T4_VOZ_MS);
    }
    a->habla = false;
    a->usadas = a->silencio = 0;
}

static inline void t4_pcm_bloque(T4FrasePCM *a, void *ctx, T4EntregaPCM entregar) {
    if (!a->parcial) return;
    double energia = 0;
    for (size_t i = 0; i < a->parcial; ++i) energia += (double)a->bloque[i] * a->bloque[i];
    double rms = sqrt(energia / a->parcial);
    a->nivel = fmax(a->nivel * 0.86, fmin(1, rms / 3400));
    memcpy(a->pcm + a->usadas, a->bloque, a->parcial * sizeof(int16_t));
    a->usadas += a->parcial;
    if (rms > 196) {
        a->habla = true;
        a->silencio = 0;
    } else if (a->habla) {
        a->silencio += a->parcial;
    } else if (a->usadas > T4_VOZ_ANTES) {
        memmove(a->pcm, a->pcm + a->usadas - T4_VOZ_ANTES, sizeof(int16_t) * T4_VOZ_ANTES);
        a->usadas = T4_VOZ_ANTES;
    }
    a->parcial = 0;
    if (a->silencio >= T4_VOZ_PAUSA || a->usadas == T4_VOZ_TOPE) t4_pcm_entregar(a, ctx, entregar);
}

static inline void t4_pcm_vaciar(T4FrasePCM *a, void *ctx, T4EntregaPCM entregar) {
    t4_pcm_bloque(a, ctx, entregar);
    t4_pcm_entregar(a, ctx, entregar);
}

// Los paquetes a veces llegan juntos. Sólo un salto hacia adelante representa
// audio perdido. No retroceder el reloj si el servidor de audio manda una ráfaga.
static inline void t4_pcm_recibir(T4FrasePCM *a, const int16_t *p, size_t n, int64_t muestra,
                                  void *ctx, T4EntregaPCM entregar) {
    if (muestra > a->siguiente + 100 * T4_VOZ_MS) t4_pcm_vaciar(a, ctx, entregar);
    if (!a->parcial && !a->usadas && muestra > a->siguiente) a->siguiente = muestra;
    while (n) {
        size_t k = T4_VOZ_PASO - a->parcial;
        if (k > n) k = n;
        memcpy(a->bloque + a->parcial, p, sizeof(int16_t) * k);
        a->parcial += k;
        a->siguiente += (int64_t)k;
        p += k;
        n -= k;
        if (a->parcial == T4_VOZ_PASO) t4_pcm_bloque(a, ctx, entregar);
    }
}
#endif
