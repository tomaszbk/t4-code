package local.t4.blood;

import com.google.zxing.BarcodeFormat;
import com.google.zxing.EncodeHintType;
import com.google.zxing.common.BitMatrix;
import com.google.zxing.qrcode.QRCodeWriter;
import java.util.Map;
import java.util.Random;

/** Fotos inventadas de lo que ve la cámara. La corre {@code tools/android.sh}, en la computadora. */
final class LectorQrPrueba {
    private static final int ANCHO = 1280, ALTO = 720;
    private static final String ENLACE = "http://100.101.102.103:3773/pair#token=Zk3v-9QhT_x7mWb2RrYc8LpN";

    /** Una foto apaisada con el QR girado, de {@code lado} píxeles, con ruido y luz despareja. */
    private static byte[] foto(String dice, int lado, double grados, boolean alReves, int renglon) throws Exception {
        BitMatrix qr = new QRCodeWriter().encode(dice, BarcodeFormat.QR_CODE, 0, 0, Map.of(EncodeHintType.MARGIN, 2));
        byte[] f = new byte[renglon * (ALTO - 1) + ANCHO];
        Random azar = new Random(7);
        double c = Math.cos(Math.toRadians(grados)), s = Math.sin(Math.toRadians(grados));
        for (int y = 0; y < ALTO; y++) {
            for (int x = 0; x < ANCHO; x++) {
                double dx = x - ANCHO / 2.0, dy = y - ALTO / 2.0;
                int u = (int) Math.floor(((dx * c + dy * s) / lado + 0.5) * qr.getWidth());
                int v = (int) Math.floor(((dy * c - dx * s) / lado + 0.5) * qr.getHeight());
                boolean adentro = u >= 0 && v >= 0 && u < qr.getWidth() && v < qr.getHeight();
                boolean negro = adentro ? qr.get(u, v) != alReves : alReves;
                double luz = (negro ? 40 : 200) * (0.75 + 0.25 * x / ANCHO) + azar.nextGaussian() * 8;
                f[y * renglon + x] = (byte) Math.max(0, Math.min(255, (int) luz));
            }
        }
        return f;
    }

    private static void espera(String caso, String quiere, byte[] f, int renglon) {
        LectorQr lector = new LectorQr();
        String dice = lector.leer(f, renglon, ANCHO, ALTO);
        // Las fotos se miran de a una por forma: con dos alcanza.
        if (dice == null) dice = lector.leer(f, renglon, ANCHO, ALTO);
        if (quiere == null ? dice != null : !quiere.equals(dice)) throw new AssertionError(caso + ": " + dice);
    }

    public static void main(String[] nada) throws Exception {
        // El teléfono parado ve la pantalla girada un cuarto; y nunca se lo apunta derecho del todo.
        for (double g : new double[] {0, 90, 180, 270, 12, 101}) espera("girado " + g, ENLACE, foto(ENLACE, 420, g, false, ANCHO), ANCHO);
        espera("lejos", ENLACE, foto(ENLACE, 170, 93, false, ANCHO), ANCHO);
        espera("terminal oscura", ENLACE, foto(ENLACE, 420, 90, true, ANCHO), ANCHO);
        espera("con relleno", ENLACE, foto(ENLACE, 420, 90, false, 1344), 1344);
        String web = "https://app.t3.codes/pair?host=https%3A%2F%2Fpc.tail.ts.net#token=ABC123";
        espera("el de la web", web, foto(web, 420, 90, false, ANCHO), ANCHO);
        espera("otro QR", null, foto("https://example.com/menu", 420, 0, false, ANCHO), ANCHO);
        espera("wifi", null, foto("WIFI:S:casa;T:WPA;P:token=x;;", 420, 0, false, ANCHO), ANCHO);
        espera("nada", null, new byte[ANCHO * ALTO], ANCHO);
        espera("foto cortada", null, new byte[100], ANCHO);
        System.out.println("LectorQr: ok");
    }
}
