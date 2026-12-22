//! Buscar adentro del hilo abierto (⌘F).
//!
//! El servidor busca en el hilo entero y dice cuántas hay y en qué mensaje está la elegida. Acá se
//! marca lo que se ve, se pasa de una a otra y, si el mensaje no está cargado, se trae la historia.
//!
//! Comportamiento de T3 Code (MIT): `apps/web/src/components/chat/{useThreadFind,threadFindStore,
//! useThreadFindNavigation,threadFindHighlights}.ts`. Se dibuja en `buscar_ver.rs`.

use std::cell::OnceCell;
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::ops::Range;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use opencode_kit::model::{Message, Part};
use rune::{Key, KeyEvent, TextEdit, TextHighlight, Tx, WakeKey};
use rune_kit::Highlight;
use rune_kit::markdown::Case;
use session_view::style::{ACTIVE_KEY, find_hit_key};
use session_view::timeline::user_markdown;
use t3_actions::find::{Found, LONGEST, Match};
use t3_actions::{Failure, Server};
use t3_state::Phase;
use t3_state::sidebar::ThreadKey;
use t3_transcript::Hilo;

use crate::app::App;
use crate::compositor::ESCRIBIR;
use crate::{archivos, tabla};

/// El campo donde se escribe.
pub const BUSCAR: &str = "buscar-en-hilo";
/// Lo que ocupa la barrita y su aire (`THREAD_FIND_BAR_RESERVED_HEIGHT`).
pub const ALTO: f32 = 48.0;
/// Lo que se espera a que se deje de escribir, y a que el agente deje de agregar.
const ESCRIBIENDO: f64 = 0.1;
const LLEGANDO: f64 = 0.3;
const DESPERTAR: WakeKey = WakeKey::new(0x7434_0014);
/// Lo que se deja libre arriba y abajo de la elegida (`FIND_MATCH_VIEW_MARGIN`): arriba, además, la
/// tapa la barrita.
const AIRE: f32 = 96.0;

/// Cuánto hay que correr la vista para que se vea entera, en una ventana de alto `alto`.
fn cuanto_correr(arriba: f32, abajo: f32, alto: f32) -> f32 {
    let aire = AIRE.min(((alto - (abajo - arriba)) / 2.0).max(0.0));
    if arriba < aire {
        arriba - aire
    } else if abajo > alto - aire {
        (abajo - (alto - aire)).min(arriba - aire)
    } else {
        0.0
    }
}

/// Lleva la vista a la elegida moviéndola lo menos posible. Si su fila todavía no está dibujada, no
/// se sabe dónde queda: primero se salta a ella.
fn acomodar(vista: String, fila: String, turno: u64, saltar: bool, tx: &mut Tx) {
    let claves = [ACTIVE_KEY.to_owned()];
    tx.read_highlights_after_layout(vista.clone(), claves, move |s: &mut App, donde, tx| {
        if s.buscar.turno != turno {
            return;
        }
        let elegida = donde.highlights.first().and_then(Option::as_ref);
        match (elegida, donde.viewport_rect) {
            (Some(h), Some([_, _, _, alto])) => {
                let falta = cuanto_correr(h.top(), h.bottom(), alto);
                if falta.abs() >= 1.0 {
                    tx.scroll_by_f64(vista, None, Some(f64::from(falta)));
                }
            }
            _ if saltar => {
                let (v, f) = (vista.clone(), fila.clone());
                tx.scroll_center_highlight_in_instant(v, f, ACTIVE_KEY);
                acomodar(vista, fila, turno, false, tx);
            }
            _ => {}
        }
    });
}

type Buzon = Arc<Mutex<Vec<(u64, Result<Found, Failure>)>>>;

#[derive(Default)]
pub struct Buscar {
    pub abierta: Option<Abierta>,
    /// Lo pedido antes no sirve.
    turno: u64,
    buzon: Buzon,
    /// Para las pruebas: lo que se le pidió al servidor.
    #[cfg(test)]
    pub pedidas: Vec<Pregunta>,
}

