//! Cómo se ven las ramas: las que faltan unir, el dibujo de la historia y el commit tocado.

use rune::{
    Color, Cursor, El, GrowthSpec, LineCap, Path, ScrollSpec, Shape, Tx, canvas, col, el, icon,
    row, spacer, text,
};
use t3_state::sidebar::{Link as Pr, Row};

use crate::app::App;
use crate::barra::{abrir_url, boton, color_pr};
use crate::formato;
use crate::git::{Commit, Falla, Parte, Rama, Repo, Trazo};
use crate::iconos as i;
use crate::panel::rollo;
use crate::ramas::{ALTO, Fila, Lugar, unido};
use crate::tema::{Tema, letra};

/// Un punto menos que en el resto: son muchas filas en poco lugar.
fn sm(peso: f32) -> rune::TextStyle {
    letra(13.0, 18.0, peso)
}

fn xs(peso: f32) -> rune::TextStyle {
    letra(11.0, 15.0, peso)
}

fn chico(texto: impl Into<String>, peso: f32) -> El {
    text(texto.into()).font(xs(peso)).pb(1.0)
}

/// Lo que ocupa cada línea del dibujo.
const PASO: f32 = 14.0;
/// Más líneas que estas a la vez no dejarían lugar para el texto.
const LINEAS: usize = 14;
/// Los archivos de un commit que se nombran.
const ARCHIVOS: usize = 200;

fn aviso(titulo: &str, dice: String, t: &Tema) -> El {
    col().key("ramas-aviso").grow(1.0).w_full().center().child(
        col()
            .w(300.0)
            .gap(4.0)
            .center()
            .child(text(titulo).font(sm(500.0)).color(t.c.foreground))
            .child(
                text(dice)
                    .font(xs(400.0))
                    .color(t.c.muted_foreground)
                    .wrap(),
            ),
    )
}

pub fn vista(s: &App) -> El {
    let t = s.tema();
    let r = &s.ramas;
    if let Lugar::Lejos(pc) = &r.lugar {
        return aviso(
            "Not on this computer",
            format!(
                "This project lives on {pc}. Branches only work for projects on this computer."
            ),
            t,
        );
    }
    match (&r.falla, &r.repo) {
        (Some(Falla::NoEsRepo), _) => aviso(
            "No git here",
            "This project's folder is not a git repository.".into(),
            t,
        ),
        (Some(Falla::Otra(e)), _) => aviso("Could not read the branches", e.clone(), t),
        (None, Some(repo)) if repo.commits.is_empty() => aviso(
            "No commits yet",
            "The first commit will show up here.".into(),
            t,
        ),
        (None, Some(repo)) => col()
            .key("ramas")
            .grow(1.0)
            .shrink()
            .min_h(0.0)
            .w_full()
            .child(
                rollo("ramas-rollo").child(
                    col()
                        .key("ramas-filas")
                        .w_full()
                        .pb(8.0)
                        .growth(GrowthSpec::default())
                        .virtual_rows(
                            r.filas.len(),
                            ALTO,
                            |s: &App, n| {
                                s.ramas.filas.get(n).map_or("".into(), |f| f.clave().into())
                            },
                            fila,
                        )
                        .virtual_row_heights(|s: &App, n| {
                            s.ramas.filas.get(n).map_or(0.0, Fila::alto)
                        })
                        .virtual_row_heights_version(r.version),
                ),
            )
            .children(elegido(s, repo, t)),
        (None, None) => el().key("ramas-esperando").grow(1.0),
    }
}

