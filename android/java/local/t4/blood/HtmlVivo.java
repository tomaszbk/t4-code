package local.t4.blood;

import android.graphics.Color;
import android.net.Uri;
import android.view.Gravity;
import android.view.MotionEvent;
import android.view.View;
import android.view.ViewConfiguration;
import android.webkit.CookieManager;
import android.webkit.RenderProcessGoneDetail;
import android.webkit.WebResourceError;
import android.webkit.WebResourceRequest;
import android.webkit.WebResourceResponse;
import android.webkit.WebSettings;
import android.webkit.WebView;
import android.webkit.WebViewClient;
import android.widget.FrameLayout;
import java.io.ByteArrayInputStream;
import java.nio.charset.StandardCharsets;
import java.util.HashMap;
import java.util.HashSet;
import java.util.Map;
import java.util.UUID;
import org.bloodlang.ui.BloodView;
import org.json.JSONArray;
import org.json.JSONException;
import org.json.JSONObject;

/** Una WebView por página. Blood solo envía el documento al montarla y, aparte, los cambios de posición. */
final class HtmlVivo {
    private static final int FALLO = 20;
    private static final String POLITICA =
            "sandbox allow-scripts; default-src 'none'; base-uri 'none'; form-action 'none'; "
            + "script-src 'unsafe-inline'; style-src 'unsafe-inline'; img-src data: blob:; "
            + "media-src data: blob:; font-src data:; frame-src 'none'; connect-src 'none'; worker-src 'none'";
    private final Actividad actividad;
    private final BloodView vista;
    private final Map<Long, Marco> paginas = new HashMap<>();

    HtmlVivo(Actividad actividad, BloodView vista) {
        this.actividad = actividad;
        this.vista = vista;
    }

    private void fallo(long clave) {
        actividad.avisar(FALLO, Long.toString(clave).getBytes(StandardCharsets.US_ASCII));
    }

    void documento(byte[] datos) {
        int i = 0;
        while (i < datos.length && i < 20 && datos[i] != '\n') i++;
        if (i == 0 || i >= datos.length || datos[i] != '\n') return;
        long clave = Long.parseLong(new String(datos, 0, i, StandardCharsets.US_ASCII));
        try {
            Marco anterior = paginas.put(clave, new Marco(clave, new ByteArrayInputStream(datos, i + 1, datos.length - i - 1)));
            if (anterior != null) anterior.cerrar();
        } catch (RuntimeException | LinkageError error) {
            // Android permite desinstalar o deshabilitar el proveedor de WebView.
            fallo(clave);
        }
    }

    void plano(byte[] datos) {
        HashSet<Long> sobran = new HashSet<>(paginas.keySet());
        try {
            JSONArray plano = new JSONArray(new String(datos, StandardCharsets.UTF_8));
            for (int i = 0; i < plano.length(); i++) {
                JSONObject m = plano.getJSONObject(i);
                long clave = m.getLong("clave");
                Marco pagina = paginas.get(clave);
                if (pagina != null) {
                    pagina.acomodar(m);
                    sobran.remove(clave);
                }
            }
        } catch (JSONException error) {
            for (long clave : paginas.keySet()) fallo(clave);
            cerrar();
            return;
        }
        for (long clave : sobran) paginas.remove(clave).cerrar();
    }

    void cerrar() {
        for (Marco m : paginas.values()) m.cerrar();
        paginas.clear();
    }

    private int px(int puntos) {
        return Math.round(puntos * vista.getResources().getDisplayMetrics().density);
    }

    private static void ubicar(View v, int x, int y, int ancho, int alto) {
        FrameLayout.LayoutParams anterior = (FrameLayout.LayoutParams)v.getLayoutParams();
        if (anterior == null || anterior.width != ancho || anterior.height != alto)
            v.setLayoutParams(new FrameLayout.LayoutParams(ancho, alto, Gravity.TOP | Gravity.LEFT));
        v.setTranslationX(x);
        v.setTranslationY(y);
    }

    /** El recorte lo hace un contenedor. Cambiar el alto del documento al pasar por un borde
     * movería el contenido y, sin el contenedor, los toques llegarían detrás del compositor. */
    private final class Marco extends FrameLayout {
        private final Pagina web;
        private final long clave;
        private final Uri local = Uri.parse("https://" + UUID.randomUUID() + ".invalid/preview.html");
        private boolean inicio, roto;
        private Boolean oscuro;

