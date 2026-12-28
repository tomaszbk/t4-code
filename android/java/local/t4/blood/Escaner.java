package local.t4.blood;

import android.Manifest;
import android.app.Activity;
import android.content.Intent;
import android.content.pm.PackageManager;
import android.content.res.Configuration;
import android.graphics.Canvas;
import android.graphics.Color;
import android.graphics.ImageFormat;
import android.graphics.Matrix;
import android.graphics.Paint;
import android.graphics.RectF;
import android.graphics.SurfaceTexture;
import android.hardware.camera2.CameraAccessException;
import android.hardware.camera2.CameraCaptureSession;
import android.hardware.camera2.CameraCharacteristics;
import android.hardware.camera2.CameraDevice;
import android.hardware.camera2.CameraManager;
import android.hardware.camera2.CaptureRequest;
import android.hardware.camera2.params.OutputConfiguration;
import android.hardware.camera2.params.SessionConfiguration;
import android.media.Image;
import android.media.ImageReader;
import android.os.Bundle;
import android.os.Handler;
import android.os.HandlerThread;
import android.view.Gravity;
import android.view.Surface;
import android.view.TextureView;
import android.view.View;
import android.view.WindowInsets;
import android.widget.FrameLayout;
import android.widget.LinearLayout;
import android.widget.TextView;
import java.nio.ByteBuffer;
import java.util.List;

/**
 * La cámara, hasta que ve el QR de {@code t3 pair}; ahí vuelve con el enlace. Su ventana es transparente para que la
 * de T4 quede en pausa y no detenida: detenida cortaría las conexiones.
 */
public class Escaner extends Activity implements TextureView.SurfaceTextureListener {
    static final String ENLACE = "enlace";
    private static final int ANCHO = 1280, ALTO = 720;

    private TextureView vista;
    private TextView cartel;
    private CameraDevice camara;
    private ImageReader fotos;
    private Surface pantalla;
    private HandlerThread hilo;
    private boolean listo, pidiendo, arriba;

    @Override
    protected void onCreate(Bundle estado) {
        super.onCreate(estado);
        getWindow().setDecorFitsSystemWindows(false);
        int dp = Math.round(getResources().getDisplayMetrics().density);
        vista = new TextureView(this);
        vista.setSurfaceTextureListener(this);

        cartel = new TextView(this);
        cartel.setText("Point at the QR code on your computer");
        cartel.setTextColor(Color.WHITE);
        cartel.setTextSize(16);
        cartel.setGravity(Gravity.CENTER);
        cartel.setAccessibilityLiveRegion(View.ACCESSIBILITY_LIVE_REGION_POLITE);
        TextView cancelar = new TextView(this);
        cancelar.setText("Cancel");
        cancelar.setTextColor(Color.WHITE);
        cancelar.setTextSize(16);
        cancelar.setGravity(Gravity.CENTER);
        cancelar.setMinHeight(48 * dp);
        cancelar.setAccessibilityDelegate(new View.AccessibilityDelegate() {
            @Override
            public void onInitializeAccessibilityNodeInfo(View v, android.view.accessibility.AccessibilityNodeInfo n) {
                super.onInitializeAccessibilityNodeInfo(v, n);
                n.setClassName("android.widget.Button");
            }
        });
        cancelar.setOnClickListener(v -> finish());

        LinearLayout pie = new LinearLayout(this);
        pie.setOrientation(LinearLayout.VERTICAL);
        pie.setBackgroundColor(Color.argb(160, 0, 0, 0));
        pie.addView(cartel, new LinearLayout.LayoutParams(-1, -2));
        LinearLayout.LayoutParams abajo = new LinearLayout.LayoutParams(-1, -2);
        abajo.topMargin = 8 * dp;
        pie.addView(cancelar, abajo);
        pie.setOnApplyWindowInsetsListener((v, bordes) -> {
            android.graphics.Insets m = bordes.getInsets(WindowInsets.Type.systemBars() | WindowInsets.Type.displayCutout());
            v.setPadding(24 * dp + m.left, 20 * dp, 24 * dp + m.right, 8 * dp + m.bottom);
            return bordes;
        });

        FrameLayout todo = new FrameLayout(this);
        todo.setBackgroundColor(Color.BLACK);
        todo.addView(vista);
        todo.addView(new Mira(this));
        todo.addView(pie, new FrameLayout.LayoutParams(-1, -2, Gravity.BOTTOM));
        setContentView(todo);
        if (!permitida()) {
            pidiendo = true;
            requestPermissions(new String[] {Manifest.permission.CAMERA}, 1);
        }
    }

