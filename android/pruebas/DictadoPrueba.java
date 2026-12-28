package local.t4.blood;

import java.util.ArrayList;
import java.util.List;

/** Reconocedor y permiso simulados, sin SDK, red, dispositivo ni micrófono. */
public final class DictadoPrueba extends Dictado {
    private boolean hayServicio, hayPermiso, fallaAlIniciar;
    private int permisos, grabaciones, paradas, liberaciones;
    private String grabando;
    private final List<String> eventos = new ArrayList<>();

    private static void exige(boolean bien) {
        if (!bien) throw new AssertionError();
    }

    @Override boolean disponible() { return hayServicio; }
    @Override boolean autorizado() { return hayPermiso; }
    @Override void pedirPermiso() { permisos++; }
    @Override void escuchar(String id) {
        exige(hayServicio && hayPermiso && grabando == null);
        grabando = id;
        grabaciones++;
        if (fallaAlIniciar) throw new UnsupportedOperationException();
    }
    @Override void detener(String id) {
        exige(id.equals(grabando));
        paradas++;
    }
    @Override void soltar(boolean cancelar) {
        if (grabando == null) return;
        liberaciones++;
        String id = grabando;
        grabando = null;
        // Algunos servicios avisan del error al cancelar.
        if (cancelar) fallo(id, "callback durante cancelación");
    }
    @Override void avisar(String id, String tipo, String texto) {
        eventos.add(id + "/" + tipo + "/" + texto);
    }

    private void probar() {
        pedido("iniciar\na");
        exige(eventos.equals(List.of("a/error/" + SIN_SERVICIO)) && permisos == 0);
        hayServicio = true;
        pedido("iniciar\nb");
        exige(permisos == 1 && grabaciones == 0);
        permiso(false);
        exige(eventos.get(1).equals("b/error/" + SIN_PERMISO) && grabaciones == 0);
        pedido("iniciar\nc");
        cancelar();
        hayPermiso = true;
        permiso(true);
        exige(grabaciones == 0 && eventos.get(2).equals("c/cancelado/"));

        eventos.clear();
        hayPermiso = false;
        pedido("iniciar\nd");
        hayPermiso = true;
        permiso(true);
        listo("d");
        pedido("detener\nd");
        pedido("detener\nd");
        exige(paradas == 1 && grabaciones == 1 && liberaciones == 0);
        resultado("d", "línea 1\nlínea 2");
        resultado("d", "duplicado");
        exige(eventos.equals(List.of("d/escuchando/", "d/terminando/", "d/texto/línea 1\nlínea 2")));
        exige(liberaciones == 1 && grabando == null);

        eventos.clear();
        pedido("iniciar\ne");
        pedido("cancelar\ne");
        pedido("iniciar\nf");
        resultado("e", "tarde");
        fallo("e", "tarde");
        pedido("cancelar\ne");
        pedido("detener\ne");
        exige(vigente("f") && !listo("e") && paradas == 1);
        silencio("f");
        resultado("f", "   ");
        exige(eventos.equals(List.of("e/cancelado/", "f/terminando/", "f/texto/   ")));

        eventos.clear();
        fallaAlIniciar = true;
        pedido("iniciar\ng");
        exige(eventos.equals(List.of("g/error/" + SIN_SERVICIO)));
        exige(grabando == null && liberaciones == grabaciones);
    }

    public static void main(String[] args) {
        new DictadoPrueba().probar();
        System.out.println("OK Dictado");
    }
}
