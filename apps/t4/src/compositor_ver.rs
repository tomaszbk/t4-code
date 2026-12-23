//! El dibujo del compositor. Medidas y textos de `apps/web/src/components/chat/{ChatComposer,
//! ComposerControl,ComposerPrimaryActions,ComposerFooterControls,ReadOnlyComposerBar}.tsx` de T3 Code
//! (MIT).

use rune::{
    Align, Color, Cursor, El, HasPopup, Icon, ScrollSpec, Shadow, Side, Tx, col, el, icon, row,
    spacer, text, text_input,
};
use t3_actions::config::{ModelOption, OptionKind};
use t3_actions::{OptionValue, RuntimeMode};

use crate::acciones_ver;
use crate::adjuntos_ver;
use crate::app::App;
use crate::cola;
use crate::compositor::{Boton, ESCRIBIR, Menu, Traba, es_esfuerzo};
use crate::iconos as i;
use crate::nombrar_ver;
use crate::nuevo_ver;
use crate::pedidos_ver;
use crate::selector;
use crate::tema::{Tema, chico, letra, sm, xs};

/// `max-h-52` del campo de T3.
pub const ALTO_MAXIMO: f32 = 208.0;
const ALTO_MINIMO: f32 = 54.0;
const RENGLON: f32 = 22.75;

/// Un control al pie: `ComposerControl` de tamaño `sm`.
/// Un color con menos opacidad de la que ya tiene: `border/70` en T3. `alpha` la reemplaza.
pub fn capa(c: Color, cuanto: f32) -> Color {
    c.alpha(c.a * cuanto)
}

/// El color del dibujo de cada agente (`providerTextColor`).
pub fn marca(driver: &str, t: &Tema) -> Color {
    match driver {
        "claudeAgent" => t.claude,
        "antigravity" => Color::srgba_u8(0x5b, 0x87, 0xbf, 255),
        _ => t.c.foreground.alpha(0.8),
    }
}

pub fn control(clave: &'static str, dice: impl Into<String>, t: &Tema) -> El {
    let dice = dice.into();
    row()
        .key(clave)
        .role("button")
        .label(dice.clone())
        .help(dice)
        .help_above()
        .h(28.0)
        .px(8.0)
        .gap(6.0)
        .radius(8.0)
        .center_y()
        .cursor(Cursor::Pointer)
        .hover_fill(t.c.accent)
        .preserve_focus_on_press(true)
}

fn rotulo(dice: impl Into<String>, t: &Tema) -> El {
    text(dice.into())
        .font(sm(500.0))
        .color(t.c.foreground.alpha(0.8))
        .truncate()
}

pub fn nombre_permisos(m: RuntimeMode) -> (&'static Icon, &'static str, &'static str) {
    match m {
        RuntimeMode::ApprovalRequired => (
            &i::CANDADO,
            "Supervised",
            "Ask before commands and file changes.",
        ),
        RuntimeMode::AutoAcceptEdits => (
            &i::EDITA,
            "Auto-accept edits",
            "Auto-approve edits, ask before other actions.",
        ),
        RuntimeMode::Auto => (
            &i::ESCUDO,
            "Auto",
            "Supported providers approve routine actions; others still ask.",
        ),
        RuntimeMode::FullAccess => (
            &i::SIN_ESCUDO,
            "Full access",
            "Allow commands and edits without prompts.",
        ),
    }
}

/// Lo que sigue al nombre del modelo: el esfuerzo y las opciones que no son las de siempre.
fn detalles(opciones: &[ModelOption]) -> (Vec<String>, bool) {
    let mut palabras = Vec::new();
    let mut rapido = false;
    for o in opciones {
        match (&o.kind, o.current()) {
            (OptionKind::Toggle { .. }, Some(OptionValue::Flag(true))) => match o.id.as_str() {
                "fastMode" => rapido = true,
                _ => palabras.push(o.label.clone()),
            },
            (OptionKind::Select { choices, .. }, Some(OptionValue::Text(v))) => {
                let Some(elegida) = choices.iter().find(|c| c.id == v) else {
                    continue;
                };
                if es_esfuerzo(o) {
                    palabras.insert(0, elegida.label.clone());
                } else if o.id == "serviceTier" {
                    rapido |= !elegida.is_default && elegida.id != "default";
                } else if !elegida.is_default {
                    palabras.push(elegida.label.clone());
                }
            }
            _ => {}
        }
    }
    (palabras, rapido)
}

