package local.t4.blood;

import android.view.InputDevice;
import android.view.KeyEvent;
import java.util.function.IntConsumer;

/** La ventana ve Ctrl aunque no haya un editor abierto. Blood decide si el atajo tiene destino. */
final class TecladoFisico {
    static final int EVENTO = 70;
    static final byte SOLTAR = 0, PULSAR = 10, MOSTRAR = 11, ENTER = 13;
    private static final int CTRL = KeyEvent.META_CTRL_ON | KeyEvent.META_CTRL_LEFT_ON | KeyEvent.META_CTRL_RIGHT_ON;
    private final IntConsumer avisar;
    private int controles, consumidas;

    TecladoFisico(IntConsumer avisar) {
        this.avisar = avisar;
    }

    void perderFoco() {
        consumidas = 0;
        if (controles != 0) {
            controles = 0;
            avisar.accept(SOLTAR);
        }
    }

    boolean tecla(KeyEvent evento) {
        InputDevice dispositivo = evento.getDevice();
        if (dispositivo == null || !fisico(evento.getFlags(), dispositivo.isVirtual(), dispositivo.getKeyboardType())) return false;
        return tecla(evento.getAction(), evento.getKeyCode(), evento.getModifiers(),
                evento.getRepeatCount(), evento.isCanceled());
    }

    // Algunos IME mandan Enter desde el dispositivo 0 sin FLAG_SOFT_KEYBOARD.
    static boolean fisico(int flags, boolean virtual, int tipo) {
        return (flags & KeyEvent.FLAG_SOFT_KEYBOARD) == 0 && !virtual && tipo == InputDevice.KEYBOARD_TYPE_ALPHABETIC;
    }

    boolean tecla(int accion, int codigo, int mods, int repeticiones, boolean cancelada) {
        if (accion != KeyEvent.ACTION_DOWN && accion != KeyEvent.ACTION_UP) return false;
        int lado = codigo == KeyEvent.KEYCODE_CTRL_LEFT ? 1 : codigo == KeyEvent.KEYCODE_CTRL_RIGHT ? 2 : 0;
        if (lado != 0) {
            if (accion == KeyEvent.ACTION_UP || cancelada) {
                if ((controles & lado) != 0) {
                    controles &= ~lado;
                    if (controles == 0) avisar.accept(SOLTAR);
                }
            } else if (repeticiones == 0 && (mods & ~CTRL) == 0) {
                // Al bajar el propio Ctrl todavía puede faltar el modificador.
                if (controles == 0) avisar.accept(PULSAR);
                controles |= lado;
            }
            return false;
        }

        boolean enter = codigo == KeyEvent.KEYCODE_ENTER || codigo == KeyEvent.KEYCODE_NUMPAD_ENTER;
        if (!enter && (codigo < KeyEvent.KEYCODE_1 || codigo > KeyEvent.KEYCODE_9)) return false;
        int tecla = enter ? ENTER : codigo - KeyEvent.KEYCODE_0;
        int bit = 1 << tecla;
        // Si se suelta Ctrl primero, tampoco dejar que el editor reciba media pulsación.
        if (accion == KeyEvent.ACTION_UP) {
            boolean consumida = (consumidas & bit) != 0;
            consumidas &= ~bit;
            return consumida;
        }
        if (repeticiones != 0) return (consumidas & bit) != 0;
        if (cancelada || (mods & CTRL) == 0 || (mods & ~CTRL) != 0) return false;
        consumidas |= bit;
        if (enter || controles != 0) avisar.accept(tecla);
        return true;
    }
}
