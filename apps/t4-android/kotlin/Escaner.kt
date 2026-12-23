package local.t4

import android.Manifest
import android.app.Activity
import android.content.Intent
import android.content.pm.PackageManager
import android.graphics.Color
import android.graphics.ImageFormat
import android.graphics.Matrix
import android.graphics.SurfaceTexture
import android.hardware.camera2.CameraCaptureSession
import android.hardware.camera2.CameraCharacteristics
import android.hardware.camera2.CameraDevice
import android.hardware.camera2.CameraManager
import android.hardware.camera2.CaptureRequest
import android.media.ImageReader
import android.net.Uri
import android.os.Bundle
import android.os.Handler
import android.os.HandlerThread
import android.view.Gravity
import android.view.Surface
import android.view.TextureView
import android.widget.FrameLayout
import android.widget.TextView

/** La cámara, hasta que ve el QR de una invitación de T3 o de T4. Después vuelve a la ventana con ella. */
class Escaner : Activity(), TextureView.SurfaceTextureListener {
    private lateinit var vista: TextureView
    private lateinit var cartel: TextView
    private var camara: CameraDevice? = null
    private var lector: ImageReader? = null
    private var hilo: HandlerThread? = null
    private var listo = false

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        vista = TextureView(this)
        vista.surfaceTextureListener = this
        cartel = TextView(this).apply {
            text = "Point at the QR code on your computer"
            setTextColor(Color.WHITE)
            textSize = 16f
            gravity = Gravity.CENTER
            setBackgroundColor(Color.argb(160, 0, 0, 0))
            setPadding(48, 48, 48, 160)
        }
        val todo = FrameLayout(this)
        todo.setBackgroundColor(Color.BLACK)
        todo.addView(vista)
        todo.addView(cartel, FrameLayout.LayoutParams(-1, -2, Gravity.BOTTOM))
        setContentView(todo)
        if (!permitida()) requestPermissions(arrayOf(Manifest.permission.CAMERA), 1)
    }

    private fun permitida() = checkSelfPermission(Manifest.permission.CAMERA) == PackageManager.PERMISSION_GRANTED

    override fun onRequestPermissionsResult(codigo: Int, permisos: Array<String>, dados: IntArray) {
        super.onRequestPermissionsResult(codigo, permisos, dados)
        if (permitida()) empezar() else falla("T4 needs the camera to read the code. You can also paste it.")
    }

    override fun onResume() {
        super.onResume()
        empezar()
    }

    override fun onPause() {
        cerrar()
        super.onPause()
    }

    private fun falla(dice: String) = runOnUiThread { cartel.text = dice }

    private fun cerrar() {
        camara?.close()
        camara = null
        lector?.close()
        lector = null
        hilo?.quitSafely()
        hilo = null
    }

    private fun empezar() {
        val pantalla = vista.surfaceTexture
        if (hilo != null || !permitida() || pantalla == null) return
        val camaras = getSystemService(CameraManager::class.java)
        val atras = runCatching {
            camaras.cameraIdList.firstOrNull {
                camaras.getCameraCharacteristics(it).get(CameraCharacteristics.LENS_FACING) ==
                    CameraCharacteristics.LENS_FACING_BACK
            } ?: camaras.cameraIdList.firstOrNull()
        }.getOrNull() ?: return falla("This phone has no camera. Paste the code instead.")
        val aparte = HandlerThread("escaner").also { it.start() }
        hilo = aparte
        val manos = Handler(aparte.looper)
        val fotos = ImageReader.newInstance(ANCHO, ALTO, ImageFormat.YUV_420_888, 2)
        lector = fotos
        fotos.setOnImageAvailableListener({ mirar(it) }, manos)
        pantalla.setDefaultBufferSize(ANCHO, ALTO)
        acomodar()
        try {
            camaras.openCamera(atras, Camara(manos, listOf(Surface(pantalla), fotos.surface)), manos)
        } catch (e: Exception) {
            falla("The camera could not be opened.")
        }
    }

    private inner class Camara(val manos: Handler, val salidas: List<Surface>) : CameraDevice.StateCallback() {
        override fun onOpened(c: CameraDevice) {
            // Se cerró mientras se abría.
            if (hilo == null) return c.close()
            camara = c
            val sesion = object : CameraCaptureSession.StateCallback() {
                override fun onConfigured(s: CameraCaptureSession) {
                    val pedido = c.createCaptureRequest(CameraDevice.TEMPLATE_PREVIEW)
                    salidas.forEach(pedido::addTarget)
                    pedido.set(CaptureRequest.CONTROL_AF_MODE, CaptureRequest.CONTROL_AF_MODE_CONTINUOUS_PICTURE)
                    runCatching { s.setRepeatingRequest(pedido.build(), null, manos) }
                }

                override fun onConfigureFailed(s: CameraCaptureSession) = falla("The camera could not be opened.")
            }
            @Suppress("DEPRECATION")
            runCatching { c.createCaptureSession(salidas, sesion, manos) }
        }

        override fun onDisconnected(c: CameraDevice) = c.close()

        override fun onError(c: CameraDevice, error: Int) {
            c.close()
            falla("The camera could not be opened.")
        }
    }

    private fun mirar(de: ImageReader) {
        val foto = runCatching { de.acquireLatestImage() }.getOrNull() ?: return
        val enlace = foto.use {
            val gris = it.planes[0]
            val bytes = ByteArray(gris.buffer.remaining())
            gris.buffer.get(bytes)
            val salida = ByteArray(1024)
            val largo = leer(bytes, gris.rowStride, it.width, it.height, salida)
            if (largo > 0) String(salida, 0, largo) else null
        } ?: return
        runOnUiThread {
            if (listo || isFinishing) return@runOnUiThread
            listo = true
            val vuelta = Intent(Intent.ACTION_VIEW, Uri.parse(enlace), this, Principal::class.java)
            startActivity(vuelta.addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP))
            finish()
        }
    }

    /** La cámara da una imagen apaisada; se la agranda hasta tapar la pantalla sin deformarla. */
    private fun acomodar() {
        val (ancho, alto) = vista.width.toFloat() to vista.height.toFloat()
        if (ancho == 0f || alto == 0f) return
        val escala = maxOf(ancho / ALTO, alto / ANCHO)
        val m = Matrix()
        m.setScale(ALTO * escala / ancho, ANCHO * escala / alto, ancho / 2, alto / 2)
        vista.setTransform(m)
    }

    override fun onSurfaceTextureAvailable(s: SurfaceTexture, ancho: Int, alto: Int) = empezar()

    override fun onSurfaceTextureSizeChanged(s: SurfaceTexture, ancho: Int, alto: Int) = acomodar()

    override fun onSurfaceTextureDestroyed(s: SurfaceTexture) = true

    override fun onSurfaceTextureUpdated(s: SurfaceTexture) = Unit

    companion object {
        private const val ANCHO = 1280
        private const val ALTO = 720

        /** Busca una invitación en una foto en grises y la deja en `salida`. Devuelve cuánto mide. */
        @JvmStatic
        external fun leer(gris: ByteArray, renglon: Int, ancho: Int, alto: Int, salida: ByteArray): Int
    }
}
