//! El dibujo de lo que los agentes piden. Medidas y textos de `apps/web/src/components/chat/
//! {TimelinePendingApprovalRow,ComposerPendingApprovalActions,ChildThreadApprovals,ApprovalText,
//! ComposerPendingUserInputPanel,ComposerPrimaryActions,SecretRequestCard,ProviderSubagentBar}.tsx` de
//! T3 Code (MIT).
//!
//! Diferencia: T3 dibuja las aprobaciones y los secretos propios adentro del hilo. Acá van arriba del
//! compositor, donde T3 pone los de los subagentes, así están a la vista aunque se esté leyendo otra
//! parte.

use std::ops::Range;

use rune::{
    Color, Cursor, El, HasPopup, Icon, Link, ScrollSpec, Span, Tx, col, el, icon, rich, row,
    secret_edit_access_opt, secret_input, spacer, text, text_input,
};
use t3_actions::requests::{Approval, ApprovalOption, Decision, Questions, SecretRequest};
use t3_actions::reveal::reveal;
use t3_state::sidebar::ThreadKey;

use crate::app::App;
use crate::barra::{Cifras, abrir_url};
use crate::compositor::Traba;
use crate::compositor_ver::{capa, controles, flotante, marca, marco};
use crate::iconos as i;
use crate::pedidos::{Clave, RESPONDER};
use crate::tema::{Tema, chico, letra, sm, xs};

enum Boton {
    Lleno,
    Borde,
    Callado,
}

/// El texto de un botón: el color de la fila no le llega.
fn dicho(dice: &str, como: &Boton, t: &Tema) -> El {
    text(dice.to_owned()).font(sm(500.0)).color(match como {
        Boton::Lleno => Color::WHITE,
        Boton::Borde => t.c.foreground,
        Boton::Callado => t.c.muted_foreground,
    })
}

/// `Button` de tamaño `sm`.
fn boton(clave: String, dice: &str, como: Boton, activo: bool, t: &Tema) -> El {
    let c = &t.c;
    let b = row()
        .key(clave)
        .role("button")
        .label(dice.to_owned())
        .min_h(28.0)
        .px(9.0)
        .gap(6.0)
        .radius(8.0)
        .center();
    let b = match como {
        Boton::Lleno => b.fill(c.primary).color(Color::WHITE),
        Boton::Borde => b
            .fill(match t.oscuro {
                true => capa(c.input, 0.32),
                false => c.card,
            })
            .border(1.0, c.input)
            .color(c.foreground),
        Boton::Callado => b.color(c.muted_foreground),
    };
    match (activo, como) {
        (false, _) => b.disabled(true).opacity(0.64),
        (_, Boton::Lleno) => b.cursor(Cursor::Pointer).hover_brightness(1.08),
        (_, Boton::Borde | Boton::Callado) => b.cursor(Cursor::Pointer).hover_fill(c.accent),
    }
}

fn falla(clave: &Clave, s: &App, t: &Tema) -> Option<El> {
    let dice = s.ped.errores.get(clave)?;
    Some(
        text(dice.clone())
            .key(format!("falla-{}", clave.1))
            .role("alert")
            .font(xs(400.0))
            .color(t.c.error_foreground)
            .wrap()
            .w_full(),
    )
}

fn apagado(dice: impl Into<String>, t: &Tema) -> El {
    text(dice.into())
        .font(xs(400.0))
        .color(t.c.muted_foreground)
        .wrap()
        .w_full()
}

// ---- aprobaciones ----

fn titulo_aprobacion(clase: &str) -> &'static str {
    match clase {
        "command" => "Command approval",
        "file-change" => "File change approval",
        "file-read" => "File read approval",
        "permission" => "App permission approval",
        "mcp-elicitation" => "App access approval",
        _ => "Approval",
    }
}

fn por_que_pregunta(motivo: &str) -> &'static str {
    match motivo {
        "ask_rule" => {
            "Full access skips approvals, but an ask rule in the agent's own settings matches this \
             action, so it still asks. Remove or narrow that rule to stop these prompts."
        }
        _ => {
            "Full access skips approvals, but the agent still stops for a few safety checks of its own \
             that no setting can skip, such as a delete whose path it can't verify. T3 Code can't turn \
             these off, so check the request and approve it if it's what you expect."
        }
    }
}

/// Lo que se aprueba, con los caracteres que no se ven nombrados y resaltados.
fn detalle(clave: &Clave, a: &Approval, t: &Tema) -> El {
    let c = &t.c;
    let comando = a.kind == "command";
    let dice = match a.detail.trim().is_empty() {
        true => a.kind.as_str(),
        false => &a.detail,
    };
    let mut todo = String::new();
    let mut tramos = Vec::new();
    for (parte, oculto) in reveal(dice) {
        let desde = todo.len();
        todo.push_str(&parte);
        if oculto {
            let s = Span::new(desde, todo.len()).color(c.warning_foreground);
            tramos.push(s.bg(c.warning_surface, 2.0));
        }
    }
    // Unos 90 caracteres por renglón y ocho renglones a la vista.
    let renglones: usize = todo.lines().map(|l| l.chars().count() / 90 + 1).sum();
    let letra = match comando {
        true => letra(12.0, 20.0, 400.0).mono(),
        false => letra(12.0, 20.0, 400.0),
    };
    col()
        .w_full()
        .gap(6.0)
        .child(
            col()
                .key(format!("detalle-{}", clave.1))
                .w_full()
                .max_h(160.0)
                .scroll(ScrollSpec::default())
                .child(
                    rich(todo, tramos)
                        .font(letra)
                        .color(if comando {
                            c.foreground
                        } else {
                            c.muted_foreground
                        })
                        .wrap_anywhere()
                        .selectable(true)
                        .w_full(),
                ),
        )
        .children((renglones > 8).then(|| apagado("Scroll to read all of it.", t)))
}

