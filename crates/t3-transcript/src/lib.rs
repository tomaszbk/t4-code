//! Un hilo de T3 como el `Transcript` que dibuja `session-view` de OpenCode.
//!
//! Cada ítem visible es una **ranura** que sale en cero, uno o más mensajes de OpenCode. Al llegar
//! una proyección nueva, [`Hilo::sync`] compara punteros: lo que no cambió no se mira. Un texto que
//! creció agrega solo lo nuevo, por el mismo camino que usa OpenCode para sus deltas; así la
//! vista no vuelve a interpretar el markdown entero con cada pedacito.

mod mapear;
mod tarjeta;
mod tiempo;

use std::collections::HashMap;
use std::sync::{Arc, Weak};

use opencode_kit::model::{Message, Notice, NoticeKind, Part, Transcript};
use serde_json::Value;
use t3_state::{Projection, VisibleItem};
use t3_wire::model::{Kind, TurnItem};

pub use mapear::{Adjunto, Archivo, sin_cita};
use mapear::{Contexto, EnVivo, mapear, texto_vivo};
pub use tiempo::ms;

/// Sin cambios desde la última vez.
pub const NADA: usize = usize::MAX;

/// Con esto termina el id del aviso que marca el turno en marcha, debajo de su pedido. La copia de
/// session-view que usa T4 lo dibuja como la fila "Working for 21s" de T3.
pub const TRABAJANDO: &str = "#working-for";

/// Un ítem ya convertido.
struct Ranura {
    /// Sin contar como dueño: así `Arc::make_mut` en t3-state no copia el ítem por culpa nuestra.
    /// Mientras exista, su dirección no se reutiliza y comparar punteros alcanza.
    de: Weak<Value>,
    item: String,
    /// Primer mensaje en el transcript y cuántos son.
    desde: usize,
    cuantos: usize,
    en_vivo: Option<EnVivo>,
}

/// El transcript de un hilo, al día con su proyección.
pub struct Hilo {
    t: Transcript,
    ranuras: Vec<Ranura>,
    cx: Contexto,
    turnos: Vec<Weak<Value>>,
    archivos: HashMap<String, Vec<Archivo>>,
    checkpoints: HashMap<String, String>,
    adjuntos: Vec<Adjunto>,
    version_archivos: u64,
    trabajando: bool,
    /// El turno en marcha y cuándo empezó.
    en_marcha: Option<(String, Option<i64>)>,
    /// El ítem que lleva debajo la fila del turno en marcha.
    marcado: Option<String>,
    version: u64,
    /// Primer mensaje tocado en cada versión reciente.
    cambios: Vec<(u64, usize)>,
}

impl Hilo {
    pub fn nuevo(p: &Projection) -> Self {
        let id = p.thread["id"].as_str().unwrap_or_default();
        let mut hilo = Self {
            t: Transcript::new(id.into(), Vec::new()),
            ranuras: Vec::new(),
            cx: Contexto::default(),
            turnos: Vec::new(),
            archivos: HashMap::new(),
            checkpoints: HashMap::new(),
            adjuntos: Vec::new(),
            version_archivos: 0,
            trabajando: false,
            en_marcha: None,
            marcado: None,
            version: 1,
            cambios: Vec::new(),
        };
        hilo.sync(p);
        hilo
    }

    pub fn transcript(&self) -> &Transcript {
        &self.t
    }

    /// Si hay un turno en marcha.
    pub fn trabajando(&self) -> bool {
        self.trabajando
    }

    /// Cuándo empezó el turno en marcha, en milisegundos desde 1970.
    pub fn trabaja_desde(&self) -> Option<i64> {
        self.en_marcha.as_ref()?.1
    }

    /// Los archivos de todos los turnos, por pedido, y una versión que sube cuando cambian.
    pub fn todos_los_archivos(&self) -> (u64, &HashMap<String, Vec<Archivo>>) {
        (self.version_archivos, &self.archivos)
    }

    /// Los archivos que cambió el turno del pedido `pedido`.
    pub fn archivos(&self, pedido: &str) -> &[Archivo] {
        self.archivos.get(pedido).map_or(&[], Vec::as_slice)
    }

    /// El checkpoint que cerró el turno del pedido `pedido`, si cambió archivos.
    pub fn checkpoint(&self, pedido: &str) -> Option<&str> {
        self.checkpoints.get(pedido).map(String::as_str)
    }

    /// Los adjuntos aparecidos desde la última vez que se preguntó.
    pub fn adjuntos_nuevos(&mut self) -> Vec<Adjunto> {
        std::mem::take(&mut self.adjuntos)
    }

