//! Cómo se ven los cambios: el encabezado con sus menús, los archivos con sus líneas y el árbol.
//!
//! Medidas y colores de `DiffPanel.tsx`, `StyledDiffCodeView.tsx` y `DiffFileTree.tsx` de T3 Code
//! (MIT), y de `@pierre/diffs`, que dibuja las líneas. Las del lado a lado sin ajustar las dibuja Rune.

use opencode_code_view::{expand_tabs, scroll_bar};
use opencode_ui::palette::kit;
use rune::{
    Align, Cursor, El, GrowthSpec, Icon, LineCap, Path, Shape, Side as Lado, Span, TextHighlight,
    TextStyle, Tx, canvas_with, col, el, icon, memo, rich, row, spacer, text, text_input,
};
use rune_kit::diff::{
    DiffLook, DiffMode, DiffRowKind, DiffRowMeta, DiffView, Expand, LineKind, LineRef, Side,
};
use rune_kit::syntax::{Paint, SyntaxTheme};
use t3_actions::review::{Base, Change};

use crate::app::App;
use crate::barra::boton_con;
use crate::barra_acciones_ver::{sombra_de_menu, superficie, tapa};
use crate::cambios::{Alcance, BUSCAR, Costado, Estado, Hoja, Menu, Parche, ROLLO, Uno};
use crate::formato;
use crate::iconos as i;
use crate::panel::rollo;
use crate::tema::{Tema, chico, letra, sm, xs};

const CABECERA: f32 = 32.0;
const RENGLON: f32 = 20.0;
const HUECO: f32 = 24.0;
const BARRA: f32 = 4.0;
/// Después de cada archivo abierto.
const AIRE: f32 = 8.0;
/// Entre lo que ocupa cada cifra y el borde de la columna de números.
const CIFRA: f32 = 7.8;
/// Lo que ocupan el botón de qué se compara y su aire. Con menos que esto para él y las ramas, la
/// del hilo no se nombra.
const RAMAS: f32 = 320.0;
/// Los anchos del árbol y lo que se le deja al resto.
const ARBOL: f32 = 180.0;
const DIFF: f32 = 200.0;

fn mono() -> TextStyle {
    letra(13.0, RENGLON, 400.0).mono()
}

fn signos(mas: u64, menos: u64) -> (String, String) {
    (format!("+{mas}"), format!("−{menos}"))
}

fn aviso(clave: &'static str, dice: String, t: &Tema) -> El {
    col().key(clave).grow(1.0).w_full().px(20.0).center().child(
        text(dice)
            .font(xs(400.0))
            .color(t.c.muted_foreground.alpha(0.7))
            .wrap(),
    )
}

pub fn vista(s: &App) -> El {
    let t = s.tema();
    let c = &s.cambios;
    let cuerpo = match &c.estado {
        Estado::Cargando => {
            let dice = match s.alcance() {
                Alcance::Rama => "Loading changes...",
                Alcance::SinGuardar => "Loading uncommitted changes...",
                Alcance::Commit(_) => "Loading commit...",
                _ => "Loading checkpoint diff...",
            };
            aviso("cambios-cargando", dice.into(), t).role("status")
        }
        Estado::Falla(por) => aviso("cambios-falla", por.clone(), t),
        Estado::Nada(por) => aviso("cambios-nada", por.clone(), t),
        Estado::Listo if c.vistos.is_empty() => solo_pruebas(c.pruebas(), t),
        Estado::Listo => row()
            .w_full()
            .grow(1.0)
            .shrink()
            .min_h(0.0)
            .child(
                col()
                    .grow(1.0)
                    .shrink()
                    .min_w(0.0)
                    .h_full()
                    .child(diff(s, t)),
            )
            .children(c.ajustes.arbol.then(|| panel_arbol(s, t))),
    };
    let cortado = (c.estado == Estado::Listo && c.cortado).then(|| {
        let totales = c.fuente.as_ref().is_some_and(|f| f.files.is_some());
        let mas = if totales {
            " Totals include all changes."
        } else {
            ""
        };
        text(format!(
            "This preview exceeds the size limit. Changes shown are incomplete.{mas}"
        ))
        .font(letra(11.0, 16.0, 400.0))
        .color(t.c.muted_foreground)
        .wrap()
        .w_full()
        .px(12.0)
        .py(6.0)
        .fill(t.c.muted)
    });
    col()
        .key("cambios")
        .grow(1.0)
        .shrink()
        .min_h(0.0)
        .w_full()
        .child(encabezado(s, t))
        .children(cortado)
        .child(cuerpo)
}

fn solo_pruebas(n: usize, t: &Tema) -> El {
    let dice = match n {
        1 => "1 test file hidden".to_owned(),
        n => format!("{n} test files hidden"),
    };
    col().grow(1.0).w_full().center().child(
        row()
            .gap(8.0)
            .center_y()
            .child(
                text(dice)
                    .font(xs(400.0))
                    .color(t.c.muted_foreground.alpha(0.7)),
            )
            .child(
                el().key("mostrar-pruebas")
                    .role("button")
                    .label("Show test files")
                    .cursor(Cursor::Pointer)
                    .on_press(|s: &mut App, _: &mut Tx| s.esconder_pruebas())
                    .child(
                        text("Show test files")
                            .font(xs(500.0))
                            .color(t.c.foreground),
                    ),
            ),
    )
}

// ---------------------------------------------------------------------------- El encabezado

/// Un botón de 24 de alto con una flecha para abajo.
fn desplegable(
    clave: &'static str,
    (dice, ayuda): (String, String),
    abierto: bool,
    color: rune::Color,
    t: &Tema,
) -> El {
    row()
        .key(clave)
        .role("button")
        .label(ayuda)
        .expanded(abierto)
        .h(24.0)
        .px(8.0)
        .gap(3.0)
        .radius(6.0)
        .center_y()
        .shrink()
        .min_w(36.0)
        .cursor(Cursor::Pointer)
        .hover_fill(t.c.accent)
        .child(
            chico(dice, 500.0)
                .color(color)
                .truncate()
                .shrink()
                .min_w(0.0),
        )
        .child(icon(&i::ABAJO, 14.0).color(color).dim(0.7).shrink_by(0.0))
}

