//! Eco en la pantalla: los pedidos de otras PC, y qué puede cada una adentro de su fila de Devices.

use rune::{Color, El, Tx, col, icon, row, spacer, text};
use t4_eco::{Answer, Ask, Computer, Want};

use crate::app::App;
use crate::devices::{Equipo, PorEco};
use crate::devices_ver::boton_texto;
use crate::eco::{pregunta, que_puede};
use crate::iconos as i;
use crate::navegador_vista::girando;
use crate::tema::{Tema, chico, letra, sm};

fn gris(dice: impl Into<String>, t: &Tema) -> El {
    chico(dice, 400.0)
        .color(t.c.muted_foreground)
        .wrap()
        .w_full()
}

/// Un pedido que espera respuesta. Se queda hasta que se conteste o venza.
fn pedido(n: usize, a: &Ask, ancho: f32, t: &Tema) -> El {
    let c = &t.c;
    let (titulo, detalle) = pregunta(a);
    let respuestas: &[(&str, &str, Answer)] = match a.what {
        Want::Pair { .. } => &[
            ("no", "Deny", Answer::No),
            ("siempre", "Pair", Answer::Always),
        ],
        _ => &[
            ("no", "Deny", Answer::No),
            ("una", "Allow once", Answer::Once),
            ("siempre", "Always allow", Answer::Always),
        ],
    };
    // Dar acceso no es lo que se ofrece primero: ninguno de esos botones se destaca.
    let vincula = matches!(a.what, Want::Pair { .. });
    let botones = respuestas.iter().map(|(clave, dice, como)| {
        let (a, como) = (a.clone(), *como);
        let f = move |s: &mut App, _: &mut Tx| s.contestar_eco(&a, como);
        boton_texto(
            format!("eco-{clave}-{n}"),
            dice,
            vincula && *clave == "siempre",
            t,
            f,
        )
    });
    row()
        .key(format!("eco-pedido-{n}"))
        .role("alertdialog")
        .label(format!("{titulo}. {detalle}"))
        .w(ancho)
        .padding(14.0)
        .gap(10.0)
        .radius(10.0)
        .fill(c.background)
        .border(1.0, c.border)
        .shadow(
            8.0,
            24.0,
            Color::BLACK.alpha(if t.oscuro { 0.5 } else { 0.12 }),
        )
        .child(
            icon(&i::EQUIPO, 16.0)
                .color(c.info_foreground)
                .mt(2.0)
                .shrink_by(0.0),
        )
        .child(
            col()
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .gap(2.0)
                .child(
                    text(titulo)
                        .font(sm(500.0))
                        .color(c.foreground)
                        .wrap()
                        .w_full(),
                )
                .child(gris(detalle, t))
                .child(row().w_full().mt(8.0).gap(6.0).children(botones)),
        )
}

pub fn pedidos(s: &App, t: &Tema) -> Vec<El> {
    let todos = s.eco.pedidos.iter().enumerate();
    todos.map(|(n, a)| pedido(n, a, s.cabe(356.0), t)).collect()
}

fn renglon(clave: &str, que: &'static str, dice: String, boton: Vec<El>, t: &Tema) -> El {
    row()
        .key(clave.to_owned())
        .w_full()
        .min_h(28.0)
        .gap(8.0)
        .center_y()
        .child(
            col()
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .child(chico(que, 500.0).color(t.c.foreground))
                .child(gris(dice, t)),
        )
        .children(boton)
}

/// Lo que se puede hacer allá desde esta PC.
fn alla(s: &App, e: &Equipo, c: &Computer, t: &Tema) -> Option<El> {
    let alias = c.alias.clone()?;
    let hay = s.eco.alla.get(&alias);
    let pidiendo = s.eco.pidiendo.contains_key(&alias);
    let dice = match hay {
        _ if pidiendo => "Waiting for someone to accept it there.".into(),
        None => "Checking…".into(),
        Some(Ok(a)) => que_puede(&a.rights),
        Some(Err(e)) => e.clone(),
    };
    let boton = match hay {
        _ if pidiendo => boton_texto("eco-no-pedir", "Cancel", false, t, move |s, _| {
            s.eco.pidiendo.remove(&alias);
        }),
        Some(Ok(a)) if !a.rights.full => {
            boton_texto("eco-pedir", "Ask for full access", true, t, move |s, _| {
                s.pedir_todo(&alias);
            })
        }
        Some(Ok(_)) if s.eco.abriendo.as_ref() == Some(&alias) => {
            boton_texto("eco-abriendo", "Opening", true, t, |_, _| {})
                .disabled(true)
                .opacity(0.64)
                .child(girando(14.0, Color::WHITE))
        }
        Some(Ok(_)) if !e.de_la_app => {
            let c = c.clone();
            boton_texto("eco-hilos", "Show its threads", true, t, move |s, _| {
                s.abrir_hilos_de(&c);
            })
        }
        Some(Err(_)) => boton_texto("eco-otra-vez", "Try again", false, t, move |s, _| {
            s.eco.alla.remove(&alias);
            s.mirar_eco();
        }),
        _ => {
            return Some(renglon(
                "eco-alla",
                "From here you can use",
                dice,
                vec![],
                t,
            ));
        }
    };
    Some(renglon(
        "eco-alla",
        "From here you can use",
        dice,
        vec![boton],
        t,
    ))
}

