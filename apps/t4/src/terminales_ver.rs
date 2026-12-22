//! El cajón de las terminales (`components/ThreadTerminalDrawer.tsx` de T3 Code, MIT).

use opencode_feature_terminal_surface as superficie;
use rune::{Cursor, Cx, El, Icon, ScrollSpec, Tx, col, el, icon, row, text};
use t3_state::sidebar::ThreadKey;

use crate::app::App;
use crate::barra::boton_de_arriba;
use crate::iconos as i;
use crate::tema::{Tema, letra, sm, xs};
use crate::terminales::{Cajon, NO, alto_en, ficha};

/// La lista, cuando hay más de una, y lo que la separa de la terminal.
const LISTA: f32 = 144.0;
const AIRE: f32 = 6.0;

/// El botón del encabezado.
pub fn boton_terminal(s: &App, t: &Tema) -> Option<El> {
    s.hilo_con_terminal()?;
    let abierto = s.cajon_abierto().is_some();
    Some(
        boton_de_arriba("terminal", &i::PANEL_ABAJO, "Toggle terminal drawer", t)
            .help("Toggle terminal drawer (⌘J)")
            .expanded(abierto)
            .fill(t.c.accent.alpha(if abierto { t.c.accent.a } else { 0.0 }))
            .on_press(|s: &mut App, tx: &mut Tx| s.alternar_terminal(tx)),
    )
}

/// El botón de un bloque de código, igual a los que ya tiene al lado.
pub fn correr(p: &opencode_ui::palette::Pal, comando: String) -> El {
    let dice = "Run in terminal";
    el().key("correr")
        .role("button")
        .label(dice)
        .help(dice)
        .help_above()
        .size(24.0, 24.0)
        .center()
        .radius(6.0)
        .hover(p.hover)
        .press(p.pressed)
        .on_press(move |s: &mut App, tx: &mut Tx| s.correr_en_terminal(&comando, tx))
        .child(icon(&i::CORRER, 14.0).color(p.icon_muted))
}

type Hace = fn(&mut App, &mut Tx);