fn fila(s: &App, n: usize) -> El {
    let t = s.tema();
    let (Some(f), Some(repo)) = (s.ramas.filas.get(n), &s.ramas.repo) else {
        return el();
    };
    let caja = el().w_full().h(f.alto()).px(8.0);
    let boton = |dice: String| {
        row()
            .key(f.clave())
            .role("button")
            .label(dice.clone())
            .w_full()
            .h_full()
            .px(8.0)
            .radius(6.0)
            .center_y()
            .cursor(Cursor::Pointer)
            .hover_fill(t.c.accent)
            .child(chico(dice, 400.0).color(t.c.muted_foreground))
    };
    caja.child(match f {
        Fila::Titulo(dice) => row().w_full().h_full().px(8.0).pt(8.0).center_y().child(
            chico(dice.clone(), 500.0)
                .color(t.c.muted_foreground)
                .truncate(),
        ),
        Fila::Nota(dice) => row()
            .w_full()
            .h_full()
            .px(8.0)
            .center_y()
            .child(chico(dice.clone(), 400.0).color(t.c.muted_foreground)),
        Fila::Todas(total) => boton(match s.ramas.todas {
            true => "Show less".into(),
            false => format!("Show all {total}"),
        })
        .on_press(|s: &mut App, tx: &mut Tx| s.todas_las_ramas(tx)),
        Fila::Mas => boton("Show older commits".into())
            .on_press(|s: &mut App, tx: &mut Tx| s.mas_historia(tx)),
        Fila::Rama(r, hilo, pr) => una_rama(s, repo, r, hilo.as_deref(), pr.as_ref(), t),
        Fila::Commit(n, _) => match (repo.commits.get(*n), repo.trazos.get(*n)) {
            (Some(c), Some(d)) => un_commit(s, repo, c, d, t),
            _ => el(),
        },
    })
}

/// Como las horas de la barra, pero la historia llega más atrás.
fn edad(ahora: i64, cuando: i64) -> String {
    match (ahora - cuando) / 86_400_000 {
        ..60 => formato::hace(ahora, cuando),
        d @ 60..365 => format!("{}mo", d / 30),
        d => format!("{}y", d / 365),
    }
}

/// El color de la línea donde está un commit, si ya se trajo.
fn color_de(repo: &Repo, punta: &str, t: &Tema) -> Color {
    let n = repo.commits.iter().position(|c| c.id == punta);
    n.and_then(|n| repo.trazos.get(n))
        .map_or(t.c.muted_foreground, |d| t.linea(d.color))
}

fn boton_pr(clave: String, pr: &Pr, t: &Tema) -> El {
    let (dibujo, color) = color_pr(&pr.state, t);
    let url = pr.url.clone();
    row()
        .key(clave)
        .role("button")
        .label(format!(
            "Pull request {} ({}): {}",
            pr.label, pr.state, pr.title
        ))
        .help(format!("{} ({}): {}", pr.label, pr.state, pr.title))
        .h(20.0)
        .px(4.0)
        .gap(3.0)
        .radius(4.0)
        .center_y()
        .shrink_by(0.0)
        .cursor(Cursor::Pointer)
        .hover_fill(t.c.accent)
        .on_press(move |_: &mut App, tx: &mut Tx| abrir_url(&url, tx))
        .child(icon(dibujo, 12.0).color(color))
        .child(chico(pr.label.clone(), 400.0).color(color))
}