    /// Sigue la numeración de otro `Hilo` del mismo hilo, al que reemplaza: así quien dibujaba el
    /// anterior nota que cambió todo.
    pub fn reemplaza_a(&mut self, otro: &Hilo) {
        self.version = self.version.max(otro.version) + 1;
        self.version_archivos = self.version_archivos.max(otro.version_archivos) + 1;
        self.cambios.clear();
    }

    /// Avisa que el mensaje `id` hay que dibujarlo de nuevo aunque su ítem no haya cambiado: por
    /// ejemplo, llegó el contenido de un adjunto.
    pub fn tocar(&mut self, id: &str) {
        if let Some(i) = self.t.messages.iter().position(|m| m.id() == id) {
            self.t.bump_structural_rev();
            self.cerrar(i);
        }
    }

    /// Para `TimelineHost::transcript_version`.
    pub fn version(&self) -> u64 {
        self.version
    }

    /// Para `TimelineHost::transcript_changed_from`: el primer mensaje que cambió después de
    /// `desde`, o `None` si ya no se sabe.
    pub fn cambio_desde(&self, desde: u64) -> Option<usize> {
        if desde == self.version {
            return Some(self.t.messages.len());
        }
        let conocido = self.cambios.first().is_some_and(|c| c.0 <= desde + 1);
        let nuevos = self.cambios.iter().filter(|c| c.0 > desde);
        (conocido && desde < self.version)
            .then(|| nuevos.map(|c| c.1).min())
            .flatten()
    }

    /// Se pone al día con `p`. Devuelve el primer mensaje que cambió, o [`NADA`].
    pub fn sync(&mut self, p: &Projection) -> usize {
        self.leer_turnos(p);
        let nuevos = &p.visible_turn_items;
        let corte = self.mover_marca(nuevos);
        let mut cambio = NADA;
        for i in 0..self.ranuras.len().min(nuevos.len()) {
            if i == corte {
                let desde = self.rearmar(i, nuevos);
                return self.cerrar(cambio.min(desde));
            }
            let v = &nuevos[i];
            if std::ptr::eq(self.ranuras[i].de.as_ptr(), Arc::as_ptr(&v.item)) {
                continue;
            }
            if self.ranuras[i].item != id_de(v) {
                // Se insertó, sacó o movió una fila: de acá en adelante se arma de nuevo.
                let desde = self.rearmar(i, nuevos);
                return self.cerrar(cambio.min(desde));
            }
            match self.actualizar(i, v) {
                Some(c) => cambio = cambio.min(c),
                None => {
                    let desde = self.rearmar(i, nuevos);
                    return self.cerrar(cambio.min(desde));
                }
            }
        }
        if self.ranuras.len() != nuevos.len() {
            cambio = cambio.min(self.rearmar(self.ranuras.len().min(nuevos.len()), nuevos));
        }
        self.cerrar(cambio)
    }

    /// Elige el pedido que lleva debajo la fila del turno en marcha. Devuelve la primera ranura que
    /// hay que rearmar para que aparezca o se vaya, o [`NADA`].
    fn mover_marca(&mut self, nuevos: &[VisibleItem]) -> usize {
        let marcado = self.en_marcha.as_ref().and_then(|(turno, _)| {
            nuevos.iter().rposition(|v| {
                v.item["type"] == "user_message" && v.item["runId"].as_str() == Some(turno)
            })
        });
        let id = marcado.map(|i| id_de(&nuevos[i]).to_owned());
        if id == self.marcado {
            return NADA;
        }
        let antes = std::mem::replace(&mut self.marcado, id)
            .and_then(|id| self.ranuras.iter().position(|r| *r.item == *id));
        marcado.unwrap_or(NADA).min(antes.unwrap_or(NADA))
    }

    fn cerrar(&mut self, cambio: usize) -> usize {
        if cambio != NADA {
            self.version += 1;
            if self.cambios.len() == 64 {
                self.cambios.remove(0);
            }
            self.cambios.push((self.version, cambio));
        }
        cambio
    }

    /// Modelos y estado de los turnos; solo si cambió alguno.
    fn leer_turnos(&mut self, p: &Projection) {
        let iguales = self.turnos.len() == p.runs.len()
            && self
                .turnos
                .iter()
                .zip(&p.runs)
                .all(|(a, b)| std::ptr::eq(a.as_ptr(), Arc::as_ptr(b)));
        if iguales {
            return;
        }
        self.turnos = p.runs.iter().map(Arc::downgrade).collect();
        self.trabajando = false;
        self.en_marcha = None;
        for run in &p.runs {
            let texto = |v: &Value| v.as_str().unwrap_or_default().to_owned();
            let eleccion = &run["modelSelection"];
            let modelo =
                mapear::modelo(&texto(&eleccion["instanceId"]), &texto(&eleccion["model"]));
            self.cx.modelos.insert(texto(&run["id"]), modelo);
            let estado = run["status"].as_str().unwrap_or_default();
            if matches!(estado, "preparing" | "starting" | "running" | "waiting") {
                self.trabajando = true;
                let desde = run["startedAt"].as_str().or(run["requestedAt"].as_str());
                self.en_marcha = Some((texto(&run["id"]), desde.and_then(tiempo::ms)));
            }
        }
    }

