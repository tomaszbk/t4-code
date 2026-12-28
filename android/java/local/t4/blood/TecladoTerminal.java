package local.t4.blood;

import android.content.ClipData;
import android.content.ClipboardManager;
import android.text.InputType;
import android.view.KeyEvent;
import android.view.View;
import android.view.inputmethod.BaseInputConnection;
import android.view.inputmethod.EditorInfo;
import android.view.inputmethod.InputConnection;
import android.view.inputmethod.InputMethodManager;
import java.nio.charset.StandardCharsets;
import org.bloodlang.ui.BloodView;
import org.json.JSONException;
import org.json.JSONObject;

/** Puente del IME a la sesión de Blood. El texto se dibuja una sola vez, al volver del servidor. */
final class TecladoTerminal extends View {
    static final int TERMINAL = 30, LATIDO = 31;
    private final BloodView vista;
    private final InputMethodManager ime;
    private final Runnable cuadro;
    private long sesion;

    TecladoTerminal(Actividad actividad, BloodView vista) {
        super(actividad);
        this.vista = vista;
        this.ime = actividad.getSystemService(InputMethodManager.class);
        cuadro = vista::requestFrame;
        setFocusableInTouchMode(true);
        setImportantForAccessibility(IMPORTANT_FOR_ACCESSIBILITY_NO);
        setImportantForAutofill(IMPORTANT_FOR_AUTOFILL_NO);
        setDefaultFocusHighlightEnabled(false);
        setVisibility(GONE);
        vista.addView(this, 1, 1);
    }

    void latir(byte[] datos) {
        removeCallbacks(cuadro);
        postDelayed(cuadro, Long.parseLong(new String(datos, StandardCharsets.UTF_8)));
    }

    void cerrar() {
        sesion = 0;
        removeCallbacks(cuadro);
        if (hasFocus()) {
            ime.hideSoftInputFromWindow(getWindowToken(), 0);
            vista.requestFocus();
        }
        setVisibility(GONE);
    }

    void sincronizar(byte[] datos) {
        try {
            JSONObject pedido = new JSONObject(new String(datos, StandardCharsets.UTF_8));
            long nueva = pedido.getLong("sesion");
            if (nueva == 0) {
                cerrar();
                return;
            }
            if (sesion != nueva) {
                sesion = nueva;
                if (hasFocus()) ime.restartInput(this);
            }
            if (pedido.getBoolean("teclado")) {
                setVisibility(VISIBLE);
                requestFocus();
                ime.showSoftInput(this, InputMethodManager.SHOW_IMPLICIT);
            }
            if (pedido.getBoolean("pegar")) pegar();
        } catch (JSONException ignored) {
            cerrar();
        }
    }

    private void pegar() {
        ClipData clip = getContext().getSystemService(ClipboardManager.class).getPrimaryClip();
        if (clip == null || clip.getItemCount() == 0) return;
        CharSequence texto = clip.getItemAt(0).coerceToText(getContext());
        if (texto != null) enviar(0, 0, texto.toString(), true);
    }

    private void enviar(int tecla, int mods, String texto, boolean pegar) {
        if (sesion == 0) return;
        try {
            JSONObject entrada = new JSONObject().put("sesion", sesion).put("tecla", tecla)
                    .put("mods", mods).put("texto", texto).put("pegar", pegar);
            vista.postEvent(TERMINAL, entrada.toString().getBytes(StandardCharsets.UTF_8));
        } catch (JSONException imposible) {
            throw new IllegalStateException(imposible);
        }
    }