fn opcion(clave: &Clave, o: &ApprovalOption, activo: bool, t: &Tema) -> El {
    let decision = o.decision;
    let como = match decision {
        Decision::Accept => Boton::Lleno,
        _ => Boton::Borde,
    };
    let letrero = dicho(&o.label, &como, t);
    let b = boton(
        format!("{}-{}", decision.as_str(), clave.1),
        &o.label,
        como,
        activo,
        t,
    )
    .children(
        o.warning
            .as_ref()
            .map(|_| icon(&i::ALERTA, 12.0).color(t.c.warning)),
    )
    .child(letrero);
    let b = match &o.warning {
        Some(w) => b.help(w.clone()).help_above(),
        None => b,
    };
    let quien = clave.clone();
    match activo {
        true => b.on_press(move |s: &mut App, tx: &mut Tx| {
            if !tx.key_repeat() {
                s.decidir(&quien, decision, None)
            }
        }),
        false => b,
    }
}

fn a_la_vista(o: &ApprovalOption) -> bool {
    matches!(o.decision, Decision::Accept | Decision::Decline)
}

fn opciones(s: &App, clave: &Clave, a: &Approval, t: &Tema) -> Vec<El> {
    let activo = a.answerable && !s.ped.esta_mandando(clave) && s.no_contesta(&clave.0).is_none();
    let mut todas: Vec<El> = a
        .options
        .iter()
        .filter(|o| a_la_vista(o))
        .map(|o| opcion(clave, o, activo, t))
        .collect();
    if a.options.iter().any(|o| !a_la_vista(o)) {
        let id = format!("mas-{}", clave.1);
        let b = boton(id, "More approval options", Boton::Borde, activo, t)
            .w(28.0)
            .px(0.0)
            .has_popup(HasPopup::Menu)
            .expanded(s.ped.menu.as_ref() == Some(clave))
            .child(icon(&i::MAS_OPCIONES, 16.0).color(t.c.muted_foreground));
        let quien = clave.clone();
        todas.push(match activo {
            true => b.on_press(move |s: &mut App, tx: &mut Tx| s.mas_opciones(quien.clone(), tx)),
            false => b,
        });
    }
    todas
}

/// Las otras respuestas de una aprobación.
pub fn menu(s: &App, t: &Tema) -> Option<El> {
    let c = &t.c;
    let clave = s.ped.menu.as_ref()?;
    let a = s.aprobacion(clave)?;
    let items = a.options.iter().filter(|o| !a_la_vista(o)).map(|o| {
        let (decision, quien) = (o.decision, clave.clone());
        let dice = match o.for_project {
            true => "Always allow in this project",
            false => &o.label,
        };
        let b = row()
            .key(format!("menu-{}", decision.as_str()))
            .role("menuitem")
            .label(dice.to_owned())
            .min_h(28.0)
            .px(8.0)
            .gap(8.0)
            .radius(6.0)
            .center_y()
            .cursor(Cursor::Pointer)
            .hover_fill(c.accent)
            .on_press(move |s: &mut App, tx: &mut Tx| {
                s.cerrar_menu(tx);
                s.decidir(&quien, decision, None);
            })
            .children(
                o.warning
                    .as_ref()
                    .map(|_| icon(&i::ALERTA, 12.0).color(c.warning)),
            )
            .child(text(dice.to_owned()).font(sm(400.0)).color(c.foreground));
        match &o.warning {
            Some(w) => b.help(w.clone()),
            None => b,
        }
    });
    Some(
        flotante("menu-aprobacion", format!("mas-{}", clave.1), t)
            .role("menu")
            .label("More approval options")
            .px(4.0)
            .py(4.0)
            .children(items),
    )
}

fn sin_agente(hijo: bool, t: &Tema) -> El {
    let dice = match hijo {
        true => "Provider process is gone. Interrupt or restart the child thread to respond.",
        false => "Provider process is gone. Interrupt or restart the run to respond.",
    };
    text(dice)
        .font(xs(400.0))
        .color(t.c.warning_foreground)
        .wrap()
        .w_full()
}

fn aprobacion(s: &App, clave: &Clave, a: &Approval, opera: bool, t: &Tema) -> El {
    let c = &t.c;
    col()
        .key(format!("aprobacion-{}", clave.1))
        .role("group")
        .label(titulo_aprobacion(&a.kind))
        .w_full()
        .gap(10.0)
        .px(12.0)
        .py(12.0)
        .radius(12.0)
        .fill(c.card)
        .border(1.0, capa(c.border, 0.6))
        .child(
            row()
                .w_full()
                .gap(8.0)
                .center_y()
                .child(icon(&i::PIDE, 16.0).color(c.warning))
                .child(
                    text(titulo_aprobacion(&a.kind))
                        .font(sm(500.0))
                        .color(c.foreground),
                )
                .children(a.app.as_ref().map(|app| {
                    chico(app.clone(), 400.0)
                        .color(c.muted_foreground)
                        .truncate()
                        .shrink()
                        .min_w(0.0)
                }))
                .child(spacer())
                .children(a.despite_full_access.as_ref().map(|m| {
                    chico("Why am I being asked this?", 400.0)
                        .key(format!("por-que-{}", clave.1))
                        .color(c.muted_foreground)
                        .help(por_que_pregunta(m).to_owned())
                        .help_above()
                })),
        )
        .child(
            el().w_full()
                .px(10.0)
                .py(8.0)
                .radius(8.0)
                .fill(c.background)
                .border(1.0, c.border)
                .child(detalle(clave, a, t)),
        )
        .children((!a.reason.trim().is_empty()).then(|| apagado(a.reason.clone(), t)))
        .children((!a.answerable).then(|| sin_agente(false, t)))
        .children(falla(clave, s, t))
        .children(opera.then(|| {
            row()
                .w_full()
                .gap(8.0)
                .justify_end()
                .children(opciones(s, clave, a, t))
        }))
}

