//! El dibujo de un hilo nuevo: la hoja para elegir dónde empieza y la pantalla del borrador. Medidas y
//! textos de `apps/web/src/components/{CommandPalette,CommandPaletteContent,BranchToolbar}.tsx` y
//! `apps/web/src/components/chat/{DraftHeroHeadline,DraftHeroProjectHeading}.tsx` de T3 Code (MIT).

use rune::{
    Align, Color, Cursor, El, HasPopup, Icon, ScrollSpec, Side, TextStyle, Tx, col, el, icon, row,
    spacer, text, text_input,
};
use t3_actions::Workspace;

use crate::app::App;
use crate::barra::boton;
use crate::barra_acciones_ver::velo;
use crate::compositor::Menu;
use crate::compositor_ver::{self, boton_permisos, capa, flotante};
use crate::iconos as i;
use crate::nuevo::{Carpetas, ELEGIR, Hoja, Nuevo, Paleta, Renglon, campo};
use crate::tema::{Tema, chico, letra, sm};

const ANCHO: f32 = 576.0;
const ALTO_LISTA: f32 = 340.0;

/// Una ruta de la casa de esa PC empieza con `~`.
fn corta(s: &App, entorno: &str, ruta: &str) -> String {
    let casa = s.comp.config(entorno).map(|c| c.home.clone());
    let casa = casa.filter(|c| !c.is_empty());
    match casa.and_then(|c| ruta.strip_prefix(&c).map(str::to_owned)) {
        Some(resto) if resto.is_empty() || resto.starts_with(['/', '\\']) => format!("~{resto}"),
        _ => ruta.to_owned(),
    }
}

fn renglon(s: &App, n: usize, r: &Renglon, p: &Paleta, t: &Tema) -> El {
    let c = &t.c;
    let liso = |dibujo: &'static Icon, dice: &str| {
        let dibujo = icon(dibujo, 16.0).color(c.muted_foreground);
        (dibujo, dice.to_owned(), None)
    };
    let mut marca = None;
    let (dibujo, dice, abajo) = match r {
        Renglon::Proyecto(entorno, fila) => {
            let (id, titulo) = (campo(fila, "id"), campo(fila, "title"));
            let mira = s
                .proyecto_a_la_vista()
                .is_some_and(|(e, p)| *e == **entorno && p == id);
            let mut partes = Vec::new();
            if mira {
                partes.push("Current".to_owned());
            }
            if !s.conectado(entorno) {
                partes.push("Not connected".to_owned());
            }
            partes.push(corta(s, entorno, campo(fila, "workspaceRoot")));
            marca = s.con_borrador(entorno, id).then_some("Draft");
            (
                s.icono_de(entorno, id, titulo, 16.0, t),
                titulo.to_owned(),
                Some(partes.join(" · ")),
            )
        }
        Renglon::Sumar => liso(&i::CARPETA_NUEVA, "Add project"),
        Renglon::Equipo(id, nombre) => {
            marca = (!s.conectado(id)).then_some("Not connected");
            liso(&i::EQUIPO, nombre)
        }
        Renglon::Subir(_) => liso(&i::AL_PADRE, ".."),
        Renglon::Carpeta { nombre, .. } => liso(&i::CARPETA, nombre),
        Renglon::Rama(rama) => {
            marca = match (rama.is_default, rama.current) {
                (true, _) => Some("Default"),
                (_, true) => Some("Current"),
                _ => None,
            };
            liso(&i::RAMA, &rama.name)
        }
    };
    let elegido = p.cursor == Some(n);
    let que = r.clone();
    let fila = row()
        .key(format!("elegir-{n}"))
        .role("option")
        .label(dice.clone())
        .checked(elegido)
        .w_full()
        .min_h(32.0)
        .px(8.0)
        .py(5.0)
        .gap(8.0)
        .radius(6.0)
        .items_start()
        .cursor(Cursor::Pointer)
        .preserve_focus_on_press(true)
        .on_hover_change(move |s: &mut App, si: bool, _: &mut Tx| {
            // Buscando una carpeta, Intro suma la ruta: que el puntero no le cambie el sentido.
            if let Some(p) = &mut s.nuevos.paleta
                && si
                && !matches!(p.hoja, Hoja::Carpetas(_))
            {
                p.cursor = Some(n);
            }
        })
        .on_press(move |s: &mut App, tx: &mut Tx| s.elegir_renglon(que.clone(), tx))
        .child(el().h(22.0).center().child(dibujo))
        .child(
            col()
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .child(
                    text(dice)
                        .font(letra(14.0, 22.0, 400.0))
                        .color(c.foreground)
                        .truncate(),
                )
                .children(abajo.map(|d| chico(d, 400.0).color(c.muted_foreground).truncate())),
        )
        .children(marca.map(|m| {
            el().h(22.0)
                .center()
                .child(chico(m, 400.0).color(c.muted_foreground))
        }));
    match elegido {
        true => fila.fill(c.accent),
        false => fila.hover_fill(capa(c.accent, 0.6)),
    }
}

