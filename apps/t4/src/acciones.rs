//! Lo que se hace desde un mensaje ya mandado: contestar una respuesta, bifurcar el hilo, y volver a un
//! pedido para editarlo. También `/fork` y `/clear`. Se dibuja en `acciones_ver.rs`.
//!
//! Comportamiento de T3 Code (MIT): `apps/web/src/components/ChatView.tsx` y
//! `apps/web/src/components/chat/{TimelineAssistantRows,TimelineUserMessageRow,ChatComposer,
//! ChatOverlayHosts,ComposerFreshSession}.tsx`.

use std::time::Duration;

use rune::{Tx, WakeKey};
use serde_json::Value;
use t3_actions::attachments::{Attachment, MAX_ATTACHMENTS};
use t3_actions::fork::fork_point;
use t3_actions::link::prompt_link;
use t3_actions::{Failure, ForkPoint, Reply};
use t3_state::Phase;
use t3_state::projection::VisibleItem;
use t3_state::sidebar::ThreadKey;

use crate::adjuntos::Adjunto;
use crate::app::App;
use crate::compositor::{Compositor, ESCRIBIR, Envio, Estado, PorVolver, Traba, Volviendo, juntar};
use crate::fichas;
use crate::formato::una_linea;
use crate::obrero::{Pedido, Que, Tarea, Volver};

/// Despierta para seguir trayendo lo de más arriba.
const IR_A_LA_CITADA: WakeKey = WakeKey::new(0x7434_0043);
/// Cuánto queda libre por encima de una respuesta a la que se fue.
const ARRIBA_DE_LA_CITADA: f32 = 24.0;

impl Estado {
    /// Nada más que texto: `/fork` no se lleva lo demás.
    pub fn solo_texto(&self) -> bool {
        self.adjuntos.is_empty() && self.responde.is_none()
    }
}

impl App {
    /// Un ítem de un hilo abierto. Los que se usan están cerca del final.
    fn item(&self, sesion: &str, id: &str) -> Option<&VisibleItem> {
        let p = self.de_sesion(sesion)?.proyeccion.as_ref()?;
        let mut todos = p.visible_turn_items.iter().rev();
        todos.find(|v| v.item["id"] == id)
    }

    /// La respuesta de la que son los botones al pie de un turno: la última que dio el agente, aunque el
    /// turno termine en otra cosa (un comando, un error).
    pub fn respuesta(&self, sesion: &str, id: &str) -> Option<&VisibleItem> {
        let p = self.de_sesion(sesion)?.proyeccion.as_ref()?;
        // Lo que se dibuja además del ítem lleva su id con un agregado: `…#modelo`.
        let es = |v: &VisibleItem| {
            v.item["id"].as_str().is_some_and(|suyo| {
                suyo == id || id.strip_prefix(suyo).is_some_and(|r| r.starts_with('#'))
            })
        };
        let mut hasta = p.visible_turn_items.iter().rev().skip_while(|v| !es(v));
        let pie = hasta.next()?;
        let mut antes = std::iter::once(pie).chain(hasta);
        let suyos = antes
            .by_ref()
            .take_while(|v| v.item["runId"] == pie.item["runId"]);
        suyos
            .filter(|v| v.item["type"] == "assistant_message")
            .find(|v| {
                v.item["text"]
                    .as_str()
                    .is_some_and(|t| !t.trim().is_empty())
            })
    }

    /// No hay nada a medio contestar que ocupe el lugar del compositor.
    fn libre(&self) -> bool {
        self.pregunta().is_none() && self.aprobacion_abierta().is_none()
    }

    // ---- contestar ----

    /// El próximo mensaje contesta a esa respuesta.
    pub fn responder(&mut self, id: &str, tx: &mut Tx) {
        let Some(key) = self.clave_activa() else {
            return;
        };
        let cita = self
            .respuesta(&key.thread, id)
            .and_then(|v| Reply::opening(&key.environment, &v.source_thread_id, &v.item));
        let puede = self.pregunta().is_none()
            && self.escrito().edicion.is_none()
            && self.comp.traba(&key) != Some(Traba::SoloLectura);
        let e = self.escrito_mut();
        let Some(cita) = cita.filter(|_| puede) else {
            e.error = Some(
                "The composer is not ready. Try replying after the connection or pending input is \
                 resolved."
                    .into(),
            );
            return;
        };
        e.error = None;
        e.responde = Some(cita);
        self.comp.cambio();
        self.comp.guardar();
        tx.focus(ESCRIBIR, false);
    }