fn encabezado(s: &App, t: &Tema) -> El {
    let c = &t.c;
    let x = &s.cambios;
    let alcance = s.alcance();
    let turnos = s.turnos_con_cambios();
    let dice = match &alcance {
        Alcance::Rama => "Changes".to_owned(),
        Alcance::SinGuardar => "Uncommitted".into(),
        Alcance::UltimoTurno => "Latest turn".into(),
        Alcance::Turno(id) => match turnos.iter().position(|t| t.run == *id) {
            Some(0) | None => "Latest turn".into(),
            Some(n) => format!("Turn {}", turnos[n].number),
        },
        Alcance::Commit(_) => {
            let asunto = x.fuente.as_ref().and_then(|f| f.subject.clone());
            asunto.unwrap_or_else(|| "Commit".into())
        }
    };
    let abierto = matches!(x.menu, Some(Menu::Alcance(_)));
    let ayuda = format!("Diff scope: {dice}");
    let que = desplegable("cambios-alcance", (dice, ayuda), abierto, c.foreground, t)
        .fill(c.accent)
        .on_press(|s: &mut App, tx: &mut Tx| {
            s.alternar_menu_de_cambios(Menu::Alcance(None), tx);
        });
    // Solo el asunto de un commit se corta para hacer lugar.
    let que = match alcance {
        Alcance::Commit(_) => que,
        _ => que.shrink_by(0.0),
    };
    let sha = match &alcance {
        Alcance::Commit(sha) => Some(
            text(sha.chars().take(7).collect::<String>())
                .font(xs(400.0).mono())
                .color(c.muted_foreground)
                .shrink_by(0.0),
        ),
        _ => None,
    };
    let (derecha, ocupa) = botones(s, t);
    let libre = s.ancho_del_panel() - 8.0 - 8.0 - 8.0 - ocupa;
    let ramas = (alcance == Alcance::Rama && x.estado == Estado::Listo
        || alcance == Alcance::Rama && x.fuente.is_some())
    .then(|| contra(s, libre >= RAMAS, t));
    row()
        .key("cambios-encabezado")
        .w_full()
        .h(28.0)
        .mb(12.0)
        .px(8.0)
        .gap(8.0)
        .center_y()
        .shrink_by(0.0)
        .child(
            row()
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .gap(12.0)
                .center_y()
                .child(que)
                .children(sha)
                .children(ramas),
        )
        .child(derecha)
}

/// La rama del hilo, si entra, y contra cuál se compara.
fn contra(s: &App, con_la_suya: bool, t: &Tema) -> El {
    let gris = t.c.muted_foreground;
    let f = s.cambios.fuente.as_ref();
    let cabeza = f.and_then(|f| f.head.clone());
    let cabeza = cabeza.or_else(|| s.trabaja_en().rama);
    let cabeza = cabeza.unwrap_or_else(|| "HEAD".into());
    let base = f.and_then(|f| f.base.clone());
    let base = base.or_else(|| s.base_elegida().map(Into::into));
    let base = base.unwrap_or_else(|| "Automatic".into());
    let entera = format!("{cabeza} → {base}");
    let suya = match con_la_suya {
        false => chico("vs", 400.0)
            .color(gris)
            .key("cambios-vs")
            .help(entera),
        true => row()
            .key("cambios-cabeza")
            .help(entera)
            .gap(8.0)
            .center_y()
            .shrink()
            .min_w(48.0)
            .child(
                chico(cabeza, 400.0)
                    .color(gris)
                    .max_w(192.0)
                    .truncate()
                    .shrink()
                    .min_w(0.0),
            )
            .child(icon(&i::HACIA, 14.0).color(gris).dim(0.7).shrink_by(0.0)),
    };
    let ayuda = format!("Change comparison target. Currently {base}");
    let abierto = s.cambios.menu == Some(Menu::Base);
    row()
        .gap(8.0)
        .center_y()
        .shrink()
        .min_w(0.0)
        .child(suya)
        .child(
            desplegable("cambios-base", (base, ayuda), abierto, gris, t)
                .pr(2.0)
                .max_w(192.0)
                .on_press(|s: &mut App, tx: &mut Tx| s.alternar_menu_de_cambios(Menu::Base, tx)),
        )
}

/// Un botón que queda apretado.
fn llave(clave: &'static str, dibujo: &'static Icon, dice: String, si: bool, t: &Tema) -> El {
    let color = t.c.foreground.alpha(0.8);
    boton_con(clave, icon(dibujo, 14.0).color(color), dice, t)
        .a11y_selected(si)
        .fill(if si {
            t.c.accent
        } else {
            t.c.accent.alpha(0.0)
        })
}

/// Los de la derecha, y cuánto ocupan.
fn botones(s: &App, t: &Tema) -> (El, f32) {
    let c = &s.cambios;
    let a = &c.ajustes;
    let hay = !c.vistos.is_empty();
    let (mas, menos) = c.total();
    let (mas, menos) = signos(mas, menos);
    let ancho_de = |x: &str| (x.chars().count() as f32 * 6.6).ceil();
    let mut ocupa = 0.0;
    let mut v = Vec::new();
    let mut poner = |e: El, ancho: f32| {
        ocupa += ancho + if v.is_empty() { 0.0 } else { 4.0 };
        v.push(e);
    };
    if !c.archivos.is_empty() {
        let ancho = ancho_de(&mas) + ancho_de(&menos) + 4.0;
        let numero = |x: String, color| {
            text(x)
                .font(letra(11.0, 16.0, 400.0).mono())
                .color(color)
                .shrink_by(0.0)
        };
        let cuenta = row()
            .key("cambios-cuenta")
            .label(format!("{mas} {menos}"))
            .gap(4.0)
            .mr(4.0)
            .child(numero(mas, t.c.success_foreground))
            .child(numero(menos, t.c.error_foreground));
        poner(cuenta, ancho + 4.0);
    }
    let releyendo = c.leyendo && c.estado != Estado::Cargando;
    let dibujo = match releyendo {
        true => icon(&i::RECARGAR_TODO, 16.0)
            .color(t.c.sidebar_icon)
            .looping(rune::LoopSpec::rotation(1.0).essential(true)),
        false => icon(&i::RECARGAR_TODO, 16.0).color(t.c.sidebar_icon),
    };
    let dice = if releyendo {
        "Refreshing diff…"
    } else {
        "Refresh diff"
    };
    poner(
        boton_con("cambios-releer", dibujo, dice, t)
            .on_press(|s: &mut App, tx: &mut Tx| s.releer_cambios(tx)),
        28.0,
    );
    if hay {
        let (dibujo, dice) = match c.todos_plegados() {
            true => (&i::EXPANDIR, "Expand all files"),
            false => (&i::JUNTAR, "Collapse all files"),
        };
        let dibujo = icon(dibujo, 14.0).color(t.c.sidebar_icon);
        poner(
            boton_con("cambios-plegar", dibujo, dice, t)
                .on_press(|s: &mut App, tx: &mut Tx| s.plegar_cambios(tx)),
            28.0,
        );
    }
    poner(formas(a.partido, t), 70.0);
    let ajusta = !a.sin_ajuste;
    let dice = if ajusta { "Disable" } else { "Enable" };
    poner(
        llave(
            "cambios-ajuste",
            &i::AJUSTAR,
            format!("{dice} line wrapping"),
            ajusta,
            t,
        )
        .on_press(|s: &mut App, tx: &mut Tx| s.ajustar_cambios(tx)),
        28.0,
    );
    let sin = !a.con_espacios;
    let dice = if sin { "Show" } else { "Hide" };
    poner(
        llave(
            "cambios-espacios",
            &i::PARRAFO,
            format!("{dice} whitespace changes"),
            sin,
            t,
        )
        .on_press(|s: &mut App, tx: &mut Tx| {
            s.cambios.ajustes.con_espacios ^= true;
            tx.request_poll();
        }),
        28.0,
    );
    let pruebas = c.pruebas();
    if pruebas > 0 {
        let dice = match (a.sin_pruebas, pruebas) {
            (false, _) => "Hide test files".to_owned(),
            (true, 1) => "Show 1 hidden test file".into(),
            (true, n) => format!("Show {n} hidden test files"),
        };
        poner(
            llave("cambios-pruebas", &i::SIN_PRUEBAS, dice, a.sin_pruebas, t)
                .on_press(|s: &mut App, _: &mut Tx| s.esconder_pruebas()),
            28.0,
        );
    }
    if hay {
        let dice = if a.arbol { "Hide" } else { "Show" };
        poner(
            llave(
                "cambios-arbol",
                &i::ARBOL,
                format!("{dice} file tree"),
                a.arbol,
                t,
            )
            .on_press(|s: &mut App, _: &mut Tx| s.cambios.ajustes.arbol ^= true),
            28.0,
        );
    }
    (row().gap(4.0).center_y().shrink_by(0.0).children(v), ocupa)
}