fn boton_modelo(s: &App, t: &Tema) -> El {
    let c = &t.c;
    let d = &s.comp.datos;
    let (palabras, rapido) = detalles(&d.opciones);
    let nombre = match d.modelo.is_empty() {
        true => "Select model".to_owned(),
        false => d.modelo.clone(),
    };
    let dibujo = d
        .proveedor
        .as_ref()
        .map(|p| i::proveedor(&p.driver).unwrap_or(&i::AGENTE));
    let tinta = d
        .proveedor
        .as_ref()
        .map_or(c.foreground, |p| marca(&p.driver, t));
    control("elegir-modelo", format!("Model: {nombre}"), t)
        .has_popup(HasPopup::Dialog)
        .expanded(s.comp.menu == Some(Menu::Modelo))
        .shrink()
        .min_w(0.0)
        .on_press(|s: &mut App, tx: &mut Tx| s.abrir_menu(Menu::Modelo, tx))
        .children(dibujo.map(|d| icon(d, 16.0).color(tinta)))
        .child(rotulo(nombre, t).max_w(224.0).shrink().min_w(0.0))
        .children(palabras.into_iter().map(|p| {
            text(p)
                .font(sm(400.0))
                .color(c.muted_foreground)
                .max_w(96.0)
                .truncate()
        }))
        .children(rapido.then(|| icon(&i::RAPIDO, 12.0).color(c.muted_foreground)))
}

pub fn boton_permisos(s: &App, t: &Tema) -> Option<El> {
    let d = &s.comp.datos;
    // En un hilo nuevo están siempre a la vista, debajo de la caja.
    let m = match s.borrador() {
        Some(_) => d.permisos,
        None => d.permisos.filter(|m| Some(*m) != d.de_fabrica),
    }?;
    let (dibujo, nombre, _) = nombre_permisos(m);
    let (lado, dice) = match s.borrador() {
        Some(_) => (
            12.0,
            chico(nombre.to_owned(), 400.0).color(t.c.muted_foreground),
        ),
        None => (16.0, rotulo(nombre, t)),
    };
    Some(
        control("elegir-permisos", format!("Permissions: {nombre}"), t)
            .has_popup(HasPopup::Menu)
            .on_press(|s: &mut App, tx: &mut Tx| {
                s.abrir_menu(Menu::Permisos("elegir-permisos"), tx)
            })
            .child(icon(dibujo, lado).color(t.c.muted_foreground))
            .child(dice),
    )
}

/// T3 sacó de la web el interruptor de planificar, aunque el servidor lo sigue teniendo. Este es
/// propio, con la forma de los otros controles.
fn boton_plan(s: &App, t: &Tema) -> Option<El> {
    let c = &t.c;
    let d = &s.comp.datos;
    let p = d.proveedor.as_ref()?;
    // Como el resto de T3: lo que este agente no tiene no se muestra.
    if !p.plans && !d.plan {
        return None;
    }
    let dice = match d.plan {
        true => "Plan mode is on: the agent plans and does not change anything",
        false => "Plan first, without changing anything",
    };
    let b = control("modo-plan", dice, t)
        .checked(d.plan)
        .on_press(|s: &mut App, _: &mut Tx| s.alternar_plan());
    Some(match d.plan {
        true => b
            .fill(c.primary.alpha(0.1))
            .hover_fill(c.primary.alpha(0.16))
            .child(icon(&i::PLAN, 16.0).color(c.primary))
            .child(text("Plan").font(sm(500.0)).color(c.primary)),
        false => b.child(icon(&i::PLAN, 16.0).color(c.muted_foreground)),
    })
}

fn redondo(clave: &'static str, dice: &str, dibujo: &'static Icon, tam: f32) -> El {
    redondo_de(Color::WHITE, clave, dice, dibujo, tam)
}

fn redondo_de(
    tinta: Color,
    clave: &'static str,
    dice: &str,
    dibujo: &'static Icon,
    tam: f32,
) -> El {
    el().key(clave)
        .role("button")
        .label(dice.to_owned())
        .help(dice.to_owned())
        .help_above()
        .w(32.0)
        .h(32.0)
        .radius(16.0)
        .center()
        .preserve_focus_on_press(true)
        .child(icon(dibujo, tam).color(tinta))
}

