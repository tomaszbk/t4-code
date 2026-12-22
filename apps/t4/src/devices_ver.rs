//! La pantalla Devices y su diálogo, con las medidas de las pantallas de ajustes de T3 Code (MIT):
//! `apps/web/src/components/settings/{settingsLayout,EnvironmentRow,AddEnvironmentDialog}.tsx`.

use rune::{
    Cursor, El, Icon, ScrollSpec, SecretInput, TextEdit, Tx, col, el, icon, row, secret_input,
    spacer, text, text_input,
};
use t3_actions::RuntimeMode;
use t3_actions::devices::{Access, DeviceKind};

use crate::app::App;
use crate::barra::boton;
use crate::compositor_ver::nombre_permisos;
use crate::devices::{
    Creado, DIRECCION, Dialogo, Equipo, Estado, INVITACION, Modo, Para, nombre_nivel,
};
use crate::formato::{despierta, hace, una_linea};
use crate::iconos as i;
use crate::navegador_vista::girando;
use crate::tema::{Tema, chico, letra, sm};

/// `max-w-4xl`, el ancho de lectura de los ajustes de T3.
const ANCHO: f32 = 896.0;
pub const DIALOGO: f32 = 448.0;

pub fn boton_texto(
    clave: impl Into<String>,
    dice: &'static str,
    lleno: bool,
    t: &Tema,
    f: impl Fn(&mut App, &mut Tx) + 'static,
) -> El {
    let c = &t.c;
    let b = row()
        .key(clave.into())
        .role("button")
        .label(dice)
        .h(28.0)
        .px(10.0)
        .gap(6.0)
        .radius(8.0)
        .center()
        .cursor(Cursor::Pointer)
        .on_press(f);
    let letras = text(dice).font(sm(500.0));
    if lleno {
        b.fill(c.primary)
            .hover_fill(c.primary.alpha(0.9))
            .child(letras.color(rune::Color::WHITE))
    } else {
        b.border(1.0, c.input)
            .hover_fill(c.accent)
            .child(letras.color(c.foreground))
    }
}

fn dibujo(clase: DeviceKind) -> &'static Icon {
    match clase {
        DeviceKind::ThisComputer | DeviceKind::Computer => &i::EQUIPO,
        DeviceKind::Phone => &i::TELEFONO,
        DeviceKind::Tablet => &i::TABLETA,
        DeviceKind::App => &i::MUNDO,
        DeviceKind::Agent => &i::AGENTE,
    }
}

fn estado(e: Estado, t: &Tema) -> (rune::Color, &'static str) {
    let c = &t.c;
    match e {
        Estado::Conectado => (c.success_foreground, "Connected"),
        Estado::Conectando => (c.warning_foreground, "Connecting"),
        Estado::ConProblemas => (c.warning_foreground, "Having trouble"),
        Estado::SinConexion => (c.muted_foreground, "Offline"),
        Estado::Vencido => (c.error_foreground, "Access expired"),
    }
}

