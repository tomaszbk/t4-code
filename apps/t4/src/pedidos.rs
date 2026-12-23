//! Lo que los agentes le piden al usuario en el hilo que se mira: aprobaciones, preguntas y secretos,
//! propios y de sus subagentes. Estado y reglas; se dibuja en `pedidos_ver.rs`.
//!
//! Comportamiento de T3 Code (MIT): `apps/web/src/components/chat/{ComposerPendingUserInputPanel,
//! usePendingThreadRequests,SecretRequestCard,ChildThreadApprovals,composerTypingGuard}.ts*`.
//!
//! Lo que se ve sale siempre del hilo: si se contestó en otro lado, desaparece solo.
//!
//! Un secreto vive en su campo y, mientras viaja, en [`Pedidos::viajan`]. No pasa por el borrador, la
//! bandeja, los registros ni las capturas.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use rune::{Key, KeyEvent, PhysicalKeyCode, SecretInput, SecretString, TextEdit, Tx, WakeKey};
use serde_json::Value;
use t3_actions::requests::{Answer, Approval, ChildRequests, Decision, Question, Questions};
use t3_actions::requests::{Requests, SecretRequest};
use t3_actions::{Failure, Receipt};
use t3_state::Projection;
use t3_state::shell::family::Asking;
use t3_state::shell::time;
use t3_state::sidebar::{Section, Status, ThreadKey};

use crate::app::App;
use crate::compositor::{ESCRIBIR, Menu, Traba};
use crate::obrero::{Que, Tarea};

/// El campo donde se contesta una pregunta.
pub const RESPONDER: &str = "responder";
const DESPERTAR: WakeKey = WakeKey::new(0x7434_0021);

/// Una opción elegida se ve marcada este rato antes de pasar a la siguiente pregunta.
const AVANZAR: f64 = 0.2;
/// `COMPOSER_TYPING_IDLE_MS`: lo que llega mientras se escribe espera a que se haga una pausa, para que
/// la tecla que se estaba por apretar no lo conteste.
const PAUSA: f64 = 1.5;
/// Cada cuánto se vuelve a leer lo que esperan los subagentes, mientras esperen algo.
const RELEER: f64 = 5.0;

/// El hilo al que se le contesta, que puede ser el de un subagente, y el pedido.
pub type Clave = (ThreadKey, String);

/// Lo contestado de una tanda de preguntas.
#[derive(Default)]
pub struct Contestando {
    pub cual: usize,
    pub dadas: HashMap<String, Answer>,
    /// El texto propio de la pregunta que se ve.
    pub campo: TextEdit,
    pub plegada: bool,
    avanzar: Option<f64>,
}

impl Contestando {
    fn nueva(q: &Questions) -> Self {
        let dadas = q.questions.iter().map(|una| (una.id.clone(), una.start()));
        let mut c = Self {
            dadas: dadas.collect(),
            ..Self::default()
        };
        c.ir(q, 0);
        c
    }

    fn ir(&mut self, q: &Questions, cual: usize) {
        self.cual = cual;
        self.avanzar = None;
        self.plegada = false;
        let texto = q.questions.get(cual).and_then(|una| self.texto(una));
        self.campo.replace_text(texto.unwrap_or_default());
    }

    fn texto(&self, una: &Question) -> Option<String> {
        self.dadas.get(&una.id)?.text.clone()
    }

    /// Lo escrito que no venía puesto: es del usuario y no se pierde.
    fn propio(&self, una: &Question) -> Option<String> {
        self.texto(una)
            .filter(|t| !t.trim().is_empty() && una.initial.as_ref() != Some(t))
    }

    pub fn marcada(&self, una: &Question, opcion: usize) -> bool {
        self.dadas.get(&una.id).is_some_and(|a| {
            let escrito = a.text.as_deref().is_some_and(|t| !t.trim().is_empty());
            !escrito && a.chosen.contains(&opcion)
        })
    }

    pub fn se_puede_seguir(&self, q: &Questions) -> bool {
        let Some(una) = q.questions.get(self.cual) else {
            return false;
        };
        if self.cual + 1 < q.questions.len() {
            let vacia = Answer::default();
            let dada = self.dadas.get(&una.id).unwrap_or(&vacia);
            una.required == Some(false) || una.resolve(dada).is_some()
        } else {
            q.answers(&self.dadas).is_some()
        }
    }
}

/// Qué cambió desde la última vez que se leyó el hilo.
#[derive(PartialEq, Clone, Default)]
struct Firma {
    key: Option<ThreadKey>,
    hilo: usize,
    pedidos: usize,
    items: (usize, usize),
    cuando: String,
}

impl Firma {
    fn de(key: Option<&ThreadKey>, p: Option<&Projection>) -> Self {
        let mut f = Firma {
            key: key.cloned(),
            ..Firma::default()
        };
        if let Some(p) = p {
            f.hilo = Arc::as_ptr(&p.thread) as usize;
            let todos = p.runtime_requests.iter();
            f.pedidos = todos.fold(p.runtime_requests.len(), |n, r| {
                n.rotate_left(5) ^ Arc::as_ptr(r) as usize
            });
            let ultimo = p.turn_items.last();
            f.items = (
                p.turn_items.len(),
                ultimo.map_or(0, |i| Arc::as_ptr(i) as usize),
            );
            f.cuando = p.updated_at.clone();
        }
        f
    }
}