fn una_rama(s: &App, repo: &Repo, r: &Rama, hilo: Option<&Row>, pr: Option<&Pr>, t: &Tema) -> El {
    let c = &t.c;
    let punta = r.punta.clone();
    let principal = repo.principal.as_deref().unwrap_or("the main branch");
    let commits = |n: u32| if n == 1 { "commit" } else { "commits" };
    let cuenta = match (unido(pr), r.cuenta) {
        (true, _) => chico("PR merged", 400.0).color(t.violeta),
        (_, None) => el(),
        (_, Some((mas, menos))) => row()
            .gap(6.0)
            .help(format!(
                "{mas} {} not in {principal}, {menos} behind it",
                commits(mas)
            ))
            .child(chico(format!("+{mas}"), 500.0).color(c.success_foreground))
            .children(
                (menos > 0).then(|| chico(format!("−{menos}"), 400.0).color(c.muted_foreground)),
            ),
    };
    let arriba = row()
        .w_full()
        .h(20.0)
        .gap(8.0)
        .center_y()
        .child(
            el().size(8.0, 8.0)
                .radius(4.0)
                .shrink_by(0.0)
                .fill(color_de(repo, &r.punta, t)),
        )
        .child(
            text(r.nombre.clone())
                .font(sm(if r.actual { 600.0 } else { 400.0 }))
                .color(c.foreground)
                .truncate()
                .shrink()
                .min_w(0.0),
        )
        .child(spacer())
        .children(pr.map(|p| boton_pr(format!("rama-pr-{}", r.nombre), p, t)))
        .child(cuenta.shrink_by(0.0))
        .child(
            // La hora termina siempre en el mismo borde, y las cuentas quedan alineadas.
            row()
                .w(28.0)
                .shrink_by(0.0)
                .child(spacer())
                .child(chico(edad(s.ahora_ms(), r.cuando), 400.0).color(c.muted_foreground)),
        );
    let abajo = hilo.map(|h| {
        let key = h.key.clone();
        let aca = s.activo.as_ref() == Some(&key);
        let linea = row().h(16.0).max_w_full().center_y().radius(4.0);
        let dice = chico(h.title.clone(), 400.0)
            .color(c.muted_foreground)
            .truncate();
        row().w_full().pl(16.0).child(match aca {
            true => linea.child(chico("This thread", 400.0).color(c.muted_foreground)),
            false => linea
                .key(format!("rama-hilo-{}", r.nombre))
                .role("button")
                .label(format!("Open thread {}", h.title))
                .cursor(Cursor::Pointer)
                .hover_fill(c.accent)
                .shrink()
                .min_w(0.0)
                .on_press(move |s: &mut App, tx: &mut Tx| {
                    s.abrir(&key, tx);
                    s.abrir_ramas(tx);
                })
                .child(dice),
        })
    });
    col()
        .key(format!("rama-{}", r.nombre))
        .role("button")
        .label(format!("{}, not merged", r.nombre))
        .w_full()
        .h_full()
        .px(8.0)
        .justify_center()
        .radius(6.0)
        .cursor(Cursor::Pointer)
        .hover_fill(c.accent)
        .on_press(move |s: &mut App, tx: &mut Tx| s.ir_a_rama(&punta, tx))
        .child(arriba)
        .children(abajo)
}

/// Las líneas que pasan por un commit y su punto.
fn dibujo(d: &Trazo, union: bool, actual: bool, t: &Tema) -> (f32, Shape) {
    let x = |n: usize| n.min(LINEAS) as f32 * PASO + PASO / 2.0;
    let medio = ALTO / 2.0;
    let mut s = Shape::new();
    let mut ultima = d.columna;
    // El punto va encima, y su línea encima de las demás.
    let mut tramos: Vec<_> = d.tramos.iter().collect();
    tramos.sort_by_key(|p| p.color == d.color);
    for p in tramos {
        ultima = ultima.max(p.de).max(p.a);
        let (de, a) = (x(p.de), x(p.a));
        let color = t.linea(p.color);
        let camino = match p.parte {
            Parte::Entera => Path::new().move_to([de, 0.0]).line_to([a, ALTO]),
            Parte::Llega if p.de == p.a => Path::new().move_to([de, 0.0]).line_to([a, medio]),
            Parte::Sale if p.de == p.a => Path::new().move_to([de, medio]).line_to([a, ALTO]),
            Parte::Llega => Path::new().move_to([de, 0.0]).cubic_to(
                [de, medio * 0.7],
                [de + (a - de) * 0.4, medio],
                [a, medio],
            ),
            Parte::Sale => Path::new().move_to([de, medio]).cubic_to(
                [a - (a - de) * 0.4, medio],
                [a, ALTO - medio * 0.7],
                [a, ALTO],
            ),
        };
        s = s.stroke_path(&camino, 1.75, LineCap::Butt, color);
    }
    let punto = |s: Shape, r: f32, color: Color| {
        let lado = [x(d.columna) - r, medio - r, r * 2.0, r * 2.0];
        s.rounded_rect(lado, r, color)
    };
    let color = t.linea(d.color);
    s = punto(s, if actual { 7.0 } else { 5.5 }, t.c.background);
    s = punto(s, if actual { 5.5 } else { 4.0 }, color);
    if union || actual {
        s = punto(s, if actual { 3.0 } else { 2.25 }, t.c.background);
    }
    ((ultima.min(LINEAS) + 1) as f32 * PASO, s)
}