fn ayuda(teclas: &[&str], dice: &str, t: &Tema) -> El {
    let c = &t.c;
    let tecla = |tecla: &&str| {
        el().h(20.0)
            .min_w(20.0)
            .px(4.0)
            .radius(4.0)
            .center()
            .fill(c.foreground.alpha(0.07))
            .child(chico((*tecla).to_owned(), 500.0).color(c.foreground))
    };
    row()
        .gap(4.0)
        .center_y()
        .child(row().gap(4.0).children(teclas.iter().map(tecla)))
        .child(
            text(dice.to_owned())
                .font(sm(400.0))
                .color(c.muted_foreground),
        )
}

/// "Add", o "Create & Add" si la carpeta todavía no existe.
fn boton_sumar(p: &Paleta, carpetas: &Carpetas, t: &Tema) -> El {
    let c = &t.c;
    let crear = carpetas.hay_que_crearla(p.buscar.text.trim()) == Some(true);
    let dice = match (p.ocupada, crear) {
        (true, _) => "Adding",
        (_, true) => "Create & Add",
        _ => "Add",
    };
    let b = row()
        .key("sumar-carpeta")
        .role("button")
        .label(dice)
        .h(24.0)
        .px(8.0)
        .gap(6.0)
        .radius(6.0)
        .center_y()
        .border(1.0, c.input)
        .preserve_focus_on_press(true)
        .child(chico(dice, 500.0).color(c.foreground))
        .child(chico(if p.cursor.is_some() { "⌘↵" } else { "↵" }, 500.0).color(c.muted_foreground));
    match p.ocupada {
        true => b.disabled(true).opacity(0.6),
        false => b
            .cursor(Cursor::Pointer)
            .hover_fill(c.accent)
            .on_press(|s: &mut App, _: &mut Tx| s.sumar_carpeta()),
    }
}

fn nota(dice: impl Into<String>, t: &Tema) -> El {
    text(dice.into())
        .key("elegir-nota")
        .role("status")
        .font(sm(400.0))
        .color(t.c.muted_foreground)
        .wrap()
        .w_full()
        .px(16.0)
        .py(12.0)
}

/// Qué decir cuando no hay nada para elegir, o de lo que se está por hacer.
fn sin_renglones(s: &App, p: &Paleta) -> Option<String> {
    let vacia = s.renglones().is_empty();
    match &p.hoja {
        Hoja::Proyectos if vacia => Some("No matching projects.".into()),
        Hoja::Equipos if vacia => Some("No matching computers.".into()),
        Hoja::Ramas if vacia => Some("No matching branches.".into()),
        Hoja::Carpetas(c) => {
            let q = p.buscar.text.trim();
            match &c.leida {
                _ if q.is_empty() => Some("Type the path of a folder, like ~/projects/app.".into()),
                _ if c.leyendo() && c.leida.is_none() => Some("Loading folders...".into()),
                _ if c.hay_que_crearla(q) == Some(true) => {
                    Some("Press Enter to create this folder and add it as a project.".into())
                }
                Some((_, Err(por))) => Some(por.clone()),
                _ => None,
            }
        }
        _ => None,
    }
}