/// En una columna o lado a lado.
fn formas(partido: bool, t: &Tema) -> El {
    // En claro la elegida es una tarjeta blanca sobre gris.
    let (fondo, elegida) = match t.oscuro {
        true => (t.c.accent, t.c.input),
        false => (t.c.foreground.alpha(0.07), t.c.background),
    };
    let una = |clave: &'static str, dibujo, dice: &'static str, es: bool| {
        let si = partido == es;
        let color = if si { t.c.foreground } else { t.c.sidebar_icon };
        el().key(clave)
            .role("button")
            .label(dice)
            .help(dice)
            .a11y_selected(si)
            .size(32.0, 24.0)
            .radius(6.0)
            .center()
            .cursor(Cursor::Pointer)
            .fill(if si { elegida } else { elegida.alpha(0.0) })
            .on_press(move |s: &mut App, tx: &mut Tx| s.partir_cambios(es, tx))
            .child(icon(dibujo, 14.0).color(color))
    };
    row()
        .key("cambios-forma")
        .role("group")
        .label("Diff layout")
        .w(70.0)
        .h(28.0)
        .gap(2.0)
        .radius(8.0)
        .center()
        .fill(fondo)
        .child(una("cambios-una", &i::EN_FILAS, "Stacked diff view", false))
        .child(una("cambios-dos", &i::EN_COLUMNAS, "Split diff view", true))
}

// ------------------------------------------------------------------------------ Los archivos

fn diff(s: &App, t: &Tema) -> El {
    let k = kit(&t.pal);
    let c = &t.cambios;
    let mira = DiffLook::from_kit(&k)
        .bg(t.c.background)
        .text(t.pal.syntax.parameter)
        .muted(c.numero)
        .faint(c.numero)
        .border(t.c.border)
        .header(t.c.background)
        .hover(c.pasar)
        .added(c.mas.linea, c.mas.margen, c.mas.palabra)
        .added_bar(c.mas.barra)
        .added_number(c.mas.barra)
        .removed(c.menos.linea, c.menos.margen, c.menos.palabra)
        .removed_bar(c.menos.barra)
        .removed_number(c.menos.barra)
        .separator(c.salteado)
        .empty(c.vacio)
        .selection(t.c.primary.alpha(0.35));
    let sintaxis = t.pal.syntax.syntax(
        SyntaxTheme::from_kit(&k),
        t.c.success_foreground,
        t.c.error_foreground,
    );
    DiffView::new(
        |s: &App| &s.cambios.doc.state,
        |s: &mut App| &mut s.cambios.doc.state,
    )
    .key(ROLLO)
    .look(mira)
    .syntax_theme(sintaxis)
    .code_font(mono())
    .header_height(CABECERA)
    .file_header(cabecera)
    .file_note(nota)
    .on_fetch_text(|_: &mut App, _, _| {})
    .scroll_bar_styled(scroll_bar(&t.pal))
    .decorate_row(fila)
    .build(s, &k)
}

/// El color y el dibujo de lo que le pasó a un archivo.
fn signo(c: Change, t: &Tema) -> (&'static Icon, rune::Color) {
    match c {
        Change::New => (&i::AGREGADO, t.cambios.agregado),
        Change::Deleted => (&i::BORRADO, t.cambios.quitado),
        Change::Moved | Change::MovedAndEdited => (&i::MOVIDO, t.cambios.editado),
        Change::Edited => (&i::EDITADO, t.cambios.editado),
    }
}

fn cabecera(s: &App, f: usize, plegado: bool) -> El {
    let t = s.tema();
    let c = &t.c;
    let Some(a) = s.cambios.uno(f) else {
        return el();
    };
    let (dibujo, color) = signo(a.cambio(), t);
    let ruta = &a.stat.path;
    let (mas, menos) = signos(a.stat.added, a.stat.removed);
    let numero = |x: String, color| {
        row()
            .min_w(26.4)
            .justify_end()
            .shrink_by(0.0)
            .child(text(x).font(letra(11.0, 16.0, 400.0).mono()).color(color))
    };
    let antes = a.stat.previous.as_ref().filter(|p| *p != ruta).map(|p| {
        row()
            .gap(6.0)
            .center_y()
            .shrink()
            .min_w(0.0)
            .child(
                chico(p.clone(), 400.0)
                    .color(c.foreground.alpha(0.7))
                    .truncate_head()
                    .shrink()
                    .min_w(0.0),
            )
            .child(icon(&i::HACIA, 14.0).color(c.foreground).shrink_by(0.0))
    });
    let titulo = el()
        .key(format!("cambio-titulo-{f}"))
        .role("button")
        .label(format!("Open {ruta}"))
        .shrink()
        .min_w(0.0)
        .cursor(Cursor::Pointer)
        .hover_group()
        .on_press(move |s: &mut App, tx: &mut Tx| s.abrir_cambiado(f, tx))
        .child(
            chico(ruta.clone(), 400.0)
                .color(c.foreground)
                .group_color(t.cambios.titulo)
                .truncate_head()
                .shrink()
                .min_w(0.0),
        );
    let dice = if plegado {
        "Expand diff"
    } else {
        "Collapse diff"
    };
    row()
        .key(format!("cambio-{f}"))
        .role("button")
        .label(format!("{dice}: {ruta}"))
        .expanded(!plegado)
        .w_full()
        .h(CABECERA)
        .pl(8.0)
        .pr(12.0)
        .gap(8.0)
        .center_y()
        .cursor(Cursor::Pointer)
        .hover_group()
        .fill(c.background)
        .on_press(move |s: &mut App, tx: &mut Tx| s.plegar_cambio(f, tx))
        .child(
            el().key("raya")
                .pin(Some(0.0), Some(0.0), None, Some(0.0))
                .w(3.0)
                .fill(c.foreground.alpha(0.24))
                .group_opacity(0.0, 1.0),
        )
        .child(el().size(16.0, 16.0).center().shrink_by(0.0).child(
            icon(if plegado { &i::DERECHA } else { &i::ABAJO }, 16.0).color(c.muted_foreground),
        ))
        .child(icon(dibujo, 16.0).color(color).ml(2.0).shrink_by(0.0))
        .children(antes)
        .child(titulo)
        .children(estado_del_parche(a, f, t))
        .child(spacer())
        .child(numero(mas, c.success_foreground).mr(4.0))
        .child(numero(menos, c.error_foreground))
}

