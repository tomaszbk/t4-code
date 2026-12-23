//! La página Providers de Settings: la lista de un lado y el elegido del otro. Medidas y textos de
//! `apps/web/src/components/settings/{ProviderSettingsPanel,ProviderInstanceCard,
//! ProviderModelsSection}.tsx` de T3 Code (MIT).

use std::sync::Arc;

use rune::{
    Cursor, El, ScrollSpec, SecretInput, TextEdit, Tx, col, el, icon, row, secret_input, spacer,
    text, text_input,
};
use t3_actions::Config;
use t3_actions::providers::{ACP, Ask, Field, Group, Kind, ModelRow, Row, summary, version_label};

use crate::ajustes::Lista;
use crate::ajustes_ver::{ANCHO_AVISOS, Medidas, Opcion, con_teclado, desplegable, fila, llave};
use crate::app::App;
use crate::barra::boton;
use crate::borrar::confirmacion;
use crate::devices_ver::boton_texto;
use crate::iconos as i;
use crate::proveedores::{Elegido, NOMBRE, Pregunta, Tipo};
use crate::tema::{Tema, letra, sm};
use crate::uso_ver::tapado;

pub const PROPIO: &str = "proveedor-modelo-propio";
pub const NUEVO: &str = "proveedor-nuevo-nombre";
const FILTRO: &str = "proveedor-filtro";

/// La lista, cuando va al lado.
const LISTA: f32 = 272.0;
/// Desde este ancho entran los dos (`@min-[48rem]/providers`).
const LADO_A_LADO: f32 = 768.0;
/// Con más modelos que estos se pueden filtrar.
const PARA_FILTRAR: usize = 8;

fn xs(peso: f32) -> rune::TextStyle {
    letra(12.0, 16.0, peso)
}

fn chico(dice: impl Into<String>, t: &Tema) -> El {
    text(dice.into())
        .font(xs(400.0))
        .color(t.c.muted_foreground)
}

/// La marca de un proveedor.
fn marca(driver: &str, lado: f32, t: &Tema) -> El {
    let color = match driver {
        "claudeAgent" => t.claude,
        _ => t.c.foreground,
    };
    icon(i::proveedor(driver).unwrap_or(&i::AGENTE), lado)
        .color(color)
        .shrink_by(0.0)
}

/// Un cuadrito con un dibujo, para lo que va en un renglón.
fn chiquito(
    clave: String,
    dibujo: El,
    dice: &'static str,
    sirve: bool,
    t: &Tema,
    hace: impl Fn(&mut App, &mut Tx) + 'static,
) -> El {
    let b = el()
        .key(clave)
        .role("button")
        .label(dice)
        .help(dice)
        .size(20.0, 20.0)
        .radius(4.0)
        .center()
        .shrink_by(0.0)
        .child(dibujo);
    match sirve {
        true => con_teclado(b, t)
            .cursor(Cursor::Pointer)
            .hover_fill(t.c.accent)
            .on_press(hace),
        false => b.disabled(true).opacity(0.3),
    }
}

/// Un botón de letras sin caja.
fn suelto(
    clave: &'static str,
    dibujo: Option<&'static rune::Icon>,
    dice: String,
    t: &Tema,
    hace: impl Fn(&mut App, &mut Tx) + 'static,
) -> El {
    let c = &t.c;
    con_teclado(row(), t)
        .key(clave)
        .role("button")
        .label(dice.clone())
        .h(24.0)
        .px(8.0)
        .gap(6.0)
        .radius(6.0)
        .center_y()
        .shrink_by(0.0)
        .cursor(Cursor::Pointer)
        .hover_fill(c.accent)
        .on_press(hace)
        .children(dibujo.map(|d| icon(d, 12.0).color(c.muted_foreground)))
        .child(text(dice).font(xs(500.0)).color(c.muted_foreground))
}

/// La caja de un campo de texto.
fn caja(campo: El, t: &Tema) -> El {
    let c = &t.c;
    row()
        .w_full()
        .h(28.0)
        .px(10.0)
        .center_y()
        .radius(8.0)
        .fill(match t.oscuro {
            true => c.input.alpha(c.input.a * 0.32),
            false => c.background,
        })
        .border(1.0, c.input)
        .child(
            campo
                .color(c.foreground)
                .caret(c.foreground, c.primary.alpha(0.35))
                .no_focus_ring()
                .grow(1.0)
                .shrink()
                .min_w(0.0),
        )
}

fn entrada(texto: &TextEdit, clave: &'static str, dice: &str, vacio: &str, t: &Tema) -> El {
    text_input(texto, sm(400.0))
        .key(clave)
        .label(dice.to_owned())
        .placeholder(vacio.to_owned(), t.c.muted_foreground.alpha(0.72))
        .spellcheck(false)
        .single_line()
}

/// Al lado de su título, o abajo y a lo ancho.
fn al_costado(control: El, m: &Medidas) -> El {
    match m.al_lado() {
        true => control.w(ANCHO_AVISOS),
        false => control.w_full(),
    }
}

