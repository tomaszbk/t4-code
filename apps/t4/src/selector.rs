//! Elegir modelo, esfuerzo, velocidad y permisos. De `apps/web/src/components/chat/{ModelPickerContent,
//! ModelPickerSidebar,ModelListRow,ComposerModelEffort}.tsx` de T3 Code (MIT).

use std::sync::Arc;

use rune::{
    Color, Cursor, El, Key, KeyEvent, ScrollSpec, TextEdit, Tx, col, el, icon, row, spacer, text,
    text_input,
};
use t3_actions::config::{Model, ModelOption, OptionKind};
use t3_actions::{OptionValue, Provider, RuntimeMode};

use crate::app::App;
use crate::compositor::{BUSCAR_MODELO, FAVORITOS, Menu, es_esfuerzo, ofrecidos};
use crate::compositor_ver::{capa, flotante, marca, nombre_permisos};
use crate::iconos as i;
use crate::tema::{Tema, chico, letra, sm, xs};

const ALTO: f32 = 346.0;

struct Fila<'a> {
    agente: &'a Arc<Provider>,
    modelo: &'a Model,
}

/// Los modelos a la vista, y cuántos viejos quedan sin mostrar.
fn filas(s: &App) -> (Vec<Fila<'_>>, usize) {
    let sel = &s.comp.selector;
    let busca = sel.buscar.text.trim().to_lowercase();
    let todos = s
        .comp
        .datos
        .proveedores
        .iter()
        .flat_map(|(agente, m)| m.iter().map(move |modelo| Fila { agente, modelo }));
    if !busca.is_empty() {
        let palabras: Vec<&str> = busca.split_whitespace().collect();
        let encontrados = todos.filter(|f| {
            let donde = format!(
                "{} {} {} {}",
                f.modelo.name,
                f.modelo.slug,
                f.agente.name,
                f.modelo.group.as_deref().unwrap_or_default()
            )
            .to_lowercase();
            palabras.iter().all(|p| donde.contains(p))
        });
        return (encontrados.take(200).collect(), 0);
    }
    let d = &s.comp.datos;
    let favorito = |f: &Fila<'_>| d.es_favorito(&f.agente.instance, &f.modelo.slug);
    if sel.agente == FAVORITOS {
        return (todos.filter(favorito).collect(), 0);
    }
    let del_agente = todos.filter(|f| f.agente.instance == sel.agente);
    let elegido = s.comp.datos.eleccion.as_ref();
    let (viejos, mut nuevos): (Vec<_>, Vec<_>) = del_agente.partition(|f| {
        f.modelo.is_legacy && !favorito(f) && elegido.is_none_or(|e| e.model != f.modelo.slug)
    });
    nuevos.sort_by_key(|f| !favorito(f));
    let cuantos = viejos.len();
    if sel.viejos {
        nuevos.extend(viejos);
    }
    (nuevos, cuantos)
}

impl App {
    /// Teclas en el buscador de modelos.
    fn tecla_en_selector(&mut self, ev: &KeyEvent, _: &mut Tx) -> bool {
        let cuantas = filas(self).0.len();
        let sel = &mut self.comp.selector;
        match ev.key {
            Key::Down => sel.cursor = (sel.cursor + 1).min(cuantas.saturating_sub(1)),
            Key::Up => sel.cursor = sel.cursor.saturating_sub(1),
            Key::Enter => {
                let cual = filas(self)
                    .0
                    .get(self.comp.selector.cursor)
                    .map(|f| (f.agente.instance.clone(), f.modelo.slug.clone()));
                if let Some((agente, modelo)) = cual {
                    self.elegir_modelo(&agente, &modelo);
                }
            }
            _ => return false,
        }
        true
    }

    fn mirar_agente(&mut self, agente: &str, tx: &mut Tx) {
        let sel = &mut self.comp.selector;
        sel.agente = agente.to_owned();
        sel.cursor = 0;
        sel.buscar = TextEdit::new("");
        if !self.angosta() {
            tx.focus(BUSCAR_MODELO, false);
        }
    }
}

fn dibujo(p: &Provider) -> &'static rune::Icon {
    i::proveedor(&p.driver).unwrap_or(&i::AGENTE)
}

