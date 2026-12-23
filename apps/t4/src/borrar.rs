//! Borrar un hilo: la confirmación y, si su copia de trabajo queda sin nadie que la use, qué hacer con
//! ella. Se pregunta todo antes de borrar nada.
//!
//! Comportamiento y diseño de T3 Code (MIT): `apps/web/src/hooks/useThreadActions.ts`,
//! `worktreeCleanup.ts` y `components/ui/alert-dialog.tsx`. La palabra "linked" de T3 acá no se usa.

use rune::{Color, El, Tx, col, el, row, spacer, text};
use t3_state::sidebar::ThreadKey;

use crate::app::App;
use crate::barra_acciones::{Accion, Copia};
use crate::barra_acciones_ver::velo;
use crate::devices_ver::boton_texto;
use crate::tema::{Tema, letra, sm};

/// La respuesta segura es la que tiene el foco.
const NO: &str = "borrar-no";

#[derive(Debug, Clone, PartialEq)]
enum Paso {
    Confirmar,
    /// El servidor está viendo si alguien más usa la copia. No se muestra nada.
    Averiguar,
    /// Nadie más la usa: ¿se borra también?
    QueHacerConLaCopia,
}

pub struct Borrar {
    pub key: ThreadKey,
    titulo: String,
    copia: Option<Copia>,
    paso: Paso,
    /// Una vez borrado el hilo, borrar su copia.
    con_copia: bool,
}

impl App {
    pub fn preguntar_borrar(&mut self, key: &ThreadKey, tx: &mut Tx) {
        let Some(r) = self.barra.fila_de(key) else {
            return;
        };
        let proyecto = r.project_id.to_string();
        let copia = r.worktree.clone().map(|ruta| Copia { proyecto, ruta });
        self.acciones.borrar = Some(Borrar {
            key: key.clone(),
            titulo: r.title.clone(),
            copia,
            paso: Paso::Confirmar,
            con_copia: false,
        });
        if !self.ajustes.pref.confirm_thread_delete {
            self.responder_borrar(true, tx);
        }
    }

    fn responder_borrar(&mut self, si: bool, tx: &mut Tx) {
        let Some(b) = &mut self.acciones.borrar else {
            return;
        };
        let key = b.key.clone();
        match b.paso {
            Paso::Confirmar if !si => {
                self.acciones.borrar = None;
                tx.focus(crate::barra::LISTA, false);
            }
            Paso::Confirmar => match b.copia.clone() {
                Some(c) => {
                    b.paso = Paso::Averiguar;
                    self.hacer_con(&key, Accion::Huerfana(c));
                }
                None => self.borrar_ya(&key, false, tx),
            },
            Paso::Averiguar => {}
            // Como en T3, el hilo se borra igual: lo que se elige es la copia.
            Paso::QueHacerConLaCopia => self.borrar_ya(&key, si, tx),
        }
    }

    fn borrar_ya(&mut self, key: &ThreadKey, con_copia: bool, tx: &mut Tx) {
        if let Some(b) = &mut self.acciones.borrar {
            (b.paso, b.con_copia) = (Paso::Averiguar, con_copia);
        }
        self.hacer_con(key, Accion::Borrar);
        tx.focus(crate::barra::LISTA, false);
    }

    /// El servidor contestó si la copia queda sin nadie que la use.
    pub fn decir_huerfana(&mut self, key: &ThreadKey, si: bool, tx: &mut Tx) {
        let Some(b) = self.acciones.borrar.as_mut().filter(|b| b.key == *key) else {
            return;
        };
        if si {
            b.paso = Paso::QueHacerConLaCopia;
            tx.focus_when_shown(NO, false);
        } else {
            self.borrar_ya(key, false, tx);
        }
    }

    /// El servidor contestó si borró el hilo.
    pub fn borrado(&mut self, key: &ThreadKey, si: bool, sigue: Option<ThreadKey>, tx: &mut Tx) {
        let b = self.acciones.borrar.take().filter(|b| b.key == *key);
        if !si {
            return;
        }
        if let Some(b) = b
            && let (true, Some(copia)) = (b.con_copia, b.copia)
        {
            self.hacer_con(key, Accion::BorrarCopia(copia));
        }
        self.comp.sacar_borrador(key);
        self.comp.guardar();
        self.historial.olvidar(key);
        if self.activo.as_ref() == Some(key) {
            self.pasar_a(sigue, tx);
        }
        self.hilos.retain(|a| a.key != *key);
    }
}

/// El último pedazo de la ruta (`formatWorktreePathForDisplay`).
fn corta(ruta: &str) -> &str {
    let mut partes = ruta.trim().rsplit(['/', '\\']);
    partes.find(|p| !p.is_empty()).unwrap_or(ruta)
}

