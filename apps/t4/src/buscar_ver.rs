//! La barrita de buscar en el hilo (`chat/ThreadFindBar.tsx` y `ui/input-group.tsx` de T3 Code, MIT).

use rune::{Cursor, El, Icon, Transition, Tx, icon, row, text, text_input};

use crate::app::App;
use crate::buscar::{Abierta, BUSCAR};
use crate::detalles::{FICHA, ORILLA};
use crate::iconos as i;
use crate::tema::{Tema, sm, xs};

/// Lo que dice al lado del campo.
pub fn cuenta(a: &Abierta) -> String {
    if a.fallo {
        "Search failed".into()
    } else if a.que().is_empty() {
        String::new()
    } else {
        match &a.hallado {
            None => "Searching…".into(),
            Some(f) if f.total == 0 => "0/0".into(),
            Some(f) => format!("{}/{}", f.index + 1, f.total),
        }
    }
}

fn boton(
    clave: &'static str,
    dibujo: &'static Icon,
    dice: &'static str,
    sirve: bool,
    hace: fn(&mut App, &mut Tx),
    t: &Tema,
) -> El {
    let b = row()
        .key(clave)
        .role("button")
        .label(dice)
        .help(dice)
        .size(24.0, 24.0)
        .radius(12.0)
        .center()
        .preserve_focus_on_press(true)
        .child(icon(dibujo, 14.0).color(t.c.foreground.alpha(if sirve { 0.8 } else { 0.4 })));
    if !sirve {
        return b.disabled(true).focusable(false);
    }
    b.cursor(Cursor::Pointer)
        .hover_fill(t.c.accent)
        .on_press(move |s: &mut App, tx: &mut Tx| hace(s, tx))
}

pub fn barrita(s: &App, t: &Tema) -> Option<El> {
    let a = s.buscar.abierta.as_ref()?;
    let c = &t.c;
    let hay = a.hallado.as_ref().is_some_and(|f| f.total > 0);
    let ninguna = !a.que().is_empty() && !hay && !a.buscando() && !a.fallo;
    let campo = text_input(&a.texto, sm(400.0))
        .key(BUSCAR)
        .label("Find in thread")
        .placeholder("Find in thread", c.muted_foreground.alpha(0.72))
        .color(c.foreground)
        .caret(c.foreground, c.primary.alpha(0.35))
        .spellcheck(false)
        .no_focus_ring()
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .on_edit_opt(|s: &mut App| s.buscar.abierta.as_mut().map(|a| &mut a.texto))
        .on_input_change(|s: &mut App, tx: &mut Tx| s.escribio_en_busqueda(tx))
        .on_input_key(|s: &mut App, ev, tx| s.tecla_en_busqueda(ev, tx));
    let cuantas = row()
        .key("buscar-cuenta")
        .role("status")
        .label(cuenta(a))
        .min_w(40.0)
        .center()
        .child(
            text(cuenta(a))
                .font(xs(400.0).features("\"tnum\""))
                .color(if ninguna {
                    c.error_foreground
                } else {
                    c.muted_foreground
                }),
        );
    let otra_vez = a.fallo.then(|| {
        row()
            .key("buscar-de-nuevo")
            .role("button")
            .label("Retry")
            .h(24.0)
            .px(8.0)
            .radius(12.0)
            .center()
            .cursor(Cursor::Pointer)
            .hover_fill(c.accent)
            .on_press(|s: &mut App, tx: &mut Tx| s.reintentar_busqueda(tx))
            .child(text("Retry").font(xs(500.0)).color(c.foreground))
    });
    let botones = row()
        .gap(2.0)
        .center_y()
        .child(cuantas)
        .children(otra_vez)
        .child(boton(
            "buscar-anterior",
            &i::ARRIBA,
            "Previous match",
            hay,
            |s, tx| s.pasar_a_otra(-1, tx),
            t,
        ))
        .child(boton(
            "buscar-siguiente",
            &i::ABAJO,
            "Next match",
            hay,
            |s, tx| s.pasar_a_otra(1, tx),
            t,
        ))
        .child(boton(
            "buscar-cerrar",
            &i::CERRAR,
            "Close find",
            true,
            App::cerrar_busqueda,
            t,
        ));
    let ancho = FICHA.min(s.ancho_chat() - 2.0 * ORILLA);
    Some(
        row()
            .key("buscar")
            .role("search")
            .label("Find in thread")
            .pin(None, Some(52.0 + ORILLA), Some(ORILLA), None)
            // Si entra fundiéndose, lo de atrás no se desenfoca hasta que termina.
            .transition(Transition::none())
            .w(ancho)
            .h(36.0)
            .pl(16.0)
            .pr(5.0)
            .gap(6.0)
            .center_y()
            .radius(16.0)
            .fill(c.card.alpha(0.84))
            .backdrop_blur(12.0)
            .border(1.0, c.foreground.alpha(0.18))
            // Tocar la barrita no toca el chat de atrás.
            .on_press(|_: &mut App, tx: &mut Tx| tx.focus(BUSCAR, false))
            .child(campo)
            .child(botones),
    )
}
