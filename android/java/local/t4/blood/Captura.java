package local.t4.blood;

import android.content.ContentProvider;
import android.content.ContentValues;
import android.content.Context;
import android.database.Cursor;
import android.database.MatrixCursor;
import android.net.Uri;
import android.os.ParcelFileDescriptor;
import android.provider.OpenableColumns;
import java.io.File;
import java.io.FileNotFoundException;
import java.io.IOException;
import java.util.UUID;

/** La cámara escribe el original directamente en la caché privada. Solo recibe permiso para esa URI. */
public final class Captura extends ContentProvider {
    static Uri nueva(Context c, boolean video) throws IOException {
        Uri uri = Uri.parse("content://local.t4.captura/" + UUID.randomUUID() + (video ? "/video.mp4" : "/photo.jpg"));
        File f = archivo(c, uri);
        if (!f.getParentFile().mkdirs() || !f.createNewFile()) throw new IOException();
        return uri;
    }

    static File archivo(Context c, Uri uri) {
        String ruta = uri.getPath();
        if (ruta == null || !ruta.matches("/[a-f0-9-]{36}/(video[.]mp4|photo[.]jpg)")) throw new IllegalArgumentException();
        return new File(c.getCacheDir(), "adjuntos" + ruta);
    }

    @Override public boolean onCreate() { return true; }
    @Override public String getType(Uri uri) { return uri.getPath().endsWith(".mp4") ? "video/mp4" : "image/jpeg"; }

    @Override
    public ParcelFileDescriptor openFile(Uri uri, String modo) throws FileNotFoundException {
        File f = archivo(getContext(), uri);
        if (!f.isFile()) throw new FileNotFoundException();
        return ParcelFileDescriptor.open(f, ParcelFileDescriptor.parseMode(modo));
    }

    @Override
    public Cursor query(Uri uri, String[] columnas, String que, String[] con, String orden) {
        File f = archivo(getContext(), uri);
        String[] nombres = columnas != null ? columnas : new String[] {OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE};
        MatrixCursor c = new MatrixCursor(nombres);
        MatrixCursor.RowBuilder fila = c.newRow();
        for (String n : nombres) {
            if (OpenableColumns.DISPLAY_NAME.equals(n)) fila.add(f.getName());
            else if (OpenableColumns.SIZE.equals(n)) fila.add(f.length());
            else fila.add(null);
        }
        return c;
    }

    @Override public Uri insert(Uri uri, ContentValues valores) { throw new UnsupportedOperationException(); }
    @Override public int delete(Uri uri, String que, String[] con) { throw new UnsupportedOperationException(); }
    @Override public int update(Uri uri, ContentValues valores, String que, String[] con) { throw new UnsupportedOperationException(); }
}