    pub fn dejar_de_responder(&mut self) {
        self.escrito_mut().responde = None;
        self.comp.cambio();
        self.comp.guardar();
    }

    // ---- empezar de cero ----

    pub fn puede_de_cero(&self) -> bool {
        let empezo = self
            .abierto()
            .and_then(|a| a.proyeccion.as_ref())
            .is_some_and(|p| !p.messages.is_empty());
        let sabe = self
            .activo
            .as_ref()
            .and_then(|k| self.comp.config(&k.environment))
            .is_some_and(|c| c.has("freshContext"));
        empezo && sabe && self.libre() && self.escrito().edicion.is_none()
    }

    pub fn poner_de_cero(&mut self, si: bool) {
        self.escrito_mut().de_cero = si;
        self.comp.cambio();
    }

    // ---- bifurcar ----

    pub fn puede_bifurcar(&self) -> bool {
        let e = self.escrito();
        self.comp.datos.bifurca.is_some()
            && self.libre()
            && e.edicion.is_none()
            && e.nuevo.is_none()
            && !e.bifurcando
    }

    /// Desde dónde se bifurca una respuesta, y si ahora se puede.
    pub fn se_bifurca(&self, sesion: &str, id: &str) -> Option<(ForkPoint, bool)> {
        let p = self.de_sesion(sesion)?.proyeccion.as_ref()?;
        let de = fork_point(p, self.respuesta(sesion, id)?.item["id"].as_str()?)?;
        let activo = self.activo.as_ref().filter(|k| &*k.thread == sesion)?;
        Some((de, !self.comp.estado(Some(activo)).bifurcando))
    }

    /// Cambia cuando cambian los botones de una respuesta.
    pub fn version_de_respuesta(&self, sesion: &str, id: &str) -> u64 {
        self.se_bifurca(sesion, id)
            .map_or(0, |(_, si)| 1 + u64::from(si))
    }

    pub fn bifurcar_la_ultima(&mut self) {
        if let Some(de) = self.comp.datos.bifurca.clone() {
            self.bifurcar(de);
        }
    }

    /// Otro hilo con lo hablado hasta ahí. Se abre cuando el servidor lo tiene.
    pub fn bifurcar(&mut self, de: ForkPoint) {
        let Some(key) = self.se_puede() else { return };
        if std::mem::replace(&mut self.escrito_mut().bifurcando, true) {
            return;
        }
        let nuevo = t3_wire::new_id();
        let que = Que::Bifurcar(ThreadKey {
            environment: key.environment.clone(),
            thread: nuevo.as_str().into(),
        });
        let titulo = self.titulo(&key).unwrap_or_else(|| "New thread".into());
        self.comp.cambio();
        self.comp
            .pedir(&key, que, move |s| s.fork(&de, &nuevo, &titulo));
    }

    /// `/fork` y `/clear` escritos enteros y mandados: no van al agente. Dice si era uno.
    pub fn comando_propio(&mut self, key: &ThreadKey, texto: &str, tx: &mut Tx) -> bool {
        if !self.escrito().solo_texto() {
            return false;
        }
        let es = |cual: &str| texto.eq_ignore_ascii_case(cual);
        if es("/fork") && self.puede_bifurcar() {
            self.escrito_mut().texto.clear();
            self.bifurcar_la_ultima();
        } else if es("/clear") && self.puede_de_cero() {
            self.escrito_mut().texto.clear();
            self.poner_de_cero(true);
        } else {
            return false;
        }
        debug_assert_eq!(self.activo.as_ref(), Some(key));
        self.escribio();
        self.poner_menciones(true, tx);
        true
    }

    // ---- volver a un pedido ----

    /// Lo que decía: el mensaje entero está aparte de su fila.
    pub fn pedido(&self, sesion: &str, id: &str) -> Option<Pedido> {
        let item = &self.item(sesion, id)?.item;
        let p = self.de_sesion(sesion)?.proyeccion.as_ref()?;
        let suyo = |m: &&std::sync::Arc<Value>| m["id"] == item["messageId"];
        let m = p.messages.iter().find(suyo).unwrap_or(item);
        let (responde, texto) = Reply::split(m["text"].as_str()?, &m["context"]);
        Some(Pedido {
            texto: texto.to_owned(),
            responde,
            adjuntos: Attachment::all(&m["attachments"]),
        })
    }