/// La hoja para elegir, encima de todo.
pub fn paleta(s: &App) -> Option<El> {
    let p = s.nuevos.paleta.as_ref()?;
    let t = s.tema();
    let c = &t.c;
    let (titulo, sugiere) = match &p.hoja {
        Hoja::Proyectos => ("New thread in", "Search projects..."),
        Hoja::Equipos => ("Choose a computer", "Search computers..."),
        Hoja::Carpetas(_) => ("Add project", "Folder path"),
        Hoja::Ramas => ("Choose a branch", "Search branches..."),
    };
    let atras = !matches!(p.hoja, Hoja::Proyectos | Hoja::Ramas);
    let entrada = row()
        .w_full()
        .h(52.0)
        .px(12.0)
        .gap(8.0)
        .center_y()
        .child(match atras {
            true => boton("elegir-atras", &i::ATRAS, "Back", t)
                .preserve_focus_on_press(true)
                .on_press(|s: &mut App, tx: &mut Tx| s.volver_en_paleta(tx)),
            false => el()
                .w(28.0)
                .h(28.0)
                .center()
                .child(icon(&i::BUSCAR, 16.0).color(c.muted_foreground)),
        })
        .child(
            text_input(&p.buscar, letra(15.0, 22.0, 400.0))
                .key(ELEGIR)
                .label(titulo)
                .placeholder(sugiere, c.muted_foreground)
                .color(c.foreground)
                .caret(c.foreground, c.primary.alpha(0.35))
                .no_focus_ring()
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .on_edit(|s: &mut App| {
                    // Solo se escribe con la hoja abierta.
                    &mut s
                        .nuevos
                        .paleta
                        .as_mut()
                        .expect("la hoja está abierta")
                        .buscar
                })
                .on_input_change(|s: &mut App, _: &mut Tx| s.escribio_en_paleta())
                .on_input_key(|s: &mut App, ev, tx| s.tecla_en_paleta(ev, tx)),
        )
        .children(match &p.hoja {
            Hoja::Carpetas(c) => Some(boton_sumar(p, c, t)),
            _ => None,
        });
    let mut lista = col()
        .key("elegir-lista")
        .role("listbox")
        .label(titulo)
        .w_full()
        .max_h(ALTO_LISTA.min(s.alto.get() - 116.0))
        .px(8.0)
        .pb(8.0)
        .scroll(ScrollSpec::default());
    for (n, (titulo, r)) in s.renglones().iter().enumerate() {
        lista = lista.children(titulo.as_ref().map(|titulo| {
            chico(titulo.clone(), 500.0)
                .color(c.muted_foreground)
                .px(8.0)
                .pt(if n == 0 { 10.0 } else { 12.0 })
                .pb(6.0)
        }));
        lista = lista.child(renglon(s, n, r, p, t));
    }
    let intro = match &p.hoja {
        Hoja::Carpetas(_) if p.cursor.is_none() => "Add",
        _ => "Select",
    };
    let salir = if atras { "Back" } else { "Close" };
    let hoja = col()
        .key("elegir")
        .role("dialog")
        .label(titulo)
        .w(s.cabe(ANCHO))
        .radius(16.0)
        .fill(c.card)
        .border(1.0, c.border)
        .clip_rounded(16.0)
        .shadow(
            16.0,
            48.0,
            Color::BLACK.alpha(if t.oscuro { 0.6 } else { 0.18 }),
        )
        .child(entrada)
        .children(p.falla.as_ref().map(|f| {
            text(f.clone())
                .key("elegir-falla")
                .role("alert")
                .font(sm(400.0))
                .color(c.error_foreground)
                .wrap()
                .w_full()
                .px(16.0)
                .pb(10.0)
        }))
        .child(lista)
        .children(sin_renglones(s, p).map(|d| nota(d, t)))
        .children(crate::TECLAS.then(|| {
            row()
                .w_full()
                .h(40.0)
                .px(16.0)
                .gap(12.0)
                .center_y()
                .fill(capa(c.muted, 0.4))
                .border_sides([1.0, 0.0, 0.0, 0.0], c.border)
                .child(ayuda(&["↑", "↓"], "Navigate", t))
                .child(ayuda(&["Enter"], intro, t))
                .child(ayuda(&["Esc"], salir, t))
        }))
        .modal_tx(true, |s: &mut App, tx: &mut Tx| s.cerrar_paleta(tx));
    Some(
        col()
            .key("elegir-velo")
            .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
            .items_center()
            .pt(match s.angosta() {
                true => s.a_salvo_de_arriba() + 8.0,
                false => (s.alto.get() * 0.25).min(205.0),
            })
            .fill(velo(t))
            .backdrop_blur(4.0)
            .child(hoja),
    )
}