fn boton_principal(s: &App, traba: Option<&Traba>, t: &Tema) -> El {
    let c = &t.c;
    let Some(key) = &s.activo else { return el() };
    let traba = traba.filter(|t| **t != Traba::Volviendo);
    let que = s.comp.boton(key, s.reloj, false);
    let escrito = s.escrito().para_mandar();
    let apagado = |b: El| {
        b.disabled(true)
            .fill(c.foreground.alpha(0.12))
            .color(c.muted_foreground)
    };
    let prendido = |b: El| {
        b.fill(c.primary)
            .color(Color::WHITE)
            .cursor(Cursor::Pointer)
            .hover_brightness(1.08)
            .on_press(|s: &mut App, tx: &mut Tx| {
                let alterno = tx.mods().cmd;
                s.accion_principal(alterno, false, tx)
            })
    };
    let rojo = |b: El| b.fill(c.error.alpha(0.9)).color(Color::WHITE);
    let enviar = |dice: &str, dibujo: &'static Icon, tam: f32| match traba {
        Some(por) => apagado(redondo_de(
            c.muted_foreground,
            "enviar",
            por.dice(),
            dibujo,
            tam,
        )),
        None if !escrito => apagado(redondo_de(c.muted_foreground, "enviar", dice, dibujo, tam)),
        None => prendido(redondo("enviar", dice, dibujo, tam)),
    };
    let sin_red = matches!(traba, Some(Traba::SinConexion | Traba::SoloLectura));
    match que {
        Boton::Enviar => enviar("Submit message", &i::FLECHA, 14.0),
        Boton::ALaCola => enviar("Queue message", &i::A_LA_COLA, 16.0),
        Boton::Redirigir => {
            let dice = match s.enter_baja() {
                true => "Steer message. ⌘-click or ⇧⌘↵ to queue",
                false => "Steer message. ⌘-click or ⌘↵ to queue",
            };
            enviar(dice, &i::REDIRIGIR, 16.0)
        }
        Boton::GuardarEdicion => enviar("Update queued message", &i::TILDE, 16.0),
        Boton::Guardando => apagado(redondo_de(
            c.muted_foreground,
            "enviar",
            "Updating queued message",
            &i::TILDE,
            16.0,
        )),
        Boton::Parar if sin_red => apagado(redondo_de(
            c.muted_foreground,
            "parar",
            "Environment disconnected",
            &i::PARAR,
            12.0,
        )),
        Boton::Parar => rojo(redondo("parar", "Stop generation", &i::PARAR, 12.0))
            .cursor(Cursor::Pointer)
            .on_press(|s: &mut App, _: &mut Tx| s.parar()),
        Boton::Parando => rojo(redondo("parar", "Stopping", &i::PARAR, 12.0))
            .disabled(true)
            .opacity(0.5),
        Boton::Seguir if sin_red => apagado(redondo_de(
            c.muted_foreground,
            "seguir",
            "Environment disconnected",
            &i::SEGUIR,
            14.0,
        )),
        Boton::Seguir if s.comp.siguiendo(key) => apagado(redondo_de(
            c.muted_foreground,
            "seguir",
            "Resuming thread",
            &i::SEGUIR,
            14.0,
        )),
        Boton::Seguir => prendido(redondo("seguir", "Resume thread", &i::SEGUIR, 14.0)),
    }
}

/// Un renglón de aviso arriba de la caja.
fn falla(dice: &str, t: &Tema) -> El {
    let c = &t.c;
    row()
        .key("compositor-error")
        .role("alert")
        .w_full()
        .px(12.0)
        .py(8.0)
        .gap(8.0)
        .radius(12.0)
        .center_y()
        .fill(c.error_surface)
        .child(icon(&i::ALERTA, 14.0).color(c.error_foreground))
        .child(
            text(dice.to_owned())
                .font(sm(400.0))
                .color(c.error_foreground)
                .wrap()
                .grow(1.0)
                .shrink()
                .min_w(0.0),
        )
        .child(
            el().key("cerrar-error")
                .role("button")
                .label("Dismiss")
                .w(20.0)
                .h(20.0)
                .radius(6.0)
                .center()
                .cursor(Cursor::Pointer)
                .hover_fill(c.error.alpha(0.12))
                .preserve_focus_on_press(true)
                .on_press(|s: &mut App, _: &mut Tx| s.escrito_mut().error = None)
                .child(icon(&i::CERRAR, 14.0).color(c.error_foreground)),
        )
}

