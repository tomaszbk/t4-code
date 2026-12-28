package local.t4.blood;

import android.Manifest;
import android.app.Activity;
import android.content.ActivityNotFoundException;
import android.content.ClipData;
import android.content.Intent;
import android.content.pm.PackageManager;
import android.content.res.ColorStateList;
import android.database.Cursor;
import android.graphics.Rect;
import android.graphics.drawable.Drawable;
import android.graphics.drawable.GradientDrawable;
import android.graphics.drawable.RippleDrawable;
import android.net.Uri;
import android.os.Build;
import android.os.SystemClock;
import android.provider.MediaStore;
import android.provider.OpenableColumns;
import android.view.ContentInfo;
import android.view.Gravity;
import android.view.MotionEvent;
import android.view.View;
import android.view.ViewGroup;
import android.widget.EditText;
import android.widget.LinearLayout;
import android.widget.PopupWindow;
import android.widget.ScrollView;
import android.widget.TextView;
import android.widget.Toast;
import java.io.File;
import java.io.FileOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.List;
import java.util.Locale;
import local.t4.R;
import org.json.JSONArray;
import org.json.JSONException;
import org.json.JSONObject;

/** El mismo menú para el borrador y para una respuesta a una pregunta. */
final class Adjuntos {
    static final int PEDIDO = 1, PERMISO = 5;
    private static final int ACCESO = Intent.FLAG_GRANT_READ_URI_PERMISSION | Intent.FLAG_GRANT_WRITE_URI_PERMISSION;
    private static final long MAXIMO = 50L * 1024 * 1024;
    private final Actividad a;
    private PopupWindow menu;
    private int x, y;
    private long cuando;
    private boolean oscuro, archivos, video, medios, copiando, secreto;
    private int lugares;
    private long maxArchivo;
    private String destino;
    private Uri captura;
    private byte[] pendientes;

    Adjuntos(Actividad a) { this.a = a; }

    void anclar(MotionEvent toque) {
        x = Math.round(toque.getX());
        y = Math.round(toque.getY());
        cuando = toque.getEventTime();
    }

    private int dp(int n) { return Math.round(n * a.getResources().getDisplayMetrics().density); }

    private boolean preparar(String opciones, boolean paraMenu) {
        if (copiando || pendientes != null) {
            decir("Still reading attachments");
            return false;
        }
        try {
            JSONObject json = new JSONObject(opciones);
            lugares = json.getInt("lugares");
            maxArchivo = json.getLong("archivo");
            archivos = maxArchivo > 0;
            oscuro = json.getBoolean("oscuro");
            destino = json.getString("destino");
            secreto = paraMenu && json.optBoolean("secreto", false);
            if (lugares > 0 || secreto) return true;
            decir("Attachment limit reached");
        } catch (JSONException e) {
            decir("Could not open attachments");
        }
        return false;
    }

    void abrir(String opciones) {
        if (preparar(opciones, true)) mostrar(false);
    }

    void editor(EditText campo, String opciones) {
        if (opciones.isEmpty()) {
            campo.setOnReceiveContentListener(null, null);
            return;
        }
        campo.setOnReceiveContentListener(new String[] {"image/*"}, (vista, contenido) -> {
            ClipData clip = contenido.getClip();
            if (!campo.hasFocus() || !clip.getDescription().hasMimeType("image/*")) return contenido;
            for (int i = 0; i < clip.getItemCount(); i++) {
                Uri uri = clip.getItemAt(i).getUri();
                if (uri == null || !"content".equals(uri.getScheme())) return contenido;
            }
            if (preparar(opciones, false)) {
                medios = true;
                copiar(seleccion(clip), contenido);
            }
            return null;
        });
    }

    void cerrar() {
        if (menu != null) menu.dismiss();
        menu = null;
    }