/// El parche no llegó, o no entró entero.
fn estado_del_parche(a: &Uno, f: usize, t: &Tema) -> Option<El> {
    let gris = t.c.muted_foreground;
    let caja = |dibujo, dice: &'static str| {
        el().key(format!("cambio-estado-{f}"))
            .role("button")
            .label(dice)
            .help(dice)
            .size(20.0, 20.0)
            .radius(4.0)
            .center()
            .shrink_by(0.0)
            .hover_fill(t.c.accent)
            .child(icon(dibujo, 12.0).color(gris))
    };
    match a.parche {
        Parche::Falla => Some(
            caja(&i::RECARGAR, "Retry loading diff")
                .cursor(Cursor::Pointer)
                .on_press(|s: &mut App, tx: &mut Tx| s.releer_cambios(tx)),
        ),
        Parche::Listo { cortado: true } => Some(
            caja(
                &i::INFORMA,
                "This file is too large to show in full. Counts include all changes.",
            )
            .on_press(|_: &mut App, _: &mut Tx| {}),
        ),
        _ => None,
    }
}

/// Un archivo abierto sin líneas: falta su parche, o no tiene.
fn nota(s: &App, f: usize) -> El {
    let t = s.tema();
    let c = &s.cambios;
    let dice = match c.uno(f).map(|a| a.parche) {
        Some(Parche::Falta | Parche::Pidiendo) => "Loading…",
        Some(Parche::Falla) => "This diff could not be loaded.",
        _ if c.doc.files().get(f).is_some_and(|d| d.binary) => "Binary file",
        _ => return el().w_full(),
    };
    row()
        .w_full()
        .h(28.0)
        .pl(42.0 + 16.0)
        .center_y()
        .role("note")
        .child(
            text(dice)
                .font(xs(400.0))
                .color(t.c.muted_foreground.alpha(0.7)),
        )
}

/// Cada renglón que arma Rune, con lo que T3 hace distinto.
fn fila(s: &App, m: DiffRowMeta, suya: El) -> El {
    let doc = &s.cambios.doc;
    if m.kind == DiffRowKind::FileHeader {
        return suya;
    }
    let mia = match m.kind {
        DiffRowKind::Gap(hueco) => salteadas(s, m.file, hueco),
        // Sin ajustar, los dos lados se corren juntos de costado: eso lo sabe hacer Rune.
        DiffRowKind::Line if doc.mode() == DiffMode::Unified || doc.wrap() => linea(s, m),
        _ => suya,
    };
    let sigue = doc.row_meta(m.index + 1);
    let ultima = sigue.is_none_or(|x| x.kind == DiffRowKind::FileHeader);
    if ultima {
        col().w_full().pb(AIRE).child(mia)
    } else {
        mia
    }
}

/// El ancho de la columna de números de un archivo.
fn margen(s: &App, f: usize) -> f32 {
    let d = s.cambios.doc.files().get(f);
    let cifras = d.map_or(1, |d| d.last_line().max(1).ilog10() + 1);
    ((cifras + 3) as f32 * CIFRA).round()
}

/// Un renglón: uno solo, o el de antes y el de ahora a los lados.
fn linea(s: &App, m: DiffRowMeta) -> El {
    let doc = &s.cambios.doc;
    let en = |lado, n: Option<u32>| n.map(|n| LineRef::new(lado, n));
    let (vieja, nueva) = (en(Side::Old, m.old_line), en(Side::New, m.new_line));
    if doc.mode() == DiffMode::Unified {
        return media(s, m, nueva.or(vieja), true);
    }
    match doc.single_column(m.file) {
        Some(Side::Old) => media(s, m, vieja, true),
        Some(Side::New) => media(s, m, nueva, true),
        None => {
            let una = |lado, en| {
                col()
                    .key(if lado == Side::Old { "antes" } else { "ahora" })
                    .grow(1.0)
                    .flex_basis(0.0)
                    .min_w(0.0)
                    .self_stretch()
                    // Se copia un lado solo: el que está bajo el puntero.
                    .on_hover_change(move |s: &mut App, dentro, _: &mut Tx| {
                        if dentro {
                            s.cambios.lado = lado;
                        }
                    })
                    .child(media(s, m, en, s.cambios.lado == lado).grow(1.0))
            };
            row()
                .w_full()
                .items_stretch()
                .child(una(Side::Old, vieja))
                .child(una(Side::New, nueva))
        }
    }
}

/// La barra de una línea quitada: franjas de dos puntos.
fn rayas(color: rune::Color) -> El {
    canvas_with(move |[ancho, alto], _| {
        let franjas = (0..(alto / 4.0).ceil() as usize).map(|n| n as f32 * 4.0);
        franjas.fold(Shape::new(), |s, y| {
            s.rect([0.0, y, ancho, (alto - y).min(2.0)], color)
        })
    })
}

/// Donde el otro lado no tiene línea: rayado en diagonal, corrido para que siga al de arriba.
fn sin_linea(fila: usize, color: rune::Color) -> El {
    canvas_with(move |[ancho, alto], _| {
        let corre = (fila % 2) as f32 * 4.0;
        let cuantas = ((ancho + alto) / 8.0).ceil() as usize + 1;
        (0..cuantas).fold(Shape::new(), |s, n| {
            let x = n as f32 * 8.0 - alto - corre;
            let camino = Path::new().move_to([x, alto]).line_to([x + alto, 0.0]);
            s.stroke_path(&camino, 1.0, LineCap::Butt, color)
        })
    })
}