fn fila(s: &App, e: &Equipo, primera: bool, t: &Tema) -> El {
    let c = &t.c;
    let esta = e.clase == DeviceKind::ThisComputer;
    let (color, dice) = estado(e.estado, t);
    let ahora = s.ahora_ms();
    let mut detalle = dice.to_owned();
    if e.estado != Estado::Conectado
        && let Some(v) = e.visto
    {
        detalle += &match hace(ahora, v).as_str() {
            "now" => " · Seen just now".to_owned(),
            h => format!(" · Seen {h} ago"),
        };
    }
    if !esta {
        detalle += " · ";
        detalle += e.sentido;
    }
    let vence = e.vence.map(|v| {
        chico(format!("Access ends in {}", despierta(ahora, v)), 500.0)
            .color(c.warning_foreground)
            .help("Access ends after 30 days without use.")
            .shrink_by(0.0)
    });
    let id = e.id.clone();
    let sacar = (e.de_la_app && !esta).then(|| {
        boton(
            format!("sacar-{}", e.id),
            &i::CERRAR,
            "Remove from this app",
            t,
        )
        .on_press(move |s: &mut App, _: &mut Tx| s.devices.sacando = Some(id.clone()))
    });
    let principal = row()
        .w_full()
        .min_h(60.0)
        .px(16.0)
        .py(12.0)
        .gap(12.0)
        .center_y()
        .child(icon(dibujo(e.clase), 16.0).color(c.muted_foreground))
        .child(
            col()
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .gap(2.0)
                .child(
                    row()
                        .w_full()
                        .gap(8.0)
                        .center_y()
                        .child(
                            text(una_linea(&e.nombre))
                                .font(sm(500.0))
                                .color(c.foreground)
                                .truncate()
                                .shrink()
                                .min_w(0.0),
                        )
                        .children(esta.then(|| {
                            row()
                                .h(18.0)
                                .px(6.0)
                                .radius(4.0)
                                .center()
                                .shrink_by(0.0)
                                .fill(c.muted)
                                .child(chico("This computer", 500.0).color(c.muted_foreground))
                        })),
                )
                .child(
                    row()
                        .w_full()
                        .gap(6.0)
                        .center_y()
                        .child(el().w(6.0).h(6.0).radius(3.0).fill(color))
                        .child(
                            chico(detalle, 400.0)
                                .color(c.muted_foreground)
                                .truncate()
                                .shrink()
                                .min_w(0.0),
                        ),
                ),
        )
        .children(vence)
        .children(e.nivel.map(|n| {
            text(n)
                .font(sm(400.0))
                .color(c.muted_foreground)
                .shrink_by(0.0)
        }))
        .children(sacar);
    let confirmar = (s.devices.sacando.as_ref() == Some(&e.id)).then(|| {
        let id = e.id.clone();
        row()
            .key("sacar-seguro")
            .w_full()
            .pl(44.0)
            .pr(16.0)
            .pb(12.0)
            .gap(8.0)
            .center_y()
            .child(
                chico(
                    "Its threads leave the sidebar. Nothing changes on that computer.",
                    400.0,
                )
                .color(c.muted_foreground)
                .wrap()
                .grow(1.0)
                .shrink()
                .min_w(0.0),
            )
            .child(boton_texto("sacar-no", "Cancel", false, t, |s, _| {
                s.devices.sacando = None;
            }))
            .child(boton_texto("sacar-si", "Remove", true, t, move |s, tx| {
                s.sacar(&id, tx);
            }))
    });
    col()
        .key(format!("equipo-{}", e.id))
        .role("listitem")
        .label(format!("{}, {dice}", e.nombre))
        .w_full()
        .border_sides([if primera { 0.0 } else { 1.0 }, 0.0, 0.0, 0.0], c.border)
        .child(principal)
        .children(confirmar)
}

/// Lo que ocupa el lugar del chat.
pub fn ver(s: &App, luces: f32) -> El {
    let t = s.tema();
    let c = &t.c;
    let oculta = s.barra.oculta;
    let encabezado = row()
        .key("devices-encabezado")
        .w_full()
        .h(52.0)
        .pl(if oculta {
            crate::barra::orilla(luces)
        } else {
            20.0
        })
        .pr(12.0)
        .gap(6.0)
        .center_y()
        .window_drag()
        .children(oculta.then(|| {
            boton("desplegar-barra", &i::DESPLEGAR, "Show sidebar", t)
                .on_press(|s: &mut App, tx: &mut Tx| s.mostrar_barra(true, tx))
        }))
        .child(
            text("Devices")
                .role("heading")
                .font(sm(500.0))
                .color(c.foreground),
        )
        .child(spacer())
        .child(
            boton("devices-cerrar", &i::CERRAR, "Close", t)
                .on_press(|s: &mut App, tx: &mut Tx| s.abrir_devices(false, tx)),
        );
    let titulo = row()
        .w_full()
        .px(16.0)
        .gap(16.0)
        .center_y()
        .child(
            col()
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .gap(2.0)
                .child(
                    text("Your devices")
                        .font(letra(16.0, 24.0, 600.0))
                        .color(c.foreground),
                )
                .child(
                    chico("Computers and phones that can work with this app.", 400.0)
                        .color(c.muted_foreground),
                ),
        )
        .child(
            boton_texto("devices-sumar", "Add device", true, t, |s, tx| {
                s.abrir_dialogo(tx)
            })
            .shrink_by(0.0),
        );
    let equipos = &s.devices.equipos;
    let lista = if equipos.is_empty() {
        col()
            .key("devices-vacia")
            .w_full()
            .py(40.0)
            .gap(6.0)
            .center()
            .child(icon(&i::EQUIPO, 24.0).color(c.muted_foreground.alpha(0.6)))
            .child(
                text("No devices yet")
                    .font(sm(500.0))
                    .color(c.foreground)
                    .mt(6.0),
            )
            .child(chico("Add the computer where T3 Code runs.", 400.0).color(c.muted_foreground))
    } else {
        col().w_full().children(
            equipos
                .iter()
                .enumerate()
                .map(|(n, e)| fila(s, e, n == 0, t)),
        )
    };
    col()
        .key("devices")
        .role("main")
        .label("Devices")
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .h_full()
        .fill(c.background)
        .child(encabezado)
        .child(
            col()
                .key("devices-rollo")
                .grow(1.0)
                .shrink()
                .min_h(0.0)
                .w_full()
                .scroll(ScrollSpec::default())
                .child(
                    row().w_full().justify_center().child(
                        col()
                            .w_full()
                            .max_w(ANCHO)
                            .px(24.0)
                            .pt(24.0)
                            .pb(48.0)
                            .gap(12.0)
                            .child(titulo)
                            .children(s.devices.falla.as_deref().map(|f| falla(f, t)))
                            .child(
                                col()
                                    .key("devices-lista")
                                    .role("list")
                                    .w_full()
                                    .radius(12.0)
                                    .border(1.0, c.border)
                                    .child(lista),
                            ),
                    ),
                ),
        )
}