    /// Un ítem que ya estaba y cambió. `None` si ahora sale en otra cantidad de mensajes.
    fn actualizar(&mut self, i: usize, v: &VisibleItem) -> Option<usize> {
        let item = TurnItem::parse(&v.item);
        let r = &self.ranuras[i];
        let desde = r.desde;
        if let Some(vivo) = r.en_vivo
            && let Some(cola) = texto_vivo(&item).and_then(|t| self.cola(desde, t))
        {
            self.ranuras[i].de = Arc::downgrade(&v.item);
            return Some(if cola.is_empty() {
                NADA
            } else {
                self.agregar(desde, vivo, cola)
            });
        }
        let m = mapear(&item, &self.cx);
        if m.mensajes.len() != r.cuantos || m.en_vivo.is_some() {
            return None;
        }
        let r = &mut self.ranuras[i];
        r.de = Arc::downgrade(&v.item);
        if r.en_vivo.take().is_some() {
            // Cierra la escritura: el texto final viene en el mensaje de abajo.
            self.cerrar_texto(desde);
        }
        self.anotar_archivos(desde, m.archivos, m.checkpoint);
        self.adjuntos.extend(m.adjuntos);
        // En su lugar, y no con `merge_from`: ese descarta una copia más corta que lo ya escrito,
        // que en T3 es una corrección y no un atraso.
        for (k, mensaje) in m.mensajes.into_iter().enumerate() {
            self.t.messages[desde + k] = mensaje;
        }
        self.t.bump_structural_rev();
        Some(if self.ranuras[i].cuantos == 0 {
            NADA
        } else {
            desde
        })
    }

