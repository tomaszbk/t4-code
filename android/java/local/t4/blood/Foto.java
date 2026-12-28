package local.t4.blood;

import android.graphics.Bitmap;
import android.graphics.BitmapFactory;
import android.graphics.ImageDecoder;
import java.io.File;
import java.io.FileOutputStream;
import java.io.IOException;

/** Las fotos de la cámara, la galería y el teclado deben llegar como imágenes al agente. */
final class Foto {
    private static final int LADO = 2000;
    static final long MAXIMO = 10L * 1024 * 1024;

    private Foto() {}

    /** Trabaja en la copia privada. Conserva los originales que ya entran, incluida la animación. */
    static File preparar(File archivo) throws IOException {
        BitmapFactory.Options info = new BitmapFactory.Options();
        info.inJustDecodeBounds = true;
        BitmapFactory.decodeFile(archivo.getPath(), info);
        if (info.outWidth <= 0 || info.outHeight <= 0) throw new IOException();
        boolean png = "image/png".equals(info.outMimeType);
        boolean jpeg = "image/jpeg".equals(info.outMimeType);
        boolean cabe = archivo.length() <= MAXIMO;
        if (cabe && ("image/gif".equals(info.outMimeType) || "image/webp".equals(info.outMimeType))) return archivo;
        if (cabe && (png || jpeg) && Math.max(info.outWidth, info.outHeight) <= LADO) return archivo;

        // ImageDecoder aplica el giro EXIF y evita tener dos mapas de bits del tamaño del original.
        Bitmap imagen = ImageDecoder.decodeBitmap(ImageDecoder.createSource(archivo), (decoder, cabecera, fuente) -> {
            decoder.setAllocator(ImageDecoder.ALLOCATOR_SOFTWARE);
            int w = cabecera.getSize().getWidth(), h = cabecera.getSize().getHeight();
            float escala = (float) LADO / Math.max(w, h);
            if (escala < 1) decoder.setTargetSize(Math.max(1, Math.round(w * escala)), Math.max(1, Math.round(h * escala)));
        });
        try {
            File destino = archivo;
            if (!png && !jpeg) {
                String nombre = archivo.getName().replaceFirst("[.][^.]+$", "");
                destino = new File(archivo.getParentFile(), nombre.getBytes(java.nio.charset.StandardCharsets.UTF_8).length > 251
                        ? "photo.jpg" : nombre + ".jpg");
            }
            try {
                guardar(destino, imagen, png);
                // PNG ignora «quality». Una foto con mucho detalle puede seguir superando 10 MiB.
                if (png && destino.length() > MAXIMO) {
                    Bitmap menor = Bitmap.createScaledBitmap(imagen, Math.max(1, imagen.getWidth() * 3 / 4),
                            Math.max(1, imagen.getHeight() * 3 / 4), true);
                    try { guardar(destino, menor, true); }
                    finally { menor.recycle(); }
                }
            } catch (IOException | RuntimeException e) {
                destino.delete();
                throw e;
            }
            if (!destino.equals(archivo)) archivo.delete();
            if (destino.length() == 0 || destino.length() > MAXIMO) {
                destino.delete();
                throw new IOException();
            }
            return destino;
        } finally {
            imagen.recycle();
        }
    }

    private static void guardar(File destino, Bitmap imagen, boolean png) throws IOException {
        try (FileOutputStream salida = new FileOutputStream(destino)) {
            if (!imagen.compress(png ? Bitmap.CompressFormat.PNG : Bitmap.CompressFormat.JPEG, 85, salida)) throw new IOException();
        }
    }
}