    /// Lo que decía la respuesta que contesta un pedido.
    pub fn citada(&self, sesion: &str, id: &str) -> Option<String> {
        let (nombre, _) = t3_transcript::sin_cita(self.item(sesion, id)?.item["text"].as_str()?);
        let nombre = nombre?;
        let cita = self.pedido(sesion, id).and_then(|p| p.responde);
        let entera = cita.and_then(|c| Some(c.json()["citation"]["text"].as_str()?.to_owned()));
        // Sin la cita queda cómo la nombra el pedido, que es su principio.
        Some(una_linea(entera.as_deref().unwrap_or(nombre)))
    }

    /// El mensaje de la respuesta que contesta un pedido.
    pub fn a_cual_contesta(&self, sesion: &str, id: &str) -> Option<String> {
        let cita = self.pedido(sesion, id)?.responde?;
        Some(cita.json()["citation"]["messageId"].as_str()?.to_owned())
    }

    pub fn ir_a_la_citada(&mut self, sesion: &str, id: &str, tx: &mut Tx) {
        let mensaje = self.a_cual_contesta(sesion, id);
        self.va_a = self.activo.clone().zip(mensaje);
        self.poll_cita(tx);
    }

    /// Lleva la vista al principio de la respuesta. Si está más arriba de lo cargado, primero la trae.
    pub fn poll_cita(&mut self, tx: &mut Tx) {
        let Some((key, mensaje)) = self.va_a.take() else {
            return;
        };
        if self.activo.as_ref() != Some(&key) {
            return;
        }
        if let Some(fila) = self.item_de(&mensaje).map(|i| format!("t-{i}-0")) {
            tx.release_stick_bottom(format!("scroll-{}", key.thread));
            tx.scroll_key_to(fila, ARRIBA_DE_LA_CITADA);
        } else if let Some(h) = self.de_sesion_mut(&key.thread)
            && h.fase == Phase::Live
            && h.hay_vieja
        {
            h.cargar_vieja();
            tx.wake_after_key(IR_A_LA_CITADA, Duration::from_millis(100));
            self.va_a = Some((key, mensaje));
        }
    }

    pub fn empezo_de_cero(&self, sesion: &str, id: &str) -> bool {
        self.item(sesion, id)
            .is_some_and(|v| v.item["freshContext"] == true)
    }

    /// Editar se ofrece solo donde se puede, y se apaga mientras trabaja.
    pub fn se_edita(&self, sesion: &str, id: &str) -> Option<bool> {
        self.comp.datos.volver.get(id)?;
        let quieto = self.comp.datos.turno.active.is_none();
        let e = self.escrito();
        let activo = self.activo.as_ref()?;
        Some(
            &*activo.thread == sesion
                && quieto
                && e.volviendo.is_none()
                && self.comp.traba(activo).is_none(),
        )
    }

    /// Cambia cuando cambian los botones de un pedido.
    pub fn version_de_pedido(&self, sesion: &str, id: &str) -> u64 {
        let copiado = session_view::copied::is_copied(self, &clave_de_enlace(id));
        let edita = self.se_edita(sesion, id).map_or(0, |si| 1 + u64::from(si));
        edita * 2 + u64::from(copiado)
    }

    pub fn enlace_de(&self, sesion: &str, id: &str) -> Option<String> {
        prompt_link(&self.pedido(sesion, id)?.texto)
    }

    /// Pregunta solo si hay algo que perder: más pedidos después de este, o archivos que el agente cambió.
    pub fn editar_desde(&mut self, id: &str, tx: &mut Tx) {
        let Some(key) = self.se_puede() else { return };
        let (Some(a), Some(pedido)) = (
            self.comp.datos.volver.get(id).cloned(),
            self.pedido(&key.thread, id),
        ) else {
            return;
        };
        let e = self.escrito_mut();
        if e.adjuntos.len() + pedido.adjuntos.len() > MAX_ATTACHMENTS {
            e.error = Some(
                "Make room for this message's attachments in the composer before rewinding.".into(),
            );
            return;
        }
        let directo = !a.files && a.undoes <= 1;
        self.comp.por_volver = Some(PorVolver {
            key,
            a,
            id: id.to_owned(),
            pedido,
        });
        if directo {
            self.volver(false, tx);
        }
    }

    pub fn cerrar_volver(&mut self, tx: &mut Tx) {
        if self.comp.por_volver.take().is_some() {
            tx.focus(ESCRIBIR, false);
        }
    }