/// `SettingsSection variant="plain"`: sin tarjeta, con rayas de lado a lado.
fn grupo(dice: &'static str, filas: Vec<El>, t: &Tema) -> El {
    let raya = t.c.border.alpha(t.c.border.a * 0.5);
    let una = |(n, fila): (usize, El)| match n {
        0 => fila,
        _ => fila.pt(13.0).border_sides([1.0, 0.0, 0.0, 0.0], raya),
    };
    col()
        .key(format!("proveedor-parte-{dice}"))
        .role("group")
        .label(dice)
        .w_full()
        .child(
            row().w_full().h(28.0).px(16.0).center_y().child(
                text(dice)
                    .role("heading")
                    .font(letra(16.0, 24.0, 600.0))
                    .color(t.c.foreground),
            ),
        )
        .children(filas.into_iter().enumerate().map(una))
}

// ---- la lista ----

fn renglon(r: &Row, elegido: bool, t: &Tema) -> El {
    let c = &t.c;
    let id = r.instance.clone();
    let (cual, prende) = (id.clone(), id.clone());
    let version = r.live.as_ref().and_then(|p| p.version.as_deref());
    // Recién tocado, el servidor todavía no lo miró de nuevo.
    let como = match r.enabled {
        true => summary(r.live.as_deref()).0,
        false => "Disabled".into(),
    };
    let nombre = row()
        .w_full()
        .gap(8.0)
        .center_y()
        .child(
            text(r.name().to_owned())
                .font(sm(500.0))
                .color(c.foreground)
                .truncate()
                .shrink()
                .min_w(0.0),
        )
        .children(version.map(|v| {
            text(version_label(v))
                .font(xs(400.0).mono())
                .color(c.muted_foreground)
                .truncate()
                .shrink_by(2.0)
                .min_w(0.0)
        }));
    let si = r.enabled;
    let b = row()
        .key(format!("proveedor-{id}"))
        .role("button")
        .label(format!("Select {}", r.name()))
        .a11y_selected(elegido)
        .w_full()
        .px(16.0)
        .py(12.0)
        .gap(12.0)
        .cursor(Cursor::Pointer)
        .on_press(move |s: &mut App, _: &mut Tx| s.elegir_proveedor(&cual))
        .child(marca(&r.driver, 16.0, t).mt(2.0))
        .child(
            col()
                .grow(1.0)
                .shrink()
                .flex_basis(0.0)
                .min_w(0.0)
                .gap(2.0)
                .child(nombre)
                .child(chico(como, t).wrap().w_full()),
        )
        .child(row().shrink_by(0.0).center_y().child(llave(
            format!("proveedor-prende-{id}"),
            format!("Enable {}", r.name()),
            si,
            false,
            move |s, _| s.prender_proveedor(&prende, !si),
            t,
        )));
    match elegido {
        true => b.fill(c.accent),
        false => b.hover_fill(c.accent.alpha(c.accent.a * 0.4)),
    }
}

fn lista(s: &App, config: &Config, elegido: &str, t: &Tema) -> El {
    let c = &t.c;
    let raya = c.border.alpha(c.border.a * 0.5);
    let agrega = s.ajustes.prov.agregar.is_some();
    let todos = config.provider_rows();
    let filas = todos
        .iter()
        .map(|r| renglon(r, !agrega && r.instance == elegido, t));
    let mas = con_teclado(row(), t)
        .key("proveedor-agregar")
        .role("button")
        .label("Add provider")
        .w_full()
        .px(16.0)
        .py(12.0)
        .gap(12.0)
        .center_y()
        .cursor(Cursor::Pointer)
        .on_press(|s: &mut App, tx: &mut Tx| s.abrir_agregar(true, tx))
        .child(icon(&i::MAS, 16.0).color(c.muted_foreground))
        .child(
            text("Add provider")
                .font(sm(400.0))
                .color(c.muted_foreground),
        );
    let mas = match agrega {
        true => mas.fill(c.accent),
        false => mas.hover_fill(c.accent.alpha(c.accent.a * 0.4)),
    };
    let todas = filas.chain([mas]).enumerate();
    col().w_full().children(todas.map(|(n, f)| match n {
        0 => f,
        _ => f.pt(13.0).border_sides([1.0, 0.0, 0.0, 0.0], raya),
    }))
}

// ---- el elegido ----

fn titulo(e: &Elegido, t: &Tema) -> El {
    let c = &t.c;
    let r = &e.row;
    let version = r.live.as_ref().and_then(|p| p.version.as_deref());
    let preguntar = |clave: &'static str, dibujo, dice, que: Pregunta| {
        con_teclado(boton(clave, dibujo, dice, t), t)
            .shrink_by(0.0)
            .on_press(move |s: &mut App, _: &mut Tx| s.ajustes.prov.pregunta = Some(que))
    };
    let volver = r.is_changed.then(|| {
        preguntar(
            "proveedor-volver",
            &i::DESHACER,
            "Reset to default",
            Pregunta::Volver,
        )
    });
    let borrar = (!r.is_default).then(|| {
        preguntar(
            "proveedor-borrar",
            &i::BORRAR,
            "Delete provider",
            Pregunta::Borrar,
        )
    });
    row()
        .w_full()
        .min_h(32.0)
        .px(16.0)
        .gap(10.0)
        .center_y()
        .child(marca(&r.driver, 18.0, t))
        .child(
            text(r.name().to_owned())
                .role("heading")
                .font(letra(16.0, 24.0, 600.0))
                .color(c.foreground)
                .truncate()
                .shrink()
                .min_w(0.0),
        )
        .child(spacer())
        .children(version.map(|v| {
            text(version_label(v))
                .font(xs(400.0).mono())
                .color(c.muted_foreground)
        }))
        .children(volver)
        .children(borrar)
}

