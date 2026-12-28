package local.t4.blood;

import java.util.ArrayList;
import java.util.List;

/** Solo Java, sin Context, cuenta, red ni NotificationManager. */
public final class RegistroAvisosPrueba {
    private static void exige(boolean condicion) {
        if (!condicion) throw new AssertionError();
    }

    public static void main(String[] args) {
        ArrayList<String> retirados = new ArrayList<>();
        String a = RegistroAvisos.grupo("equipo:a", "Aa"), b = RegistroAvisos.grupo("equipo:a", "BB");
        String otro = RegistroAvisos.grupo("equipo", "a:Aa");
        exige("Aa".hashCode() == "BB".hashCode() && !a.equals(b) && !a.equals(otro));
        String destino = "{\"servidor\":\"equipo:a\",\"hilo\":\"Aa\"}";
        RegistroAvisos r = new RegistroAvisos("");
        String uno = r.preparar(a, "pregunta", "p", destino, false, true, retirados::add);
        String dos = r.preparar(b, "pregunta", "p", "b", false, true, retirados::add);
        String tres = r.preparar(otro, "pregunta", "p", "c", false, true, retirados::add);
        exige(uno != null && dos != null && tres != null && !uno.equals(dos) && !uno.contains("equipo"));
        exige(r.preparar(a, "pregunta", "p", destino, false, true, retirados::add) == null);
        String reemplazo = r.preparar(a, "permiso", "p", destino, false, true, retirados::add);
        exige(reemplazo != null && !reemplazo.equals(uno) && RegistroAvisos.grupoDeToque(reemplazo).equals(a));
        exige(r.destino(uno) == null && r.destino(a) == null && r.destino(null) == null);
        // Volver a crear la actividad cuando ya no hay proceso. Una sola entrega del toque.
        r = new RegistroAvisos(r.guardar());
        exige(destino.equals(r.destino(reemplazo)) && "b".equals(r.destino(dos)) && "c".equals(r.destino(tres)));
        r.consumido(reemplazo);
        r = new RegistroAvisos(r.guardar());
        exige(r.destino(reemplazo) == null && r.preparar(a, "pregunta", "p", destino, false, true, retirados::add) == null);
        exige(r.preparar(a, "fin", "1", destino, true, true, retirados::add) == null);
        exige(r.preparar(a, "fin", "2", destino, false, false, retirados::add) == null);
        r = new RegistroAvisos(r.guardar());
        for (String id : List.of("1", "2")) exige(r.preparar(a, "fin", id, destino, false, true, retirados::add) == null);
        exige(retirados.isEmpty());
        r.retirar(RegistroAvisos.grupo("equipo:a", ""), retirados::add);
        exige(retirados.equals(List.of(b)) && r.destino(dos) == null && "c".equals(r.destino(tres)));
        r.retirar(otro, retirados::add);
        exige(retirados.equals(List.of(b, otro)) && r.destino(tres) == null);

        for (int i = 0; i <= 64; i++) {
            String grupo = RegistroAvisos.grupo("otro", "h" + i);
            exige(r.preparar(grupo, "fin", "001", "fin", false, true, retirados::add) != null);
        }
        exige(retirados.size() == 3 && retirados.get(2).equals(RegistroAvisos.grupo("otro", "h0")));
        exige(r.guardar().split("\n").length == 65);
        System.out.println("OK RegistroAvisos");
    }
}