/// Un subagente que corre adentro del proveedor: no recibe mensajes.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Interno {
    pub estado: String,
    pub desde: Option<i64>,
    pub hasta: Option<i64>,
}

#[derive(Default)]
pub struct Pedidos {
    firma: Firma,
    pub propios: Requests,
    pub hijos: Vec<ChildRequests>,
    /// Los subagentes del hilo que esperan algo.
    pub esperan: Vec<Asking>,
    leyendo: bool,
    releer: Option<f64>,
    /// El hilo que lanzó a este, y su título.
    pub padre: Option<(ThreadKey, String)>,
    pub interno: Option<Interno>,
    preguntas: HashMap<Clave, Contestando>,
    secretos: HashMap<Clave, Vec<SecretInput>>,
    /// Los valores que se están entregando, para devolverlos a su campo si no llegan.
    viajan: HashMap<Clave, Arc<Mutex<Vec<SecretString>>>>,
    /// El motivo que se mandó al rechazar, que vuelve al borrador si no llega.
    motivos: HashMap<Clave, String>,
    pub mandando: HashSet<Clave>,
    /// Contestados, aunque el hilo todavía no lo muestre.
    hechos: HashSet<Clave>,
    pub errores: HashMap<Clave, String>,
    /// La aprobación con las otras opciones desplegadas.
    pub menu: Option<Clave>,
    vistos: HashSet<Clave>,
    retenidos: HashSet<Clave>,
    tecleo: Option<f64>,
    /// La pregunta que tuvo el foco por última vez.
    enfocada: Option<(Clave, usize)>,
}

impl Pedidos {
    pub fn escondido(&self, c: &Clave) -> bool {
        self.hechos.contains(c) || self.retenidos.contains(c)
    }

    pub fn contestando(&self, c: &Clave) -> Option<&Contestando> {
        self.preguntas.get(c)
    }

    pub fn campos(&self, c: &Clave) -> &[SecretInput] {
        self.secretos.get(c).map_or(&[], Vec::as_slice)
    }

    fn campo(&mut self, c: &Clave, n: usize) -> Option<&mut SecretInput> {
        self.secretos.get_mut(c)?.get_mut(n)
    }

    pub fn esta_mandando(&self, c: &Clave) -> bool {
        self.mandando.contains(c)
    }

    /// Antes de una captura.
    pub fn tapar(&mut self) {
        let campos = self.secretos.values_mut().flatten();
        // `conceal` de Rune no sirve: cambia el valor por los puntos.
        campos.for_each(|c| c.set_revealed(false));
    }

    /// `child` espera algo, o lo espera uno que lanzó él.
    pub fn espera(&self, hijo: &str) -> bool {
        let mut todos = self.esperan.iter();
        todos.any(|a| *a.through == *hijo || *a.thread == *hijo)
    }

    /// Se escribió en el compositor.
    pub fn tecleo(&mut self, ahora: f64) {
        self.tecleo = Some(ahora);
    }

    fn soltar(&mut self) -> bool {
        self.tecleo = None;
        !std::mem::take(&mut self.retenidos).is_empty()
    }
}

/// Quién lanzó este hilo, si es un subagente. `threadRelationships.ts` de T3.
fn padre(key: &ThreadKey, p: &Projection) -> Option<ThreadKey> {
    let linaje = &p.thread["lineage"];
    if linaje["relationshipToParent"] == "subagent"
        && let Some(id) = linaje["parentThreadId"].as_str()
    {
        return Some(ThreadKey {
            environment: key.environment.clone(),
            thread: id.into(),
        });
    }
    let otro = &p.thread["delegatedFrom"];
    Some(ThreadKey {
        environment: otro["environmentId"].as_str()?.into(),
        thread: otro["threadId"].as_str()?.into(),
    })
}

/// `deriveProviderSubagentStatus`.
fn interno(p: &Projection) -> Option<Interno> {
    let suyo = p.thread["creationSource"] == "provider"
        && p.thread["lineage"]["relationshipToParent"] == "subagent";
    if !suyo {
        return None;
    }
    let nodo = p
        .nodes
        .iter()
        .rfind(|n| n["kind"] == "root_turn" && n["runId"].is_null());
    let hora = |c: &str| nodo.and_then(|n| time::parse(n[c].as_str()?));
    Some(Interno {
        estado: nodo
            .and_then(|n| n["status"].as_str())
            .unwrap_or_default()
            .to_owned(),
        desde: hora("startedAt"),
        hasta: hora("completedAt"),
    })
}

fn nadie() -> Clave {
    let key = ThreadKey {
        environment: "".into(),
        thread: "".into(),
    };
    (key, String::new())
}

fn listo() -> Receipt {
    Receipt {
        value: Value::Null,
        recovered: false,
    }
}

