package local.t4

import android.annotation.SuppressLint
import android.app.Activity
import android.content.Context
import android.content.Intent
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Paint
import android.graphics.Rect
import android.graphics.drawable.GradientDrawable
import android.net.Uri
import android.os.Handler
import android.os.Looper
import android.view.Gravity
import android.view.MotionEvent
import android.view.View
import android.view.ViewConfiguration
import android.view.ViewGroup
import android.webkit.JavascriptInterface
import android.webkit.WebResourceRequest
import android.webkit.WebSettings
import android.webkit.WebView
import android.webkit.WebViewClient
import android.widget.FrameLayout
import org.json.JSONObject
import kotlin.math.abs
import kotlin.math.roundToInt

/**
 * Monta vistas `WebView` transparentes e interactivas encima de `RuneView`, recortadas al área
 * visible del chat (`clipBounds`) y sincronizadas al píxel con los bloques `html_render`.
 *
 * - Los toques y gestos horizontales van directo al HTML (botones, tabs, gráficos interactivos).
 * - Los arrastres verticales pasan a `RuneView` cuando la página no scrollea verticalmente (o está
 *   en el borde), para que scrollear el chat sobre un `html_render` nunca se trabe.
 * - Incluye el botón circular flotante (`⤢`) arriba a la derecha para abrir `VisorHtml`.
 */
object HtmlVivo {
    private val hilo = Handler(Looper.getMainLooper())

    private var actividad: Activity? = null
    private var runeView: View? = null
    private var capa: FrameLayout? = null
    private val entradas = LinkedHashMap<String, Entrada>()

    private class Entrada(
        val id: String,
        val contenedor: FrameLayout,
        val web: T4InlineWebView,
        val boton: BotonAgrandar,
        var url: String,
        var titulo: String,
    )

    private const val SCRIPT_MEDIR = """
(function(){
  if(window.__t4HtmlHook) return; window.__t4HtmlHook = true;
  var lastH = 0, lastS = '';
  function report(){
    var d = document.documentElement, b = document.body;
    var sh = Math.max(d ? d.scrollHeight : 0, b ? b.scrollHeight : 0);
    var ch = window.innerHeight || (d ? d.clientHeight : 0);
    var sw = Math.max(d ? d.scrollWidth : 0, b ? b.scrollWidth : 0);
    var cw = window.innerWidth || (d ? d.clientWidth : 0);
    var sy = window.scrollY || (d ? d.scrollTop : 0) || (b ? b.scrollTop : 0) || 0;
    var canY = sh > ch + 2;
    var canX = sw > cw + 2;
    var atTop = sy <= 1;
    var atBot = sy + ch >= sh - 2;
    if(sh >= 40 && Math.abs(sh - lastH) >= 2){
      lastH = sh;
      try{ window.T4Html.altura(sh); }catch(_){}
    }
    var s = (canX?1:0)+','+(canY?1:0)+','+(atTop?1:0)+','+(atBot?1:0);
    if(s !== lastS){
      lastS = s;
      try{ window.T4Html.scroll(canX, canY, atTop, atBot); }catch(_){}
    }
  }
  window.addEventListener('resize', report);
  window.addEventListener('scroll', report, {passive: true});
  if(window.ResizeObserver){
    var ro = new ResizeObserver(report);
    if(document.documentElement) ro.observe(document.documentElement);
    if(document.body) ro.observe(document.body);
  }
  report();
  setTimeout(report, 150);
  setTimeout(report, 450);
})();
"""

    fun instalar(activity: Activity, vista: View) {
        hilo.post {
            limpiarEnHilo()
            actividad = activity
            runeView = vista
            val raiz = activity.findViewById<ViewGroup>(android.R.id.content) ?: return@post
            val frame = FrameLayout(activity).apply {
                layoutParams = FrameLayout.LayoutParams(
                    ViewGroup.LayoutParams.MATCH_PARENT,
                    ViewGroup.LayoutParams.MATCH_PARENT,
                )
                setBackgroundColor(Color.TRANSPARENT)
                clipChildren = true
                clipToPadding = false
                visibility = View.GONE
            }
            raiz.addView(frame)
            capa = frame
        }
    }

