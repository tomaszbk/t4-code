//! Los botones de un bloque de código con un comando, y lo que escribe, debajo.

use std::time::Duration;

use rune::{Color, Cursor, El, Icon, ScrollSpec, Span, Tx, col, el, icon, rich, row, spacer, text};
use session_view::palette::Pal;

use crate::app::App;
use crate::correr::{self, Dibujo, Estado, Renglones, bloque as numero, mostrado};
use crate::iconos as i;
use crate::tema::{Tema, letra};

/// Lo más alto que se ve de lo que escribe: el resto se desplaza.
const ALTO: f32 = 288.0;

type Hace = Box<dyn Fn(&mut App, &mut Tx)>;

fn boton(p: &Pal, clave: &'static str, dibujo: &'static Icon, dice: String, hace: Hace) -> El {
    el().key(clave)
        .role("button")
        .label(dice.clone())
        .help(dice)
        .help_above()
        .size(24.0, 24.0)
        .center()
        .radius(6.0)
        .hover(p.hover)
        .press(p.pressed)
        .on_press(move |s: &mut App, tx: &mut Tx| hace(s, tx))
        .child(icon(dibujo, 14.0).color(p.icon_muted))
}

/// Correr en esta PC lleva el nombre escrito: con dos triángulos no se sabría cuál es cuál.
fn en_esta_pc(p: &Pal, hace: Hace) -> El {
    row()
        .key("correr-aca")
        .role("button")
        .label("Run on this PC")
        .help("Run on this PC")
        .help_above()
        .h(24.0)
        .pl(6.0)
        .pr(8.0)
        .gap(4.0)
        .center_y()
        .radius(6.0)
        .hover(p.hover)
        .press(p.pressed)
        .on_press(move |s: &mut App, tx: &mut Tx| hace(s, tx))
        .child(icon(&i::CORRER, 14.0).color(p.icon_muted))
        .child(
            text("this PC")
                .font(letra(11.0, 16.0, 500.0))
                .color(p.muted),
        )
}

/// Lo que se agrega a un bloque: los botones, y lo que va debajo del código.
pub fn en_el_bloque(
    p: &Pal,
    nombre: &str,
    lenguaje: Option<&str>,
    codigo: &str,
) -> (Vec<El>, Option<El>) {
    let Some(comando) = correr::comando_de(lenguaje, codigo) else {
        return (Vec::new(), None);
    };
    let b = numero(nombre);
    correr::anotar_comando(b, &comando);
    mostrado(|m| {
        let suya = m.corridas.get(&b);
        let abajo = suya.map(|d| salida(p, b, d));
        if suya.is_some_and(|d| d.estado == Estado::Corriendo) {
            let frena: Hace = Box::new(move |s, _| s.frenar(b));
            return (
                vec![boton(p, "frenar", &i::CUADRADO, "Stop".into(), frena)],
                abajo,
            );
        }
        let mut botones = Vec::new();
        if let Some(donde) = &m.alla {
            let que = comando.clone();
            let corre: Hace = Box::new(move |s, _| s.correr_alla(b, &que));
            let dice = match donde.as_str() {
                "" => "Run".to_owned(),
                _ if !m.aca => "Run".to_owned(),
                otra => format!("Run on {otra}"),
            };
            botones.push(boton(p, "correr", &i::CORRER, dice, corre));
            if m.aca {
                let que = comando.clone();
                botones.push(en_esta_pc(p, Box::new(move |s, _| s.correr_aca(b, &que))));
            }
        }
        (botones, abajo)
    })
}

fn duracion(d: Duration) -> String {
    match d.as_secs() {
        0 => format!("{} ms", d.as_millis()),
        s @ 1..60 => format!("{s}s"),
        s => format!("{}m {}s", s / 60, s % 60),
    }
}

/// Qué pasó, y de qué color.
fn dicho(d: &Dibujo, p: &Pal) -> (String, Color) {
    let en = d.tardo.map(|t| format!(" · {}", duracion(t)));
    let en = en.unwrap_or_default();
    match &d.estado {
        Estado::Corriendo => ("Running".into(), p.interactive),
        Estado::Termino(Some(0)) => (format!("Done{en}"), p.success),
        Estado::Termino(None) => (format!("Finished{en}"), p.faint),
        Estado::Termino(Some(n)) => (format!("Exit code {n}{en}"), p.danger),
        Estado::Frenado => (format!("Stopped{en}"), p.faint),
        Estado::Falla(por) => (por.clone(), p.danger),
    }
}

