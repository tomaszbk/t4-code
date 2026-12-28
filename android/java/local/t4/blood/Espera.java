package local.t4.blood;

import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.PendingIntent;
import android.app.Service;
import android.content.Context;
import android.content.Intent;
import android.content.pm.ServiceInfo;
import android.os.Build;
import android.os.Handler;
import android.os.IBinder;
import android.os.Looper;
import local.t4.R;

/**
 * Android congela una app a los segundos de salir de ella o de bloquear la pantalla. Mientras un agente trabaja, esto
 * la mantiene despierta y conectada; a cambio, Android obliga a mostrarlo con un aviso fijo. Se va solo.
 */
public class Espera extends Service {
    private static final String CANAL = "trabajando";
    /** Un hilo puede seguir enseguida. Una conexión cortada tarda más en volver, pero no se la espera para siempre. */
    private static final long SIN_NADA_MS = 15_000, SIN_RED_MS = 120_000;

    private static Espera viva;
    /** Los que trabajan en computadoras conectadas, y en las que se cortaron. */
    private static int andan, cortados;

    private final Handler reloj = new Handler(Looper.getMainLooper());
    private final Runnable irse = this::terminar;
    private int dichos;

    static boolean anda() {
        return viva != null;
    }

    /** Lo cuenta Blood cada vez que cambia. */
    static void contar(int enLinea, int sinRed) {
        boolean habia = andan > 0, esperaba = cortados > 0;
        andan = enLinea;
        cortados = sinRed;
        if (viva != null && (habia != andan > 0 || esperaba != cortados > 0 || viva.dichos != andan)) viva.mirar();
    }

    static boolean hayPorQue() {
        return andan + cortados > 0;
    }

    /** Al salir de la app, que es hasta cuando Android lo permite. Falso si no hace falta o no lo dejó. */
    static boolean empezar(Context c) {
        if (viva != null) return true;
        if (!hayPorQue()) return false;
        try {
            c.startForegroundService(new Intent(c, Espera.class));
            return true;
        } catch (IllegalStateException e) {
            return false;
        }
    }

    /** Se volvió a la app. Si todavía no arrancó se cierra sola: Android castiga frenarla antes de que se muestre. */
    static void parar() {
        if (viva != null) viva.terminar();
    }

    @Override
    public IBinder onBind(Intent i) {
        return null;
    }

    @Override
    public int onStartCommand(Intent i, int marcas, int id) {
        viva = this;
        mostrar();
        if (Actividad.a_la_vista) terminar();
        else mirar();
        // Si Android la mata, volver a abrirla sola no serviría: el estado se perdió.
        return START_NOT_STICKY;
    }

    private void mirar() {
        reloj.removeCallbacks(irse);
        if (andan > 0) {
            if (dichos != andan) mostrar();
        } else {
            reloj.postDelayed(irse, cortados > 0 ? SIN_RED_MS : SIN_NADA_MS);
        }
    }

    private void terminar() {
        reloj.removeCallbacks(irse);
        if (viva != this) return;
        viva = null;
        stopForeground(STOP_FOREGROUND_REMOVE);
        stopSelf();
        Nativo.sinEspera();
    }

    /** Se sacó a T4 de la lista de apps abiertas. */
    @Override
    public void onTaskRemoved(Intent i) {
        terminar();
    }

    @Override
    public void onDestroy() {
        reloj.removeCallbacks(irse);
        if (viva == this) {
            viva = null;
            Nativo.sinEspera();
        }
        super.onDestroy();
    }

    private void mostrar() {
        if (andan > 0) dichos = andan;
        int van = Math.max(dichos, 1);
        NotificationChannel canal = new NotificationChannel(CANAL, "Work in progress", NotificationManager.IMPORTANCE_LOW);
        canal.setShowBadge(false);
        getSystemService(NotificationManager.class).createNotificationChannel(canal);
        Intent abrir = getPackageManager().getLaunchIntentForPackage(getPackageName());
        Notification aviso = new Notification.Builder(this, CANAL)
                .setSmallIcon(R.drawable.aviso)
                .setContentTitle(van == 1 ? "1 thread working" : van + " threads working")
                .setContentText("T4 stays connected until it finishes.")
                .setContentIntent(PendingIntent.getActivity(this, 0, abrir, PendingIntent.FLAG_IMMUTABLE))
                .setOngoing(true)
                .build();
        if (Build.VERSION.SDK_INT >= 34) startForeground(1, aviso, ServiceInfo.FOREGROUND_SERVICE_TYPE_SPECIAL_USE);
        else startForeground(1, aviso);
    }
}