fn estado(s: &App, e: &Elegido, m: &Medidas, t: &Tema) -> Vec<El> {
    let vivo = e.row.live.as_deref();
    let (como, mas) = match e.row.enabled {
        true => summary(vivo),
        false => (
            "Disabled".into(),
            Some("It is not offered for new threads.".into()),
        ),
    };
    let dice = match mas {
        Some(mas) => format!("{como}. {mas}"),
        None => como,
    };
    let mut filas = vec![fila("Status", &dice, None, m, t).key("proveedor-fila-estado")];
    if let Some(u) = vivo.and_then(|p| p.update.as_ref()) {
        let anda = u.running || s.se_actualiza(&e.row.instance);
        let nueva = u.latest.as_deref().map(version_label);
        let detalle = match (&u.problem, &nueva) {
            (Some(por), _) => por.clone(),
            (None, Some(v)) => format!("Install {v}."),
            (None, None) => "Install the latest version.".into(),
        };
        let dice = if anda { "Updating" } else { "Update now" };
        let b = boton_texto("proveedor-actualizar", dice, false, t, |s, _| {
            s.actualizar_proveedor()
        });
        let b = if anda {
            b.disabled(true).opacity(0.6)
        } else {
            b
        };
        filas.push(
            fila("Update available", &detalle, Some(b), m, t).key("proveedor-fila-actualizar"),
        );
    }
    filas
}

/// El campo de texto `clave` del elegido.
fn escrito(s: &App, clave: &'static str, dice: &str, vacio: &str, m: &Medidas, t: &Tema) -> El {
    let todos = &s.ajustes.prov.campos.todos;
    let nada = TextEdit::default();
    let texto = todos.iter().find(|c| c.clave == clave);
    let campo = entrada(texto.map_or(&nada, |c| &c.texto), clave, dice, vacio, t)
        .on_edit_opt(move |s: &mut App| -> Option<&mut TextEdit> {
            let mut todos = s.ajustes.prov.campos.todos.iter_mut();
            Some(&mut todos.find(|c| c.clave == clave)?.texto)
        })
        .on_submit(move |s: &mut App, _: &mut Tx| s.guardar_campo(clave))
        .on_focus_change(move |s: &mut App, tiene, _: &mut Tx| {
            if !tiene {
                s.guardar_campo(clave);
            }
        });
    al_costado(caja(campo, t), m)
}

fn campo(s: &App, e: &Elegido, f: &'static Field, m: &Medidas, t: &Tema) -> El {
    let control = match f.kind {
        Kind::Text | Kind::Args => escrito(s, f.key, f.title, f.empty, m, t),
        Kind::Secret => {
            let hay = !matches!(e.row.config(f.key), serde_json::Value::Null)
                && e.row.config(f.key) != "";
            let vacio = if hay { "Saved" } else { f.empty };
            let campo = secret_input(&s.ajustes.prov.campos.secreto, sm(400.0))
                .key(f.key)
                .label(f.title)
                .placeholder(vacio, t.c.muted_foreground.alpha(0.72))
                .on_secret_edit_opt(|s: &mut App| -> Option<&mut SecretInput> {
                    Some(&mut s.ajustes.prov.campos.secreto)
                })
                .on_submit(|s: &mut App, _: &mut Tx| s.guardar_secreto());
            al_costado(caja(campo, t), m)
        }
        Kind::Choice(todas) => {
            let actual = f.shown(e.row.config(f.key));
            let dice = todas.iter().find(|o| o.0 == actual).map_or("", |o| o.1);
            desplegable(
                f.key,
                f.title,
                dice,
                Lista::Campo(f.key),
                ANCHO_AVISOS,
                s,
                t,
            )
        }
    };
    fila(f.title, f.detail, Some(control), m, t).key(format!("proveedor-fila-{}", f.key))
}

/// Las opciones de un campo con lista.
pub fn opciones(s: &App, clave: &'static str) -> Option<(&'static str, &'static str, Vec<Opcion>)> {
    let e = s.proveedor_elegido()?;
    let f = e.row.fields().find(|f| f.key == clave)?;
    let Kind::Choice(todas) = f.kind else {
        return None;
    };
    let actual = f.shown(e.row.config(clave));
    let una = |(vale, dice): &(&'static str, &'static str)| {
        let vale = *vale;
        Opcion {
            dice: (*dice).into(),
            elegida: vale == actual,
            elegir: Box::new(move |s, _| s.elegir_en_campo(clave, vale.into())),
        }
    };
    Some((f.key, f.title, todas.iter().map(una).collect()))
}

