//! Cuándo avisar que un hilo terminó, falló o pide algo, y por dónde.
//!
//! ```text
//!   t3-state ──(Alerts)──► Avisos::recibir ──► Puerta (¿es nuevo?) ──► donde (¿hace falta?)
//!                                                                       ├─ Nada: se lo está mirando
//!                                                                       ├─ EnLaApp: un cartel
//!                                                                       └─ Sistema: rune-notify
//! ```
//!
//! Las reglas son las de `apps/web/src/components/ThreadNotificationCoordinator{.logic.ts,.tsx}` de
//! T3 Code (MIT). El sistema solo se usa con la app abierta en una ventana: ni las pruebas ni las
//! capturas avisan ni piden permiso.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use rune::{Tx, WakeKey, Waker};
use t3_state::shell::alert::{Alert, Alerts};
use t3_state::sidebar::{Status, ThreadKey};

use crate::ajustes::{Avisar, Preferencias};
use crate::app::App;
use crate::guardia;

/// Un turno que contesta a algo de fondo puede tener otro pegado: se espera a ver si sigue
/// (`RELEASED_COMPLETION_GRACE_MS`).
const GRACIA: i64 = 5_000;
/// Cuánto se ve un cartel, desde que se lo pudo ver.
const CARTEL: f64 = 6.0;
const CARTELES: usize = 3;
const DESPERTAR: WakeKey = WakeKey::new(0x7434_0012);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Clase {
    Pide,
    Termino,
}

#[derive(Clone, Copy)]
struct Espera {
    at: i64,
    /// Cuándo avisar. Nada: el servidor no está al día y no se sabe si siguió.
    vence: Option<i64>,
}

/// Decide qué es nuevo en un servidor (`createThreadNotificationGate`).
#[derive(Default)]
struct Puerta {
    /// El final más nuevo que ya se avisó, o que se dejó pasar a propósito.
    tratado: HashMap<Arc<str>, i64>,
    esperas: HashMap<Arc<str>, Espera>,
    /// Los pedidos vistos desde la última vez que el hilo no pedía nada.
    vistos: HashMap<Arc<str>, HashSet<String>>,
}

impl Puerta {
    fn es_viejo(&self, id: &str, at: i64) -> bool {
        self.tratado.get(id).is_some_and(|t| at <= *t)
    }

    fn pide_algo_nuevo(&mut self, antes: Option<&Alert>, ahora: &Alert) -> bool {
        let Some(pide) = &ahora.attention else {
            self.vistos.remove(&ahora.thread);
            return false;
        };
        if !ahora.has_request {
            return antes.and_then(|a| a.attention.as_ref()) != Some(pide);
        }
        let vistos = self.vistos.entry(ahora.thread.clone()).or_default();
        vistos.insert(pide.clone())
    }

    fn observar(&mut self, antes: Option<&Alert>, ahora: &Alert, ms: i64) -> Option<Clase> {
        let id = &ahora.thread;
        let callado = ahora.quiet || ahora.snoozed;
        // La espera sigue mientras el final sea el mismo. Cualquier otra cosa la corta.
        if let Some(e) = self.esperas.get_mut(id)
            && Some(e.at) == ahora.completed
            && !callado
        {
            e.vence.get_or_insert(ms + GRACIA);
            return None;
        }
        self.esperas.remove(id);
        if (antes.is_none() || callado)
            && let Some(at) = ahora.completed
            && !self.es_viejo(id, at)
        {
            self.tratado.insert(id.clone(), at);
        }
        let nuevo = self.pide_algo_nuevo(antes, ahora);
        antes?;
        if nuevo {
            return Some(Clase::Pide);
        }
        let at = ahora.completed.filter(|at| !self.es_viejo(id, *at))?;
        if ahora.wake {
            let vence = Some(ms + GRACIA);
            self.esperas.insert(id.clone(), Espera { at, vence });
            return None;
        }
        self.tratado.insert(id.clone(), at);
        Some(Clase::Termino)
    }

