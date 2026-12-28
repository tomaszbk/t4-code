package local.t4.blood;

import com.google.zxing.BarcodeFormat;
import com.google.zxing.BinaryBitmap;
import com.google.zxing.DecodeHintType;
import com.google.zxing.LuminanceSource;
import com.google.zxing.PlanarYUVLuminanceSource;
import com.google.zxing.ReaderException;
import com.google.zxing.common.HybridBinarizer;
import com.google.zxing.qrcode.QRCodeReader;
import java.util.List;
import java.util.Map;
import java.util.regex.Pattern;

/** Busca en una foto en grises el QR de {@code t3 pair}. No usa nada de Android, así se lo prueba en la computadora. */
final class LectorQr {
    /** Otro QR no cuenta: se sigue mirando. El enlace lo revisa entero {@code leer_enlace}, en Blood. */
    private static final Pattern ENLACE = Pattern.compile("(?i)https?://\\S+[#?&]token=\\S+");
    private static final Map<DecodeHintType, Object> COMO =
            Map.of(DecodeHintType.TRY_HARDER, true, DecodeHintType.POSSIBLE_FORMATS, List.of(BarcodeFormat.QR_CODE));

    private final QRCodeReader lector = new QRCodeReader();
    /** En una terminal oscura el código sale al revés, claro sobre negro: se prueba una foto de cada forma. */
    private boolean alReves;

    /** El enlace, o null. {@code renglon} es cuántos bytes hay de un renglón al otro. */
    String leer(byte[] gris, int renglon, int ancho, int alto) {
        // El último renglón puede venir sin el relleno del final.
        if (ancho <= 0 || alto <= 0 || renglon < ancho || gris.length < renglon * (alto - 1) + ancho) return null;
        byte[] justo = gris;
        if (gris.length < renglon * alto) justo = java.util.Arrays.copyOf(gris, renglon * alto);
        LuminanceSource foto = new PlanarYUVLuminanceSource(justo, renglon, alto, 0, 0, ancho, alto, false);
        alReves = !alReves;
        try {
            String dice = lector.decode(new BinaryBitmap(new HybridBinarizer(alReves ? foto.invert() : foto)), COMO).getText().trim();
            return ENLACE.matcher(dice).matches() ? dice : null;
        } catch (ReaderException e) {
            return null;
        } catch (RuntimeException e) {
            // Con una foto movida ZXing a veces se sale de un arreglo: vale por no haber encontrado nada.
            return null;
        } finally {
            lector.reset();
        }
    }
}