/// `ProviderAuthenticationSection`.
fn cuenta(s: &App, e: &Elegido, m: &Medidas, t: &Tema) -> Option<El> {
    let c = &t.c;
    let vivo = e.row.live.as_deref()?;
    if !vivo.can_sign_in && !(vivo.driver == ACP && vivo.installed) {
        return None;
    }
    let entra = s.entrada_del_elegido().unwrap_or_default();
    let p = &s.ajustes.prov;
    let adentro =
        vivo.auth == "authenticated" || (vivo.auth == "unknown" && entra.phase == "succeeded");
    let activa = entra.is_active();
    let detalle = match (activa, adentro) {
        (true, _) => match (&entra.ask, entra.phase.as_str()) {
            (Ask::Elsewhere, _) => "Finish signing in from T3 Code: this agent asks for more than \
                 a web page."
                .into(),
            (Ask::Code(codigo), _) => format!("Enter code {codigo} in your browser."),
            (Ask::Browser { .. }, _) => "Finish signing in in your browser.".into(),
            (Ask::Nothing, "verifying") => "Checking your account\u{2026}".into(),
            (Ask::Nothing, _) => entra
                .message
                .clone()
                .unwrap_or("Starting sign-in\u{2026}".into()),
        },
        (false, true) => match vivo.email.as_deref() {
            Some(correo) if p.correo => format!("Signed in as {correo}"),
            Some(correo) => format!("Signed in as {}", tapado(correo)),
            None => "Signed in.".into(),
        },
        (false, false) => match (entra.phase.as_str(), &entra.message) {
            ("failed", Some(por)) => por.clone(),
            _ => "Not signed in on this environment.".into(),
        },
    };
    let ocupado = |b: El| match p.entrando {
        true => b.disabled(true).opacity(0.6),
        false => b,
    };
    let mut botones = Vec::new();
    if activa {
        if entra.url.is_some() {
            botones.push(ocupado(boton_texto(
                "proveedor-abrir",
                "Open browser",
                true,
                t,
                |s, tx| s.abrir_la_entrada(tx),
            )));
        }
        botones.push(ocupado(boton_texto(
            "proveedor-dejar",
            "Cancel",
            false,
            t,
            |s, _| s.dejar_la_entrada(),
        )));
    } else {
        if adentro && vivo.email.is_some() {
            let (dibujo, dice) = match p.correo {
                true => (&i::OJO_TACHADO, "Hide email"),
                false => (&i::OJO, "Show email"),
            };
            botones.push(boton("proveedor-correo", dibujo, dice, t).on_press(
                |s: &mut App, _: &mut Tx| {
                    s.ajustes.prov.correo = !s.ajustes.prov.correo;
                },
            ));
        }
        if vivo.can_sign_in || (vivo.driver == ACP && !adentro) {
            let dice = match (adentro, entra.phase.as_str()) {
                (true, _) => "Change account",
                (_, "failed" | "cancelled") => "Retry sign-in",
                _ => "Sign in",
            };
            let b = boton_texto("proveedor-entrar", dice, false, t, |s, _| {
                s.entrar_a_la_cuenta()
            });
            botones.push(match vivo.enabled && vivo.installed {
                true => ocupado(b),
                false => b.disabled(true).opacity(0.6),
            });
        }
        if adentro && vivo.can_sign_out {
            botones.push(ocupado(boton_texto(
                "proveedor-salir",
                "Sign out",
                false,
                t,
                |s, _| s.ajustes.prov.pregunta = Some(Pregunta::Salir),
            )));
        }
    }
    let control = row().gap(6.0).center_y().flex_wrap().children(botones);
    let mut todo = col()
        .w_full()
        .key("proveedor-fila-cuenta")
        .child(fila("Account", &detalle, Some(control), m, t).pt(0.0));
    if activa && let Ask::Browser { back: true, .. } = entra.ask {
        let dice = match vivo.driver.as_str() {
            "claudeAgent" => "Paste the code",
            _ => "If the final localhost page does not load, paste its full URL here.",
        };
        let campo = secret_input(&p.vuelta, sm(400.0))
            .key("proveedor-vuelta")
            .label(dice)
            .on_secret_edit_opt(|s: &mut App| -> Option<&mut SecretInput> {
                Some(&mut s.ajustes.prov.vuelta)
            })
            .on_submit(|s: &mut App, _: &mut Tx| s.terminar_la_entrada());
        let sigue = boton_texto("proveedor-seguir", "Continue", false, t, |s, _| {
            s.terminar_la_entrada()
        });
        todo = todo.child(
            col()
                .w_full()
                .px(16.0)
                .pb(12.0)
                .gap(6.0)
                .child(text(dice).font(xs(400.0)).color(c.foreground).wrap())
                .child(
                    row()
                        .w_full()
                        .gap(8.0)
                        .child(caja(campo, t).grow(1.0).shrink().min_w(0.0))
                        .child(ocupado(sigue)),
                ),
        );
    }
    Some(todo)
}

// ---- los modelos ----

