//! El micrófono del compositor y lo que flota arriba de él: `ComposerSpeechButton.tsx`,
//! `VoiceInputPill.tsx` y `VoiceInputErrorPill.tsx` de T3 Code (MIT).

use rune::{Align, Cursor, El, Side, Tx, canvas_live, el, icon, row, text};

use crate::app::App;
use crate::compositor_ver::{DEDO, control, superficie};
use crate::dictado::{ALTO_BARRAS, BARRAS, Fase, Oferta, PASO_BARRA, SE_PUEDE};
use crate::iconos as i;
use crate::navegador_vista::girando;
use crate::tema::{Tema, sm, xs};

const DICTAR: &str = "dictar";
pub const PERMISOS: &str =
    "x-apple.systempreferences:com.apple.preference.security?Privacy_Microphone";

/// El micrófono, que mientras graba es el de terminar.
pub fn boton(s: &App, t: &Tema) -> Option<El> {
    if !SE_PUEDE {
        return None;
    }
    let c = &t.c;
    let (dice, dibujo) = match &s.dictado.fase {
        Fase::Grabando(_) => (
            "Stop dictation (⇧⌘D). Esc discards it",
            icon(&i::PARAR, 14.0).color(c.error).key("dictar-parar"),
        ),
        Fase::Empezando => ("Starting…", gira(t)),
        Fase::Transcribiendo(_) => ("Transcribing…", gira(t)),
        Fase::Bajando(..) => ("Downloading the voice model…", gira(t)),
        Fase::Falla { audio: Some(_), .. } => ("Transcribe again (⇧⌘D)", microfono(t)),
        _ => ("Dictate (⇧⌘D)", microfono(t)),
    };
    let ayuda = match s.nombre_de_quien_transcribe() {
        Some(n) => format!("{dice}\nTranscribed on {n}"),
        None => dice.to_owned(),
    };
    let lado = if s.angosta() { DEDO } else { 28.0 };
    let b = control(DICTAR, dice, t)
        .w(lado)
        .h(lado)
        .px(0.0)
        .center()
        .child(dibujo);
    // Lo que flota ya lo cuenta, y la ayuda le quedaría encima.
    let b = match s.dictado.fase {
        Fase::Ofrece(_) | Fase::Bajando(..) | Fase::Falla { .. } | Fase::Aviso(..) => b,
        _ => b.help(ayuda).help_above(),
    };
    let espera = matches!(
        s.dictado.fase,
        Fase::Empezando | Fase::Transcribiendo(_) | Fase::Bajando(..)
    );
    Some(match espera {
        true => b.disabled(true),
        false => b.on_press(|s: &mut App, tx: &mut Tx| s.dictar(tx)),
    })
}

fn microfono(t: &Tema) -> El {
    icon(&i::MICROFONO, 16.0)
        .color(t.c.muted_foreground)
        .key("dictar-microfono")
}

fn gira(t: &Tema) -> El {
    girando(14.0, t.c.muted_foreground).key("dictar-espera")
}

fn chico(clave: &'static str, dice: &'static str, t: &Tema) -> El {
    row()
        .key(clave)
        .role("button")
        .label(dice)
        .h(24.0)
        .px(10.0)
        .radius(12.0)
        .center()
        .shrink_by(0.0)
        .border(1.0, t.c.input)
        .cursor(Cursor::Pointer)
        .hover_fill(t.c.accent)
        .preserve_focus_on_press(true)
        .child(text(dice).font(xs(500.0)).color(t.c.foreground))
}

fn cerrar(clave: &'static str, dice: &'static str, t: &Tema) -> El {
    el().key(clave)
        .role("button")
        .label(dice)
        .help(dice)
        .help_above()
        .size(24.0, 24.0)
        .radius(12.0)
        .center()
        .shrink_by(0.0)
        .cursor(Cursor::Pointer)
        .hover_fill(t.c.accent)
        .preserve_focus_on_press(true)
        .child(icon(&i::CERRAR, 14.0).color(t.c.muted_foreground))
}

fn en_renglon(clave: &'static str, que: Vec<El>, t: &Tema) -> El {
    superficie(clave, t)
        .radius(16.0)
        .clip_rounded(16.0)
        .anchored("compositor", Side::Top, Align::End, 8.0)
        .child(row().h(32.0).px(4.0).gap(6.0).center_y().children(que))
}

fn dicho(que: impl Into<String>, t: &Tema) -> El {
    text(que.into()).font(sm(400.0)).color(t.c.muted_foreground)
}

pub fn pesa(bytes: u64) -> String {
    match bytes {
        0..1_000_000_000 => format!("{} MB", bytes / 1_000_000),
        _ => format!("{:.1} GB", bytes as f64 / 1e9),
    }
}