/// En lugar del compositor, cuando la sesión solo mira.
fn solo_lectura(t: &Tema) -> El {
    let c = &t.c;
    row()
        .key("solo-lectura")
        .role("note")
        .w_full()
        .min_h(48.0)
        .py(8.0)
        .px(20.0)
        .gap(12.0)
        .radius(16.0)
        .center_y()
        .fill(t.compositor)
        .border(1.0, c.border)
        .child(icon(&i::CANDADO, 16.0).color(c.muted_foreground))
        .child(text("Read-only").font(sm(400.0)).color(c.foreground))
        .child(
            text("This session cannot send messages. Pair this server again to write.")
                .font(sm(400.0))
                .color(c.muted_foreground)
                .truncate()
                .shrink()
                .min_w(0.0),
        )
}

impl App {
    /// Hasta dónde crece lo que se escribe antes de tener rollo. Abajo quedan los botones.
    pub fn alto_de_lo_escrito(&self) -> f32 {
        ALTO_MAXIMO.min((self.alto.get() - 84.0).max(RENGLON))
    }

    pub fn minimo_de_lo_escrito(&self) -> f32 {
        if self.angosta() { RENGLON } else { ALTO_MINIMO }
    }
}

/// En una pantalla angosta, sin nada escrito, la caja es un solo renglón. Al tocarla se abre con el
/// resto de los controles.
fn cerrada(s: &App) -> bool {
    let e = s.escrito();
    let en_uso =
        e.texto.focused && s.teclado.get() || e.edicion.is_some() || !e.adjuntos.is_empty();
    s.angosta() && s.borrador().is_none() && !en_uso && e.texto.text.is_empty()
}

/// El agente del hilo, para cambiarlo desde la caja cerrada.
fn agente(s: &App, t: &Tema) -> El {
    let d = &s.comp.datos;
    let de = d.proveedor.as_ref().map(|p| p.driver.as_str());
    let dibujo = de.and_then(i::proveedor).unwrap_or(&i::AGENTE);
    let tinta = de.map_or(t.c.foreground, |de| marca(de, t));
    control("elegir-modelo", format!("Model: {}", d.modelo), t)
        .has_popup(HasPopup::Dialog)
        .h(32.0)
        .gap(2.0)
        .on_press(|s: &mut App, tx: &mut Tx| s.abrir_menu(Menu::Modelo, tx))
        .child(icon(dibujo, 18.0).color(tinta))
        .child(icon(&i::ABAJO, 12.0).color(t.c.muted_foreground))
}

fn caja(s: &App, traba: Option<&Traba>, t: &Tema) -> El {
    let c = &t.c;
    let e = s.escrito();
    let (angosta, cerrada) = (s.angosta(), cerrada(s));
    let escribir = text_input(&e.texto, letra(14.0, 22.75, 400.0))
        .key(ESCRIBIR)
        .label("Message")
        .placeholder(
            match (e.edicion.is_some(), s.aprobacion_abierta()) {
                (true, _) => "Edit the queued message",
                (_, Some(_)) if angosta => "Decline and say why",
                (_, Some(a)) if a.takes_feedback => "Send feedback to decline this request",
                (_, Some(_)) => "Send a message to decline and redirect the agent",
                _ if angosta => "Ask anything",
                _ => "Ask anything. @ files, $ skills, / commands",
            },
            c.muted_foreground,
        )
        .color(c.foreground)
        .caret(c.foreground, c.primary.alpha(0.35))
        .no_focus_ring()
        .w_full()
        .min_h(s.minimo_de_lo_escrito())
        .on_edit(|s: &mut App| &mut s.escrito_mut().texto)
        .pill_style(nombrar_ver::ficha(t))
        .pill_copy_text(|id| Some(id.to_owned()))
        .on_input_change(|s: &mut App, tx: &mut Tx| {
            s.escribio();
            s.poner_menciones(true, tx);
        })
        .on_input_press(|_: &mut App, _, tx: &mut Tx| {
            // El cursor se mueve recién después: el menú se fija entonces.
            tx.request_poll();
            false
        })
        .on_input_key(|s: &mut App, ev, tx| s.tecla_al_escribir(ev, tx))
        .on_input_paste(|s: &mut App, que, _: &mut Tx| s.pegar(que))
        .return_inserts_newline(angosta || s.enter_baja())
        .on_submit(|s: &mut App, tx: &mut Tx| {
            if !tx.key_repeat() {
                s.accion_principal(false, true, tx);
            }
        });
    let campo = col()
        .key("escribir-rollo")
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .max_h(s.alto_de_lo_escrito())
        .scroll(ScrollSpec::default())
        .child(escribir);
    let renglon = row()
        .key("renglon")
        .w_full()
        .center_y()
        .children(cerrada.then(|| adjuntos_ver::clip(s, t)))
        .child(campo.px(7.0))
        .children(cerrada.then(|| agente(s, t)))
        .children(cerrada.then(|| boton_principal(s, traba, t)));
    let pie = (!cerrada).then(|| {
        row()
            .w_full()
            .h(32.0)
            .center_y()
            .child(adjuntos_ver::clip(s, t))
            .child(spacer())
            .child(controles(s, t))
            .child(el().w(8.0))
            .child(boton_principal(s, traba, t))
    });
    let marco = marco(ESCRIBIR, t);
    let marco = match (angosta, cerrada) {
        (_, true) => marco.radius(24.0).padding(7.0),
        (true, _) => marco.radius(24.0).pt(12.0).gap(8.0),
        _ => marco,
    };
    let caja = marco
        .children(adjuntos_ver::ver(s, t))
        .child(renglon)
        .children(pie);
    col()
        .key("caja")
        .w_full()
        .children(nombrar_ver::cajon(s, t))
        .children(acciones_ver::avisos(s, t))
        .child(caja)
}