fn modelo(r: &ModelRow, sube: bool, baja: bool, ancho: bool, t: &Tema) -> El {
    let c = &t.c;
    let slug = r.model.slug.clone();
    let con = |que: &str| format!("proveedor-modelo-{que}-{slug}");
    let de = || slug.clone();
    let (cual, favorito) = (de(), r.favorite);
    let (estrella, color, dice) = match favorito {
        true => (&i::ESTRELLA_LLENA, c.warning, "Remove from favorites"),
        false => (&i::ESTRELLA, c.muted_foreground, "Add to favorites"),
    };
    let estrella = chiquito(
        con("estrella"),
        icon(estrella, 12.0).color(color),
        dice,
        true,
        t,
        move |s, _| s.preferir_modelo(&cual, !favorito),
    );
    let mueve = |que, dibujo, dice, sirve, abajo: bool| {
        let cual = de();
        let dibujo = icon(dibujo, 12.0).color(c.muted_foreground);
        chiquito(con(que), dibujo, dice, sirve, t, move |s, _| {
            s.mover_modelo(&cual, abajo)
        })
    };
    let flechas = (ancho && !r.hidden).then(|| {
        row()
            .gap(2.0)
            .shrink_by(0.0)
            .child(mueve("sube", &i::ARRIBA, "Move up", sube, false))
            .child(mueve("baja", &i::ABAJO, "Move down", baja, true))
    });
    let saca = r.model.is_custom.then(|| {
        let cual = de();
        let dibujo = icon(&i::CERRAR, 12.0).color(c.muted_foreground);
        chiquito(
            con("saca"),
            dibujo,
            "Remove custom model",
            true,
            t,
            move |s, _| s.sacar_modelo(&cual),
        )
    });
    let aparte = match r.model.is_custom {
        true => Some("custom".to_owned()),
        false => (r.model.name != r.model.slug && ancho).then(|| r.model.slug.clone()),
    };
    let tinta = if r.hidden {
        c.muted_foreground
    } else {
        c.foreground
    };
    let nombre = row()
        .grow(1.0)
        .shrink()
        .flex_basis(0.0)
        .min_w(0.0)
        .gap(8.0)
        .center_y()
        .child(
            text(r.model.name.clone())
                .font(xs(400.0))
                .color(tinta)
                .truncate()
                .shrink()
                .min_w(0.0),
        )
        .children(aparte.map(|dice| {
            text(dice)
                .font(letra(11.0, 16.0, 400.0).mono())
                .color(c.muted_foreground.alpha(0.7))
                .truncate()
                .shrink_by(4.0)
                .min_w(0.0)
        }));
    let (cual, si) = (de(), !r.hidden);
    row()
        .key(con("fila"))
        .w_full()
        .h(28.0)
        .px(8.0)
        .gap(8.0)
        .radius(6.0)
        .center_y()
        .shrink_by(0.0)
        .hover_fill(c.muted.alpha(c.muted.a * 0.3))
        .child(estrella)
        .child(nombre)
        .children(flechas)
        .children(saca)
        .child(
            llave(
                con("ofrece"),
                format!("Show {} in the model picker", r.model.name),
                si,
                r.model.is_custom,
                move |s, _| s.ofrecer_modelo(&cual, !si),
                t,
            )
            .shrink_by(0.0),
        )
}

fn cuantos(n: usize, uno: &str, varios: &str) -> String {
    format!("{n} {}", if n == 1 { uno } else { varios })
}

fn modelos(s: &App, e: &Elegido, m: &Medidas, t: &Tema) -> El {
    let c = &t.c;
    let p = &s.ajustes.prov;
    let todos = s.modelos_del_elegido(e);
    let son = |f: fn(&ModelRow) -> bool| todos.iter().filter(|r| f(r)).count();
    let favoritos = son(|r| r.favorite);
    let escondidos = son(|r| r.hidden);
    let propios = son(|r| !r.model.is_custom);
    let mut cuenta = cuantos(todos.len(), "model", "models");
    if favoritos > 0 {
        cuenta += &format!(" \u{b7} {}", cuantos(favoritos, "favorite", "favorites"));
    }
    if escondidos > 0 {
        cuenta += &format!(" \u{b7} {escondidos} hidden");
    }
    let filtra = todos.len() > PARA_FILTRAR;
    let filtro = filtra.then(|| {
        let campo = entrada(&p.filtro, FILTRO, "Filter models", "Filter models", t)
            .on_edit(|s: &mut App| &mut s.ajustes.prov.filtro);
        caja(campo, t)
            .w(if m.al_lado() { 180.0 } else { 140.0 })
            .shrink()
    });
    let ninguno = propios > 0 && escondidos >= propios;
    let dice = if ninguno { "Enable all" } else { "Disable all" };
    let todo_o_nada = (propios > 0).then(|| {
        suelto("proveedor-todos", None, dice.into(), t, move |s, _| {
            s.ofrecer_todos(ninguno)
        })
    });
    let agrega = (e.row.takes_models() && p.propio.is_none()).then(|| {
        suelto(
            "proveedor-modelo-nuevo",
            Some(&i::MAS),
            "Add custom model".into(),
            t,
            |s, tx| s.escribir_modelo(true, tx),
        )
    });
    let arriba = row()
        .key("proveedor-modelos-arriba")
        .w_full()
        .px(16.0)
        .gap(8.0)
        .center_y()
        .children(filtro)
        .children(todo_o_nada)
        .child(
            chico(cuenta, t)
                .key("proveedor-cuenta-modelos")
                .truncate()
                .shrink()
                .min_w(0.0),
        );
    let propio = p.propio.as_ref().map(|texto| {
        let campo = entrada(texto, PROPIO, "Model ID", "model-id", t)
            .on_edit_opt(|s: &mut App| s.ajustes.prov.propio.as_mut())
            .on_submit(|s: &mut App, _: &mut Tx| s.agregar_modelo());
        row()
            .key("proveedor-propio")
            .w_full()
            .px(16.0)
            .gap(8.0)
            .center_y()
            .child(caja(campo, t).grow(1.0).shrink().min_w(0.0))
            .child(boton_texto(
                "proveedor-modelo-si",
                "Add",
                true,
                t,
                |s, _| s.agregar_modelo(),
            ))
            .child(boton_texto(
                "proveedor-modelo-no",
                "Cancel",
                false,
                t,
                |s, tx| s.escribir_modelo(false, tx),
            ))
    });
    let busca = p.filtro.text.trim().to_lowercase();
    let filtrando = filtra && !busca.is_empty();
    let coincide = |r: &&ModelRow| {
        !filtrando
            || r.model.name.to_lowercase().contains(&busca)
            || r.model.slug.to_lowercase().contains(&busca)
    };
    let vistos: Vec<&ModelRow> = todos.iter().filter(coincide).collect();
    let mut filas = Vec::new();
    for (n, r) in vistos.iter().enumerate() {
        let al_lado = |o: Option<&&ModelRow>| !filtrando && o.is_some_and(|o| o.group == r.group);
        let antes = n.checked_sub(1).and_then(|n| vistos.get(n));
        let rotulo = match r.group {
            Group::Favorites => Some("Favorites"),
            Group::All => (favoritos > 0).then_some("All"),
            Group::Hidden => Some("Hidden from picker"),
        };
        if antes.is_none_or(|a| a.group != r.group)
            && let Some(rotulo) = rotulo
        {
            let aire = if n == 0 { 4.0 } else { 16.0 };
            filas.push(
                row()
                    .key(format!("proveedor-grupo-{rotulo}"))
                    .px(8.0)
                    .pt(aire)
                    .pb(6.0)
                    .child(
                        text(rotulo)
                            .font(letra(11.0, 16.0, 400.0))
                            .color(c.muted_foreground),
                    ),
            );
        }
        filas.push(modelo(
            r,
            al_lado(antes),
            al_lado(vistos.get(n + 1)),
            m.al_lado(),
            t,
        ));
    }
    if vistos.is_empty() {
        let dice = match filtrando {
            true => "No models match.",
            false => "No models reported for this provider yet.",
        };
        filas.push(row().px(8.0).py(8.0).child(chico(dice, t)));
    }
    col()
        .key("proveedor-parte-Models")
        .role("group")
        .label("Models")
        .w_full()
        .gap(8.0)
        .child(
            row()
                .w_full()
                .h(28.0)
                .pl(16.0)
                .pr(8.0)
                .center_y()
                .child(
                    text("Models")
                        .role("heading")
                        .font(letra(16.0, 24.0, 600.0))
                        .color(c.foreground),
                )
                .child(spacer())
                .children(agrega),
        )
        .children(propio)
        .child(arriba)
        .child(
            col()
                .key("proveedor-modelos")
                .w_full()
                .px(8.0)
                .children(filas),
        )
}