    fun destruir() {
        hilo.post { limpiarEnHilo() }
    }

    private fun limpiarEnHilo() {
        for (e in entradas.values) {
            try {
                e.web.stopLoading()
                e.web.destroy()
            } catch (_: Throwable) {
            }
        }
        entradas.clear()
        capa?.let { c ->
            (c.parent as? ViewGroup)?.removeView(c)
        }
        capa = null
        runeView = null
        actividad = null
    }

    fun sincronizar(datos: String) {
        hilo.post { sincronizarEnHilo(datos) }
    }

    private fun sincronizarEnHilo(datos: String) {
        val frame = capa ?: return
        val act = actividad ?: return
        val obj = try {
            JSONObject(datos)
        } catch (_: Throwable) {
            return
        }
        val items = obj.optJSONArray("items")
        if (items == null || items.length() == 0) {
            frame.visibility = View.GONE
            for (e in entradas.values) {
                e.contenedor.visibility = View.GONE
            }
            return
        }

        val clip = obj.optJSONArray("clip")
        if (clip != null && clip.length() == 4) {
            frame.clipBounds = Rect(
                clip.optInt(0),
                clip.optInt(1),
                clip.optInt(2),
                clip.optInt(3),
            )
        } else {
            frame.clipBounds = null
        }

        val oscuro = obj.optBoolean("dark", true)
        val activos = HashSet<String>()

        for (i in 0 until items.length()) {
            val it = items.optJSONObject(i) ?: continue
            val id = it.optString("id")
            val url = it.optString("url")
            val titulo = it.optString("title", "HTML preview")
            val x = it.optInt("x")
            val y = it.optInt("y")
            val w = it.optInt("w")
            val h = it.optInt("h")
            if (id.isEmpty() || url.isEmpty() || w <= 0 || h <= 0) continue

            activos.add(id)
            val entrada = entradas[id] ?: crearEntrada(act, frame, id, titulo, url, oscuro).also {
                entradas[id] = it
            }
            entrada.titulo = titulo
            entrada.boton.aplicarTema(oscuro)
            if (entrada.url != url) {
                entrada.url = url
                entrada.web.loadUrl(url)
            }
            val lp = entrada.contenedor.layoutParams as FrameLayout.LayoutParams
            if (lp.width != w || lp.height != h) {
                lp.width = w
                lp.height = h
                entrada.contenedor.layoutParams = lp
            }
            entrada.contenedor.translationX = x.toFloat()
            entrada.contenedor.translationY = y.toFloat()
            if (entrada.contenedor.visibility != View.VISIBLE) {
                entrada.contenedor.visibility = View.VISIBLE
            }
        }

        for ((id, e) in entradas) {
            if (!activos.contains(id) && e.contenedor.visibility != View.GONE) {
                e.contenedor.visibility = View.GONE
            }
        }

        // Límite de memoria: si hay más de 8 WebViews creados, soltamos los ocultos más viejos.
        if (entradas.size > 8) {
            val sobran = entradas.keys.filter { !activos.contains(it) }.take(entradas.size - 8)
            for (k in sobran) {
                entradas.remove(k)?.let { vieja ->
                    frame.removeView(vieja.contenedor)
                    try {
                        vieja.web.stopLoading()
                        vieja.web.destroy()
                    } catch (_: Throwable) {
                    }
                }
            }
        }

        frame.visibility = if (activos.isEmpty()) View.GONE else View.VISIBLE
    }