/// Lo que esa PC puede hacer en esta.
fn aca(s: &App, c: &Computer, t: &Tema) -> Option<El> {
    let puede = c.here.as_ref()?;
    let (dice, botones) = if s.eco.permitiendo {
        let c = c.clone();
        let dice = "It will be able to use every file, run commands and control this computer.";
        let no = boton_texto("eco-permitir-no", "Cancel", false, t, |s, _| {
            s.eco.permitiendo = false;
        });
        let si = boton_texto("eco-permitir-si", "Allow", true, t, move |s, _| {
            s.permitir_en_eco(&c, true);
        });
        (dice.into(), vec![no, si])
    } else {
        let sacar = (!puede.is_empty()).then(|| {
            let c = c.clone();
            boton_texto("eco-no-permitir", "Stop allowing", false, t, move |s, _| {
                s.permitir_en_eco(&c, false);
            })
        });
        let dar = (!puede.full || puede.once).then(|| {
            boton_texto("eco-permitir", "Allow full access", false, t, |s, _| {
                s.eco.permitiendo = true;
            })
        });
        (que_puede(puede), sacar.into_iter().chain(dar).collect())
    };
    Some(renglon("eco-aca", "It can use here", dice, botones, t))
}

/// Adentro de la fila abierta.
pub fn detalle(s: &App, e: &Equipo, t: &Tema) -> Option<El> {
    let c = e.eco.as_ref()?;
    (s.eco.abierta.as_ref() == Some(&e.id)).then(|| {
        col()
            .key("eco-detalle")
            .w_full()
            .pl(44.0)
            .pr(16.0)
            .pb(14.0)
            .gap(10.0)
            .children(alla(s, e, c, t))
            .children(aca(s, c, t))
            .child(
                row()
                    .w_full()
                    .gap(8.0)
                    .center_y()
                    .child(
                        chico("Folders and limits are in Eco.", 400.0).color(t.c.muted_foreground),
                    )
                    .child(spacer())
                    .child(boton_texto("eco-abrir", "Open Eco", false, t, |s, _| {
                        s.abrir_app_de_eco();
                    })),
            )
    })
}

/// Eco está instalado pero cerrado: ninguna PC puede llegar a esta.
pub fn apagado(s: &App, t: &Tema) -> Option<El> {
    let vinculadas = !s.eco.mirada.computers.is_empty();
    (vinculadas && !s.eco.mirada.on).then(|| {
        row()
            .key("eco-apagado")
            .w_full()
            .px(16.0)
            .gap(12.0)
            .center_y()
            .child(
                gris(
                    "Eco is closed: your other computers cannot reach this one.",
                    t,
                )
                .grow(1.0)
                .shrink()
                .min_w(0.0),
            )
            .child(boton_texto("eco-abrir", "Open Eco", false, t, |s, _| {
                s.abrir_app_de_eco();
            }))
    })
}

/// En el diálogo: el código para la otra PC, o los números para comparar.
pub fn vincular(p: &PorEco, ahora: i64, t: &Tema) -> Vec<El> {
    let (grande, dice) = match p {
        PorEco::Codigo(i) => (
            i.codigo.clone(),
            format!(
                "Use it on the other computer, in Add device or in Eco. Both have to be on the \
                 same network. Expires in {}.",
                crate::formato::despierta(ahora, i.vence)
            ),
        ),
        PorEco::Esperando(Some(n), _) => (
            n.clone(),
            "Check that the other computer shows the same number, and accept there.".into(),
        ),
        PorEco::Esperando(None, _) => {
            return vec![
                row()
                    .key("eco-buscando")
                    .role("status")
                    .w_full()
                    .py(16.0)
                    .gap(8.0)
                    .center()
                    .child(girando(16.0, t.c.muted_foreground))
                    .child(
                        text("Looking for the other computer")
                            .font(sm(500.0))
                            .color(t.c.foreground),
                    ),
            ];
        }
    };
    vec![
        row()
            .key("eco-grande")
            .role("status")
            .label(grande.clone())
            .w_full()
            .h(64.0)
            .center()
            .radius(8.0)
            .fill(t.c.muted)
            .child(
                text(grande)
                    .font(letra(24.0, 32.0, 600.0))
                    .color(t.c.foreground),
            ),
        gris(dice, t),
    ]
}
