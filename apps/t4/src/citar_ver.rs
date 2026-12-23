//! El botón de citar, al lado de lo elegido, y el comentario de una cita.
//! Medidas y textos de `apps/web/src/components/chat/{AssistantSelectionToolbar,
//! AssistantCitationCommentEditor}.tsx` de T3 Code (MIT).

use rune::{
    Align, Cursor, Cx, El, Icon, Key, PopupItem, PopupMenu, ScrollSpec, SelectionMenuContext, Side,
    Tx, icon, row, spacer, text, text_input,
};
use t3_state::cite::shorten;

use crate::app::App;
use crate::citar::{COMENTAR, Comentario, Elegido, MUY_LARGA};
use crate::compositor_ver::superficie;
use crate::devices_ver::boton_texto;
use crate::iconos as i;
use crate::tema::{Tema, letra, sm};

/// Cuánto se separa de lo elegido.
const AIRE: f32 = 6.0;
const ANCHO: f32 = 320.0;

/// El renglón a la vista al que va pegada la barrita.
fn renglon(e: &Elegido, s: &App, cx: &Cx<App>) -> Option<[f32; 4]> {
    let rollo = format!("scroll-{}", e.key.thread);
    let [_, arriba, _, alto] = cx.window_layout(&rollo)?;
    let se_ve = |r: &[f32; 4]| r[1] + r[3] > arriba && r[1] < arriba + alto;
    let mut todos = cx.selection_rects().into_iter().filter(se_ve);
    let este = match va_arriba(e, s) {
        true => todos.next(),
        false => todos.next_back(),
    }?;
    s.citar.donde.set(este);
    Some(este)
}

/// Donde terminó lo elegido. Las manijas de un celular cuelgan de abajo.
fn va_arriba(e: &Elegido, s: &App) -> bool {
    e.al_reves || s.citar.dedo.get()
}

fn boton(
    clave: &'static str,
    dibujo: &'static Icon,
    dice: &'static str,
    dedo: bool,
    t: &Tema,
) -> El {
    let c = &t.c;
    row()
        .key(clave)
        .role("button")
        .h(if dedo { 38.0 } else { 28.0 })
        .px(if dedo { 14.0 } else { 10.0 })
        .gap(6.0)
        .radius(6.0)
        .center()
        .cursor(Cursor::Pointer)
        .hover_fill(c.accent)
        .child(icon(dibujo, 14.0).color(c.muted_foreground))
        .child(text(dice).font(sm(500.0)).color(c.foreground))
}

fn citar(muy_larga: bool, dedo: bool, t: &Tema) -> El {
    if muy_larga {
        let boton = boton("citar", &i::CITA, "Shorten selection", dedo, t);
        return boton.label(MUY_LARGA).disabled(true).opacity(0.6);
    }
    boton("citar", &i::CITA, "Cite", dedo, t)
        .label("Cite selection in composer")
        .on_press(|s: &mut App, tx: &mut Tx| s.citar(tx))
}

fn barrita(s: &App, e: &Elegido, en: [f32; 4], t: &Tema) -> Option<El> {
    let dedo = s.citar.dedo.get();
    // Con el puntero, copiar está en el teclado y en el clic derecho.
    let copiar = dedo.then(|| {
        boton("copiar", &i::COPIAR, "Copy", dedo, t)
            .on_press(|s: &mut App, tx: &mut Tx| s.copiar_elegido(tx))
    });
    let cita = e.cita.as_ref();
    let citar = cita.map(|c| citar(c.is_too_long(), dedo, t));
    if copiar.is_none() && citar.is_none() {
        return None;
    }
    let [x, y, ancho, alto] = en;
    // Contra la punta donde quedó el puntero; con el dedo, en el medio.
    let en = match (dedo, e.al_reves) {
        (true, _) => en,
        (_, true) => [x, y, 0.0, alto],
        (_, false) => [x + ancho, y, 0.0, alto],
    };
    let lado = match va_arriba(e, s) {
        true => Side::Top,
        false => Side::Bottom,
    };
    let barra = superficie("citar-barra", t)
        .role("toolbar")
        .label("Selection actions")
        .padding(3.0)
        .radius(8.0)
        .clip_rounded(8.0)
        .keeps_text_selection()
        .child(row().children(copiar).children(citar))
        .anchored_rect(en, lado, Align::Center, AIRE);
    Some(barra)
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
    // En un celular va apoyada en el teclado, que si no la tapa.
    let (en, lado, donde) = match s.angosta() {
        true => {
            let abajo = s.a_salvo_de_arriba() + s.alto.get();
            ([0.0, abajo, s.ancho.get(), 0.0], Side::Top, Align::Center)
        }
        false => (e.donde, Side::Bottom, Align::Start),
    };
    superficie("cita", t)
        .role("dialog")
        .label("Edit citation comment")
        .w(s.cabe(if s.angosta() { 480.0 } else { ANCHO }))
        .padding(12.0)
        .gap(10.0)
        .child(citado)
        .child(rollo)
        .child(pie)
        .anchored_rect(en, lado, donde, AIRE)
        // Tocar afuera guarda: lo escrito no se pierde.
        .modal_tx(true, |s: &mut App, tx: &mut Tx| {
            s.cerrar_comentario(true, tx)
        })
}

/// El menú del clic derecho sobre lo elegido.
pub fn con_menu(hilo: El) -> El {
    hilo.selection_menu(
        |s: &App, que: &SelectionMenuContext, menu: PopupMenu| {
            // El que Android saca al mantener apretado solo sabe copiar: está la barrita.
            if s.citar.dedo.get() && que.link_url().is_none() {
                return PopupMenu::new();
            }
            let Some(sel) = que.selection() else {
                return menu;
            };
            // El de Rune copia lo que había al abrirse, antes de tomar el nombre entero.
            let uno = sel.texts().iter().filter(|t| t.is_selected()).count() == 1;
            let menu = match uno && que.link_url().is_none() {
                true => PopupMenu::new().item(PopupItem::new("copiar", "Copy")),
                false => menu,
            };
            match s.es_de_una_respuesta(sel) {
                true => menu.item(PopupItem::new("citar", "Cite")),
                false => menu,
            }
        },
        |s: &mut App, cual: &str, _: &SelectionMenuContext, tx: &mut Tx| match cual {
            "citar" => s.citar(tx),
            _ => s.copiar_elegido(tx),
        },
    )
}

pub fn flotante(s: &App, cx: &mut Cx<App>) -> Option<El> {
    let t = s.tema();
    s.citar.dedo.set(cx.touch_controls());
    if let Some(e) = &s.citar.comentario {
        cx.mark_texts(e.marcas.iter().cloned());
        return Some(comentario(s, e, t));
    }
    let e = s.citar.elegido.as_ref()?;
    if s.activo.as_ref() != Some(&e.key) {
        return None;
    }
    barrita(s, e, renglon(e, s, cx)?, t)
}
