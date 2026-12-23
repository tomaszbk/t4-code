//! El botón de citar, al lado de lo elegido, y el comentario de una cita.
//! Medidas y textos de `apps/web/src/components/chat/{AssistantSelectionToolbar,
//! AssistantCitationCommentEditor}.tsx` de T3 Code (MIT).

use rune::{
    Align, Color, Cursor, Cx, El, Icon, Key, PopupItem, PopupMenu, ScrollSpec,
    SelectionMenuContext, Shadow, Side, Tx, icon, row, spacer, text, text_input,
};

use crate::app::App;
use crate::barra_acciones_ver::{sombra_de_menu, superficie as vidrio};
use crate::citar::{Ancla, COMENTAR, Comentario, Elegido, MUY_LARGA};
use crate::compositor_ver::superficie;
use crate::iconos as i;
use crate::tema::{Tema, chico, letra, sm};

/// Cuánto se separa de lo elegido.
const AIRE: f32 = 6.0;
/// `w-80`.
const ANCHO: f32 = 320.0;
/// Dónde cae el cursor en la barrita: sobre lo primero que ofrece.
const CURSOR: [f32; 2] = [16.0, 14.0];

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

/// Del lado donde terminó lo elegido, o arriba. Las manijas de un celular cuelgan de abajo.
fn va_arriba(e: &Elegido, s: &App) -> bool {
    e.al_reves || !e.arrastrado || s.citar.dedo.get()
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
        .radius(8.0)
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

fn barrita(s: &App, e: &Elegido, en: [f32; 4], t: &Tema, cx: &Cx<App>) -> Option<El> {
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
    let barra = superficie("citar-barra", t)
        .role("toolbar")
        .label("Selection actions")
        .padding(5.0)
        .radius(8.0)
        .clip_rounded(8.0)
        .keeps_text_selection()
        .child(row().children(copiar).children(citar));
    let [x, y, ancho, alto] = en;
    if dedo {
        return Some(barra.anchored_rect(en, Side::Top, Align::Center, AIRE));
    }
    // Arrastrando queda bajo el puntero; si no, arriba de lo elegido y donde empieza la respuesta.
    if !e.arrastrado {
        let fila = e.fila.as_deref().and_then(|f| cx.window_layout(f));
        let izquierda = fila.map_or(x, |f| f[0]);
        let en = [izquierda, y, 0.0, alto];
        return Some(barra.anchored_rect(en, Side::Top, Align::Start, AIRE));
    }
    let punta = if e.al_reves { x } else { x + ancho };
    let en = [punta - CURSOR[0], y + alto / 2.0 - CURSOR[1], 0.0, 0.0];
    Some(barra.anchored_rect(en, Side::Bottom, Align::Start, 0.0))
}

/// Los colores de un botón de `components/ui/button.tsx`.
#[derive(Clone, Copy, PartialEq)]
enum Traje {
    Lleno,
    Borde,
    Apagado,
    Peligro,
}

/// Un botón `xs`, con su atajo si entra: lo que va antes de Enter.
fn chiquito(
    clave: &'static str,
    dice: &'static str,
    atajo: Option<&'static str>,
    traje: Traje,
    s: &App,
    f: impl Fn(&mut App, &mut Tx) + 'static,
) -> El {
    let (t, angosta) = (s.tema(), s.angosta());
    let c = &t.c;
    let (tinta, claro) = match traje {
        Traje::Lleno => (Color::WHITE, Color::WHITE.alpha(0.7)),
        Traje::Borde => (c.foreground, c.muted_foreground),
        Traje::Apagado => (c.muted_foreground, c.muted_foreground),
        Traje::Peligro => (c.error_foreground, c.error_foreground),
    };
    let letras = |que: &'static str, tinta| match angosta {
        true => text(que).font(sm(500.0)).color(tinta),
        false => chico(que, 500.0).color(tinta),
    };
    let b = row()
        .key(clave)
        .role("button")
        .label(dice)
        .h(if angosta { 28.0 } else { 24.0 })
        .px(8.0)
        .gap(6.0)
        .radius(8.0)
        .center()
        .cursor(Cursor::Pointer)
        .child(letras(dice, tinta))
        .children(atajo.filter(|_| !angosta).map(|antes| {
            row()
                .center_y()
                .children((!antes.is_empty()).then(|| letras(antes, claro)))
                .child(icon(&i::ENTER, 12.0).color(claro))
        }))
        .on_press(f);
    let brillo = Shadow {
        x: 0.0,
        y: 1.0,
        blur: 0.0,
        spread: 0.0,
        color: Color::WHITE.alpha(0.16),
        inset: true,
    };
    let fondo = match t.oscuro {
        true => c.input.alpha(c.input.a * 0.32),
        false => c.card,
    };
    match traje {
        Traje::Lleno => b
            .fill(c.primary)
            .hover_fill(c.primary.alpha(0.9))
            .box_shadow(brillo),
        Traje::Borde => b.fill(fondo).border(1.0, c.input).hover_fill(c.accent),
        Traje::Peligro => b
            .fill(fondo)
            .border(1.0, c.input)
            .hover_fill(c.error.alpha(0.04)),
        Traje::Apagado => b.hover_fill(c.accent),
    }
}

/// De la esquina de abajo a la derecha de la caja al medio de Save.
fn hasta_save(cx: &Cx<App>) -> [f32; 2] {
    let lugar = cx
        .window_layout("cita")
        .zip(cx.window_layout("cita-guardar"));
    let Some((caja, save)) = lugar else {
        return [123.0, 21.0];
    };
    let medio = [save[0] + save[2] / 2.0, save[1] + save[3] / 2.0];
    [caja[0] + caja[2] - medio[0], caja[1] + caja[3] - medio[1]]
}

