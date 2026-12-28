package local.t4.blood;

import java.nio.charset.StandardCharsets;
import java.security.MessageDigest;
import java.security.NoSuchAlgorithmException;
import java.util.Base64;
import java.util.LinkedHashMap;
import java.util.LinkedHashSet;
import java.util.UUID;
import java.util.function.Consumer;

/** Dos listas acotadas. Consumir un toque no hace que vuelva a sonar un evento repetido. */
final class RegistroAvisos {
    private static final int LIMITE = 64;
    private final LinkedHashSet<String> vistos = new LinkedHashSet<>();
    private final LinkedHashMap<String, String> toques = new LinkedHashMap<>();

    // La primera línea tiene las huellas. Cada una de las siguientes tiene el identificador
    // opaco del Intent, un tabulador y un objeto JSON compacto (sin saltos ni tabuladores literales).
    RegistroAvisos(String guardado) {
        String[] lineas = guardado.split("\n");
        if (lineas.length == 0) return;
        for (String id : lineas[0].split(",")) if (!id.isEmpty()) vistos.add(id);
        for (int i = 1; i < lineas.length; i++) {
            int separa = lineas[i].indexOf('\t');
            if (separa > 0) toques.put(lineas[i].substring(0, separa), lineas[i].substring(separa + 1));
        }
    }

    String guardar() {
        StringBuilder datos = new StringBuilder(String.join(",", vistos));
        toques.forEach((id, destino) -> datos.append('\n').append(id).append('\t').append(destino));
        return datos.toString();
    }

    // Cada parte se codifica por separado. Dos equipos pueden tener el mismo hilo, y los ids
    // pueden contener separadores o colisionar en String.hashCode().
    private static String huella(String dato) {
        try {
            byte[] bytes = MessageDigest.getInstance("SHA-256").digest(dato.getBytes(StandardCharsets.UTF_8));
            return Base64.getUrlEncoder().withoutPadding().encodeToString(bytes);
        } catch (NoSuchAlgorithmException imposible) {
            throw new AssertionError(imposible);
        }
    }

    static String grupo(String servidor, String hilo) {
        return huella(servidor) + "." + (hilo.isEmpty() ? "" : huella(hilo) + ".");
    }

    static String grupoDeToque(String id) { return id.substring(0, id.lastIndexOf('.') + 1); }

    /** Un hilo vacío retira todos los avisos de un equipo que se desvinculó. */
    boolean retirar(String grupo, Consumer<String> cancelar) {
        return toques.keySet().removeIf(id -> {
            if (!id.startsWith(grupo)) return false;
            cancelar.accept(grupoDeToque(id));
            return true;
        });
    }

    /** Se recuerdan también los que se vieron en el chat o llegaron con el permiso denegado. */
    String preparar(String grupo, String tipo, String evento, String destino, boolean visible,
            boolean permitido, Consumer<String> cancelar) {
        if (!vistos.add(huella(grupo + tipo + "." + evento))) return null;
        if (vistos.size() > LIMITE) vistos.remove(vistos.iterator().next());
        if (visible || !permitido) {
            retirar(grupo, cancelar);
            return null;
        }
        // notify con el mismo grupo reemplaza el aviso sin retirar el del servicio.
        toques.keySet().removeIf(id -> id.startsWith(grupo));
        if (toques.size() >= LIMITE) retirar(grupoDeToque(toques.keySet().iterator().next()), cancelar);
        String id = grupo + UUID.randomUUID();
        toques.put(id, destino);
        return id;
    }

    String destino(String id) { return toques.get(id); }

    void consumido(String id) { toques.remove(id); }
}
