//! El botón de citar, al lado de lo elegido, y el comentario de una cita.
//! Medidas y textos de `apps/web/src/components/chat/{AssistantSelectionToolbar,
//! AssistantCitationCommentEditor}.tsx` de T3 Code (MIT).

use rune::{Align, Cursor, Cx, El, Key, ScrollSpec, Side, Tx, icon, row, spacer, text, text_input};
use t3_state::cite::shorten;

use crate::app::App;
use crate::citar::{COMENTAR, Comentario, Elegido};
use crate::compositor_ver::superficie;
use crate::devices_ver::boton_texto;
use crate::iconos as i;
use crate::tema::{Tema, letra, sm};

/// Cuánto se separa de lo elegido.
const AIRE: f32 = 6.0;
const ANCHO: f32 = 320.0;

/// El renglón a la vista donde terminó lo elegido.
fn renglon(e: &Elegido, s: &App, cx: &Cx<App>) -> Option<[f32; 4]> {
    let rollo = format!("scroll-{}", e.key.thread);
    let [_, arriba, _, alto] = cx.window_layout(&rollo)?;
    let se_ve = |r: &[f32; 4]| r[1] + r[3] > arriba && r[1] < arriba + alto;
    let mut todos = cx.selection_rects().into_iter().filter(se_ve);
    let este = match e.al_reves {
        true => todos.next(),
        false => todos.next_back(),
    }?;
    s.citar.donde.set(este);
    Some(este)
}

fn citar(e: &Elegido, en: [f32; 4], t: &Tema) -> El {
    let c = &t.c;
    let larga = e.cita.is_too_long();
    let (dice, ayuda) = match larga {
        true => ("Shorten selection", "Selection is too long to cite"),
        false => ("Cite", "Cite selection in composer"),
    };
    let boton = row()
        .key("citar")
        .role("button")
        .label(ayuda)
        .h(28.0)
        .px(10.0)
        .gap(6.0)
        .radius(6.0)
        .center()
        .child(icon(&i::CITA, 14.0).color(c.muted_foreground))
        .child(text(dice).font(sm(500.0)).color(c.foreground));
    let boton = match larga {
        true => boton.disabled(true).opacity(0.6),
        false => boton
            .cursor(Cursor::Pointer)
            .hover_fill(c.accent)
            .on_press(|s: &mut App, tx: &mut Tx| s.citar(tx)),
    };
    let lado = if e.al_reves { Side::Top } else { Side::Bottom };
    let [x, y, ancho, alto] = en;
    // Contra la punta donde quedó el puntero.
    let en = match e.al_reves {
        true => [x, y, 0.0, alto],
        false => [x + ancho, y, 0.0, alto],
    };
    superficie("citar-barra", t)
        .role("toolbar")
        .label("Selection actions")
        .padding(3.0)
        .radius(8.0)
        .clip_rounded(8.0)
        .keeps_text_selection()
        .child(boton)
        .anchored_rect(en, lado, Align::Center, AIRE)
}

fn comentario(s: &App, e: &Comentario, t: &Tema) -> El {
    let c = &t.c;
    let citado = text(shorten(&e.cita.text, 200))
        .font(sm(400.0))
        .color(c.muted_foreground)
        .wrap()
        .max_lines(2)
        .w_full();
    let campo = text_input(&e.texto, letra(14.0, 20.0, 400.0))
        .key(COMENTAR)
        .label("Comment")
        .placeholder("Add an optional comment…", c.muted_foreground)
        .color(c.foreground)
        .caret(c.foreground, c.primary.alpha(0.35))
        .no_focus_ring()
        .w_full()
        .min_h(20.0)
        .on_edit_opt(|s: &mut App| s.citar.comentario.as_mut().map(|c| &mut c.texto))
        .on_input_key(|s: &mut App, ev, tx| match ev.key {
            Key::Enter if ev.mods.cmd || ev.mods.ctrl => {
                s.mandar_con_cita(tx);
                true
            }
            Key::Escape => {
                s.cerrar_comentario(false, tx);
                true
            }
            _ => false,
        })
        .on_submit(|s: &mut App, tx: &mut Tx| s.cerrar_comentario(true, tx));
    let rollo = rune::col()
        .key("cita-rollo")
        .w_full()
        .max_h(140.0)
        .scroll(ScrollSpec::default())
        .child(campo);
    let pie = row()
        .w_full()
        .gap(8.0)
        .center_y()
        .child(spacer())
        .child(boton_texto("cita-guardar", "Save", false, t, |s, tx| {
            s.cerrar_comentario(true, tx)
        }))
        .child(boton_texto("cita-mandar", "Send", true, t, |s, tx| {
            s.mandar_con_cita(tx)
        }));
    superficie("cita", t)
        .role("dialog")
        .label("Edit citation comment")
        .w(s.cabe(ANCHO))
        .padding(12.0)
        .gap(10.0)
        .child(citado)
        .child(rollo)
        .child(pie)
        .anchored_rect(e.donde, Side::Bottom, Align::Start, AIRE)
        // Tocar afuera guarda: lo escrito no se pierde.
        .modal_tx(true, |s: &mut App, tx: &mut Tx| {
            s.cerrar_comentario(true, tx)
        })
}

pub fn flotante(s: &App, cx: &mut Cx<App>) -> Option<El> {
    let t = s.tema();
    if let Some(e) = &s.citar.comentario {
        cx.mark_texts(e.marcas.iter().cloned());
        return Some(comentario(s, e, t));
    }
    let e = s.citar.elegido.as_ref()?;
    if s.activo.as_ref() != Some(&e.key) {
        return None;
    }
    Some(citar(e, renglon(e, s, cx)?, t))
}
