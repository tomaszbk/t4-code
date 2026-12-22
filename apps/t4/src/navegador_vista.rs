//! Cómo se ve el navegador: la barra de dirección, la página y lo que Chromium no dibuja, que son
//! los selects, los diálogos y los pedidos de archivos.
//!
//! Medidas y textos de `components/preview/` y `browser/ServerBrowserSurface.tsx` de T3 Code (MIT).

use std::path::PathBuf;

use rune::{
    Align, Cursor, Drag, El, Icon, Key, KeyEvent, LoopSpec, Phase, PointerButton, PointerEvent,
    ScrollSpec, Side, SurfaceFit, TextEdit, Tx, WheelEvent, col, el, icon, row, spacer, text,
    text_input,
};
use t3_wire::preview::{
    Adjust, Controller, Dialog, Input, KeyAction, MouseAction, MouseButton, SelectMenu, Tab,
};

use crate::app::App;
use crate::barra::boton;
use crate::iconos as i;
use crate::navegador::{DIRECCION, Estado, PAGINA, Pestana, Problema, Viva, tamano_de_chromium};
use crate::navegador_cuadros::Pintor;
use crate::navegador_url::sitio;
use crate::panel::{caja_menu, rollo};
use crate::tema::{Tema, chico, letra, sm};

type Accion = Box<dyn Fn(&mut App, &mut Tx)>;

/// Un aro que gira, para lo que está cargando.
pub fn girando(tam: f32, color: rune::Color) -> El {
    icon(&i::ARO, tam)
        .color(color)
        .looping(LoopSpec::rotation(1.0).essential(true))
}

fn boton_chico(
    id: &'static str,
    dibujo: &'static Icon,
    dice: &'static str,
    si: bool,
    t: &Tema,
    f: impl Fn(&mut App, &mut Tx) + 'static,
) -> El {
    boton(id, dibujo, dice, t)
        .size(24.0, 24.0)
        .radius(6.0)
        .disabled(!si)
        .on_press(f)
}

fn boton_texto(
    id: &'static str,
    dice: impl Into<String>,
    lleno: bool,
    t: &Tema,
    f: impl Fn(&mut App, &mut Tx) + 'static,
) -> El {
    let dice = dice.into();
    let c = &t.c;
    let b = row()
        .key(id)
        .role("button")
        .label(dice.clone())
        .h(28.0)
        .px(10.0)
        .radius(8.0)
        .center()
        .cursor(Cursor::Pointer)
        .on_press(f);
    if lleno {
        b.fill(c.primary)
            .hover_fill(c.primary.alpha(0.9))
            .child(text(dice).font(sm(500.0)).color(rune::Color::WHITE))
    } else {
        b.border(1.0, c.input)
            .hover_fill(c.accent)
            .child(text(dice).font(sm(500.0)).color(c.foreground))
    }
}

pub fn vista(s: &App, id: u64) -> El {
    let Some(p) = s.nav.pestana(id) else {
        return col().grow(1.0);
    };
    let t = s.tema();
    let falla = p.tab().filter(|t| t.nav_status.tag == "LoadFailed");
    let cuerpo = match (&p.estado, falla) {
        (Estado::Vacia, _) => vacia(s, p, t),
        (Estado::Permiso(_), _) => permiso(s, p, t),
        (Estado::Abriendo(u), _) => col()
            .key("navegador-abriendo")
            .grow(1.0)
            .w_full()
            .center()
            .gap(10.0)
            .child(girando(20.0, t.c.muted_foreground))
            .child(
                text(format!("Opening {}", sitio(u)))
                    .font(sm(400.0))
                    .color(t.c.muted_foreground),
            ),
        (Estado::NoAbrio(u, e), _) => no_llega(id, u, e, "", p.detalles, t),
        (Estado::Lista(_), Some(tab)) => fallo(id, tab, p.detalles, t),
        (Estado::Lista(_), None) => pagina(s, p, t),
    };
    col()
        .key("navegador")
        .grow(1.0)
        .shrink()
        .min_h(0.0)
        .w_full()
        .child(controles(s, p, t))
        .children(control(p, t))
        .child(cuerpo)
        .children(carteles(s, t))
}

