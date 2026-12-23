package local.t4

import android.app.Activity
import android.content.Intent
import android.net.ConnectivityManager
import android.net.Network
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import dev.rune.RuneActivity
import java.io.File

/** La ventana de Rune, más lo que le hace falta a los avisos. */
class Principal : RuneActivity() {
    private val reloj = Handler(Looper.getMainLooper())
    private val descanso = Runnable { descansar() }

    /** Contesta apenas se anota, así que también sirve para saber que se volvió a la app. */
    private val red = object : ConnectivityManager.NetworkCallback() {
        override fun onAvailable(network: Network) = hayRed()
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        try {
            android.webkit.WebView.enableSlowWholeDocumentDraw()
        } catch (_: Throwable) {
        }
        Cierre.anotar(applicationContext)
        Cierre.cuidar(this)
        super.onCreate(savedInstanceState)
        if (savedInstanceState == null) Cierre.preguntar(this)
        conectar(this, R.drawable.aviso)
        toque(intent, savedInstanceState != null)
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        // Rune numera los avisos desde 1 en cada arranque y saltea el toque de un número que ya vio.
        if (intent.hasExtra(NUMERO)) intent.putExtra(NUMERO, "${System.nanoTime()}")
        toque(intent, false)
    }

    override fun onStart() {
        super.onStart()
        visible = true
        reloj.removeCallbacks(descanso)
        stopService(Intent(this, Espera::class.java))
        hayRed()
        getSystemService(ConnectivityManager::class.java).registerDefaultNetworkCallback(red)
    }

    override fun onStop() {
        super.onStop()
        visible = false
        getSystemService(ConnectivityManager::class.java).unregisterNetworkCallback(red)
        if (isChangingConfigurations) return
        // Un rato para que termine de salir lo que se acaba de mandar.
        if (trabajando() > 0) Espera.empezar(this) else reloj.postDelayed(descanso, 5_000)
    }

    override fun onDestroy() {
        conectar(null, 0)
        super.onDestroy()
    }

    override fun onRequestPermissionsResult(codigo: Int, permisos: Array<String>, dados: IntArray) {
        super.onRequestPermissionsResult(codigo, permisos, dados)
        permisoContestado(codigo)
    }

    /** Las dos las llama `src/ventana.rs`. */
    @Suppress("unused", "UNUSED_PARAMETER")
    fun escanear(nada: String) = startActivity(Intent(this, Escaner::class.java))

    @Suppress("unused")
    fun instalar(apk: String) = Instalador.abrir(this, File(apk))

    @Suppress("unused")
    fun abrirHtml(datos: String) {
        val corte = datos.indexOf('\n')
        val titulo = if (corte >= 0) datos.substring(0, corte) else "HTML preview"
        val url = if (corte >= 0) datos.substring(corte + 1) else datos
        if (url.isBlank()) return
        startActivity(
            Intent(this, VisorHtml::class.java)
                .putExtra(VisorHtml.TITULO, titulo)
                .putExtra(VisorHtml.URL, url)
        )
    }

    @Suppress("unused")
    fun capturarHtml(datos: String) {
        val partes = datos.split('\n', limit = 5)
        if (partes.size < 5) return
        val seq = partes[0].toLongOrNull() ?: return
        val ancho = partes[1].toIntOrNull() ?: 340
        val alto = partes[2].toIntOrNull() ?: 320
        val escala = partes[3].toFloatOrNull() ?: 2f
        val url = partes[4]
        if (url.isBlank()) {
            htmlCapturado(seq, null)
            return
        }
        HtmlFoto.capturar(this, seq, url, ancho, alto, escala)
    }

    companion object {
        var visible = false
            private set

        /** `EXTRA_NOTIFICATION_NONCE` de rune-notify. */
        private const val NUMERO = "dev.rune.notify.NOTIFICATION_NONCE"

        @JvmStatic external fun conectar(ventana: Activity?, dibujo: Int)
        @JvmStatic external fun toque(intent: Intent?, otraVez: Boolean)
        @JvmStatic external fun permisoContestado(codigo: Int)

        @JvmStatic external fun hayRed()

        /** Suelta las conexiones hasta el próximo [hayRed]. */
        @JvmStatic external fun descansar()

        /** Cuántos hilos trabajan; -1 si no se sabe porque no hay conexión. */
        @JvmStatic external fun trabajando(): Int
        @JvmStatic external fun empezarGuardia()

        /** Avisa de lo que cambió y devuelve lo mismo que [trabajando]. */
        @JvmStatic external fun mirar(): Int

        /** Entrega el PNG de un `html_render` capturado en segundo plano. */
        @JvmStatic external fun htmlCapturado(seq: Long, png: ByteArray?)
    }
}
