//! La versión nueva: el botón al final del pie de la barra (`SidebarUpdatePill.tsx` y
//! `DesktopUpdateStatusIcon.tsx` de T3 Code, MIT) y la fila de Settings (`AboutVersionSection`).

use rune::{Cursor, El, LineCap, Path, Shape, Tx, canvas_with, el, icon, row, text};

use crate::actualizar::{Cambio, Paso};
use crate::app::App;
use crate::iconos as i;
use crate::tema::{Tema, sm};

/// Un botón de los de Settings, que se puede apagar.
fn de_ajustes(clave: &'static str, dice: &'static str, apagado: bool, t: &Tema) -> El {
    let c = &t.c;
    let b = row()
        .key(clave)
        .role("button")
        .label(dice)
        .h(28.0)
        .px(10.0)
        .radius(8.0)
        .center()
        .fill(match t.oscuro {
            true => c.input.alpha(c.input.a * 0.32),
            false => c.background,
        })
        .border(1.0, c.input)
        .child(text(dice).font(sm(500.0)).color(c.foreground));
    match apagado {
        true => b.disabled(true).opacity(0.64),
        false => crate::ajustes_ver::con_teclado(b, t)
            .cursor(Cursor::Pointer)
            .hover_fill(c.accent),
    }
}

pub fn boton(s: &App, t: &Tema) -> El {
    let a = &s.actualizar;
    let dice = match &a.paso {
        Paso::Hay(_) => "Download",
        Paso::Lista(..) => "Install",
        Paso::Buscando => "Checking\u{2026}",
        Paso::Bajando(..) => "Downloading\u{2026}",
        Paso::AlDia => "Up to Date",
        Paso::Nada => "Check for Updates",
    };
    let ocupado = matches!(a.paso, Paso::Buscando | Paso::Bajando(..));
    de_ajustes("ajuste-version", dice, ocupado || !a.puede(), t)
        .on_press(|s: &mut App, tx: &mut Tx| s.seguir_actualizando(tx))
}

/// Donde se baja la app, y con qué licencias está hecha.
pub fn sitio(t: &Tema) -> El {
    de_ajustes("ajuste-sitio", "Open website", false, t).on_press(|_: &mut App, tx: &mut Tx| {
        let _ = tx.open_url("https://tomaszbk.github.io/t4-code/");
    })
}

/// Lo que dice debajo de la versión.
pub fn detalle(s: &App) -> String {
    let a = &s.actualizar;
    match &a.paso {
        _ if !a.puede() => "Automatic updates are not available in this build.".into(),
        Paso::Nada | Paso::Buscando | Paso::AlDia => match &a.falla {
            Some(por) => format!("Could not check for updates. {por}"),
            None => "Current version of the application.".into(),
        },
        _ => match &a.falla {
            Some(por) => format!("{} {por}", a.dice()),
            None => a.dice(),
        },
    }
}

/// La versión guardada y el botón para volver a ella.
pub fn volver(s: &App, t: &Tema) -> Option<(String, El)> {
    let a = &s.actualizar;
    let anterior = a.anterior.filter(|_| a.puede())?;
    let mas_nueva = crate::VERSION.parse().is_ok_and(|v| anterior > v);
    let dice = if mas_nueva { "Use this one" } else { "Go back" };
    let b = de_ajustes("ajuste-version-anterior", dice, false, t)
        .on_press(|s: &mut App, tx: &mut Tx| s.cambiar_version(Cambio::Anterior, tx));
    Some((anterior.to_string(), b))
}

/// Qué trae la que se ofrece.
pub fn cambios(s: &App) -> &[String] {
    match &s.actualizar.paso {
        Paso::Hay(r) | Paso::Bajando(r, _) | Paso::Lista(r, _) => &r.notes,
        _ => &[],
    }
}

/// Un arco que arranca arriba y sigue las agujas del reloj, de 0 a 1.
fn arco(hasta: f32, color: rune::Color) -> impl Fn(Shape) -> Shape {
    let en = |x: f32| {
        let (seno, coseno) = (x * std::f32::consts::TAU).sin_cos();
        [16.0 + 14.0 * seno, 16.0 - 14.0 * coseno]
    };
    let pasos = (hasta.clamp(0.0, 1.0) * 64.0).ceil() as usize;
    let camino = (1..=pasos).fold(Path::new().move_to(en(0.0)), |c, n| {
        c.line_to(en((n as f32 / 64.0).min(hasta)))
    });
    move |s| match pasos {
        0 => s,
        _ => s.stroke_path(&camino, 1.5, LineCap::Round, color),
    }
}

/// Al final del pie, solo si hay una versión nueva.
pub fn en_la_barra(s: &App, t: &Tema) -> Option<El> {
    let b = el_boton(s, t)?;
    // Sin un puntero que se pose encima, el dibujo solo no alcanza: se escribe qué es.
    let dice = match s.actualizar.paso {
        _ if !s.angosta() => "",
        Paso::Bajando(..) => "Downloading\u{2026}",
        Paso::Lista(..) => "Install update",
        _ => "Update T4",
    };
    let b = match dice {
        "" => b,
        dice => row()
            .key("version-nueva-dice")
            .gap(8.0)
            .center_y()
            .child(
                text(dice)
                    .font(sm(500.0))
                    .color(t.c.sidebar_foreground)
                    .on_press(|s: &mut App, tx: &mut Tx| s.seguir_actualizando(tx)),
            )
            .child(b),
    };
    Some(row().key("pie-final").grow(1.0).justify_end().child(b))
}

fn el_boton(s: &App, t: &Tema) -> Option<El> {
    let a = &s.actualizar;
    a.se_ofrece()?;
    let c = &t.c;
    let color = c.sidebar_foreground;
    let dice = a.dice();
    let b = el()
        .key("version-nueva")
        .role("button")
        .label(dice.clone())
        .help(dice)
        .size(32.0, 32.0)
        .shrink_by(0.0)
        .radius(16.0)
        .center()
        .fill(c.muted);
    // Lo que va encima de la esquina del dibujo. Con clave: si no, una marca se estira hasta volverse
    // la del paso que sigue, y se ve un cuadrado.
    let marca = |clave: &'static str, lado: f32, x: f32, y: f32| {
        el().key(clave)
            .size(lado, lado)
            .radius(lado / 2.0)
            .fill(color)
            .pin(Some(x), Some(y), None, None)
    };
    let b = match &a.paso {
        Paso::Bajando(_, va) => {
            let (fondo, lleno) = (arco(1.0, color.alpha(0.22)), arco(*va, color));
            return Some(
                b.disabled(true)
                    .child(icon(&i::BAJAR, 16.0).color(color))
                    .child(
                        canvas_with(move |_, _| lleno(fondo(Shape::new())))
                            .key("version-aro")
                            .size(32.0, 32.0)
                            .pin(Some(0.0), Some(0.0), None, None),
                    ),
            );
        }
        Paso::Lista(..) => b.child(icon(&i::RECARGAR, 16.0).color(color)).child(
            marca("version-lista", 10.0, 18.0, 18.0)
                .center()
                .child(icon(&i::TILDE_GRUESA, 8.0).color(c.background)),
        ),
        _ => {
            b.child(icon(&i::BAJAR, 16.0).color(color))
                .child(marca("version-hay", 6.0, 20.0, 6.0))
        }
    };
    Some(
        b.cursor(Cursor::Pointer)
            .hover_fill(c.row_hover)
            .on_press(|s: &mut App, tx: &mut Tx| s.seguir_actualizando(tx)),
    )
}