pub fn falla(dice: &str, t: &Tema) -> El {
    row()
        .key("devices-falla")
        .role("alert")
        .w_full()
        .px(12.0)
        .py(8.0)
        .gap(8.0)
        .radius(8.0)
        .fill(t.c.error_surface)
        .child(
            icon(&i::ALERTA, 14.0)
                .color(t.c.error_foreground)
                .mt(1.0)
                .shrink_by(0.0),
        )
        .child(
            chico(dice.to_owned(), 400.0)
                .color(t.c.error_foreground)
                .wrap()
                .grow(1.0)
                .shrink()
                .min_w(0.0),
        )
}

/// Clave, texto, si es la elegida y qué hace.
pub type Opcion = (&'static str, &'static str, bool, fn(&mut App, &mut Tx));

/// Unas pocas opciones en una tira de este ancho: la elegida, resaltada.
pub fn tira<const N: usize>(opciones: [Opcion; N], ancho: f32, t: &Tema) -> El {
    let c = &t.c;
    let n = N as f32;
    row()
        .w_full()
        .role("radiogroup")
        .padding(2.0)
        .gap(2.0)
        .radius(8.0)
        .fill(c.input.alpha(c.input.a * 0.4))
        .children(opciones.into_iter().map(|(clave, dice, elegida, f)| {
            let b = row()
                .key(clave)
                .role("radio")
                .label(dice)
                .checked(elegida)
                .h(24.0)
                // Partes iguales, sin contar el relleno ni lo que las separa.
                .w((ancho - 4.0 - 2.0 * (n - 1.0)) / n)
                .radius(6.0)
                .center()
                .cursor(Cursor::Pointer)
                .on_press(f);
            let letras = text(dice).font(sm(500.0));
            if elegida {
                b.fill(if t.oscuro {
                    c.input.alpha(c.input.a * 0.72)
                } else {
                    c.background
                })
                .child(letras.color(c.foreground))
            } else {
                b.child(letras.color(c.muted_foreground))
            }
        }))
}

pub fn rotulo(dice: &'static str, t: &Tema) -> El {
    chico(dice, 500.0).color(t.c.foreground)
}

fn explica(dice: impl Into<String>, t: &Tema) -> El {
    chico(dice, 400.0)
        .color(t.c.muted_foreground)
        .wrap()
        .w_full()
}

fn marco(campo: El, t: &Tema) -> El {
    caja_de_campo(
        campo.on_submit(|s: &mut App, _: &mut Tx| s.seguir_dialogo()),
        t,
    )
}

/// El borde de un campo de una línea.
pub fn caja_de_campo(campo: El, t: &Tema) -> El {
    row()
        .w_full()
        .h(32.0)
        .px(10.0)
        .center_y()
        .radius(8.0)
        .border(1.0, t.c.input)
        .child(
            campo
                .color(t.c.foreground)
                .caret(t.c.foreground, t.c.primary.alpha(0.35))
                .no_focus_ring()
                .grow(1.0)
                .shrink()
                .min_w(0.0),
        )
}