pub struct Abierta {
    key: ThreadKey,
    pub texto: TextEdit,
    pub hallado: Option<Found>,
    pub fallo: bool,
    esperando: bool,
    pregunta: Pregunta,
    /// Cuándo preguntar.
    cuando: Option<f64>,
    /// Antes de preguntar hay que mirar cuál es la primera que se ve.
    situar: bool,
    /// Hay que llevar la vista a la elegida.
    ir: bool,
    /// La versión del hilo con la que se armaron las filas.
    version: u64,
    filas: HashMap<String, Donde>,
    /// La fila de la elegida y cuál de las suyas es.
    elegida: Option<(String, usize)>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pregunta {
    pub que: String,
    pub desde: Option<Match>,
    pub corridas: isize,
}

/// Qué parte de qué mensaje dibuja una fila, y lo que se encontró cuando se la dibujó.
struct Donde {
    mensaje: usize,
    parte: usize,
    marcas: OnceCell<Marcas>,
}

/// Cada coincidencia, en partes: un estilo en el medio la corta.
struct Marcas {
    partes: Vec<Vec<Range<usize>>>,
    huella: u64,
}

impl Abierta {
    pub fn que(&self) -> &str {
        self.texto.text.trim()
    }

    /// Todavía no hay nada para decir de lo que se escribió.
    pub fn buscando(&self) -> bool {
        self.esperando && self.hallado.is_none()
    }

    /// Lo que hay que marcar. Lo que se ve se marca sin esperar al servidor.
    fn marcada(&self) -> Option<&str> {
        let ninguna = self.hallado.as_ref().is_some_and(|f| f.total == 0);
        Some(self.que()).filter(|q| !q.is_empty() && !ninguna && !self.fallo)
    }

    /// Las filas de los mensajes, desde el primero que cambió. Lo de cada una se busca recién al
    /// dibujarla.
    fn rehacer(&mut self, h: &Hilo) {
        let t = h.transcript();
        let desde = h
            .cambio_desde(self.version)
            .filter(|_| !self.filas.is_empty());
        if desde.is_none() {
            self.filas.clear();
        }
        self.version = h.version();
        for (mensaje, m) in t.messages.iter().enumerate().skip(desde.unwrap_or(0)) {
            let mut poner = |fila, parte| {
                let marcas = OnceCell::new();
                self.filas.insert(
                    fila,
                    Donde {
                        mensaje,
                        parte,
                        marcas,
                    },
                );
            };
            match m {
                Message::User { id, .. } => poner(format!("u-{id}"), 0),
                Message::Assistant(a) => {
                    let partes = a.parts.iter().enumerate();
                    let textos = partes.filter(|(_, p)| matches!(p, Part::Text { .. }));
                    for (n, (parte, _)) in textos.enumerate() {
                        poner(format!("t-{}-{n}", a.id), parte);
                    }
                }
                _ => {}
            }
        }
    }

    fn marcas(&self, h: &Hilo, fila: &str) -> Option<&Marcas> {
        let que = self.marcada()?;
        let d = self.filas.get(fila)?;
        let marcas = d.marcas.get_or_init(|| {
            let partes = match h.transcript().messages.get(d.mensaje) {
                Some(Message::User { text, .. }) => en_un_pedido(&text.as_cow(), que),
                Some(Message::Assistant(a)) => match a.parts.get(d.parte) {
                    Some(Part::Text { text }) => en_una_respuesta(&text.as_cow(), que),
                    _ => Vec::new(),
                },
                _ => Vec::new(),
            };
            let mut huella = DefaultHasher::new();
            partes.hash(&mut huella);
            Marcas {
                partes,
                huella: huella.finish().max(1),
            }
        });
        (!marcas.partes.is_empty()).then_some(marcas)
    }