        Marco(long clave, ByteArrayInputStream documento) {
            super(actividad);
            this.clave = clave;
            web = new Pagina();
            web.setWebViewClient(new Fuente(documento));
            addView(web, 1, 1);
            setVisibility(INVISIBLE);
            // Entre el lienzo y el editor nativo.
            vista.addView(this, 1, new FrameLayout.LayoutParams(1, 1));
        }

        void acomodar(JSONObject m) throws JSONException {
            int ancho = px(m.getInt("w"));
            int arriba = px(m.getInt("arriba")), abajo = px(m.getInt("abajo"));
            if (ancho <= 0 || abajo <= arriba || roto) {
                setVisibility(INVISIBLE);
                if (web.hasFocus()) web.clearFocus();
                return;
            }
            ubicar(this, px(m.getInt("x")), arriba, ancho, abajo - arriba);
            ubicar(web, 0, px(m.getInt("y")) - arriba, ancho, px(m.getInt("h")));
            setVisibility(VISIBLE);
            boolean tema = m.getBoolean("oscuro");
            if (!inicio) {
                inicio = true;
                oscuro = tema;
                web.loadUrl(local.toString());
            } else if (oscuro != tema) {
                oscuro = tema;
                aplicarTema();
            }
        }

        void aplicarTema() {
            // T3 entrega la paleta oscura y la clara bajo @media en la misma hoja.
            // Solo se ajusta esa regla. Los colores propios del documento siguen teniendo prioridad.
            if (roto || oscuro == null) return;
            web.evaluateJavascript("(()=>{const r=document.getElementById('t3-theme')?.sheet?.cssRules[1];"
                    + "if(r instanceof CSSMediaRule)r.media.mediaText='" + (oscuro ? "not all" : "all") + "';"
                    + "document.documentElement.style.colorScheme='" + (oscuro ? "dark" : "light") + "'})()", null);
        }

        void cerrar() {
            roto = true;
            vista.removeView(this);
            removeView(web);
            web.destroy();
        }

        private void fallar() {
            if (roto) return;
            roto = true;
            setVisibility(INVISIBLE);
            fallo(clave);
        }

        /** La única respuesta admitida sale de memoria. Cada página recibe un origen opaco,
         * sin las cookies del servidor ni el permiso de leer rutas o usar APIs de la app. */
        private final class Fuente extends WebViewClient {
            private ByteArrayInputStream contenido;

            Fuente(ByteArrayInputStream contenido) { this.contenido = contenido; }

            @Override
            public synchronized WebResourceResponse shouldInterceptRequest(WebView v, WebResourceRequest r) {
                if (contenido != null && r.isForMainFrame() && local.equals(r.getUrl()) && "GET".equals(r.getMethod())) {
                    ByteArrayInputStream cuerpo = contenido;
                    contenido = null;
                    return new WebResourceResponse("text/html", "UTF-8", 200, "OK", Map.of(
                            "Content-Security-Policy", POLITICA, "Cache-Control", "no-store",
                            "Referrer-Policy", "no-referrer"), cuerpo);
                }
                return new WebResourceResponse("text/plain", "UTF-8", 403, "Forbidden", Map.of(), null);
            }

            @Override public boolean shouldOverrideUrlLoading(WebView v, WebResourceRequest r) { return true; }
            @Override public void onPageFinished(WebView v, String url) { aplicarTema(); }
            @Override public void onReceivedError(WebView v, WebResourceRequest r, WebResourceError error) {
                if (r.isForMainFrame()) fallar();
            }
            @Override public boolean onRenderProcessGone(WebView v, RenderProcessGoneDetail detalle) {
                fallar();
                if (paginas.remove(clave, Marco.this)) cerrar();
                return true;
            }
        }
    }

    private final class Pagina extends WebView {
        private final int margen;
        private float x, y, ultima;
        private boolean alChat, horizontal;
        private int gesto, panel;