    @SuppressLint("SetJavaScriptEnabled")
    private fun crearEntrada(
        act: Activity,
        frame: FrameLayout,
        id: String,
        titulo: String,
        url: String,
        oscuro: Boolean,
    ): Entrada {
        val density = act.resources.displayMetrics.density
        val wrap = FrameLayout(act).apply {
            layoutParams = FrameLayout.LayoutParams(1, 1)
            setBackgroundColor(Color.TRANSPARENT)
        }
        val web = T4InlineWebView(act) { runeView }.apply {
            layoutParams = FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.MATCH_PARENT,
            )
            setBackgroundColor(Color.TRANSPARENT)
            isVerticalScrollBarEnabled = false
            isHorizontalScrollBarEnabled = false
            overScrollMode = View.OVER_SCROLL_NEVER
            settings.javaScriptEnabled = true
            settings.domStorageEnabled = true
            settings.useWideViewPort = true
            settings.loadWithOverviewMode = true
            settings.mixedContentMode = WebSettings.MIXED_CONTENT_ALWAYS_ALLOW
            addJavascriptInterface(PuenteJs(id, this), "T4Html")
            webViewClient = object : WebViewClient() {
                override fun onPageFinished(view: WebView, loadedUrl: String) {
                    view.evaluateJavascript(SCRIPT_MEDIR, null)
                }

                override fun shouldOverrideUrlLoading(
                    view: WebView,
                    request: WebResourceRequest,
                ): Boolean {
                    val destino = request.url ?: return false
                    if (!request.isForMainFrame) return false
                    if (destino.toString() == entradas[id]?.url) return false
                    val esquema = destino.scheme?.lowercase()
                    if (esquema == "http" || esquema == "https") {
                        try {
                            act.startActivity(Intent(Intent.ACTION_VIEW, destino))
                        } catch (_: Throwable) {
                        }
                        return true
                    }
                    return false
                }
            }
        }

        val btnSize = (28f * density).roundToInt()
        val margen = (8f * density).roundToInt()
        val boton = BotonAgrandar(act, density, oscuro).apply {
            layoutParams = FrameLayout.LayoutParams(btnSize, btnSize, Gravity.TOP or Gravity.END)
                .apply {
                    topMargin = margen
                    marginEnd = margen
                }
            contentDescription = "Open full screen"
            setOnClickListener {
                val e = entradas[id] ?: return@setOnClickListener
                val destino = agregarFullscreen(e.url)
                act.startActivity(
                    Intent(act, VisorHtml::class.java)
                        .putExtra(VisorHtml.TITULO, e.titulo)
                        .putExtra(VisorHtml.URL, destino),
                )
            }
        }