fn etiqueta(r: &Rama, color: Color, t: &Tema) -> El {
    row()
        .h(18.0)
        .px(6.0)
        .max_w(170.0)
        .radius(4.0)
        .center_y()
        .shrink_by(0.0)
        .fill(color.alpha(if r.actual { 0.28 } else { 0.14 }))
        .help(match (r.actual, &r.carpeta) {
            (true, _) => format!("{} (this thread's branch)", r.nombre),
            (_, Some(c)) => format!("{} (open in {c})", r.nombre),
            _ => r.nombre.clone(),
        })
        .child(
            chico(r.nombre.clone(), if r.actual { 600.0 } else { 500.0 })
                .color(if t.oscuro { color } else { t.c.foreground })
                .truncate(),
        )
}

fn un_commit(s: &App, repo: &Repo, c: &Commit, d: &Trazo, t: &Tema) -> El {
    let ramas: Vec<&Rama> = repo.ramas.iter().filter(|r| r.punta == c.id).collect();
    let actual = ramas.iter().any(|r| r.actual);
    let (ancho, figura) = dibujo(d, c.padres.len() > 1, actual, t);
    let color = t.linea(d.color);
    let elegido = s.ramas.elegido.as_ref() == Some(&c.id);
    let id = c.id.clone();
    let sobran = ramas.len().saturating_sub(2);
    row()
        .key(format!("commit-{}", c.id))
        .role("button")
        .label(c.asunto.clone())
        .a11y_selected(elegido)
        .w_full()
        .h_full()
        .pl(4.0)
        .pr(8.0)
        .gap(6.0)
        .center_y()
        .radius(6.0)
        .cursor(Cursor::Pointer)
        .fill(t.c.accent.alpha(if elegido { t.c.accent.a } else { 0.0 }))
        .hover_fill(t.c.accent)
        .on_press(move |s: &mut App, _: &mut Tx| s.elegir_commit(&id))
        .child(canvas(figura).size(ancho, ALTO).shrink_by(0.0))
        .children(ramas.iter().take(2).map(|r| etiqueta(r, color, t)))
        .children((sobran > 0).then(|| {
            let otras: Vec<_> = ramas[2..].iter().map(|r| &*r.nombre).collect();
            chico(format!("+{sobran}"), 500.0)
                .color(color)
                .help(otras.join("\n"))
                .shrink_by(0.0)
        }))
        .child(
            text(c.asunto.clone())
                .font(letra_del_asunto())
                .color(if c.padres.len() > 1 {
                    t.c.muted_foreground
                } else {
                    t.c.foreground
                })
                .truncate()
                .shrink()
                .min_w(0.0),
        )
        .child(spacer())
        .child(
            chico(edad(s.ahora_ms(), c.cuando), 400.0)
                .color(t.c.muted_foreground)
                .shrink_by(0.0),
        )
}

fn letra_del_asunto() -> rune::TextStyle {
    letra(12.0, 17.0, 400.0)
}