    /// Cuál de las de esa fila es la elegida. El servidor puede contar alguna que acá se escribe
    /// distinto: vale la última.
    fn elegida_en(&self, fila: &str, m: &Marcas) -> Option<usize> {
        let (cual, n) = self.elegida.as_ref()?;
        (cual == fila).then(|| (*n).min(m.partes.len() - 1))
    }
}

/// Un pedido se dibuja liso, salvo que tenga formato.
fn en_un_pedido(texto: &str, que: &str) -> Vec<Vec<Range<usize>>> {
    if user_markdown::has_markdown(texto) {
        let dialecto = user_markdown::DIALECT;
        return rune_kit::markdown::find_with(texto, que, Case::Insensitive, dialecto);
    }
    // Sin formato no hay nada que interpretar, pero los renglones se buscan juntos.
    lisas(texto, que).into_iter().map(|r| vec![r]).collect()
}

/// Los lugares son del texto con los archivos como fichas y los botones de las tablas, que es el que
/// se dibuja.
fn en_una_respuesta(texto: &str, que: &str) -> Vec<Vec<Range<usize>>> {
    let otro = archivos::enlazar(texto);
    let texto = otro.as_deref().unwrap_or(texto);
    let mut partes = session_view::genui::find(texto, que);
    let agregados = tabla::bloques(texto);
    partes.retain(|p| {
        let toca = |r: &Range<usize>| agregados.iter().any(|a| a.contains(&r.start));
        !p.iter().any(toca)
    });
    partes
}

fn lisas(texto: &str, que: &str) -> Vec<Range<usize>> {
    let baja = |c: char| c.to_lowercase();
    let que: Vec<char> = que.chars().flat_map(baja).collect();
    let letras = texto.char_indices().flat_map(|(i, c)| {
        let fin = i + c.len_utf8();
        let c = if c == '\n' { ' ' } else { c };
        baja(c).map(move |c| (c, i, fin))
    });
    let letras: Vec<_> = letras.collect();
    let (mut v, mut i) = (Vec::new(), 0);
    while !que.is_empty() && i + que.len() <= letras.len() {
        let estas = &letras[i..i + que.len()];
        if estas.iter().map(|l| &l.0).eq(&que) {
            v.push(estas[0].1..estas[que.len() - 1].2);
            i += que.len();
        } else {
            i += 1;
        }
    }
    v
}

impl App {
    /// Con algo escrito se despliega lo plegado, para que se vean todas.
    pub fn busca_en_el_hilo(&self) -> bool {
        let a = self.buscar.abierta.as_ref();
        a.is_some_and(|a| !a.que().is_empty() && self.activo.as_ref() == Some(&a.key))
    }

    /// `false` si no hay un hilo donde buscar.
    pub fn abrir_busqueda(&mut self, tx: &mut Tx) -> bool {
        let hay = self.borrador().is_none() && self.abierto().is_some_and(|a| a.hilo.is_some());
        let Some(key) = self.activo.clone().filter(|_| hay && !self.devices.abierta) else {
            return false;
        };
        self.descubrir_chat();
        let sigue = self.buscar.abierta.as_ref().is_some_and(|a| a.key == key);
        if !sigue {
            self.buscar.abierta = Some(Abierta {
                key,
                texto: TextEdit::new(""),
                hallado: None,
                fallo: false,
                esperando: false,
                pregunta: Pregunta::default(),
                cuando: None,
                situar: false,
                ir: false,
                version: 0,
                filas: HashMap::new(),
                elegida: None,
            });
        } else {
            if let Some(a) = &mut self.buscar.abierta {
                let fin = a.texto.text.len();
                a.texto.set_selection(0, fin);
            }
            // Otra vez: desde lo que se está mirando.
            self.escribio_en_busqueda(tx);
        }
        tx.focus_when_shown(BUSCAR, false);
        true
    }

    pub fn cerrar_busqueda(&mut self, tx: &mut Tx) {
        if self.buscar.abierta.take().is_some() {
            self.buscar.turno += 1;
            tx.focus(ESCRIBIR, false);
        }
    }

    pub fn escribio_en_busqueda(&mut self, tx: &mut Tx) {
        let ahora = self.reloj;
        self.buscar.turno += 1;
        let Some(a) = &mut self.buscar.abierta else {
            return;
        };
        if let Some((corte, _)) = a.texto.text.char_indices().nth(LONGEST) {
            let queda = a.texto.text[..corte].to_owned();
            a.texto.replace_text(&queda);
        }
        let que = a.que().to_owned();
        (a.hallado, a.elegida, a.fallo) = (None, None, false);
        a.filas.clear();
        a.esperando = !que.is_empty();
        a.cuando = a.esperando.then_some(ahora + ESCRIBIENDO);
        (a.ir, a.situar) = (a.esperando, a.esperando);
        a.pregunta = Pregunta {
            que,
            ..Pregunta::default()
        };
        tx.request_poll();
    }

