//! El dibujo de los menús de `/`, `@` y `$`, de las fichas del campo y de la ventana de `/secret`.
//! Medidas y textos de `apps/web/src/components/chat/{ComposerCommandMenu,ComposerBanner,
//! AddSecretDialog}.tsx` de T3 Code (MIT).

use rune::{
    Color, Cursor, El, Icon, PillStyle, ScrollSpec, SecretInput, TextEdit, Tx, col, el, icon, row,
    secret_input, spacer, text, text_input,
};
use t3_actions::config::Skill;
use t3_actions::mentions::{Kind, Named};

use crate::app::App;
use crate::compositor_ver::{capa, marca};
use crate::devices_ver::{boton_texto, caja_de_campo};
use crate::fichas;
use crate::iconos as i;
use crate::nombrar::{NOMBRE, Opcion, VALOR};
use crate::tema::{Tema, chico, letra, sm};

/// Lo que el cajón se mete debajo de la caja (`--chat-composer-attachment-overlap`).
const SOLAPE: f32 = 17.0;

/// Cómo se ve cada ficha: el dibujo y el nombre de color, sin fondo. Los colores son los que da
/// `--context-chip-*` en T3.
pub fn ficha(t: &Tema) -> impl Fn(&str) -> PillStyle + 'static {
    let color = |oscuro: u32, claro: u32| {
        let [_, r, g, b] = if t.oscuro { oscuro } else { claro }.to_be_bytes();
        Color::srgba_u8(r, g, b, 255)
    };
    let archivo = color(0x0d9ab4, 0x006d80);
    let hilo = color(0x009e97, 0x006f6b);
    let skill = color(0xbf6ecc, 0x92439f);
    let liso = t.c.foreground;
    move |id| {
        let (dibujo, tinta) = match fichas::que_es(id) {
            Some(Named::File(ruta)) if ruta.ends_with('/') => (&i::CARPETA, archivo),
            Some(Named::File(_)) => (&i::ARCHIVO, archivo),
            Some(Named::Thread { .. }) => (&i::HILOS, hilo),
            Some(Named::Response { .. }) => (&i::RESPONDER, liso),
            Some(Named::Quote { .. }) => (&i::CITA, liso),
            Some(Named::Model { .. }) => (&i::AGENTE, liso),
            Some(Named::Secret { .. }) => (&i::LLAVE, liso),
            None => (&i::PAQUETE, skill),
        };
        let look = PillStyle::new().fg(tinta).icon(dibujo).margin_x(0.0);
        match dibujo {
            // Dice una frase: sin fondo se confunde con lo escrito.
            d if std::ptr::eq(d, &i::CITA) => look.bg(tinta.alpha(0.1)).pad_x(5.0),
            _ => look.bg(Color::TRANSPARENT).pad_x(0.0),
        }
    }
}

/// De dónde sale una skill (`resolveProviderSkillSourceKind`).
fn origen(s: &Skill) -> (&'static Icon, &'static str) {
    let ruta = s.path.replace('\\', "/");
    if ruta.contains("/.codex/plugins/") || ruta.contains("/.agents/plugins/") {
        return (&i::BLOQUES, "App");
    }
    match s.scope.as_str() {
        "repo" | "repository" => (&i::CARPETA, "Repo"),
        "project" | "workspace" | "local" => (&i::CARPETA, "Project"),
        "user" | "personal" => (&i::PERSONA, "Personal"),
        "system" => (&i::AJUSTES, "System"),
        _ => (&i::PAQUETE, "Provider"),
    }
}