// ---- agregar otro ----

fn agregar(s: &App, m: &Medidas, t: &Tema) -> Option<El> {
    let c = &t.c;
    let a = s.ajustes.prov.agregar.as_ref()?;
    let tipo = |cual: Tipo| {
        let si = a.tipo == cual;
        let b = con_teclado(row(), t)
            .key(format!("proveedor-tipo-{}", cual.driver_y_modo()))
            .role("radio")
            .label(cual.dice())
            .checked(si)
            .h(36.0)
            .px(12.0)
            .gap(8.0)
            .radius(8.0)
            .center_y()
            .cursor(Cursor::Pointer)
            .on_press(move |s: &mut App, _: &mut Tx| s.elegir_tipo(cual))
            .child(match cual {
                Tipo::Comando => icon(&i::TERMINAL, 16.0).color(c.muted_foreground),
                _ => marca(cual.driver(), 16.0, t),
            })
            .child(text(cual.dice()).font(sm(500.0)).color(c.foreground));
        match si {
            true => b.fill(c.accent).border(1.0, c.primary),
            false => b.border(1.0, c.input).hover_fill(c.accent),
        }
    };
    let campo = |cual: fn(&mut crate::proveedores::Agregar) -> &mut TextEdit,
                 texto: &TextEdit,
                 clave: &'static str,
                 dice: &str,
                 vacio: &str| {
        let campo = entrada(texto, clave, dice, vacio, t)
            .on_edit_opt(move |s: &mut App| s.ajustes.prov.agregar.as_mut().map(cual))
            .on_submit(|s: &mut App, _: &mut Tx| s.agregar_proveedor(None));
        al_costado(caja(campo, t), m)
    };
    let mut filas = Vec::new();
    if a.tipo != Tipo::Agente {
        filas.push(fila(
            "Name",
            "How it shows in the model picker.",
            Some(campo(
                |a| &mut a.nombre,
                &a.nombre,
                NUEVO,
                "Name",
                a.tipo.dice(),
            )),
            m,
            t,
        ));
    }
    if let Some(f) = a.tipo.carpeta() {
        filas.push(fila(
            f.title,
            &format!(
                "{} Use another folder to sign in to another account.",
                f.detail
            ),
            Some(campo(
                |a| &mut a.carpeta,
                &a.carpeta,
                "proveedor-nuevo-carpeta",
                f.title,
                f.empty,
            )),
            m,
            t,
        ));
    }
    if a.tipo == Tipo::Comando {
        filas.push(fila(
            "Command",
            "The program on this environment that speaks ACP, with its arguments.",
            Some(campo(
                |a| &mut a.comando,
                &a.comando,
                "proveedor-nuevo-comando",
                "Command",
                "my-agent --acp",
            )),
            m,
            t,
        ));
    }
    let agentes = (a.tipo == Tipo::Agente).then(|| registro(s, t));
    let dice = if a.mandando { "Adding" } else { "Add provider" };
    let ocupado = |b: El| match a.mandando {
        true => b.disabled(true).opacity(0.6),
        false => b,
    };
    let si = (a.tipo != Tipo::Agente).then(|| {
        ocupado(boton_texto("proveedor-nuevo-si", dice, true, t, |s, _| {
            s.agregar_proveedor(None)
        }))
    });
    let raya = c.border.alpha(c.border.a * 0.5);
    Some(
        col()
            .key("proveedor-nuevo")
            .w_full()
            .py(16.0)
            .gap(12.0)
            .child(
                row()
                    .w_full()
                    .px(16.0)
                    .center_y()
                    .child(
                        text("Add provider")
                            .role("heading")
                            .font(letra(16.0, 24.0, 600.0))
                            .color(c.foreground),
                    )
                    .child(spacer())
                    .child(
                        con_teclado(boton("proveedor-nuevo-no", &i::CERRAR, "Cancel", t), t)
                            .on_press(|s: &mut App, tx: &mut Tx| s.abrir_agregar(false, tx)),
                    ),
            )
            .child(
                row()
                    .role("radiogroup")
                    .label("Provider")
                    .w_full()
                    .px(16.0)
                    .gap(8.0)
                    .flex_wrap()
                    .children(Tipo::TODOS.map(tipo)),
            )
            .children((!filas.is_empty()).then(|| {
                let una = |(n, f): (usize, El)| match n {
                    0 => f,
                    _ => f.pt(13.0).border_sides([1.0, 0.0, 0.0, 0.0], raya),
                };
                col()
                    .key(format!("proveedor-nuevo-{}", a.tipo.driver_y_modo()))
                    .w_full()
                    .children(filas.into_iter().enumerate().map(una))
            }))
            .children(agentes)
            .children(a.falla.as_ref().map(|por| {
                text(por.clone())
                    .key("proveedor-nuevo-falla")
                    .role("alert")
                    .font(sm(400.0))
                    .color(c.error_foreground)
                    .wrap()
                    .w_full()
                    .px(16.0)
            }))
            .children(si.map(|b| {
                row()
                    .key("proveedor-nuevo-pie")
                    .w_full()
                    .px(16.0)
                    .child(spacer())
                    .child(b)
            })),
    )
}