    /// El primer mensaje que se ve: su fila, y cómo lo nombra el servidor.
    fn a_la_vista_en_el_hilo(&self) -> Option<(String, String)> {
        let id = &self.activo.as_ref()?.thread;
        let filas = self.vista.ends.recall.marks(id).visible();
        filas.iter().find_map(|f| {
            let item = f.strip_prefix("u-").or_else(|| {
                let (item, _) = f.strip_prefix("t-")?.rsplit_once('-')?;
                Some(item)
            })?;
            Some((f.clone(), self.entrada_de(item)?))
        })
    }

    /// Pregunta desde la primera que se ve, para no mover la vista si ya hay una a la vista. Dónde
    /// quedó cada una se sabe recién cuando se dibujó.
    fn preguntar_desde_lo_visible(&mut self, tx: &mut Tx) {
        let visible = self.a_la_vista_en_el_hilo();
        let hay = visible.as_ref().and_then(|(fila, _)| self.hallada_en(fila));
        let hay = hay.map_or(0, |(m, _)| m.partes.len());
        let turno = self.buscar.turno;
        let Some(a) = &mut self.buscar.abierta else {
            return;
        };
        (a.situar, a.cuando) = (false, None);
        a.pregunta.desde = visible.as_ref().map(|(_, entry)| Match {
            entry: entry.clone(),
            occurrence: 0,
        });
        let Some((fila, _)) = visible.filter(|_| hay > 0) else {
            return self.preguntar();
        };
        let vista = format!("scroll-{}", a.key.thread);
        let claves = (0..hay).map(|i| find_hit_key(&fila, i));
        tx.read_highlights_after_layout(vista, claves, move |s: &mut App, donde, _| {
            if s.buscar.turno != turno {
                return;
            }
            let abajo =
                |h: &Option<rune::HighlightLayout>| h.as_ref().is_some_and(|h| h.bottom() > 0.0);
            let primera = donde.highlights.iter().position(abajo).unwrap_or(hay);
            let a = s.buscar.abierta.as_mut();
            if let Some(d) = a.and_then(|a| a.pregunta.desde.as_mut()) {
                d.occurrence = primera;
            }
            s.preguntar();
        });
    }

    /// El servidor nombra a un mensaje por su `messageId` y a lo demás por el id del ítem.
    fn entrada_de(&self, item: &str) -> Option<String> {
        let p = self.abierto()?.proyeccion.as_ref()?;
        let v = p.visible_turn_items.iter().find(|v| v.item["id"] == item)?;
        let suyo = v.item["messageId"].as_str().unwrap_or(item);
        Some(suyo.to_owned())
    }

    pub fn item_de(&self, entrada: &str) -> Option<&str> {
        let p = self.abierto()?.proyeccion.as_ref()?;
        let mut todos = p.visible_turn_items.iter();
        let v = todos.find(|v| v.item["messageId"] == entrada || v.item["id"] == entrada)?;
        v.item["id"].as_str()
    }

    /// Pasa `delta` coincidencias más allá.
    pub fn pasar_a_otra(&mut self, delta: isize, tx: &mut Tx) {
        let version = self
            .abierto()
            .and_then(|a| a.hilo.as_ref())
            .map(Hilo::version);
        let ahora = self.reloj;
        let Some(a) = &mut self.buscar.abierta else {
            return;
        };
        let Some(f) = a.hallado.as_ref().filter(|f| f.total > 0) else {
            return;
        };
        a.ir = true;
        if a.esperando {
            // Se suma a lo que ya se está preguntando.
            a.pregunta.corridas += delta;
        } else if let Some(otra) = f.step(delta).filter(|_| version == Some(a.version)) {
            a.hallado = Some(otra);
            self.ubicar_elegida();
            tx.request_poll();
            return;
        } else {
            a.pregunta.desde = f.current.clone();
            a.pregunta.corridas = delta;
        }
        a.esperando = true;
        a.cuando = Some(ahora);
        tx.request_poll();
    }