    /// Lo que decía el pedido vuelve al compositor en el acto, después de lo que ya haya escrito. El
    /// servidor tarda: tiene que abrir otra vez la sesión del agente.
    pub fn volver(&mut self, archivos: bool, tx: &mut Tx) {
        let Some(PorVolver { key, a, id, pedido }) = self.comp.por_volver.take() else {
            return;
        };
        tx.focus(ESCRIBIR, false);
        let tarea = Tarea::Volver(Box::new(Volver {
            key: key.clone(),
            a,
            archivos,
            adjuntos: pedido.adjuntos,
            carpeta: self.comp.carpeta.clone().unwrap_or_default(),
        }));
        if !self.comp.averiguar(&key, tarea) {
            return;
        }
        let e = self.comp.estado_mut(Some(&key));
        e.error = None;
        let antes = (fichas::entero(&e.texto), e.responde.take());
        let puesto = juntar(&antes.0, &pedido.texto);
        fichas::poner(&mut e.texto, &puesto);
        let fin = e.texto.text.len();
        e.texto.set_caret(fin);
        e.responde = pedido.responde.or(antes.1.clone());
        e.tapado = Some(id);
        e.volviendo = Some(Volviendo {
            antes,
            puesto,
            adjuntos: Vec::new(),
        });
        self.comp.cambio();
        self.comp.guardar();
        self.vista.ends.set_at_end(&key.thread, true);
        tx.scroll_to_y(format!("scroll-{}", key.thread), f32::MAX);
        tx.request_poll();
    }
}

impl Compositor {
    /// Van con el pedido, que puede haberse mandado ya.
    pub fn recuperados(&mut self, key: &ThreadKey, adjuntos: Vec<Adjunto>) {
        let Some(e) = self.hilos.get_mut(key) else {
            adjuntos.iter().for_each(Adjunto::borrar_copia);
            return;
        };
        if let Some(v) = &mut e.volviendo {
            v.adjuntos = adjuntos.iter().map(|a| a.id.clone()).collect();
        }
        match e.envios.iter_mut().find(|x| x.salida.is_some()) {
            Some(envio) => {
                envio.con += adjuntos.len();
                envio.adjuntos.splice(0..0, adjuntos);
            }
            None => {
                e.adjuntos.extend(adjuntos);
                self.miniaturas();
            }
        }
        self.guardar();
    }

    pub fn volvio(&mut self, key: &ThreadKey, como: Result<(), Failure>, ahora: f64) {
        let Some(e) = self.hilos.get_mut(key) else {
            return;
        };
        let v = e.volviendo.take();
        if let Err(por) = como {
            e.error = Some(por.to_string());
            e.tapado = None;
            // Lo que se mandó mientras tanto era para el hilo ya vuelto: no sale.
            let (esperan, salieron) = std::mem::take(&mut e.envios)
                .into_iter()
                .partition(|x: &Envio| x.salida.is_some());
            e.envios = salieron;
            for envio in Vec::into_iter(esperan).rev() {
                e.devolver_envio(envio);
            }
            // El pedido sigue en el hilo: si no se lo tocó, el compositor queda como estaba. Sin
            // respuesta no se sabe si volvió, y entonces se deja.
            if let Some(v) = v.filter(|_| !matches!(por, Failure::Uncertain(_)))
                && fichas::entero(&e.texto) == v.puesto
            {
                fichas::poner(&mut e.texto, &v.antes.0);
                e.responde = v.antes.1;
                e.adjuntos.retain(|a| {
                    let suyo = v.adjuntos.contains(&a.id);
                    if suyo {
                        a.borrar_copia();
                    }
                    !suyo
                });
            }
        }
        self.soltar(ahora);
        self.guardar();
    }
}

/// Con qué se recuerda que se copió el enlace de un pedido.
pub fn clave_de_enlace(id: &str) -> String {
    format!("enlace-{id}")
}

/// Abre los hilos recién bifurcados, si se sigue mirando el de origen.
pub fn poll(s: &mut App, tx: &mut Tx) -> bool {
    let nuevos = std::mem::take(&mut s.comp.bifurcados);
    let hay = !nuevos.is_empty();
    for (de, nuevo) in nuevos {
        if s.activo.as_ref() == Some(&de) {
            s.poner_activo(nuevo);
            s.anotar(tx);
            tx.focus(ESCRIBIR, false);
        }
    }
    hay
}