/// La caja del compositor. Un clic en cualquier parte va al campo `foco`.
pub fn marco(foco: &'static str, t: &Tema) -> El {
    let caja = col()
        .key("compositor")
        .w_full()
        .radius(16.0)
        .fill(t.compositor)
        .border(1.0, t.c.border)
        .px(9.0)
        .pt(16.0)
        .pb(9.0)
        .cursor(Cursor::Text)
        .on_press(move |_: &mut App, tx: &mut Tx| tx.focus(foco, false));
    match t.oscuro {
        true => caja,
        false => caja.box_shadow(Shadow {
            x: 0.0,
            y: 1.0,
            blur: 2.0,
            spread: 0.0,
            color: Color::BLACK.alpha(0.05),
            inset: false,
        }),
    }
}

/// Los controles que van al pie con un mensaje o con una respuesta.
pub fn controles(s: &App, t: &Tema) -> El {
    row()
        .gap(2.0)
        .center_y()
        .shrink()
        .min_w(0.0)
        .children(boton_plan(s, t))
        .child(boton_modelo(s, t))
        .children(match s.borrador() {
            Some(_) => None,
            None => boton_permisos(s, t),
        })
}

/// La cola, los avisos y la caja, al pie del hilo, y arriba
/// lo que los agentes piden.
pub fn ver(s: &App, ancho: f32) -> Option<El> {
    let key = s.activo.as_ref()?;
    if s.sin_destino() {
        return None;
    }
    let t = s.tema();
    let traba = s.comp.traba(key);
    let mira = traba == Some(Traba::SoloLectura);
    let pregunta = s.pregunta().filter(|_| !mira);
    let adentro = col()
        .w_full()
        .max_w(ancho)
        .gap(8.0)
        .children(pedidos_ver::tarjetas(s, t))
        .children(cola::ver(s, key, !mira, t))
        .children(s.escrito().error.as_deref().map(|e| falla(e, t)))
        .child(match (mira, pregunta) {
            (true, _) => solo_lectura(t),
            (_, Some((clave, q))) => pedidos_ver::pregunta(s, &clave, q, traba.as_ref(), t),
            _ if s.ped.interno.is_some() => pedidos_ver::subagente(s, t),
            _ => caja(s, traba.as_ref(), t),
        });
    let margen = if s.angosta() { 8.0 } else { 20.0 };
    Some(
        row()
            .key("pie")
            .w_full()
            .px(margen)
            .pb(margen)
            .pt(4.0)
            .justify_center()
            .child(adentro),
    )
}

