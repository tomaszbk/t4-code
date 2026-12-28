package local.t4.blood;

/** Una sesión por vez. Solo viajan su identificador y el resultado, nunca el destino ni el audio. */
abstract class Dictado {
    static final int EVENTO = 50, PERMISO = 6;
    static final String SIN_SERVICIO = "On-device speech recognition is unavailable. Check your Android speech services and offline language pack.";
    static final String SIN_PERMISO = "Allow microphone access in Android settings to dictate on this device.";
    private String actual, esperandoPermiso;
    private boolean terminando;

    abstract boolean disponible();
    abstract boolean autorizado();
    abstract void pedirPermiso();
    abstract void escuchar(String id);
    abstract void detener(String id);
    abstract void soltar(boolean cancelar);
    abstract void avisar(String id, String tipo, String texto);

    final boolean vigente(String id) {
        return id != null && id.equals(actual);
    }

    final void pedido(String orden) {
        int corte = orden.indexOf('\n');
        if (corte < 1 || corte == orden.length() - 1) return;
        String id = orden.substring(corte + 1);
        switch (orden.substring(0, corte)) {
            case "iniciar" -> {
                if (vigente(id)) return;
                cancelar();
                actual = id;
                terminando = false;
                try {
                    // Sin servicio local ni siquiera se pide el micrófono.
                    if (!disponible()) fallo(id, SIN_SERVICIO);
                    else if (autorizado()) escuchar(id);
                    else if (esperandoPermiso != null) fallo(id, SIN_PERMISO);
                    else {
                        esperandoPermiso = id;
                        pedirPermiso();
                    }
                } catch (RuntimeException e) {
                    if (id.equals(esperandoPermiso)) esperandoPermiso = null;
                    fallo(id, e instanceof SecurityException ? SIN_PERMISO : SIN_SERVICIO);
                }
            }
            case "cancelar" -> { if (vigente(id)) cancelar(); }
            case "detener" -> {
                if (!vigente(id) || terminando || id.equals(esperandoPermiso)) return;
                silencio(id);
                try {
                    detener(id);
                } catch (RuntimeException e) {
                    fallo(id, "Could not finish on-device dictation.");
                }
            }
        }
    }

    final void permiso(boolean concedido) {
        String id = esperandoPermiso;
        esperandoPermiso = null;
        if (!vigente(id)) return;
        try {
            if (!concedido || !autorizado()) fallo(id, SIN_PERMISO);
            else if (!disponible()) fallo(id, SIN_SERVICIO);
            else escuchar(id);
        } catch (RuntimeException e) {
            fallo(id, e instanceof SecurityException ? SIN_PERMISO : SIN_SERVICIO);
        }
    }

    final boolean listo(String id) {
        if (!vigente(id) || terminando) return false;
        avisar(id, "escuchando", "");
        return true;
    }

    /** Cuánto se oye, de 0 a 16. */
    final void nivel(String id, float decibeles) {
        if (!vigente(id) || terminando) return;
        avisar(id, "nivel", Integer.toString(Math.max(0, Math.min(16, Math.round((decibeles + 2) * 4 / 3)))));
    }

    final void silencio(String id) {
        if (!vigente(id) || terminando) return;
        terminando = true;
        avisar(id, "terminando", "");
    }

    /** Sin texto es que no se oyó nada, que no es un fallo. */
    final void resultado(String id, String texto) {
        terminar(id, "texto", texto == null ? "" : texto);
    }

    final void fallo(String id, String mensaje) {
        terminar(id, "error", mensaje);
    }

    final void cancelar() {
        terminar(actual, "cancelado", "");
    }

    private void terminar(String id, String tipo, String texto) {
        if (!vigente(id)) return;
        // cancel() y destroy() también pueden provocar callbacks del servicio.
        actual = null;
        soltar(!tipo.equals("texto"));
        avisar(id, tipo, texto);
    }
}