/// Las dos letras de un agente ("Codex (hub)" es CH), de `providerInstanceInitials`.
fn iniciales(nombre: &str) -> String {
    let palabras: Vec<&str> = nombre
        .split(|c: char| !c.is_alphanumeric() && c != '\'' && c != '’')
        .filter(|p| p.chars().any(char::is_alphanumeric))
        .collect();
    let letras: String = match palabras[..] {
        [una] => una.chars().take(2).collect(),
        _ => palabras
            .iter()
            .take(2)
            .filter_map(|p| p.chars().next())
            .collect(),
    };
    letras.to_uppercase()
}

/// La rayita del elegido en el riel.
fn marca_de_riel(t: &Tema) -> El {
    el().w(3.0)
        .h(20.0)
        .radius(1.5)
        .fill(t.c.primary)
        .pin(None, Some(8.0), Some(0.0), None)
}

fn riel(s: &App, t: &Tema) -> El {
    let c = &t.c;
    let sel = &s.comp.selector;
    let mira = sel.agente == FAVORITOS && sel.buscar.text.trim().is_empty();
    let favoritos = el()
        .key("agente-favorites")
        .role("button")
        .label("Favorites")
        .help("Favorites")
        .checked(mira)
        .w(36.0)
        .h(36.0)
        .radius(8.0)
        .center()
        .cursor(Cursor::Pointer)
        .hover_fill(c.foreground.alpha(0.09))
        .on_press(|s: &mut App, tx: &mut Tx| s.mirar_agente(FAVORITOS, tx))
        .child(icon(&i::ESTRELLA_LLENA, 20.0).color(c.foreground))
        .children(mira.then(|| marca_de_riel(t)));
    let botones = s.comp.datos.proveedores.iter().map(|(p, _)| {
        let elegido = p.instance == sel.agente && sel.buscar.text.trim().is_empty();
        let agente = p.instance.clone();
        let anda = p.installed && p.available;
        let iguales = s.comp.datos.proveedores.iter();
        let hermanos = iguales.filter(|(o, _)| o.driver == p.driver).count() > 1;
        let dice = match &p.message {
            Some(m) if !p.is_healthy() => format!("{}: {m}", p.name),
            _ if !anda => format!("{} is not available", p.name),
            _ => p.name.clone(),
        };
        let b = el()
            .key(format!("agente-{agente}"))
            .role("button")
            .label(p.name.clone())
            .help(dice)
            .w(36.0)
            .h(36.0)
            .radius(8.0)
            .center()
            .cursor(Cursor::Pointer)
            .hover_fill(c.foreground.alpha(0.09))
            .on_press(move |s: &mut App, tx: &mut Tx| s.mirar_agente(&agente, tx))
            .child(
                icon(dibujo(p), 20.0)
                    .color(marca(&p.driver, t))
                    .opacity(if anda { 1.0 } else { 0.4 }),
            )
            .children(hermanos.then(|| {
                // Las iniciales distinguen dos agentes con el mismo dibujo.
                el().radius(4.0)
                    .fill(c.background)
                    .child(
                        el().h(13.0)
                            .px(3.0)
                            .radius(4.0)
                            .center()
                            .fill(c.foreground.alpha(0.2))
                            .child(
                                text(iniciales(&p.name))
                                    .font(letra(10.0, 13.0, 700.0))
                                    .color(c.foreground),
                            ),
                    )
                    .pin(None, None, Some(3.0), Some(2.0))
            }));
        match elegido {
            true => b.child(marca_de_riel(t)),
            false => b,
        }
    });
    col()
        .w(44.0)
        .h_full()
        .px(4.0)
        .py(4.0)
        .gap(4.0)
        .fill(capa(c.muted, 0.3))
        .border_sides([0.0, 1.0, 0.0, 0.0], capa(c.border, 0.7))
        .scroll(ScrollSpec::default())
        .child(favoritos)
        .child(el().w_full().h(1.0).fill(capa(c.border, 0.7)))
        .children(botones)
}

