package local.t4.blood;

import android.app.Activity;
import android.content.ActivityNotFoundException;
import android.content.ClipData;
import android.content.ClipboardManager;
import android.content.Intent;
import android.content.pm.PackageManager;
import android.content.res.Configuration;
import android.net.Uri;
import android.os.Bundle;
import android.os.Handler;
import android.os.Looper;
import android.view.HapticFeedbackConstants;
import android.view.WindowInsetsController;
import android.widget.Toast;
import java.nio.charset.StandardCharsets;
import org.bloodlang.ui.BloodView;

/** Una ventana con la vista de Blood. Acá está solo lo que hay que pedirle a Android. */
public class Actividad extends Activity {
    static final int NOVEDADES = 1, ELEGIDOS = 2, TEMA = 3, DORMIR = 4, DESPERTAR = 5, LATIDO = 6, PEGADO = 7,
            ESCANEADO = 8, REINTENTO = 9, COPIANDO = 10, SECRETO_ADJUNTO = 11;
    private static final int PEDIDO_QR = 2;
    static final int PEDIDO_INSTALAR = 4;
    /**
     * Cuánto se espera para cortar las conexiones. Android le saca la red a una app a los pocos segundos de
     * dejarla: seguir conectado haría que la red reintente en vano y que al volver haya que esperarla.
     */
    private static final long SIESTA_MS = 4_000, LATIDO_MS = 15_000, PASO_MS = 100;

    /** Lo mira {@link Espera}: con la app a la vista no hace falta. */
    static boolean a_la_vista;

    private final Handler reloj = new Handler(Looper.getMainLooper());
    private final Runnable numerar = () -> avisar(TecladoFisico.EVENTO, new byte[] {TecladoFisico.MOSTRAR});
    private final TecladoFisico fisico = new TecladoFisico(tecla -> {
        if (tecla == TecladoFisico.ENTER && !(getCurrentFocus() instanceof android.widget.EditText)) return;
        avisar(TecladoFisico.EVENTO, new byte[] {(byte) tecla});
        // Capturar ahora, pero sin destellar al copiar o pegar.
        if (tecla == TecladoFisico.PULSAR) reloj.postDelayed(numerar, 200);
        if (tecla == TecladoFisico.SOLTAR) reloj.removeCallbacks(numerar);
    });
    final Adjuntos adjuntos = new Adjuntos(this);
    final Dictado dictado = new DictadoAndroid(this);
    private BloodView vista;
    Avisos avisos;
    TecladoTerminal terminal;
    HtmlVivo html;
    private boolean dormida;
    private final Runnable paso = () -> {
        if (a_la_vista && !isDestroyed()) avisar(REINTENTO, null);
    };

    // Nativo usa este mismo pedido para reintentar la base, animar y sondear proveedores.
    // Es un solo paso. Blood pide el próximo si sigue haciendo falta y onStop lo cancela.
    void reintentarBase() {
        if (!a_la_vista || isDestroyed() || reloj.hasCallbacks(paso)) return;
        reloj.postDelayed(paso, PASO_MS);
    }

    @Override
    protected void onCreate(Bundle estado) {
        super.onCreate(estado);
        Nativo.cargar(this);
        getWindow().setDecorFitsSystemWindows(false);
        getWindow().setNavigationBarContrastEnforced(false);
        avisos = new Avisos(this);
        vista = new BloodView(this);
        vista.setId(android.R.id.content + 1);
        // El mismo editor se usa para el chat y para campos tapados.
        vista.setImportantForAutofill(android.view.View.IMPORTANT_FOR_AUTOFILL_NO_EXCLUDE_DESCENDANTS);
        terminal = new TecladoTerminal(this, vista);
        html = new HtmlVivo(this, vista);
        setContentView(vista);
    }

    @Override
    protected void onNewIntent(Intent intento) {
        super.onNewIntent(intento);
        setIntent(intento);
        if (a_la_vista) avisos.entregar(vista, intento);
    }

    @Override
    public boolean dispatchKeyEvent(android.view.KeyEvent evento) {
        if (terminal != null && terminal.tecla(evento)) return true;
        if (fisico.tecla(evento)) return true;
        return super.dispatchKeyEvent(evento);
    }

    @Override
    public void onWindowFocusChanged(boolean foco) {
        super.onWindowFocusChanged(foco);
        if (!foco) fisico.perderFoco();
    }

    void avisar(int que, byte[] datos) {
        BloodView v = vista;
        if (v != null) v.postEvent(que, datos);
    }

    // Blood superpone un solo EditText al campo con foco. Las imágenes se ofrecen
    // únicamente al escribir en un mensaje o en una respuesta con adjuntos.
    void destinoEditor(String opciones) {
        for (int i = 0; i < vista.getChildCount(); i++) {
            if (vista.getChildAt(i) instanceof android.widget.EditText editor) {
                adjuntos.editor(editor, opciones);
                return;
            }
        }
    }