/// Los controles de abajo de la caja: `ComposerControl` de tamaño `xs`.
fn control(clave: &'static str, dibujo: &'static Icon, dice: String, t: &Tema) -> El {
    let c = &t.c;
    row()
        .key(clave)
        .label(dice.clone())
        .h(24.0)
        .px(7.0)
        .gap(6.0)
        .radius(6.0)
        .center_y()
        .shrink()
        .min_w(0.0)
        .child(icon(dibujo, 12.0).color(c.muted_foreground))
        .child(
            chico(dice, 400.0)
                .color(c.muted_foreground)
                .truncate()
                .shrink()
                .min_w(0.0),
        )
}

fn apretable(b: El, t: &Tema) -> El {
    b.role("button")
        .cursor(Cursor::Pointer)
        .hover_fill(t.c.accent)
        .preserve_focus_on_press(true)
}

fn abajo(s: &App, n: &Nuevo, t: &Tema) -> El {
    let equipo = s
        .activo
        .as_ref()
        .filter(|_| s.servidores.len() > 1)
        .map(|k| {
            let nombre = s.nombre_de_equipo(&k.environment).to_owned();
            apretable(control("nuevo-equipo", &i::EQUIPO, nombre, t), t)
                .on_press(|s: &mut App, tx: &mut Tx| s.elegir_proyecto(true, tx))
        });
    let copia = matches!(n.carpeta, Some(Workspace::Worktree { .. }));
    let (dibujo, dice) = match copia {
        true => (&i::COPIA_DE_TRABAJO, "New worktree"),
        false => (&i::CARPETA, "Current checkout"),
    };
    // En un celular no entra entero al lado de la rama.
    let (corto, minimo) = match (s.angosta(), copia) {
        (true, true) => ("Worktree", 92.0),
        (true, false) => ("Checkout", 92.0),
        (false, _) => (dice, 0.0),
    };
    let carpeta = control("elegir-carpeta", dibujo, corto.into(), t)
        .label(dice)
        .min_w(minimo);
    // Fuera de git no hay otra cosa que elegir.
    let carpeta = match n.ramas.as_ref().is_some_and(|r| !r.is_empty()) {
        true => apretable(carpeta, t)
            .has_popup(HasPopup::Menu)
            .expanded(s.comp.menu == Some(Menu::Carpeta))
            .on_press(|s: &mut App, tx: &mut Tx| s.abrir_menu(Menu::Carpeta, tx)),
        false => carpeta.help(n.raiz().to_owned()),
    };
    let rama = match &n.carpeta {
        Some(Workspace::Worktree { base, from_origin }) => {
            let de = if *from_origin { "origin/" } else { "" };
            let b = control("elegir-rama", &i::RAMA, format!("From {de}{base}"), t);
            Some(
                apretable(b, t)
                    .has_popup(HasPopup::Dialog)
                    .on_press(|s: &mut App, tx: &mut Tx| s.elegir_rama(tx)),
            )
        }
        _ => n
            .rama_actual()
            .map(|r| control("rama-actual", &i::RAMA, r.to_owned(), t)),
    };
    row()
        .key("nuevo-lugar")
        .w_full()
        .h(32.0)
        .px(9.0)
        .gap(4.0)
        .center_y()
        .children(equipo)
        .child(carpeta)
        .child(spacer())
        .children(rama)
        .children(boton_permisos(s, t))
}