    pub fn reintentar_busqueda(&mut self, tx: &mut Tx) {
        let ahora = self.reloj;
        if let Some(a) = &mut self.buscar.abierta {
            (a.fallo, a.esperando, a.cuando, a.ir) = (false, true, Some(ahora), true);
            tx.request_poll();
        }
    }

    pub fn tecla_en_busqueda(&mut self, ev: &KeyEvent, tx: &mut Tx) -> bool {
        match ev.key {
            Key::Enter => self.pasar_a_otra(if ev.mods.shift { -1 } else { 1 }, tx),
            Key::Escape => self.cerrar_busqueda(tx),
            _ => return false,
        }
        true
    }

    /// Los atajos de toda la ventana.
    pub fn atajo_de_busqueda(&mut self, ev: &KeyEvent, tx: &mut Tx) -> bool {
        let abierta = self.buscar.abierta.is_some();
        match ev.key {
            Key::Command('f') if !ev.mods.shift && !ev.mods.alt => return self.abrir_busqueda(tx),
            Key::Command('g') if abierta && !ev.mods.alt => {
                self.pasar_a_otra(if ev.mods.shift { -1 } else { 1 }, tx)
            }
            // Un menú abierto se cierra antes.
            Key::Escape if abierta && self.comp.menu.is_none() => self.cerrar_busqueda(tx),
            _ => return false,
        }
        true
    }

    /// En qué fila está la elegida, si el mensaje está cargado.
    fn ubicar_elegida(&mut self) {
        let actual = || {
            self.buscar
                .abierta
                .as_ref()?
                .hallado
                .as_ref()?
                .current
                .clone()
        };
        let donde = actual().and_then(|m| {
            let item = self.item_de(&m.entry)?;
            let filas = &self.buscar.abierta.as_ref()?.filas;
            let mut suyas = [format!("u-{item}"), format!("t-{item}-0")].into_iter();
            Some((suyas.find(|f| filas.contains_key(f))?, m.occurrence))
        });
        if let Some(a) = &mut self.buscar.abierta {
            a.elegida = donde;
        }
    }

    fn preguntar(&mut self) {
        self.buscar.turno += 1;
        let Some(a) = &mut self.buscar.abierta else {
            return;
        };
        a.cuando = None;
        let (turno, p, key) = (self.buscar.turno, a.pregunta.clone(), a.key.clone());
        #[cfg(test)]
        if self.enlaces.is_empty() {
            self.buscar.pedidas.push(p);
            return;
        }
        let Some(enlace) = self.enlaces.get(&key.environment).cloned() else {
            (a.esperando, a.fallo) = (false, true);
            return;
        };
        let (buzon, avisar) = (self.buscar.buzon.clone(), self.avisar.clone());
        let oscuro = self.tema().oscuro;
        std::thread::spawn(move || {
            let server = Server::new(enlace);
            let desde = p.desde.as_ref();
            let r = server.find_in_thread(&key.thread, &p.que, oscuro, desde, p.corridas);
            let mut buzon = buzon.lock().unwrap_or_else(PoisonError::into_inner);
            buzon.push((turno, r));
            drop(buzon);
            if let Some(avisar) = avisar {
                avisar();
            }
        });
    }

    /// Lo que contestó el servidor, como si llegara de la red.
    #[cfg(test)]
    pub fn llego_busqueda(&mut self, r: Result<Found, Failure>) {
        let turno = self.buscar.turno;
        self.buscar.buzon.lock().unwrap().push((turno, r));
    }