/// El dibujo, el nombre y lo que se explica al lado.
fn partes(o: &Opcion, tipo: Kind, t: &Tema) -> (Option<El>, String, String) {
    let gris = t.c.muted_foreground;
    let con = |d: &'static Icon| Some(icon(d, 16.0).color(gris));
    match o {
        Opcion::Modelo => (
            None,
            "/model".into(),
            "Switch response model for this thread".into(),
        ),
        Opcion::Clave => (
            None,
            "/secret".into(),
            "Add a key or password, kept out of chat".into(),
        ),
        Opcion::Bifurcar => (None, "/fork".into(), "Fork from the last response".into()),
        Opcion::DeCero => (
            None,
            "/clear".into(),
            "Start a fresh session; earlier messages stay visible".into(),
        ),
        Opcion::Comando(c) => {
            let dice = match (c.description.is_empty(), &c.hint) {
                (false, _) => c.description.clone(),
                (true, Some(h)) => h.clone(),
                _ => "Run provider command".into(),
            };
            (None, format!("/{}", c.name), dice)
        }
        Opcion::Skill(s) => {
            let dice = match (s.description.is_empty(), s.scope.is_empty()) {
                (false, _) => s.description.clone(),
                (true, false) if tipo == Kind::Slash => format!("{} skill", s.scope),
                _ => "Run provider skill".into(),
            };
            (None, s.title.clone(), dice)
        }
        Opcion::Hilo(h) => (con(&i::HILOS), h.title.clone(), "Thread".into()),
        Opcion::UnModelo {
            driver, nombre, de, ..
        } => {
            let d = i::proveedor(driver).unwrap_or(&i::AGENTE);
            let d = icon(d, 16.0).color(marca(driver, t));
            (Some(d), nombre.clone(), de.clone())
        }
        Opcion::Proyecto { titulo, ruta } => (con(&i::CARPETA), titulo.clone(), ruta.clone()),
        Opcion::Archivo(e) => {
            let ruta = e.path.trim_end_matches('/');
            let (padre, nombre) = ruta.rsplit_once('/').unwrap_or(("", ruta));
            let d = if e.is_folder {
                &i::CARPETA
            } else {
                &i::ARCHIVO
            };
            (con(d), nombre.to_owned(), padre.to_owned())
        }
    }
}

fn renglon(n: usize, o: &Opcion, tipo: Kind, elegida: bool, t: &Tema) -> El {
    let c = &t.c;
    let (dibujo, nombre, dice) = partes(o, tipo, t);
    let de_barra = tipo == Kind::Slash && matches!(o, Opcion::Skill(_));
    let sello = match o {
        Opcion::Skill(s) => {
            let (d, de) = origen(s);
            let de = match tipo {
                Kind::Skill => format!("{de} Skill"),
                _ => de.to_owned(),
            };
            Some(
                row()
                    .h(18.0)
                    .px(5.0)
                    .gap(4.0)
                    .radius(4.0)
                    .center_y()
                    .fill(c.foreground.alpha(0.07))
                    .child(icon(d, 12.0).color(c.foreground))
                    .child(chico(de, 500.0).color(c.foreground)),
            )
        }
        _ => None,
    };
    let fila = row()
        .key(format!("mencion-{}", o.id()))
        .role("option")
        .label(nombre.clone())
        .checked(elegida)
        .w_full()
        .h(28.0)
        .px(8.0)
        .gap(8.0)
        .radius(8.0)
        .center_y()
        .cursor(Cursor::Pointer)
        .preserve_focus_on_press(true)
        .on_hover_change(move |s: &mut App, si: bool, _: &mut Tx| {
            if si {
                s.comp.nombra.marcar(n);
            }
        })
        .on_press(move |s: &mut App, tx: &mut Tx| s.elegir_mencion(n, tx))
        .children(dibujo)
        .child(
            row()
                .max_w_frac(0.45)
                .center_y()
                .children(de_barra.then(|| chico("/skill:", 500.0).color(c.muted_foreground)))
                .child(
                    chico(nombre, 500.0)
                        .color(c.foreground)
                        .truncate()
                        .shrink()
                        .min_w(0.0),
                ),
        )
        .child(
            chico(dice, 400.0)
                .color(c.muted_foreground)
                .truncate()
                .grow(1.0)
                .shrink()
                .min_w(0.0),
        )
        .children(sello);
    match (elegida, t.oscuro) {
        (true, true) => fila.fill(c.foreground.alpha(0.08)),
        (true, false) => fila.fill(c.accent),
        _ => fila,
    }
}

/// El cajón con las opciones, que asoma de atrás de la caja. Flota: el hilo no se mueve.
pub fn cajon(s: &App, t: &Tema) -> Option<El> {
    let c = &t.c;
    let n = &s.comp.nombra;
    let tipo = n.que()?;
    let titulo = match tipo {
        Kind::Path => "Files and folders",
        Kind::Slash => "Commands",
        Kind::Skill => "Skills",
    };
    let adentro = if n.opciones.is_empty() {
        chico(n.sin_nada(), 400.0)
            .key("mencion-nada")
            .role("status")
            .color(c.muted_foreground)
            .w_full()
            .px(20.0)
            .pt(14.0)
            .pb(11.0)
    } else {
        let cual = n.cual();
        let filas = n.opciones.iter().enumerate();
        col()
            .key("menciones-lista")
            .role("listbox")
            .label(titulo)
            .w_full()
            .h((n.opciones.len() as f32 * 28.0 + 16.0)
                .min(288.0)
                .min(s.alto.get() * 0.45))
            .padding(8.0)
            .scroll(ScrollSpec::default())
            .children(filas.map(|(n, o)| renglon(n, o, tipo, n == cual, t)))
    };
    Some(
        el().key("menciones").w_full().h(0.0).child(
            col()
                .pin(Some(22.0), None, Some(22.0), Some(-SOLAPE))
                .pb(SOLAPE)
                .radius(16.0)
                .clip_rounded(16.0)
                .fill(if t.oscuro { t.compositor } else { c.card })
                .border(1.0, capa(c.border, 0.8))
                .child(adentro),
        ),
    )
}