fn controles(s: &App, p: &Pestana, t: &Tema) -> El {
    let id = p.id;
    let tab = p.tab();
    let cargando = p.cargando();
    let hay = !p.url().is_empty();
    let direccion = text_input(&p.direccion, sm(400.0))
        .key(DIRECCION)
        .label("Address")
        .placeholder("Search or enter URL", t.c.muted_foreground)
        .color(t.c.foreground)
        .caret(t.c.foreground, t.c.primary.alpha(0.35))
        .no_focus_ring()
        .single_line()
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .on_edit(move |s: &mut App| s.nav.editar(id, |p| &mut p.direccion))
        .on_focus_change(move |s: &mut App, si: bool, _: &mut Tx| {
            if let Some(p) = s.nav.pestana_mut(id) {
                if si {
                    p.elegir_direccion();
                } else {
                    p.direccion = TextEdit::new(p.url());
                }
            }
        })
        .on_submit(move |s: &mut App, tx: &mut Tx| {
            if let Some(p) = s.nav.pestana(id) {
                let escrito = p.direccion.text.to_string();
                s.ir(id, &escrito, tx);
            }
        })
        .on_key(
            move |s: &mut App, ev: &KeyEvent, tx: &mut Tx| match ev.key {
                Key::Escape => {
                    if let Some(p) = s.nav.pestana_mut(id) {
                        p.direccion = TextEdit::new(p.url());
                    }
                    tx.focus(PAGINA, false);
                    true
                }
                Key::Command(c) if "lr[]=+-0f".contains(c) => {
                    s.atajo_del_navegador(id, c, KeyAction::Down, tx)
                }
                _ => false,
            },
        );
    el().key("navegador-controles")
        .w_full()
        .h(40.0)
        .child(
            row()
                .w_full()
                .h(28.0)
                .px(8.0)
                .gap(4.0)
                .center_y()
                .child(boton_chico(
                    "navegador-atras",
                    &i::ATRAS,
                    "Back",
                    tab.is_some_and(|t| t.can_go_back),
                    t,
                    move |s, _| s.pedir_a_la_pagina(id, Input::History { delta: -1 }),
                ))
                .child(boton_chico(
                    "navegador-adelante",
                    &i::ADELANTE,
                    "Forward",
                    tab.is_some_and(|t| t.can_go_forward),
                    t,
                    move |s, _| s.pedir_a_la_pagina(id, Input::History { delta: 1 }),
                ))
                .child(if cargando {
                    boton_chico(
                        "navegador-parar",
                        &i::CERRAR,
                        "Stop",
                        tab.is_some(),
                        t,
                        move |s, _| s.pedir_a_la_pagina(id, Input::StopLoading),
                    )
                } else {
                    boton_chico(
                        "navegador-recargar",
                        &i::RECARGAR,
                        "Refresh",
                        hay,
                        t,
                        move |s, tx| s.recargar(id, tx),
                    )
                })
                .child(
                    row()
                        .grow(1.0)
                        .shrink()
                        .min_w(0.0)
                        .h(28.0)
                        .px(8.0)
                        .radius(6.0)
                        .center_y()
                        .cursor(Cursor::Text)
                        .hover_fill(t.c.accent)
                        .on_press(|_: &mut App, tx: &mut Tx| tx.focus(DIRECCION, false))
                        .child(direccion),
                )
                .child(boton_chico(
                    "navegador-afuera",
                    &i::AFUERA,
                    "Open in system browser",
                    hay,
                    t,
                    move |s, tx| s.abrir_afuera(id, tx),
                ))
                .child(
                    boton_chico(
                        "navegador-mas",
                        &i::PUNTOS,
                        "More",
                        true,
                        t,
                        |s: &mut App, _: &mut Tx| s.nav.menu = !s.nav.menu,
                    )
                    .expanded(s.nav.menu),
                ),
        )
        .children(cargando.then(|| {
            // Dos puntos abajo de los controles: una raya que pasa mientras carga.
            el().key("navegador-cargando")
                .role("progressbar")
                .label("Loading page")
                .pin(Some(0.0), None, Some(0.0), Some(0.0))
                .h(2.0)
                .clip_rounded(0.0)
                .child(
                    el().h(2.0)
                        .w_frac(0.25)
                        .fill(t.c.primary)
                        .looping(LoopSpec::slide(1.4, [-1.0, 0.0], [4.0, 0.0])),
                )
        }))
}

/// Quién maneja la página. Mientras la maneja uno, y nadie más mira, no hace falta decirlo.
fn control(p: &Pestana, t: &Tema) -> Option<El> {
    let id = p.id;
    let v = p.viva.as_ref()?;
    let c = v.control.as_ref();
    let (dice, tomar) = match c.map(|c| (c.controller, c.can_operate)) {
        None if v.cortada => ("Reconnecting...", None),
        None => return None,
        Some((_, false)) => ("Read-only", None),
        Some((Controller::You, _)) => ("You have control", Some(false)),
        Some((Controller::Agent, _)) => ("Agent has control", Some(true)),
        Some((Controller::AnotherViewer, _)) => ("Another viewer has control", None),
        Some(_) => ("Watching", Some(true)),
    };
    let color = match c.map(|c| c.controller) {
        Some(Controller::Agent) => t.c.info_foreground,
        None => t.c.warning_foreground,
        _ => t.c.muted_foreground,
    };
    let b = |dice: &'static str| {
        row()
            .key("navegador-control")
            .role("button")
            .label(dice)
            .h(24.0)
            .px(8.0)
            .radius(6.0)
            .center()
            .border(1.0, t.c.input)
            .cursor(Cursor::Pointer)
            .hover_fill(t.c.accent)
            .child(chico(dice, 500.0).color(t.c.foreground))
    };
    let ajena = c.is_some_and(|c| c.controller == Controller::AnotherViewer);
    Some(
        row()
            .key("navegador-quien")
            .role("status")
            .w_full()
            .h(32.0)
            .px(12.0)
            .gap(8.0)
            .center_y()
            .border_sides([0.0, 0.0, 1.0, 0.0], t.c.border)
            .child(chico(dice, 400.0).color(color))
            .child(spacer())
            .children(tomar.map(|si| {
                b(if si {
                    "Take control"
                } else {
                    "Release control"
                })
                .on_press(move |s: &mut App, tx: &mut Tx| s.tomar_control(id, si, tx))
            }))
            .children(ajena.then(|| {
                b("Take control")
                    .disabled(true)
                    .dim(0.5)
                    .help("The other viewer has to release it first")
            })),
    )
}