fn media(s: &App, m: DiffRowMeta, en: Option<LineRef>, se_elige: bool) -> El {
    let t = s.tema();
    let doc = &s.cambios.doc;
    let ancho = margen(s, m.file);
    let Some(en) = en else {
        return row()
            .w_full()
            .min_h(RENGLON)
            .items_stretch()
            .child(el().w(ancho).shrink_by(0.0).fill(t.cambios.vacio))
            .child(el().grow(1.0).min_w(0.0).ml(2.0).clip_rounded(0.0).child(
                sin_linea(m.index, t.cambios.salteado_pasar).pin(
                    Some(0.0),
                    Some(0.0),
                    Some(0.0),
                    Some(0.0),
                ),
            ));
    };
    let (lado, n) = (en.side, en.line);
    let clave = format!(
        "cambio-{}-{}{n}",
        m.file,
        if lado == Side::Old { "v" } else { "n" }
    );
    let numero_de = format!("{clave}-numero");
    let version = (t.oscuro, doc.rev(), doc.mode(), doc.wrap(), se_elige);
    memo(clave, version, || {
        let k = kit(&t.pal);
        let c = &t.cambios;
        let dice = doc.line_text(m.file, en).unwrap_or("");
        // Las que se abrieron de un hueco no están en el parche, y no cambiaron.
        let suya = doc.files().get(m.file).and_then(|d| {
            let mut todas = d.hunks.iter().flat_map(|h| &h.lines);
            todas.find(|l| match lado {
                Side::Old => l.old == Some(n) && l.kind != LineKind::Added,
                Side::New => l.new == Some(n) && l.kind != LineKind::Removed,
            })
        });
        let tono = match suya.map(|l| l.kind) {
            Some(LineKind::Removed) => Some(&c.menos),
            Some(LineKind::Added) => Some(&c.mas),
            _ => None,
        };
        let sintaxis = t.pal.syntax.syntax(
            SyntaxTheme::from_kit(&k),
            t.c.success_foreground,
            t.c.error_foreground,
        );
        let trozos = doc.line_highlights(m.file, en, dice).runs;
        let trozos = trozos.into_iter().map(|(r, como)| Span {
            color: Some(match como {
                Paint::Kind(k) => sintaxis.color(k),
                Paint::Color(c) => c,
            }),
            ..Span::new(r.start, r.end)
        });
        let cambio = suya.into_iter().flat_map(|l| &l.changes);
        let cambio = cambio.map(|r| Span::new(r.start, r.end)).collect();
        let (_, cambio) = expand_tabs(dice, cambio);
        let palabras = tono.into_iter().flat_map(|x| {
            let una = |p: &Span| {
                TextHighlight::new(p.start as usize..p.end as usize, x.palabra).radius(3.0)
            };
            cambio.iter().map(una).collect::<Vec<_>>()
        });
        let (dice, trozos) = expand_tabs(dice, trozos.collect());
        let codigo = rich(dice, trozos)
            .key("codigo")
            .font(mono())
            .color(t.pal.syntax.parameter)
            .text_highlights(palabras)
            .selectable(se_elige)
            .selection_color(t.c.primary.alpha(0.35));
        let codigo = match doc.wrap() {
            true => codigo.w_full().wrap_anywhere(),
            false => codigo.single_line(),
        };
        let liso = t.c.background;
        let (fondo, al_margen) = tono.map_or((liso, liso), |x| (x.linea, x.margen));
        let columna = |numero: Option<u32>| {
            row()
                .key(match numero {
                    Some(_) => numero_de.clone(),
                    None => "fin".into(),
                })
                .w(ancho)
                .self_stretch()
                .shrink_by(0.0)
                .pr(8.0)
                .justify_end()
                .items_start()
                .fill(al_margen)
                .children(tono.filter(|_| numero.is_some()).map(|x| {
                    let barra = match lado {
                        Side::New => el().fill(x.barra),
                        Side::Old => rayas(x.barra),
                    };
                    barra.pin(Some(0.0), Some(0.0), None, Some(0.0)).w(BARRA)
                }))
                .children(numero.map(|n| {
                    text(n.to_string())
                        .font(mono())
                        .color(tono.map_or(c.numero, |x| x.barra))
                }))
        };
        let entera = |numero: Option<u32>, codigo: El| {
            row()
                .w_full()
                .min_h(RENGLON)
                .items_start()
                .fill(liso)
                .child(match doc.wrap() {
                    true => columna(numero),
                    // Al correr de costado, los números se quedan.
                    false => columna(numero).sticky_left(0.0).paint_order(1),
                })
                .child(
                    row()
                        .key("caja")
                        .grow(1.0)
                        .min_w(0.0)
                        .self_stretch()
                        .ml(2.0)
                        .px(8.0)
                        .fill(fondo)
                        .child(codigo),
                )
        };
        let una = entera(Some(n), codigo);
        if !suya.is_some_and(|l| l.no_newline) {
            return una;
        }
        let fin = text("No newline at end of file")
            .font(mono())
            .color(t.c.foreground.alpha(0.6))
            .single_line();
        col()
            .w_full()
            .child(una.grow(1.0))
            .child(entera(None, fin).key("sin-fin"))
    })
}

/// Las líneas que el parche se saltea, con los botones para verlas.
fn salteadas(s: &App, f: usize, hueco: usize) -> El {
    let t = s.tema();
    let doc = &s.cambios.doc;
    let n = doc.hidden(f, hueco).unwrap_or(0);
    let cambios = &t.cambios;
    let dice = match n {
        1 => "1 unmodified line".to_owned(),
        n => format!("{n} unmodified lines"),
    };
    let ultimo = doc.files().get(f).is_some_and(|d| d.hunks.len() == hueco);
    let abre = s.se_puede_abrir();
    let gris = t.c.foreground.alpha(0.5);
    let ancho = margen(s, f) - AIRE;
    let boton = |clave: &str, dibujo: &'static Icon, como: Expand, alto: f32| {
        el().key(format!("cambio-hueco-{f}-{hueco}-{clave}"))
            .role("button")
            .label(format!("Show {} hidden lines", n.min(100)))
            .w_full()
            .h(alto)
            .center()
            .cursor(Cursor::Pointer)
            .hover_group()
            .hover_fill(cambios.salteado_pasar)
            .on_press(move |s: &mut App, tx: &mut Tx| s.abrir_salteadas(f, hueco, como, tx))
            .child(icon(dibujo, 12.0).color(gris).group_color(t.c.foreground))
    };
    let solo = match (hueco, ultimo) {
        (0, _) => Some((&i::ARRIBA, Expand::Up)),
        (_, true) => Some((&i::ABAJO, Expand::Down)),
        _ if n <= 100 => Some((&i::EXPANDIR, Expand::All)),
        _ => None,
    };
    let columna = col()
        .w(ancho)
        .h_full()
        .shrink_by(0.0)
        .fill(cambios.salteado);
    let columna = match (abre, solo) {
        (false, _) => columna,
        (true, Some((dibujo, como))) => columna.child(boton("uno", dibujo, como, HUECO)),
        (true, None) => columna
            .child(boton("abajo", &i::ABAJO, Expand::Down, HUECO / 2.0))
            .child(boton("arriba", &i::ARRIBA, Expand::Up, HUECO / 2.0)),
    };
    let letrero = row()
        .key(format!("cambio-hueco-{f}-{hueco}-texto"))
        .grow(1.0)
        .h_full()
        .ml(2.0)
        .px(8.0)
        .center_y()
        .fill(cambios.salteado)
        .child(
            text(dice.clone())
                .font(letra(11.0, 16.0, 400.0))
                .color(gris)
                .group_color(if abre { t.c.foreground } else { gris }),
        );
    let letrero = match abre {
        false => letrero,
        true => letrero
            .role("button")
            .label(dice)
            .cursor(Cursor::Pointer)
            .hover_group()
            .hover_fill(cambios.salteado_pasar)
            .on_press(move |s: &mut App, tx: &mut Tx| match solo {
                Some((_, como)) => s.abrir_salteadas(f, hueco, como, tx),
                None => {
                    s.abrir_salteadas(f, hueco, Expand::Down, tx);
                    s.abrir_salteadas(f, hueco, Expand::Up, tx);
                }
            }),
    };
    let fila = row()
        .w_full()
        .h(HUECO)
        .px(AIRE)
        .child(columna.corners([6.0, 0.0, 0.0, 6.0]))
        .child(letrero.corners([0.0, 6.0, 6.0, 0.0]));
    DiffView::<App>::sticky_annotation(&doc.state, fila)
}