/// "What should we build in atlas?", con el nombre para cambiar de proyecto.
fn pregunta(n: &Nuevo, angosta: bool, t: &Tema) -> El {
    let c = &t.c;
    let (cuerpo, renglon) = if angosta { (24.0, 30.0) } else { (30.0, 36.0) };
    // `tracking-tight`.
    let fuente = |peso: f32| TextStyle {
        tracking: cuerpo * -0.025,
        ..letra(cuerpo, renglon, peso)
    };
    let titulo = if angosta { col().center() } else { row() };
    let nombre = row()
        .min_w(0.0)
        .shrink()
        .child(
            text(n.titulo().to_owned())
                .key("nuevo-proyecto")
                .role("button")
                .label(format!("Change project: {}", n.titulo()))
                .help("Change project")
                .font(fuente(500.0))
                .color(c.foreground)
                .cursor(Cursor::Pointer)
                .hover_brightness(0.8)
                .truncate()
                .shrink()
                .min_w(0.0)
                .on_press(|s: &mut App, tx: &mut Tx| s.elegir_proyecto(true, tx)),
        )
        .child(text("?").font(fuente(400.0)).color(c.foreground));
    titulo
        .key("nuevo-titulo")
        .role("heading")
        .label(format!("What should we build in {}?", n.titulo()))
        .w_full()
        .justify_center()
        .child(
            text("What should we build in ")
                .font(fuente(400.0))
                .color(c.foreground),
        )
        .child(nombre)
}

/// La pantalla de un hilo que todavía no existe. Mientras se crea, la caja baja al pie, donde va a quedar.
pub fn borrador(s: &App, n: &Nuevo, ancho: f32) -> El {
    let t = s.tema();
    let empezando = !s.escrito().envios.is_empty();
    let pie = compositor_ver::ver(s, ancho);
    let hoja = col().key("hilo-nuevo").grow(1.0).w_full().min_h(0.0);
    if empezando {
        return hoja.child(spacer()).children(pie);
    }
    // La caja arranca 80 puntos arriba del medio, y el título va encima sin correrla. En una ventana
    // baja, cerca del pie (`ChatView.tsx`).
    let (alto, util) = (s.alto.get(), s.alto.get() - 52.0);
    let arriba = match alto <= 544.0 {
        true => util - 192.0,
        false => util / 2.0 - 80.0,
    };
    // El pie del compositor trae su propio margen, arriba y abajo.
    hoja.child(
        col()
            .w_full()
            .h((arriba - 4.0).max(0.0))
            .px(20.0)
            .pb(12.0)
            .justify_end()
            .child(pregunta(n, s.angosta(), t)),
    )
    .children(pie)
    .child(
        row()
            .w_full()
            .justify_center()
            .px(20.0)
            .child(el().w_full().max_w(ancho).mt(-16.0).child(abajo(s, n, t))),
    )
}

/// Dónde trabaja el hilo nuevo.
pub fn menu_carpeta(s: &App, t: &Tema) -> Option<El> {
    let n = s.borrador()?;
    let c = &t.c;
    let copia = matches!(n.carpeta, Some(Workspace::Worktree { .. }));
    let opcion = |clave: &'static str, dibujo: &'static Icon, dice: &'static str, elegida: bool| {
        row()
            .key(clave)
            .role("menuitemradio")
            .label(dice)
            .checked(elegida)
            .w_full()
            .h(28.0)
            .px(8.0)
            .gap(8.0)
            .radius(6.0)
            .center_y()
            .cursor(Cursor::Pointer)
            .hover_fill(c.accent)
            .child(icon(dibujo, 14.0).color(c.muted_foreground))
            .child(text(dice).font(sm(400.0)).color(c.foreground).grow(1.0))
            .children(elegida.then(|| icon(&i::TILDE, 14.0).color(c.foreground)))
    };
    Some(
        flotante("menu-carpeta", "elegir-carpeta", t)
            .anchored("elegir-carpeta", Side::Top, Align::Start, 6.0)
            .role("menu")
            .label("Workspace")
            .w(208.0)
            .px(4.0)
            .py(4.0)
            .child(
                chico("Workspace", 500.0)
                    .color(c.muted_foreground)
                    .px(8.0)
                    .py(5.0),
            )
            .child(
                opcion("carpeta-actual", &i::CARPETA, "Current checkout", !copia).on_press(
                    |s: &mut App, tx: &mut Tx| {
                        s.elegir_carpeta(Workspace::Project);
                        s.a_escribir(tx);
                    },
                ),
            )
            .child(
                opcion("carpeta-copia", &i::COPIA_DE_TRABAJO, "New worktree", copia).on_press(
                    |s: &mut App, tx: &mut Tx| {
                        s.elegir_copia();
                        s.a_escribir(tx);
                    },
                ),
            ),
    )
}