fn pagina(s: &App, p: &Pestana, t: &Tema) -> El {
    let id = p.id;
    let v = p.viva.as_ref();
    let k = p.achique(s.nav.sala);
    // Sin conexión todavía, el último cuadro queda del tamaño del hueco.
    let mide = v.map(|v| v.pagina).filter(|m| m.0 > 0.0);
    let (ancho, alto) = mide.map_or(s.nav.sala, |m| (m.0 * k, m.1 * k));
    let imagen = p.pintor.as_ref().filter(|x| x.cuadros() > 0).map(|x| {
        el().absolute(0.0, 0.0)
            .size(ancho, alto)
            // El cuadro en movimiento llega a la mitad de resolución: hay que estirarlo. Con el
            // tamaño justo cada píxel cae en uno de la pantalla.
            .native_surface(&x.superficie, SurfaceFit::Fill)
            .surface_anchor(Align::Start, Align::Start)
    });
    let marca = s.nav.foco.then(|| {
        el().key("navegador-ime")
            .absolute(s.nav.marca.0, s.nav.marca.1)
            .size(2.0, 18.0)
            .a11y_hidden()
            .ime_cursor()
    });
    let puntero = v
        .filter(|v| {
            v.control
                .as_ref()
                .is_some_and(|c| c.controller != Controller::You)
        })
        .and_then(|v| v.agente)
        .map(|(x, y)| {
            icon(&i::PUNTERO, 18.0)
                .color(t.c.primary)
                .key("navegador-puntero")
                .absolute(x * k - 2.0, y * k - 2.0)
        });
    let hoja = el()
        .key(PAGINA)
        .role("document")
        .label("Page")
        .grow(1.0)
        .shrink()
        .min_h(0.0)
        .w_full()
        .clip_rounded(0.0)
        .focusable(true)
        .no_focus_ring()
        .cursor(if v.is_some_and(|v| v.sobre_texto) {
            Cursor::Text
        } else {
            Cursor::Default
        })
        .pointer_buttons([PointerButton::Middle])
        .children(imagen)
        .children(marca)
        .children(puntero)
        .on_layout_tx(|s: &mut App, [_, _, w, h], tx| s.medir_sala((w, h), tx))
        .on_focus_change(move |s: &mut App, si: bool, _: &mut Tx| s.poner_foco(id, si))
        .on_pointer_move_local(move |s: &mut App, q: PointerEvent, tx: &mut Tx| {
            if !s.arrastrando(id) {
                s.raton(id, MouseAction::Move, (q.x, q.y), MouseButton::None, 0, tx);
            }
            tx.live_only();
        })
        .on_drag(move |s: &mut App, d: &mut Drag, tx: &mut Tx| {
            let boton = match tx.button() {
                PointerButton::Middle => MouseButton::Middle,
                _ => MouseButton::Left,
            };
            let accion = match d.phase {
                Phase::Down => MouseAction::Down,
                Phase::Move => MouseAction::Move,
                Phase::Up => MouseAction::Up,
            };
            if d.phase != Phase::Down {
                tx.live_only();
            }
            s.raton(id, accion, (d.x, d.y), boton, d.clicks, tx);
        })
        .on_secondary_press_local(move |s: &mut App, q: PointerEvent, tx: &mut Tx| {
            for a in [MouseAction::Down, MouseAction::Up] {
                s.raton(id, a, (q.x, q.y), MouseButton::Right, 1, tx);
            }
        })
        .on_wheel(move |s: &mut App, w: WheelEvent, tx: &mut Tx| {
            s.rueda(id, &w);
            tx.live_only();
            true
        })
        .on_key(move |s: &mut App, ev: &KeyEvent, tx: &mut Tx| s.tecla(id, ev, KeyAction::Down, tx))
        .on_key_up(move |s: &mut App, ev: &KeyEvent, tx: &mut Tx| {
            s.tecla(id, ev, KeyAction::Up, tx)
        })
        .on_drop_files(move |s: &mut App, rutas: &[PathBuf], _: &mut Tx| {
            s.subir(id, rutas.to_vec());
        });
    let mut capas = col()
        .grow(1.0)
        .shrink()
        .min_h(0.0)
        .w_full()
        // Una página sin fondo se ve blanca, como en cualquier navegador.
        .child(hoja);
    if let Some(m) = v.and_then(|v| v.menu.as_ref()) {
        capas = capas.child(menu_select(id, m, k, s.nav.sala, t));
    }
    if !s.nav.componiendo.is_empty() {
        // Lo que se está componiendo no viaja: el protocolo solo lleva el texto terminado.
        capas = capas.child(
            el().key("navegador-composicion")
                .absolute(s.nav.marca.0, s.nav.marca.1 + 14.0)
                .px(6.0)
                .py(2.0)
                .radius(6.0)
                .fill(t.c.background)
                .border(1.0, t.c.border)
                .child(
                    text(s.nav.componiendo.clone())
                        .font(sm(400.0))
                        .color(t.c.foreground),
                ),
        );
    }
    if let Some(d) = p.dialogo() {
        capas = capas.child(dialogo(p, d, t));
    } else if let Some(a) = v.and_then(|v| v.archivos.as_ref()) {
        capas = capas.child(archivos(id, a.varios, t));
    }
    capas.children(v.and_then(|v| sin_imagen(p, v, t)))
}