/// La estrella de un modelo. La de uno que no es favorito se ve solo en la fila marcada, y en la
/// pestaña de los favoritos también: ahí todos lo son.
fn estrella(s: &App, n: usize, f: &Fila<'_>, t: &Tema) -> El {
    let c = &t.c;
    let sel = &s.comp.selector;
    let si = s.comp.datos.es_favorito(&f.agente.instance, &f.modelo.slug);
    let entre_ellos = sel.agente == FAVORITOS && sel.buscar.text.trim().is_empty();
    let dice = match si {
        true => "Remove from favorites",
        false => "Add to favorites",
    };
    let (agente, modelo) = (f.agente.instance.clone(), f.modelo.slug.clone());
    let b = el()
        .key(format!("estrella-{agente}-{modelo}"))
        .role("button")
        .label(dice)
        .help(dice)
        .checked(si)
        .w(24.0)
        .h(24.0)
        .radius(6.0)
        .center()
        .cursor(Cursor::Pointer)
        .hover_fill(c.foreground.alpha(0.09))
        .preserve_focus_on_press(true)
        .on_press(move |s: &mut App, _: &mut Tx| s.alternar_favorito(&agente, &modelo));
    let a_la_vista = n == sel.cursor || si && !entre_ellos;
    b.children(a_la_vista.then(|| match si {
        true => icon(&i::ESTRELLA_LLENA, 12.0).color(c.warning),
        false => icon(&i::ESTRELLA, 12.0).color(c.muted_foreground),
    }))
}

fn fila(s: &App, n: usize, f: &Fila<'_>, t: &Tema) -> El {
    let c = &t.c;
    let elegido = s
        .comp
        .datos
        .eleccion
        .as_ref()
        .is_some_and(|e| e.instance == f.agente.instance && e.model == f.modelo.slug);
    let (agente, modelo) = (f.agente.instance.clone(), f.modelo.slug.clone());
    let b = row()
        .key(format!("modelo-{agente}-{modelo}"))
        .role("option")
        .label(f.modelo.name.clone())
        .checked(elegido)
        .w_full()
        .h(32.0)
        .px(8.0)
        .gap(8.0)
        .radius(6.0)
        .center_y()
        .cursor(Cursor::Pointer)
        .hover_fill(c.foreground.alpha(0.09))
        .preserve_focus_on_press(true)
        .on_hover_change(move |s: &mut App, si: bool, _: &mut Tx| {
            if si {
                s.comp.selector.cursor = n;
            }
        })
        .on_press(move |s: &mut App, _: &mut Tx| {
            s.comp.selector.cursor = n;
            s.elegir_modelo(&agente, &modelo)
        })
        .child(icon(dibujo(f.agente), 16.0).color(marca(&f.agente.driver, t)))
        .child(
            text(f.modelo.name.clone())
                .font(sm(400.0))
                .color(c.foreground)
                .truncate()
                .shrink()
                .min_w(0.0),
        )
        .children(elegido.then(|| icon(&i::TILDE, 14.0).color(c.foreground)))
        .children(f.modelo.group.clone().map(|g| {
            chico(g, 400.0)
                .color(c.muted_foreground.alpha(0.7))
                .truncate()
                .shrink()
                .min_w(0.0)
        }))
        .child(spacer())
        .child(estrella(s, n, f, t));
    match n == s.comp.selector.cursor {
        true => b.fill(c.foreground.alpha(0.06)),
        false => b,
    }
}