/// Los valores juntos, solo mientras dura `hacer`.
fn exponer<R>(faltan: &[SecretString], van: &[&str], hacer: &mut dyn FnMut(&[&str]) -> R) -> R {
    match faltan.split_first() {
        None => hacer(van),
        Some((uno, resto)) => uno.expose_secret(|v| {
            let mut van = van.to_vec();
            van.push(v);
            exponer(resto, &van, hacer)
        }),
    }
}

impl App {
    /// Las preguntas que ocupan el lugar del compositor.
    pub fn pregunta(&self) -> Option<(Clave, &Questions)> {
        let key = self.activo.as_ref()?;
        let q = self.ped.propios.questions.first()?;
        let clave = (key.clone(), q.id.clone());
        let hay = !self.ped.escondido(&clave) && self.ped.preguntas.contains_key(&clave);
        (hay && !q.questions.is_empty()).then_some((clave, q))
    }

    fn pregunta_mut(&mut self) -> Option<(Clave, Questions, &mut Contestando)> {
        let (clave, q) = self.pregunta().map(|(c, q)| (c, q.clone()))?;
        let c = self.ped.preguntas.get_mut(&clave)?;
        Some((clave, q, c))
    }

    /// El texto de la pregunta que se ve. Si no hay ninguna, uno que no se usa.
    pub fn respuesta_mut(&mut self) -> &mut TextEdit {
        let clave = self.pregunta().map(|(c, _)| c);
        // Sin pregunta a la vista el campo no se dibuja: esto no lo usa nadie.
        &mut self
            .ped
            .preguntas
            .entry(clave.unwrap_or_else(nadie))
            .or_default()
            .campo
    }

    /// La primera aprobación propia a la vista: mandar un mensaje la rechaza.
    pub fn aprobacion_abierta(&self) -> Option<&Approval> {
        let key = self.activo.as_ref()?;
        let mut todas = self.ped.propios.approvals.iter();
        todas.find(|a| !self.ped.escondido(&(key.clone(), a.id.clone())))
    }

    /// Por qué no se puede contestar un pedido ahora. Un agente apagado no lo impide: el que preguntó
    /// sigue esperando.
    pub fn no_contesta(&self, key: &ThreadKey) -> Option<Traba> {
        let traba = self.comp.traba(key)?;
        (!matches!(traba, Traba::Agente(_))).then_some(traba)
    }

    fn empezar(&mut self, clave: &Clave) -> bool {
        if self.no_contesta(&clave.0).is_some() || !self.ped.mandando.insert(clave.clone()) {
            return false;
        }
        self.ped.errores.remove(clave);
        true
    }

    // ---- aprobaciones ----

    pub fn aprobacion(&self, clave: &Clave) -> Option<&Approval> {
        let propias = self.ped.propios.approvals.iter();
        let ajenas = self.ped.hijos.iter();
        let ajenas = ajenas
            .filter(|h| *h.thread == *clave.0.thread)
            .flat_map(|h| &h.requests.approvals);
        let suyas = (self.activo.as_ref() == Some(&clave.0)).then_some(propias);
        suyas
            .into_iter()
            .flatten()
            .chain(ajenas)
            .find(|a| a.id == clave.1)
    }

    pub fn decidir(&mut self, clave: &Clave, decision: Decision, por: Option<String>) {
        self.ped.menu = None;
        let Some(a) = self.aprobacion(clave).cloned() else {
            return;
        };
        let ofrece = a.options.iter().any(|o| o.decision == decision);
        if !a.answerable || !ofrece || !self.empezar(clave) {
            return;
        }
        if let Some(m) = &por {
            self.ped.motivos.insert(clave.clone(), m.clone());
        }
        let hilo = clave.0.thread.clone();
        self.comp
            .pedir(&clave.0, Que::Pedido(clave.1.clone()), move |s| {
                s.decide(&hilo, &a, decision, por.as_deref())
            });
    }

    pub fn mas_opciones(&mut self, clave: Clave, tx: &mut Tx) {
        let otra = self.ped.menu.as_ref() != Some(&clave);
        self.comp.menu = None;
        self.ped.menu = None;
        if otra {
            self.abrir_menu(Menu::Aprobacion, tx);
            self.ped.menu = Some(clave);
        }
    }

    // ---- preguntas ----

    pub fn elegir_respuesta(&mut self, opcion: usize, tx: &mut Tx) {
        let ahora = self.reloj;
        let Some((clave, q, c)) = self.pregunta_mut() else {
            return;
        };
        let una = &q.questions[c.cual];
        if opcion >= una.choices.len() {
            return;
        }
        if self.ped.esta_mandando(&clave) || self.no_contesta(&clave.0).is_some() || !q.answerable {
            return;
        }
        let Some(c) = self.ped.preguntas.get_mut(&clave) else {
            return;
        };
        // Lo que se había escrito es del usuario: vuelve al borrador del hilo.
        let propio = c.propio(una);
        c.dadas
            .entry(una.id.clone())
            .or_default()
            .toggle(una, opcion);
        c.campo.replace_text(String::new());
        if !una.multiple {
            c.avanzar = Some(ahora + AVANZAR);
            tx.wake_after_key(DESPERTAR, Duration::from_secs_f64(AVANZAR + 0.01));
        }
        self.ped.errores.remove(&clave);
        if let Some(texto) = propio {
            self.escrito_mut().devolver(&texto);
            self.comp.guardar();
        }
    }