// --------------------------------------------------------------------------------- El árbol

fn ancho_del_arbol(s: &App) -> f32 {
    let panel = s.ancho_del_panel();
    let pedido = s.cambios.ajustes.ancho_arbol.unwrap_or(panel * 0.4);
    pedido.clamp(ARBOL, (panel - DIFF).max(ARBOL)).round()
}

fn panel_arbol(s: &App, t: &Tema) -> El {
    let c = &s.cambios;
    let ancho = ancho_del_arbol(s);
    let panel = s.ancho_del_panel();
    let hay_carpetas = c.arbol.iter().any(|h| matches!(h, Hoja::Carpeta(..)));
    let plegar = hay_carpetas.then(|| {
        let abiertas =
            c.plegadas.is_empty() || !c.carpetas().iter().any(|r| c.plegadas.contains(r));
        let (dibujo, dice) = match abiertas {
            true => (&i::JUNTAR, "Collapse all folders"),
            false => (&i::EXPANDIR, "Expand all folders"),
        };
        boton_con(
            "cambios-carpetas",
            icon(dibujo, 14.0).color(t.c.sidebar_icon),
            dice,
            t,
        )
        .size(24.0, 24.0)
        .radius(6.0)
        .on_press(|s: &mut App, _: &mut Tx| s.plegar_carpetas())
    });
    let encabezado = row()
        .w_full()
        .h(28.0)
        .mb(12.0)
        .px(8.0)
        .gap(4.0)
        .center_y()
        .shrink_by(0.0)
        .child(chico("Files", 500.0).color(t.c.foreground).px(4.0))
        .child(spacer())
        .child(
            chico(c.vistos.len().to_string(), 400.0)
                .color(t.c.muted_foreground)
                .key("cambios-cuantos"),
        )
        .children(plegar);
    let tirador = el()
        .key("cambios-ancho-arbol")
        .role("separator")
        .label("Resize Changes files")
        .pin(Some(-4.0), Some(0.0), None, Some(0.0))
        .w(8.0)
        .paint_order(2)
        .cursor(Cursor::ResizeColumn)
        .on_drag(move |s: &mut App, d: &mut rune::Drag, tx: &mut Tx| {
            if d.phase == rune::Phase::Down {
                d.data = ancho;
            }
            tx.instant();
            let nuevo = (d.data - d.dx).clamp(ARBOL, (panel - DIFF).max(ARBOL));
            s.cambios.ajustes.ancho_arbol = Some(nuevo.round());
            s.anotar(tx);
        });
    el().key("cambios-hojas")
        .role("complementary")
        .label("Changes files")
        .w(ancho)
        .h_full()
        .shrink_by(0.0)
        .border_sides([0.0, 0.0, 0.0, 1.0], t.c.border)
        .child(
            col().w_full().h_full().pl(1.0).child(encabezado).child(
                rollo("cambios-hojas-rollo").child(
                    col()
                        .key("cambios-hojas-filas")
                        .role("tree")
                        .w_full()
                        .pb(8.0)
                        .growth(GrowthSpec::default())
                        .virtual_rows(
                            c.arbol.len(),
                            HUECO,
                            |s: &App, n| match s.cambios.arbol.get(n) {
                                Some(Hoja::Carpeta(r, ..)) => format!("hoja-carpeta-{r}").into(),
                                Some(Hoja::Archivo(a, _)) => {
                                    let a = s.cambios.archivos.get(*a);
                                    let ruta = a.map_or("", |a| &*a.stat.path);
                                    format!("hoja-{ruta}").into()
                                }
                                None => "".into(),
                            },
                            hoja,
                        ),
                ),
            ),
        )
        .child(tirador)
}

fn hoja(s: &App, n: usize) -> El {
    let t = s.tema();
    let c = &s.cambios;
    let [agregado, quitado, movido, editado] = t.cambios.arbol;
    let Some(h) = c.arbol.get(n) else {
        return el();
    };
    let caja = |nivel: usize| {
        row()
            .w_full()
            .h(HUECO)
            .pl(15.0 + nivel as f32 * 19.0)
            .pr(16.0)
            .gap(5.0)
            .radius(6.0)
            .center_y()
            .cursor(Cursor::Pointer)
            .hover_fill(t.c.foreground.alpha(0.07))
    };
    let letrero = |dice: &str, color| {
        text(dice.to_owned())
            .font(letra(12.0, 20.0, 400.0))
            .color(color)
            .truncate()
            .shrink()
            .min_w(0.0)
            .help(dice.to_owned())
    };
    let fila = match h {
        Hoja::Carpeta(ruta, dice, nivel) => {
            let abierta = !c.plegadas.contains(ruta);
            let ruta = ruta.clone();
            caja(*nivel)
                .key("hoja")
                .role("treeitem")
                .label(dice.clone())
                .expanded(abierta)
                .on_press(move |s: &mut App, _: &mut Tx| s.plegar_carpeta(&ruta))
                .child(
                    icon(if abierta { &i::ABAJO } else { &i::DERECHA }, 16.0)
                        .color(t.c.muted_foreground)
                        .shrink_by(0.0),
                )
                .child(letrero(dice, t.c.foreground))
                .child(spacer())
                .child(
                    el().size(6.0, 6.0)
                        .radius(3.0)
                        .mr(1.0)
                        .shrink_by(0.0)
                        .fill(editado.alpha(0.5)),
                )
        }
        Hoja::Archivo(a, nivel) => {
            let Some(uno) = c.archivos.get(*a) else {
                return el();
            };
            let nombre = uno.stat.path.rsplit('/').next().unwrap_or_default();
            let (letra_, color) = match uno.cambio() {
                Change::New => ("A", agregado),
                Change::Deleted => ("D", quitado),
                Change::Moved | Change::MovedAndEdited => ("R", movido),
                Change::Edited => ("M", editado),
            };
            let elegida = c.elegido.as_deref() == Some(&*uno.stat.path);
            let a = *a;
            let caja = caja(*nivel)
                .key("hoja")
                .role("treeitem")
                .label(format!("{nombre}, {letra_}"))
                .a11y_selected(elegida)
                .on_press(move |s: &mut App, tx: &mut Tx| s.ir_a_cambio(a, tx));
            let caja = match elegida {
                true => caja.fill(t.c.foreground.alpha(0.12)),
                false => caja,
            };
            caja.child(icon(rune_theme_opencode::file_icons::file(nombre), 16.0).shrink_by(0.0))
                .child(letrero(nombre, color))
                .child(spacer())
                .child(
                    text(letra_)
                        .font(letra(12.0, 16.0, 600.0))
                        .color(color)
                        .shrink_by(0.0),
                )
        }
    };
    el().w_full().h(HUECO).px(8.0).child(fila)
}

