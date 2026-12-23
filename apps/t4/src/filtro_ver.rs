//! El botón del filtro y su menú (`SidebarProjectScopeMenu.tsx` y `ui/combobox.tsx` de T3 Code, MIT).

use rune::{Align, Color, Cursor, El, ScrollSpec, Side, Tx, col, el, icon, row, text, text_input};

use crate::app::App;
use crate::barra::{boton_con, insignia};
use crate::barra_acciones_ver::{sombra_de_menu, superficie, tapa};
use crate::filtro::{BUSCAR, Proyecto, Renglon};
use crate::iconos as i;
use crate::tema::{Tema, letra, sm, xs};

const ANCHO: f32 = 288.0;
/// `max-h-[23rem]`, y el borde.
const ALTO: f32 = 370.0;

fn icono(s: &App, p: &Proyecto, tam: f32, t: &Tema) -> El {
    match p.de.first() {
        Some((entorno, id)) => s.icono_de(entorno, id, &p.nombre, tam, t),
        None => insignia(&p.nombre, tam, t),
    }
}

pub fn boton_filtro(s: &App, t: &Tema) -> El {
    let puestos: Vec<_> = s.filtro.puestos().collect();
    let nombres: Vec<_> = puestos.iter().map(|p| &*p.nombre).collect();
    let dice = match nombres.is_empty() {
        true => "Projects".to_owned(),
        false => format!("Projects: {}", nombres.join(", ")),
    };
    let icono = |p: &Proyecto, tam| icono(s, p, tam, t);
    let adentro = match &puestos[..] {
        [] => icon(&i::FILTRAR, 16.0).color(t.c.sidebar_icon),
        [uno] => icono(uno, 16.0),
        [uno, dos, ..] => row()
            .center_y()
            .child(icono(uno, 14.0))
            // El segundo tapa el borde del primero, con un anillo del color de la barra.
            .child(
                el().padding(2.0)
                    .ml(-6.0)
                    .mr(-2.0)
                    .radius(5.5)
                    .fill(t.barra)
                    .child(icono(dos, 14.0)),
            ),
    };
    let abierto = s.filtro.abierto.is_some();
    let b = boton_con("filtrar", adentro, dice, t)
        .expanded(abierto)
        .on_press(|s: &mut App, tx: &mut Tx| s.abrir_filtro(tx));
    let b = b.on_hover_change(|s: &mut App, si: bool, _: &mut Tx| s.puntero_en_filtro(si));
    let b = if s.filtro.callada { b.help("") } else { b };
    if abierto { b.fill(t.c.accent) } else { b }
}

fn renglon(s: &App, n: usize, r: Renglon, mirado: bool, t: &Tema) -> El {
    let c = &t.c;
    let ninguno = s.filtro.puestos().next().is_none();
    let (dibujo, dice, puesto) = match r {
        Renglon::Sumar => (
            icon(&i::CARPETA_NUEVA, 16.0).color(c.muted_foreground),
            "Add project",
            false,
        ),
        Renglon::Todos => (
            icon(&i::CARPETA, 16.0).color(c.muted_foreground),
            "All projects",
            ninguno,
        ),
        Renglon::Uno(p) => (
            icono(s, p, 16.0, t),
            &*p.nombre,
            s.filtro.elegidos.contains(&p.clave),
        ),
    };
    // 12 de disco y 2 de anillo.
    let marca = puesto.then(|| {
        el().pin(None, None, Some(-6.0), Some(-6.0))
            .w(16.0)
            .h(16.0)
            .radius(8.0)
            .center()
            .fill(c.card)
            .child(
                el().w(12.0)
                    .h(12.0)
                    .radius(6.0)
                    .center()
                    .fill(c.primary)
                    .child(icon(&i::TILDE_GRUESA, 8.0).color(Color::WHITE)),
            )
    });
    let fila = row()
        .key(format!("filtro-{n}"))
        .role("option")
        .label(dice.to_owned())
        .a11y_selected(puesto)
        .w_full()
        .h(32.0)
        .px(8.0)
        .gap(8.0)
        .radius(4.0)
        .center_y()
        .cursor(Cursor::Pointer)
        .preserve_focus_on_press(true)
        .on_hover_change(move |s: &mut App, si: bool, _: &mut Tx| {
            if let Some(a) = &mut s.filtro.abierto
                && si
            {
                a.mirado = n;
            }
        })
        .on_press(move |s: &mut App, tx: &mut Tx| s.elegir_en_filtro(n, tx.mods().shift, tx))
        .child(el().w(16.0).h(16.0).child(dibujo).children(marca))
        .child(
            text(dice.to_owned())
                .font(sm(400.0))
                .color(c.foreground)
                .truncate()
                .shrink()
                .min_w(0.0),
        );
    match mirado {
        true => fila.fill(c.foreground.alpha(0.09)),
        false => fila,
    }
}