        wrap.addView(web)
        wrap.addView(boton)
        frame.addView(wrap)
        web.loadUrl(url)
        return Entrada(id, wrap, web, boton, url, titulo)
    }

    private fun agregarFullscreen(url: String): String {
        val hash = url.indexOf('#')
        val base = if (hash >= 0) url.substring(0, hash) else url
        val frag = if (hash >= 0) url.substring(hash) else ""
        if (base.contains("fullscreen=")) return url
        val sep = if (base.contains('?')) '&' else '?'
        return "$base${sep}fullscreen=$frag"
    }

    private class PuenteJs(
        private val id: String,
        private val web: T4InlineWebView,
    ) {
        @JavascriptInterface
        fun altura(h: Float) {
            if (h.isFinite() && h >= 40f && h <= 2000f) {
                hilo.post { Principal.htmlAltura(id, h) }
            }
        }

        @JavascriptInterface
        fun scroll(canX: Boolean, canY: Boolean, atTop: Boolean, atBot: Boolean) {
            web.puedeX = canX
            web.puedeY = canY
            web.enTope = atTop
            web.enFondo = atBot
        }
    }

    /**
     * `WebView` que deja pasar los arrastres verticales a `RuneView` cuando el documento embebido
     * no necesita scroll vertical, preservando todos los clics y botones interactivos del HTML.
     */
    private class T4InlineWebView(
        context: Context,
        private val destinoRune: () -> View?,
    ) : WebView(context) {
        @Volatile var puedeX = false
        @Volatile var puedeY = false
        @Volatile var enTope = true
        @Volatile var enFondo = true

        private val slop = ViewConfiguration.get(context).scaledTouchSlop.toFloat()
        private var downX = 0f
        private var downY = 0f
        private var downEvent: MotionEvent? = null
        private var pasandoARune = false

        private fun reenviar(ev: MotionEvent) {
            val target = destinoRune() ?: return
            val copia = MotionEvent.obtain(ev)
            val locW = IntArray(2)
            val locR = IntArray(2)
            getLocationOnScreen(locW)
            target.getLocationOnScreen(locR)
            copia.offsetLocation((locW[0] - locR[0]).toFloat(), (locW[1] - locR[1]).toFloat())
            target.dispatchTouchEvent(copia)
            copia.recycle()
        }

        @SuppressLint("ClickableViewAccessibility")
        override fun onTouchEvent(event: MotionEvent): Boolean {
            when (event.actionMasked) {
                MotionEvent.ACTION_DOWN -> {
                    pasandoARune = false
                    downX = event.x
                    downY = event.y
                    downEvent?.recycle()
                    downEvent = MotionEvent.obtain(event)
                    return super.onTouchEvent(event)
                }

                MotionEvent.ACTION_MOVE -> {
                    if (pasandoARune) {
                        reenviar(event)
                        return true
                    }
                    val dx = event.x - downX
                    val dy = event.y - downY
                    val vertical = abs(dy) > slop && abs(dy) > abs(dx)
                    val enBorde = (dy > 0f && enTope) || (dy < 0f && enFondo)
                    if (vertical && (!puedeY || enBorde)) {
                        pasandoARune = true
                        val cancel = MotionEvent.obtain(event)
                        cancel.action = MotionEvent.ACTION_CANCEL
                        super.onTouchEvent(cancel)
                        cancel.recycle()
                        downEvent?.let { reenviar(it) }
                        reenviar(event)
                        return true
                    }
                    return super.onTouchEvent(event)
                }

                MotionEvent.ACTION_UP, MotionEvent.ACTION_CANCEL -> {
                    downEvent?.recycle()
                    downEvent = null
                    if (pasandoARune) {
                        pasandoARune = false
                        reenviar(event)
                        return true
                    }
                    return super.onTouchEvent(event)
                }
            }
            return super.onTouchEvent(event)
        }
    }

    /** Botón circular flotante de 28dp con el ícono `maximize-2` (`⤢`), igual que en T3. */
    private class BotonAgrandar(
        context: Context,
        private val density: Float,
        oscuro: Boolean,
    ) : View(context) {
        private val trazo = Paint(Paint.ANTI_ALIAS_FLAG).apply {
            style = Paint.Style.STROKE
            strokeWidth = 1.5f * density
            strokeCap = Paint.Cap.ROUND
            strokeJoin = Paint.Join.ROUND
        }

        init {
            aplicarTema(oscuro)
        }

        fun aplicarTema(oscuro: Boolean) {
            val bg = GradientDrawable().apply {
                shape = GradientDrawable.OVAL
                if (oscuro) {
                    setColor(Color.argb(214, 25, 27, 32))
                    setStroke((1f * density).roundToInt().coerceAtLeast(1), Color.argb(190, 56, 60, 70))
                } else {
                    setColor(Color.argb(220, 245, 246, 248))
                    setStroke((1f * density).roundToInt().coerceAtLeast(1), Color.argb(190, 212, 216, 224))
                }
            }
            background = bg
            trazo.color = if (oscuro) Color.rgb(186, 192, 204) else Color.rgb(92, 98, 110)
            invalidate()
        }

        override fun onDraw(canvas: Canvas) {
            super.onDraw(canvas)
            val s = width.coerceAtMost(height).toFloat()
            val p = s * 0.29f
            val m = s * 0.44f
            // Flecha arriba-derecha
            canvas.drawLine(s - p, p, s - m, p, trazo)
            canvas.drawLine(s - p, p, s - p, m, trazo)
            canvas.drawLine(s - p, p, s * 0.56f, s * 0.44f, trazo)
            // Flecha abajo-izquierda
            canvas.drawLine(p, s - p, m, s - p, trazo)
            canvas.drawLine(p, s - p, p, s - m, trazo)
            canvas.drawLine(p, s - p, s * 0.44f, s * 0.56f, trazo)
        }
    }
}
