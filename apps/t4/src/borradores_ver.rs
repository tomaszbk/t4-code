//! Lo que quedó escrito sin mandar, en la barra: arriba los hilos nuevos y, en los demás, un lápiz.
//! Diseño de `apps/web/src/components/sidebar/SidebarDraftBlock.tsx` de T3 Code (MIT).

use std::sync::Arc;

use rune::{Cursor, El, Tx, col, el, icon, row, spacer, text};
use t3_actions::mentions::plain;
use t3_state::sidebar::ThreadKey;

use crate::app::App;
use crate::barra::clave;
use crate::compositor::Estado;
use crate::fichas;
use crate::filtro::De;
use crate::formato::una_linea;
use crate::iconos as i;
use crate::tema::{Tema, chico, sm};

/// Cuánto se puede deshacer, como el resto de lo que se hace con un hilo.
const PARA_DESHACER: f64 = 10.0;

/// Un hilo nuevo con algo escrito.
#[derive(Clone, Debug, PartialEq)]
pub struct Borrador {
    pub key: ThreadKey,
    proyecto: String,
    proyecto_id: String,
    dice: String,
    desde: i64,
}

impl Borrador {
    pub fn de(&self) -> De {
        (self.key.environment.to_string(), self.proyecto_id.clone())
    }

    pub fn clave(&self) -> String {
        clave(&self.key)
    }
}

/// Lo que se descartó, por si fue sin querer.
pub struct Tirado {
    key: ThreadKey,
    era: Estado,
    hasta: f64,
}

/// La primera línea de lo escrito, o cuántos archivos lleva.
fn resumen(e: &Estado) -> String {
    let dicho = plain(&fichas::entero(&e.texto));
    match (dicho.trim().lines().next(), e.adjuntos.len()) {
        (Some(linea), _) => una_linea(linea),
        (None, 1) => "1 attachment".into(),
        (None, n) => format!("{n} attachments"),
    }
}

impl App {
    /// Quedó algo escrito en un hilo que no es el que se mira.
    pub fn sin_mandar(&self, key: &ThreadKey) -> bool {
        self.activo.as_ref() != Some(key) && self.comp.estado(Some(key)).para_mandar()
    }

    /// Pone al día los hilos nuevos sin mandar. El que se está escribiendo queda como estaba al
    /// abrirlo: que no aparezca ni cambie mientras se escribe.
    pub fn poll_borradores(&mut self) -> bool {
        let vencido = |t: &Tirado| t.hasta <= self.reloj;
        if self.tirado.as_ref().is_some_and(vencido) {
            self.olvidar_tirado();
        }
        let nuevos = self.comp.nuevos();
        let mut nuevos: Vec<Borrador> = nuevos
            .filter_map(|(key, n)| {
                let e = self.comp.estado(Some(key));
                if self.activo.as_ref() == Some(key) {
                    let mut habia = self.barra.nuevos.iter();
                    return habia
                        .find(|b| b.key == *key && e.envios.is_empty())
                        .cloned();
                }
                (e.para_mandar() && e.envios.is_empty()).then(|| Borrador {
                    key: key.clone(),
                    proyecto: n.titulo().to_owned(),
                    proyecto_id: n.id().to_owned(),
                    dice: resumen(e),
                    desde: n.desde,
                })
            })
            .collect();
        nuevos.sort_by(|a, b| (b.desde, &*b.key.thread).cmp(&(a.desde, &*a.key.thread)));
        if nuevos == self.barra.nuevos {
            return false;
        }
        self.barra.nuevos = nuevos;
        self.barra.rehacer();
        true
    }