fn nivel(d: &Dialogo, t: &Tema) -> El {
    let c = &t.c;
    let explicado = match RuntimeMode::ALL
        .into_iter()
        .find(|m| m.as_str() == d.nivel.as_str())
    {
        Some(m) => nombre_permisos(m).2,
        None => "Read projects and threads. Cannot start or change anything.",
    };
    col()
        .w_full()
        .gap(6.0)
        .child(rotulo("Access", t))
        .child(col().role("radiogroup").label("Access").w_full().children(
            Access::ALL.into_iter().map(|a| {
                let elegido = a == d.nivel;
                row()
                    .key(format!("nivel-{}", a.as_str()))
                    .role("radio")
                    .label(nombre_nivel(a))
                    .checked(elegido)
                    .w_full()
                    .h(28.0)
                    .px(8.0)
                    .gap(8.0)
                    .radius(6.0)
                    .center_y()
                    .cursor(Cursor::Pointer)
                    .hover_fill(c.accent)
                    .on_press(move |s: &mut App, _: &mut Tx| {
                        if let Some(d) = &mut s.devices.dialogo {
                            d.nivel = a;
                        }
                    })
                    .child(
                        el().w(14.0)
                            .h(14.0)
                            .radius(7.0)
                            .center()
                            .border(1.0, if elegido { c.primary } else { c.input })
                            .children(
                                elegido.then(|| el().w(6.0).h(6.0).radius(3.0).fill(c.primary)),
                            ),
                    )
                    .child(text(nombre_nivel(a)).font(sm(400.0)).color(c.foreground))
            }),
        ))
        .child(explica(explicado, t))
}

fn para(d: &Dialogo, aca: &str, t: &Tema) -> El {
    let cambiar = |p: Para| -> fn(&mut App, &mut Tx) {
        match p {
            Para::App => |s, _| cambiar_para(s, Para::App),
            Para::Agentes => |s, _| cambiar_para(s, Para::Agentes),
        }
    };
    let (una, otra, dice) = match (d.modo, d.para) {
        (Modo::Pegar, Para::App) => (
            "This app",
            "Agents",
            "See its threads in the sidebar and work on them from here.".to_owned(),
        ),
        (Modo::Pegar, Para::Agentes) => (
            "This app",
            "Agents",
            format!("Let agents on {aca} work on that computer."),
        ),
        (Modo::Crear, Para::App) => (
            "An app",
            "Another computer",
            format!("For T4 or T3 Code on a phone or another computer, to use {aca}."),
        ),
        (Modo::Crear, Para::Agentes) => (
            "An app",
            "Another computer",
            format!("Let agents on another computer work on {aca}."),
        ),
    };
    let es_app = d.para == Para::App;
    col()
        .key("devices-para")
        .w_full()
        .gap(6.0)
        .child(rotulo("Who will use it", t))
        .child(tira(
            [
                ("para-app", una, es_app, cambiar(Para::App)),
                ("para-agentes", otra, !es_app, cambiar(Para::Agentes)),
            ],
            DIALOGO - 40.0,
            t,
        ))
        .child(explica(dice, t))
}

fn cambiar_para(s: &mut App, p: Para) {
    if let Some(d) = s.devices.dialogo.as_mut().filter(|d| !d.ocupado) {
        d.para = p;
        d.falla = None;
    }
}

fn pegar(d: &Dialogo, aca: &str, t: &Tema) -> Vec<El> {
    let c = &t.c;
    let invitacion = secret_input(&d.invitacion, sm(400.0))
        .key(INVITACION)
        .label("Invitation or code")
        .placeholder("Paste it here", c.muted_foreground)
        .on_secret_edit_opt(|s: &mut App| -> Option<&mut SecretInput> {
            Some(&mut s.devices.dialogo.as_mut()?.invitacion)
        });
    let mut v = vec![
        col()
            .w_full()
            .gap(6.0)
            .child(rotulo("Invitation or code", t))
            .child(marco(invitacion, t))
            .child(match d.destino() {
                Some(url) => explica(format!("Connects to {url}"), t).key("devices-destino"),
                None => explica(
                    "Create it on the other computer, in Add device or in T3 Code.",
                    t,
                ),
            }),
    ];
    if d.pide_direccion() {
        let direccion = text_input(&d.direccion, sm(400.0))
            .key(DIRECCION)
            .label("Address")
            .placeholder("http://192.168.1.20:3773", c.muted_foreground)
            .single_line()
            .on_edit_opt(|s: &mut App| -> Option<&mut TextEdit> {
                Some(&mut s.devices.dialogo.as_mut()?.direccion)
            });
        v.push(
            col()
                .w_full()
                .key("devices-otra-direccion")
                .gap(6.0)
                .child(rotulo("Address of the other computer", t))
                .child(marco(direccion, t)),
        );
    }
    v.push(para(d, aca, t));
    if d.para == Para::Agentes {
        v.push(nivel(d, t));
    }
    v
}