    /// Se escribió en el campo de la respuesta.
    pub fn respondio(&mut self) {
        let Some((clave, q, c)) = self.pregunta_mut() else {
            return;
        };
        let una = &q.questions[c.cual];
        let texto = c.campo.text.clone();
        c.avanzar = None;
        c.dadas.entry(una.id.clone()).or_default().write(texto);
        self.ped.errores.remove(&clave);
    }

    /// Pasa a la siguiente o, en la última, las manda.
    pub fn seguir_preguntas(&mut self) {
        let Some((clave, q, c)) = self.pregunta_mut() else {
            return;
        };
        c.avanzar = None;
        if !c.se_puede_seguir(&q) || !q.answerable {
            return;
        }
        if c.cual + 1 < q.questions.len() {
            let otra = c.cual + 1;
            c.ir(&q, otra);
            return;
        }
        let dadas = c.dadas.clone();
        let sigue = self.comp.datos.eleccion.clone();
        if !self.empezar(&clave) {
            return;
        }
        let hilo = clave.0.thread.clone();
        self.comp
            .pedir(&clave.0, Que::Pedido(clave.1.clone()), move |s| {
                s.answer(&hilo, &q, &dadas, sigue.as_ref())
            });
    }

    pub fn volver_pregunta(&mut self) {
        if let Some((clave, q, c)) = self.pregunta_mut()
            && c.cual > 0
        {
            let otra = c.cual - 1;
            c.ir(&q, otra);
            self.ped.errores.remove(&clave);
        }
    }

    pub fn plegar_pregunta(&mut self) {
        if let Some((_, _, c)) = self.pregunta_mut() {
            c.plegada = !c.plegada;
        }
    }

    pub fn descartar_pregunta(&mut self) {
        let Some((clave, q)) = self.pregunta().map(|(c, q)| (c, q.clone())) else {
            return;
        };
        if !q.dismissible || !self.empezar(&clave) {
            return;
        }
        self.devolver_respuesta(&clave, &q);
        let hilo = clave.0.thread.clone();
        self.comp
            .pedir(&clave.0, Que::Pedido(clave.1.clone()), move |s| {
                s.dismiss(&hilo, &q)
            });
    }

    /// Lo que se había escrito para una tanda que ya no se va a contestar vuelve al borrador.
    fn devolver_respuesta(&mut self, clave: &Clave, q: &Questions) {
        let Some(c) = self.ped.preguntas.get_mut(clave) else {
            return;
        };
        let textos: Vec<String> = q.questions.iter().filter_map(|u| c.propio(u)).collect();
        for una in &q.questions {
            c.dadas.insert(una.id.clone(), una.start());
        }
        c.ir(q, c.cual);
        if !textos.is_empty() {
            self.comp
                .estado_mut(Some(&clave.0))
                .devolver(&textos.join("\n\n"));
            self.comp.guardar();
        }
    }

    // ---- secretos ----

    pub fn campo_secreto(&mut self, clave: &Clave, n: usize) -> Option<&mut SecretInput> {
        self.ped.campo(clave, n)
    }

    pub fn mostrar_secreto(&mut self, clave: &Clave, n: usize) {
        if let Some(c) = self.ped.campo(clave, n) {
            c.toggle_visibility();
        }
    }

    pub fn cambio_secreto(&mut self, clave: &Clave) {
        self.ped.errores.remove(clave);
    }

    fn secreto(&self, clave: &Clave) -> Option<SecretRequest> {
        let propios = (self.activo.as_ref() == Some(&clave.0)).then_some(&self.ped.propios);
        let hijos = self.ped.hijos.iter();
        let ajenos = hijos
            .filter(|h| *h.thread == *clave.0.thread)
            .map(|h| &h.requests);
        let mut todos = propios.into_iter().chain(ajenos).flat_map(|r| &r.secrets);
        todos.find(|s| s.item == clave.1).cloned()
    }

    pub fn secreto_completo(&self, clave: &Clave, r: &SecretRequest) -> bool {
        let campos = self.ped.campos(clave).iter();
        let llenos: Vec<bool> = campos
            .map(|c| c.expose_secret(|v| !v.trim().is_empty()))
            .collect();
        r.is_complete(&llenos)
    }

    pub fn entregar_secreto(&mut self, clave: &Clave) {
        let Some(r) = self.secreto(clave) else { return };
        if !self.secreto_completo(clave, &r) || !self.empezar(clave) {
            return;
        }
        let campos = self.ped.secretos.get_mut(clave).into_iter().flatten();
        // El campo queda vacío ya: ni el dibujo ni una captura lo tienen mientras viaja.
        let valores: Vec<SecretString> = campos.map(SecretInput::take_secret).collect();
        let valores = Arc::new(Mutex::new(valores));
        self.ped.viajan.insert(clave.clone(), valores.clone());
        let hilo = clave.0.thread.clone();
        self.comp
            .pedir(&clave.0, Que::Pedido(clave.1.clone()), move |s| {
                let valores = valores.lock().unwrap_or_else(PoisonError::into_inner);
                exponer(&valores, &[], &mut |v| s.give_secret(&hilo, &r, v)).map(|()| listo())
            });
    }