// -------------------------------------------------------------------------------- Los menús

struct Opcion {
    clave: String,
    dice: String,
    detalle: Option<String>,
    elegida: bool,
}

fn renglon(o: Opcion, t: &Tema) -> El {
    let c = &t.c;
    let fila = row()
        .key(o.clave)
        .role("menuitem")
        .label(o.dice.clone())
        .a11y_selected(o.elegida)
        .h(28.0)
        .px(8.0)
        .gap(12.0)
        .radius(4.0)
        .center_y()
        .cursor(Cursor::Pointer)
        .hover_fill(c.accent)
        .child(
            text(o.dice)
                .font(sm(400.0))
                .color(c.foreground)
                .truncate()
                .grow(1.0)
                .shrink()
                .min_w(0.0),
        )
        .children(o.detalle.map(|d| {
            chico(d, 400.0)
                .color(c.muted_foreground)
                .font_features([(*b"tnum", 1)])
                .shrink_by(0.0)
        }));
    match o.elegida {
        true => fila.fill(c.foreground.alpha(0.08)),
        false => fila,
    }
}

/// Una lista que crece con lo que tiene y, pasado el tope, se desliza.
fn lista(clave: &'static str, tope: f32) -> El {
    col()
        .key(clave)
        .w_full()
        .max_h(tope)
        .scroll(rune::ScrollSpec::default())
}

fn apagado(dice: String, t: &Tema) -> El {
    row().h(28.0).px(8.0).center_y().child(
        text(dice)
            .font(sm(400.0))
            .color(t.c.muted_foreground)
            .truncate(),
    )
}

fn milis(iso: &str) -> Option<i64> {
    let cuando: jiff::Timestamp = iso.parse().ok()?;
    Some(cuando.as_millisecond())
}

/// La hora del reloj de esta PC.
fn hora(iso: &str) -> String {
    let Ok(cuando) = iso.parse::<jiff::Timestamp>() else {
        return String::new();
    };
    let aca = cuando.to_zoned(jiff::tz::TimeZone::system());
    aca.strftime("%-I:%M %p").to_string()
}

fn menu_de_alcance(s: &App, costado: Option<Costado>, t: &Tema) -> Vec<El> {
    let alcance = s.alcance();
    let turnos = s.turnos_con_cambios();
    let mut v = Vec::new();
    let mut fijo = |clave: &str, dice: &str, que: Alcance| {
        let o = Opcion {
            clave: clave.into(),
            dice: dice.into(),
            detalle: None,
            elegida: alcance == que,
        };
        v.push(
            renglon(o, t)
                .on_hover_change(|s: &mut App, dentro, tx: &mut Tx| {
                    if dentro {
                        s.costado_de_alcance(None, tx);
                    }
                })
                .on_press(move |s: &mut App, tx: &mut Tx| s.elegir_alcance(que.clone(), tx)),
        );
    };
    fijo("alcance-rama", "Changes", Alcance::Rama);
    fijo("alcance-sin-guardar", "Uncommitted", Alcance::SinGuardar);
    if !turnos.is_empty() {
        fijo("alcance-ultimo", "Latest turn", Alcance::UltimoTurno);
    }
    let mut lados = vec![(Costado::Commits, "alcance-commits", "Commits")];
    if !turnos.is_empty() {
        lados.insert(0, (Costado::Turnos, "alcance-turnos", "Turn"));
    }
    for (cual, clave, dice) in lados {
        let o = Opcion {
            clave: clave.into(),
            dice: dice.into(),
            detalle: None,
            elegida: costado == Some(cual),
        };
        v.push(
            renglon(o, t)
                .expanded(costado == Some(cual))
                .on_hover_change(move |s: &mut App, dentro, tx: &mut Tx| {
                    if dentro {
                        s.costado_de_alcance(Some(cual), tx);
                    }
                })
                .on_press(move |s: &mut App, tx: &mut Tx| s.costado_de_alcance(Some(cual), tx))
                // El menú de al lado se apoya acá: su primera opción queda a esta altura.
                .child(
                    el().key(format!("{clave}-borde"))
                        .pin(Some(0.0), Some(-5.0), Some(0.0), None)
                        .h(28.0),
                )
                .child(
                    icon(&i::DERECHA, 16.0)
                        .color(t.c.muted_foreground)
                        .dim(0.8)
                        .mr(-2.0),
                ),
        );
    }
    let hoja = superficie("menu-alcance", "Diff scope", t)
        .min_w(160.0)
        .box_shadow(sombra_de_menu(t))
        .anchored("cambios-alcance", Lado::Bottom, Align::Start, 4.0)
        .children(v);
    let al_lado = costado.map(|cual| match cual {
        Costado::Turnos => {
            let filas = turnos.iter().enumerate().map(|(n, turno)| {
                let que = Alcance::Turno(turno.run.clone());
                let elegida = alcance == que || (n == 0 && alcance == Alcance::UltimoTurno);
                let o = Opcion {
                    clave: format!("alcance-turno-{}", turno.number),
                    dice: format!("Turn {}", turno.number),
                    detalle: Some(hora(&turno.at)),
                    elegida,
                };
                renglon(o, t)
                    .on_press(move |s: &mut App, tx: &mut Tx| s.elegir_alcance(que.clone(), tx))
            });
            superficie("menu-turnos", "Turn", t)
                .min_w(150.0)
                .max_h(320.0)
                .box_shadow(sombra_de_menu(t))
                .anchored("alcance-turnos-borde", Lado::Right, Align::Start, 0.0)
                .child(lista("menu-turnos-rollo", 310.0).children(filas))
        }
        Costado::Commits => superficie("menu-commits", "Commits", t)
            .w(384.0)
            .max_h(320.0)
            .box_shadow(sombra_de_menu(t))
            .anchored("alcance-commits-borde", Lado::Right, Align::Start, 0.0)
            .child(lista("menu-commits-rollo", 310.0).children(commits(s, &alcance, t))),
    });
    std::iter::once(hoja).chain(al_lado).collect()
}