    fn vencidas(&mut self, ms: i64) -> Vec<Arc<str>> {
        let Self {
            esperas, tratado, ..
        } = self;
        let mut ya = Vec::new();
        esperas.retain(|id, e| {
            let vencio = e.vence.is_some_and(|v| v <= ms);
            if vencio {
                tratado.insert(id.clone(), e.at);
                ya.push(id.clone());
            }
            !vencio
        });
        ya
    }

    fn pausar(&mut self) {
        self.esperas.values_mut().for_each(|e| e.vence = None);
    }

    fn quedan(&mut self, ids: &HashMap<Arc<str>, Alert>) {
        self.tratado.retain(|id, _| ids.contains_key(id));
        self.esperas.retain(|id, _| ids.contains_key(id));
        self.vistos.retain(|id, _| ids.contains_key(id));
    }
}

#[derive(Default)]
struct Entorno {
    antes: HashMap<Arc<str>, Alert>,
    puerta: Puerta,
    /// Se cortó: al volver se mira todo de nuevo contra lo que se sabía.
    volviendo: bool,
}

/// Lo que se le dice a la persona.
#[derive(Clone, Debug, PartialEq)]
pub struct Aviso {
    pub key: ThreadKey,
    pub clase: Clase,
    pub estado: Status,
    pub titulo: &'static str,
    /// El nombre del hilo.
    pub detalle: String,
    visitado: Option<i64>,
}

impl Aviso {
    fn de(entorno: &Arc<str>, a: &Alert, clase: Clase) -> Self {
        Self {
            key: ThreadKey {
                environment: entorno.clone(),
                thread: a.thread.clone(),
            },
            clase,
            estado: a.status,
            titulo: match (clase, a.status) {
                (Clase::Termino, _) => "Thread completed",
                (_, Status::Approval) => "Approval needed",
                (_, Status::Limited) => "Usage limit reached",
                (_, Status::Failed) => "Thread failed",
                (_, Status::Request) => "Guest request",
                _ => "Input needed",
            },
            detalle: crate::formato::una_linea(&a.title),
            visitado: a.visited,
        }
    }