fn abrir_hijo(id: &str, dice: &str, t: &Tema) -> El {
    let hijo = id.to_owned();
    text(dice.to_owned())
        .key(format!("abrir-{id}"))
        .role("link")
        .font(xs(500.0))
        .color(t.c.foreground)
        .cursor(Cursor::Pointer)
        .hover_brightness(0.8)
        .on_press(move |s: &mut App, tx: &mut Tx| s.abrir_subagente(&hijo, tx))
}

/// La de un subagente, que se contesta acá sin abrirlo.
fn aprobacion_ajena(
    s: &App,
    clave: &Clave,
    titulo: &str,
    a: &Approval,
    opera: bool,
    t: &Tema,
) -> El {
    let c = &t.c;
    let motivo = Some(a.reason.as_str()).filter(|r| !r.trim().is_empty());
    let motivos = [
        a.app.as_deref(),
        motivo,
        a.despite_full_access.as_deref().map(por_que_pregunta),
    ];
    col()
        .key(format!("aprobacion-{}", clave.1))
        .role("group")
        .label(format!("Approval from {titulo}"))
        .w_full()
        .gap(8.0)
        .px(12.0)
        .py(12.0)
        .radius(8.0)
        .fill(c.background)
        .border(1.0, c.border)
        .child(
            row()
                .w_full()
                .gap(12.0)
                .center_y()
                .child(
                    text(format!("Approval needed from {titulo}"))
                        .font(xs(500.0))
                        .color(c.foreground)
                        .truncate()
                        .shrink()
                        .min_w(0.0),
                )
                .child(spacer())
                .child(abrir_hijo(&clave.0.thread, "Open", t)),
        )
        .child(detalle(clave, a, t))
        .children(motivos.into_iter().flatten().map(|m| apagado(m, t)))
        .children((!a.answerable).then(|| sin_agente(true, t)))
        .children(opera.then(|| row().w_full().gap(8.0).children(opciones(s, clave, a, t))))
        .children(falla(clave, s, t))
}

// ---- secretos ----

/// `VARIABLE_NAME`: un pedido que se llama como una variable la muestra adelante del campo.
fn es_variable(s: &str) -> bool {
    let mayus = |b: u8| b.is_ascii_uppercase() || b == b'_';
    s.len() <= 48
        && s.bytes().next().is_some_and(mayus)
        && s.bytes().all(|b| mayus(b) || b.is_ascii_digit())
}

/// Las direcciones que aparecen en un texto, sin la puntuación que las sigue.
fn direcciones(texto: &str) -> Vec<Range<usize>> {
    let mut todas = Vec::new();
    let mut desde = 0;
    while let Some(n) = texto[desde..].find("http") {
        let inicio = desde + n;
        let resto = &texto[inicio..];
        if !resto.starts_with("https://") && !resto.starts_with("http://") {
            desde = inicio + 4;
            continue;
        }
        let corta = |c: char| c.is_whitespace() || "<>\"'`[]".contains(c);
        let mut url = &resto[..resto.find(corta).unwrap_or(resto.len())];
        while let Some(c) = url.chars().last() {
            let suelto = c == ')' && url.matches(')').count() > url.matches('(').count();
            if !".,;:!?*_".contains(c) && !suelto {
                break;
            }
            url = &url[..url.len() - 1];
        }
        todas.push(inicio..inicio + url.len());
        desde = inicio + url.len().max(4);
    }
    todas
}

fn sitio(url: &str) -> &str {
    let sin = url.split_once("://").map_or(url, |(_, r)| r);
    let hasta = sin.find(['/', '?', '#']).unwrap_or(sin.len());
    // Con un usuario adelante, el sitio de verdad es lo que sigue a la arroba.
    sin[..hasta].rsplit('@').next().unwrap_or(sin)
}

/// `secretRequestReasonParts`: el motivo, con la página dicha por su sitio. La dirección entera queda
/// en la ayuda.
fn motivo(r: &SecretRequest) -> (String, Option<(Range<usize>, String)>) {
    let dice = r.reason.trim();
    let todas = direcciones(dice);
    let url = r.url.clone().or_else(|| {
        let primera = &dice[todas.first()?.clone()];
        let unica = todas.iter().all(|d| dice[d.clone()] == *primera);
        unica.then(|| primera.to_owned())
    });
    let Some(url) = url.filter(|u| !sitio(u).is_empty()) else {
        return (dice.to_owned(), None);
    };
    let donde = todas.into_iter().find(|d| dice[d.clone()] == url);
    let (antes, despues) = match donde {
        Some(d) => (dice[..d.start].to_owned(), &dice[d.end..]),
        None if dice.is_empty() => (String::new(), ""),
        None => (format!("{dice} "), ""),
    };
    let nombre = format!("{} ↗", sitio(&url));
    let tramo = antes.len()..antes.len() + nombre.len();
    (format!("{antes}{nombre}{despues}"), Some((tramo, url)))
}

