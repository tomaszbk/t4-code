package local.t4.blood;

import android.content.Context;
import android.content.res.Configuration;
import android.os.Build;
import android.os.Handler;
import android.os.Looper;
import android.system.ErrnoException;
import android.system.Os;
import java.io.File;
import java.lang.ref.WeakReference;
import java.nio.charset.StandardCharsets;
import java.util.TimeZone;

/** La biblioteca de Blood: se carga una vez por proceso, con un solo hilo de red. */
final class Nativo {
    private static final int AVISAR = 0, ABRIR = 1, ARCHIVOS = 2, BARRAS = 3, INSTALAR = 4, PEGAR = 5, COPIAR = 6,
            ESCANEAR = 7, ANDANDO = 8, REINTENTO = 9, DESTINO_EDITOR = 10, VIBRAR = 11, HTML_DOCUMENTO = 20, HTML_PLANO = 21;
    private static final Handler PANTALLA = new Handler(Looper.getMainLooper());
    private static WeakReference<Actividad> actividad = new WeakReference<>(null);
    private static boolean cargado;

    private static native void preparar();

    private static native void correr();

    static void cargar(Actividad a) {
        actividad = new WeakReference<>(a);
        if (cargado) return;
        cargado = true;
        try {
            Os.setenv("T4_DATA", a.getFilesDir().getPath(), true);
            Os.setenv("HOME", a.getFilesDir().getPath(), true);
            Os.setenv("TMPDIR", a.getCacheDir().getPath(), true);
            Os.setenv("T4_ZONA", TimeZone.getDefault().getID(), true);
            Os.setenv("T4_HUSO", String.valueOf(TimeZone.getDefault().getOffset(System.currentTimeMillis()) / 1000), true);
            Os.setenv("T4_MODELO", Build.MODEL == null ? "" : Build.MODEL, true);
            Os.setenv("T4_OSCURO", oscuro(a) ? "1" : "0", true);
        } catch (ErrnoException e) {
            throw new IllegalStateException(e);
        }
        System.loadLibrary("app");
        preparar();
        // La red usa pilas hondas al leer JSON.
        new Thread(null, Nativo::correr, "red", 4 << 20).start();
    }

    static boolean oscuro(Context c) {
        return (c.getResources().getConfiguration().uiMode & Configuration.UI_MODE_NIGHT_MASK)
                == Configuration.UI_MODE_NIGHT_YES;
    }

    /** Ya no hay por qué seguir despierto. */
    static void sinEspera() {
        Actividad a = actividad.get();
        if (a != null) a.descansar();
    }

    /** Lo llama Blood, desde el hilo de la pantalla de Blood o el de la red. */
    @SuppressWarnings("unused")
    private static void pedir(int que, byte[] datos) {
        Actividad a = actividad.get();
        if (a == null) return;
        if (que == AVISAR) {
            a.avisar(Actividad.NOVEDADES, null);
            return;
        }
        PANTALLA.post(() -> {
            if (que == ABRIR) a.abrir(new String(datos, StandardCharsets.UTF_8));
            if (que == ARCHIVOS && Actividad.a_la_vista) a.adjuntos.abrir(new String(datos, StandardCharsets.UTF_8));
            if (que == HTML_DOCUMENTO && a.html != null) a.html.documento(datos);
            if (que == HTML_PLANO && a.html != null) a.html.plano(datos);
            if (que == DESTINO_EDITOR) a.destinoEditor(new String(datos, StandardCharsets.UTF_8));
            if (que == Dictado.EVENTO && !a.isDestroyed()) a.dictado.pedido(new String(datos, StandardCharsets.UTF_8));
            if (que == TecladoTerminal.TERMINAL && a.terminal != null) a.terminal.sincronizar(datos);
            if (que == TecladoTerminal.LATIDO && a.terminal != null) a.terminal.latir(datos);
            if (que == BARRAS) a.barras(datos[0] == 1);
            if (que == PEGAR) a.pegar();
            if (que == COPIAR) a.copiarTexto(new String(datos, StandardCharsets.UTF_8));
            if (que == VIBRAR) a.vibrar();
            if (que == ESCANEAR) a.escanear();
            if (que == REINTENTO) a.reintentarBase();
            if (que == ANDANDO) Espera.contar(datos[0] & 0xff, datos[1] & 0xff);
            if (que == Avisos.AVISO && !a.isDestroyed()) a.avisos.recibir(datos);
            if (que == Avisos.AJUSTES && Actividad.a_la_vista && !a.isDestroyed()) a.avisos.ajustar();
            // Android no deja abrir nada desde atrás; al volver, el botón de instalar sigue ahí.
            if (que == INSTALAR && Actividad.a_la_vista) Instalador.abrir(a, new File(new String(datos, StandardCharsets.UTF_8)));
        });
    }

    private Nativo() {}
}