/// Lo que se dice en lugar de la imagen, o encima de la última.
fn sin_imagen(p: &Pestana, v: &Viva, t: &Tema) -> Option<El> {
    let id = p.id;
    let hay = p.pintor.as_ref().is_some_and(Pintor::al_dia);
    let (dibujo, titulo, detalle, mas): (El, String, String, Option<El>) = match &v.problema {
        Some(Problema::Espera(m)) => (
            girando(20.0, t.c.muted_foreground),
            "Getting the browser ready".into(),
            m.clone(),
            None,
        ),
        Some(Problema::Preparar { que, comando }) => {
            let c = comando.clone();
            let detalle = if que == "sandbox" {
                "The browser needs a one-time change on the server's machine. Run this command there:"
            } else {
                "The browser needs system libraries that are missing on the server's machine. Run this command there:"
            };
            (
                icon(&i::ALERTA, 20.0).color(t.c.warning_foreground),
                "One more step on the server".into(),
                detalle.into(),
                Some(
                    col()
                        .gap(12.0)
                        .items_center()
                        .child(
                            text(comando.clone())
                                .key("navegador-comando")
                                .font(letra(12.0, 18.0, 400.0).mono())
                                .color(t.c.foreground)
                                .px(10.0)
                                .py(8.0)
                                .radius(8.0)
                                .fill(t.c.code_background)
                                .border(1.0, t.c.border),
                        )
                        .child(boton_texto(
                            "navegador-copiar",
                            "Copy command",
                            false,
                            t,
                            move |_, tx| tx.copy(c.clone()),
                        )),
                ),
            )
        }
        Some(Problema::Rendida(m)) => (
            icon(&i::ALERTA, 20.0).color(t.c.error_foreground),
            "The page can't be shown".into(),
            m.clone(),
            None,
        ),
        None if hay => return None,
        None if v.demorada() => (
            icon(&i::ALERTA, 20.0).color(t.c.muted_foreground),
            "This page is not drawing anything".into(),
            "The browser is connected but has not sent an image yet.".into(),
            Some(boton_texto(
                "navegador-otra-vez",
                "Reload",
                false,
                t,
                move |s, tx| {
                    s.recargar(id, tx);
                },
            )),
        ),
        // Con un cuadro de antes a la vista, reconectar no tapa nada.
        None if p.pintor.as_ref().is_some_and(|x| x.cuadros() > 0) => return None,
        None => (
            girando(20.0, t.c.muted_foreground),
            "Connecting...".into(),
            String::new(),
            None,
        ),
    };
    Some(
        col()
            .key("navegador-estado")
            .role("status")
            .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
            .center()
            .gap(8.0)
            .px(32.0)
            .fill(t.c.background)
            .child(dibujo)
            .child(text(titulo).font(sm(500.0)).color(t.c.foreground))
            .children((!detalle.is_empty()).then(|| {
                text(detalle)
                    .wrap()
                    .font(sm(400.0))
                    .color(t.c.muted_foreground)
                    .max_w(420.0)
            }))
            .children(mas),
    )
}

fn menu_select(id: u64, m: &SelectMenu, k: f32, sala: (f32, f32), t: &Tema) -> El {
    const FILA: f32 = 26.0;
    let filas = m.options.iter().enumerate().map(|(n, o)| {
        let elegida = n as i64 == m.selected_index;
        row()
            .key(format!("opcion-{n}"))
            .role("option")
            .a11y_selected(elegida)
            .w_full()
            .h(FILA)
            .px(8.0)
            .radius(6.0)
            .center_y()
            .fill(if elegida {
                t.c.accent
            } else {
                t.c.accent.alpha(0.0)
            })
            .hover_fill(t.c.accent)
            .disabled(o.disabled)
            .on_press(move |s: &mut App, tx: &mut Tx| s.elegir_del_menu(id, n, tx))
            .child(
                text(o.label.clone())
                    .font(sm(400.0))
                    .color(if o.disabled {
                        t.c.muted_foreground
                    } else {
                        t.c.foreground
                    })
                    .truncate(),
            )
    });
    let alto = (m.options.len() as f32 * FILA + 10.0).min(260.0);
    let abajo = (m.y + m.height) * k + 2.0;
    let y = if abajo + alto > sala.1 {
        (m.y * k - alto - 2.0).max(0.0)
    } else {
        abajo
    };
    let ancho = (m.width * k).max(120.0).min(sala.0);
    let x = (m.x * k).min(sala.0 - ancho).max(0.0);
    caja_menu("menu-select", ancho, t)
        .role("listbox")
        .absolute(x, y)
        .h(alto)
        .scroll(ScrollSpec::default())
        .children(filas)
}

fn tarjeta(clave: &'static str, t: &Tema) -> El {
    col()
        .key(clave)
        .pin(Some(8.0), Some(8.0), Some(8.0), None)
        .padding(12.0)
        .gap(10.0)
        .radius(8.0)
        .fill(t.c.background)
        .border(1.0, t.c.border)
        .shadow(
            4.0,
            16.0,
            rune::Color::BLACK.alpha(if t.oscuro { 0.5 } else { 0.1 }),
        )
}