    pub fn negar_secreto(&mut self, clave: &Clave) {
        let Some(r) = self.secreto(clave) else { return };
        if !self.empezar(clave) {
            return;
        }
        let campos = self.ped.secretos.get_mut(clave).into_iter().flatten();
        campos.for_each(SecretInput::clear_and_hide);
        let hilo = clave.0.thread.clone();
        self.comp
            .pedir(&clave.0, Que::Pedido(clave.1.clone()), move |s| {
                s.decline_secret(&hilo, &r).map(|()| listo())
            });
    }

    // ---- lo que contesta el servidor ----

    pub fn termino_pedido(&mut self, clave: Clave, como: Result<(), Failure>) {
        self.ped.mandando.remove(&clave);
        let valores = self.ped.viajan.remove(&clave);
        let motivo = self.ped.motivos.remove(&clave);
        let Err(por) = como else {
            self.ped.hechos.insert(clave);
            return;
        };
        if let (Some(v), Some(campos)) = (valores, self.ped.secretos.get_mut(&clave)) {
            let mut v = v.lock().unwrap_or_else(PoisonError::into_inner);
            for (campo, valor) in campos.iter_mut().zip(v.drain(..)) {
                // Sin pisar lo que se haya escrito mientras tanto.
                if campo.is_empty() {
                    campo.replace(valor);
                }
            }
        }
        if let Some(m) = motivo {
            self.comp.estado_mut(Some(&clave.0)).devolver(&m);
            self.comp.guardar();
        }
        self.ped.errores.insert(clave, por.to_string());
    }

    // ---- subagentes ----

    /// Abre un hilo aunque no tenga fila en la barra, que es donde están los subagentes.
    pub fn ir_al_hilo(&mut self, key: ThreadKey, tx: &mut Tx) {
        if self.activo.as_ref() != Some(&key) {
            self.poner_activo(key);
            self.volver_a_su_lugar(false, tx);
            self.anotar(tx);
        }
        if self.volver_a_la_terminal(tx) {
        } else if self.con_dedo() {
            // Si se había quedado en el mensaje, en el celular se levanta el teclado.
            tx.blur();
        } else {
            self.enfocar(tx);
        }
        tx.request_poll();
    }

    /// El foco va a donde se escribe: la respuesta, si hay una pregunta, o el mensaje.
    pub fn enfocar(&mut self, tx: &mut Tx) {
        let libre = self.pregunta().and_then(|(clave, q)| {
            let c = self.ped.contestando(&clave)?;
            Some(q.questions.get(c.cual)?.free_text)
        });
        match libre {
            Some(true) => tx.focus_when_shown(RESPONDER, false),
            Some(false) => {}
            None if self.con_dedo() => {}
            None => tx.focus_when_shown(ESCRIBIR, false),
        }
    }

    pub fn abrir_subagente(&mut self, hijo: &str, tx: &mut Tx) {
        let Some(key) = self.activo.clone() else {
            return;
        };
        // Puede correr en otro servidor.
        let afuera = self.abierto().and_then(|a| {
            let items = a.proyeccion.as_ref()?.turn_items.iter();
            let mut lejos = items.map(|i| &i["remoteChild"]);
            let suyo = lejos.find(|r| r["threadId"] == hijo)?;
            suyo["environmentId"].as_str().map(Arc::from)
        });
        let destino = ThreadKey {
            environment: afuera.unwrap_or(key.environment),
            thread: hijo.into(),
        };
        if !self.conoce(&destino.environment) {
            self.escrito_mut().error =
                Some("That subagent runs on a server that is not paired with this app.".into());
            return;
        }
        self.ir_al_hilo(destino, tx);
    }

    pub fn volver_al_padre(&mut self, tx: &mut Tx) {
        let Some((key, _)) = self.ped.padre.clone() else {
            return;
        };
        if self.conoce(&key.environment) {
            self.ir_al_hilo(key, tx);
        } else {
            self.escrito_mut().error =
                Some("The parent thread is on a server that is not paired with this app.".into());
        }
    }

    /// El próximo hilo de la barra que espera algo del usuario, después del que se ve. Si no hay
    /// ninguno, uno que terminó y no se abrió. Atajo propio de T4: T3 no tiene.
    pub fn siguiente_que_me_necesita(&mut self, tx: &mut Tx) -> bool {
        let desde = [
            self.activo.clone(),
            self.ped.padre.as_ref().map(|(k, _)| k.clone()),
        ];
        let filas: Vec<_> = self
            .barra
            .lado
            .shelves
            .iter()
            .flat_map(|s| &s.rows)
            .collect();
        let aca = desde
            .iter()
            .flatten()
            .find_map(|k| filas.iter().position(|r| r.key == *k));
        let despues = aca.map_or(0, |n| n + 1);
        let en_orden = || filas[despues..].iter().chain(&filas[..despues]);
        let espera = |s: Status| {
            use Status::*;
            matches!(s, Approval | Input | Action | Request)
        };
        let otro = |k: &ThreadKey| Some(k) != self.activo.as_ref();
        let elegido = en_orden()
            .find(|r| espera(r.status) && otro(&r.key))
            .or_else(|| {
                en_orden().find(|r| {
                    let guardado = matches!(r.section, Section::Snoozed | Section::Settled);
                    r.unread && !guardado && otro(&r.key)
                })
            })
            .map(|r| r.key.clone());
        let Some(key) = elegido else { return false };
        self.abrir(&key, tx);
        self.enfocar(tx);
        true
    }

