package local.t4.blood;

import android.Manifest;
import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.PendingIntent;
import android.content.ActivityNotFoundException;
import android.content.Context;
import android.content.Intent;
import android.content.SharedPreferences;
import android.content.pm.PackageManager;
import android.os.Build;
import android.provider.Settings;
import android.widget.Toast;
import java.nio.charset.StandardCharsets;
import local.t4.Principal;
import local.t4.R;
import org.bloodlang.ui.BloodView;
import org.json.JSONException;
import org.json.JSONObject;

/** Alertas locales de la conexión de T4. Espera usa su propio canal y el id 1. */
final class Avisos {
    static final int AVISO = 40, AJUSTES = 41, ATRAS = 42;
    private static final int ID = 2;
    private static final String CANAL_VIEJO = "hilos", CANAL_FIN = "hilos_fin", CANAL_ATENCION = "hilos_atencion",
            ABRIR = "local.t4.ABRIR_AVISO";
    private final Actividad actividad;
    private final NotificationManager sistema;
    private final SharedPreferences memoria;
    private final RegistroAvisos registro;

    Avisos(Actividad a) {
        actividad = a;
        sistema = a.getSystemService(NotificationManager.class);
        memoria = a.getSharedPreferences("avisos-de-hilos", Context.MODE_PRIVATE);
        registro = new RegistroAvisos(memoria.getString("registro", ""));
    }

    private void guardar() { memoria.edit().putString("registro", registro.guardar()).apply(); }

    private void canal() {
        sistema.deleteNotificationChannel(CANAL_VIEJO);
        NotificationChannel fin = new NotificationChannel(CANAL_FIN, "Thread completed", NotificationManager.IMPORTANCE_DEFAULT);
        fin.enableVibration(false);
        fin.setSound(null, null);
        sistema.createNotificationChannel(fin);
        NotificationChannel atencion = new NotificationChannel(CANAL_ATENCION, "Needs attention", NotificationManager.IMPORTANCE_HIGH);
        sistema.createNotificationChannel(atencion);
    }

    private static String canalDe(String tipo) {
        return "fin".equals(tipo) ? CANAL_FIN : CANAL_ATENCION;
    }

    private boolean habilitados() {
        return (Build.VERSION.SDK_INT < 33 || actividad.checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS)
                == PackageManager.PERMISSION_GRANTED) && sistema.areNotificationsEnabled();
    }

    /** Verdadero solo si la persona quiere avisos de hilos: sin ellos no hace falta mantener Espera en segundo plano. */
    boolean canalActivo() {
        if (!habilitados()) return false;
        NotificationChannel fin = sistema.getNotificationChannel(CANAL_FIN);
        NotificationChannel atencion = sistema.getNotificationChannel(CANAL_ATENCION);
        boolean finActivo = fin == null || fin.getImportance() != NotificationManager.IMPORTANCE_NONE;
        boolean atencionActiva = atencion == null || atencion.getImportance() != NotificationManager.IMPORTANCE_NONE;
        return finActivo || atencionActiva;
    }

    /** Solo por el botón Manage. Abre los canales de la app para silenciar o ajustar cada categoría. */
    void ajustar() {
        try {
            canal();
            Intent elegir = new Intent(Settings.ACTION_APP_NOTIFICATION_SETTINGS);
            elegir.putExtra(Settings.EXTRA_APP_PACKAGE, actividad.getPackageName());
            actividad.startActivity(elegir);
        } catch (ActivityNotFoundException | SecurityException e) {
            Toast.makeText(actividad, "Open Notifications in Android settings", Toast.LENGTH_SHORT).show();
        }
    }

    private static String titulo(String tipo) {
        return switch (tipo) {
            case "pregunta", "accion" -> "Input needed";
            case "permiso" -> "Approval needed";
            case "fallo" -> "Thread failed";
            case "fin" -> "Thread completed";
            default -> "";
        };
    }

    private void cancelar(String grupo) { sistema.cancel(grupo, ID); }

    void recibir(byte[] datos) {
        try {
            JSONObject aviso = new JSONObject(new String(datos, StandardCharsets.UTF_8));
            String servidor = aviso.getString("servidor"), hilo = aviso.getString("hilo"), tipo = aviso.getString("tipo");
            if (servidor.isEmpty()) return;
            String grupo = RegistroAvisos.grupo(servidor, hilo);
            if ("retirar".equals(tipo)) {
                if (registro.retirar(grupo, this::cancelar)) guardar();
                return;
            }
            if (hilo.isEmpty() || titulo(tipo).isEmpty()) return;
            String canalId = canalDe(tipo);
            boolean permitido = habilitados();
            if (permitido) {
                canal();
                NotificationChannel canal = sistema.getNotificationChannel(canalId);
                permitido = canal != null && canal.getImportance() != NotificationManager.IMPORTANCE_NONE;
            }
            String destino = new JSONObject().put("servidor", servidor).put("hilo", hilo).toString();
            String id = registro.preparar(grupo, tipo, aviso.getString("evento"), destino,
                    aviso.getBoolean("visible"), permitido, this::cancelar);
            guardar();
            if (id == null) return;
            Intent abrir = new Intent(actividad, Principal.class).setAction(ABRIR).setIdentifier(id);
            PendingIntent toque = PendingIntent.getActivity(actividad, 0, abrir,
                    PendingIntent.FLAG_IMMUTABLE | PendingIntent.FLAG_ONE_SHOT);
            Notification alerta = new Notification.Builder(actividad, canalId)
                    .setSmallIcon(R.drawable.aviso)
                    .setContentTitle(titulo(tipo))
                    .setContentText(aviso.getString("titulo"))
                    .setVisibility(Notification.VISIBILITY_PRIVATE)
                    .setContentIntent(toque)
                    .setAutoCancel(true)
                    .build();
            sistema.notify(grupo, ID, alerta);
        } catch (JSONException | SecurityException ignorado) {
            // Un permiso puede revocarse entre la consulta y notify. Nunca pedirlo desde un evento.
        }
    }

    /** Principal es pública. Solo vale el identificador que emitimos, sin aceptar datos del remitente.
     * En frío BloodView recién acepta eventos al adjuntarse a la ventana. */
    void entregar(BloodView vista, Intent intento) {
        if (intento == null || !ABRIR.equals(intento.getAction())) return;
        String id = intento.getIdentifier();
        String destino = registro.destino(id);
        if (destino == null || !vista.postEvent(AVISO, destino.getBytes(StandardCharsets.UTF_8))) return;
        registro.consumido(id);
        guardar();
    }
}
