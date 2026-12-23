//! La hoja de una cita en un celular: sale de abajo al tocar la ficha del mensaje.
//! Medidas y textos de `apps/mobile/src/components/{AssistantCitationSheet,ui/ListSection,
//! ui/ListRowLayout}.tsx` de T3 Code (MIT).

use rune::{
    Color, Cursor, Drag, El, Icon, Phase, ScrollSpec, Span, Transition, Tx, col, el, icon, row,
    spacer, text, text_input,
};
use t3_state::cite::fold;

use crate::app::App;
use crate::citar::{COMENTAR, Comentario};
use crate::iconos as i;
use crate::tema::{Tema, letra};

/// Cuánto se muestra de lo que rodea a lo citado (`CONTEXT_CHARS`).
const ALREDEDOR: usize = 80;
/// Bajarla esto la cierra.
const CIERRA: f32 = 90.0;

/// Lo de antes, sin partir una palabra.
fn antes(prefijo: &str) -> String {
    let todo = fold(prefijo);
    let sobran = todo.chars().count().saturating_sub(ALREDEDOR);
    if sobran == 0 {
        return todo.trim_start().to_owned();
    }
    let cola: String = todo.chars().skip(sobran).collect();
    let desde = cola.find(' ').map_or(0, |i| i + 1);
    let desde = if desde < cola.len() { desde } else { 0 };
    format!("…{}", &cola[desde..])
}

fn despues(sufijo: &str) -> String {
    let todo = fold(sufijo);
    if todo.chars().count() <= ALREDEDOR {
        return todo.trim_end().to_owned();
    }
    let punta: String = todo.chars().take(ALREDEDOR).collect();
    let hasta = punta.rfind(' ').filter(|i| *i > 0).unwrap_or(punta.len());
    format!("{}…", &punta[..hasta])
}

fn tarjeta(t: &Tema) -> El {
    // `bg-grouped-card`.
    let fondo = match t.oscuro {
        true => Color::srgba_u8(0x1a, 0x1b, 0x1b, 255),
        false => Color::srgba_u8(0xf4, 0xf4, 0xf5, 255),
    };
    col().w_full().clip_rounded(28.0).fill(fondo)
}

fn renglon(
    clave: &'static str,
    dibujo: &'static Icon,
    dice: &'static str,
    tinta: Color,
    t: &Tema,
    f: impl Fn(&mut App, &mut Tx) + 'static,
) -> El {
    row()
        .key(clave)
        .role("button")
        .label(dice)
        .w_full()
        .h(56.0)
        .px(16.0)
        .gap(12.0)
        .center_y()
        .cursor(Cursor::Pointer)
        .hover_fill(t.c.accent)
        .child(icon(dibujo, 24.0).color(tinta))
        .child(text(dice).font(letra(16.0, 23.0, 400.0)).color(tinta))
        .on_press(f)
}

/// Se cierra bajándola, como cualquier hoja del celular.
fn bajar(s: &mut App, d: &mut Drag, tx: &mut Tx) {
    match d.phase {
        Phase::Down => tx.live_only(),
        Phase::Move => {
            s.citar.hoja.0.snap([0.0, d.dy.max(0.0)]);
            tx.live_only();
        }
        Phase::Up if d.dy > CIERRA && !d.cancelled() => s.guardar_comentario(tx),
        Phase::Up => {
            s.citar.hoja.0.set([0.0; 2]);
        }
    }
}

fn cabecera(t: &Tema) -> El {
    let c = &t.c;
    let manija = el()
        .size(36.0, 4.0)
        .radius(2.0)
        .fill(c.muted_foreground.alpha(0.4));
    let cerrar = row()
        .key("cita-cerrar")
        .role("button")
        .label("Close Quote")
        .size(44.0, 44.0)
        .center()
        .radius(22.0)
        .cursor(Cursor::Pointer)
        .hover_fill(c.accent)
        .child(icon(&i::CERRAR, 22.0).color(c.foreground))
        .on_press(|s: &mut App, tx: &mut Tx| s.guardar_comentario(tx));
    col()
        .key("cita-manija")
        .w_full()
        .pt(8.0)
        .child(row().w_full().center().child(manija))
        .child(
            row()
                .w_full()
                .h(52.0)
                .pl(20.0)
                .pr(8.0)
                .center_y()
                .child(
                    text("Quote")
                        .role("heading")
                        .font(letra(18.0, 23.0, 800.0))
                        .color(c.foreground),
                )
                .child(spacer())
                .child(cerrar),
        )
        .touch_drag_axis(false)
        .on_drag(bajar)
        // Si no, al abrirse toma el foco el campo y sale el teclado.
        .focusable(true)
        .autofocus()
        .no_focus_ring()
}