    // ---- teclado ----

    /// Dentro del campo de la respuesta, antes que el editor.
    pub fn tecla_al_responder(&mut self, ev: &KeyEvent, tx: &mut Tx) -> bool {
        if ev.key == Key::Escape {
            return self.parar_si_se_puede()
                || self.comp.menu.is_none() && self.atras_desde_un_campo(tx);
        }
        if ev.key == Key::Enter && ev.mods.cmd {
            if !tx.key_repeat() {
                self.seguir_preguntas();
            }
            return true;
        }
        let solo_alt = ev.mods.alt && !ev.mods.ctrl;
        let solo_ctrl = ev.mods.ctrl && !ev.mods.alt;
        if ev.mods.cmd || ev.mods.shift || !(solo_alt || solo_ctrl) {
            return false;
        }
        // En algunos teclados ⌥ con un número escribe un signo: que lo escriba.
        if solo_alt
            && let Key::Text(t) = &ev.key
            && let [b] = t.as_bytes()
            && b.is_ascii_punctuation()
        {
            return false;
        }
        let Some(n) = digito(ev, tx) else {
            return false;
        };
        if self.opciones_a_la_vista() < n {
            return false;
        }
        if !tx.key_repeat() {
            self.elegir_respuesta(n - 1, tx);
        }
        true
    }

    fn opciones_a_la_vista(&self) -> usize {
        self.pregunta().map_or(0, |(clave, q)| {
            let c = self.ped.contestando(&clave).filter(|c| !c.plegada);
            c.and_then(|c| q.questions.get(c.cual))
                .map_or(0, |u| u.choices.len().min(9))
        })
    }

    pub fn parar_si_se_puede(&mut self) -> bool {
        let puede =
            self.escape_frena() && self.comp.menu.is_none() && self.comp.datos.turno.can_interrupt;
        if puede {
            self.parar();
        }
        puede
    }

    /// Fuera de cualquier campo, mientras hay una pregunta. `None`: no es para la pregunta.
    pub fn atajo_de_pregunta(&mut self, ev: &KeyEvent, tx: &mut Tx) -> Option<bool> {
        let (clave, q) = self.pregunta()?;
        let libre = {
            let c = self.ped.contestando(&clave)?;
            q.questions.get(c.cual)?.free_text
        };
        if self.comp.menu.is_some() || ev.mods.cmd || ev.mods.ctrl {
            return None;
        }
        match &ev.key {
            Key::Escape => Some(self.parar_si_se_puede()),
            Key::Enter => {
                if !tx.key_repeat() {
                    self.seguir_preguntas();
                }
                Some(true)
            }
            Key::Text(t) => {
                let numero = t.parse::<usize>().ok().filter(|n| *n > 0);
                if let Some(n) = numero.filter(|n| !ev.mods.alt && *n <= self.opciones_a_la_vista())
                {
                    if !tx.key_repeat() {
                        self.elegir_respuesta(n - 1, tx);
                    }
                } else if libre && !t.trim().is_empty() {
                    let campo = self.respuesta_mut();
                    let fin = campo.text.len();
                    campo.set_caret(fin);
                    campo.insert(t);
                    self.respondio();
                    tx.focus(RESPONDER, false);
                }
                // Escribir no va al mensaje mientras lo que se ve es la pregunta.
                Some(true)
            }
            _ => None,
        }
    }

    /// Hay un secreto a la vista: lo que se escriba sin elegir dónde no va a ningún lado, porque podría
    /// ser el secreto y terminar en el borrador.
    pub fn espera_un_secreto(&self) -> bool {
        self.comp.nombra.clave.is_some() || self.secretos_a_la_vista().next().is_some()
    }

    fn secretos_a_la_vista(&self) -> impl Iterator<Item = Clave> {
        let key = self.activo.clone();
        let entorno = key.as_ref().map(|k| k.environment.clone());
        let propios = self.ped.propios.secrets.iter();
        let propios = propios.filter_map(move |s| Some((key.clone()?, s.item.clone())));
        let ajenos = self.ped.hijos.iter().flat_map(move |h| {
            let key = ThreadKey {
                environment: entorno.clone().unwrap_or_else(|| "".into()),
                thread: h.thread.as_str().into(),
            };
            let suyos = h.requests.secrets.iter();
            suyos.map(move |s| (key.clone(), s.item.clone()))
        });
        propios.chain(ajenos).filter(|c| !self.ped.escondido(c))
    }
}