fn campo_secreto(s: &App, clave: &Clave, r: &SecretRequest, n: usize, t: &Tema) -> El {
    let c = &t.c;
    let f = &r.fields[n];
    let id = format!("secreto-{n}-{}", clave.1);
    let libre = !s.ped.esta_mandando(clave) && s.no_contesta(&clave.0).is_none();
    let sangra = r.fields.len() == 1 && es_variable(&r.label);
    let caja = row()
        .w_full()
        .h(32.0)
        .pl(11.0)
        .pr(3.0)
        .gap(8.0)
        .radius(8.0)
        .center_y()
        .cursor(Cursor::Text)
        .fill(match t.oscuro {
            true => capa(c.input, 0.32),
            false => c.card,
        })
        .border(
            1.0,
            match s.ped.errores.contains_key(clave) {
                true => c.error.alpha(0.6),
                false => c.input,
            },
        )
        .children(sangra.then(|| {
            row()
                .gap(12.0)
                .h_full()
                .center_y()
                .shrink()
                .min_w(0.0)
                .child(
                    text(r.label.clone())
                        .font(sm(400.0).mono())
                        .color(c.muted_foreground)
                        .truncate()
                        .shrink()
                        .min_w(0.0),
                )
                .child(el().w(1.0).h(20.0).fill(c.border))
        }));
    let Some(valor) = s.ped.campos(clave).get(n) else {
        return caja;
    };
    let ayuda = match f.placeholder.is_empty() && r.fields.len() == 1 {
        true => "Paste the secret",
        false => &f.placeholder,
    };
    let (q1, q2, q3, q4) = (clave.clone(), clave.clone(), clave.clone(), clave.clone());
    let foco = id.clone();
    let entrada = secret_input(valor, sm(400.0))
        .key(id)
        .label(f.label.clone())
        .placeholder(ayuda.to_owned(), c.muted_foreground)
        .color(c.foreground)
        .caret(c.foreground, c.primary.alpha(0.35))
        .no_focus_ring()
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .on_secret_edit_opt(secret_edit_access_opt(move |s: &mut App| {
            s.campo_secreto(&q1, n)
        }))
        .on_input_change(move |s: &mut App, _: &mut Tx| s.cambio_secreto(&q2))
        .on_submit(move |s: &mut App, tx: &mut Tx| {
            if !tx.key_repeat() {
                s.entregar_secreto(&q3)
            }
        });
    let entrada = if libre {
        entrada
    } else {
        entrada.disabled(true)
    };
    let ve = valor.is_revealed();
    let ojo = f.hidden.then(|| {
        el().key(format!("ver-{n}-{}", clave.1))
            .role("button")
            .label(format!("Show {}", f.label))
            .checked(ve)
            .w(24.0)
            .h(24.0)
            .radius(6.0)
            .center()
            .cursor(Cursor::Pointer)
            .hover_fill(c.accent)
            .preserve_focus_on_press(true)
            .on_press(move |s: &mut App, _: &mut Tx| s.mostrar_secreto(&q4, n))
            .child(icon(if ve { &i::OJO_TACHADO } else { &i::OJO }, 16.0).color(c.muted_foreground))
    });
    caja.on_press(move |_: &mut App, tx: &mut Tx| tx.focus(foco.clone(), false))
        .child(entrada)
        .children(ojo)
}

fn secreto(
    s: &App,
    clave: &Clave,
    de: Option<&str>,
    r: &SecretRequest,
    opera: bool,
    t: &Tema,
) -> El {
    let c = &t.c;
    let varios = r.fields.len() > 1;
    let (dice, enlace) = motivo(r);
    let (corto, largo) = match (r.readable, varios) {
        (false, _) => (
            "Hidden from agent",
            "Stored securely, never shown to the agent",
        ),
        (true, false) => (
            "Agent access for 24h",
            "Kept out of chat, in a private file this agent's commands can read for 24 hours",
        ),
        (true, true) => (
            "Agent access for 24h",
            "Kept out of chat, in private files this agent's commands can read for 24 hours",
        ),
    };
    let motivo = (!dice.is_empty()).then(|| {
        let tramos = enlace.iter().map(|(d, _)| {
            // Subraya el sitio y no la flecha.
            let sitio = d.end - " ↗".len();
            [
                Span::new(d.start, sitio)
                    .color(c.foreground)
                    .underline(c.foreground),
                Span::new(sitio, d.end).color(c.foreground),
            ]
        });
        let tramos = tramos.flatten();
        let e = rich(dice, tramos.collect())
            .key(format!("motivo-{}", clave.1))
            .font(sm(400.0))
            .color(c.muted_foreground)
            .px(4.0)
            .wrap()
            .selectable(true)
            .w_full();
        match enlace.clone() {
            Some((d, url)) => e
                .link(Link::new(d, url.clone()).help(url))
                .on_link(|_: &mut App, url: &str, tx: &mut Tx| abrir_url(url, tx)),
            None => e,
        }
    });
    let libre = !s.ped.esta_mandando(clave) && s.no_contesta(&clave.0).is_none();
    let guarda = libre && s.secreto_completo(clave, r);
    let (q1, q2) = (clave.clone(), clave.clone());
    let guardar = boton(
        format!("guardar-{}", clave.1),
        "Save securely",
        Boton::Lleno,
        guarda,
        t,
    )
    .min_h(32.0)
    .px(11.0)
    .child(dicho("Save securely", &Boton::Lleno, t));
    let negar = boton(
        format!("negar-{}", clave.1),
        "Decline",
        Boton::Callado,
        libre,
        t,
    )
    .min_h(32.0)
    .px(11.0)
    .child(dicho("Decline", &Boton::Callado, t));
    let botones = row()
        .gap(4.0)
        .center_y()
        .child(match guarda {
            true => guardar.on_press(move |s: &mut App, _: &mut Tx| s.entregar_secreto(&q1)),
            false => guardar,
        })
        .child(match libre {
            true => negar.on_press(move |s: &mut App, _: &mut Tx| s.negar_secreto(&q2)),
            false => negar,
        });
    let abajo = match (opera, varios) {
        (false, _) => None,
        (true, false) => Some(
            row()
                .w_full()
                .gap(6.0)
                .center_y()
                .child(
                    el().grow(1.0)
                        .shrink()
                        .min_w(160.0)
                        .child(campo_secreto(s, clave, r, 0, t)),
                )
                .child(botones),
        ),
        (true, true) => {
            let campos = r.fields.iter().enumerate().map(|(n, f)| {
                let dice = match f.optional {
                    true => format!("{} (optional)", f.label),
                    false => f.label.clone(),
                };
                col()
                    .w_full()
                    .gap(4.0)
                    .child(chico(dice, 500.0).color(c.muted_foreground).px(4.0))
                    .child(campo_secreto(s, clave, r, n, t))
            });
            Some(
                col()
                    .w_full()
                    .gap(8.0)
                    .children(campos)
                    .child(row().w_full().justify_end().child(botones)),
            )
        }
    };
    col()
        .key(format!("secreto-{}", clave.1))
        .role("group")
        .label(r.label.clone())
        .w_full()
        .px(4.0)
        .py(4.0)
        .radius(12.0)
        .fill(c.card)
        .border(1.0, capa(c.border, 0.6))
        .child(
            row()
                .w_full()
                .min_h(36.0)
                .px(10.0)
                .py(6.0)
                .gap(8.0)
                .center_y()
                .child(icon(&i::LLAVE, 16.0).color(c.warning))
                .child(
                    text(match de {
                        Some(de) => format!("{} · {de}", r.label),
                        None => r.label.clone(),
                    })
                    .font(sm(500.0))
                    .color(c.foreground)
                    .truncate()
                    .shrink()
                    .min_w(0.0),
                )
                .child(spacer())
                .child(
                    row()
                        .key(format!("privado-{}", clave.1))
                        .label(largo)
                        .help(largo)
                        .help_above()
                        .gap(6.0)
                        .center_y()
                        .child(icon(&i::ESCUDO, 14.0).color(c.muted_foreground))
                        .child(chico(corto, 400.0).color(c.muted_foreground)),
                )
                .children(de.map(|_| abrir_hijo(&clave.0.thread, "Open", t).ml(6.0))),
        )
        .child(
            col()
                .w_full()
                .gap(10.0)
                .px(10.0)
                .pt(8.0)
                .pb(10.0)
                .radius(8.0)
                .fill(c.background)
                .border(1.0, c.border)
                .children(motivo)
                .children(abajo)
                .children(falla(clave, s, t).map(|e| e.px(4.0))),
        )
}