    private void mostrar(boolean camara) {
        cerrar();
        View raiz = a.getWindow().getDecorView();
        Rect area = new Rect();
        raiz.getWindowVisibleDisplayFrame(area);
        int[] origen = new int[2];
        raiz.getLocationOnScreen(origen);
        area.offset(-origen[0], -origen[1]);
        area.inset(dp(8), dp(8));
        if (area.isEmpty()) return;
        LinearLayout lista = new LinearLayout(a);
        lista.setOrientation(LinearLayout.VERTICAL);
        lista.setPadding(0, dp(7), 0, dp(7));
        if (camara) {
            opcion(lista, "Take Photo", R.drawable.camara, () -> tomar(false));
            opcion(lista, "Record Video", R.drawable.video, () -> tomar(true));
        } else if (lugares > 0) {
            opcion(lista, archivos ? "Take Photo or Video" : "Take Photo", R.drawable.camara, () -> {
                if (archivos) mostrar(true);
                else tomar(false);
            });
            opcion(lista, "Photo Library", R.drawable.galeria, this::galeria);
            if (archivos) opcion(lista, "Choose Files", R.drawable.carpeta, () -> documentos(false));
        }
        if (!camara && secreto) {
            String para = destino;
            opcion(lista, "Add Secret", R.drawable.candado,
                    () -> a.avisar(Actividad.SECRETO_ADJUNTO, para.getBytes(StandardCharsets.UTF_8)));
        }
        // Apaisado, el teclado puede dejar lugar para un solo renglón.
        int filas = lista.getChildCount();
        boolean horizontal = area.height() < dp(14 + 48 * filas) && area.width() >= dp(190 * filas);
        if (horizontal) {
            lista.setOrientation(LinearLayout.HORIZONTAL);
            lista.setPadding(0, dp(3), 0, dp(3));
            for (int i = 0; i < filas; i++) {
                float peso = filas == 3 && i == 0 ? 1.35f : 1;
                lista.getChildAt(i).setLayoutParams(new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, peso));
            }
        }
        int ancho = Math.min(dp(horizontal ? 220 * filas : 250), area.width());
        lista.measure(View.MeasureSpec.makeMeasureSpec(ancho, View.MeasureSpec.EXACTLY), View.MeasureSpec.UNSPECIFIED);
        int alto = Math.min(lista.getMeasuredHeight(), area.height());
        if (!camara && SystemClock.uptimeMillis() - cuando > 800) {
            x = area.left + dp(22);
            y = area.bottom - dp(22);
        }
        int izquierda = Math.max(area.left, Math.min(x - dp(22), area.right - ancho));
        int arriba = y - dp(26) - alto;
        if (arriba < area.top) arriba = Math.max(area.top, Math.min(y + dp(26), area.bottom - alto));
        GradientDrawable fondo = new GradientDrawable();
        fondo.setColor(oscuro ? 0xff292b31 : 0xffffffff);
        fondo.setCornerRadius(dp(4));
        ScrollView desplazable = new ScrollView(a);
        desplazable.addView(lista);
        menu = new PopupWindow(desplazable, ancho, alto, true);
        menu.setBackgroundDrawable(fondo);
        menu.setOutsideTouchable(true);
        menu.setElevation(dp(8));
        menu.setInputMethodMode(PopupWindow.INPUT_METHOD_NOT_NEEDED);
        menu.showAtLocation(raiz, Gravity.TOP | Gravity.LEFT, izquierda, arriba);
    }

    private void opcion(LinearLayout lista, String titulo, int recurso, Runnable accion) {
        TextView fila = new TextView(a);
        fila.setText(titulo);
        fila.setTextSize(16);
        fila.setTextColor(oscuro ? 0xfff2f2f4 : 0xff1c1c20);
        fila.setGravity(Gravity.CENTER_VERTICAL);
        fila.setPadding(dp(16), 0, dp(12), 0);
        fila.setMinHeight(dp(48));
        Drawable icono = a.getDrawable(recurso).mutate();
        icono.setTint(oscuro ? 0xffd4d5da : 0xff484950);
        fila.setCompoundDrawablesRelativeWithIntrinsicBounds(icono, null, null, null);
        fila.setCompoundDrawablePadding(dp(16));
        fila.setBackground(new RippleDrawable(ColorStateList.valueOf(oscuro ? 0x30ffffff : 0x20000000), null, null));
        fila.setFocusable(true);
        fila.setOnClickListener(v -> { cerrar(); accion.run(); });
        lista.addView(fila, ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
    }

    private void galeria() {
        medios = true;
        if (Build.VERSION.SDK_INT >= 33) {
            Intent i = new Intent(MediaStore.ACTION_PICK_IMAGES);
            int max = Math.min(lugares, MediaStore.getPickImagesMaxLimit());
            // Con un solo lugar Android exige omitir EXTRA_PICK_IMAGES_MAX.
            if (max > 1) i.putExtra(MediaStore.EXTRA_PICK_IMAGES_MAX, max);
            if (!archivos) i.setType("image/*");
            try {
                a.startActivityForResult(i, PEDIDO);
                return;
            } catch (ActivityNotFoundException | SecurityException e) {
                // También funciona en equipos sin el selector de fotos.
            }
        }
        documentos(true);
    }

    private void documentos(boolean medios) {
        this.medios = medios;
        Intent i = new Intent(Intent.ACTION_OPEN_DOCUMENT).addCategory(Intent.CATEGORY_OPENABLE)
                .setType("*/*").putExtra(Intent.EXTRA_ALLOW_MULTIPLE, lugares > 1);
        if (medios) {
            if (archivos) i.putExtra(Intent.EXTRA_MIME_TYPES, new String[] {"image/*", "video/*"});
            else i.setType("image/*");
        }
        try {
            a.startActivityForResult(i, PEDIDO);
        } catch (ActivityNotFoundException | SecurityException e) {
            decir("No app can pick files");
        }
    }

    private void tomar(boolean video) {
        medios = true;
        this.video = video;
        // T4 declara CAMERA para el QR. Android también exige el permiso para lanzar la cámara externa.
        if (a.checkSelfPermission(Manifest.permission.CAMERA) != PackageManager.PERMISSION_GRANTED) {
            a.requestPermissions(new String[] {Manifest.permission.CAMERA}, PERMISO);
        } else permiso(true);
    }

    void permiso(boolean concedido) {
        if (!concedido) {
            decir("Allow camera access to take a photo or video");
            return;
        }
        try {
            captura = Captura.nueva(a, video);
            Intent i = new Intent(video ? MediaStore.ACTION_VIDEO_CAPTURE : MediaStore.ACTION_IMAGE_CAPTURE);
            i.setClipData(ClipData.newRawUri("T4", captura));
            i.putExtra(MediaStore.EXTRA_OUTPUT, captura).addFlags(ACCESO);
            if (video) i.putExtra(MediaStore.EXTRA_SIZE_LIMIT, maxArchivo);
            a.startActivityForResult(i, PEDIDO);
        } catch (ActivityNotFoundException | SecurityException | IOException e) {
            terminarCaptura(false);
            decir("Could not open the camera");
        }
    }

    private boolean terminarCaptura(boolean aceptar) {
        if (captura == null) return false;
        File f = Captura.archivo(a, captura);
        a.revokeUriPermission(captura, ACCESO);
        captura = null;
        if (aceptar && f.length() > 0 && f.length() <= MAXIMO) {
            empezar();
            new Thread(() -> {
                JSONArray rutas = new JSONArray();
                agregar(rutas, f, video ? "video/mp4" : "image/jpeg", false);
                a.runOnUiThread(() -> listo(rutas));
            }, "captura").start();
            return true;
        }
        boolean grande = f.length() > MAXIMO;
        f.delete();
        f.getParentFile().delete();
        if (grande && aceptar) decir("Attachment is over 50 MB");
        return grande;
    }

    void resultado(int resultado, Intent datos) {
        boolean aceptar = resultado == Activity.RESULT_OK;
        // Si Android tuvo que recrear la actividad ya no sabemos en qué hilo se abrió el selector.
        if (aceptar && destino == null) {
            decir("Choose the attachment again");
            return;
        }
        // Algunas cámaras de video devuelven su propia URI en vez de escribir EXTRA_OUTPUT.
        if (terminarCaptura(aceptar) || !aceptar) return;
        ClipData varios = datos == null ? null : datos.getClipData();
        List<Uri> elegidos = varios == null ? new ArrayList<>() : seleccion(varios);
        if (elegidos.isEmpty() && datos != null && datos.getData() != null) elegidos.add(datos.getData());
        if (elegidos.isEmpty()) {
            decir("Could not read attachment");
            return;
        }
        copiar(elegidos, null);
    }

    private List<Uri> seleccion(ClipData varios) {
        List<Uri> elegidos = new ArrayList<>();
        if (varios.getItemCount() > lugares) decir("Only " + lugares + " more attachments fit");
        for (int i = 0; i < Math.min(varios.getItemCount(), lugares); i++) elegidos.add(varios.getItemAt(i).getUri());
        return elegidos;
    }

    private void empezar() {
        copiando = true;
        a.avisar(Actividad.COPIANDO, destino.getBytes(StandardCharsets.UTF_8));
    }

    private void copiar(List<Uri> elegidos, ContentInfo pegado) {
        empezar();
        new Thread(() -> {
            JSONArray rutas = leer(elegidos, pegado != null);
            // El permiso temporal del teclado vive mientras viva el ContentInfo.
            java.lang.ref.Reference.reachabilityFence(pegado);
            a.runOnUiThread(() -> listo(rutas));
        }, "copiar").start();
    }

    private JSONArray leer(List<Uri> elegidos, boolean pegado) {
        File base = new File(a.getCacheDir(), "adjuntos");
        JSONArray rutas = new JSONArray();
        byte[] bloque = new byte[65536];
        for (Uri uri : elegidos) {
            if (uri == null || !"content".equals(uri.getScheme())) {
                a.runOnUiThread(() -> decir("Could not read attachment"));
                continue;
            }
            File carpeta = new File(base, Long.toString(System.nanoTime()));
            File copia = new File(carpeta, nombre(uri));
            try {
                if (!carpeta.mkdirs()) throw new IOException();
                try (InputStream de = a.getContentResolver().openInputStream(uri); FileOutputStream a = new FileOutputStream(copia)) {
                    if (de == null) throw new IOException();
                    long total = 0;
                    for (int n; (n = de.read(bloque)) != -1;) {
                        total += n;
                        if (total > MAXIMO) throw new IOException("50 MB");
                        a.write(bloque, 0, n);
                    }
                    if (total == 0) throw new IOException();
                }
                String tipo = null;
                try { tipo = a.getContentResolver().getType(uri); } catch (RuntimeException ignored) {}
                agregar(rutas, copia, tipo, pegado);
            } catch (IOException | RuntimeException e) {
                copia.delete();
                carpeta.delete();
                a.runOnUiThread(() -> decir("50 MB".equals(e.getMessage()) ? "Attachment is over 50 MB" : "Could not read " + copia.getName()));
            }
        }
        return rutas;
    }

    private void agregar(JSONArray rutas, File archivo, String sugerido, boolean pegado) {
        String tipo = sugerido == null ? "" : sugerido.toLowerCase(Locale.ROOT);
        if (!tipo.matches("[a-z0-9!#$&^_.+-]+/[a-z0-9!#$&^_.+-]+")) tipo = "";
        if (tipo.isEmpty() || tipo.equals("application/octet-stream")) {
            String nombre = archivo.getName();
            int punto = nombre.lastIndexOf('.');
            if (punto >= 0) {
                String extension = nombre.substring(punto + 1).toLowerCase(Locale.ROOT);
                String detectado = android.webkit.MimeTypeMap.getSingleton().getMimeTypeFromExtension(extension);
                if (detectado != null) tipo = detectado;
            }
        }
        File finalizado = archivo;
        try {
            boolean foto = medios && (pegado || !archivos || !tipo.startsWith("video/"));
            boolean imagen = tipo.equals("image/png") || tipo.equals("image/jpeg");
            if (foto || (imagen && archivo.length() <= Foto.MAXIMO)) {
                finalizado = Foto.preparar(archivo);
                // Blood determina el tipo de la imagen final por su encabezado.
                tipo = "";
            }
            rutas.put(new JSONObject().put("ruta", finalizado.getPath()).put("mime", tipo));
        } catch (IOException | JSONException | RuntimeException e) {
            finalizado.delete();
            archivo.getParentFile().delete();
            a.runOnUiThread(() -> decir("Could not read " + archivo.getName()));
        }
    }

    private void listo(JSONArray rutas) {
        copiando = false;
        pendientes = rutas.toString().getBytes(StandardCharsets.UTF_8);
        entregar();
    }

    // El resultado de la cámara puede llegar antes de onStart. Primero tiene que reanudarse la conexión.
    void entregar() {
        if (pendientes == null || !Actividad.a_la_vista || a.isDestroyed()) return;
        a.avisar(Actividad.ELEGIDOS, pendientes);
        pendientes = null;
    }

    private void decir(String texto) { Toast.makeText(a, texto, Toast.LENGTH_SHORT).show(); }

    private String nombre(Uri uri) {
        String n = null;
        try (Cursor c = a.getContentResolver().query(uri, new String[] {OpenableColumns.DISPLAY_NAME}, null, null, null)) {
            if (c != null && c.moveToFirst()) n = c.getString(0);
        } catch (RuntimeException e) {
            // Sin nombre se puede mandar igual.
        }
        n = n == null ? "" : n.replaceAll("[/\\\\\\p{Cntrl}]", "_");
        if (n.trim().isEmpty() || n.equals(".") || n.equals("..")) return "file";
        // Los proveedores de nube pueden dar nombres más largos que un componente local.
        if (n.getBytes(StandardCharsets.UTF_8).length > 255) {
            int inicio = n.length(), bytes = 0;
            while (inicio > 0) {
                int anterior = n.offsetByCodePoints(inicio, -1);
                bytes += n.substring(anterior, inicio).getBytes(StandardCharsets.UTF_8).length;
                if (bytes > 255) break;
                inicio = anterior;
            }
            n = n.substring(inicio);
        }
        return n;
    }
}