    private boolean permitida() {
        return checkSelfPermission(Manifest.permission.CAMERA) == PackageManager.PERMISSION_GRANTED;
    }

    @Override
    public void onRequestPermissionsResult(int codigo, String[] permisos, int[] dados) {
        super.onRequestPermissionsResult(codigo, permisos, dados);
        pidiendo = false;
        empezar();
    }

    @Override
    protected void onResume() {
        super.onResume();
        arriba = true;
        empezar();
    }

    @Override
    protected void onPause() {
        arriba = false;
        cerrar();
        super.onPause();
    }

    private void decir(String que) {
        runOnUiThread(() -> cartel.setText(que));
    }

    private void cerrar() {
        if (camara != null) camara.close();
        camara = null;
        // En su hilo: cerrarlo desde este mientras copia una foto le sacaría la memoria de abajo.
        if (fotos != null) new Handler(hilo.getLooper()).post(fotos::close);
        fotos = null;
        if (pantalla != null) pantalla.release();
        pantalla = null;
        if (hilo != null) hilo.quitSafely();
        hilo = null;
    }

    /** La de atrás, o la que haya; null si no hay ninguna. */
    private static String cual(CameraManager camaras) throws CameraAccessException {
        String[] todas = camaras.getCameraIdList();
        for (String id : todas) {
            Integer mira = camaras.getCameraCharacteristics(id).get(CameraCharacteristics.LENS_FACING);
            if (mira != null && mira == CameraCharacteristics.LENS_FACING_BACK) return id;
        }
        return todas.length == 0 ? null : todas[0];
    }

    private void empezar() {
        SurfaceTexture tela = vista.getSurfaceTexture();
        if (hilo != null || pidiendo || !arriba || tela == null) return;
        if (!permitida()) {
            decir("T4 needs the camera to read the code. You can also paste the link.");
            return;
        }
        try {
            CameraManager camaras = getSystemService(CameraManager.class);
            String id = cual(camaras);
            if (id == null) {
                decir("This phone has no camera. Paste the link instead.");
                return;
            }
            decir("Point at the QR code on your computer");
            hilo = new HandlerThread("escaner");
            hilo.start();
            Handler aparte = new Handler(hilo.getLooper());
            fotos = ImageReader.newInstance(ANCHO, ALTO, ImageFormat.YUV_420_888, 2);
            LectorQr lector = new LectorQr();
            fotos.setOnImageAvailableListener(de -> mirar(de, lector), aparte);
            tela.setDefaultBufferSize(ANCHO, ALTO);
            pantalla = new Surface(tela);
            acomodar();
            // Todo lo de la cámara contesta en el hilo de la pantalla; aparte van solo las fotos.
            camaras.openCamera(id, getMainExecutor(), new Camara(hilo));
        } catch (CameraAccessException | RuntimeException e) {
            fallo();
        }
    }

    private void fallo() {
        cerrar();
        decir("The camera could not be opened. You can also paste the link.");
    }

    private final class Camara extends CameraDevice.StateCallback {
        /** De qué intento es: puede contestar después de que se cerró. */
        private final HandlerThread de;

        Camara(HandlerThread de) {
            this.de = de;
        }

        @Override
        public void onOpened(CameraDevice c) {
            if (hilo != de) {
                c.close();
                return;
            }
            camara = c;
            try {
                CaptureRequest.Builder pedido = c.createCaptureRequest(CameraDevice.TEMPLATE_PREVIEW);
                pedido.addTarget(pantalla);
                pedido.addTarget(fotos.getSurface());
                pedido.set(CaptureRequest.CONTROL_AF_MODE, CaptureRequest.CONTROL_AF_MODE_CONTINUOUS_PICTURE);
                List<OutputConfiguration> salidas =
                        List.of(new OutputConfiguration(pantalla), new OutputConfiguration(fotos.getSurface()));
                c.createCaptureSession(new SessionConfiguration(SessionConfiguration.SESSION_REGULAR, salidas, getMainExecutor(),
                        new CameraCaptureSession.StateCallback() {
                            @Override
                            public void onConfigured(CameraCaptureSession s) {
                                if (hilo != de) return;
                                try {
                                    s.setRepeatingRequest(pedido.build(), null, null);
                                } catch (CameraAccessException | RuntimeException e) {
                                    fallo();
                                }
                            }

                            @Override
                            public void onConfigureFailed(CameraCaptureSession s) {
                                if (hilo == de) fallo();
                            }
                        }));
            } catch (CameraAccessException | RuntimeException e) {
                fallo();
            }
        }