// ---- todo junto ----

fn renglon(clave: String, dibujo: &'static Icon, dice: String, mas: Option<El>, t: &Tema) -> El {
    let c = &t.c;
    row()
        .key(clave)
        .role("status")
        .w_full()
        .px(12.0)
        .py(8.0)
        .gap(8.0)
        .radius(8.0)
        .center_y()
        .fill(c.background)
        .border(1.0, c.border)
        .child(icon(dibujo, 14.0).color(c.info_foreground))
        .child(
            text(dice)
                .font(xs(400.0))
                .color(c.muted_foreground)
                .wrap()
                .shrink()
                .min_w(0.0),
        )
        .children(mas)
}

/// Las tarjetas que van arriba del compositor.
pub fn tarjetas(s: &App, t: &Tema) -> Option<El> {
    let key = s.activo.as_ref()?;
    let ped = &s.ped;
    let opera = |k: &ThreadKey| s.comp.traba(k) != Some(Traba::SoloLectura);
    let mut todas = Vec::new();
    for a in &ped.propios.approvals {
        let clave = (key.clone(), a.id.clone());
        if !ped.escondido(&clave) {
            todas.push(aprobacion(s, &clave, a, opera(key), t));
        }
    }
    for r in &ped.propios.secrets {
        let clave = (key.clone(), r.item.clone());
        if !ped.escondido(&clave) {
            todas.push(secreto(s, &clave, None, r, opera(key), t));
        }
    }
    let solo_mira = !opera(key) && !ped.propios.questions.is_empty();
    if solo_mira {
        let dice = "The agent asked a question. This session cannot answer it.".to_owned();
        todas.push(renglon("pregunta-ajena".into(), &i::MENSAJE, dice, None, t));
    }
    if !ped.propios.links.is_empty() || !ped.propios.others.is_empty() {
        let dice = "This thread is waiting for something T4 cannot answer yet. Open it in T3 Code.";
        todas.push(renglon(
            "otro-pedido".into(),
            &i::ALERTA,
            dice.into(),
            None,
            t,
        ));
    }
    for h in &ped.hijos {
        let suya = ThreadKey {
            environment: key.environment.clone(),
            thread: h.thread.as_str().into(),
        };
        let de = |id: &str| (suya.clone(), id.to_owned());
        for a in &h.requests.approvals {
            let clave = de(&a.id);
            if !ped.escondido(&clave) {
                todas.push(aprobacion_ajena(s, &clave, &h.title, a, opera(key), t));
            }
        }
        for r in &h.requests.secrets {
            let clave = de(&r.item);
            if !ped.escondido(&clave) {
                todas.push(secreto(s, &clave, Some(&h.title), r, opera(key), t));
            }
        }
        if !h.requests.questions.is_empty() {
            let mas = abrir_hijo(&h.thread, "Open question", t);
            let dice = format!("Subagent needs input: {}", h.title);
            let id = format!("pregunta-{}", h.thread);
            todas.push(renglon(id, &i::MENSAJE, dice, Some(mas), t));
        }
    }
    if todas.is_empty() {
        return None;
    }
    Some(
        col()
            .key("pedidos")
            .w_full()
            .gap(8.0)
            .max_h((s.alto.get() * 0.45).min(360.0))
            .scroll(ScrollSpec::default())
            .children(todas),
    )
}

