//! Los mensajes en espera y los que se están mandando, arriba de la caja. De
//! `apps/web/src/components/chat/QueuedRunsControl.tsx` de T3 Code (MIT), que los pone al final del
//! hilo: acá quedan siempre a la vista.

use rune::{Cursor, El, Icon, ScrollSpec, Tx, col, el, icon, row, text};
use t3_actions::mentions::plain;
use t3_actions::{Queued, SendNow};
use t3_state::sidebar::ThreadKey;

use crate::app::App;
use crate::compositor::{Envio, Paso};
use crate::iconos as i;
use crate::tema::{Tema, chico, sm};

const A_LA_VISTA: usize = 3;

fn globo(dice: &str, borde: rune::Color, tinta: rune::Color) -> El {
    el().max_w_frac(0.8)
        // En T3 el borde suma al relleno.
        .px(13.0)
        .py(9.0)
        .radius(16.0)
        .border(1.0, borde)
        .border_dash(3.0, 3.0)
        .child(
            text(dice.to_owned())
                .font(sm(400.0))
                .color(tinta)
                .wrap_anywhere()
                .max_lines(8),
        )
}

fn tecla(dibujo: El, t: &Tema) -> El {
    row()
        .size(20.0, 20.0)
        .radius(4.0)
        .center()
        .fill(t.c.foreground.alpha(0.07))
        .child(dibujo.color(t.c.muted_foreground))
}

/// Un botón chico de los de abajo de cada mensaje. Sin `accion`, apagado.
fn chiquito(clave: String, dice: &str, dibujo: &'static Icon, activo: bool, t: &Tema) -> El {
    let b = row()
        .key(clave)
        .role("button")
        .label(dice.to_owned())
        .help(dice.to_owned())
        .h(24.0)
        .min_w(24.0)
        .px(5.0)
        .gap(4.0)
        .radius(6.0)
        .center()
        .preserve_focus_on_press(true)
        .child(icon(dibujo, 14.0).color(t.c.muted_foreground));
    match activo {
        true => b.cursor(Cursor::Pointer).hover_fill(t.c.accent),
        false => b.disabled(true).opacity(0.4),
    }
}

fn fila(s: &App, i_: usize, q: &Queued, total: usize, opera: bool, t: &Tema) -> El {
    let c = &t.c;
    let e = s.escrito();
    let editando = e.edicion.as_ref().filter(|ed| ed.run == q.run);
    let libre = !e.ocupados.contains(&q.run);
    let run = || q.run.clone();
    let mut abajo = row().h(24.0).gap(2.0).pr(4.0).center_y();
    if !libre || editando.is_some_and(|ed| ed.guardando) {
        abajo = abajo
            .child(icon(&i::RELOJ, 12.0).color(c.muted_foreground))
            .child(chico("Saving", 400.0).color(c.muted_foreground).px(4.0));
    } else if editando.is_some() {
        abajo = abajo
            .child(
                chico("Editing in the composer", 400.0)
                    .color(c.foreground)
                    .px(4.0),
            )
            .child(
                row()
                    .key("dejar-edicion")
                    .role("button")
                    .label("Cancel editing queued message")
                    .h(24.0)
                    .px(8.0)
                    .radius(6.0)
                    .center_y()
                    .cursor(Cursor::Pointer)
                    .hover_fill(c.accent)
                    .preserve_focus_on_press(true)
                    .on_press(|s: &mut App, _: &mut Tx| s.dejar_edicion())
                    .child(chico("Cancel", 500.0).color(c.foreground)),
            );
    } else if opera {
        if total > 1 {
            let mover = |arriba: bool| {
                let (clave, dice, dibujo) = match arriba {
                    true => ("subir", "Move up", &i::ARRIBA),
                    false => ("bajar", "Move down", &i::ABAJO),
                };
                let puede = if arriba { i_ > 0 } else { i_ + 1 < total };
                let quien = run();
                let b = chiquito(format!("{clave}-{quien}"), dice, dibujo, puede, t);
                match puede {
                    true => b.on_press(move |s: &mut App, _: &mut Tx| {
                        if !arriba && i_ + 2 >= A_LA_VISTA {
                            s.comp.cola_entera = true;
                        }
                        s.mover_en_cola(&quien, arriba)
                    }),
                    false => b,
                }
            };
            abajo = abajo.child(
                row()
                    .group_opacity(0.0, 1.0)
                    .child(mover(true))
                    .child(mover(false)),
            );
        }
        if let Some(como) = q.send_now {
            let quien = run();
            let dice = match como {
                SendNow::Start => "Start a turn with this message",
                SendNow::Steer => "Send into the current turn",
                SendNow::SkipCompaction => "Skip compaction and send this message",
            };
            abajo = abajo.child(
                chiquito(format!("ya-{quien}"), dice, &i::ENVIAR, true, t)
                    .child(chico("Send now", 500.0).color(c.muted_foreground))
                    .children((i_ == 0).then(|| {
                        row()
                            .gap(4.0)
                            .child(tecla(chico("⌃", 500.0), t))
                            .child(tecla(icon(&i::INTRO, 12.0), t))
                    }))
                    .on_press(move |s: &mut App, _: &mut Tx| s.enviar_ya(&quien)),
            );
        }
        let quien = run();
        abajo = abajo.child(match q.from_guest {
            true => chiquito(
                format!("editar-{quien}"),
                "A guest wrote this message: it cannot be edited",
                &i::LAPIZ,
                false,
                t,
            ),
            false => chiquito(
                format!("editar-{quien}"),
                "Edit in the composer",
                &i::LAPIZ,
                true,
                t,
            )
            .on_press(move |s: &mut App, tx: &mut Tx| s.editar_en_cola(&quien, tx)),
        });
        let quien = run();
        abajo = abajo.child(
            chiquito(
                format!("sacar-{quien}"),
                "Remove from queue",
                &i::CERRAR,
                true,
                t,
            )
            .on_press(move |s: &mut App, _: &mut Tx| s.sacar_de_cola(&quien)),
        );
    }
    // En solo lectura no hay nada que ofrecer abajo.
    let abajo = (opera || !libre || editando.is_some()).then_some(abajo);
    let (borde, tinta) = match editando {
        Some(_) => (c.primary.alpha(0.6), c.foreground),
        None => (c.muted_foreground.alpha(0.4), c.muted_foreground),
    };
    let dice = match (q.text.is_empty(), q.attachments.len()) {
        (true, 1) => "1 attachment".to_owned(),
        (true, n) => format!("{n} attachments"),
        (false, _) => plain(&q.text),
    };
    col()
        .key(format!("cola-{}", q.run))
        .role("listitem")
        .label(format!("Queued message {} of {total}, not sent", i_ + 1))
        .w_full()
        .items_end()
        .gap(4.0)
        .hover_group()
        .child(globo(&dice, borde, tinta))
        .children(abajo)
}