    /// Lo que `texto` agrega a lo ya escrito en el mensaje; `None` si no es una continuación.
    fn cola<'a>(&self, mensaje: usize, texto: &'a str) -> Option<&'a str> {
        let Some(Message::Assistant(a)) = self.t.messages.get(mensaje) else {
            return None;
        };
        match a.parts.first()? {
            Part::Text { text } => text.with_str(|antes| texto.strip_prefix(antes)),
            Part::Reasoning { text, .. } => texto.strip_prefix(&*text.as_cow()),
            Part::Tool(_) => None,
        }
    }

    fn agregar(&mut self, mensaje: usize, vivo: EnVivo, cola: &str) -> usize {
        let (sesion, id) = (
            self.t.session.clone(),
            self.t.messages[mensaje].id().to_owned(),
        );
        let es_texto = matches!(vivo, EnVivo::Texto(_));
        self.t
            .apply_delta_direct(&sesion, &id, es_texto, Some(0), cola, 0);
        mensaje
    }

    fn cerrar_texto(&mut self, mensaje: usize) {
        let (sesion, id) = (
            self.t.session.clone(),
            self.t.messages[mensaje].id().to_owned(),
        );
        let es_texto = matches!(
            &self.t.messages[mensaje],
            Message::Assistant(a) if matches!(a.parts.first(), Some(Part::Text { .. }))
        );
        self.t
            .apply_part_lifecycle_direct(&sesion, &id, es_texto, true, Some(0), None, None, 0);
    }

    /// Arma de nuevo las ranuras desde `i`. Devuelve el primer mensaje tocado.
    fn rearmar(&mut self, i: usize, nuevos: &[VisibleItem]) -> usize {
        let desde = self
            .ranuras
            .get(i)
            .map_or(self.t.messages.len(), |r| r.desde);
        for k in i..self.ranuras.len() {
            if self.ranuras[k].en_vivo.is_some() {
                self.cerrar_texto(self.ranuras[k].desde);
            }
        }
        let antes = self.t.messages.len();
        self.t.messages.truncate(desde);
        self.ranuras.truncate(i);
        self.t.bump_structural_rev();
        for (k, v) in nuevos.iter().enumerate().skip(i) {
            let item = TurnItem::parse(&v.item);
            if let Kind::Subagent(s) = &item.kind
                && let Some(r) = &s.remote_child
            {
                let (tarea, hilo) = (s.subagent_id.to_owned(), r.thread_id.to_owned());
                self.cx.remotos.insert(tarea, hilo);
            }
            let mut m = mapear(&item, &self.cx);
            if k > 0 && self.falta_descanso(&nuevos[k - 1].item, &v.item) {
                let id = format!("{}#descanso", id_de(v));
                m.mensajes.insert(
                    0,
                    Message::Notice(Notice {
                        id,
                        kind: NoticeKind::Idle,
                    }),
                );
            }
            if self.marcado.as_deref() == Some(id_de(v)) {
                m.mensajes.push(Message::Notice(Notice {
                    id: format!("{}{TRABAJANDO}", id_de(v)),
                    kind: NoticeKind::Text("Working".into()),
                }));
            }
            let r = Ranura {
                de: Arc::downgrade(&v.item),
                item: id_de(v).into(),
                desde: self.t.messages.len(),
                cuantos: m.mensajes.len(),
                en_vivo: m.en_vivo,
            };
            self.anotar_archivos(
                r.desde,
                std::mem::take(&mut m.archivos),
                m.checkpoint.take(),
            );
            self.adjuntos.append(&mut m.adjuntos);
            self.t.messages.append(&mut m.mensajes);
            if let Some(vivo) = r.en_vivo {
                self.t.bump_structural_rev();
                self.empezar_texto(r.desde, vivo, texto_vivo(&item).unwrap_or_default());
            }
            self.ranuras.push(r);
        }
        self.t.bump_structural_rev();
        if antes == desde && self.t.messages.len() == desde {
            NADA
        } else {
            desde
        }
    }

    /// Si `este`, un pedido o el aviso que despierta al agente, abre un turno y nada marcó el fin
    /// del anterior. Lo normal es que lo haga el checkpoint, pero un turno puede no tenerlo, y
    /// session-view dibujaría los dos como uno.
    fn falta_descanso(&self, previo: &Value, este: &Value) -> bool {
        let turno = |v: &Value| v["runId"].as_str().map(str::to_owned);
        matches!(este["type"].as_str(), Some("user_message" | "notification"))
            && turno(previo).zip(turno(este)).is_some_and(|(a, b)| a != b)
            && !matches!(self.t.messages.last(), Some(Message::Notice(n)) if n.kind == NoticeKind::Idle)
    }

    fn empezar_texto(&mut self, mensaje: usize, vivo: EnVivo, texto: &str) {
        let (sesion, id) = (
            self.t.session.clone(),
            self.t.messages[mensaje].id().to_owned(),
        );
        let (es_texto, fase, inicio) = match (vivo, &self.t.messages[mensaje]) {
            (EnVivo::Texto(fase), Message::Assistant(a)) => (true, fase, a.created),
            (EnVivo::Razonamiento, Message::Assistant(a)) => (false, None, a.created),
            _ => return,
        };
        self.t.apply_part_lifecycle_direct(
            &sesion,
            &id,
            es_texto,
            false,
            Some(0),
            None,
            fase,
            inicio,
        );
        if !texto.is_empty() {
            self.t
                .apply_delta_direct(&sesion, &id, es_texto, Some(0), texto, inicio);
        }
    }

    /// Guarda los archivos de un checkpoint cuyos mensajes empiezan en `desde`, bajo el pedido que
    /// abrió su turno. Es el primero después del último descanso y no el más cercano: así lo busca
    /// session-view cuando hubo un mensaje a mitad del turno.
    fn anotar_archivos(
        &mut self,
        desde: usize,
        archivos: Vec<Archivo>,
        checkpoint: Option<String>,
    ) {
        if archivos.is_empty() {
            return;
        }
        let antes = &self.t.messages[..desde];
        let pedido = |m: &&Message| matches!(m, Message::User { .. });
        let turno = antes
            .iter()
            .rev()
            .take_while(|m| !matches!(m, Message::Notice(n) if n.kind == NoticeKind::Idle));
        // Un turno que despertó un subagente no tiene pedido propio: van con el de antes, si ese
        // no tenía los suyos.
        let despertado = || {
            let p = antes.iter().rev().find(pedido)?;
            let suyo = self.checkpoints.get(p.id());
            (!self.archivos.contains_key(p.id()) || suyo == checkpoint.as_ref()).then_some(p)
        };
        if let Some(p) = turno.filter(pedido).last().or_else(despertado) {
            if let Some(c) = checkpoint {
                self.checkpoints.insert(p.id().to_owned(), c);
            }
            self.archivos.insert(p.id().to_owned(), archivos);
            self.version_archivos += 1;
        }
    }
}

fn id_de(v: &VisibleItem) -> &str {
    v.item["id"].as_str().unwrap_or(&v.source_item_id)
}

#[cfg(test)]
mod tests;
