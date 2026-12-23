package local.t4

import android.app.Activity
import android.app.ActivityManager
import android.app.AlertDialog
import android.app.ApplicationExitInfo
import android.content.Context
import android.content.Intent
import android.opengl.EGL14
import android.opengl.EGLConfig
import android.opengl.GLES20
import android.os.Build
import android.os.Bundle
import android.system.Os
import android.system.OsConstants
import java.io.File
import java.io.InputStream

/**
 * Si la vez pasada T4 se cerró sola, lo dice y ofrece compartir por qué. Va en un proceso aparte, para
 * que ande aunque T4 se vuelva a cerrar. No manda nada: elige a quién quien la usa.
 */
class Cierre : Activity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val detalle = intent.getStringExtra(DETALLE) ?: return finish()
        AlertDialog.Builder(this, android.R.style.Theme_DeviceDefault_Dialog_Alert)
            .setTitle("T4 closed unexpectedly")
            .setMessage("You can share what happened so it can be fixed. This is all it includes:\n\n$detalle")
            .setPositiveButton("Share") { _, _ ->
                val manda = Intent(Intent.ACTION_SEND).setType("text/plain").putExtra(Intent.EXTRA_TEXT, detalle)
                startActivity(Intent.createChooser(manda, null))
            }
            .setNegativeButton("Not now", null)
            .setOnDismissListener { finish() }
            .show()
    }

    companion object {
        private const val DETALLE = "detalle"
        private const val VISTO = "visto"
        private const val SIMPLE = "simple"
        private const val SISTEMA = "sistema"
        private const val CHIP = "chip"

        /** Con qué se está dibujando, para contarlo. */
        private var dibuja = ""

        /** Anota los errores de Java, que Android no guarda enteros. */
        fun anotar(donde: Context) {
            val archivo = File(donde.filesDir, "cierre.txt")
            val antes = Thread.getDefaultUncaughtExceptionHandler()
            Thread.setDefaultUncaughtExceptionHandler { hilo, error ->
                runCatching { archivo.writeText(error.stackTraceToString().take(4_000)) }
                antes?.uncaughtException(hilo, error)
            }
        }

        /**
         * Los PowerVR viejos no aguantan cómo dibuja Rune: se cierra, o queda todo negro. Ahí T4 dibuja
         * con el procesador, sin tocar el chip gráfico (`tools/rune`). También si esta versión ya se
         * cayó en código nativo, que casi siempre es el programa de ese chip. Va antes de que cargue Rune.
         */
        fun cuidar(donde: Context) {
            val nota = nota(donde)
            val version = donde.packageManager.getPackageInfo(donde.packageName, 0).versionName
            // Un sistema nuevo puede traer otro programa del chip.
            if (nota.getString(SISTEMA, null) != Build.FINGERPRINT) {
                val chip = runCatching { chipGrafico() }.getOrNull()
                // Si no se pudo saber, se vuelve a preguntar la próxima vez.
                val sistema = chip?.let { Build.FINGERPRINT }
                nota.edit().putString(SISTEMA, sistema).putString(CHIP, chip).apply()
            }
            val chip = nota.getString(CHIP, null) ?: "unknown"
            val seCayo = nota.getString(SIMPLE, null) == version
            dibuja = when {
                esViejo(chip) -> "processor, because of the graphics chip"
                seCayo -> "processor, after a crash"
                else -> "graphics chip"
            } + " ($chip)"
            if (ultimo(donde)?.reason == ApplicationExitInfo.REASON_CRASH_NATIVE) {
                nota.edit().putString(SIMPLE, version).commit()
            }
            val conProcesador = esViejo(chip) || nota.getString(SIMPLE, null) == version
            if (conProcesador) Os.setenv("RUNE_CPU_FIRST", "only", false)
        }

        /** Los de las series B en adelante ya son otros: `PowerVR D-Series DXT-48-1536`. */
        private fun esViejo(chip: String) =
            chip.contains("PowerVR", true) && !chip.contains(Regex("-Series|\\b[B-E]X[A-Z]-"))

        /** Cómo se llama el chip gráfico, según su propio programa. */
        private fun chipGrafico(): String? {
            val pantalla = EGL14.eglGetDisplay(EGL14.EGL_DEFAULT_DISPLAY)
            if (!EGL14.eglInitialize(pantalla, IntArray(1), 0, IntArray(1), 0)) return null
            val cual = arrayOfNulls<EGLConfig>(1)
            val pide = intArrayOf(
                EGL14.EGL_RENDERABLE_TYPE, EGL14.EGL_OPENGL_ES2_BIT,
                EGL14.EGL_SURFACE_TYPE, EGL14.EGL_PBUFFER_BIT, EGL14.EGL_NONE,
            )
            EGL14.eglChooseConfig(pantalla, pide, 0, cual, 0, 1, IntArray(1), 0)
            val version = intArrayOf(EGL14.EGL_CONTEXT_CLIENT_VERSION, 2, EGL14.EGL_NONE)
            val contexto = EGL14.eglCreateContext(pantalla, cual[0], EGL14.EGL_NO_CONTEXT, version, 0)
            val medidas = intArrayOf(EGL14.EGL_WIDTH, 1, EGL14.EGL_HEIGHT, 1, EGL14.EGL_NONE)
            val lienzo = EGL14.eglCreatePbufferSurface(pantalla, cual[0], medidas, 0)
            EGL14.eglMakeCurrent(pantalla, lienzo, lienzo, contexto)
            val nombre = GLES20.glGetString(GLES20.GL_RENDERER)
            EGL14.eglMakeCurrent(pantalla, EGL14.EGL_NO_SURFACE, EGL14.EGL_NO_SURFACE, EGL14.EGL_NO_CONTEXT)
            EGL14.eglDestroySurface(pantalla, lienzo)
            EGL14.eglDestroyContext(pantalla, contexto)
            EGL14.eglTerminate(pantalla)
            return nombre
        }

        private fun nota(donde: Context) = donde.getSharedPreferences("cierre", Context.MODE_PRIVATE)

        /** Cómo terminó esta versión la última vez, si Android lo sabe y todavía no se contó. */
        private fun ultimo(donde: Context): ApplicationExitInfo? {
            if (Build.VERSION.SDK_INT < 30) return null
            return runCatching {
                val desde = donde.packageManager.getPackageInfo(donde.packageName, 0).lastUpdateTime
                donde.getSystemService(ActivityManager::class.java)
                    .getHistoricalProcessExitReasons(null, 0, 8)
                    .firstOrNull { it.processName == donde.packageName }
                    ?.takeIf { it.timestamp > maxOf(desde, nota(donde).getLong(VISTO, 0)) }
            }.getOrNull()
        }

        /** Lo muestra una vez por cierre. */
        fun preguntar(donde: Activity) {
            val uno = ultimo(donde) ?: return
            runCatching {
                val seCayo = uno.reason == ApplicationExitInfo.REASON_CRASH ||
                    uno.reason == ApplicationExitInfo.REASON_CRASH_NATIVE
                val nota = nota(donde)
                if (!seCayo) return
                nota.edit().putLong(VISTO, uno.timestamp).commit()
                donde.startActivity(
                    Intent(donde, Cierre::class.java).putExtra(DETALLE, contar(donde, uno)),
                )
            }
        }

        private fun contar(donde: Context, uno: ApplicationExitInfo): String {
            val chip = if (Build.VERSION.SDK_INT >= 31) "${Build.SOC_MANUFACTURER} ${Build.SOC_MODEL}" else Build.HARDWARE
            val version = donde.packageManager.getPackageInfo(donde.packageName, 0).versionName
            val vulkan = donde.packageManager.systemAvailableFeatures
                .firstOrNull { it.name == "android.hardware.vulkan.version" }?.version ?: 0
            val equipo = listOf(
                "T4 $version",
                "${Build.MANUFACTURER} ${Build.MODEL}, Android ${Build.VERSION.RELEASE} (${Build.VERSION.SDK_INT})",
                "$chip, Vulkan ${vulkan shr 22}.${vulkan shr 12 and 0x3ff}, " +
                    "pages of ${Os.sysconf(OsConstants._SC_PAGESIZE) / 1024} KB",
                "drawing with: $dibuja",
            )
            val archivo = File(donde.filesDir, "cierre.txt")
            val que = if (uno.reason == ApplicationExitInfo.REASON_CRASH_NATIVE) {
                runCatching { uno.traceInputStream?.use(::nativo) }.getOrNull() ?: registro(uno.pid)
            } else {
                runCatching { archivo.readText() }.getOrNull()
            }
            archivo.delete()
            return (equipo + (que ?: uno.description ?: "No details")).joinToString("\n")
        }

        /** Antes de Android 12 no hay `tombstone` para leer, pero el registro del sistema dice lo mismo. */
        private fun registro(pid: Int): String? = runCatching {
            val todo = Runtime.getRuntime().exec(arrayOf("logcat", "-d", "-v", "raw", "-b", "crash", "-t", "400"))
                .inputStream.bufferedReader().readLines()
            val desde = todo.indexOfLast { it.startsWith("pid: $pid,") }
            if (desde < 0) return null
            todo.drop(desde).filterIndexed { i, linea ->
                i == 0 || linea.startsWith("signal ") || linea.startsWith("Abort message") ||
                    linea.startsWith("Cause:") || linea.trimStart().matches(Regex("#\\d+ pc .*"))
            }.take(48).joinToString("\n") { it.trim().substringBefore(" (BuildId").take(200) }
        }.getOrNull()

        /** Lo que sirve del `tombstone.proto` de Android: la señal, el motivo y por dónde iba. */
        private fun nativo(de: InputStream): String {
            var cual = 0L
            val dice = mutableListOf<String>()
            val hilos = mutableMapOf<Long, ByteArray>()
            campos(de.readBytes()) { n, numero, datos ->
                when (n) {
                    6 -> cual = numero
                    10 -> campos(datos) { m, valor, texto ->
                        if (m == 2 || m == 4) dice += String(texto)
                        if (m == 9) dice += "address 0x${valor.toString(16)}"
                    }
                    14 -> dice += String(datos)
                    15 -> campos(datos) { m, _, texto -> if (m == 1) dice += String(texto) }
                    16 -> {
                        var id = 0L
                        campos(datos) { m, valor, hilo -> if (m == 1) id = valor else hilos[id] = hilo }
                    }
                }
            }
            campos(hilos[cual] ?: ByteArray(0)) { n, _, datos ->
                if (n == 2) dice += "thread ${String(datos)}"
                if (n == 4 && dice.size < 48) {
                    var (pc, funcion, archivo) = Triple(0L, "", "")
                    campos(datos) { m, valor, texto ->
                        when (m) {
                            1 -> pc = valor
                            4 -> funcion = String(texto)
                            6 -> archivo = String(texto).substringAfterLast('/')
                        }
                    }
                    dice += "0x${pc.toString(16)} $archivo $funcion".trim().take(200)
                }
            }
            return dice.joinToString("\n")
        }

        /** Recorre un mensaje de protobuf: número de campo, valor si es un número, y los datos si no. */
        private fun campos(m: ByteArray, cada: (Int, Long, ByteArray) -> Unit) {
            var i = 0
            fun numero(): Long {
                var (v, corrido) = 0L to 0
                while (i < m.size) {
                    val b = m[i++].toLong()
                    v = v or ((b and 0x7f) shl corrido)
                    if (b >= 0) break
                    corrido += 7
                }
                return v
            }
            while (i < m.size) {
                val clave = numero()
                val campo = (clave shr 3).toInt()
                when ((clave and 7).toInt()) {
                    0 -> cada(campo, numero(), ByteArray(0))
                    1 -> i += 8
                    2 -> {
                        val largo = numero().toInt()
                        if (largo < 0 || largo > m.size - i) return
                        cada(campo, 0, m.copyOfRange(i, i + largo))
                        i += largo
                    }
                    5 -> i += 4
                    else -> return
                }
            }
        }
    }
}