    pub fn poll_busqueda(&mut self, tx: &mut Tx) -> bool {
        let Some(a) = &mut self.buscar.abierta else {
            return false;
        };
        // Es del hilo en el que se abrió.
        if self.activo.as_ref() != Some(&a.key) {
            self.buscar.abierta = None;
            self.buscar.turno += 1;
            return true;
        }
        let mut cambio = false;
        let mut buzon = self
            .buscar
            .buzon
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let llego: Vec<_> = buzon.drain(..).collect();
        drop(buzon);
        for (_, r) in llego.into_iter().filter(|(t, _)| *t == self.buscar.turno) {
            a.esperando = false;
            a.fallo = r.is_err();
            a.hallado = r.ok();
            cambio = true;
        }
        let que = !a.que().is_empty();
        let hilo = self.hilos.iter().find(|h| h.key == a.key);
        if let Some(h) = hilo.and_then(|h| h.hilo.as_ref()).filter(|_| que)
            && (a.filas.is_empty() || a.version != h.version())
        {
            // Con el hilo distinto puede haber más, o menos: se pregunta de nuevo sin mover la vista.
            if !a.filas.is_empty() && !a.esperando && a.hallado.is_some() {
                a.esperando = true;
                a.cuando = Some(self.reloj + LLEGANDO);
                a.pregunta.desde = a.hallado.as_ref().and_then(|f| f.current.clone());
                a.pregunta.corridas = 0;
            }
            a.rehacer(h);
            cambio = true;
        }
        if cambio {
            self.ubicar_elegida();
        }
        let cuando = self.buscar.abierta.as_ref().and_then(|a| a.cuando);
        match cuando {
            Some(t) if self.reloj >= t => {
                let situar = self.buscar.abierta.as_ref().is_some_and(|a| a.situar);
                match situar {
                    true => self.preguntar_desde_lo_visible(tx),
                    false => self.preguntar(),
                }
            }
            Some(t) => tx.wake_after_key(DESPERTAR, Duration::from_secs_f64(t - self.reloj)),
            None => {}
        }
        self.ir_a_la_elegida(tx);
        cambio
    }

    fn ir_a_la_elegida(&mut self, tx: &mut Tx) {
        let Some(a) = self.buscar.abierta.as_mut().filter(|a| a.ir) else {
            return;
        };
        let Some(f) = a.hallado.as_ref() else { return };
        if f.current.is_none() || a.elegida.is_some() {
            a.ir = false;
        }
        let id = a.key.thread.clone();
        let vista = format!("scroll-{id}");
        if let Some((fila, _)) = &a.elegida {
            let (fila, turno) = (fila.clone(), self.buscar.turno);
            tx.release_stick_bottom(vista.clone());
            acomodar(vista, fila, turno, true, tx);
            return;
        }
        if !a.ir {
            return;
        }
        let entrada = f.current.as_ref().map(|m| m.entry.clone());
        // No es un mensaje: una pregunta contestada, por ejemplo. Se va a la fila que la muestra.
        if let Some(item) = entrada.and_then(|e| self.item_de(&e)).map(str::to_owned) {
            let filas = self.abierto().and_then(|a| a.hilo.as_ref());
            let filas = filas.map(|h| session_view::timeline::row_keys(self, h.transcript()));
            let fila = filas.and_then(|f| f.into_iter().find(|f| f.contains(&*item)));
            if let Some(fila) = fila {
                tx.release_stick_bottom(vista.clone());
                tx.scroll_center_in_instant(vista, fila);
            }
        } else if let Some(h) = self.de_sesion_mut(&id)
            && (h.fase != Phase::Live || h.hay_vieja)
        {
            // Está más arriba de lo cargado.
            h.cargar_vieja();
            tx.wake_after_key(DESPERTAR, Duration::from_millis(100));
            return;
        }
        if let Some(a) = &mut self.buscar.abierta {
            a.ir = false;
        }
    }

    fn hallada_en(&self, fila: &str) -> Option<(&Marcas, Option<usize>)> {
        let a = self.buscar.abierta.as_ref()?;
        let m = a.marcas(self.abierto()?.hilo.as_ref()?, fila)?;
        Some((m, a.elegida_en(fila, m)))
    }

    /// Cambia cuando hay que dibujar la fila de nuevo. `0`: no tiene ninguna.
    pub fn version_de_busqueda(&self, fila: &str) -> u64 {
        self.hallada_en(fila).map_or(0, |(m, elegida)| {
            let mut h = DefaultHasher::new();
            (m.huella, elegida, self.tema().oscuro).hash(&mut h);
            h.finish().max(1)
        })
    }

