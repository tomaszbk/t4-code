//! Las tarjetas que aparecen al dejar el puntero: los PR e issues de un hilo, y los equipos
//! conectados. Comportamiento y medidas de `ThreadStatusIndicators.tsx` de T3 Code (MIT).

use std::time::Duration;

use rune::{Align, Color, Cursor, El, Icon, ScrollSpec, Side, Tx, col, el, icon, row, spacer};
use t3_state::sidebar::{Connection, Link, Row, ThreadKey};

use crate::app::App;
use crate::barra::{Cifras, abrir_url, clave, color_pr};
use crate::barra_acciones_ver::sombra_de_menu;
use crate::iconos as i;
use crate::tema::{Tema, chico, xs};

/// `LINKED_ITEMS_PREVIEW_LIMIT`.
const POCOS: usize = 8;
const ENTRA: Duration = Duration::from_millis(120);
/// Lo que se tarda en ir de lo señalado a la tarjeta.
const SALE: Duration = Duration::from_millis(140);
pub const EQUIPOS: &str = "abrir-devices";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Clase {
    Pr,
    Issue,
}

/// Dónde está la insignia: su tarjeta sale para el otro lado.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lugar {
    Barra,
    Arriba,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Que {
    Enlaces(ThreadKey, Clase, Lugar),
    Equipos,
}

impl Que {
    /// La clave de lo que se señala.
    pub fn ancla(&self) -> String {
        match self {
            Que::Enlaces(k, clase, lugar) => {
                let clase = match clase {
                    Clase::Pr => "prs",
                    Clase::Issue => "issues",
                };
                let lugar = match lugar {
                    Lugar::Barra => "barra",
                    Lugar::Arriba => "arriba",
                };
                format!("{clase}-{lugar}-{}", clave(k))
            }
            Que::Equipos => EQUIPOS.into(),
        }
    }
}

struct Globo {
    que: Que,
    /// Los que no entraban de entrada.
    todos: bool,
    /// Se abrió con un clic: se queda hasta que se toca afuera.
    fijo: bool,
}

#[derive(Default)]
pub struct Globos {
    abierto: Option<Globo>,
    sobre_ancla: bool,
    sobre_globo: bool,
}

impl App {
    pub fn sobre_ancla(&mut self, que: &Que, entra: bool) {
        let g = &mut self.globos;
        let suyo = g.abierto.as_ref().is_some_and(|a| a.que == *que);
        if entra {
            g.sobre_ancla = true;
            if !suyo && !g.abierto.as_ref().is_some_and(|a| a.fijo) {
                self.abrir_globo(que.clone(), false);
            }
        } else if suyo {
            g.sobre_ancla = false;
            self.soltar_globo();
        }
    }

    fn sobre_la_tarjeta(&mut self, entra: bool) {
        self.globos.sobre_globo = entra;
        self.soltar_globo();
    }

    fn soltar_globo(&mut self) {
        let g = &self.globos;
        let fijo = g.abierto.as_ref().is_some_and(|a| a.fijo);
        if !fijo && !g.sobre_ancla && !g.sobre_globo {
            self.cerrar_globo();
        }
    }

    fn abrir_globo(&mut self, que: Que, fijo: bool) {
        self.globos.sobre_globo = false;
        self.globos.abierto = Some(Globo {
            que,
            todos: false,
            fijo,
        });
    }

    pub fn cerrar_globo(&mut self) {
        self.globos = Globos::default();
    }
}

/// Atento al puntero. Un dedo no se queda encima de nada: en el celular se abre tocando.
pub fn con_globo(e: El, que: Que) -> El {
    if !crate::TECLAS {
        return e;
    }
    e.on_hover_change(move |s: &mut App, si, _: &mut Tx| s.sobre_ancla(&que, si))
        .hover_delays(ENTRA, SALE)
}

fn abierto(e: &Link) -> bool {
    !matches!(e.state.as_str(), "merged" | "closed")
}

/// Los abiertos primero: `openFirstPullRequestListLines`.
fn en_orden(todos: &[Link]) -> impl Iterator<Item = &Link> {
    let si = todos.iter().filter(|e| abierto(e));
    si.chain(todos.iter().filter(|e| !abierto(e)))
}

/// El estado que los resume: `computeThreadPullRequestBadge`.
fn resumen(todos: &[Link]) -> &'static str {
    let son = |que: &str| todos.iter().all(|e| e.state == que);
    match () {
        _ if son("draft") => "draft",
        _ if todos.iter().any(abierto) => "open",
        _ if son("merged") => "merged",
        _ => "closed",
    }
}