fn commits(s: &App, alcance: &Alcance, t: &Tema) -> Vec<El> {
    let (todos, hay_mas) = match s.commits_de_cambios() {
        None => return vec![apagado("Loading commits...".into(), t)],
        Some(Err(por)) => return vec![apagado(por.clone(), t)],
        Some(Ok((todos, _))) if todos.is_empty() => {
            return vec![apagado("No commits on this branch.".into(), t)];
        }
        Some(Ok(x)) => (&x.0, x.1),
    };
    let ahora = s.ahora_ms();
    let filas = todos.iter().map(|c| {
        let que = Alcance::Commit(c.sha.clone());
        let o = Opcion {
            clave: format!("alcance-commit-{}", c.sha),
            dice: c.subject.clone(),
            detalle: milis(&c.at).map(|m| formato::hace_tanto(ahora, m)),
            elegida: *alcance == que,
        };
        renglon(o, t)
            .help(c.subject.clone())
            .on_press(move |s: &mut App, tx: &mut Tx| s.elegir_alcance(que.clone(), tx))
            .child(
                text(c.sha.chars().take(7).collect::<String>())
                    .font(xs(400.0).mono())
                    .color(t.c.muted_foreground)
                    .shrink_by(0.0),
            )
    });
    let mut v: Vec<El> = filas.collect();
    if hay_mas {
        v.push(apagado(
            format!("Showing latest {} commits", todos.len()),
            t,
        ));
    }
    v
}

/// La llave para usar la versión del servidor de git.
fn remota(b: &Base, usa: bool, t: &Tema) -> El {
    let otra = if usa {
        b.local.clone()
    } else {
        b.remote.clone()
    };
    let redondo = el()
        .size(12.0, 12.0)
        .radius(6.0)
        .fill(match (usa, t.oscuro) {
            (false, true) => t.c.muted_foreground,
            _ => rune::Color::WHITE,
        })
        .pin(Some(if usa { 16.0 } else { 2.0 }), Some(2.0), None, None);
    el().key(format!("base-remota-{}", b.label))
        .role("switch")
        .label(format!("Use remote version of {}", b.label))
        .a11y_selected(usa)
        .size(30.0, 16.0)
        .radius(8.0)
        .shrink_by(0.0)
        .cursor(Cursor::Pointer)
        .fill(if usa { t.c.primary } else { t.c.input })
        .on_press(move |s: &mut App, tx: &mut Tx| s.elegir_base(otra.clone(), tx))
        .child(redondo)
}

fn menu_de_bases(s: &App, t: &Tema) -> El {
    let c = &t.c;
    let elegida = s.base_elegida();
    let busca = &s.cambios.busca;
    let campo = text_input(busca, sm(400.0))
        .key(BUSCAR)
        .label("Search refs")
        .placeholder("Search refs...", c.muted_foreground.alpha(0.72))
        .color(c.foreground)
        .caret(c.foreground, c.primary.alpha(0.35))
        .spellcheck(false)
        .no_focus_ring()
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .on_edit(|s: &mut App| &mut s.cambios.busca)
        .on_input_change(|s: &mut App, tx: &mut Tx| s.escribio_rama(tx))
        .on_input_key(|s: &mut App, ev, tx| crate::cambios::tecla(s, ev, tx));
    let titulo = |dice: &str| {
        text(dice.to_owned())
            .font(letra(10.0, 14.0, 500.0))
            .color(c.muted_foreground)
    };
    let fila = |clave: String, dice: String, si: bool| {
        row()
            .key(clave)
            .role("option")
            .label(dice.clone())
            .a11y_selected(si)
            .w_full()
            .h(28.0)
            .px(8.0)
            .gap(8.0)
            .radius(4.0)
            .center_y()
            .cursor(Cursor::Pointer)
            .hover_fill(c.accent)
            .fill(c.accent.alpha(if si { c.accent.a } else { 0.0 }))
            .child(
                text(dice)
                    .font(sm(400.0))
                    .color(c.foreground)
                    .truncate()
                    .shrink()
                    .min_w(0.0),
            )
            .child(spacer())
    };
    let mut filas = Vec::new();
    if busca.text.trim().is_empty() {
        filas.push(
            fila(
                "base-automatica".into(),
                "Automatic".into(),
                elegida.is_none(),
            )
            .on_press(|s: &mut App, tx: &mut Tx| s.elegir_base(None, tx)),
        );
    }
    for b in s.bases_a_la_vista() {
        let usa_remota = elegida.is_some() && elegida == b.remote.as_deref();
        let si = usa_remota || (elegida.is_some() && elegida == b.local.as_deref());
        let toma = match usa_remota {
            true => b.remote.clone(),
            false => b.local.clone().or_else(|| b.remote.clone()),
        };
        let derecha = match (&b.local, &b.remote) {
            (Some(_), Some(_)) => Some(remota(b, usa_remota, t)),
            (None, Some(_)) => Some(
                el().key(format!("base-solo-remota-{}", b.label))
                    .help("Remote only")
                    .label("Remote only")
                    .shrink_by(0.0)
                    .child(icon(&i::TILDE, 12.0).color(c.muted_foreground)),
            ),
            _ => None,
        };
        filas.push(
            fila(format!("base-{}", b.label), b.label.clone(), si)
                .on_press(move |s: &mut App, tx: &mut Tx| s.elegir_base(toma.clone(), tx))
                .children(derecha),
        );
    }
    if filas.is_empty() && !s.cambios.buscando {
        filas.push(apagado("No matching refs.".into(), t));
    }
    superficie("menu-bases", "Comparison target", t)
        .w(288.0)
        .padding(0.0)
        .box_shadow(sombra_de_menu(t))
        .anchored("cambios-base", Lado::Bottom, Align::Start, 4.0)
        .child(
            row()
                .w_full()
                .h(42.0)
                .px(12.0)
                .gap(8.0)
                .center_y()
                .child(icon(&i::BUSCAR, 16.0).color(c.muted_foreground))
                .child(campo),
        )
        .child(
            el().w_full()
                .px(12.0)
                .child(el().w_full().h(1.0).fill(c.primary)),
        )
        .child(
            row()
                .w_full()
                .pt(8.0)
                .pb(6.0)
                .pl(36.0)
                .pr(12.0)
                .child(titulo("BRANCH"))
                .child(spacer())
                .child(titulo("REMOTE")),
        )
        .child(el().w_full().h(1.0).fill(c.border))
        .child(
            lista("menu-bases-rollo", 256.0)
                .padding(4.0)
                .children(filas),
        )
}

/// El menú abierto, sobre un fondo que lo cierra.
pub fn flotantes(s: &App) -> Vec<El> {
    let t = s.tema();
    let hojas = match s.cambios.menu {
        None => return Vec::new(),
        Some(Menu::Alcance(costado)) => menu_de_alcance(s, costado, t),
        Some(Menu::Base) => vec![menu_de_bases(s, t)],
    };
    vec![
        tapa("menu-cambios-fondo")
            .on_press(|s: &mut App, tx: &mut Tx| s.cerrar_menu_de_cambios(tx))
            .children(hojas),
    ]
}