fn campo(
    id: u64,
    clave: &'static str,
    dice: &'static str,
    texto: &TextEdit,
    cual: fn(&mut Pestana) -> &mut TextEdit,
    t: &Tema,
) -> El {
    row()
        .w_full()
        .h(32.0)
        .px(10.0)
        .center_y()
        .radius(8.0)
        .border(1.0, t.c.input)
        .child(
            text_input(texto, sm(400.0))
                .key(clave)
                .label(dice)
                .placeholder(dice, t.c.muted_foreground)
                .color(t.c.foreground)
                .caret(t.c.foreground, t.c.primary.alpha(0.35))
                .no_focus_ring()
                .single_line()
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .on_edit(move |s: &mut App| s.nav.editar(id, cual))
                .on_submit(move |s: &mut App, tx: &mut Tx| s.contestar(id, true, tx)),
        )
}

fn dialogo(p: &Pestana, d: &Dialog, t: &Tema) -> El {
    let id = p.id;
    let mia = p.en_control();
    let mut c = tarjeta("navegador-dialogo", t)
        .role("alertdialog")
        .label(d.message.clone())
        .child(
            text(if d.kind == "beforeunload" && d.message.is_empty() {
                "Leave this page? Changes you made may not be saved.".to_owned()
            } else {
                d.message.clone()
            })
            .wrap()
            .font(sm(400.0))
            .color(t.c.foreground),
        );
    if !mia {
        return c.child(chico("Take control to respond.", 400.0).color(t.c.muted_foreground));
    }
    match d.kind.as_str() {
        "prompt" => {
            c = c.child(campo(
                id,
                "dialogo-respuesta",
                "Response",
                &p.respuesta,
                |p| &mut p.respuesta,
                t,
            ));
        }
        "auth" => {
            c = c
                .child(campo(
                    id,
                    "dialogo-usuario",
                    "Username",
                    &p.usuario,
                    |p| &mut p.usuario,
                    t,
                ))
                .child(campo(
                    id,
                    "dialogo-clave",
                    "Password",
                    &p.clave,
                    |p| &mut p.clave,
                    t,
                ));
        }
        _ => {}
    }
    let mut botones = row().w_full().gap(8.0).child(spacer());
    if d.kind != "alert" {
        botones = botones.child(boton_texto(
            "dialogo-no",
            "Dismiss",
            false,
            t,
            move |s, tx| {
                s.contestar(id, false, tx);
            },
        ));
    }
    c.child(botones.child(boton_texto(
        "dialogo-si",
        if d.kind == "auth" {
            "Sign in"
        } else {
            "Accept"
        },
        true,
        t,
        move |s, tx| s.contestar(id, true, tx),
    )))
}

fn archivos(id: u64, varios: bool, t: &Tema) -> El {
    tarjeta("navegador-archivos", t)
        .role("alertdialog")
        .label("The page asks for files")
        .child(
            text(if varios {
                "The page asks for files."
            } else {
                "The page asks for a file."
            })
            .wrap()
            .font(sm(400.0))
            .color(t.c.foreground),
        )
        .child(chico("You can also drop them on the page.", 400.0).color(t.c.muted_foreground))
        .child(
            row()
                .w_full()
                .gap(8.0)
                .child(spacer())
                .child(boton_texto(
                    "archivos-no",
                    "Cancel",
                    false,
                    t,
                    move |s, _| {
                        s.subir(id, Vec::new());
                    },
                ))
                .child(boton_texto(
                    "archivos-si",
                    if varios {
                        "Choose files"
                    } else {
                        "Choose file"
                    },
                    true,
                    t,
                    move |s, tx| s.elegir_archivos(id, tx),
                )),
        )
}

/// Los avisos de abajo: descargas y cosas que no salieron.
fn carteles(s: &App, t: &Tema) -> Option<El> {
    (!s.nav.carteles.is_empty()).then(|| {
        col()
            .key("navegador-carteles")
            .pin(Some(12.0), None, Some(12.0), Some(12.0))
            .gap(8.0)
            .children(s.nav.carteles.iter().map(|c| {
                let id = c.id;
                row()
                    .key(format!("cartel-{id}"))
                    .role("status")
                    .w_full()
                    .min_h(40.0)
                    .pl(12.0)
                    .pr(6.0)
                    .py(6.0)
                    .gap(8.0)
                    .center_y()
                    .radius(8.0)
                    .fill(t.c.background)
                    .border(1.0, t.c.border)
                    .shadow(
                        4.0,
                        16.0,
                        rune::Color::BLACK.alpha(if t.oscuro { 0.5 } else { 0.1 }),
                    )
                    .child(
                        text(c.texto.clone())
                            .font(sm(400.0))
                            .color(t.c.foreground)
                            .truncate()
                            .grow(1.0)
                            .shrink()
                            .min_w(0.0),
                    )
                    .children(c.archivo.is_some().then(|| {
                        boton_texto("cartel-guardar", "Save", false, t, move |s, _| {
                            s.guardar_archivo(id);
                        })
                    }))
                    .child(boton_chico(
                        "cartel-cerrar",
                        &i::CERRAR,
                        "Dismiss",
                        true,
                        t,
                        move |s, _| s.nav.carteles.retain(|c| c.id != id),
                    ))
            }))
    })
}