/// La superficie de un menú que flota: `MenuPopup` y `PopoverPopup`.
pub fn flotante(clave: &'static str, ancla: impl Into<String>, t: &Tema) -> El {
    let sombra = |y: f32, blur: f32, spread: f32, a: f32| Shadow {
        x: 0.0,
        y,
        blur,
        spread,
        color: Color::BLACK.alpha(a),
        inset: false,
    };
    col()
        .key(clave)
        .radius(12.0)
        .fill(t.c.card)
        .border(1.0, t.c.border)
        .clip_rounded(12.0)
        .box_shadow(sombra(10.0, 15.0, -3.0, 0.1))
        .box_shadow(sombra(4.0, 6.0, -4.0, 0.1))
        .anchored(ancla, Side::Top, Align::End, 6.0)
        .modal_tx(true, |s: &mut App, tx: &mut Tx| s.cerrar_menu(tx))
}

fn menu_permisos(s: &App, ancla: &'static str, t: &Tema) -> El {
    let c = &t.c;
    let d = &s.comp.datos;
    let actual = d.permisos.unwrap_or(RuntimeMode::FullAccess);
    let mirado = s.comp.mirando.unwrap_or(actual);
    let modos = d.proveedor.as_ref().map(|p| &p.runtime_modes);
    let por = |m: RuntimeMode| -> Option<String> {
        if modos.is_some_and(|todos| !todos.contains(&m)) {
            let quien = d.proveedor.as_ref().map_or("this agent", |p| &p.name);
            return Some(format!("Not supported by {quien}."));
        }
        let (_, motivo) = d.vedados.iter().find(|(v, _)| *v == m)?;
        Some(
            match motivo.as_str() {
                "managed-settings" => "Turned off by your organization's settings.",
                "user-settings" => "Turned off by your user settings.",
                "project-settings" => "Turned off by this project's settings.",
                _ => "Turned off by the agent's settings.",
            }
            .to_owned(),
        )
    };
    let botones = RuntimeMode::ALL.into_iter().map(|m| {
        let (dibujo, nombre, _) = nombre_permisos(m);
        let elegido = m == actual;
        let b = el()
            .key(format!("permisos-{}", m.as_str()))
            .role("menuitemradio")
            .label(nombre)
            .checked(elegido)
            .h(24.0)
            .grow(1.0)
            .radius(6.0)
            .center()
            .on_hover_change(move |s: &mut App, si: bool, _: &mut Tx| match si {
                true => s.comp.mirando = Some(m),
                false if s.comp.mirando == Some(m) => s.comp.mirando = None,
                false => {}
            })
            .child(icon(dibujo, 14.0).color(match elegido {
                true => c.foreground,
                false => c.muted_foreground,
            }));
        let b = if elegido {
            b.fill(capa(c.input, 0.72))
        } else {
            b
        };
        match por(m) {
            Some(_) => b.disabled(true).opacity(0.4),
            None => b
                .cursor(Cursor::Pointer)
                .on_press(move |s: &mut App, tx: &mut Tx| {
                    s.elegir_permisos(m);
                    s.a_escribir(tx);
                }),
        }
    });
    let (_, nombre, dice) = nombre_permisos(mirado);
    flotante("menu-permisos", ancla, t)
        .role("menu")
        .label("Permissions")
        .w(288.0)
        .px(12.0)
        .py(10.0)
        .gap(6.0)
        .child(chico("Permissions", 500.0).color(c.muted_foreground))
        .child(
            row()
                .w_full()
                .px(2.0)
                .py(2.0)
                .radius(8.0)
                .fill(capa(c.input, 0.4))
                .children(botones),
        )
        .child(
            col()
                .gap(2.0)
                .child(text(nombre).font(sm(400.0)).color(if mirado == actual {
                    c.foreground
                } else {
                    c.muted_foreground
                }))
                .child(
                    text(por(mirado).unwrap_or_else(|| dice.to_owned()))
                        .font(xs(400.0))
                        .color(c.muted_foreground)
                        .wrap()
                        .w_full()
                        .min_h(32.0),
                ),
        )
}

/// Los menús abiertos, para colgar de la raíz.
pub fn menus(s: &App) -> Option<El> {
    let t = s.tema();
    match s.comp.menu? {
        Menu::Modelo => Some(selector::ver(s, t)),
        Menu::Permisos(ancla) => Some(menu_permisos(s, ancla, t)),
        Menu::Aprobacion => pedidos_ver::menu(s, t),
        Menu::Carpeta => nuevo_ver::menu_carpeta(s, t),
        Menu::Tabla => crate::tabla::menu(s, t),
    }
}
