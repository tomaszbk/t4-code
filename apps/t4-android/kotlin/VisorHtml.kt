package local.t4

import android.annotation.SuppressLint
import android.app.Activity
import android.content.Intent
import android.graphics.Color
import android.net.Uri
import android.os.Bundle
import android.text.TextUtils
import android.util.TypedValue
import android.view.Gravity
import android.view.ViewGroup.LayoutParams.MATCH_PARENT
import android.view.ViewGroup.LayoutParams.WRAP_CONTENT
import android.webkit.WebChromeClient
import android.webkit.WebSettings
import android.webkit.WebView
import android.webkit.WebViewClient
import android.widget.LinearLayout
import android.widget.TextView

/** Muestra una vista previa HTML (`html_render`) adentro de T4, con barra para volver o abrirla afuera. */
class VisorHtml : Activity() {
    private lateinit var web: WebView
    private var direccion = ""

    @SuppressLint("SetJavaScriptEnabled")
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val titulo = intent.getStringExtra(TITULO).orEmpty().ifBlank { "HTML preview" }
        direccion = intent.getStringExtra(URL).orEmpty()
        if (direccion.isBlank()) {
            finish()
            return
        }
        val oscuro = (resources.configuration.uiMode and
            android.content.res.Configuration.UI_MODE_NIGHT_MASK) ==
            android.content.res.Configuration.UI_MODE_NIGHT_YES
        val fondo = if (oscuro) Color.rgb(12, 12, 14) else Color.WHITE
        val barraFondo = if (oscuro) Color.rgb(18, 18, 22) else Color.rgb(245, 245, 247)
        val textoColor = if (oscuro) Color.rgb(242, 242, 245) else Color.rgb(24, 24, 27)
        val bordeColor = if (oscuro) Color.rgb(38, 38, 44) else Color.rgb(228, 228, 232)

        val dp = { v: Int ->
            TypedValue.applyDimension(TypedValue.COMPLEX_UNIT_DIP, v.toFloat(), resources.displayMetrics).toInt()
        }

        val raiz = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setBackgroundColor(fondo)
            fitsSystemWindows = true
        }

        val barra = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            setBackgroundColor(barraFondo)
            setPadding(dp(8), dp(8), dp(8), dp(8))
        }

        val volver = TextView(this).apply {
            text = "←"
            setTextColor(textoColor)
            textSize = 20f
            gravity = Gravity.CENTER
            setPadding(dp(12), dp(6), dp(12), dp(6))
            setOnClickListener { finish() }
        }

        val nombre = TextView(this).apply {
            text = titulo
            setTextColor(textoColor)
            textSize = 15f
            maxLines = 1
            ellipsize = TextUtils.TruncateAt.END
            setPadding(dp(4), 0, dp(8), 0)
        }

        val afuera = TextView(this).apply {
            text = "↗"
            setTextColor(textoColor)
            textSize = 18f
            gravity = Gravity.CENTER
            setPadding(dp(12), dp(6), dp(12), dp(6))
            setOnClickListener {
                try {
                    startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(direccion)))
                } catch (_: Exception) {
                }
            }
        }

        barra.addView(volver, LinearLayout.LayoutParams(WRAP_CONTENT, WRAP_CONTENT))
        barra.addView(nombre, LinearLayout.LayoutParams(0, WRAP_CONTENT, 1f))
        barra.addView(afuera, LinearLayout.LayoutParams(WRAP_CONTENT, WRAP_CONTENT))

        val linea = android.view.View(this).apply { setBackgroundColor(bordeColor) }

        web = WebView(this).apply {
            setBackgroundColor(fondo)
            settings.javaScriptEnabled = true
            settings.domStorageEnabled = true
            settings.useWideViewPort = true
            settings.loadWithOverviewMode = true
            settings.allowFileAccess = true
            settings.allowContentAccess = true
            settings.mixedContentMode = WebSettings.MIXED_CONTENT_ALWAYS_ALLOW
            webViewClient = object : WebViewClient() {
                override fun shouldOverrideUrlLoading(
                    view: WebView,
                    request: android.webkit.WebResourceRequest,
                ): Boolean {
                    val u = request.url?.toString().orEmpty()
                    if (u.startsWith("http://") || u.startsWith("https://")) {
                        // Permite navegar dentro de la misma vista previa; otros enlaces externos van al navegador.
                        val mismaBase = Uri.parse(direccion).host == request.url.host
                        if (!mismaBase) {
                            try {
                                startActivity(Intent(Intent.ACTION_VIEW, request.url))
                            } catch (_: Exception) {
                            }
                            return true
                        }
                    }
                    return false
                }
            }
            webChromeClient = WebChromeClient()
            loadUrl(direccion)
        }

        raiz.addView(barra, LinearLayout.LayoutParams(MATCH_PARENT, WRAP_CONTENT))
        raiz.addView(linea, LinearLayout.LayoutParams(MATCH_PARENT, dp(1)))
        raiz.addView(web, LinearLayout.LayoutParams(MATCH_PARENT, 0, 1f))
        setContentView(raiz)
    }

    @Suppress("DEPRECATION")
    @Deprecated("Deprecated in Java")
    override fun onBackPressed() {
        if (this::web.isInitialized && web.canGoBack()) {
            web.goBack()
        } else {
            super.onBackPressed()
        }
    }

    override fun onDestroy() {
        if (this::web.isInitialized) {
            web.destroy()
        }
        super.onDestroy()
    }

    companion object {
        const val TITULO = "titulo"
        const val URL = "url"
    }
}