    pub fn marcas_lisas(&self, fila: &str) -> Vec<TextHighlight> {
        let t = self.tema();
        let Some((m, elegida)) = self.hallada_en(fila) else {
            return Vec::new();
        };
        let partes = m.partes.iter().enumerate();
        let marca = |(i, p): (usize, &Vec<Range<usize>>)| {
            let (fondo, letra, clave) = t.busqueda(fila, i, elegida == Some(i));
            let h = TextHighlight::new(p.first()?.clone(), fondo);
            Some(h.color(letra).pad(0.0).radius(0.0).vpad(0.5).key(clave))
        };
        partes.filter_map(marca).collect()
    }

    pub fn marcas_con_formato(&self, fila: &str) -> Vec<(&[Range<usize>], Highlight)> {
        let t = self.tema();
        let Some((m, elegida)) = self.hallada_en(fila) else {
            return Vec::new();
        };
        let partes = m.partes.iter().enumerate();
        let marca = |i: usize| {
            let (fondo, letra, clave) = t.busqueda(fila, i, elegida == Some(i));
            let h = Highlight::new().bg(fondo).fg(letra).pad(0.0).radius(0.0);
            h.vpad(0.5).key(clave)
        };
        partes.map(|(i, p)| (p.as_slice(), marca(i))).collect()
    }

    pub fn lugares_de_busqueda(&self, fila: &str) -> session_view::genui::Hits<'_> {
        let (m, elegida) = self.hallada_en(fila)?;
        Some((m.partes.as_slice(), elegida))
    }
}

impl crate::tema::Tema {
    /// El fondo, la letra y el nombre de la coincidencia `n` de una fila.
    fn busqueda(&self, fila: &str, n: usize, elegida: bool) -> (rune::Color, rune::Color, String) {
        match elegida {
            true => (self.hallada.0, self.hallada.1, ACTIVE_KEY.to_owned()),
            false => (self.halladas.0, self.halladas.1, find_hit_key(fila, n)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lo_que_se_marca_es_lo_que_se_lee() {
        let marca = |texto: &str, que: &str| {
            let otro = archivos::enlazar(texto);
            let dibuja = otro.as_deref().unwrap_or(texto);
            let todas = en_una_respuesta(texto, que).into_iter();
            let dichas = todas.map(|p| p.iter().map(|r| &dibuja[r.clone()]).collect::<String>());
            dichas.collect::<Vec<_>>()
        };
        assert_eq!(marca("Un **pan** y otro PAN", "pan"), ["pan", "PAN"]);
        // Un estilo en el medio no la corta.
        assert_eq!(marca("masa **ma**dre", "a madre"), ["a madre"]);
        // Lo que no se ve no cuenta: la dirección de un enlace.
        assert_eq!(marca("[acá](https://example.com/pan)", "pan"), [""; 0]);
        // El archivo se lee en su ficha, y la tabla una sola vez aunque lleve sus botones.
        assert_eq!(marca("Está en `src/pan.rs`", "pan"), ["pan"]);
        assert_eq!(marca("| a |\n|---|\n| pan |\n", "pan"), ["pan"]);
    }

    #[test]
    fn se_corre_lo_justo() {
        assert_eq!(cuanto_correr(300.0, 320.0, 600.0), 0.0);
        // Debajo de la barrita, y pegada al compositor.
        assert_eq!(cuanto_correr(30.0, 50.0, 600.0), -66.0);
        assert_eq!(cuanto_correr(570.0, 590.0, 600.0), 86.0);
        // En una ventana muy baja queda al medio; si no entra, se ve desde arriba.
        assert_eq!(cuanto_correr(0.0, 20.0, 100.0), -40.0);
        assert_eq!(cuanto_correr(50.0, 250.0, 100.0), 50.0);
    }

    #[test]
    fn un_pedido_sin_formato() {
        assert_eq!(lisas("Ñandú y ñANDÚ", "ñandú"), vec![0..7, 10..17]);
        assert!(lisas("uno\ndos", "uno dos").iter().eq([&(0..7)]));
        assert!(lisas("algo", "").is_empty());
        assert!(
            en_un_pedido("un **pan**", "PAN")
                .iter()
                .flatten()
                .eq([&(5..8)])
        );
    }
}