    /// Lo escrito se va, y se puede deshacer por un rato.
    pub fn descartar_borrador(&mut self, key: &ThreadKey, tx: &mut Tx) {
        self.olvidar_tirado();
        let nuevo = self.comp.estado(Some(key)).nuevo.is_some();
        let era = if nuevo && self.activo.as_ref() != Some(key) {
            self.hilos.retain(|a| a.key != *key);
            self.comp.sacar_borrador(key).unwrap_or_default()
        } else {
            let e = self.comp.estado_mut(Some(key));
            let mut era = Estado::default();
            era.texto = std::mem::take(&mut e.texto);
            era.adjuntos = std::mem::take(&mut e.adjuntos);
            era.responde = e.responde.take();
            era
        };
        // Lo mismo que con un hilo: se deshace solo lo último.
        self.acciones.olvidar_hecho();
        self.tirado = Some(Tirado {
            key: key.clone(),
            era,
            hasta: self.reloj + PARA_DESHACER,
        });
        self.barra.nuevos.retain(|b| b.key != *key);
        self.barra.rehacer();
        self.comp.cambio();
        self.comp.guardar();
        tx.request_poll();
    }

    /// `false`: no había nada descartado.
    pub fn devolver_borrador(&mut self) -> bool {
        let Some(Tirado { key, mut era, .. }) = self.tirado.take() else {
            return false;
        };
        for a in &mut era.adjuntos {
            a.de_vuelta();
        }
        if era.nuevo.is_some() {
            self.comp.poner_borrador(key, era);
        } else {
            let e = self.comp.hilos.entry(key).or_default();
            e.adjuntos.splice(0..0, era.adjuntos);
            e.devolver(&fichas::entero(&era.texto));
            e.responde = e.responde.take().or(era.responde);
            self.comp.cambio();
        }
        self.comp.miniaturas();
        self.comp.subir_pendientes();
        self.comp.guardar();
        true
    }

    pub fn olvidar_tirado(&mut self) {
        if let Some(t) = self.tirado.take() {
            self.comp.soltar_adjuntos(&t.key.environment, &t.era);
        }
    }
}

/// El lápiz de lo que quedó sin mandar.
pub fn lapiz(t: &Tema) -> El {
    icon(&i::NUEVO, 12.0)
        .color(t.c.warning_foreground)
        .shrink_by(0.0)
        .role("img")
        .label("Unsent draft")
        .help("Unsent draft")
}

/// La cruz que lo descarta, mientras el puntero está en la fila.
pub fn cruz(key: &ThreadKey, tam: f32, t: &Tema) -> El {
    let c = &t.c;
    let suya = key.clone();
    el().key(format!("descartar-{}", clave(key)))
        .role("button")
        .label("Discard draft")
        .help("Discard draft")
        .h(20.0)
        .px(6.0)
        .center()
        .shrink_by(0.0)
        .cursor(Cursor::Pointer)
        .hover_group_pointer()
        .on_press(move |s: &mut App, tx: &mut Tx| s.descartar_borrador(&suya, tx))
        .child(
            icon(&i::CERRAR, tam)
                .color(c.muted_foreground)
                .group_color(c.foreground),
        )
}

/// La tarjeta de un hilo nuevo.
pub fn tarjeta(s: &App, b: &Borrador, encima: bool, t: &'static Tema) -> El {
    let c = &t.c;
    col()
        .w_full()
        .h(60.0)
        .px(10.0)
        .py(8.0)
        .radius(6.0)
        .child(
            row()
                .w_full()
                .h(20.0)
                .gap(6.0)
                .center_y()
                .child(lapiz(t))
                .child(s.icono_de(&b.key.environment, &b.proyecto_id, &b.proyecto, 16.0, t))
                .child(
                    chico(b.proyecto.clone(), 500.0)
                        .color(c.secondary_label)
                        .truncate()
                        .shrink()
                        .min_w(0.0),
                )
                .child(spacer())
                .children(encima.then(|| cruz(&b.key, 12.0, t).mr(-4.0))),
        )
        .child(
            text(b.dice.clone())
                .font(sm(500.0))
                .color(c.foreground.alpha(0.9))
                .mt(2.0)
                .truncate()
                .w_full(),
        )
}

/// Los que deja ver el filtro.
pub fn dejados<'a>(
    todos: &'a [Borrador],
    solo: Option<&'a std::collections::HashSet<De>>,
) -> impl Iterator<Item = Arc<Borrador>> + 'a {
    let queda = move |b: &&Borrador| solo.is_none_or(|s| s.contains(&b.de()));
    todos.iter().filter(queda).cloned().map(Arc::new)
}
