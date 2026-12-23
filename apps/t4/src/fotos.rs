//! Ver en grande y copiar las imágenes de lo que se está escribiendo, y abrir las que se nombran en el
//! texto de un mensaje. El visor es el del chat (`session_view::images`).

use std::sync::Arc;

use opencode_kit::model::{Attachment, user_files};
use rune::{El, PointerPress, Tx, el};
use session_view::TimelineHost;
use session_view::images::menu::{self, MenuAt};
use session_view::images::viewer::{HELD, flight};
use session_view::images::{Dragged, gallery_id, view_image};
use t3_actions::Upload;
use t3_actions::mentions::Named;

use crate::adjuntos::{Adjunto, LADO};
use crate::app::App;
use crate::compositor::ESCRIBIR;
use crate::fichas;

/// Cómo se llaman, para el visor, las que se están escribiendo.
const ESCRITAS: &str = "borrador";
/// Una dirección que nombra algo del mensaje: `composerContextReferences.ts`.
const CONTEXTO: &str = "t3-context://v1/";
/// Cuánto se espera a que una imagen termine de llegar.
const PACIENCIA: f64 = 20.0;

/// La que se pidió ver y todavía no se pudo.
pub struct Pedida {
    de: De,
    cual: usize,
    hasta: f64,
}

enum De {
    /// Lo que se está escribiendo.
    Escritas(Arc<[Attachment]>),
    /// El ítem de un mensaje.
    Mensaje(String),
}

/// De qué tipo es lo que nombra un enlace de T3 (`image`, `file`, `thread`…), y su nombre.
pub fn de_contexto(url: &str) -> Option<(&str, &str)> {
    url.strip_prefix(CONTEXTO)?.split_once('/')
}

/// Las que se pueden ver: están en el disco.
fn visibles(todos: &[Adjunto]) -> impl Iterator<Item = &Adjunto> {
    todos.iter().filter(|a| a.imagen && a.ruta().is_some())
}

fn leer(a: &Adjunto) -> Option<Attachment> {
    let ruta = a.ruta()?;
    Some(Attachment {
        mime: Upload::file(ruta).ok()?.mime,
        name: a.nombre.clone(),
        bytes: std::fs::read(ruta).ok()?.into(),
        ..Attachment::default()
    })
}

impl App {
    /// Una miniatura de lo que se escribe: tocarla la abre, y con el botón derecho se copia o se guarda.
    pub fn abrible(&self, a: &Adjunto, mini: El) -> El {
        let Some(cual) = visibles(&self.escrito().adjuntos).position(|x| x.id == a.id) else {
            return mini;
        };
        let id = gallery_id(ESCRITAS, cual);
        let abierta = self.media_store().viewing.as_ref();
        if abierta.is_some_and(|v| v.id() == id) {
            return el().key(HELD).size(LADO, LADO);
        }
        let (tocada, apretada) = (a.id.clone(), a.id.clone());
        mini.matched(id)
            .token_motion(flight(self))
            .role("button")
            .focusable(true)
            .cursor(rune::Cursor::ZoomIn)
            .on_press(move |s: &mut App, tx: &mut Tx| {
                s.ver_adjunto(tx, |a| a.id == tocada);
            })
            .on_secondary_press(move |s: &mut App, donde: PointerPress, tx: &mut Tx| {
                s.menu_de_adjunto(&apretada, donde, tx);
            })
    }

    /// Una de las que se están escribiendo. `false`: no se puede ver.
    fn ver_adjunto(&mut self, tx: &mut Tx, cual: impl Fn(&Adjunto) -> bool) -> bool {
        let todas = &self.escrito().adjuntos;
        let Some(cual) = visibles(todas).position(cual) else {
            return false;
        };
        let Some(leidas) = visibles(todas).map(leer).collect::<Option<Arc<[_]>>>() else {
            return false;
        };
        self.pedir_foto(De::Escritas(leidas), cual, tx);
        true
    }

    fn pedir_foto(&mut self, de: De, cual: usize, tx: &mut Tx) {
        self.foto_pedida = Some(Pedida {
            de,
            cual,
            hasta: self.reloj + PACIENCIA,
        });
        tx.blur();
        self.poll_fotos(tx);
    }

    fn menu_de_adjunto(&mut self, id: &str, donde: PointerPress, tx: &mut Tx) {
        let foto = visibles(&self.escrito().adjuntos).find(|a| a.id == id);
        if let Some(foto) = foto.and_then(leer) {
            let at = MenuAt {
                image: Some(Dragged::File(foto)),
                ..MenuAt::default()
            };
            menu::open_default(self, at, donde, tx);
        }
    }

    /// Tocar la ficha de una imagen, en el cuadro, la abre.
    pub fn ver_ficha(&mut self, id: &str, tx: &mut Tx) -> bool {
        match fichas::que_es(id) {
            Some(Named::Image { context, .. }) => self.ver_adjunto(tx, |a| a.ficha() == context),
            _ => false,
        }
    }

    /// Un enlace a algo que lleva el mensaje. `false`: no es de esos.
    pub fn abrir_contexto(&mut self, url: &str, tx: &mut Tx) -> bool {
        let Some((tipo, id)) = de_contexto(url) else {
            return false;
        };
        match tipo {
            "image" => {
                if let Some((item, cual)) = self.foto_nombrada(id) {
                    self.pedir_foto(De::Mensaje(item), cual, tx);
                }
            }
            "thread" => {
                let hilo = id.strip_prefix("thread_").unwrap_or(id);
                if let Some(mut key) = self.activo.clone() {
                    key.thread = hilo.into();
                    if self.barra.fila_de(&key).is_some() {
                        self.abrir(&key, tx);
                    }
                }
            }
            _ => {}
        }
        true
    }

    /// El ítem del mensaje que la lleva, y qué lugar tiene entre sus archivos.
    fn foto_nombrada(&self, ficha: &str) -> Option<(String, usize)> {
        let p = self.abierto()?.proyeccion.as_ref()?;
        let suyo = |lleva: &serde_json::Value| {
            let mut records = lleva["context"]["records"].as_array()?.iter();
            let suyo = records.find(|r| r["contextId"] == ficha)?;
            let mut todos = lleva["attachments"].as_array()?.iter();
            todos.position(|a| a["id"] == suyo["attachmentId"])
        };
        let (mensaje, cual) = p.messages.iter().rev().find_map(|m| Some((m, suyo(m)?)))?;
        let mut items = p.visible_turn_items.iter().rev();
        let item = items.find(|v| v.item["messageId"] == mensaje["id"])?;
        Some((item.item["id"].as_str()?.to_owned(), cual))
    }

    pub fn poll_fotos(&mut self, tx: &mut Tx) -> bool {
        if let Some(p) = self.foto_pedida.take() {
            let lista = match &p.de {
                De::Escritas(todas) => view_image(self, ESCRITAS, todas, p.cual, tx),
                De::Mensaje(id) => {
                    let clave = format!("user-attachments:{id}");
                    view_image(self, &clave, &user_files(id), p.cual, tx)
                }
            };
            self.foto_a_la_vista = lista;
            if !lista && self.reloj < p.hasta {
                self.foto_pedida = Some(p);
            }
            return lista;
        }
        // Al cerrarla se sigue escribiendo.
        if self.foto_a_la_vista && self.media_store().viewing.is_none() {
            self.foto_a_la_vista = false;
            tx.focus(ESCRIBIR, false);
        }
        false
    }
}