fn codigo(d: &Dialogo, c: &Creado, ahora: i64, t: &Tema) -> Vec<El> {
    let k = &t.c;
    let vencio = d.vencio(ahora);
    let visto = match d.a_la_vista && !vencio {
        true => c.invitacion.code.clone(),
        false => "•".repeat(12),
    };
    let caja = row()
        .key("codigo")
        // Quien lee la pantalla tampoco recibe el código sin pedirlo.
        .label(if d.a_la_vista { "Code" } else { "Hidden code" })
        .w_full()
        .h(44.0)
        .pl(14.0)
        .pr(8.0)
        .gap(8.0)
        .radius(8.0)
        .center_y()
        .fill(k.muted)
        .child(
            text(visto)
                .font(letra(16.0, 24.0, 600.0))
                .color(if vencio {
                    k.muted_foreground
                } else {
                    k.foreground
                })
                .truncate()
                .grow(1.0)
                .shrink()
                .min_w(0.0),
        )
        .children((!vencio).then(|| {
            let (dibujo, dice) = match d.a_la_vista {
                true => (&i::OJO_TACHADO, "Hide code"),
                false => (&i::OJO, "Show code"),
            };
            boton("codigo-ver", dibujo, dice, t).on_press(|s: &mut App, _: &mut Tx| {
                if let Some(d) = &mut s.devices.dialogo {
                    d.a_la_vista = !d.a_la_vista;
                }
            })
        }));
    let mut v = vec![caja];
    if vencio {
        v.push(explica("This code expired. Create another one.", t));
        return v;
    }
    if c.direcciones.is_empty() {
        v.push(explica(
            "This computer only answers to itself. To use the code from another device, turn on \
             network access in T3 Code first.",
            t,
        ));
    } else {
        v.push(
            col()
                .w_full()
                .gap(2.0)
                .child(rotulo("Address", t))
                .children(c.direcciones.iter().enumerate().map(|(n, url)| {
                    let elegida = n == c.elegida;
                    row()
                        .key(format!("direccion-{n}"))
                        .role("radio")
                        .label(url.clone())
                        .checked(elegida)
                        .w_full()
                        .h(28.0)
                        .px(8.0)
                        .gap(8.0)
                        .radius(6.0)
                        .center_y()
                        .cursor(Cursor::Pointer)
                        .hover_fill(k.accent)
                        .on_press(move |s: &mut App, _: &mut Tx| {
                            if let Some(d) = &mut s.devices.dialogo
                                && let Some(c) = &mut d.codigo
                            {
                                c.elegida = n;
                                d.copiado = false;
                            }
                        })
                        .child(
                            icon(&i::TILDE, 14.0)
                                .color(k.foreground)
                                .opacity(if elegida { 1.0 } else { 0.0 }),
                        )
                        .child(
                            text(url.clone())
                                .font(sm(400.0))
                                .color(k.foreground)
                                .truncate()
                                .shrink()
                                .min_w(0.0),
                        )
                })),
        );
    }
    v.push(explica(
        format!(
            "Works once. Expires in {}. Anyone who has it can get in.",
            despierta(ahora, c.invitacion.expires_at)
        ),
        t,
    ));
    v
}

fn listo(nombre: &str, t: &Tema) -> El {
    col()
        .key("devices-listo")
        .role("status")
        .w_full()
        .py(20.0)
        .gap(8.0)
        .center()
        .child(icon(&i::ISSUE_CERRADO, 24.0).color(t.c.success_foreground))
        .child(
            text(format!("{} was added", una_linea(nombre)))
                .font(sm(500.0))
                .color(t.c.foreground)
                .truncate()
                .max_w(DIALOGO - 48.0),
        )
}