/// El número de una tecla con ⌥ o ⌃, esté donde esté en el teclado.
fn digito(ev: &KeyEvent, tx: &Tx) -> Option<usize> {
    use PhysicalKeyCode::*;
    if let Some(fisica) = tx.physical_key() {
        let todas = [
            Digit1, Digit2, Digit3, Digit4, Digit5, Digit6, Digit7, Digit8, Digit9,
        ];
        return todas.iter().position(|d| *d == fisica).map(|n| n + 1);
    }
    let letra = match &ev.key {
        Key::Text(t) => t.chars().next(),
        _ => None,
    };
    let n = tx.key_base().or(letra)?.to_digit(10)?;
    (n > 0).then_some(n as usize)
}

impl Pedidos {
    /// Lo que pide un hilo, con el campo de cada secreto.
    fn preparar_secretos(&mut self, key: &ThreadKey, pedidos: &[SecretRequest]) {
        for s in pedidos {
            let campos = || {
                let todos = s.fields.iter();
                todos
                    .map(|f| {
                        let mut c = SecretInput::empty();
                        c.set_revealed(!f.hidden);
                        c
                    })
                    .collect()
            };
            self.secretos
                .entry((key.clone(), s.item.clone()))
                .or_insert_with(campos);
        }
    }
}

/// Lo que le toca a los pedidos en cada vuelta. `lista`: cambió la lista de hilos.
pub fn poll(s: &mut App, lista: bool, tx: &mut Tx) -> bool {
    let mut cambio = false;
    for (clave, como) in std::mem::take(&mut s.comp.pedidos) {
        s.termino_pedido(clave, como);
        cambio = true;
    }
    for (key, como) in std::mem::take(&mut s.comp.hijos) {
        if s.activo.as_ref() != Some(&key) {
            continue;
        }
        s.ped.leyendo = false;
        s.ped.releer = (!s.ped.esperan.is_empty()).then_some(s.reloj + RELEER);
        if let Ok(hijos) = como {
            for h in &hijos {
                let suya = ThreadKey {
                    environment: key.environment.clone(),
                    thread: h.thread.as_str().into(),
                };
                s.ped.preparar_secretos(&suya, &h.requests.secrets);
            }
            cambio |= s.ped.hijos != hijos;
            s.ped.hijos = hijos;
        }
    }
    let enfocado = tx.focused().map(str::to_owned);
    let (cambio_hilo, otro) = leer_hilo(s, enfocado.as_deref(), tx);
    cambio |= cambio_hilo;
    if lista || otro {
        cambio |= mirar_familia(s);
    }
    pedir_hijos(s);
    // Lo que vence solo: pasar de pregunta, soltar lo retenido, volver a leer a los subagentes.
    if let Some((_, _, c)) = s.pregunta_mut()
        && c.avanzar.is_some_and(|t| t <= s.reloj)
    {
        s.seguir_preguntas();
        cambio = true;
    }
    let quieto = s.ped.tecleo.is_none_or(|t| s.reloj >= t + PAUSA);
    if quieto || enfocado.as_deref() != Some(ESCRIBIR) {
        cambio |= s.ped.soltar();
    }
    let avanza = s.pregunta_mut().and_then(|(_, _, c)| c.avanzar);
    let retenido = (!s.ped.retenidos.is_empty()).then_some(s.ped.tecleo.map(|t| t + PAUSA));
    let vence = [avanza, retenido.flatten(), s.ped.releer];
    let proximo = vence.into_iter().flatten().filter(|t| *t > s.reloj);
    if let Some(t) = proximo.min_by(f64::total_cmp) {
        tx.wake_after_key(DESPERTAR, Duration::from_secs_f64(t - s.reloj + 0.01));
    }
    mover_foco(s, enfocado.as_deref(), tx);
    cambio
}

/// El foco acompaña a la caja que se ve: la de la pregunta o la del mensaje.
fn mover_foco(s: &mut App, enfocado: Option<&str>, tx: &mut Tx) {
    let ahora = s.pregunta().and_then(|(clave, _)| {
        let cual = s.ped.contestando(&clave)?.cual;
        Some((clave, cual))
    });
    let hay = ahora.is_some();
    let otra = hay && ahora != s.ped.enfocada;
    let antes = std::mem::replace(&mut s.ped.enfocada, ahora);
    // Si avanzó dentro de la misma tanda se la está contestando, aunque el foco esté en la barra.
    let avanzo = antes
        .zip(s.ped.enfocada.as_ref())
        .is_some_and(|(a, b)| a.0 == b.0);
    // Con el dedo, solo si ya se estaba escribiendo: si no, el teclado sale solo.
    let suyo = match enfocado {
        Some(f) => avanzo || f == ESCRIBIR || f == RESPONDER,
        None => !s.con_dedo(),
    };
    if otra && suyo || hay && enfocado == Some(ESCRIBIR) || !hay && enfocado == Some(RESPONDER) {
        s.enfocar(tx);
    }
}