/// `AcpRegistrySearchStep`.
fn registro(s: &App, t: &Tema) -> El {
    let c = &t.c;
    let Some(a) = &s.ajustes.prov.agregar else {
        return col();
    };
    let campo = entrada(
        &a.busca,
        "proveedor-registro",
        "Search ACP Registry",
        "Search agents\u{2026}",
        t,
    )
    .on_edit_opt(|s: &mut App| s.ajustes.prov.agregar.as_mut().map(|a| &mut a.busca))
    .on_input_change(|s: &mut App, _: &mut Tx| s.buscar_agentes());
    let filas: Vec<El> = match &a.agentes {
        None => vec![chico("Searching the registry\u{2026}", t)],
        Some(Err(por)) => vec![
            text(por.clone())
                .role("alert")
                .font(sm(400.0))
                .color(c.error_foreground)
                .wrap()
                .w_full(),
        ],
        Some(Ok(todos)) if todos.is_empty() => vec![chico("No compatible agents found.", t)],
        Some(Ok(todos)) => todos
            .iter()
            .map(|uno| {
                let cual = uno.clone();
                let b = boton_texto(
                    format!("proveedor-agente-{}", uno.id),
                    "Add",
                    false,
                    t,
                    move |s, _| s.agregar_proveedor(Some(cual.clone())),
                );
                let b = match a.mandando {
                    true => b.disabled(true).opacity(0.6),
                    false => b,
                };
                row()
                    .w_full()
                    .py(8.0)
                    .gap(12.0)
                    .center_y()
                    .child(
                        col()
                            .grow(1.0)
                            .shrink()
                            .flex_basis(0.0)
                            .min_w(0.0)
                            .gap(2.0)
                            .child(
                                row()
                                    .gap(8.0)
                                    .center_y()
                                    .child(
                                        text(uno.name.clone()).font(sm(500.0)).color(c.foreground),
                                    )
                                    .child(chico(version_label(&uno.version), t)),
                            )
                            .child(chico(uno.description.clone(), t).wrap().w_full()),
                    )
                    .child(b.shrink_by(0.0))
            })
            .collect(),
    };
    col()
        .key("proveedor-nuevo-registro")
        .w_full()
        .px(16.0)
        .gap(8.0)
        .child(caja(campo, t))
        .child(col().w_full().children(filas))
}

// ---- todo junto ----