pub fn dialogo(s: &App, t: &Tema) -> Option<El> {
    let b = s.acciones.borrar.as_ref()?;
    let (titulo, detalle) = match (&b.paso, &b.copia) {
        (Paso::Averiguar, _) => return None,
        (Paso::QueHacerConLaCopia, Some(copia)) => (
            "Delete the worktree too?".to_owned(),
            format!(
                "This thread is the only one using this worktree:\n{}",
                corta(&copia.ruta)
            ),
        ),
        _ => (
            format!("Delete thread \"{}\"?", b.titulo),
            "This permanently clears conversation history for this thread.".to_owned(),
        ),
    };
    Some(confirmacion(
        ["borrar-velo", "borrar-dialogo", NO, "borrar-si"],
        titulo,
        detalle,
        App::responder_borrar,
        t,
    ))
}

/// La pregunta antes de soltar un hilo fijado, si se la pidió en Settings.
pub fn al_desfijar(s: &App, t: &Tema) -> Option<El> {
    let key = s.acciones.desfijar.as_ref()?;
    let titulo = s.barra.fila_de(key).map_or("this thread", |r| &r.title);
    Some(confirmacion(
        [
            "desfijar-velo",
            "desfijar-dialogo",
            "desfijar-no",
            "desfijar-si",
        ],
        format!("Unpin thread \"{titulo}\"?"),
        "This will move the thread out of your pinned section.".into(),
        App::responder_desfijar,
        t,
    ))
}

/// La pregunta antes de archivar un hilo, si se la pidió en Settings.
pub fn al_archivar(s: &App, t: &Tema) -> Option<El> {
    let key = s.acciones.archivar.as_ref()?;
    let titulo = s.barra.fila_de(key).map_or("this thread", |r| &r.title);
    Some(confirmacion(
        [
            "archivar-velo",
            "archivar-dialogo",
            "archivar-no",
            "archivar-si",
        ],
        format!("Archive thread \"{titulo}\"?"),
        "This will move the thread out of the sidebar.".into(),
        App::responder_archivar,
        t,
    ))
}

/// Una pregunta de sí o no sobre la ventana. `claves`: el velo, la hoja, el no y el sí.
pub fn confirmacion(
    claves: [&'static str; 4],
    titulo: String,
    detalle: String,
    responder: fn(&mut App, bool, &mut Tx),
    t: &Tema,
) -> El {
    let c = &t.c;
    let [velo_, hoja_, no, si] = claves;
    let cancelar = boton_texto(no, "Cancel", false, t, move |s, tx| responder(s, false, tx))
        // La respuesta segura: la que responde Enter.
        .focusable(true)
        .press_on_return()
        .autofocus()
        .focus_ring(2.0, -3.0, c.primary)
        .focus_ring_always()
        .h(32.0)
        .px(12.0)
        .fill(Color::WHITE.alpha(if t.oscuro { 0.035 } else { 1.0 }));
    let confirmar = row()
        .key(si)
        .role("button")
        .label("Confirm")
        .focusable(true)
        .press_on_return()
        .focus_ring(2.0, -3.0, c.primary)
        .focus_ring_always()
        .h(32.0)
        .px(12.0)
        .center()
        .radius(8.0)
        .fill(c.error)
        .hover_fill(c.error.alpha(0.9))
        .cursor(rune::Cursor::Pointer)
        .on_press(move |s: &mut App, tx: &mut Tx| responder(s, true, tx))
        .child(text("Confirm").font(sm(500.0)).color(Color::WHITE));
    let pie = row()
        .w_full()
        .px(24.0)
        .py(16.0)
        .gap(8.0)
        .center_y()
        .corners([0.0, 0.0, 15.0, 15.0])
        .fill(c.muted.alpha(c.muted.a * 0.72))
        .child(spacer())
        .child(cancelar)
        .child(confirmar);
    let hoja = col()
        .key(hoja_)
        .role("alertdialog")
        .label(titulo.clone())
        .w_full()
        .max_w(512.0)
        .padding(1.0)
        .radius(16.0)
        .fill(c.background)
        .border(1.0, c.border)
        .shadow(
            16.0,
            48.0,
            Color::BLACK.alpha(if t.oscuro { 0.6 } else { 0.18 }),
        )
        .child(
            col()
                .w_full()
                .padding(24.0)
                .gap(8.0)
                .child(
                    text(titulo)
                        .role("heading")
                        .font(letra(20.0, 27.5, 600.0))
                        .color(c.foreground)
                        .w_full()
                        .wrap(),
                )
                .child(
                    text(detalle)
                        .font(sm(400.0))
                        .color(c.muted_foreground)
                        .w_full()
                        .wrap(),
                ),
        )
        .child(el().w_full().h(1.0).fill(c.border))
        .child(pie);
    el().key(velo_)
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .center()
        .padding(16.0)
        .fill(velo(t))
        .backdrop_blur(4.0)
        .child(hoja)
        .on_escape(move |s: &mut App, tx: &mut Tx| responder(s, false, tx))
        .modal_trap()
}