        @SuppressWarnings("deprecation")
        Pagina() {
            super(actividad);
            margen = ViewConfiguration.get(actividad).getScaledTouchSlop();
            setBackgroundColor(Color.TRANSPARENT);
            setOverScrollMode(OVER_SCROLL_NEVER);
            setImportantForAutofill(IMPORTANT_FOR_AUTOFILL_NO_EXCLUDE_DESCENDANTS);
            setSaveEnabled(false);
            setDownloadListener((url, agente, nombre, tipo, largo) -> {});
            CookieManager.getInstance().setAcceptThirdPartyCookies(this, false);
            WebSettings s = getSettings();
            s.setAllowFileAccess(false);
            s.setAllowContentAccess(false);
            s.setAllowFileAccessFromFileURLs(false);
            s.setAllowUniversalAccessFromFileURLs(false);
            s.setBlockNetworkLoads(true);
            s.setCacheMode(WebSettings.LOAD_NO_CACHE);
            s.setDomStorageEnabled(false);
            s.setGeolocationEnabled(false);
            s.setSupportMultipleWindows(false);
            s.setJavaScriptCanOpenWindowsAutomatically(false);
            s.setMediaPlaybackRequiresUserGesture(true);
            s.setJavaScriptEnabled(true);
        }

        // canScrollVertically solo conoce la página completa. Si se toca una tabla o un
        // panel con desplazamiento propio, dejamos el gesto en WebView en ese sentido.
        private void buscarPanel(MotionEvent e) {
            int inicio = ++gesto;
            // La consulta viaja al proceso de WebView. No le robamos el primer movimiento
            // mientras contesta, pero una página colgada tampoco puede trabar el chat.
            panel = -1;
            if (getWidth() == 0 || getHeight() == 0) return;
            float x = e.getX() / getWidth(), y = e.getY() / getHeight();
            evaluateJavascript("(()=>{let n=document.elementFromPoint(" + x + "*innerWidth," + y + "*innerHeight),r=0;"
                    + "while(n && n!==document.scrollingElement){"
                    + "if(n.scrollHeight>n.clientHeight && /^(auto|scroll|overlay)$/.test(getComputedStyle(n).overflowY)){"
                    + "if(n.scrollTop>0)r|=1;if(n.scrollTop+n.clientHeight<n.scrollHeight-1)r|=2;}"
                    + "n=n.parentElement}return r})()", valor -> {
                if (inicio != gesto || alChat) return;
                panel = "1".equals(valor) ? 1 : "2".equals(valor) ? 2 : "3".equals(valor) ? 3 : 0;
            });
        }

        // Cuando el gesto sale del documento, Blood necesita el comienzo para calcular la
        // velocidad. La posición en pantalla no cambia aunque se mueva el marco bajo el dedo.
        private void alChat(MotionEvent e, int accion, float px, float py) {
            int[] origen = new int[2];
            vista.getLocationOnScreen(origen);
            MotionEvent copia = MotionEvent.obtainNoHistory(e);
            copia.setAction(accion);
            copia.setLocation(px - origen[0], py - origen[1]);
            vista.onTouchEvent(copia);
            copia.recycle();
        }

        @Override public boolean onTouchEvent(MotionEvent e) {
            int accion = e.getActionMasked();
            float px = e.getRawX(), py = e.getRawY();
            if (accion == MotionEvent.ACTION_DOWN) {
                alChat = horizontal = false;
                buscarPanel(e);
                x = px;
                y = ultima = py;
            } else if (!alChat && e.getPointerCount() > 1) {
                horizontal = true;
            } else if (!alChat && !horizontal && accion == MotionEvent.ACTION_MOVE) {
                float dx = px - x, dy = py - y;
                if (Math.abs(dx) > margen && Math.abs(dx) > Math.abs(dy)) horizontal = true;
                if (panel < 0 && e.getEventTime() - e.getDownTime() >= 100) panel = 0;
                boolean baja = py > ultima;
                if (!horizontal && Math.abs(dy) > margen && (panel & (baja ? 1 : 2)) == 0
                        && py != ultima && !canScrollVertically(baja ? -1 : 1)) {
                    MotionEvent fin = MotionEvent.obtain(e);
                    fin.setAction(MotionEvent.ACTION_CANCEL);
                    super.onTouchEvent(fin);
                    fin.recycle();
                    alChat = true;
                    alChat(e, MotionEvent.ACTION_DOWN, px, ultima - Math.copySign(margen, py - ultima));
                }
                ultima = py;
            }
            if (!alChat) return super.onTouchEvent(e);
            alChat(e, e.getAction(), px, py);
            return true;
        }
    }
}
