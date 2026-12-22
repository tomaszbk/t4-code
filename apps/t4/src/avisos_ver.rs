//! Los carteles de la app cuando un hilo que no se está mirando termina o pide algo, con el diseño de
//! los de T3 Code (MIT): `apps/web/src/components/ui/toast.tsx`.

use rune::{Color, Cursor, El, Icon, Tx, col, icon, row, text};
use t3_state::sidebar::Status;

use crate::app::App;
use crate::avisos::{Cartel, Clase};
use crate::barra::boton;
use crate::iconos as i;
use crate::tema::{Tema, chico, sm};

fn signo(c: &Cartel, t: &Tema) -> (&'static Icon, Color) {
    let k = &t.c;
    match (c.aviso.clase, c.aviso.estado) {
        (Clase::Termino, _) => (&i::ISSUE_CERRADO, k.success_foreground),
        (_, Status::Approval) => (&i::ESCUDO, k.warning_foreground),
        (_, Status::Limited) => (&i::ALERTA, k.warning_foreground),
        (_, Status::Failed) => (&i::ALERTA, k.error_foreground),
        _ => (&i::MENSAJE, k.info_foreground),
    }
}

fn cartel(c: &Cartel, ancho: f32, t: &Tema) -> El {
    let k = &t.c;
    let id = c.id;
    let key = c.aviso.key.clone();
    let (dibujo, color) = signo(c, t);
    row()
        .key(format!("cartel-{id}"))
        .role("status")
        .label(format!("{}: {}", c.aviso.titulo, c.aviso.detalle))
        .w(ancho)
        .pl(14.0)
        .pr(8.0)
        .py(12.0)
        .gap(10.0)
        .radius(10.0)
        .fill(k.background)
        .border(1.0, k.border)
        .shadow(
            8.0,
            24.0,
            Color::BLACK.alpha(if t.oscuro { 0.5 } else { 0.12 }),
        )
        .child(icon(dibujo, 16.0).color(color).mt(2.0).shrink_by(0.0))
        .child(
            col()
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .gap(2.0)
                .child(text(c.aviso.titulo).font(sm(500.0)).color(k.foreground))
                .child(
                    chico(c.aviso.detalle.clone(), 400.0)
                        .color(k.muted_foreground)
                        .truncate()
                        .w_full(),
                )
                .child(
                    row().mt(6.0).child(
                        row()
                            .key(format!("cartel-abrir-{id}"))
                            .role("button")
                            .label("Open thread")
                            .h(24.0)
                            .px(8.0)
                            .radius(6.0)
                            .center()
                            .border(1.0, k.input)
                            .cursor(Cursor::Pointer)
                            .hover_fill(k.accent)
                            .on_press(move |s: &mut App, tx: &mut Tx| s.abrir(&key, tx))
                            .child(chico("Open thread", 500.0).color(k.foreground)),
                    ),
                ),
        )
        .child(
            boton(format!("cartel-cerrar-{id}"), &i::CERRAR, "Dismiss", t)
                .w(24.0)
                .h(24.0)
                .on_press(move |s: &mut App, _: &mut Tx| s.avisos.carteles.retain(|c| c.id != id)),
        )
}

/// El más nuevo, arriba.
pub fn ver(s: &App) -> Option<El> {
    let todos = &s.avisos.carteles;
    let t = s.tema();
    let mut fijos = crate::eco_ver::pedidos(s, t);
    fijos.extend(crate::barra_acciones_ver::carteles(s, t));
    (!todos.is_empty() || !fijos.is_empty()).then(|| {
        col()
            .key("carteles")
            .pin(None, Some(12.0), Some(12.0), None)
            .gap(8.0)
            .paint_order(3)
            .children(fijos)
            .children(todos.iter().rev().map(|c| cartel(c, s.cabe(356.0), t)))
    })
}