pub fn ver(s: &App, e: &Comentario, t: &Tema) -> El {
    let c = &t.c;
    let cuerpo = letra(16.0, 23.0, 400.0);
    let gris = c.muted_foreground;
    let antes = antes(&e.cita.prefix);
    let desde = antes.len();
    let hasta = desde + e.cita.text.len();
    let lo_suyo = Span {
        color: Some(c.foreground),
        weight: Some(500.0),
        ..Span::new(desde, hasta)
    };
    let citado = text(antes + &e.cita.text + &despues(&e.cita.suffix));
    let citado = row()
        .w_full()
        .padding(16.0)
        .gap(12.0)
        .items_stretch()
        .child(el().w(4.0).radius(2.0).fill(c.primary))
        .child(
            citado
                .font(cuerpo)
                .color(gris)
                .spans([lo_suyo])
                .wrap()
                .grow(1.0)
                .shrink()
                .min_w(0.0),
        );
    let campo = text_input(&e.texto, cuerpo)
        .key(COMENTAR)
        .label("Comment on quote")
        .placeholder("Add an optional comment…", gris)
        .color(c.foreground)
        .caret(c.foreground, c.primary.alpha(0.35))
        .no_focus_ring()
        .w_full()
        .min_h(96.0)
        .px(16.0)
        .py(12.0)
        .return_inserts_newline(true)
        .on_edit_opt(|s: &mut App| s.citar.comentario.as_mut().map(|c| &mut c.texto));
    let comentario = col()
        .w_full()
        .gap(8.0)
        .child(
            text("Comment")
                .font(letra(14.0, 19.0, 500.0))
                .color(gris)
                .px(16.0),
        )
        .child(tarjeta(t).child(campo));
    let acciones = tarjeta(t)
        .child(renglon(
            "cita-ir",
            &i::IR_ALLA,
            "Go to message",
            c.foreground,
            t,
            |s, tx| s.ir_a_lo_citado(tx),
        ))
        .child(renglon(
            "cita-copiar",
            &i::COPIAR,
            "Copy quote",
            c.foreground,
            t,
            |s, tx| s.copiar_lo_citado(tx),
        ))
        .child(renglon(
            "cita-sacar",
            &i::BORRAR,
            "Remove from draft",
            c.error_foreground,
            t,
            |s, _| s.sacar_cita(),
        ));
    let [teclado, gestos] = s.tapado_abajo();
    let hoja = col()
        .key("cita")
        .role("dialog")
        .label("Quote")
        .w_full()
        .max_w(640.0)
        .max_h(s.alto.get() * 0.95)
        .corners([28.0, 28.0, 0.0, 0.0])
        .fill(c.background)
        .shadow(0.0, 32.0, Color::BLACK.alpha(0.4))
        .child(cabecera(t))
        .child(
            col()
                .key("cita-rollo")
                .w_full()
                .shrink()
                .min_h(0.0)
                .px(20.0)
                .pt(12.0)
                .pb(gestos.max(20.0))
                .gap(24.0)
                .scroll(ScrollSpec::default())
                .child(tarjeta(t).clip_rounded(16.0).child(citado))
                .child(comentario)
                .child(acciones),
        )
        .live_offset(s.citar.hoja.0.smooth(rune::Spring::new(0.3, 0.0)))
        .transition(Transition::offset(0.0, 500.0))
        .modal_tx(true, |s: &mut App, tx: &mut Tx| s.guardar_comentario(tx));
    col()
        .key("cita-velo")
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .pb(teclado)
        .fill(Color::BLACK.alpha(0.5))
        .transition(Transition::opacity())
        .child(spacer())
        .child(row().w_full().justify_center().child(hoja))
}