fn vacia(s: &App, p: &Pestana, t: &Tema) -> El {
    let id = p.id;
    let c = &t.c;
    let locales = s.nav.servidores(&p.hilo.environment);
    let recientes = &s.nav.recientes;
    if locales.is_empty() && recientes.is_empty() {
        return col()
            .key("navegador-vacio")
            .grow(1.0)
            .w_full()
            .center()
            .px(32.0)
            .child(
                el().size(36.0, 36.0)
                    .radius(8.0)
                    .center()
                    .border(1.0, c.border)
                    .child(icon(&i::MUNDO, 18.0).color(c.muted_foreground)),
            )
            .child(
                text("No preview yet")
                    .font(letra(16.0, 24.0, 600.0))
                    .color(c.foreground)
                    .mt(14.0)
                    .mb(6.0),
            )
            // Rune no centra los renglones de un texto: va uno por renglón, como los corta T3.
            .children(
                [
                    "Type a URL above, or run a dev script. Local",
                    "servers this thread starts will show up here",
                    "automatically.",
                ]
                .map(|l| text(l).font(sm(400.0)).color(c.muted_foreground)),
            );
    }
    let mut v = col().w_full().max_w(576.0).gap(24.0);
    if !recientes.is_empty() {
        let filas = recientes.iter().enumerate().map(|(n, r)| {
            let titulo = if r.titulo.is_empty() {
                sitio(&r.url)
            } else {
                r.titulo.clone()
            };
            renglon(
                &format!("reciente-{n}"),
                titulo,
                r.url.clone(),
                id,
                r.url.clone(),
                t,
            )
        });
        v = v.child(grupo(&i::HISTORIA, "Recently used", filas.collect(), t));
    }
    if !locales.is_empty() {
        let filas = locales.iter().map(|s| {
            renglon(
                &format!("local-{}", s.port),
                s.process_name.clone().unwrap_or_else(|| "Listening".into()),
                format!("{}:{}", s.host, s.port),
                id,
                s.url.clone(),
                t,
            )
        });
        v = v.child(
            grupo(&i::ANTENA, "Local servers", filas.collect(), t).child(
                chico(
                    "Select a live local server to open it in this browser tab.",
                    400.0,
                )
                .color(c.muted_foreground)
                .px(4.0),
            ),
        );
    }
    rollo("navegador-inicio").child(row().w_full().justify_center().px(20.0).py(20.0).child(v))
}

fn grupo(dibujo: &'static Icon, dice: &'static str, filas: Vec<El>, t: &Tema) -> El {
    let c = &t.c;
    let total = filas.len();
    col()
        .key(dice)
        .w_full()
        .gap(12.0)
        .child(
            row()
                .gap(8.0)
                .center_y()
                .child(icon(dibujo, 16.0).color(c.muted_foreground))
                .child(text(dice).font(sm(500.0)).color(c.muted_foreground)),
        )
        .child(
            col()
                .w_full()
                .radius(12.0)
                .clip_rounded(12.0)
                .border(1.0, c.border)
                .children(filas.into_iter().enumerate().map(|(n, f)| {
                    if n + 1 < total {
                        f.border_sides([0.0, 0.0, 1.0, 0.0], c.border.alpha(c.border.a * 0.6))
                    } else {
                        f
                    }
                })),
        )
}

fn renglon(clave: &str, titulo: String, detalle: String, id: u64, url: String, t: &Tema) -> El {
    let c = &t.c;
    row()
        .key(clave.to_owned())
        .role("button")
        .label(format!("{titulo}, {detalle}"))
        .w_full()
        .px(12.0)
        .py(12.0)
        .gap(12.0)
        .center_y()
        .cursor(Cursor::Pointer)
        .hover_fill(c.accent)
        .on_press(move |s: &mut App, tx: &mut Tx| s.ir_a(id, url.clone(), tx))
        .child(icon(&i::MUNDO, 16.0).color(c.muted_foreground))
        .child(
            col()
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .child(text(titulo).font(sm(500.0)).color(c.foreground).truncate())
                .child(chico(detalle, 400.0).color(c.muted_foreground).truncate()),
        )
}

