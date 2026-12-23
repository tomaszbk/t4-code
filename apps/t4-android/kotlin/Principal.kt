package local.t4

import android.app.Activity
import android.content.Intent
import android.os.Bundle
import dev.rune.RuneActivity

/** La ventana de Rune, más lo que le hace falta a los avisos. */
class Principal : RuneActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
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
        stopService(Intent(this, Espera::class.java))
    }

    override fun onStop() {
        super.onStop()
        if (!isChangingConfigurations && trabajando() > 0) Espera.empezar(this)
    }

    override fun onDestroy() {
        conectar(null, 0)
        super.onDestroy()
    }

    override fun onRequestPermissionsResult(codigo: Int, permisos: Array<String>, dados: IntArray) {
        super.onRequestPermissionsResult(codigo, permisos, dados)
        permisoContestado(codigo)
    }

    /** La llama `src/escaner.rs`. */
    @Suppress("unused")
    fun escanear() = startActivity(Intent(this, Escaner::class.java))

    companion object {
        /** `EXTRA_NOTIFICATION_NONCE` de rune-notify. */
        private const val NUMERO = "dev.rune.notify.NOTIFICATION_NONCE"

        @JvmStatic external fun conectar(ventana: Activity?, dibujo: Int)
        @JvmStatic external fun toque(intent: Intent?, otraVez: Boolean)
        @JvmStatic external fun permisoContestado(codigo: Int)

        /** Cuántos hilos trabajan; -1 si no se sabe porque no hay conexión. */
        @JvmStatic external fun trabajando(): Int
        @JvmStatic external fun empezarGuardia()

        /** Avisa de lo que cambió y devuelve lo mismo que [trabajando]. */
        @JvmStatic external fun mirar(): Int
    }
}