/// Antes de bajar nada se dice qué es, cuánto pesa y dónde queda.
pub fn en_que_consiste(s: &App, o: &Oferta) -> String {
    let en = s.nombre_de_quien_transcribe().unwrap_or("this computer");
    let sabe = match o.idiomas {
        0 | 1 => String::new(),
        n => format!(" It understands {n} languages."),
    };
    format!(
        "{} ({}) is downloaded once to {en}. What you say is transcribed there and never leaves \
         your computers.{sabe}",
        o.nombre,
        pesa(o.pesa)
    )
}

fn oferta(s: &App, o: &Oferta, t: &Tema) -> El {
    let c = &t.c;
    let detalle = en_que_consiste(s, o);
    superficie("dictado-oferta", t)
        .anchored("compositor", Side::Top, Align::End, 8.0)
        .w(320.0)
        .padding(14.0)
        .gap(6.0)
        .child(
            text("Dictation needs a voice model")
                .font(sm(500.0))
                .color(c.foreground),
        )
        .child(dicho(detalle, t).wrap().w_full())
        .child(
            row()
                .w_full()
                .pt(6.0)
                .gap(8.0)
                .justify_end()
                .child(
                    chico("dictado-no", "Not now", t).on_press(|s: &mut App, _: &mut Tx| {
                        s.dejar_dictado();
                    }),
                )
                .child(
                    chico("dictado-bajar", "Download", t)
                        .on_press(|s: &mut App, _: &mut Tx| s.bajar_modelo_de_voz()),
                ),
        )
}

/// Lo que flota arriba del micrófono, si hay algo para decir.
pub fn flotante(s: &App) -> Option<El> {
    // Sin el botón a la vista no hay de dónde colgarlo.
    if !SE_PUEDE || s.reunion.abierta || s.chat_tapado() || s.devices.abierta || s.activo.is_none()
    {
        return None;
    }
    let t = s.tema();
    let c = &t.c;
    let soltar = |s: &mut App, _: &mut Tx| {
        s.dejar_dictado();
    };
    Some(match &s.dictado.fase {
        Fase::Quieto | Fase::Empezando | Fase::Transcribiendo(_) => return None,
        Fase::Ofrece(o) => oferta(s, o, t),
        Fase::Grabando(g) => {
            let ancho = (BARRAS - 1) as f32 * PASO_BARRA + 2.0;
            let barras = canvas_live(&g.barras).size(ancho, ALTO_BARRAS);
            let otro = (!s.dictando_aca()).then(|| dicho("For another thread", t).pl(8.0));
            let mut que: Vec<El> = otro.into_iter().collect();
            que.push(el().px(8.0).child(barras).label("Recording"));
            que.push(cerrar("dictado-tirar", "Discard (Esc)", t).on_press(soltar));
            en_renglon("dictado-graba", que, t)
        }
        Fase::Bajando(o, va) => {
            let va = (va.clamp(0.0, 1.0) * 100.0) as u32;
            let que = vec![
                dicho(format!("Downloading {} · {va}%", o.nombre), t).pl(8.0),
                cerrar("dictado-cancelar", "Cancel download", t)
                    .on_press(|s: &mut App, _: &mut Tx| s.cancelar_modelo_de_voz()),
            ];
            en_renglon("dictado-baja", que, t)
        }
        Fase::Aviso(dice, _) => en_renglon("dictado-aviso", vec![dicho(*dice, t).px(8.0)], t),
        Fase::Falla {
            dice,
            audio,
            permiso,
        } => {
            let accion = match (audio, permiso) {
                (Some(_), _) => Some(
                    chico("dictado-otra-vez", "Try again", t)
                        .on_press(|s: &mut App, tx: &mut Tx| s.dictar(tx)),
                ),
                (_, true) if cfg!(target_os = "macos") => Some(
                    chico("dictado-permiso", "Open System Settings", t).on_press(
                        |_: &mut App, tx: &mut Tx| {
                            let _ = tx.open_url(PERMISOS);
                        },
                    ),
                ),
                _ => None,
            };
            let renglon = row()
                .min_h(32.0)
                .py(4.0)
                .pl(10.0)
                .pr(4.0)
                .gap(8.0)
                .center_y()
                .child(icon(&i::ALERTA, 14.0).color(c.error_foreground))
                .child(
                    text(dice.clone())
                        .font(sm(400.0))
                        .color(c.error_foreground)
                        .wrap()
                        .shrink()
                        .min_w(0.0),
                )
                .children(accion)
                .child(cerrar("dictado-cerrar", "Dismiss (Esc)", t).on_press(soltar));
            superficie("dictado-falla", t)
                .role("alert")
                .max_w(440.0)
                .anchored("compositor", Side::Top, Align::End, 8.0)
                .child(renglon)
        }
    })
}