fn lista(s: &App, t: &Tema) -> El {
    let c = &t.c;
    let sel = &s.comp.selector;
    let (filas, viejos) = filas(s);
    let aviso = filas.is_empty().then(|| {
        el().w_full().pt(40.0).center().child(
            text(match s.comp.datos.proveedores.is_empty() {
                true => "Waiting for the server's models",
                false if sel.agente == FAVORITOS && sel.buscar.text.trim().is_empty() => {
                    "No favorites yet"
                }
                false => "No models found",
            })
            .font(sm(400.0))
            .color(c.muted_foreground),
        )
    });
    let mas = (viejos > 0).then(|| {
        let dice = match sel.viejos {
            true => "Show less",
            false => "Show more",
        };
        row()
            .key("modelos-viejos")
            .role("button")
            .label(dice)
            .expanded(sel.viejos)
            .w_full()
            .h(32.0)
            .px(8.0)
            .gap(8.0)
            .radius(6.0)
            .center_y()
            .cursor(Cursor::Pointer)
            .hover_fill(c.foreground.alpha(0.09))
            .preserve_focus_on_press(true)
            .on_press(|s: &mut App, _: &mut Tx| s.comp.selector.viejos ^= true)
            .child(text(dice).font(sm(400.0)).color(c.muted_foreground))
    });
    col()
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .h_full()
        .child(
            row()
                .h(42.0)
                .mx(12.0)
                .px(2.0)
                .border_sides([0.0, 0.0, 1.0, 0.0], c.primary)
                .gap(8.0)
                .center_y()
                .child(icon(&i::BUSCAR, 16.0).color(c.muted_foreground))
                .child(
                    text_input(&sel.buscar, sm(400.0))
                        .single_line()
                        .key(BUSCAR_MODELO)
                        .label("Search models")
                        .placeholder("Search models...", c.muted_foreground)
                        .color(c.foreground)
                        .caret(c.foreground, c.primary.alpha(0.35))
                        .no_focus_ring()
                        .grow(1.0)
                        .shrink()
                        .min_w(0.0)
                        .on_edit(|s: &mut App| &mut s.comp.selector.buscar)
                        .on_input_change(|s: &mut App, _: &mut Tx| s.comp.selector.cursor = 0)
                        .on_input_key(|s: &mut App, ev, tx| s.tecla_en_selector(ev, tx)),
                ),
        )
        .child(
            col()
                .key("modelos")
                .role("listbox")
                .label("Models")
                .w_full()
                .grow(1.0)
                .shrink()
                .min_h(0.0)
                .px(12.0)
                .pt(11.0)
                .pb(8.0)
                .gap(2.0)
                .scroll(ScrollSpec::default())
                .children(filas.iter().enumerate().map(|(n, f)| fila(s, n, f, t)))
                .children(sel.falla.as_ref().map(|f| {
                    chico(f.clone(), 400.0)
                        .key("modelos-falla")
                        .role("alert")
                        .color(c.error_foreground)
                        .wrap()
                        .w_full()
                        .px(8.0)
                }))
                .children(aviso)
                .children(mas),
        )
}

/// Las que van al pie, no en la columna.
fn es_velocidad(o: &ModelOption) -> bool {
    matches!(o.id.as_str(), "serviceTier" | "fastMode")
}

fn renglon(clave: String, dice: String, elegido: bool, de_siempre: bool, t: &Tema) -> El {
    let c = &t.c;
    row()
        .key(clave)
        .role("radio")
        .label(dice.clone())
        .checked(elegido)
        .w_full()
        .h(32.0)
        .px(8.0)
        .gap(8.0)
        .radius(4.0)
        .center_y()
        .cursor(Cursor::Pointer)
        .hover_fill(c.foreground.alpha(0.09))
        .preserve_focus_on_press(true)
        .child(
            text(dice)
                .font(sm(400.0))
                .color(c.foreground)
                .truncate()
                .grow(1.0)
                .shrink()
                .min_w(0.0),
        )
        .children(match (elegido, de_siempre) {
            (true, _) => Some(icon(&i::TILDE, 14.0).color(c.foreground)),
            (false, true) => Some(chico("Default", 400.0).color(c.muted_foreground.alpha(0.7))),
            _ => None,
        })
}

fn opciones(o: &ModelOption, t: &Tema) -> Vec<El> {
    let actual = o.current();
    ofrecidos(o)
        .into_iter()
        .map(|v| {
            let elegido = matches!(&actual, Some(OptionValue::Text(a)) if *a == v.id);
            let (id, valor) = (o.id.clone(), v.id.clone());
            let r = renglon(
                format!("opcion-{id}-{valor}"),
                v.label.clone(),
                elegido,
                v.is_default,
                t,
            )
            .on_press(move |s: &mut App, _: &mut Tx| {
                s.elegir_opcion(&id, OptionValue::Text(valor.clone()))
            });
            match &v.description {
                Some(d) => r.help(d.clone()),
                None => r,
            }
        })
        .collect()
}