fn dibujo(clase: Clase, estado: &str, t: &Tema) -> (&'static Icon, Color) {
    match (clase, estado) {
        (Clase::Pr, _) => color_pr(estado, t),
        (Clase::Issue, "closed") => (&i::ISSUE_CERRADO, t.violeta),
        (Clase::Issue, "open") => (&i::ISSUE, t.c.success_foreground),
        (Clase::Issue, _) => (&i::ISSUE, t.c.muted_foreground),
    }
}

fn los_de(r: &Row, clase: Clase) -> &[Link] {
    match clase {
        Clase::Pr => &r.pull_requests,
        Clase::Issue => &r.issues,
    }
}

/// Una insignia por clase: el número si hay uno, cuántos son si hay más. Con `gris`, todas de ese color.
pub fn insignias(r: &Row, lugar: Lugar, gris: Option<Color>, t: &Tema) -> Vec<El> {
    [Clase::Pr, Clase::Issue]
        .into_iter()
        .filter_map(|clase| {
            let todos = los_de(r, clase);
            let primero = todos.first()?;
            let que = Que::Enlaces(r.key.clone(), clase, lugar);
            let estado = match todos {
                [uno] => &uno.state,
                _ => resumen(todos),
            };
            let (dibujo, suyo) = dibujo(clase, estado, t);
            let color = gris.unwrap_or(suyo);
            let nombre = match clase {
                Clase::Pr => "pull requests",
                Clase::Issue => "issues",
            };
            let base = row()
                .key(que.ancla())
                .center_y()
                .gap(3.0)
                .cursor(Cursor::Pointer)
                .child(icon(dibujo, 12.0).color(color));
            let e = if todos.len() == 1 {
                let url = primero.url.clone();
                base.role("link")
                    .label(format!("Open {} in the browser", primero.label))
                    .on_press(move |s: &mut App, tx: &mut Tx| {
                        s.cerrar_globo();
                        abrir_url(&url, tx);
                    })
                    .child(chico(primero.label.trim_start_matches('#'), 400.0).color(color))
            } else {
                let suyo = que.clone();
                base.role("button")
                    .label(format!("{} linked {nombre}", todos.len()))
                    .on_press(move |s: &mut App, _: &mut Tx| s.abrir_globo(suyo.clone(), true))
                    .child(chico(format!("+{}", todos.len()), 400.0).color(color))
            };
            Some(con_globo(e.cifras(), que))
        })
        .collect()
}

fn renglon(n: usize, e: &Link, clase: Clase, t: &Tema) -> El {
    let c = &t.c;
    let (dibujo, color) = dibujo(clase, &e.state, t);
    let url = e.url.clone();
    row()
        .key(format!("globo-enlace-{n}"))
        .role("link")
        .label(format!("Open {} in the browser", e.label))
        .w_full()
        .h(24.0)
        .px(4.0)
        .gap(8.0)
        .radius(4.0)
        .center_y()
        .cursor(Cursor::Pointer)
        .hover_fill(c.accent)
        .on_press(move |s: &mut App, tx: &mut Tx| {
            s.cerrar_globo();
            abrir_url(&url, tx);
        })
        .child(icon(dibujo, 12.0).color(color))
        .child(
            rune::text(e.label.clone())
                .font(xs(400.0).mono())
                .color(c.foreground),
        )
        .child(
            rune::text(crate::formato::una_linea(&e.title))
                .font(xs(400.0))
                .color(c.foreground.alpha(0.75))
                .truncate()
                .shrink()
                .min_w(0.0),
        )
}

fn enlaces(todos: &[Link], clase: Clase, enteros: bool, t: &Tema) -> El {
    let c = &t.c;
    let cuantos = if enteros { todos.len() } else { POCOS };
    let faltan = todos.len().saturating_sub(cuantos);
    let lista = col().key("globo-lista").w_full().gap(4.0).children(
        (0..)
            .zip(en_orden(todos).take(cuantos))
            .map(|(n, e)| renglon(n, e, clase, t)),
    );
    let mas = (faltan > 0).then(|| {
        row()
            .key("globo-mas")
            .role("button")
            .label(format!("Show {faltan} more"))
            .w_full()
            .h(24.0)
            .mt(4.0)
            .px(4.0)
            .radius(4.0)
            .center_y()
            .cursor(Cursor::Pointer)
            .hover_fill(c.accent)
            .on_press(|s: &mut App, tx: &mut Tx| {
                tx.instant();
                if let Some(g) = &mut s.globos.abierto {
                    g.todos = true;
                }
            })
            .child(chico(format!("+{faltan} more"), 500.0).color(c.muted_foreground))
    });
    col()
        .w(320.0)
        .max_h(360.0)
        .padding(4.0)
        .child(
            col()
                .key("globo-rollo")
                .w_full()
                .shrink()
                .min_h(0.0)
                .scroll(ScrollSpec::default())
                .child(lista),
        )
        .children(mas)
}

