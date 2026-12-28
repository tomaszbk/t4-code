package local.t4.blood;

import android.view.InputDevice;
import android.view.KeyEvent;
import java.util.ArrayList;
import java.util.List;

/** Las constantes se toman del SDK. La prueba corre en la JVM, sin una ventana de Android. */
public final class TecladoFisicoPrueba {
    private static void exige(boolean condicion) {
        if (!condicion) throw new AssertionError();
    }

    public static void main(String[] args) {
        int letras = InputDevice.KEYBOARD_TYPE_ALPHABETIC;
        exige(TecladoFisico.fisico(0, false, letras));
        exige(!TecladoFisico.fisico(KeyEvent.FLAG_SOFT_KEYBOARD, false, letras));
        exige(!TecladoFisico.fisico(0, true, letras));
        exige(!TecladoFisico.fisico(0, false, InputDevice.KEYBOARD_TYPE_NON_ALPHABETIC));

        List<Integer> eventos = new ArrayList<>();
        TecladoFisico t = new TecladoFisico(eventos::add);
        int baja = KeyEvent.ACTION_DOWN, sube = KeyEvent.ACTION_UP;
        int izq = KeyEvent.KEYCODE_CTRL_LEFT, der = KeyEvent.KEYCODE_CTRL_RIGHT;
        int ctrl = KeyEvent.META_CTRL_ON | KeyEvent.META_CTRL_LEFT_ON;
        exige(!t.tecla(baja, izq, 0, 0, false));
        t.tecla(baja, izq, ctrl, 1, false);
        t.tecla(baja, der, ctrl, 0, false);
        t.tecla(sube, der, ctrl, 0, false);
        for (int codigo = KeyEvent.KEYCODE_1; codigo <= KeyEvent.KEYCODE_9; codigo++) {
            exige(t.tecla(baja, codigo, ctrl, 0, false));
            exige(t.tecla(baja, codigo, ctrl, 1, false));
            exige(t.tecla(sube, codigo, ctrl, 0, false));
        }
        exige(eventos.equals(List.of(10, 1, 2, 3, 4, 5, 6, 7, 8, 9)));
        eventos.clear();
        for (int extra : new int[] {KeyEvent.META_SHIFT_ON, KeyEvent.META_ALT_ON, KeyEvent.META_META_ON}) {
            exige(!t.tecla(baja, KeyEvent.KEYCODE_3, ctrl | extra, 0, false));
            exige(!t.tecla(baja, KeyEvent.KEYCODE_ENTER, ctrl | extra, 0, false));
        }
        exige(!t.tecla(baja, KeyEvent.KEYCODE_C, ctrl, 0, false));
        exige(!t.tecla(baja, KeyEvent.KEYCODE_0, ctrl, 0, false));
        exige(!t.tecla(baja, KeyEvent.KEYCODE_ENTER, 0, 0, false));
        exige(!t.tecla(baja, KeyEvent.KEYCODE_ENTER, ctrl, 0, true));
        exige(t.tecla(baja, KeyEvent.KEYCODE_ENTER, ctrl, 0, false));
        exige(t.tecla(baja, KeyEvent.KEYCODE_ENTER, ctrl, 1, false));
        t.tecla(sube, izq, 0, 0, false);
        exige(t.tecla(sube, KeyEvent.KEYCODE_ENTER, 0, 0, false));
        exige(eventos.equals(List.of(13, 0)));

        eventos.clear();
        t.tecla(baja, der, KeyEvent.META_CTRL_RIGHT_ON, 0, false);
        exige(t.tecla(baja, KeyEvent.KEYCODE_NUMPAD_ENTER, KeyEvent.META_CTRL_RIGHT_ON, 0, false));
        t.perderFoco();
        t.perderFoco();
        t.tecla(baja, KeyEvent.KEYCODE_3, ctrl, 0, false);
        t.tecla(sube, der, 0, 0, false);
        exige(eventos.equals(List.of(10, 13, 0)));
        System.out.println("OK TecladoFisico");
    }
}