fn detalle(s: &App, e: &Elegido, m: &Medidas, t: &Tema) -> El {
    let r = &e.row;
    let raya = t.c.border.alpha(t.c.border.a * 0.5);
    let mut arriba = estado(s, e, m, t);
    let de_fabrica = t3_actions::providers::driver_name(&r.driver);
    arriba.push(
        fila(
            "Display name",
            "",
            Some(escrito(s, NOMBRE, "Display name", de_fabrica, m, t)),
            m,
            t,
        )
        .key("proveedor-fila-nombre"),
    );
    if let Some(lee) = r.usage_reads() {
        let si = r.saved["usageAccess"] == "allowed";
        let control = llave(
            "proveedor-consumo",
            "Usage access",
            si,
            false,
            move |s, _| s.leer_consumo(!si),
            t,
        );
        arriba.push(fila("Usage access", lee, Some(control), m, t).key("proveedor-fila-consumo"));
    }
    arriba.extend(cuenta(s, e, m, t));
    let una = |(n, f): (usize, El)| match n {
        0 => f,
        _ => f.pt(13.0).border_sides([1.0, 0.0, 0.0, 0.0], raya),
    };
    let falla = s.ajustes.prov.falla.as_ref().map(|por| {
        text(por.clone())
            .key("proveedor-falla")
            .role("alert")
            .font(sm(400.0))
            .color(t.c.error_foreground)
            .wrap()
            .w_full()
            .px(16.0)
    });
    let de_programa: Vec<El> = r.fields().map(|f| campo(s, e, f, m, t)).collect();
    col()
        // Otro proveedor arranca arriba y con sus campos.
        .key(format!("proveedor-detalle-{}", r.instance))
        .w_full()
        .py(16.0)
        .gap(24.0)
        .child(
            col()
                .w_full()
                .gap(4.0)
                .child(titulo(e, t))
                .children(falla)
                .child(
                    col()
                        .w_full()
                        .children(arriba.into_iter().enumerate().map(una)),
                ),
        )
        .children((!de_programa.is_empty()).then(|| grupo("Runtime", de_programa, t)))
        .child(modelos(s, e, m, t))
}

fn encabezado(s: &App, config: &Config, t: &Tema) -> El {
    let c = &t.c;
    let miradas = config.providers.iter().map(|p| p.checked_at);
    let ultima = miradas.max().filter(|n| *n > 0);
    let dice = match (s.ajustes.prov.mirando, ultima) {
        (true, _) => "Refreshing providers".into(),
        (_, Some(n)) => format!("Checked {}", crate::formato::hace_tanto(s.ahora_ms(), n)),
        _ => "Refresh".into(),
    };
    row()
        .w_full()
        .h(28.0)
        .pl(16.0)
        .pr(8.0)
        .gap(6.0)
        .center_y()
        .child(
            text("Providers")
                .role("heading")
                .font(letra(16.0, 24.0, 600.0))
                .color(c.foreground),
        )
        .child(spacer())
        .child(
            suelto(
                "proveedores-mirar",
                Some(&i::RECARGAR_TODO),
                dice,
                t,
                |s, _| s.mirar_proveedores(),
            )
            .help("Refresh provider status"),
        )
}

/// La tarjeta con la lista y el elegido, y su encabezado.
pub fn seccion(s: &App, config: &Arc<Config>, m: &Medidas, t: &Tema) -> Vec<El> {
    let c = &t.c;
    let Some(e) = s.proveedor_elegido() else {
        return Vec::new();
    };
    let ancho = m.columna();
    let raya = c.border.alpha(c.border.a * 0.6);
    let doble = ancho >= LADO_A_LADO;
    let dentro = m.adentro(if doble { ancho - 2.0 - LISTA } else { ancho });
    let izquierda = lista(s, &e.config, &e.row.instance, t);
    let derecha = agregar(s, &dentro, t).unwrap_or_else(|| detalle(s, &e, &dentro, t));
    let tarjeta = match doble {
        true => row()
            .h((s.alto.get() - 236.0).clamp(420.0, 704.0))
            .child(
                col()
                    .key("proveedores-lista")
                    .w(LISTA)
                    .h_full()
                    .shrink_by(0.0)
                    .border_sides([0.0, 1.0, 0.0, 0.0], raya)
                    .scroll(ScrollSpec::default())
                    .child(izquierda),
            )
            .child(
                col()
                    // Otro arranca arriba.
                    .key(match s.ajustes.prov.agregar {
                        Some(_) => "proveedores-rollo".to_owned(),
                        None => format!("proveedores-rollo-{}", e.row.instance),
                    })
                    .grow(1.0)
                    .shrink()
                    .min_w(0.0)
                    .h_full()
                    .scroll(ScrollSpec::default())
                    .child(derecha),
            ),
        false => col()
            .child(izquierda.border_sides([0.0, 0.0, 1.0, 0.0], raya))
            .child(derecha),
    };
    vec![
        col()
            .w_full()
            .gap(10.0)
            .child(encabezado(s, config, t))
            .child(
                tarjeta
                    .key("proveedores")
                    .w_full()
                    .padding(1.0)
                    .radius(12.0)
                    .clip_rounded(12.0)
                    .fill(c.card.alpha(0.4))
                    .border(1.0, raya),
            ),
    ]
}

/// Las preguntas antes de lo que no se deshace solo.
pub fn pregunta(s: &App, t: &Tema) -> Option<El> {
    let que = s.ajustes.prov.pregunta?;
    let e = s.proveedor_elegido()?;
    let nombre = e.row.name();
    let (titulo, detalle) = match que {
        Pregunta::Borrar => (
            format!("Remove {nombre}?"),
            "Its settings are removed from this environment. Threads that used it stay.",
        ),
        Pregunta::Volver => (
            format!("Reset {nombre} to its defaults?"),
            "Its name, paths and custom models go back to how they came.",
        ),
        Pregunta::Salir => (
            format!("Sign out of {nombre}?"),
            "This stops running threads that share this sign-in. Thread history is kept.",
        ),
    };
    Some(confirmacion(
        [
            "proveedor-pregunta-velo",
            "proveedor-pregunta",
            "proveedor-pregunta-no",
            "proveedor-pregunta-si",
        ],
        titulo,
        detalle.into(),
        App::responder_proveedor,
        t,
    ))
}