fn acciones() -> [(&'static str, &'static Icon, &'static str, Hace); 3] {
    [
        ("terminal-nueva", &i::MAS, "New Terminal (⌘N)", |s, tx| {
            s.nueva_terminal(tx);
        }),
        (
            "terminal-cerrar",
            &i::BORRAR,
            "Close Terminal (⌘W)",
            |s, tx| s.pedir_cerrar_terminal(None, tx),
        ),
        (
            "terminal-esconder",
            &i::CERRAR,
            "Hide Terminal (⌘J)",
            App::alternar_terminal,
        ),
    ]
}

fn accion(
    (clave, dibujo, dice, hace): (&'static str, &'static Icon, &'static str, Hace),
    t: &Tema,
) -> El {
    el().key(clave)
        .role("button")
        .label(dice)
        .help(dice)
        .padding(4.0)
        .center()
        .cursor(Cursor::Pointer)
        .hover_fill(t.c.accent)
        .on_press(move |s: &mut App, tx: &mut Tx| hace(s, tx))
        .child(icon(dibujo, 13.0).color(t.c.foreground.alpha(0.9)))
}

/// Los botones, flotando en la esquina de la única terminal que hay.
fn botonera(t: &Tema) -> El {
    let borde = t.c.border.alpha(t.c.border.a * 0.8);
    let mut l = row()
        .key("terminal-botones")
        .pin(None, Some(8.0), Some(8.0), None)
        .paint_order(2)
        .center_y()
        .radius(6.0)
        .clip_soft(0.0)
        .fill(t.c.background)
        .border(1.0, borde);
    for (n, a) in acciones().into_iter().enumerate() {
        if n > 0 {
            l = l.child(el().w(1.0).h(16.0).fill(borde));
        }
        l = l.child(accion(a, t));
    }
    l
}

fn fila(s: &App, key: &ThreadKey, id: &str, activa: bool, t: &Tema) -> El {
    let c = &t.c;
    let nombre = s.nombre_de_terminal(key, id);
    let color = if activa {
        c.foreground
    } else {
        c.muted_foreground
    };
    let (esta, cierra) = (id.to_owned(), id.to_owned());
    // Al pasar por encima, la cruz ocupa el lugar del ícono.
    let cruz = el()
        .key(format!("cerrar-terminal-{id}"))
        .role("button")
        .label(format!("Close {nombre}"))
        .pin(Some(-2.0), Some(-2.0), None, None)
        .size(16.0, 16.0)
        .radius(4.0)
        .center()
        .fill(c.background)
        .group_opacity(0.0, 1.0)
        .on_press(move |s: &mut App, tx: &mut Tx| s.pedir_cerrar_terminal(Some(cierra.clone()), tx))
        .child(icon(&i::CERRAR, 12.0).color(c.muted_foreground));
    row()
        .key(format!("terminal-{id}"))
        .role("tab")
        .label(nombre.clone())
        .a11y_selected(activa)
        .w_full()
        .h(24.0)
        .pl(6.0)
        .pr(8.0)
        .gap(4.0)
        .radius(6.0)
        .center_y()
        .hover_group()
        .cursor(Cursor::Pointer)
        .fill(c.accent.alpha(if activa { c.accent.a } else { 0.0 }))
        .hover_fill(c.accent.alpha(c.accent.a * if activa { 1.0 } else { 0.6 }))
        .on_press(move |s: &mut App, tx: &mut Tx| s.elegir_terminal(&esta, tx))
        .child(
            el().size(12.0, 12.0)
                .shrink_by(0.0)
                .child(icon(&i::TERMINAL, 12.0).color(color))
                .child(cruz),
        )
        .child(
            text(nombre)
                .font(xs(400.0))
                .color(color)
                .truncate()
                .shrink()
                .min_w(0.0),
        )
}

/// El encabezado de cada grupo. Sin paneles, un grupo es una terminal.
fn grupo(id: &str, activa: bool, t: &Tema) -> El {
    let c = &t.c;
    let color = if activa {
        c.foreground
    } else {
        c.muted_foreground
    };
    let id = id.to_owned();
    row()
        .key(format!("terminal-grupo-{id}"))
        .role("button")
        .label("Single 1")
        .w_full()
        .h(22.0)
        .px(6.0)
        .gap(4.0)
        .radius(4.0)
        .center_y()
        .cursor(Cursor::Pointer)
        .fill(c.accent.alpha(if activa { c.accent.a * 0.5 } else { 0.0 }))
        .hover_fill(c.accent.alpha(c.accent.a * if activa { 0.5 } else { 0.4 }))
        .on_press(move |s: &mut App, tx: &mut Tx| s.elegir_terminal(&id, tx))
        .child(icon(&i::CUADRADO, 12.0).color(color))
        .child(
            text("Single")
                .font(letra(11.0, 16.0, 400.0))
                .color(color)
                .grow(1.0),
        )
        .child(
            text("1")
                .font(letra(10.0, 14.0, 400.0))
                .color(c.muted_foreground.alpha(c.muted_foreground.a * 0.7)),
        )
}

/// La lista de la derecha: los botones arriba y una fila por terminal.
fn lista(s: &App, key: &ThreadKey, cajon: &Cajon, t: &Tema) -> El {
    let borde = t.c.border.alpha(t.c.border.a * 0.7);
    let mut arriba = row().w_full().h(22.0).justify_end();
    for (n, a) in acciones().into_iter().enumerate() {
        if n > 0 {
            arriba = arriba.child(el().w(1.0).h(22.0).fill(borde));
        }
        arriba = arriba.child(accion(a, t).h(22.0));
    }
    let mut filas = col()
        .key("terminal-filas")
        .role("tablist")
        .w_full()
        .grow(1.0)
        .shrink()
        .min_h(0.0)
        .padding(4.0)
        .scroll(ScrollSpec::default());
    for id in &cajon.ids {
        let activa = cajon.activa.as_ref() == Some(id);
        filas = filas.child(
            col()
                .w_full()
                .pb(2.0)
                .child(grupo(id, activa, t))
                .child(fila(s, key, id, activa, t)),
        );
    }
    col()
        .key("terminal-lista")
        .w(LISTA)
        .shrink_by(0.0)
        .h_full()
        .border(1.0, borde)
        .fill(t.c.muted.alpha(t.c.muted.a * 0.1))
        .child(arriba)
        .child(el().w_full().h(1.0).fill(borde))
        .child(filas)
}

/// El de las pestañas y el de las teclas, en una pantalla angosta.
const RENGLON: f32 = 38.0;

/// Las terminales una al lado de la otra, y los botones.
fn pestanas(s: &App, key: &ThreadKey, cajon: &Cajon, t: &Tema) -> El {
    let filas = cajon.ids.iter().map(|id| {
        let activa = cajon.activa.as_ref() == Some(id);
        el().w(112.0)
            .shrink_by(0.0)
            .child(fila(s, key, id, activa, t))
    });
    row()
        .key("terminal-pestanas")
        .w_full()
        .h(RENGLON)
        .px(6.0)
        .gap(4.0)
        .center_y()
        .child(
            row()
                .key("terminal-pestanas-rollo")
                .role("tablist")
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .gap(4.0)
                .scroll_x()
                .children(filas),
        )
        .children(acciones().into_iter().map(|a| accion(a, t).padding(8.0)))
}

/// Las que un teclado de celular no trae.
fn teclas(t: &Tema) -> El {
    let c = &t.c;
    let una = |(dice, manda): (&'static str, &'static [u8])| {
        el().key(format!("tecla-{dice}"))
            .role("button")
            .label(dice)
            .grow(1.0)
            .h(30.0)
            .radius(6.0)
            .center()
            .fill(c.accent)
            .cursor(Cursor::Pointer)
            .preserve_focus_on_press(true)
            .on_press(move |s: &mut App, _: &mut Tx| s.escribir_en_la_terminal(manda))
            .child(text(dice).font(xs(500.0)).color(c.foreground))
    };
    let todas: [(&'static str, &'static [u8]); 7] = [
        ("esc", b"\x1b"),
        ("tab", b"\t"),
        ("^C", b"\x03"),
        ("↑", b"\x1b[A"),
        ("↓", b"\x1b[B"),
        ("←", b"\x1b[D"),
        ("→", b"\x1b[C"),
    ];
    row()
        .key("terminal-teclas")
        .w_full()
        .h(RENGLON)
        .px(6.0)
        .gap(4.0)
        .center_y()
        .children(todas.map(una))
}

/// Debajo del chat, si está abierto.
pub fn cajon(s: &App, t: &Tema) -> Option<El> {
    let (key, cajon) = s.cajon_abierto()?;
    let c = &t.c;
    let ventana = s.alto.get();
    let (alto, angosta) = (s.alto_del_cajon(), s.angosta());
    let varias = cajon.ids.len() > 1 && !angosta;
    let renglones = if angosta { 2.0 * RENGLON } else { 0.0 };
    let ancho = s.ancho_chat() - if varias { LISTA + AIRE } else { 0.0 };
    s.term.superficie.painted_dark.set(Some(t.oscuro));
    let id = cajon.activa.clone().unwrap_or_default();
    let ficha = ficha(&(key.clone(), id));
    let grupo = superficie::workspace_key("fixture", &key.thread);
    let pantalla = if s.trabaja_en().carpeta.is_empty() {
        col()
            .grow(1.0)
            .w_full()
            .h_full()
            .center()
            .child(text("Loading…").font(sm(400.0)).color(c.muted_foreground))
    } else {
        superficie::grid::render_terminal_pane(
            s,
            &t.pal,
            &grupo,
            Some(&ficha),
            (ancho, alto - 1.0 - renglones),
            s.escala.get(),
            !s.term.escribe_en_otro,
            true,
        )
    };
    let tirador = el()
        .key("terminal-alto")
        .role("separator")
        .label("Resize terminal drawer")
        .pin(Some(0.0), Some(0.0), Some(0.0), None)
        .h(6.0)
        .paint_order(3)
        .cursor(Cursor::ResizeRow)
        .on_drag(move |s: &mut App, d: &mut rune::Drag, tx: &mut Tx| {
            if d.phase == rune::Phase::Down {
                d.data = alto;
            }
            tx.instant();
            s.term.alto = alto_en(d.data - d.dy, ventana);
            s.anotar(tx);
        });
    let cuerpo = row()
        .w_full()
        .grow(1.0)
        .shrink()
        .min_h(0.0)
        .gap(AIRE)
        .child(
            el().key("terminal-pantalla")
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .h_full()
                .child(pantalla)
                .children((!varias && !angosta).then(|| botonera(t))),
        )
        .children(varias.then(|| lista(s, key, cajon, t)));
    Some(
        col()
            .key("terminal-cajon")
            .role("complementary")
            .label("Terminal")
            .w_full()
            .h(alto)
            .shrink_by(0.0)
            .fill(c.background)
            .child(el().w_full().h(1.0).fill(c.foreground.alpha(0.17)))
            .children(angosta.then(|| pestanas(s, key, cajon, t)))
            .child(cuerpo)
            .children(angosta.then(|| teclas(t)))
            .children((!angosta).then_some(tirador)),
    )
}

/// Las preguntas: cerrar una, o pegar algo que correría solo.
pub fn flotantes(s: &App, cx: &Cx<App>) -> Vec<El> {
    let t = s.tema();
    let mut v = superficie::paste::dialog(s, &t.pal, cx);
    v.extend(superficie::osc8::dialog(s, &t.pal, cx));
    if let Some((key, id)) = &s.term.cerrar {
        v.push(crate::borrar::confirmacion(
            [
                "cerrar-terminal-velo",
                "cerrar-terminal-dialogo",
                NO,
                "cerrar-terminal-si",
            ],
            format!("Close terminal \"{}\"?", s.nombre_de_terminal(key, id)),
            "This stops the running process and clears its history.".into(),
            App::responder_cerrar_terminal,
            t,
        ));
    }
    v
}