fn interruptor(o: &ModelOption, si: bool, t: &Tema) -> El {
    let c = &t.c;
    let id = o.id.clone();
    let perilla = el().w(14.0).h(14.0).radius(7.0).fill(Color::WHITE);
    let caja = row()
        .w(28.0)
        .h(18.0)
        .px(2.0)
        .py(2.0)
        .radius(9.0)
        .fill(if si { c.primary } else { c.input });
    row()
        .key(format!("opcion-{id}"))
        .role("switch")
        .label(o.label.clone())
        .checked(si)
        .w_full()
        .h(32.0)
        .px(8.0)
        .gap(8.0)
        .radius(4.0)
        .center_y()
        .cursor(Cursor::Pointer)
        .hover_fill(c.foreground.alpha(0.09))
        .preserve_focus_on_press(true)
        .on_press(move |s: &mut App, _: &mut Tx| s.elegir_opcion(&id, OptionValue::Flag(!si)))
        .child(
            text(o.label.clone())
                .font(sm(400.0))
                .color(c.foreground)
                .truncate()
                .grow(1.0)
                .shrink()
                .min_w(0.0),
        )
        .child(match si {
            true => caja.justify_end().child(perilla),
            false => caja.child(perilla),
        })
}

fn columna(s: &App, t: &Tema) -> El {
    let c = &t.c;
    let d = &s.comp.datos;
    let esfuerzo = d.opciones.iter().find(|o| es_esfuerzo(o));
    let otras = d.opciones.iter().filter(|o| {
        !es_velocidad(o) && o.id != "ultracode" && esfuerzo.is_none_or(|e| e.id != o.id)
    });
    let cabeza = row()
        .w_full()
        .h(38.0)
        .gap(8.0)
        .center_y()
        .border_sides([0.0, 0.0, 1.0, 0.0], capa(c.border, 0.7))
        .child(
            text(esfuerzo.map_or("Effort", |e| &e.label).to_owned())
                .font(sm(400.0))
                .color(c.muted_foreground),
        )
        .child(rune::spacer())
        .child(
            chico(d.modelo.clone(), 400.0)
                .color(c.muted_foreground)
                .truncate()
                .shrink()
                .min_w(0.0),
        );
    let mut cuerpo = col()
        .key("esfuerzos")
        .role("radiogroup")
        .label("Effort")
        .w_full()
        .grow(1.0)
        .shrink()
        .min_h(0.0)
        .gap(2.0)
        .px(8.0)
        .pt(12.0)
        .pb(6.0)
        .scroll(ScrollSpec::default());
    cuerpo = match esfuerzo {
        Some(o) => match o.kind {
            OptionKind::Select { .. } => cuerpo.children(opciones(o, t)),
            OptionKind::Toggle { current } => {
                cuerpo.child(interruptor(o, current == Some(true), t))
            }
        },
        None => cuerpo.child(
            row().h(32.0).px(8.0).center_y().child(
                text("No effort levels")
                    .font(sm(400.0))
                    .color(c.muted_foreground),
            ),
        ),
    };
    for o in otras {
        cuerpo = cuerpo.child(el().w_full().h(1.0).my(4.0).fill(capa(c.border, 0.7)));
        cuerpo = match o.kind {
            OptionKind::Toggle { current } => {
                cuerpo.child(interruptor(o, current == Some(true), t))
            }
            // T3 abre un menú aparte; acá se ven todos sus valores.
            OptionKind::Select { .. } => cuerpo
                .child(
                    chico(o.label.clone(), 500.0)
                        .color(c.muted_foreground)
                        .px(8.0)
                        .pb(2.0),
                )
                .children(opciones(o, t)),
        };
    }
    col()
        .child(el().w_full().px(12.0).pt(4.0).child(cabeza))
        .child(cuerpo)
}

fn tramo(clave: String, dice: String, elegido: bool, t: &Tema) -> El {
    let c = &t.c;
    let tinta = if elegido {
        c.foreground
    } else {
        c.muted_foreground
    };
    let b = row()
        .key(clave)
        .role("radio")
        .label(dice.clone())
        .checked(elegido)
        .h(24.0)
        .px(8.0)
        .gap(4.0)
        .radius(6.0)
        .center_y()
        .color(tinta)
        .cursor(Cursor::Pointer)
        .preserve_focus_on_press(true);
    let b = if elegido {
        b.fill(capa(c.input, 0.72))
    } else {
        b
    };
    let rayo = dice == "Fast";
    b.children(rayo.then(|| icon(&i::RAPIDO, 12.0).color(tinta)))
        .child(chico(dice, 500.0).color(tinta))
}