// ---- preguntas ----

fn redondel(marcada: bool, t: &Tema) -> El {
    let c = &t.c;
    let r = el().w(16.0).h(16.0).radius(8.0).center();
    match marcada {
        true => r
            .fill(c.primary)
            .child(el().w(6.0).h(6.0).radius(3.0).fill(Color::WHITE)),
        false => r
            .fill(if t.oscuro {
                capa(c.input, 0.32)
            } else {
                c.background
            })
            .border(1.0, c.foreground.alpha(0.55)),
    }
}

fn cuadrito(marcado: bool, t: &Tema) -> El {
    let c = &t.c;
    let r = el().w(16.0).h(16.0).radius(4.0).center();
    match marcado {
        true => r
            .fill(c.primary)
            .child(icon(&i::TILDE, 12.0).color(Color::WHITE)),
        false => r
            .fill(if t.oscuro {
                capa(c.input, 0.32)
            } else {
                c.background
            })
            .border(1.0, c.foreground.alpha(0.55)),
    }
}

/// La pregunta pegada arriba de la caja, y la caja para contestarla.
pub fn pregunta(s: &App, clave: &Clave, q: &Questions, traba: Option<&Traba>, t: &Tema) -> El {
    let c = &t.c;
    let Some(va) = s.ped.contestando(clave) else {
        return el();
    };
    let Some(una) = q.questions.get(va.cual) else {
        return el();
    };
    let mandando = s.ped.esta_mandando(clave);
    let cortado = matches!(traba, Some(Traba::SinConexion | Traba::SoloLectura));
    let libre = !mandando && !cortado && q.answerable;
    let varias = q.questions.len() > 1;
    let chiquito = |id: &'static str, dice: &'static str| {
        el().key(id)
            .role("button")
            .label(dice)
            .help(dice)
            .help_above()
            .w(24.0)
            .h(24.0)
            .radius(6.0)
            .center()
            .cursor(Cursor::Pointer)
            .hover_fill(c.accent)
            .preserve_focus_on_press(true)
    };
    let (dice, dibujo) = match va.plegada {
        true => ("Show the question and its options", &i::ARRIBA),
        false => ("Hide the question and its options", &i::ABAJO),
    };
    let cabeza = row()
        .key("pregunta-cabeza")
        .role("button")
        .label(dice)
        .expanded(!va.plegada)
        .w_full()
        .min_h(34.0)
        .pl(22.0)
        .pr(16.0)
        .gap(6.0)
        .center_y()
        .cursor(Cursor::Pointer)
        .preserve_focus_on_press(true)
        .on_press(|s: &mut App, _: &mut Tx| s.plegar_pregunta())
        .child(
            chico(una.header.clone(), 400.0)
                .color(c.muted_foreground)
                .truncate()
                .shrink()
                .min_w(0.0),
        )
        .children(va.plegada.then(|| {
            chico(
                format!("·  {}", crate::formato::una_linea(&una.text)),
                400.0,
            )
            .color(c.secondary_label)
            .truncate()
            .shrink()
            .min_w(0.0)
        }))
        .child(spacer())
        .children(varias.then(|| {
            chico(format!("{}/{}", va.cual + 1, q.questions.len()), 400.0)
                .color(c.muted_foreground)
                .cifras()
        }))
        .child(
            el().w(24.0)
                .h(24.0)
                .center()
                .child(icon(dibujo, 14.0).color(c.muted_foreground)),
        )
        .children(q.dismissible.then(|| {
            chiquito("descartar-pregunta", "Dismiss question without answering")
                .on_press(|s: &mut App, _: &mut Tx| s.descartar_pregunta())
                .child(icon(&i::CERRAR, 14.0).color(c.muted_foreground))
        }));
    let opciones = una.choices.iter().enumerate().map(|(n, o)| {
        let marcada = va.marcada(una, n);
        let tinta = match marcada {
            true => c.foreground,
            false => c.foreground.alpha(0.7),
        };
        let b = row()
            .key(format!("opcion-{n}"))
            .role(if una.multiple { "checkbox" } else { "radio" })
            .label(o.label.clone())
            .checked(marcada)
            .w_full()
            .py(6.0)
            .pl(6.0)
            .gap(10.0)
            .radius(6.0)
            .items_start()
            .preserve_focus_on_press(true)
            .child(el().h(20.0).center().child(match una.multiple {
                true => cuadrito(marcada, t),
                false => redondel(marcada, t),
            }))
            .child(
                col()
                    .grow(1.0)
                    .shrink()
                    .min_w(0.0)
                    .gap(2.0)
                    .child(
                        text(o.label.clone())
                            .font(sm(500.0))
                            .color(tinta)
                            .wrap()
                            .w_full(),
                    )
                    .children(
                        (!o.description.is_empty() && o.description != o.label).then(|| {
                            text(o.description.clone())
                                .font(letra(11.0, 16.0, 400.0))
                                .color(c.secondary_label)
                                .wrap()
                                .w_full()
                        }),
                    )
                    .children(o.preview.as_ref().map(|p| {
                        text(p.clone())
                            .font(xs(400.0).mono())
                            .color(c.foreground.alpha(0.7))
                            .wrap_anywhere()
                            .pt(4.0)
                            .w_full()
                    })),
            )
            .children((crate::TECLAS && n < 9).then(|| {
                // Con el foco en el campo, un número solo escribe: hace falta ⌥.
                let dice = match una.free_text {
                    true => format!("⌥{}", n + 1),
                    false => format!("{}", n + 1),
                };
                row()
                    .h(20.0)
                    .min_w(20.0)
                    .px(4.0)
                    .radius(4.0)
                    .center()
                    .fill(c.foreground.alpha(0.07))
                    .child(chico(dice, 500.0).color(c.muted_foreground))
            }));
        match libre {
            true => b
                .cursor(Cursor::Pointer)
                .hover_fill(capa(c.muted, 0.6))
                .on_press(move |s: &mut App, tx: &mut Tx| s.elegir_respuesta(n, tx)),
            false => b.disabled(true).opacity(0.5),
        }
    });
    let cuerpo = (!va.plegada).then(|| {
        col()
            .key(format!("pregunta-{}", una.id))
            .w_full()
            .max_h((s.alto.get() * if s.alto.get() < 480.0 { 0.3 } else { 0.4 }).min(384.0))
            .scroll(ScrollSpec::default())
            .pl(22.0)
            .pr(15.0)
            .pb(5.0)
            .child(
                text(una.text.clone())
                    .key("pregunta-texto")
                    .font(sm(400.0))
                    .color(c.foreground.alpha(0.85))
                    .pt(4.0)
                    .wrap()
                    .selectable(true)
                    .w_full(),
            )
            .child(
                col()
                    .role("group")
                    .w_full()
                    .mt(8.0)
                    .ml(-6.0)
                    .children(opciones),
            )
    });
    let cartel = col()
        .key("pregunta")
        .w_full()
        .px(4.0)
        .py(4.0)
        .corners([16.0, 16.0, 0.0, 0.0])
        .fill(t.compositor)
        .border_sides([1.0, 1.0, 0.0, 1.0], capa(c.border, 0.7))
        .child(cabeza)
        .children(cuerpo)
        .children((!q.answerable).then(|| {
            let dice = "The agent is no longer waiting for this answer.";
            apagado(dice, t).px(18.0).pb(6.0)
        }))
        .children(falla(clave, s, t).map(|e| e.px(18.0).pb(6.0)));
    col()
        .w_full()
        .children((!s.apretada()).then(|| row().w_full().px(22.0).child(cartel)))
        .child(responder(s, clave, q, libre, t))
}

