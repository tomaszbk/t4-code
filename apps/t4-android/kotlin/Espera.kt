package local.t4

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.Build
import android.os.Handler
import android.os.IBinder
import android.os.Looper

/**
 * Android congela una app a los segundos de salir de ella, y T4 no podría avisar que un hilo terminó.
 * Mientras alguno trabaja, esto la mantiene despierta; Android obliga a mostrarlo con un aviso fijo.
 */
class Espera : Service() {
    private val reloj = Handler(Looper.getMainLooper())
    private var dichos = 0
    private var sinNada = 0
    private var sinRed = 0

    private val mirar = object : Runnable {
        override fun run() {
            val van = Principal.mirar()
            sinNada = if (van == 0) sinNada + 1 else 0
            sinRed = if (van < 0) sinRed + 1 else 0
            // Un rato de más: un hilo puede seguir enseguida, y una conexión volver en dos minutos.
            if (sinNada > 2 || sinRed > 24) return stopSelf()
            if (van > 0 && van != dichos) mostrar(van)
            reloj.postDelayed(this, CADA)
        }
    }

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        Principal.empezarGuardia()
        // Si Android la mató, volver a abrirla sola no serviría: el estado se perdió.
        mostrar(Principal.trabajando().coerceAtLeast(1))
        reloj.removeCallbacks(mirar)
        reloj.postDelayed(mirar, CADA)
        return START_NOT_STICKY
    }

    override fun onDestroy() {
        reloj.removeCallbacks(mirar)
        if (!Principal.visible) Principal.descansar()
        super.onDestroy()
    }

    private fun mostrar(van: Int) {
        dichos = van
        val canal = NotificationChannel(CANAL, "Work in progress", NotificationManager.IMPORTANCE_LOW)
        canal.setShowBadge(false)
        getSystemService(NotificationManager::class.java).createNotificationChannel(canal)
        val abrir = PendingIntent.getActivity(
            this, 0, packageManager.getLaunchIntentForPackage(packageName), PendingIntent.FLAG_IMMUTABLE,
        )
        val aviso = Notification.Builder(this, CANAL)
            .setSmallIcon(R.drawable.aviso)
            .setContentTitle(if (van == 1) "1 thread working" else "$van threads working")
            .setContentText("T4 will tell you when it needs you.")
            .setContentIntent(abrir)
            .setOngoing(true)
            // Suelto: si Android lo junta con los demás, tocarlos no abre el hilo.
            .setGroup(CANAL)
            .build()
        if (Build.VERSION.SDK_INT >= 34) {
            startForeground(1, aviso, ServiceInfo.FOREGROUND_SERVICE_TYPE_SPECIAL_USE)
        } else {
            startForeground(1, aviso)
        }
    }

    companion object {
        private const val CANAL = "trabajando"
        private const val CADA = 5_000L

        fun empezar(c: Context) {
            // Android puede negarlo si la app ya quedó atrás; entonces no hay aviso y nada más.
            runCatching { c.startForegroundService(Intent(c, Espera::class.java)) }
        }
    }
}