/// Lo que se sabe del commit tocado, abajo de todo.
fn elegido(s: &App, repo: &Repo, t: &Tema) -> Option<El> {
    let id = s.ramas.elegido.as_ref()?;
    let c = repo.commits.iter().find(|c| c.id == *id)?;
    let gris = t.c.muted_foreground;
    let corto = c.id.get(..8).unwrap_or(&c.id).to_owned();
    let entero = c.id.clone();
    let cuando = match &*edad(s.ahora_ms(), c.cuando) {
        "now" => "just now".to_owned(),
        h => format!("{h} ago"),
    };
    let cabeza = row()
        .w_full()
        .gap(8.0)
        .items_start()
        .child(
            text(c.asunto.clone())
                .font(sm(500.0))
                .color(t.c.foreground)
                .wrap()
                .shrink()
                .min_w(0.0)
                .grow(1.0),
        )
        .child(
            boton("cerrar-commit", &i::CERRAR, "Close commit", t)
                .size(20.0, 20.0)
                .shrink_by(0.0)
                .on_press(|s: &mut App, _: &mut Tx| s.ramas.elegido = None),
        );
    let datos = row()
        .w_full()
        .gap(6.0)
        .center_y()
        .child(
            chico(format!("{} · {cuando}", c.autor), 400.0)
                .color(gris)
                .truncate()
                .shrink()
                .min_w(0.0),
        )
        .child(
            row()
                .key("copiar-commit")
                .role("button")
                .label("Copy commit id")
                .help("Copy commit id")
                .h(20.0)
                .px(4.0)
                .gap(4.0)
                .radius(4.0)
                .center_y()
                .shrink_by(0.0)
                .cursor(Cursor::Pointer)
                .hover_fill(t.c.accent)
                .on_press(move |_: &mut App, tx: &mut Tx| tx.copy(entero.clone()))
                .child(text(corto).font(xs(400.0).mono()).color(gris))
                .child(icon(&i::COPIAR, 11.0).color(gris)),
        );
    let dice = |d: String| chico(d, 400.0).color(gris);
    let archivos = match &s.ramas.cambios {
        None => vec![],
        Some(Err(_)) => vec![dice("Could not read the files.".into())],
        Some(Ok(v)) if v.is_empty() => vec![dice("No files changed.".into())],
        Some(Ok(v)) => {
            let uno =
                |a: &crate::git::Cambio| {
                    let fila = row().w_full().h(20.0).gap(8.0).center_y().child(
                        text(a.ruta.clone())
                            .font(xs(400.0).mono())
                            .color(t.c.foreground)
                            .elide_head()
                            .shrink()
                            .min_w(0.0),
                    );
                    let fila = fila.child(spacer());
                    match a.lineas {
                        None => fila.child(dice("binary".into())),
                        Some((mas, menos)) => fila
                            .children((mas > 0).then(|| {
                                chico(format!("+{mas}"), 400.0).color(t.c.success_foreground)
                            }))
                            .children((menos > 0).then(|| {
                                chico(format!("−{menos}"), 400.0).color(t.c.error_foreground)
                            })),
                    }
                };
            let sobran = v.len().saturating_sub(ARCHIVOS);
            let mut todos: Vec<El> = v.iter().take(ARCHIVOS).map(uno).collect();
            if sobran > 0 {
                todos.push(dice(format!("and {sobran} more")));
            }
            todos
        }
    };
    // Una caja que crece con lo que tiene hasta su tope, y ahí rueda.
    Some(
        el().key("commit-elegido")
            .role("region")
            .label("Commit")
            .w_full()
            .shrink_by(0.0)
            .border_sides([1.0, 0.0, 0.0, 0.0], t.c.border)
            .child(
                col()
                    .key(format!("commit-rollo-{id}"))
                    .w_full()
                    .max_h(260.0)
                    .scroll(ScrollSpec::default())
                    .child(
                        col()
                            .w_full()
                            .shrink_by(0.0)
                            .px(16.0)
                            .py(12.0)
                            .gap(4.0)
                            .child(cabeza)
                            .child(datos)
                            .children(archivos),
                    ),
            ),
    )
}