fn pie(s: &App, e: &Comentario) -> El {
    let pie = row().w_full().gap(8.0).center_y();
    if e.tirar {
        let apagada = s.tema().c.muted_foreground;
        return pie
            .child(chico("Discard your comment?", 400.0).color(apagada))
            .child(spacer())
            .child(chiquito(
                "cita-tirar",
                "Discard",
                None,
                Traje::Peligro,
                s,
                |s, tx| s.cancelar_comentario(tx),
            ))
            .child(chiquito(
                "cita-seguir",
                "Keep editing",
                None,
                Traje::Lleno,
                s,
                |s, tx| s.seguir_comentando(tx),
            ));
    }
    let mandar = match cfg!(target_os = "macos") {
        true => "⌘",
        false => "Ctrl+",
    };
    let botones = row()
        .gap(6.0)
        .center_y()
        .child(chiquito(
            "cita-cancelar",
            "Cancel",
            None,
            Traje::Apagado,
            s,
            |s, tx| s.cancelar_comentario(tx),
        ))
        .child(chiquito(
            "cita-guardar",
            "Save",
            Some(""),
            Traje::Lleno,
            s,
            |s, tx| s.guardar_comentario(tx),
        ))
        .child(chiquito(
            "cita-mandar",
            "Send",
            Some(mandar),
            Traje::Borde,
            s,
            |s, tx| s.mandar_con_cita(tx),
        ));
    pie.child(spacer()).child(botones)
}

fn comentario(s: &App, e: &Comentario, t: &Tema, cx: &Cx<App>) -> El {
    let c = &t.c;
    let letras = match s.angosta() {
        true => letra(16.0, 24.0, 400.0),
        false => sm(400.0),
    };
    let campo = text_input(&e.texto, letras)
        .key(COMENTAR)
        .label("Comment on selected text")
        .placeholder("Add an optional comment...", c.muted_foreground)
        .color(c.foreground)
        .caret(c.foreground, c.primary.alpha(0.35))
        .no_focus_ring()
        .w_full()
        .min_h(52.0)
        .on_edit_opt(|s: &mut App| s.citar.comentario.as_mut().map(|c| &mut c.texto))
        .on_input_key(|s: &mut App, ev, tx| {
            let tirar = s.citar.comentario.as_ref().is_some_and(|c| c.tirar);
            match ev.key {
                Key::Escape | Key::Enter if tirar => s.seguir_comentando(tx),
                Key::Enter if ev.mods.cmd || ev.mods.ctrl => s.mandar_con_cita(tx),
                Key::Escape => s.cancelar_comentario(tx),
                _ => {
                    if tirar {
                        s.seguir_comentando(tx);
                    }
                    return false;
                }
            }
            true
        })
        .on_submit(|s: &mut App, tx: &mut Tx| s.guardar_comentario(tx));
    let rollo = rune::col()
        .key("cita-rollo")
        .w_full()
        .max_h(160.0)
        .px(4.0)
        .py(6.0)
        .scroll(ScrollSpec::default())
        .child(campo);
    let caja = vidrio("cita", "Edit citation comment", t)
        .role("dialog")
        .box_shadow(sombra_de_menu(t))
        // 12 y 8, y el borde.
        .px(13.0)
        .py(9.0)
        .gap(8.0)
        .child(rollo)
        .child(pie(s, e));
    let caja = match (s.angosta(), e.donde) {
        // En un celular va apoyada en el teclado, que si no la tapa.
        (true, _) => {
            let abajo = s.a_salvo_de_arriba() + s.alto.get();
            caja.w(s.cabe(480.0)).anchored_rect(
                [0.0, abajo, s.ancho.get(), 0.0],
                Side::Top,
                Align::Center,
                AIRE,
            )
        }
        (_, Ancla::Puntero([x, y])) => {
            let [derecha, abajo] = hasta_save(cx);
            let orilla = x + derecha;
            // Si se va a correr de costado, el puntero queda afuera de todos los botones.
            let corrida = orilla > s.ancho.get() - 8.0 || orilla - ANCHO < 8.0;
            let abajo = if corrida { -4.0 } else { abajo };
            caja.w(ANCHO)
                .anchored_rect([orilla, y + abajo, 0.0, 0.0], Side::Top, Align::End, 0.0)
        }
        (_, Ancla::Renglon(en)) => caja
            .w(ANCHO)
            .anchored_rect(en, Side::Bottom, Align::End, 4.0),
        (_, Ancla::Ficha([x, y])) => {
            let en = [x, y - 10.0, 0.0, 20.0];
            caja.w(ANCHO).anchored_rect(en, Side::Top, Align::End, 4.0)
        }
    };
    // Tocar afuera guarda: lo escrito no se pierde.
    caja.modal_tx(true, |s: &mut App, tx: &mut Tx| s.guardar_comentario(tx))
}

/// El menú del clic derecho sobre lo elegido.
pub fn con_menu(hilo: El) -> El {
    let hilo = hilo.on_pointer_move_local(|s: &mut App, p, tx| {
        s.citar.puntero.set(Some([p.window_x, p.window_y]));
        tx.live_only();
    });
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
        return Some(comentario(s, e, t, cx));
    }
    let e = s.citar.elegido.as_ref()?;
    if s.activo.as_ref() != Some(&e.key) {
        return None;
    }
    barrita(s, e, renglon(e, s, cx)?, t, cx)
}
