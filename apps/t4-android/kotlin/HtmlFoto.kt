package local.t4

import android.annotation.SuppressLint
import android.content.Context
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Color
import android.os.Handler
import android.os.Looper
import android.view.View
import android.webkit.WebResourceError
import android.webkit.WebResourceRequest
import android.webkit.WebSettings
import android.webkit.WebView
import android.webkit.WebViewClient
import java.io.ByteArrayOutputStream
import kotlin.math.roundToInt

/** Renderiza una página `html_render` en un WebView oculto por software y devuelve su PNG a Rust. */
object HtmlFoto {
    private val hilo = Handler(Looper.getMainLooper())

    @SuppressLint("SetJavaScriptEnabled")
    fun capturar(
        context: Context,
        seq: Long,
        url: String,
        anchoDp: Int,
        altoDp: Int,
        escala: Float,
    ) {
        val esc = escala.coerceIn(1f, 2f)
        val wPx = (anchoDp * esc).roundToInt().coerceIn(240, 1440)
        val hInicialPx = (altoDp * esc).roundToInt().coerceIn(80, 3200)

        hilo.post {
            var terminado = false
            val web = try {
                WebView(context.applicationContext)
            } catch (_: Throwable) {
                Principal.htmlCapturado(seq, null)
                return@post
            }

            fun cerrar(png: ByteArray?) {
                if (terminado) return
                terminado = true
                try {
                    web.stopLoading()
                    web.destroy()
                } catch (_: Throwable) {
                }
                Principal.htmlCapturado(seq, png)
            }

            fun acomodar(hPx: Int) {
                val mw = View.MeasureSpec.makeMeasureSpec(wPx, View.MeasureSpec.EXACTLY)
                val mh = View.MeasureSpec.makeMeasureSpec(hPx, View.MeasureSpec.EXACTLY)
                web.measure(mw, mh)
                web.layout(0, 0, wPx, hPx)
            }

            fun fotografiar(altoMedidoDp: Float) {
                if (terminado) return
                val altoFinalDp = altoMedidoDp.coerceIn(80f, 1600f)
                val hPx = (altoFinalDp * esc).roundToInt().coerceIn(80, 3200)
                acomodar(hPx)
                web.invalidate()
                hilo.postDelayed({
                    if (terminado) return@postDelayed
                    try {
                        val bmp = Bitmap.createBitmap(wPx, hPx, Bitmap.Config.ARGB_8888)
                        val canvas = Canvas(bmp)
                        web.draw(canvas)
                        val out = ByteArrayOutputStream()
                        bmp.compress(Bitmap.CompressFormat.PNG, 100, out)
                        bmp.recycle()
                        cerrar(out.toByteArray())
                    } catch (_: Throwable) {
                        cerrar(null)
                    }
                }, 180L)
            }

            web.setBackgroundColor(Color.TRANSPARENT)
            // Software layer: permite dibujar el WebView sin estar pegado a una ventana visible.
            web.setLayerType(View.LAYER_TYPE_SOFTWARE, null)
            web.setInitialScale((esc * 100f).roundToInt())
            web.settings.javaScriptEnabled = true
            web.settings.domStorageEnabled = true
            web.settings.useWideViewPort = false
            web.settings.loadWithOverviewMode = false
            web.settings.mixedContentMode = WebSettings.MIXED_CONTENT_ALWAYS_ALLOW
            acomodar(hInicialPx)

            web.webViewClient = object : WebViewClient() {
                override fun onPageFinished(view: WebView, loadedUrl: String) {
                    if (terminado) return
                    hilo.postDelayed({
                        if (terminado) return@postDelayed
                        val js = "(function(){var d=document.documentElement,b=document.body;return Math.max(d?d.scrollHeight:0,b?b.scrollHeight:0);})()"
                        web.evaluateJavascript(js) { raw ->
                            val medido = raw?.trim()?.toFloatOrNull()
                            val alto = if (medido != null && medido >= 40f) medido else altoDp.toFloat()
                            fotografiar(alto)
                        }
                    }, 350L)
                }

                override fun onReceivedError(
                    view: WebView,
                    request: WebResourceRequest,
                    error: WebResourceError,
                ) {
                    if (request.isForMainFrame) {
                        cerrar(null)
                    }
                }
            }

            hilo.postDelayed({ cerrar(null) }, 12_000L)
            web.loadUrl(url)
        }
    }
}