/// Antes de la primera vez: qué se va a bajar, de dónde y cuánto pesa.
fn permiso(s: &App, p: &Pestana, t: &Tema) -> El {
    let id = p.id;
    let c = &t.c;
    let entorno = &p.hilo.environment;
    let pesa = match tamano_de_chromium(s.nav.plataforma(entorno)) {
        Some(mb) => format!("About {mb} MB to download, about twice that on disk"),
        None => "About 130 MB to download, about twice that on disk".into(),
    };
    let nombre = s.barra.entorno(entorno);
    let donde = if nombre.is_empty() {
        "The machine that runs the T3 server".to_owned()
    } else {
        nombre.to_owned()
    };
    let dato = |que: &'static str, dice: String| {
        row()
            .w_full()
            .gap(12.0)
            .child(
                text(que)
                    .font(sm(400.0))
                    .color(c.muted_foreground)
                    .w(76.0)
                    .shrink_by(0.0),
            )
            .child(
                text(dice)
                    .wrap()
                    .font(sm(400.0))
                    .color(c.foreground)
                    .grow(1.0)
                    .shrink()
                    .min_w(0.0),
            )
    };
    col()
        .key("navegador-permiso")
        .grow(1.0)
        .w_full()
        .center()
        .px(24.0)
        .child(
            col()
                .w_full()
                .max_w(420.0)
                .padding(20.0)
                .gap(12.0)
                .radius(12.0)
                .border(1.0, c.border)
                .child(icon(&i::BAJAR, 20.0).color(c.muted_foreground))
                .child(
                    text("Set up the browser?")
                        .font(letra(16.0, 24.0, 600.0))
                        .color(c.foreground),
                )
                .child(
                    text("The page opens in a browser that runs next to the T3 server. If it is not there yet, the server downloads it once.")
                        .wrap()
                        .font(sm(400.0))
                        .color(c.muted_foreground),
                )
                .child(
                    col()
                        .w_full()
                        .gap(6.0)
                        .child(dato("What", "Chrome for Testing (headless), by Google".into()))
                        .child(dato("From", "storage.googleapis.com".into()))
                        .child(dato("Size", pesa))
                        .child(dato("Where", donde)),
                )
                .child(
                    row()
                        .w_full()
                        .gap(8.0)
                        .mt(4.0)
                        .child(spacer())
                        .child(boton_texto(
                            "permiso-no",
                            "Open in system browser",
                            false,
                            t,
                            move |s, tx| s.abrir_afuera(id, tx),
                        ))
                        .child(boton_texto(
                            "permiso-si",
                            "Download and open",
                            true,
                            t,
                            move |s, tx| s.permitir_chromium(id, tx),
                        )),
                ),
        )
}

fn en_palabras(codigo: &str) -> Option<&'static str> {
    Some(match codigo {
        "ERR_NAME_NOT_RESOLVED" | "ERR_NAME_RESOLUTION_FAILED" => "DNS address could not be found",
        "ERR_CONNECTION_REFUSED" => "Connection refused",
        "ERR_SOCKS_CONNECTION_FAILED" => "Could not reach this port on the environment",
        "ERR_CONNECTION_RESET" => "Connection was reset",
        "ERR_CONNECTION_CLOSED" => "Connection was closed",
        "ERR_CONNECTION_TIMED_OUT" | "ERR_TIMED_OUT" => "Connection timed out",
        "ERR_INTERNET_DISCONNECTED" => "No internet connection",
        "ERR_CERT_AUTHORITY_INVALID" => "Certificate authority is not trusted",
        "ERR_CERT_COMMON_NAME_INVALID" => "Certificate hostname mismatch",
        "ERR_CERT_DATE_INVALID" => "Certificate is expired or not yet valid",
        "ERR_TOO_MANY_REDIRECTS" => "Too many redirects",
        _ => return None,
    })
}

fn fallo(id: u64, tab: &Tab, detalles: bool, t: &Tema) -> El {
    let n = &tab.nav_status;
    match &n.download {
        Some(a) => {
            let archivo = a.clone();
            hoja_de_error(
                "This file can't be shown here",
                format!(
                    "{} from {} was downloaded instead.",
                    a.file_name,
                    sitio(&n.url)
                ),
                "",
                None,
                vec![
                    boton_texto("fallo-afuera", "Open in browser", false, t, move |s, tx| {
                        s.abrir_afuera(id, tx);
                    }),
                    boton_texto("fallo-bajar", "Download", true, t, move |s, _| {
                        s.guardar_ofrecido(id, archivo.clone());
                    }),
                ],
                t,
            )
        }
        None => no_llega(
            id,
            &n.url,
            en_palabras(&n.description).unwrap_or(if n.description.is_empty() {
                "Network error"
            } else {
                &n.description
            }),
            &n.description,
            detalles,
            t,
        ),
    }
}

fn no_llega(id: u64, url: &str, por: &str, codigo: &str, detalles: bool, t: &Tema) -> El {
    hoja_de_error(
        "This site can't be reached",
        format!("{}: {por}.", sitio(url)),
        codigo,
        detalles.then(|| {
            col()
                .w_full()
                .mt(8.0)
                .padding(16.0)
                .gap(4.0)
                .radius(8.0)
                .fill(t.c.muted)
                .border(1.0, t.c.border)
                .child(text("Try:").font(sm(500.0)).color(t.c.foreground))
                .children(
                    [
                        "Checking your connection",
                        "Confirming the dev server is running",
                        "Checking the proxy and the firewall",
                    ]
                    .map(|d| {
                        text(format!("•  {d}"))
                            .font(sm(400.0))
                            .color(t.c.muted_foreground)
                    }),
                )
        }),
        vec![
            boton_texto(
                "fallo-detalles",
                if detalles { "Hide details" } else { "Details" },
                false,
                t,
                move |s, _| {
                    if let Some(p) = s.nav.pestana_mut(id) {
                        p.detalles = !p.detalles;
                    }
                },
            ),
            spacer(),
            boton_texto("fallo-recargar", "Reload", true, t, move |s, tx| {
                s.recargar(id, tx);
            }),
        ],
        t,
    )
}