fn equipos(s: &App, t: &Tema) -> El {
    let c = &t.c;
    let uno = |e: &t3_state::sidebar::Environment| {
        let (color, dice) = match &e.link {
            Connection::Online => (c.success_foreground, "Connected"),
            Connection::Connecting => (c.info_foreground, "Connecting"),
            Connection::Reconnecting => (c.warning_foreground, "Reconnecting"),
            Connection::Cached => (c.muted_foreground, "Saved copy"),
            Connection::Offline(_) => (c.error_foreground, "Offline"),
        };
        let fila = row()
            .key(format!("equipo-{}", e.id))
            .w_full()
            .h(24.0)
            .gap(8.0)
            .center_y()
            .child(el().size(6.0, 6.0).radius(3.0).fill(color))
            .child(
                chico(e.name.clone(), 400.0)
                    .color(c.foreground)
                    .truncate()
                    .shrink()
                    .min_w(0.0),
            )
            .child(spacer())
            .child(chico(dice, 400.0).color(c.muted_foreground));
        match &e.link {
            Connection::Offline(por) => fila.help(por.clone()),
            _ => fila,
        }
    };
    col()
        .w(248.0)
        .px(12.0)
        .py(8.0)
        .child(chico("Devices", 500.0).color(c.muted_foreground).mb(2.0))
        .children(s.barra.lado.environments.iter().map(uno))
}

pub fn flotante(s: &App) -> Option<El> {
    let g = s.globos.abierto.as_ref()?;
    let t = s.tema();
    let (adentro, lado, alineado, aire) = match &g.que {
        Que::Enlaces(k, clase, lugar) => {
            let todos = los_de(s.barra.fila_de(k)?, *clase);
            if todos.is_empty() {
                return None;
            }
            let (lado, alineado) = match lugar {
                Lugar::Barra => (Side::Right, Align::Start),
                Lugar::Arriba => (Side::Bottom, Align::Start),
            };
            (enlaces(todos, *clase, g.todos, t), lado, alineado, 6.0)
        }
        Que::Equipos => (equipos(s, t), Side::Top, Align::Start, 6.0),
    };
    let tarjeta = adentro
        .key("globo")
        .role("tooltip")
        .radius(8.0)
        .fill(t.c.card)
        .border(1.0, t.c.border)
        .box_shadow(sombra_de_menu(t))
        .on_hover_change(|s: &mut App, si, _: &mut Tx| s.sobre_la_tarjeta(si))
        .hover_delays(Duration::ZERO, SALE)
        // Para que un clic adentro no llegue a lo que hay atrás.
        .on_press(|_: &mut App, _: &mut Tx| {})
        .anchored_fit(g.que.ancla(), lado, alineado, aire);
    Some(match g.fijo {
        true => tarjeta.modal_tx(true, |s: &mut App, _: &mut Tx| s.cerrar_globo()),
        false => tarjeta,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn con(estados: &[&str]) -> Vec<Link> {
        let uno = |(n, e): (usize, &&str)| Link {
            number: n as u64,
            label: format!("#{n}"),
            url: String::new(),
            title: String::new(),
            state: (*e).into(),
        };
        estados.iter().enumerate().map(uno).collect()
    }

    #[test]
    fn el_resumen_es_el_de_t3() {
        for (estados, dice) in [
            (&["draft", "draft"][..], "draft"),
            (&["draft", "merged"], "open"),
            (&["merged", "open"], "open"),
            (&["merged", "merged"], "merged"),
            (&["merged", "closed"], "closed"),
        ] {
            assert_eq!(resumen(&con(estados)), dice, "{estados:?}");
        }
        let todos = con(&["merged", "open", "closed", "draft"]);
        let orden: Vec<u64> = en_orden(&todos).map(|e| e.number).collect();
        assert_eq!(orden, [1, 3, 0, 2]);
    }
}