/// El diálogo de Add device, encima de toda la ventana.
pub fn flotantes(s: &App) -> Vec<El> {
    let Some(d) = s.devices.dialogo.as_ref().filter(|_| s.devices.abierta) else {
        return Vec::new();
    };
    let t = s.tema();
    let c = &t.c;
    let aca = una_linea(&s.nombre_de_aca());
    let cerrar = |s: &mut App| s.devices.dialogo = None;
    // Cada contenido con su clave: al cambiar, ninguno hereda el estado del anterior.
    let contenido = match (&d.hecho, &d.codigo, d.modo) {
        (Some(_), ..) => "devices-cuerpo-listo",
        (_, Some(_), _) => "devices-cuerpo-codigo",
        (.., Modo::Pegar) => "devices-cuerpo-pegar",
        (.., Modo::Crear) => "devices-cuerpo-crear",
    };
    let mut cuerpo: Vec<El> = Vec::new();
    let mut botones: Vec<El> = Vec::new();
    let salir = |dice| boton_texto("devices-salir", dice, false, t, move |s, _| cerrar(s));
    if let Some(nombre) = &d.hecho {
        cuerpo.push(listo(nombre, t));
        botones.push(salir("Done"));
    } else {
        let pegando = d.modo == Modo::Pegar;
        cuerpo.push(tira(
            [
                ("modo-pegar", "Use a code", pegando, |s, tx| {
                    s.cambiar_modo(Modo::Pegar, tx)
                }),
                ("modo-crear", "Create a code", !pegando, |s, tx| {
                    s.cambiar_modo(Modo::Crear, tx)
                }),
            ],
            DIALOGO - 40.0,
            t,
        ));
        match (&d.codigo, d.modo) {
            (Some(creado), _) => {
                cuerpo.extend(codigo(d, creado, s.ahora_ms(), t));
                botones.push(salir("Close"));
                botones.push(if d.vencio(s.ahora_ms()) {
                    boton_texto("devices-seguir", "Create code", true, t, |s, _| {
                        s.seguir_dialogo()
                    })
                } else {
                    let dice = match (d.copiado, creado.direcciones.is_empty()) {
                        (true, _) => "Copied",
                        (false, true) => "Copy code",
                        (false, false) => "Copy invitation",
                    };
                    boton_texto("devices-copiar", dice, true, t, |s, tx| s.copiar_codigo(tx))
                });
            }
            (None, modo) => {
                if modo == Modo::Pegar {
                    cuerpo.extend(pegar(d, &aca, t));
                } else {
                    cuerpo.push(para(d, &aca, t));
                    if d.para == Para::Agentes {
                        cuerpo.push(nivel(d, t));
                    }
                }
                let dice = if modo == Modo::Pegar {
                    "Add device"
                } else {
                    "Create code"
                };
                botones.push(salir("Cancel"));
                let b = boton_texto("devices-seguir", dice, true, t, |s, _| s.seguir_dialogo());
                botones.push(if d.ocupado {
                    b.disabled(true)
                        .opacity(0.64)
                        .child(girando(14.0, rune::Color::WHITE))
                } else {
                    b
                });
            }
        }
        if let Some(f) = &d.falla {
            cuerpo.push(falla(f, t));
        }
    }
    let hoja = col()
        .key("devices-dialogo")
        .role("dialog")
        .label("Add device")
        .w(DIALOGO)
        .padding(20.0)
        .gap(16.0)
        .radius(14.0)
        .fill(c.background)
        .border(1.0, c.border)
        .shadow(
            16.0,
            48.0,
            rune::Color::BLACK.alpha(if t.oscuro { 0.6 } else { 0.18 }),
        )
        .child(
            row()
                .w_full()
                .center_y()
                .child(
                    text("Add device")
                        .role("heading")
                        .font(letra(16.0, 24.0, 600.0))
                        .color(c.foreground),
                )
                .child(spacer())
                .child(
                    boton("devices-cruz", &i::CERRAR, "Close dialog", t)
                        .on_press(move |s: &mut App, _: &mut Tx| cerrar(s)),
                ),
        )
        .child(col().key(contenido).w_full().gap(16.0).children(cuerpo))
        .child(
            row()
                .w_full()
                .gap(8.0)
                .center_y()
                .child(spacer())
                .children(botones),
        )
        .modal(true, cerrar);
    vec![
        el().key("devices-velo")
            .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
            .center()
            .fill(rune::Color::BLACK.alpha(if t.oscuro { 0.5 } else { 0.32 }))
            .child(hoja),
    ]
}