/// Uno que salió de acá y el hilo todavía no muestra.
fn saliendo(e: &Envio, empieza: bool, volviendo: bool, t: &Tema) -> El {
    let c = &t.c;
    let (dibujo, dice, tinta) = match e.paso {
        Paso::Duda(_) => (
            &i::SIN_CONEXION,
            "Not confirmed yet. It will be checked when the connection is back, and never sent twice.",
            c.warning_foreground,
        ),
        _ if volviendo => (
            &i::RELOJ,
            "Sends when the rewind finishes",
            c.muted_foreground,
        ),
        _ if e.subiendo() => (&i::ADJUNTAR, "Uploading attachments", c.muted_foreground),
        _ if empieza => (&i::RELOJ, "Starting the thread", c.muted_foreground),
        _ => (&i::RELOJ, "Sending", c.muted_foreground),
    };
    col()
        .key(format!("envio-{}", e.id))
        .role("status")
        .w_full()
        .items_end()
        .gap(4.0)
        .children((!e.texto.is_empty()).then(|| {
            globo(
                &plain(&e.texto),
                c.muted_foreground.alpha(0.4),
                c.muted_foreground,
            )
        }))
        .children((e.con > 0).then(|| {
            let cuantos = match e.con {
                1 => "1 attachment".to_owned(),
                n => format!("{n} attachments"),
            };
            chico(cuantos, 400.0).color(c.muted_foreground).pr(4.0)
        }))
        .child(
            row()
                .h(24.0)
                .gap(6.0)
                .pr(4.0)
                .center_y()
                .child(icon(dibujo, 12.0).color(tinta))
                .child(chico(dice, 400.0).color(tinta)),
        )
}

pub fn ver(s: &App, key: &ThreadKey, opera: bool, t: &Tema) -> Option<El> {
    let cola = &s.comp.datos.turno.queue;
    let mut filas: Vec<El> = s
        .comp
        .a_la_vista(key, s.reloj)
        .map(|e| {
            let volviendo = e.salida.is_some() && s.escrito().volviendo.is_some();
            saliendo(e, s.borrador().is_some(), volviendo, t)
        })
        .collect();
    let larga = cola.len() > A_LA_VISTA;
    let cuantas = match larga && !s.comp.cola_entera {
        true => A_LA_VISTA - 1,
        false => cola.len(),
    };
    let en_cola = cola.iter().enumerate().take(cuantas);
    filas.extend(en_cola.map(|(n, q)| fila(s, n, q, cola.len(), opera, t)));
    if filas.is_empty() {
        return None;
    }
    let mas = larga.then(|| {
        let abierta = s.comp.cola_entera;
        let dice = match abierta {
            true => "Show fewer".to_owned(),
            false => format!("Show all {} queued", cola.len()),
        };
        let dibujo = if abierta { &i::ARRIBA } else { &i::ABAJO };
        row()
            .key("cola-entera")
            .role("button")
            .label(dice.clone())
            .expanded(abierta)
            .self_end()
            .pr(4.0)
            .gap(4.0)
            .center_y()
            .cursor(Cursor::Pointer)
            .preserve_focus_on_press(true)
            .on_press(|s: &mut App, _: &mut Tx| s.comp.cola_entera ^= true)
            .child(chico(dice, 400.0).color(t.c.muted_foreground))
            .child(icon(dibujo, 14.0).color(t.c.muted_foreground))
    });
    Some(
        col()
            .key("cola")
            .role("list")
            .label(format!("{} queued messages", cola.len()))
            .w_full()
            .max_h(280.0)
            .scroll(ScrollSpec::default())
            .child(col().w_full().gap(12.0).children(filas).children(mas)),
    )
}