/// La caja con el texto propio y los botones para avanzar.
fn responder(s: &App, clave: &Clave, q: &Questions, libre: bool, t: &Tema) -> El {
    let c = &t.c;
    let Some(va) = s.ped.contestando(clave) else {
        return el();
    };
    let una = &q.questions[va.cual];
    let ayuda = match (una.free_text, una.choices.is_empty()) {
        (false, _) => "Choose an option above",
        (true, true) => "Type your answer",
        (true, false) => "Type your own answer, or leave this blank to use the selected option",
    };
    let campo = match una.free_text {
        // Solo se elige: no hay dónde escribir.
        false => text(ayuda)
            .key("solo-elegir")
            .font(letra(14.0, 22.75, 400.0))
            .color(c.muted_foreground)
            .w_full()
            .min_h(s.minimo_de_lo_escrito()),
        true => text_input(&va.campo, letra(14.0, 22.75, 400.0))
            .key(RESPONDER)
            .label("Answer")
            .placeholder(ayuda, c.muted_foreground)
            .color(c.foreground)
            .caret(c.foreground, c.primary.alpha(0.35))
            .no_focus_ring()
            .w_full()
            .min_h(s.minimo_de_lo_escrito())
            .on_edit(App::respuesta_mut)
            .on_input_change(|s: &mut App, _: &mut Tx| s.respondio())
            .on_input_key(|s: &mut App, ev, tx| s.tecla_al_responder(ev, tx))
            // Vale lo mismo que al escribir un mensaje.
            .return_inserts_newline(s.ajustes.pref.send_shortcut.pide_cmd(&va.campo.text))
            .on_submit(|s: &mut App, tx: &mut Tx| {
                if !tx.key_repeat() {
                    s.seguir_preguntas();
                }
            }),
    };
    let ultima = va.cual + 1 == q.questions.len();
    let dice = match (s.ped.esta_mandando(clave), ultima) {
        (true, _) => "Submitting...",
        // La forma corta de T3, que es la que usa con este ancho.
        (_, false) => "Next",
        _ => "Submit",
    };
    let sigue = libre && va.se_puede_seguir(q);
    let siguiente = row()
        .key("siguiente-pregunta")
        .role("button")
        .label(dice)
        .h(28.0)
        .px(12.0)
        .radius(14.0)
        .center()
        .fill(c.primary)
        .preserve_focus_on_press(true)
        .child(text(dice).font(sm(500.0)).color(Color::WHITE));
    let siguiente = match sigue {
        true => siguiente
            .cursor(Cursor::Pointer)
            .hover_brightness(1.08)
            .on_press(|s: &mut App, _: &mut Tx| s.seguir_preguntas()),
        false => siguiente.disabled(true).opacity(0.64),
    };
    let anterior = (va.cual > 0).then(|| {
        let b = boton(
            "pregunta-anterior".into(),
            "Previous question",
            Boton::Borde,
            libre,
            t,
        )
        .w(28.0)
        .px(0.0)
        .preserve_focus_on_press(true)
        .child(icon(&i::IZQUIERDA, 14.0).color(c.foreground));
        match libre {
            true => b.on_press(|s: &mut App, _: &mut Tx| s.volver_pregunta()),
            false => b,
        }
    });
    let turno = &s.comp.datos.turno;
    let parar = (turno.can_interrupt || turno.stopping).then(|| {
        let dice = if turno.stopping {
            "Stopping"
        } else {
            "Stop generation"
        };
        let b = el()
            .key("parar")
            .role("button")
            .label(dice)
            .help(dice)
            .help_above()
            .w(28.0)
            .h(28.0)
            .radius(14.0)
            .center()
            .fill(c.error.alpha(0.9))
            .color(Color::WHITE)
            .preserve_focus_on_press(true)
            .child(icon(&i::PARAR, 12.0));
        match turno.stopping {
            true => b.disabled(true).opacity(0.5),
            false => b
                .cursor(Cursor::Pointer)
                .on_press(|s: &mut App, _: &mut Tx| s.parar()),
        }
    });
    let rollo = col()
        .key("responder-rollo")
        .w_full()
        .max_h(s.alto_de_lo_escrito())
        .scroll(ScrollSpec::default())
        .child(campo);
    marco(RESPONDER, t)
        .child(el().w_full().px(7.0).child(rollo))
        .child(
            row()
                .w_full()
                .h(32.0)
                .gap(6.0)
                .center_y()
                .child(spacer())
                .child(controles(s, t))
                .children(anterior)
                .child(siguiente)
                .children(parar),
        )
}

