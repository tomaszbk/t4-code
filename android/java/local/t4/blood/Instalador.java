package local.t4.blood;

import android.app.Activity;
import android.content.ActivityNotFoundException;
import android.content.ContentProvider;
import android.content.ContentValues;
import android.content.Intent;
import android.database.Cursor;
import android.database.MatrixCursor;
import android.net.Uri;
import android.os.ParcelFileDescriptor;
import android.provider.OpenableColumns;
import android.provider.Settings;
import android.widget.Toast;
import java.io.File;
import java.io.FileNotFoundException;

/**
 * Le muestra al sistema el paquete de la versión nueva, ya comprobado por {@code actualizar.blood}. El sistema
 * pregunta, y solo lo acepta si lo firmó la misma llave que a esta.
 */
public class Instalador extends ContentProvider {
    private static final String TIPO = "application/vnd.android.package-archive";

    /** Lo único que se deja leer, y solo a quien se le pase el enlace. */
    private static volatile File apk;

    /** La que espera a que la persona deje instalar desde T4. Solo la toca el hilo de la pantalla. */
    private static File pendiente;

    static void abrir(Activity desde, File nueva) {
        pendiente = null;
        if (nueva == null || !nueva.isFile()) {
            decir(desde, "The downloaded update is missing");
            return;
        }
        try {
            if (!desde.getPackageManager().canRequestPackageInstalls()) {
                desde.startActivityForResult(new Intent(Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES,
                        Uri.parse("package:" + desde.getPackageName())), Actividad.PEDIDO_INSTALAR);
                pendiente = nueva;
                decir(desde, "Allow T4 to install updates");
                return;
            }
            apk = nueva;
            desde.startActivity(new Intent(Intent.ACTION_VIEW)
                    .setDataAndType(Uri.parse("content://local.t4.instalador/" + Uri.encode(nueva.getName())), TIPO)
                    .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION));
        } catch (ActivityNotFoundException e) {
            decir(desde, "This phone cannot install the update");
        } catch (SecurityException e) {
            decir(desde, "Android did not let T4 install the update");
        }
    }

    /**
     * Al volver de los ajustes. Si se dio el permiso, sigue con la instalación; si no, el botón queda para volver a
     * tocarlo. Si Android cerró la app en el medio no hay pendiente: {@code actualizar.blood} encuentra lo bajado.
     */
    static void seguir(Activity desde) {
        File nueva = pendiente;
        pendiente = null;
        if (nueva != null && desde.getPackageManager().canRequestPackageInstalls()) abrir(desde, nueva);
    }

    private static void decir(Activity desde, String que) {
        Toast.makeText(desde, que, Toast.LENGTH_LONG).show();
    }

    @Override
    public boolean onCreate() {
        return true;
    }

    @Override
    public String getType(Uri uri) {
        return TIPO;
    }

    @Override
    public ParcelFileDescriptor openFile(Uri uri, String modo) throws FileNotFoundException {
        File f = apk;
        if (f == null) throw new FileNotFoundException();
        return ParcelFileDescriptor.open(f, ParcelFileDescriptor.MODE_READ_ONLY);
    }

    @Override
    public Cursor query(Uri uri, String[] columnas, String que, String[] con, String orden) {
        File f = apk;
        String[] pide = columnas != null ? columnas : new String[] {OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE};
        Object[] fila = new Object[pide.length];
        for (int i = 0; i < pide.length && f != null; i++) {
            if (pide[i].equals(OpenableColumns.DISPLAY_NAME)) fila[i] = f.getName();
            if (pide[i].equals(OpenableColumns.SIZE)) fila[i] = f.length();
        }
        MatrixCursor out = new MatrixCursor(pide);
        out.addRow(fila);
        return out;
    }

    @Override
    public Uri insert(Uri uri, ContentValues valores) {
        return null;
    }

    @Override
    public int delete(Uri uri, String que, String[] con) {
        return 0;
    }

    @Override
    public int update(Uri uri, ContentValues valores, String que, String[] con) {
        return 0;
    }
}