        @Override
        public void onDisconnected(CameraDevice c) {
            if (hilo == de) fallo();
            else c.close();
        }

        @Override
        public void onError(CameraDevice c, int error) {
            if (hilo == de) fallo();
            c.close();
        }
    }

    private void mirar(ImageReader de, LectorQr lector) {
        String enlace;
        // Al cerrar, el lector puede irse mientras se copia la foto.
        try (Image foto = de.acquireLatestImage()) {
            if (foto == null) return;
            Image.Plane gris = foto.getPlanes()[0];
            ByteBuffer datos = gris.getBuffer();
            byte[] bytes = new byte[datos.remaining()];
            datos.get(bytes);
            enlace = lector.leer(bytes, gris.getRowStride(), foto.getWidth(), foto.getHeight());
        } catch (IllegalStateException e) {
            return;
        }
        if (enlace == null) return;
        runOnUiThread(() -> {
            if (listo || isFinishing()) return;
            listo = true;
            setResult(RESULT_OK, new Intent().putExtra(ENLACE, enlace));
            finish();
        });
    }

    /** La cámara da una imagen apaisada: se la agranda hasta tapar la pantalla, derecha y sin deformarla. */
    private void acomodar() {
        float ancho = vista.getWidth(), alto = vista.getHeight();
        if (ancho == 0 || alto == 0 || vista.getDisplay() == null) return;
        int giro = vista.getDisplay().getRotation();
        boolean acostada = giro == Surface.ROTATION_90 || giro == Surface.ROTATION_270;
        float cx = ancho / 2, cy = alto / 2;
        Matrix m = new Matrix();
        m.setRectToRect(new RectF(0, 0, ancho, alto), new RectF(cx - ALTO / 2f, cy - ANCHO / 2f, cx + ALTO / 2f, cy + ANCHO / 2f),
                Matrix.ScaleToFit.FILL);
        float escala = acostada ? Math.max(ancho / ANCHO, alto / ALTO) : Math.max(ancho / ALTO, alto / ANCHO);
        m.postScale(escala, escala, cx, cy);
        m.postRotate(acostada ? 90 * (giro - 2) : 90 * giro, cx, cy);
        vista.setTransform(m);
    }

    @Override
    public void onConfigurationChanged(Configuration c) {
        super.onConfigurationChanged(c);
        vista.post(this::acomodar);
    }

    @Override
    public void onSurfaceTextureAvailable(SurfaceTexture s, int ancho, int alto) {
        empezar();
    }

    @Override
    public void onSurfaceTextureSizeChanged(SurfaceTexture s, int ancho, int alto) {
        acomodar();
    }

    @Override
    public boolean onSurfaceTextureDestroyed(SurfaceTexture s) {
        return true;
    }

    @Override
    public void onSurfaceTextureUpdated(SurfaceTexture s) {}

    /** El recuadro del medio, para saber a qué distancia poner el teléfono. */
    private static final class Mira extends View {
        private final Paint trazo = new Paint(Paint.ANTI_ALIAS_FLAG);
        private final float dp = getResources().getDisplayMetrics().density;

        Mira(Activity a) {
            super(a);
            trazo.setStyle(Paint.Style.STROKE);
            trazo.setStrokeWidth(3 * dp);
            trazo.setColor(Color.WHITE);
            setImportantForAccessibility(IMPORTANT_FOR_ACCESSIBILITY_NO);
        }

        @Override
        protected void onDraw(Canvas c) {
            // Acostado, lo de abajo ocupa un tercio del alto.
            float medio = Math.min(240 * dp, Math.min(getWidth() * 0.6f, getHeight() * 0.5f)) / 2;
            float cx = getWidth() / 2f, cy = getHeight() * (getWidth() > getHeight() ? 0.34f : 0.42f);
            c.drawRoundRect(cx - medio, cy - medio, cx + medio, cy + medio, 24 * dp, 24 * dp, trazo);
        }
    }
}
