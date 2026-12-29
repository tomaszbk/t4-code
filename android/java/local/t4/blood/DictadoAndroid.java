package local.t4.blood;

import android.Manifest;
import android.content.Intent;
import android.content.pm.PackageManager;
import android.os.Bundle;
import android.os.Handler;
import android.os.Looper;
import android.os.SystemClock;
import android.speech.RecognitionListener;
import android.speech.RecognizerIntent;
import android.speech.SpeechRecognizer;
import java.nio.charset.StandardCharsets;
import java.util.List;

/** Desde API 31 se puede pedir exclusivamente el reconocedor local. Todo corre en el hilo de Android. */
final class DictadoAndroid extends Dictado {
    private final Actividad actividad;
    private final Handler reloj = new Handler(Looper.getMainLooper());
    private SpeechRecognizer motor;
    private String sesion;
    private long limite;
    private static final long ESPERA_MS = 15_000, MAXIMO_MS = 5 * 60_000, PAUSA_MS = 4_000;

    DictadoAndroid(Actividad actividad) {
        this.actividad = actividad;
    }

    @Override boolean disponible() {
        return Actividad.a_la_vista && !actividad.isFinishing() && !actividad.isDestroyed()
                && SpeechRecognizer.isOnDeviceRecognitionAvailable(actividad);
    }

    @Override boolean autorizado() {
        return actividad.checkSelfPermission(Manifest.permission.RECORD_AUDIO) == PackageManager.PERMISSION_GRANTED;
    }

    @Override void pedirPermiso() {
        actividad.requestPermissions(new String[] {Manifest.permission.RECORD_AUDIO}, PERMISO);
    }

    @Override void avisar(String id, String tipo, String texto) {
        actividad.avisar(EVENTO, (id + "\n" + tipo + "\n" + texto).getBytes(StandardCharsets.UTF_8));
    }

    // Si el servicio desaparece, que no quede el botón esperando para siempre.
    private void esperar(String id) {
        reloj.removeCallbacksAndMessages(null);
        reloj.postDelayed(() -> fallo(id, "On-device speech recognition timed out. Try again."), ESPERA_MS);
    }

    @Override void escuchar(String id) {
        // EXTRA_PREFER_OFFLINE por sí solo no garantiza reconocimiento local.
        motor = SpeechRecognizer.createOnDeviceSpeechRecognizer(actividad);
        if (!id.equals(sesion)) {
            sesion = id;
            limite = SystemClock.elapsedRealtime() + MAXIMO_MS;
        }
        // Las frases comparten id. Ignorar callbacks del motor de la frase anterior.
        SpeechRecognizer propio = motor;
        motor.setRecognitionListener(new RecognitionListener() {
            @Override public void onReadyForSpeech(Bundle datos) {
                if (motor != propio || !listo(id)) return;
                reloj.removeCallbacksAndMessages(null);
                reloj.postDelayed(() -> pedido("detener\n" + id), Math.max(0, limite - SystemClock.elapsedRealtime()));
            }

            @Override public void onEndOfSpeech() {
                if (motor != propio || !vigente(id)) return;
                silencio(id);
                esperar(id);
            }

            private String mejor(Bundle datos) {
                List<String> opciones = datos == null ? null : datos.getStringArrayList(SpeechRecognizer.RESULTS_RECOGNITION);
                return opciones == null || opciones.isEmpty() ? null : opciones.get(0);
            }

            @Override public void onResults(Bundle datos) {
                if (motor == propio) resultado(id, mejor(datos));
            }

            @Override public void onError(int codigo) {
                if (motor != propio) return;
                if (codigo == SpeechRecognizer.ERROR_NO_MATCH || codigo == SpeechRecognizer.ERROR_SPEECH_TIMEOUT) {
                    fallo(id, SIN_TEXTO);
                    return;
                }
                fallo(id, switch (codigo) {
                    case SpeechRecognizer.ERROR_INSUFFICIENT_PERMISSIONS -> SIN_PERMISO;
                    case SpeechRecognizer.ERROR_LANGUAGE_NOT_SUPPORTED, SpeechRecognizer.ERROR_LANGUAGE_UNAVAILABLE ->
                            "On-device dictation needs an offline speech pack for this language. Check Android speech settings.";
                    case SpeechRecognizer.ERROR_RECOGNIZER_BUSY -> "On-device speech recognition is busy. Try again.";
                    case SpeechRecognizer.ERROR_AUDIO -> "Could not use the microphone. Check microphone access and try again.";
                    case SpeechRecognizer.ERROR_NETWORK, SpeechRecognizer.ERROR_NETWORK_TIMEOUT ->
                            "On-device dictation failed. Check that your offline speech pack is installed.";
                    default -> SIN_SERVICIO;
                });
            }

            @Override public void onBeginningOfSpeech() {}
            @Override public void onRmsChanged(float volumen) { if (motor == propio) nivel(id, volumen); }
            @Override public void onBufferReceived(byte[] datos) {}
            @Override public void onPartialResults(Bundle datos) { if (motor == propio) parcial(id, mejor(datos)); }
            @Override public void onEvent(int tipo, Bundle datos) {}
        });
        Intent intento = new Intent(RecognizerIntent.ACTION_RECOGNIZE_SPEECH)
                .putExtra(RecognizerIntent.EXTRA_LANGUAGE_MODEL, RecognizerIntent.LANGUAGE_MODEL_FREE_FORM)
                .putExtra(RecognizerIntent.EXTRA_PREFER_OFFLINE, true)
                .putExtra(RecognizerIntent.EXTRA_PARTIAL_RESULTS, true)
                .putExtra(RecognizerIntent.EXTRA_MAX_RESULTS, 1)
                // Que una pausa para pensar no corte el dictado. Cada reconocedor decide si lo respeta.
                .putExtra(RecognizerIntent.EXTRA_SPEECH_INPUT_COMPLETE_SILENCE_LENGTH_MILLIS, PAUSA_MS)
                .putExtra(RecognizerIntent.EXTRA_SPEECH_INPUT_POSSIBLY_COMPLETE_SILENCE_LENGTH_MILLIS, PAUSA_MS);
        esperar(id);
        motor.startListening(intento);
    }

    @Override void detener(String id) {
        // stopListening no garantiza que llegue onEndOfSpeech.
        esperar(id);
        motor.stopListening();
    }

    @Override void soltar(boolean cancelar) {
        reloj.removeCallbacksAndMessages(null);
        SpeechRecognizer anterior = motor;
        motor = null;
        if (anterior == null) return;
        if (cancelar) {
            try { anterior.cancel(); } catch (RuntimeException ignorada) {}
        }
        try { anterior.destroy(); } catch (RuntimeException ignorada) {}
    }
}