// ---- subagentes ----

fn duracion(ms: i64) -> String {
    let s = (ms / 1000).max(1);
    match s {
        0..60 => format!("{s}s"),
        60..3600 if s % 60 == 0 => format!("{}m", s / 60),
        60..3600 => format!("{}m {}s", s / 60, s % 60),
        _ => format!("{}h {}m", s / 3600, s / 60 % 60),
    }
}

/// `formatProviderSubagentStatus`.
pub fn como_va(i: &crate::pedidos::Interno, ahora: i64) -> String {
    let (dice, vivo) = match i.estado.as_str() {
        "" => return "Starting".into(),
        "idle" => ("Idle", false),
        "pending" | "running" => ("Working", true),
        "waiting" => ("Waiting", true),
        "completed" => ("Completed", false),
        "interrupted" => ("Interrupted", false),
        "failed" => ("Failed", false),
        _ => ("Cancelled", false),
    };
    match (vivo, i.desde, i.hasta) {
        (true, Some(desde), _) => format!("{dice} {}", duracion(ahora - desde)),
        (false, Some(desde), Some(hasta)) if i.estado == "completed" => {
            format!("{dice} in {}", duracion(hasta - desde))
        }
        _ => dice.into(),
    }
}

/// En lugar del compositor, para un subagente que corre adentro del proveedor.
pub fn subagente(s: &App, t: &Tema) -> El {
    let c = &t.c;
    let d = &s.comp.datos;
    let estado = s.ped.interno.as_ref();
    let estado = estado.map_or_else(String::new, |i| como_va(i, s.ahora_ms()));
    let dibujo = d.proveedor.as_ref().map(|p| {
        let forma = i::proveedor(&p.driver).unwrap_or(&i::AGENTE);
        icon(forma, 16.0).color(marca(&p.driver, t))
    });
    row()
        .key("subagente")
        .role("note")
        .w_full()
        .min_h(48.0)
        .py(8.0)
        .pl(20.0)
        .pr(8.0)
        .gap(12.0)
        .radius(16.0)
        .center_y()
        .fill(t.compositor)
        .border(1.0, c.border)
        .children(dibujo)
        .child(
            text(match d.modelo.is_empty() {
                true => "Subagent".to_owned(),
                false => d.modelo.clone(),
            })
            .font(sm(500.0))
            .color(c.foreground)
            .truncate()
            .shrink()
            .min_w(0.0),
        )
        .child(
            text(estado)
                .key("subagente-estado")
                .font(sm(400.0))
                .color(c.muted_foreground)
                .cifras(),
        )
        .child(spacer())
        .child(
            text("Runs on its own")
                .font(sm(400.0))
                .color(c.muted_foreground),
        )
        .children(s.ped.padre.as_ref().map(|_| {
            boton("abrir-padre".into(), "Open parent", Boton::Callado, true, t)
                .on_press(|s: &mut App, tx: &mut Tx| s.volver_al_padre(tx))
                .child(icon(&i::AL_PADRE, 16.0).color(c.foreground))
                .child(text("Open parent").font(sm(500.0)).color(c.foreground))
        }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use t3_actions::requests::SecretField;

    fn pedido(motivo: &str, url: Option<&str>) -> SecretRequest {
        SecretRequest {
            item: "i".into(),
            label: "TOKEN".into(),
            reason: motivo.into(),
            url: url.map(Into::into),
            fields: vec![SecretField {
                name: String::new(),
                label: "TOKEN".into(),
                placeholder: String::new(),
                hidden: true,
                optional: false,
            }],
            readable: false,
        }
    }

    #[test]
    fn el_motivo_nombra_el_sitio() {
        let dicho = |m: &str, u: Option<&str>| {
            let (dice, enlace) = motivo(&pedido(m, u));
            (dice, enlace.map(|(_, url)| url))
        };
        let url = "https://example.com/a?b=1";
        assert_eq!(
            dicho(&format!("Get it at {url}."), None),
            ("Get it at example.com ↗.".into(), Some(url.into()))
        );
        assert_eq!(
            dicho("Get it.", Some(url)),
            ("Get it. example.com ↗".into(), Some(url.into()))
        );
        // Dos distintas: no se elige una por el usuario.
        assert_eq!(dicho("http://a.test y http://b.test", None).1, None);
        assert_eq!(sitio("https://good.test@evil.test/x"), "evil.test");
        assert_eq!(dicho("nada", None), ("nada".into(), None));
    }

    #[test]
    fn nombres_de_variable() {
        assert!(es_variable("NPM_TOKEN") && es_variable("_A1"));
        assert!(!es_variable("Token") && !es_variable("1A") && !es_variable(""));
    }
}