fn tramos(t: &Tema) -> El {
    row().px(2.0).py(2.0).radius(8.0).fill(capa(t.c.input, 0.4))
}

fn velocidad(o: &ModelOption, t: &Tema) -> El {
    let id = o.id.clone();
    match o.kind {
        OptionKind::Toggle { current } => {
            let uno = |v: bool| {
                let id = id.clone();
                let dice = if v { "Fast" } else { "Standard" };
                tramo(
                    format!("velocidad-{}", dice.to_lowercase()),
                    dice.into(),
                    (current == Some(true)) == v,
                    t,
                )
                .on_press(move |s: &mut App, _: &mut Tx| s.elegir_opcion(&id, OptionValue::Flag(v)))
            };
            tramos(t).child(uno(false)).child(uno(true))
        }
        OptionKind::Select { .. } => {
            let actual = o.current();
            tramos(t).children(ofrecidos(o).into_iter().map(|v| {
                let elegido = matches!(&actual, Some(OptionValue::Text(a)) if *a == v.id);
                let (id, valor) = (id.clone(), v.id.clone());
                tramo(format!("velocidad-{valor}"), v.label.clone(), elegido, t).on_press(
                    move |s: &mut App, _: &mut Tx| {
                        s.elegir_opcion(&id, OptionValue::Text(valor.clone()))
                    },
                )
            }))
        }
    }
}

fn pie(s: &App, t: &Tema) -> El {
    let c = &t.c;
    let d = &s.comp.datos;
    let rapido = d.opciones.iter().find(|o| es_velocidad(o));
    let ultra = d.opciones.iter().find(|o| o.id == "ultracode").map(|o| {
        let si = o.current() == Some(OptionValue::Flag(true));
        tramos(t).child(tramo("ultracode".into(), o.label.clone(), si, t).on_press(
            move |s: &mut App, _: &mut Tx| s.elegir_opcion("ultracode", OptionValue::Flag(!si)),
        ))
    });
    let (dibujo, nombre, _) = nombre_permisos(d.permisos.unwrap_or(RuntimeMode::FullAccess));
    row()
        .w_full()
        .px(12.0)
        .py(8.0)
        .gap(8.0)
        .center_y()
        .fill(capa(c.muted, 0.4))
        .border_sides([1.0, 0.0, 0.0, 0.0], capa(c.border, 0.7))
        .children(rapido.map(|o| velocidad(o, t)))
        .children(ultra)
        .child(rune::spacer())
        .child(
            row()
                .key("permisos-del-pie")
                .role("button")
                .label(format!("Permissions: {nombre}"))
                .h(28.0)
                .px(8.0)
                .gap(6.0)
                .radius(6.0)
                .center_y()
                .cursor(Cursor::Pointer)
                .hover_fill(c.foreground.alpha(0.09))
                .on_press(|s: &mut App, tx: &mut Tx| {
                    s.abrir_menu(Menu::Permisos("elegir-modelo"), tx)
                })
                .child(icon(dibujo, 14.0).color(c.muted_foreground))
                .child(text(nombre).font(xs(400.0)).color(c.muted_foreground))
                .child(icon(&i::ARRIBA, 12.0).color(c.muted_foreground)),
        )
}

pub fn ver(s: &App, t: &Tema) -> El {
    let raya = capa(t.c.border, 0.7);
    flotante("menu-modelo", "elegir-modelo", t)
        .role("dialog")
        .label("Model")
        .w(s.cabe(552.0))
        .child(match s.angosta() {
            false => row()
                .w_full()
                .h(ALTO)
                .child(riel(s, t))
                .child(lista(s, t))
                .child(
                    columna(s, t)
                        .w(192.0)
                        .h_full()
                        .border_sides([0.0, 0.0, 0.0, 1.0], raya),
                ),
            // Lo del modelo va debajo de la lista.
            true => col()
                .w_full()
                .child(row().w_full().h(260.0).child(riel(s, t)).child(lista(s, t)))
                .child(
                    columna(s, t)
                        .w_full()
                        .max_h(220.0)
                        .border_sides([1.0, 0.0, 0.0, 0.0], raya),
                ),
        })
        .child(pie(s, t))
}