    /** Hardware y teclas simuladas por el IME. Atrás, volumen y el resto siguen en Android. */
    boolean tecla(KeyEvent ev) {
        if (sesion == 0) return false;
        int codigo = ev.getKeyCode();
        // Códigos de ui.engine.HOST_KEY_*.
        int tecla = switch (codigo) {
            case KeyEvent.KEYCODE_TAB -> 9;
            case KeyEvent.KEYCODE_ESCAPE -> 27;
            case KeyEvent.KEYCODE_ENTER, KeyEvent.KEYCODE_NUMPAD_ENTER -> 13;
            case KeyEvent.KEYCODE_DEL -> 127;
            case KeyEvent.KEYCODE_DPAD_UP -> 63232;
            case KeyEvent.KEYCODE_DPAD_DOWN -> 63233;
            case KeyEvent.KEYCODE_DPAD_LEFT -> 63234;
            case KeyEvent.KEYCODE_DPAD_RIGHT -> 63235;
            case KeyEvent.KEYCODE_FORWARD_DEL -> 63272;
            case KeyEvent.KEYCODE_MOVE_HOME -> 63273;
            case KeyEvent.KEYCODE_MOVE_END -> 63275;
            case KeyEvent.KEYCODE_PAGE_UP -> 63276;
            case KeyEvent.KEYCODE_PAGE_DOWN -> 63277;
            default -> 0;
        };
        int mods = (ev.isCtrlPressed() ? 1 : 0) | (ev.isShiftPressed() ? 2 : 0) | (ev.isAltPressed() ? 4 : 0);
        String texto = "";
        if (tecla == 0) {
            int punto = ev.getUnicodeChar(ev.isShiftPressed() ? KeyEvent.META_SHIFT_ON : 0);
            if (!Character.isValidCodePoint(punto) || punto < 32) return false;
            if ((mods & 5) != 0) tecla = punto;
            else texto = new String(Character.toChars(punto));
        }
        if (ev.getAction() == KeyEvent.ACTION_DOWN) enviar(tecla, mods, texto, false);
        return true;
    }

    @Override public boolean onCheckIsTextEditor() { return sesion != 0; }

    @Override public InputConnection onCreateInputConnection(EditorInfo info) {
        if (sesion == 0) return null;
        info.inputType = InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_VARIATION_VISIBLE_PASSWORD
                | InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS;
        info.imeOptions = EditorInfo.IME_ACTION_NONE | EditorInfo.IME_FLAG_NO_FULLSCREEN
                | EditorInfo.IME_FLAG_NO_EXTRACT_UI | EditorInfo.IME_FLAG_NO_PERSONALIZED_LEARNING;
        info.initialSelStart = info.initialSelEnd = 0;
        return new BaseInputConnection(this, true) {
            final long destino = sesion;
            private String componiendo = "";

            @Override public boolean setComposingText(CharSequence texto, int cursor) {
                componiendo = texto.toString();
                return true;
            }

            @Override public boolean finishComposingText() {
                return commitText(componiendo, 1);
            }

            @Override public boolean commitText(CharSequence texto, int cursor) {
                componiendo = "";
                if (sesion != destino || texto.length() == 0) return true;
                String t = texto.toString();
                if (t.equals("\n") || t.equals("\r") || t.equals("\r\n")) enviar(13, 0, "", false);
                else enviar(0, 0, t, false);
                return true;
            }

            @Override public boolean deleteSurroundingText(int antes, int despues) {
                if (sesion != destino) return true;
                for (int i = 0; i < Math.min(antes, 128); i++) enviar(127, 0, "", false);
                for (int i = 0; i < Math.min(despues, 128); i++) enviar(63272, 0, "", false);
                return true;
            }

            @Override public boolean deleteSurroundingTextInCodePoints(int antes, int despues) {
                return deleteSurroundingText(antes, despues);
            }

            @Override public boolean performEditorAction(int accion) {
                if (sesion == destino) enviar(13, 0, "", false);
                return true;
            }

            @Override public boolean sendKeyEvent(KeyEvent ev) {
                return sesion != destino || tecla(ev);
            }

            @Override public boolean performContextMenuAction(int id) {
                if (id != android.R.id.paste && id != android.R.id.pasteAsPlainText) return false;
                if (sesion == destino) pegar();
                return true;
            }
        };
    }
}
