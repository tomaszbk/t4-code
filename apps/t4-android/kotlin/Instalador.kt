package local.t4

import android.app.Activity
import android.content.ContentProvider
import android.content.ContentValues
import android.content.Intent
import android.database.Cursor
import android.database.MatrixCursor
import android.net.Uri
import android.os.ParcelFileDescriptor
import android.provider.OpenableColumns
import java.io.File
import java.io.FileNotFoundException

/**
 * Le muestra al sistema el instalador de la versión nueva, ya comprobado por `t4-update`. El sistema
 * pregunta, y solo la acepta si la firmó la misma llave que a esta.
 */
class Instalador : ContentProvider() {
    override fun onCreate() = true

    override fun getType(uri: Uri) = TIPO

    override fun openFile(uri: Uri, modo: String): ParcelFileDescriptor =
        ParcelFileDescriptor.open(apk ?: throw FileNotFoundException(), ParcelFileDescriptor.MODE_READ_ONLY)

    override fun query(uri: Uri, columnas: Array<String>?, que: String?, con: Array<String>?, orden: String?): Cursor {
        val pide = columnas ?: arrayOf(OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE)
        return MatrixCursor(pide).apply {
            addRow(pide.map {
                when (it) {
                    OpenableColumns.DISPLAY_NAME -> apk?.name
                    OpenableColumns.SIZE -> apk?.length()
                    else -> null
                }
            })
        }
    }

    override fun insert(uri: Uri, valores: ContentValues?): Uri? = null
    override fun delete(uri: Uri, que: String?, con: Array<String>?) = 0
    override fun update(uri: Uri, valores: ContentValues?, que: String?, con: Array<String>?) = 0

    companion object {
        private const val TIPO = "application/vnd.android.package-archive"

        /** Lo único que se deja leer, y solo a quien se le pase el enlace. */
        @Volatile private var apk: File? = null

        fun abrir(desde: Activity, nueva: File) {
            apk = nueva
            desde.startActivity(
                Intent(Intent.ACTION_VIEW)
                    .setDataAndType(Uri.parse("content://local.t4.instalador/${nueva.name}"), TIPO)
                    .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION),
            )
        }
    }
}