/// La ventana de `/secret`.
pub fn clave(s: &App) -> Option<El> {
    let n = s.comp.nombra.clave.as_ref()?;
    let t = s.tema();
    let c = &t.c;
    let rotulo = |dice: &'static str| text(dice).font(sm(500.0)).color(c.foreground);
    let valor = secret_input(&n.valor, sm(400.0))
        .key(VALOR)
        .label("Value")
        .placeholder("Paste the secret", c.muted_foreground)
        .on_secret_edit_opt(|s: &mut App| -> Option<&mut SecretInput> {
            Some(&mut s.comp.nombra.clave.as_mut()?.valor)
        })
        .on_input_change(|s: &mut App, _: &mut Tx| s.cambio_clave())
        .on_submit(|s: &mut App, _: &mut Tx| s.guardar_clave());
    let nombre = text_input(&n.nombre, sm(400.0))
        .key(NOMBRE)
        .label("Name")
        .placeholder("API_KEY", c.muted_foreground)
        .on_edit_opt(|s: &mut App| -> Option<&mut TextEdit> {
            Some(&mut s.comp.nombra.clave.as_mut()?.nombre)
        })
        .on_input_change(|s: &mut App, _: &mut Tx| {
            if let Some(c) = &mut s.comp.nombra.clave {
                c.tocado = true;
                c.falla = None;
            }
        })
        .on_submit(|s: &mut App, _: &mut Tx| s.guardar_clave());
    let aviso = |clave: &'static str, dice: String, tinta: Color| {
        text(dice)
            .key(clave)
            .role("alert")
            .font(sm(400.0))
            .color(tinta)
            .wrap()
            .w_full()
    };
    let sumar = boton_texto("clave-sumar", "Add to message", true, t, |s, _| {
        s.guardar_clave()
    });
    let hoja = col()
        .key("clave")
        .role("dialog")
        .label("Add a secret")
        .w(s.cabe(448.0))
        .padding(20.0)
        .gap(14.0)
        .radius(14.0)
        .fill(c.background)
        .border(1.0, c.border)
        .shadow(
            16.0,
            48.0,
            Color::BLACK.alpha(if t.oscuro { 0.6 } else { 0.18 }),
        )
        .child(
            text("Add a secret")
                .role("heading")
                .font(letra(16.0, 24.0, 600.0))
                .color(c.foreground),
        )
        .child(
            text("Kept out of chat, in a private file this agent's commands can read for 24 hours")
                .font(sm(400.0))
                .color(c.muted_foreground)
                .wrap()
                .w_full(),
        )
        .child(
            col()
                .w_full()
                .gap(6.0)
                .child(rotulo("Value"))
                .child(caja_de_campo(valor, t)),
        )
        .child(
            col()
                .w_full()
                .gap(6.0)
                .child(rotulo("Name"))
                .child(caja_de_campo(nombre, t))
                .children(
                    s.problema_de_nombre()
                        .map(|p| aviso("clave-problema", p.into(), c.warning_foreground)),
                ),
        )
        .children(
            n.falla
                .clone()
                .map(|f| aviso("clave-falla", f, c.error_foreground)),
        )
        .child(
            row()
                .w_full()
                .gap(8.0)
                .child(spacer())
                .child(boton_texto("clave-salir", "Cancel", false, t, |s, tx| {
                    s.cerrar_clave(tx)
                }))
                .child(match s.clave_completa() {
                    true => sumar,
                    false => sumar.disabled(true).opacity(0.64),
                }),
        )
        .modal_tx(true, |s: &mut App, tx: &mut Tx| s.cerrar_clave(tx));
    Some(
        s.a_salvo(el().key("clave-velo"))
            .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
            .center()
            .fill(Color::BLACK.alpha(if t.oscuro { 0.5 } else { 0.32 }))
            .child(hoja),
    )
}