pub fn flotante(s: &App) -> Option<El> {
    let a = s.filtro.abierto.as_ref()?;
    let t = s.tema();
    let c = &t.c;
    let todos = s.filtro.renglones();
    let buscar = el().w_full().px(12.0).pt(9.0).pb(1.0).child(
        row()
            .w_full()
            .h(33.0)
            .pb(7.0)
            .gap(4.0)
            .center_y()
            .cursor(Cursor::Text)
            .on_press(|_: &mut App, tx: &mut Tx| tx.focus(BUSCAR, false))
            .child(icon(&i::BUSCAR, 16.0).color(c.muted_foreground.alpha(0.55)))
            .child(
                text_input(&a.buscar, letra(14.0, 20.0, 400.0))
                    .key(BUSCAR)
                    .label("Search projects")
                    .placeholder("Search projects...", c.muted_foreground.alpha(0.72))
                    .color(c.foreground)
                    .caret(c.foreground, c.primary.alpha(0.35))
                    .no_focus_ring()
                    .grow(1.0)
                    .shrink()
                    .min_w(0.0)
                    .on_edit_opt(|s: &mut App| s.filtro.abierto.as_mut().map(|a| &mut a.buscar))
                    .on_input_change(|s: &mut App, _: &mut Tx| s.escribio_en_filtro())
                    .on_input_key(|s: &mut App, ev, tx| s.tecla_en_filtro(ev, tx)),
            )
            .child(
                el().pin(Some(0.0), None, Some(0.0), Some(0.0))
                    .h(1.0)
                    .fill(c.primary),
            ),
    );
    let filas = todos.iter().enumerate();
    let filas = filas.map(|(n, r)| renglon(s, n, *r, n == a.mirado, t));
    let vacia = todos.is_empty().then(|| {
        el().w_full().padding(8.0).center().child(
            text("No matching projects.")
                .key("filtro-nada")
                .font(sm(400.0))
                .color(c.muted_foreground),
        )
    });
    let hoja = superficie("filtro", "Projects", t)
        .role("dialog")
        .w(ANCHO)
        .padding(1.0)
        .max_h(ALTO)
        .box_shadow(sombra_de_menu(t))
        .child(buscar)
        .children(vacia)
        .children((!todos.is_empty()).then(|| {
            col()
                .key("filtro-lista")
                .role("listbox")
                .label("Projects")
                .w_full()
                .shrink()
                .min_h(0.0)
                .padding(4.0)
                .scroll(ScrollSpec::default())
                .children(filas)
        }))
        // Un clic en el menú no es un clic afuera.
        .on_press(|_: &mut App, tx: &mut Tx| tx.focus(BUSCAR, false))
        .anchored("filtrar", Side::Bottom, Align::Start, 4.0);
    Some(
        tapa("filtro-fondo")
            .on_press(|s: &mut App, tx: &mut Tx| s.cerrar_filtro(tx))
            .child(hoja)
            .on_escape(|s: &mut App, tx: &mut Tx| s.cerrar_filtro(tx))
            .modal_trap(),
    )
}

/// Lo que se ve arriba si el filtro no deja ningún hilo sin cerrar.
pub fn nada(s: &App, t: &Tema) -> El {
    let c = &t.c;
    col()
        .w_full()
        .items_center()
        .gap(8.0)
        .px(8.0)
        // Chromium la apoya más arriba que Rune.
        .pt(21.5)
        .child(
            text(s.filtro_vacio())
                .key("filtro-vacio")
                .font(xs(400.0))
                .color(c.muted_foreground.alpha(0.6))
                .wrap()
                .align(Align::Center),
        )
        .child(
            el().key("filtro-todos")
                .role("button")
                .label("Show all projects")
                .px(11.0)
                .py(5.0)
                .radius(6.0)
                .border(1.0, c.sidebar_border)
                .cursor(Cursor::Pointer)
                .hover_fill(c.row_hover)
                .on_press(|s: &mut App, tx: &mut Tx| s.filtrar(Vec::new(), tx))
                .child(
                    text("Show all projects")
                        .font(letra(11.0, 16.0, 500.0))
                        .color(c.sidebar_muted),
                ),
        )
}