    /// Uno por hilo: el nuevo reemplaza al anterior.
    fn id(&self) -> String {
        format!("{}:{}", self.key.environment, self.key.thread)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Donde {
    Nada,
    EnLaApp,
    Sistema,
}

/// `present`: a quien ya está mirando el hilo no se le avisa, y nada sale por donde se apagó.
fn donde(al_frente: bool, a_la_vista: bool, clase: Clase, p: &Preferencias) -> Donde {
    match (al_frente, a_la_vista) {
        (true, false) if p.in_app_notifications_enabled => Donde::EnLaApp,
        (false, _) if modo(clase, p).avisa() => Donde::Sistema,
        _ => Donde::Nada,
    }
}

/// "Only when a thread needs you" calla los finales, salvo adentro de la app.
fn modo(clase: Clase, p: &Preferencias) -> Avisar {
    match clase {
        // En el celular solo avisa cuando el agente pide algo, no cuando termina un hilo.
        Clase::Termino if p.notifications_only_when_needed || cfg!(target_os = "android") => {
            Avisar::Off
        }
        _ => p.notification_mode,
    }
}

/// Un sonido del sistema, sin esperar a que termine.
fn sonar(clase: Clase) {
    let cual = match clase {
        Clase::Pide => "/System/Library/Sounds/Ping.aiff",
        Clase::Termino => "/System/Library/Sounds/Glass.aiff",
    };
    std::thread::spawn(move || {
        // Si no se puede, el aviso ya se ve.
        let _ = std::process::Command::new("/usr/bin/afplay")
            .arg(cual)
            .status();
    });
}

pub struct Cartel {
    pub id: u64,
    pub aviso: Aviso,
    /// Empieza a correr cuando la app está al frente.
    hasta: Option<f64>,
}

/// Sin hilo: es un pedido de Eco, que se ve en cualquier pantalla.
type Clics = Arc<Mutex<Vec<Option<ThreadKey>>>>;

/// El aviso de los pedidos de Eco: el nuevo reemplaza al anterior.
const DE_ECO: &str = "eco";

#[derive(Default)]
pub struct Avisos {
    entornos: HashMap<Arc<str>, Entorno>,
    pub carteles: Vec<Cartel>,
    siguiente: u64,
    /// Los que muestra el sistema, y cuándo se había visitado el hilo.
    pendientes: HashMap<String, Option<i64>>,
    clics: Clics,
    /// Hay una ventana de verdad.
    ventana: bool,
    /// macOS muestra los avisos de este programa: solo si corre desde una app empaquetada.
    sistema: bool,
    /// Lo que se le habría mandado al sistema, y si la app está al frente.
    #[cfg(test)]
    pub mandados: Vec<Aviso>,
    #[cfg(test)]
    pub sonidos: Vec<Clase>,
    #[cfg(test)]
    pub al_frente: bool,
}

impl Avisos {
    /// Con la app en una ventana. No pide permiso: lo pide macOS con el primer aviso.
    pub fn encender(&mut self, avisar: Waker) {
        self.ventana = true;
        self.sistema = rune_notify::available();
        if !self.sistema {
            return;
        }
        let clics = self.clics.clone();
        rune_notify::on_click(move |c| {
            let hilo = c.get("server").zip(c.get("thread"));
            let key = hilo.map(|(e, h)| ThreadKey {
                environment: e.into(),
                thread: h.into(),
            });
            let mut clics = clics.lock().unwrap_or_else(PoisonError::into_inner);
            clics.push(key);
            drop(clics);
            avisar();
        });
    }

    /// Los que cuidan mientras la app está atrás: `guardia.rs`.
    pub fn de_guardia() -> Self {
        Self {
            ventana: true,
            sistema: rune_notify::available(),
            ..Self::default()
        }
    }

    /// Lo que haya cambiado, siempre al sistema.
    pub fn atras(&mut self, todo: Vec<Alerts>, ms: i64, p: &Preferencias) {
        let mut avisos = self.recibir(todo, ms);
        avisos.extend(self.vencidos(ms));
        for a in avisos {
            let modo = modo(a.clase, p);
            if modo.avisa() {
                self.al_sistema(a, modo.suena());
            }
        }
    }

    /// Sigue desde donde quedó la guardia: lo que ya se avisó no se repite.
    pub fn heredar(&mut self, de: Avisos) {
        self.entornos = de.entornos;
        self.pendientes.extend(de.pendientes);
        for c in de.carteles {
            self.cartel(c.aviso);
        }
    }

    /// Android no deja avisar sin preguntar antes. Se pregunta al mandar algo, que es cuando sirve
    /// saber que terminó; si ya se contestó, no vuelve a preguntar.
    pub fn pedir_permiso(&self) {
        if cfg!(target_os = "android") && self.sistema {
            rune_notify::request_permission(|_| {});
        }
    }

    /// Como si se tocara un aviso del sistema.
    #[cfg(test)]
    pub fn tocar(&mut self, key: ThreadKey) {
        self.clics.lock().unwrap().push(Some(key));
    }

    /// Hay una ventana y se está usando otra app.
    pub fn detras(&self) -> bool {
        self.ventana && !rune_notify::app_focused()
    }

    fn al_frente(&self) -> bool {
        #[cfg(test)]
        if !self.ventana {
            return self.al_frente;
        }
        self.ventana && rune_notify::app_focused()
    }

    /// Compara con lo que se sabía. Un servidor que no está en la lista se olvida.
    pub fn recibir(&mut self, todo: Vec<Alerts>, ms: i64) -> Vec<Aviso> {
        self.entornos
            .retain(|id, _| todo.iter().any(|a| a.environment == *id));
        let mut avisos = Vec::new();
        for de in todo {
            let e = self.entornos.entry(de.environment.clone()).or_default();
            if !de.live {
                e.volviendo = true;
                e.puerta.pausar();
                continue;
            }
            let antes = std::mem::take(&mut e.antes);
            let todos = std::mem::take(&mut e.volviendo);
            for a in de.threads {
                let previo = antes.get(&a.thread);
                if (todos || previo != Some(&a))
                    && let Some(clase) = e.puerta.observar(previo, &a, ms)
                {
                    avisos.push(Aviso::de(&de.environment, &a, clase));
                }
                e.antes.insert(a.thread.clone(), a);
            }
            e.puerta.quedan(&e.antes);
        }
        avisos
    }

    fn vencidos(&mut self, ms: i64) -> Vec<Aviso> {
        let mut avisos = Vec::new();
        for (id, e) in &mut self.entornos {
            for hilo in e.puerta.vencidas(ms) {
                if let Some(a) = e.antes.get(&hilo) {
                    avisos.push(Aviso::de(id, a, Clase::Termino));
                }
            }
        }
        avisos
    }

    /// Cuánto falta para que venza alguna espera.
    fn proxima(&self) -> Option<i64> {
        let esperas = self
            .entornos
            .values()
            .flat_map(|e| e.puerta.esperas.values());
        esperas.filter_map(|e| e.vence).min()
    }

    fn cartel(&mut self, aviso: Aviso) {
        self.carteles.retain(|c| c.aviso.key != aviso.key);
        self.siguiente += 1;
        self.carteles.push(Cartel {
            id: self.siguiente,
            aviso,
            hasta: None,
        });
        let sobran = self.carteles.len().saturating_sub(CARTELES);
        self.carteles.drain(..sobran);
    }

    fn al_sistema(&mut self, aviso: Aviso, suena: bool) {
        #[cfg(test)]
        self.mandados.push(aviso.clone());
        if self.sistema {
            let id = aviso.id();
            let n = rune_notify::Notification::new(id.as_str(), aviso.titulo)
                .body(aviso.detalle.as_str())
                // En la Mac el sonido va aparte; en Android es del aviso.
                .sound(suena && cfg!(target_os = "android"))
                .info("server", &*aviso.key.environment)
                .info("thread", &*aviso.key.thread);
            if rune_notify::post(&n) {
                self.pendientes.insert(id, aviso.visitado);
                return;
            }
        }
        // Sin el sistema, que esté esperando cuando la persona vuelva.
        self.cartel(aviso);
    }

    fn sonar(&mut self, clase: Clase) {
        #[cfg(test)]
        self.sonidos.push(clase);
        if self.ventana && !cfg!(target_os = "android") {
            sonar(clase);
        }
    }

    /// Otra PC pide algo. Con la app al frente ya se ve.
    pub fn de_eco(&mut self, titulo: String, detalle: String, p: &Preferencias) {
        if modo(Clase::Pide, p).suena() {
            self.sonar(Clase::Pide);
        }
        if self.sistema && !self.al_frente() && modo(Clase::Pide, p).avisa() {
            rune_notify::post(&rune_notify::Notification::new(DE_ECO, titulo).body(detalle));
        }
    }

    pub fn sin_pedidos_de_eco(&self) {
        if self.sistema {
            rune_notify::remove(&[DE_ECO]);
        }
    }

    fn retirar(&mut self, sobra: impl Fn(&str, Option<i64>) -> bool) {
        let ids: Vec<String> = self
            .pendientes
            .iter()
            .filter(|(id, v)| sobra(id, **v))
            .map(|(id, _)| id.clone())
            .collect();
        if ids.is_empty() {
            return;
        }
        rune_notify::remove(&ids.iter().map(String::as_str).collect::<Vec<_>>());
        self.pendientes.retain(|id, _| !ids.contains(id));
    }

    /// Los que ya se vieron desde otro lado, o de un servidor que se sacó.
    fn retirar_vistos(&mut self) {
        let mut visitas = HashMap::new();
        for (entorno, e) in &self.entornos {
            for (hilo, a) in &e.antes {
                visitas.insert(format!("{entorno}:{hilo}"), a.visited);
            }
        }
        self.retirar(|id, antes| visitas.get(id).is_none_or(|v| *v > antes));
        let entornos = &self.entornos;
        self.carteles
            .retain(|c| entornos.contains_key(&c.aviso.key.environment));
    }
}

impl App {
    fn mirando(&self, key: &ThreadKey) -> bool {
        !self.devices.abierta && self.activo.as_ref() == Some(key)
    }

    /// La persona tiene la app al frente y este hilo en pantalla.
    pub fn viendo(&self, key: &ThreadKey) -> bool {
        self.avisos.al_frente() && self.mirando(key)
    }

    /// Cambió la lista de hilos.
    pub fn mirar_avisos(&mut self, todo: Vec<Alerts>) {
        if let Some(l) = self.lista.as_ref().filter(|_| cfg!(target_os = "android")) {
            guardia::al_dia(l.watch(), &self.ajustes.pref);
            if let Some(de) = guardia::terminar() {
                self.avisos.heredar(de);
            }
        }
        let avisos = self.avisos.recibir(todo, self.ahora_ms());
        self.avisos.retirar_vistos();
        self.presentar(avisos);
    }

    fn presentar(&mut self, avisos: Vec<Aviso>) {
        // Varios juntos suenan una sola vez, y manda el que pide algo.
        let suenan = avisos
            .iter()
            .filter(|a| modo(a.clase, &self.ajustes.pref).suena());
        if let Some(clase) = suenan.map(|a| a.clase).min_by_key(|c| *c == Clase::Termino) {
            self.avisos.sonar(clase);
        }
        for a in avisos {
            let (al_frente, mirando) = (self.avisos.al_frente(), self.mirando(&a.key));
            match donde(al_frente, mirando, a.clase, &self.ajustes.pref) {
                Donde::Nada => {}
                Donde::EnLaApp => self.avisos.cartel(a),
                Donde::Sistema => {
                    let suena = modo(a.clase, &self.ajustes.pref).suena();
                    self.avisos.al_sistema(a, suena);
                }
            }
        }
    }

    /// `true` si cambió algo de lo que se ve.
    pub fn poll_avisos(&mut self, tx: &mut Tx) -> bool {
        let (ms, reloj) = (self.ahora_ms(), self.reloj);
        let antes = self.avisos.carteles.len();
        let ultimo = self.avisos.siguiente;
        let vencidos = self.avisos.vencidos(ms);
        self.presentar(vencidos);
        let clics = std::mem::take(
            &mut *self
                .avisos
                .clics
                .lock()
                .unwrap_or_else(PoisonError::into_inner),
        );
        if let Some(key) = clics.into_iter().next_back() {
            if self.avisos.ventana {
                rune_notify::bring_to_front();
            }
            if let Some(key) = key {
                self.abrir(&key, tx);
                self.mostrar_el_chat(tx);
            }
        }
        if (!self.avisos.pendientes.is_empty() || !self.avisos.carteles.is_empty())
            && self.avisos.al_frente()
        {
            self.avisos.retirar(|_, _| true);
            for c in &mut self.avisos.carteles {
                c.hasta.get_or_insert(reloj + CARTEL);
            }
        }
        // El hilo que se abrió ya no necesita su cartel.
        let visto = self.activo.clone().filter(|k| self.mirando(k));
        self.avisos
            .carteles
            .retain(|c| Some(&c.aviso.key) != visto.as_ref() && c.hasta.is_none_or(|h| h > reloj));
        let cartel = self.avisos.carteles.iter().filter_map(|c| c.hasta);
        let cartel = cartel.map(|h| h - reloj).reduce(f64::min);
        let espera = self.avisos.proxima().map(|v| (v - ms) as f64 / 1000.0);
        if let Some(falta) = [cartel, espera].into_iter().flatten().reduce(f64::min) {
            tx.wake_after_key(DESPERTAR, Duration::from_secs_f64(falta.max(0.0) + 0.01));
        }
        self.avisos.carteles.len() != antes || self.avisos.siguiente != ultimo
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HILO: &str = "h";

    /// Lo que usan las pruebas de T3: nada pendiente y nada terminado.
    fn quieto() -> Alert {
        Alert {
            thread: HILO.into(),
            title: "Uno".into(),
            status: Status::Working,
            attention: None,
            has_request: false,
            completed: None,
            wake: false,
            quiet: false,
            snoozed: false,
            visited: None,
        }
    }

    fn termino(at: i64) -> Alert {
        Alert {
            status: Status::Ready,
            completed: Some(at),
            ..quieto()
        }
    }

    fn pide(que: &str, pedido: bool) -> Alert {
        Alert {
            status: Status::Approval,
            attention: Some(que.into()),
            has_request: pedido,
            ..quieto()
        }
    }

    /// Manda los estados uno atrás de otro, uno por milisegundo, y anota qué se avisó.
    fn pasar(estados: &[Alert]) -> Vec<Clase> {
        let mut avisos = Avisos::default();
        let mut dichos = Vec::new();
        for (ms, a) in estados.iter().enumerate() {
            let todo = vec![de("e", true, vec![a.clone()])];
            dichos.extend(avisos.recibir(todo, ms as i64));
        }
        dichos.into_iter().map(|a| a.clase).collect()
    }

    fn de(entorno: &str, live: bool, threads: Vec<Alert>) -> Alerts {
        Alerts {
            environment: entorno.into(),
            live,
            threads,
        }
    }

    use Clase::{Pide, Termino};

    #[test]
    fn lo_que_aviso_la_guardia_no_se_repite_al_volver() {
        let ver = |a: Alert| vec![de("e", true, vec![a])];
        let mut app = Avisos::default();
        app.recibir(ver(quieto()), 0);
        // Salió con el hilo trabajando, y terminó afuera.
        let mut afuera = Avisos::default();
        afuera.recibir(ver(quieto()), 1);
        afuera.atras(ver(termino(2)), 2, &Preferencias::default());
        assert_eq!(afuera.mandados.len(), 1);
        afuera.atras(ver(termino(2)), 3, &Preferencias::default());
        assert_eq!(afuera.mandados.len(), 1);
        app.heredar(afuera);
        assert!(app.recibir(ver(termino(2)), 4).is_empty());
        // Lo que no se pudo mostrar en el sistema se ve adentro.
        assert_eq!(app.carteles.len(), 1);
    }

    // Las seis de `ThreadNotificationCoordinator.logic.test.ts`.

    #[test]
    fn en_pausa_no_avisa_el_final_pero_si_un_pedido() {
        let en_pausa = |a: Alert| Alert { snoozed: true, ..a };
        assert_eq!(pasar(&[quieto(), en_pausa(termino(1))]), []);
        // Lo que terminó en la pausa tampoco se avisa al salir de ella.
        assert_eq!(pasar(&[quieto(), en_pausa(termino(1)), termino(1)]), []);
        assert_eq!(pasar(&[quieto(), en_pausa(pide("p", true))]), [Pide]);
    }

    #[test]
    fn un_final_se_avisa_una_vez() {
        let otra = Alert {
            title: "Otro".into(),
            ..termino(1)
        };
        assert_eq!(pasar(&[quieto(), termino(1), otra]), [Termino]);
        // Sin pasar por "trabajando", como al volver de un corte.
        assert_eq!(pasar(&[termino(1), termino(2), termino(3)]), [Termino; 2]);
        assert_eq!(pasar(&[termino(2), termino(1)]), []);
    }

    #[test]
    fn un_pedido_se_avisa_una_vez_por_racha() {
        let (a, b) = (pide("a", true), pide("b", true));
        // Va y vuelve entre dos pedidos que siguen abiertos.
        let racha = [quieto(), a.clone(), b.clone(), a.clone(), b];
        assert_eq!(pasar(&racha), [Pide; 2]);
        assert_eq!(pasar(&[quieto(), a.clone(), quieto(), a]), [Pide; 2]);
        // Sin número de pedido manda el cambio.
        let (c, d) = (pide("c", false), pide("d", false));
        assert_eq!(pasar(&[quieto(), c.clone(), c.clone(), d, c]), [Pide; 3]);
    }

    #[test]
    fn lo_viejo_y_lo_que_se_paro_no_se_avisa() {
        assert_eq!(pasar(&[termino(1)]), []);
        assert_eq!(pasar(&[pide("a", true), pide("a", true)]), []);
        let parado = Alert {
            quiet: true,
            ..termino(1)
        };
        assert_eq!(pasar(&[quieto(), parado, termino(1)]), []);
    }

    #[test]
    fn el_final_de_algo_de_fondo_espera() {
        let fondo = |at| Alert {
            wake: true,
            ..termino(at)
        };
        let ver = |a: Alert, live| vec![de("e", live, vec![a])];
        let mut s = Avisos::default();
        s.recibir(ver(quieto(), true), 0);
        assert!(s.recibir(ver(fondo(1), true), 0).is_empty());
        assert_eq!(s.proxima(), Some(GRACIA));
        // Un cambio que no toca el final no la reinicia.
        let otro = Alert {
            title: "Otro".into(),
            ..fondo(1)
        };
        s.recibir(ver(otro, true), 3_000);
        assert!(s.vencidos(GRACIA - 1).is_empty());
        let dichos = s.vencidos(GRACIA);
        assert_eq!((dichos.len(), &*dichos[0].detalle), (1, "Otro"));
        assert!(s.recibir(ver(termino(1), true), 9_000).is_empty());
        // Si sigue trabajando, no había terminado.
        s.recibir(ver(fondo(2), true), 10_000);
        s.recibir(ver(quieto(), true), 11_000);
        assert!(s.vencidos(99_000).is_empty());
        // Sin conexión no corre; al volver empieza de nuevo.
        s.recibir(ver(fondo(3), true), 100_000);
        s.recibir(ver(fondo(3), false), 101_000);
        assert!(s.vencidos(200_000).is_empty());
        s.recibir(ver(fondo(3), true), 200_000);
        assert_eq!(s.vencidos(200_000 + GRACIA).len(), 1);
    }

    #[test]
    fn al_volver_avisa_lo_que_paso_en_el_medio() {
        let mut s = Avisos::default();
        // La copia del disco no cuenta: lo primero es lo que diga el servidor.
        assert!(
            s.recibir(vec![de("e", false, vec![quieto()])], 0)
                .is_empty()
        );
        assert!(
            s.recibir(vec![de("e", true, vec![termino(1)])], 1)
                .is_empty()
        );
        s.recibir(vec![de("e", true, vec![quieto()])], 2);
        // Así se ve reabrir la lista al sumar un equipo: el conocido vuelve desde su copia.
        let dos = |live, a: Alert| vec![de("e", live, vec![a]), de("f", true, vec![termino(5)])];
        assert!(s.recibir(dos(false, quieto()), 3).is_empty());
        let dichos = s.recibir(dos(true, termino(4)), 4);
        assert_eq!(dichos.len(), 1);
        assert_eq!(&*dichos[0].key.environment, "e");
    }

    #[test]
    fn que_se_dice() {
        let dice = |status| {
            let a = Alert {
                status,
                ..pide("p", true)
            };
            Aviso::de(&"e".into(), &a, Pide).titulo
        };
        assert_eq!(dice(Status::Approval), "Approval needed");
        assert_eq!(dice(Status::Failed), "Thread failed");
        assert_eq!(dice(Status::Limited), "Usage limit reached");
        assert_eq!(dice(Status::Input), "Input needed");
        assert_eq!(dice(Status::Action), "Input needed");
    }

    #[test]
    fn por_donde_se_avisa() {
        let de = |p: &Preferencias, clase| {
            [(true, true), (true, false), (false, true)].map(|(f, v)| donde(f, v, clase, p))
        };
        let (nada, app, sistema) = (Donde::Nada, Donde::EnLaApp, Donde::Sistema);
        let mut p = Preferencias::default();
        assert_eq!(de(&p, Pide), [nada, app, sistema]);
        assert_eq!(de(&p, Termino), [nada, app, sistema]);
        // Los finales callan afuera; adentro es otro ajuste.
        p.notifications_only_when_needed = true;
        assert_eq!(de(&p, Pide), [nada, app, sistema]);
        assert_eq!(de(&p, Termino), [nada, app, nada]);
        p.in_app_notifications_enabled = false;
        p.notification_mode = Avisar::Sound;
        assert_eq!(de(&p, Pide), [nada; 3]);
        assert!(modo(Pide, &p).suena() && !modo(Termino, &p).suena());
    }
}