/// Vuelve a leer los pedidos si el hilo cambió. Dice si cambió algo, y si es otro hilo.
fn leer_hilo(s: &mut App, enfocado: Option<&str>, tx: &mut Tx) -> (bool, bool) {
    let p = s.abierto().and_then(|a| a.proyeccion.as_ref());
    let firma = Firma::de(s.activo.as_ref(), p);
    if firma == s.ped.firma {
        return (false, false);
    }
    let otro = firma.key != s.ped.firma.key;
    let nuevos = p.map(Requests::read).unwrap_or_default();
    let datos = s.activo.as_ref().zip(p);
    let padre = datos.and_then(|(k, p)| padre(k, p));
    let interno = datos.and_then(|(_, p)| interno(p));
    s.ped.firma = firma;
    s.ped.interno = interno;
    s.ped.padre = padre.map(|k| {
        let titulo = s.titulo(&k).unwrap_or_else(|| "Parent thread".to_owned());
        (k, titulo)
    });
    if otro {
        // Un secreto a medio escribir no espera en un hilo que no se ve.
        let viajan = &s.ped.viajan;
        s.ped.secretos.retain(|c, _| viajan.contains_key(c));
        s.ped.hijos.clear();
        s.ped.esperan.clear();
        s.ped.leyendo = false;
        s.ped.releer = None;
        s.ped.retenidos.clear();
        s.ped.menu = None;
    }
    let Some(key) = s.activo.clone() else {
        s.ped.propios = Requests::default();
        return (true, otro);
    };
    let viejos = std::mem::replace(&mut s.ped.propios, nuevos);
    s.ped
        .preparar_secretos(&key, &s.ped.propios.secrets.clone());
    let propios = &s.ped.propios;
    let ids: Vec<Clave> = propios
        .approvals
        .iter()
        .map(|a| &a.id)
        .chain(propios.questions.iter().map(|q| &q.id))
        .chain(propios.secrets.iter().map(|s| &s.item))
        .map(|id| (key.clone(), id.clone()))
        .collect();
    let escribiendo =
        enfocado == Some(ESCRIBIR) && s.ped.tecleo.is_some_and(|t| s.reloj < t + PAUSA);
    for id in &ids {
        if s.ped.vistos.insert(id.clone()) && escribiendo && !otro {
            s.ped.retenidos.insert(id.clone());
        }
    }
    s.ped.retenidos.retain(|c| ids.contains(c));
    // Lo que ya no se pide se olvida. Una pregunta que terminó en otro lado devuelve lo escrito.
    if !otro {
        for q in &viejos.questions {
            let clave = (key.clone(), q.id.clone());
            if !ids.contains(&clave) && !s.ped.hechos.contains(&clave) {
                s.devolver_respuesta(&clave, q);
            }
        }
    }
    let sigue = |c: &Clave| c.0 != key || ids.contains(c);
    s.ped.preguntas.retain(|c, _| sigue(c));
    s.ped.secretos.retain(|c, _| sigue(c));
    s.ped.errores.retain(|c, _| sigue(c));
    s.ped.hechos.retain(sigue);
    if s.ped.menu.as_ref().is_some_and(|c| !sigue(c)) {
        s.ped.menu = None;
        s.cerrar_menu(tx);
    }
    for q in &s.ped.propios.questions {
        let nueva = || Contestando::nueva(q);
        s.ped
            .preguntas
            .entry((key.clone(), q.id.clone()))
            .or_insert_with(nueva);
    }
    (true, otro)
}

/// Qué subagentes esperan algo, según la lista de hilos.
fn mirar_familia(s: &mut App) -> bool {
    let Some(key) = s.activo.clone() else {
        return false;
    };
    if let Some((k, titulo)) = &s.ped.padre
        && let Some(t) = s.titulo(k)
        && t != *titulo
    {
        s.ped.padre = Some((k.clone(), t));
    }
    let esperan = s.esperan(&key);
    if esperan == s.ped.esperan {
        return false;
    }
    let siguen: HashSet<&str> = esperan.iter().map(|a| &*a.thread).collect();
    // El que ya no espera se va enseguida, sin aguardar a leerlo de nuevo.
    s.ped.hijos.retain(|h| siguen.contains(h.thread.as_str()));
    let hijos = |c: &Clave| c.0 == key || siguen.contains(&*c.0.thread);
    s.ped.secretos.retain(|c, _| hijos(c));
    s.ped.errores.retain(|c, _| hijos(c));
    if s.ped.menu.as_ref().is_some_and(|c| !hijos(c)) {
        s.ped.menu = None;
        s.comp.menu = None;
    }
    s.ped.releer = (!esperan.is_empty()).then_some(f64::MIN);
    s.ped.esperan = esperan;
    true
}

fn pedir_hijos(s: &mut App) {
    let Some(key) = s.activo.clone() else { return };
    let toca = s.ped.releer.is_some_and(|t| t <= s.reloj);
    if !toca || s.ped.leyendo || s.comp.traba(&key) == Some(Traba::SinConexion) {
        return;
    }
    let hilos = s.ped.esperan.iter();
    let hilos = hilos
        .map(|a| (a.thread.to_string(), a.title.clone()))
        .collect();
    s.ped.releer = None;
    s.ped.leyendo = s.comp.averiguar(
        &key,
        Tarea::Hijos {
            padre: key.clone(),
            hilos,
        },
    );
}