fn salida(p: &Pal, b: u64, d: &Dibujo) -> El {
    let (dice, color) = dicho(d, p);
    let letrita = |que: String, color| {
        text(que)
            .font(letra(11.0, 16.0, 500.0))
            .color(color)
            .truncate()
            .shrink()
            .min_w(0.0)
    };
    let corre = d.estado == Estado::Corriendo;
    let copiar = (!d.renglones.texto.is_empty()).then(|| {
        let todo = d.renglones.texto.clone();
        let hace: Hace = Box::new(move |_, tx| tx.copy(todo.clone()));
        boton(p, "copiar-salida", &i::COPIAR, "Copy output".into(), hace)
    });
    let traer = (corre && d.en_el_servidor).then(|| {
        let hace: Hace = Box::new(move |s, tx| s.corrida_a_la_terminal(b, tx));
        boton(
            p,
            "corrida-a-terminal",
            &i::TERMINAL,
            "Open in terminal".into(),
            hace,
        )
    });
    let sacar = (!corre).then(|| {
        let hace: Hace = Box::new(move |s, _| s.olvidar_corrida(b));
        boton(p, "sacar-salida", &i::CERRAR, "Dismiss output".into(), hace)
    });
    let arriba = row()
        .key("salida-estado")
        .role("status")
        .label(dice.clone())
        .w_full()
        .h(32.0)
        .pl(12.0)
        .pr(6.0)
        .gap(6.0)
        .center_y()
        .child(el().size(6.0, 6.0).radius(3.0).shrink_by(0.0).fill(color))
        .child(letrita(dice, p.muted))
        .children(
            d.donde
                .clone()
                .map(|en| letrita(format!("· {en}"), p.faint)),
        )
        .child(spacer())
        .children(copiar)
        .children(traer)
        .children(sacar);
    col()
        .key("salida")
        .w_full()
        .child(el().w_full().h(1.0).fill(p.border_muted))
        .child(arriba)
        .children((!d.renglones.texto.is_empty()).then(|| texto(p, &d.renglones)))
}

fn texto(p: &Pal, r: &Renglones) -> El {
    let colores = r.colores.iter().map(|(d, c)| Span {
        color: Some(Color::srgb_u8(c.r, c.g, c.b)),
        ..Span::new(d.start, d.end)
    });
    let dice = rich(r.texto.clone(), colores.collect())
        .key("salida-texto")
        .font(letra(12.0, 18.0, 400.0).mono())
        .color(p.text)
        .w_full()
        .wrap_anywhere()
        .selectable(true)
        .selection_color(p.selection);
    col()
        .key("salida-rollo")
        .w_full()
        .max_h(ALTO)
        .scroll(ScrollSpec::stick_bottom())
        .child(col().w_full().px(12.0).pb(10.0).child(dice))
}

/// Lo que corre en el hilo, en sus detalles.
pub fn en_los_detalles(s: &App, t: &Tema) -> Vec<El> {
    let Some(key) = &s.activo else {
        return Vec::new();
    };
    let c = &t.c;
    let una = |(b, corrida): (u64, &correr::Corrida)| {
        let comando = match corrida.comando.as_str() {
            "" => mostrado(|m| m.comandos.get(&b).cloned()).unwrap_or_else(|| "Command".into()),
            suyo => suyo.to_owned(),
        };
        let ayuda = match &corrida.donde {
            Some(en) => format!("{comando}\n{en}"),
            None => comando.clone(),
        };
        let frenar = el()
            .key(format!("frenar-{b:x}"))
            .role("button")
            .label(format!("Stop {comando}"))
            .help("Stop")
            .size(24.0, 24.0)
            .shrink_by(0.0)
            .center()
            .radius(6.0)
            .cursor(Cursor::Pointer)
            .hover_fill(c.accent)
            .on_press(move |s: &mut App, _: &mut Tx| s.frenar(b))
            .child(icon(&i::CUADRADO, 14.0).color(c.muted_foreground));
        row()
            .key(format!("corre-{b:x}"))
            .w_full()
            .h(32.0)
            .pl(11.0)
            .pr(7.0)
            .gap(10.0)
            .center_y()
            .child(
                el().size(16.0, 16.0)
                    .center()
                    .shrink_by(0.0)
                    .child(icon(&i::TERMINAL, 16.0).color(c.muted_foreground)),
            )
            .child(
                text(comando)
                    .font(letra(12.0, 20.0, 400.0).mono())
                    .color(c.foreground.alpha(0.8))
                    .truncate()
                    .grow(1.0)
                    .shrink()
                    .min_w(0.0)
                    .help(ayuda),
            )
            .child(frenar)
    };
    s.corre.corriendo(key).map(una).collect()
}