    @Override
    protected void onStart() {
        super.onStart();
        reloj.removeCallbacksAndMessages(null);
        a_la_vista = true;
        Espera.parar();
        if (dormida) avisar(DESPERTAR, null);
        else avisar(REINTENTO, null);
        dormida = false;
        // El primer onStart llega antes de que BloodView tenga su hilo. post espera al attach.
        vista.post(() -> {
            if (!a_la_vista || isDestroyed()) return;
            avisos.entregar(vista, getIntent());
            avisar(Avisos.ATRAS, new byte[] {0});
        });
        adjuntos.entregar();
        reloj.postDelayed(this::latir, LATIDO_MS);
    }

    private void latir() {
        avisar(LATIDO, null);
        reloj.postDelayed(this::latir, LATIDO_MS);
    }

    @Override
    protected void onStop() {
        fisico.perderFoco();
        dictado.interrumpir();
        super.onStop();
        reloj.removeCallbacksAndMessages(null);
        a_la_vista = false;
        // El paso a segundo plano guarda el borrador aun si la conexión sigue viva.
        avisar(Avisos.ATRAS, new byte[] {1});
        // Con agentes trabajando y avisos activos se sigue conectado; sin avisos no hace falta despertar la radio.
        if (isFinishing() || !avisos.canalActivo() || !Espera.empezar(this)) descansar();
    }

    /** Corta las conexiones si dentro de un rato todavía no se volvió. */
    void descansar() {
        if (a_la_vista || dormida) return;
        reloj.removeCallbacksAndMessages(null);
        reloj.postDelayed(() -> {
            dormida = true;
            avisar(DORMIR, null);
        }, SIESTA_MS);
    }

    void escanear() {
        startActivityForResult(new Intent(this, Escaner.class), PEDIDO_QR);
    }

    @Override
    protected void onDestroy() {
        dictado.interrumpir();
        terminal.cerrar();
        terminal = null;
        reloj.removeCallbacksAndMessages(null);
        // Sin la ventana no queda nadie que lea lo que llega.
        Espera.contar(0, 0);
        Espera.parar();
        reloj.removeCallbacksAndMessages(null);
        html.cerrar();
        html = null;
        adjuntos.cerrar();
        super.onDestroy();
    }

    @Override
    public void onConfigurationChanged(Configuration c) {
        super.onConfigurationChanged(c);
        avisar(TEMA, new byte[] {(byte) (Nativo.oscuro(this) ? 1 : 0)});
    }

    void barras(boolean oscuro) {
        int m = WindowInsetsController.APPEARANCE_LIGHT_STATUS_BARS
                | WindowInsetsController.APPEARANCE_LIGHT_NAVIGATION_BARS;
        WindowInsetsController barras = getWindow().getInsetsController();
        if (barras != null) barras.setSystemBarsAppearance(oscuro ? 0 : m, m);
    }

    void abrir(String url) {
        try {
            startActivity(new Intent(Intent.ACTION_VIEW, Uri.parse(url)));
        } catch (ActivityNotFoundException e) {
            Toast.makeText(this, "No app can open this link", Toast.LENGTH_SHORT).show();
        }
    }

    /** El texto del portapapeles; vacío si no hay. */
    void pegar() {
        ClipData c = getSystemService(ClipboardManager.class).getPrimaryClip();
        CharSequence t = c == null || c.getItemCount() == 0 ? null : c.getItemAt(0).coerceToText(this);
        avisar(PEGADO, (t == null ? "" : t.toString()).getBytes(StandardCharsets.UTF_8));
    }

    /** Respuesta háptica breve al mantener apretado, como las selecciones y menús nativos. */
    void vibrar() {
        BloodView v = vista;
        if (v != null) v.performHapticFeedback(HapticFeedbackConstants.LONG_PRESS);
    }

    /** Lo pone en el portapapeles, y avisa cuando ya se vio el tilde para que Blood lo saque. */
    void copiarTexto(String t) {
        getSystemService(ClipboardManager.class).setPrimaryClip(ClipData.newPlainText("T4", t));
        reloj.postDelayed(() -> avisar(LATIDO, null), 1_600);
    }

    @Override
    public boolean dispatchTouchEvent(android.view.MotionEvent evento) {
        if (evento.getActionMasked() == android.view.MotionEvent.ACTION_UP) adjuntos.anclar(evento);
        return super.dispatchTouchEvent(evento);
    }

    @Override
    public void onRequestPermissionsResult(int pedido, String[] permisos, int[] resultados) {
        super.onRequestPermissionsResult(pedido, permisos, resultados);
        if (pedido == Dictado.PERMISO) dictado.permiso(resultados.length > 0 && resultados[0] == PackageManager.PERMISSION_GRANTED);
        if (pedido == Adjuntos.PERMISO) adjuntos.permiso(resultados.length > 0 && resultados[0] == PackageManager.PERMISSION_GRANTED);
    }

    @Override
    protected void onActivityResult(int pedido, int resultado, Intent datos) {
        super.onActivityResult(pedido, resultado, datos);
        if (pedido == PEDIDO_INSTALAR) {
            Instalador.seguir(this);
            return;
        }
        if (pedido == PEDIDO_QR && resultado == RESULT_OK && datos != null) {
            String enlace = datos.getStringExtra(Escaner.ENLACE);
            if (enlace != null) avisar(ESCANEADO, enlace.getBytes(StandardCharsets.UTF_8));
            return;
        }
        if (pedido == Adjuntos.PEDIDO) adjuntos.resultado(resultado, datos);
    }
}