fn hoja_de_error(
    titulo: &'static str,
    detalle: String,
    codigo: &str,
    mas: Option<El>,
    botones: Vec<El>,
    t: &Tema,
) -> El {
    let c = &t.c;
    rollo("navegador-fallo").child(
        row().w_full().justify_center().child(
            col()
                .w_full()
                .max_w(576.0)
                .px(32.0)
                .py(48.0)
                .gap(12.0)
                .child(icon(&i::SIN_PAGINA, 48.0).color(c.muted_foreground.alpha(0.7)))
                .child(
                    text(titulo)
                        .wrap()
                        .font(letra(24.0, 30.0, 600.0))
                        .color(c.foreground)
                        .mt(12.0),
                )
                .child(
                    text(detalle)
                        .wrap()
                        .key("navegador-motivo")
                        .font(sm(400.0))
                        .color(c.muted_foreground),
                )
                .children(mas)
                .children((!codigo.is_empty()).then(|| {
                    chico(codigo.to_uppercase(), 400.0)
                        .color(c.muted_foreground.alpha(0.7))
                        .mt(16.0)
                }))
                .child(row().w_full().gap(8.0).mt(20.0).children(botones)),
        ),
    )
}

/// El menú de los tres puntos.
pub fn flotantes(s: &App) -> Vec<El> {
    let Some(p) = s.navegador_a_la_vista().and_then(|id| s.nav.pestana(id)) else {
        return Vec::new();
    };
    if !s.nav.menu {
        return Vec::new();
    }
    let (id, t) = (p.id, s.tema());
    let tab = p.tab();
    let hay = tab.is_some();
    let cierra = |f: Accion| {
        move |s: &mut App, tx: &mut Tx| {
            s.nav.menu = false;
            f(s, tx);
        }
    };
    let opcion =
        |clave: &'static str, dice: &'static str, si: bool, marcada: Option<bool>, f: Accion| {
            let o = row()
                .key(clave)
                .role(if marcada.is_some() {
                    "menuitemcheckbox"
                } else {
                    "menuitem"
                })
                .label(dice)
                .w_full()
                .h(28.0)
                .px(8.0)
                .gap(8.0)
                .radius(6.0)
                .center_y()
                .disabled(!si)
                .hover_fill(t.c.accent)
                .on_press(cierra(f))
                .child(text(dice).font(sm(400.0)).color(if si {
                    t.c.foreground
                } else {
                    t.c.muted_foreground
                }))
                .child(spacer())
                .children(
                    (marcada == Some(true)).then(|| icon(&i::TILDE, 14.0).color(t.c.foreground)),
                );
            match marcada {
                Some(m) => o.checked(m),
                None => o,
            }
        };
    let raya = || el().w_full().h(1.0).my(4.0).fill(t.c.border);
    let ajuste = move |a: Adjust| -> Accion { Box::new(move |s, _| s.ajustar(id, a.clone())) };
    let color = tab
        .and_then(|t| t.color_scheme.clone())
        .unwrap_or_else(|| "system".into());
    let zoom = tab.and_then(|t| t.zoom_factor).unwrap_or(1.0);
    let paso = |clave: &'static str, dibujo: &'static Icon, dice: &'static str, n: i32| {
        boton_chico(clave, dibujo, dice, hay, t, move |s, _| s.zoom(id, n))
    };
    let adentro = s.nav.enlaces_adentro;
    let menu = caja_menu("menu-navegador-mas", 224.0, t)
        .child(opcion(
            "mas-recarga",
            "Hard reload",
            hay,
            None,
            ajuste(Adjust {
                hard_reload: Some(true),
                ..Default::default()
            }),
        ))
        .child(raya())
        .children(
            [
                ("system", "System appearance"),
                ("light", "Light appearance"),
                ("dark", "Dark appearance"),
            ]
            .map(|(cual, dice)| {
                opcion(
                    dice,
                    dice,
                    hay,
                    Some(color == cual),
                    ajuste(Adjust {
                        color_scheme: Some(cual),
                        ..Default::default()
                    }),
                )
            }),
        )
        .child(raya())
        .child(
            row()
                .w_full()
                .h(28.0)
                .pl(8.0)
                .gap(2.0)
                .center_y()
                .child(text("Zoom").font(sm(400.0)).color(t.c.foreground))
                .child(spacer())
                .child(paso("zoom-menos", &i::MENOS, "Zoom out", -1))
                .child(
                    el().key("zoom-normal")
                        .role("button")
                        .label("Reset zoom")
                        .w(44.0)
                        .h(24.0)
                        .radius(6.0)
                        .center()
                        .hover_fill(t.c.accent)
                        .on_press(move |s: &mut App, _: &mut Tx| s.zoom(id, 0))
                        .child(chico(format!("{:.0}%", zoom * 100.0), 400.0).color(t.c.foreground)),
                )
                .child(paso("zoom-mas", &i::MAS, "Zoom in", 1)),
        )
        .child(raya())
        .child(opcion(
            "mas-cookies",
            "Clear cookies",
            hay,
            None,
            ajuste(Adjust {
                clear: Some("cookies"),
                ..Default::default()
            }),
        ))
        .child(opcion(
            "mas-cache",
            "Clear cache",
            hay,
            None,
            ajuste(Adjust {
                clear: Some("cache"),
                ..Default::default()
            }),
        ))
        .child(raya())
        .child(opcion(
            "mas-enlaces",
            "Open chat links here",
            true,
            Some(adentro),
            Box::new(move |s, tx| {
                s.nav.enlaces_adentro = !adentro;
                s.anotar(tx);
            }),
        ));
    vec![
        menu.anchored("navegador-mas", Side::Bottom, Align::End, 4.0)
            .modal(true, |s: &mut App| s.nav.menu = false),
    ]
}
