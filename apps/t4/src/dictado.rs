//! Hablarle al compositor: el micrófono de esta computadora, y el modelo de voz de un servidor de T3.
//!
//! Comportamiento de T3 Code (MIT): `packages/client-runtime/src/voice-input/controller.ts` y
//! `apps/web/src/speech/`. Lo que se dice queda en el borrador para revisarlo; no se manda solo.
//!
//! ```text
//!  quieto ─► empezando ─► grabando ─► transcribiendo ─► quieto (el texto, en el borrador)
//!              │                            └─► falla (guarda el audio, para probar otra vez)
//!              └─(falta el modelo)─► ofrece ─► bajando ─► bajado
//! ```

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use rune::{
    AudioInputConfig, AudioInputError, AudioInputStream, Color, LiveShape, MicPermission, Recorder,
    Shape, Tx, WakeKey, Waker,
};
use t3_state::sidebar::ThreadKey;
use t3_wire::voice::{self, SAMPLE_RATE, Status};
use t3_wire::{Error, Session};

use crate::app::App;
use crate::navegador_red::hilo;

/// En el celular no: se pidió para la computadora.
pub const SE_PUEDE: bool = !cfg!(target_os = "android");

/// El que se ofrece bajar: el que menos se equivoca en castellano entre los que caben en 1 GB.
pub const MODELO: &str = "handy-computer/parakeet-ultra-gguf";

const DESPERTAR: WakeKey = WakeKey::new(0x7434_0021);
/// Lo mismo que T3.
const MAXIMO: f64 = 5.0 * 60.0;
/// Cada cuánto se mira si el micrófono sigue y si ya pasó el máximo.
const MIRAR: f64 = 1.0;
/// Cuánto queda un aviso que no pide nada.
const AVISO: f64 = 2.5;
/// Menos que esto es un toque sin querer.
const MINIMO: usize = SAMPLE_RATE as usize / 4;

pub const BARRAS: usize = 33;
pub const PASO_BARRA: f32 = 4.0;
pub const ALTO_BARRAS: f32 = 22.0;
/// Cuántas muestras junta cada barra: 50 ms.
const POR_BARRA: usize = SAMPLE_RATE as usize / 20;

/// Lo que va entrando por el micrófono.
#[derive(Default)]
pub struct Cinta {
    pcm: Vec<i16>,
    niveles: Vec<f32>,
    suma: f32,
    van: usize,
}

impl Cinta {
    /// `true` si hay una barra nueva para dibujar.
    fn entra(&mut self, muestras: &[f32]) -> bool {
        let antes = self.niveles.len();
        for m in muestras {
            let m = m.clamp(-1.0, 1.0);
            self.pcm.push((m * 32767.0) as i16);
            self.suma += m * m;
            self.van += 1;
            if self.van == POR_BARRA {
                self.niveles.push((self.suma / POR_BARRA as f32).sqrt());
                (self.suma, self.van) = (0.0, 0);
            }
        }
        self.niveles.len() != antes
    }

    /// `VoiceLevelLine.tsx`, simétrica: las del medio más altas, la última a la derecha.
    fn dibujo(&self, color: Color) -> Shape {
        let ultimas = self.niveles.iter().rev().take(BARRAS);
        ultimas.enumerate().fold(Shape::new(), |s, (n, nivel)| {
            let cual = BARRAS - 1 - n;
            let en = cual as f32 / (BARRAS - 1) as f32;
            let centro = 1.0 - (2.0 * en - 1.0).abs();
            let nivel = (nivel * 2.5).min(1.0).powf(0.75);
            let alto = 2.0 + (ALTO_BARRAS - 3.0) * nivel * (0.33 + 0.67 * centro.sqrt());
            let y = (ALTO_BARRAS - alto) / 2.0;
            let color = color.alpha(color.a * (0.28 + 0.72 * nivel));
            s.rounded_rect([cual as f32 * PASO_BARRA, y, 2.0, alto], 1.0, color)
        })
    }
}

fn abierta(c: &Mutex<Cinta>) -> MutexGuard<'_, Cinta> {
    c.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Un micrófono abierto. Al soltarlo se cierra.
pub struct Grabacion {
    mic: AudioInputStream,
    cinta: Arc<Mutex<Cinta>>,
    pub barras: LiveShape,
    desde: f64,
}

/// Un modelo para bajar.
#[derive(Clone, Debug, PartialEq)]
pub struct Oferta {
    pub id: String,
    pub nombre: String,
    pub pesa: u64,
    pub idiomas: usize,
}

/// Audio que no se pudo transcribir. Se guarda para probar otra vez.
type Audio = Arc<Vec<i16>>;

#[derive(Default)]
pub enum Fase {
    #[default]
    Quieto,
    Empezando,
    Ofrece(Oferta),
    Bajando(Oferta, f32),
    Grabando(Grabacion),
    Transcribiendo(Audio),
    Falla {
        dice: String,
        audio: Option<Audio>,
        /// El permiso se da en los ajustes del sistema.
        permiso: bool,
    },
    /// Algo que se dice y se va solo.
    Aviso(&'static str, f64),
}

pub(crate) enum Carta {
    Estado(Status),
    Grabando(AudioInputStream, Arc<Mutex<Cinta>>, LiveShape),
    Ofrece(Oferta),
    Baja(Oferta, f32),
    Bajado(Result<bool, String>),
    Dicho(Result<String, String>),
    NoEmpezo { dice: String, permiso: bool },
}

/// Cada una con el turno del intento que la manda.
type Cartas = (Sender<(u64, Carta)>, Receiver<(u64, Carta)>);
type Abrir = fn(AudioInputConfig) -> Result<AudioInputStream, AudioInputError>;

pub struct Dictado {
    pub fase: Fase,
    /// El borrador donde va lo que se diga.
    pub para: Option<ThreadKey>,
    /// Al terminar se manda; adentro, si de la forma alterna.
    mandar: Option<bool>,
    /// El servidor que transcribe.
    servidor: Option<Arc<str>>,
    estado: Status,
    /// Lo que conteste un intento que se dejó no cuenta.
    turno: u64,
    cartas: Option<Cartas>,
    pub abrir: Abrir,
}

impl Default for Dictado {
    fn default() -> Self {
        Self {
            fase: Fase::Quieto,
            para: None,
            mandar: None,
            servidor: None,
            estado: Status::default(),
            turno: 0,
            cartas: None,
            // Las pruebas no abren el micrófono de nadie.
            abrir: match cfg!(test) {
                true => AudioInputStream::open_silent,
                false => AudioInputStream::open,
            },
        }
    }
}

/// Por donde contesta un intento.
#[derive(Clone)]
struct Correo {
    tx: Sender<(u64, Carta)>,
    turno: u64,
    avisar: Option<Waker>,
}

impl Correo {
    fn mandar(&self, c: Carta) {
        let _ = self.tx.send((self.turno, c));
        if let Some(w) = &self.avisar {
            w();
        }
    }
}

fn decir(e: &Error) -> String {
    match e {
        Error::Http {
            status: 401 | 403, ..
        } => "This server does not let T4 dictate. Pair it again.".into(),
        Error::Http { status: 404, .. } => "Update T3 Code on this server to dictate.".into(),
        Error::Http { status, .. } => format!("The server could not do it (error {status})."),
        _ => "The server is not reachable.".into(),
    }
}

fn no_empezo(dice: impl Into<String>) -> Carta {
    Carta::NoEmpezo {
        dice: dice.into(),
        permiso: false,
    }
}

fn sin_permiso() -> Carta {
    Carta::NoEmpezo {
        dice: "T4 can't use the microphone.".into(),
        permiso: true,
    }
}

/// Si se puede usar el micrófono. La primera vez lo pregunta macOS, y se espera la respuesta.
pub(crate) fn hay_permiso() -> bool {
    match Recorder::permission() {
        MicPermission::Granted => true,
        MicPermission::Undetermined => {
            let (tx, rx) = channel();
            Recorder::request_permission(move |p| {
                let _ = tx.send(p);
            });
            rx.recv() == Ok(MicPermission::Granted)
        }
        _ => false,
    }
}

/// Si el servidor puede transcribir, o qué falta para que pueda.
pub(crate) fn listo(sesion: &Session) -> Result<Status, Box<Carta>> {
    let red = |e: Error| Box::new(no_empezo(decir(&e)));
    let mut estado = voice::status(sesion).map_err(red)?;
    if !estado.supported {
        return Err(Box::new(no_empezo(match estado.reason.is_empty() {
            true => "This server can't transcribe speech.",
            false => &estado.reason,
        })));
    }
    if estado.missing_model() {
        let todos = voice::models(sesion).map_err(red)?;
        let Some(m) = todos.into_iter().find(|m| m.id == MODELO) else {
            return Err(Box::new(Carta::Ofrece(Oferta {
                id: estado.model_id,
                nombre: estado.model,
                pesa: estado.size,
                idiomas: estado.languages.len(),
            })));
        };
        let bajando = m.busy();
        let puesto = m.installed();
        let oferta = Oferta {
            id: m.id,
            nombre: m.name,
            pesa: m.size,
            idiomas: m.languages.len(),
        };
        if bajando {
            let va = m.downloaded.unwrap_or(0) as f32 / m.size.max(1) as f32;
            return Err(Box::new(Carta::Baja(oferta, va)));
        }
        if !puesto {
            return Err(Box::new(Carta::Ofrece(oferta)));
        }
        voice::select(sesion, MODELO).map_err(red)?;
        estado = voice::status(sesion).map_err(red)?;
    }
    Ok(estado)
}

/// Mira si el servidor puede y abre el micrófono, o dice qué falta.
fn empezar(
    sesion: &Session,
    abrir: Abrir,
    color: Color,
    correo: &Correo,
) -> Result<(), Box<Carta>> {
    correo.mandar(Carta::Estado(listo(sesion)?));
    if !hay_permiso() {
        return Err(Box::new(sin_permiso()));
    }
    let cinta = Arc::new(Mutex::new(Cinta::default()));
    let barras = LiveShape::default();
    let (entra, dibuja) = (cinta.clone(), barras.clone());
    let config = AudioInputConfig::new(SAMPLE_RATE, 1).on_samples(move |muestras| {
        let mut c = abierta(&entra);
        if c.entra(muestras) {
            let d = c.dibujo(color);
            drop(c);
            dibuja.set(d);
        }
    });
    let mic = abrir(config).map_err(|e| {
        Box::new(match e {
            AudioInputError::DeviceNotFound(_) => no_empezo("No microphone found."),
            AudioInputError::PermissionDenied(_) => sin_permiso(),
            e => no_empezo(format!("The microphone could not start: {e}.")),
        })
    })?;
    correo.mandar(Carta::Grabando(mic, cinta, barras));
    // Se carga mientras se habla.
    let _ = voice::prepare(sesion);
    Ok(())
}

/// Baja el modelo contando cuánto va, y lo deja elegido. `false` si se canceló.
fn bajar(sesion: &Session, oferta: &Oferta, correo: &Correo) -> Result<bool, String> {
    let termino = Arc::new(AtomicBool::new(false));
    let (s, o, c, fin) = (
        sesion.clone(),
        oferta.clone(),
        correo.clone(),
        termino.clone(),
    );
    let suyo = move |todos: Vec<voice::Model>| todos.into_iter().find(|m| m.id == o.id);
    let mirar = suyo.clone();
    let o = oferta.clone();
    hilo("t4-voz-avance", move || {
        while !fin.load(Ordering::Relaxed) {
            if let Some(m) = voice::models(&s).ok().and_then(&mirar)
                && let Some(van) = m.downloaded
            {
                c.mandar(Carta::Baja(o.clone(), van as f32 / m.size.max(1) as f32));
            }
            std::thread::sleep(Duration::from_millis(500));
        }
    });
    let bajo = voice::download(sesion, &oferta.id);
    termino.store(true, Ordering::Relaxed);
    bajo.map_err(|e| format!("The download failed. {}", decir(&e)))?;
    let quedo = voice::models(sesion).map_err(|e| decir(&e))?;
    if !suyo(quedo).is_some_and(|m| m.installed()) {
        return Ok(false);
    }
    voice::select(sesion, &oferta.id).map_err(|e| decir(&e))?;
    Ok(true)
}

/// Lo dictado, separado con un espacio de lo que tenga al lado.
pub fn separado(antes: &str, dicho: &str, despues: &str) -> String {
    let pegado = |c: Option<char>| c.is_some_and(|c| !c.is_whitespace());
    let abre = antes
        .chars()
        .next_back()
        .is_some_and(|c| "([{\"'¿¡".contains(c));
    let mut texto = String::new();
    if pegado(antes.chars().next_back()) && !abre {
        texto.push(' ');
    }
    texto.push_str(dicho);
    let sigue = despues.chars().next();
    if pegado(sigue) && !sigue.is_some_and(|c| ".,;:!?)]}".contains(c)) {
        texto.push(' ');
    }
    texto
}

impl App {
    /// En qué computadora se transcribe: en esta si tiene T3, y si no en la del hilo.
    pub fn quien_transcribe(&self) -> Option<Arc<str>> {
        let mut ids = self.servidores.iter().map(|(id, _)| id);
        let esta = ids
            .find(|id| self.enlaces.contains_key(*id) && self.es_esta_pc(id) && self.conectado(id));
        let del_hilo = || self.activo.as_ref().map(|k| k.environment.clone());
        esta.cloned().or_else(del_hilo)
    }

    pub fn nombre_de_quien_transcribe(&self) -> Option<&str> {
        let id = match self.dictado.fase {
            Fase::Quieto | Fase::Aviso(..) => None,
            _ => self.dictado.servidor.clone(),
        };
        let id = id.or_else(|| self.quien_transcribe())?;
        let s = self.servidores.iter().find(|(s, _)| *s == id);
        s.map(|(_, n)| &**n)
    }

    /// Se está dictando para el borrador que se ve.
    pub fn dictando_aca(&self) -> bool {
        let anda = matches!(
            self.dictado.fase,
            Fase::Grabando(_) | Fase::Transcribiendo(_)
        );
        anda && self.dictado.para == self.activo
    }

    /// Otro que quiso transcribir se encontró con que falta algo: se ofrece y se baja igual.
    pub(crate) fn falta_la_voz(&mut self, servidor: Arc<str>, que: Carta) {
        self.dictado.turno += 1;
        self.dictado.para = None;
        self.dictado.mandar = None;
        self.dictado.servidor = Some(servidor);
        self.dictado.fase = Fase::Empezando;
        self.correo().mandar(que);
    }

    fn correo(&mut self) -> Correo {
        let (tx, _) = self.dictado.cartas.get_or_insert_with(channel);
        Correo {
            tx: tx.clone(),
            turno: self.dictado.turno,
            avisar: self.avisar.clone(),
        }
    }

    fn sesion_de_voz(&mut self) -> Option<Session> {
        let id = self.dictado.servidor.as_ref()?;
        let s = self.enlaces.get(id).map(|l| l.session());
        if s.is_none() {
            self.dictado.fase = Fase::Falla {
                dice: "This server is not connected.".into(),
                audio: None,
                permiso: false,
            };
        }
        s
    }

    /// El botón y ⇧⌘D: empieza, o termina y transcribe.
    pub fn dictar(&mut self, tx: &mut Tx) {
        match &mut self.dictado.fase {
            Fase::Grabando(_) => self.terminar_dictado(),
            Fase::Empezando | Fase::Transcribiendo(_) | Fase::Bajando(..) => {}
            Fase::Falla {
                audio: Some(audio), ..
            } => {
                let audio = audio.clone();
                self.transcribir(audio);
            }
            _ => self.empezar_dictado(),
        }
        tx.request_poll();
    }

    fn empezar_dictado(&mut self) {
        let Some(key) = self.se_puede() else { return };
        self.dictado.turno += 1;
        self.dictado.para = Some(key);
        self.dictado.mandar = None;
        self.dictado.servidor = self.quien_transcribe();
        self.dictado.fase = Fase::Empezando;
        let Some(sesion) = self.sesion_de_voz() else {
            return;
        };
        let (abrir, color, correo) = (self.dictado.abrir, self.tema().c.foreground, self.correo());
        hilo("t4-dictado", move || {
            if let Err(c) = empezar(&sesion, abrir, color, &correo) {
                correo.mandar(*c);
            }
        });
    }

    fn terminar_dictado(&mut self) {
        let Fase::Grabando(g) = std::mem::take(&mut self.dictado.fase) else {
            return;
        };
        g.mic.stop();
        let pcm = std::mem::take(&mut abierta(&g.cinta).pcm);
        if pcm.len() < MINIMO {
            self.no_se_oyo();
            return;
        }
        self.transcribir(Arc::new(pcm));
    }

    fn no_se_oyo(&mut self) {
        self.dictado.mandar = None;
        self.dictado.fase = Fase::Aviso("No speech heard", self.reloj + AVISO);
    }

    fn transcribir(&mut self, audio: Audio) {
        let Some(sesion) = self.sesion_de_voz() else {
            if let Fase::Falla { audio: guarda, .. } = &mut self.dictado.fase {
                *guarda = Some(audio);
            }
            return;
        };
        self.dictado.fase = Fase::Transcribiendo(audio.clone());
        let (correo, estado) = (self.correo(), self.dictado.estado.clone());
        hilo("t4-transcribe", move || {
            let dicho = voice::transcribe(&sesion, &estado, &audio);
            correo.mandar(Carta::Dicho(dicho.map_err(|e| decir(&e))));
        });
    }

    /// Mandar mientras se dicta. `false` si no se estaba dictando para este borrador.
    pub fn mandar_dictado(&mut self, alterno: bool) -> bool {
        if !self.dictando_aca() {
            return false;
        }
        self.dictado.mandar = Some(alterno);
        self.terminar_dictado_si_graba();
        true
    }

    fn terminar_dictado_si_graba(&mut self) {
        if matches!(self.dictado.fase, Fase::Grabando(_)) {
            self.terminar_dictado();
        }
    }

    /// Escape: tira lo que se está diciendo, o cierra el aviso. Una bajada sigue.
    pub fn dejar_dictado(&mut self) -> bool {
        if matches!(self.dictado.fase, Fase::Quieto | Fase::Bajando(..)) {
            return false;
        }
        self.dictado.turno += 1;
        self.dictado.mandar = None;
        self.dictado.fase = Fase::Quieto;
        true
    }

    pub fn bajar_modelo_de_voz(&mut self) {
        let Fase::Ofrece(oferta) = &self.dictado.fase else {
            return;
        };
        let oferta = oferta.clone();
        let Some(sesion) = self.sesion_de_voz() else {
            return;
        };
        self.dictado.fase = Fase::Bajando(oferta.clone(), 0.0);
        let correo = self.correo();
        hilo("t4-voz", move || {
            correo.mandar(Carta::Bajado(bajar(&sesion, &oferta, &correo)));
        });
    }

    pub fn cancelar_modelo_de_voz(&mut self) {
        let Fase::Bajando(oferta, _) = &self.dictado.fase else {
            return;
        };
        let id = oferta.id.clone();
        if let Some(sesion) = self.sesion_de_voz() {
            hilo("t4-voz-cancela", move || {
                let _ = voice::cancel_download(&sesion, &id);
            });
        }
        self.dictado.turno += 1;
        self.dictado.fase = Fase::Quieto;
    }

    fn poner_dicho(&mut self, dicho: &str, tx: &mut Tx) {
        let Some(key) = self.dictado.para.clone() else {
            return;
        };
        let mandar = self.dictado.mandar.take();
        self.poner_en(&key, dicho);
        if self.activo.as_ref() != Some(&key) {
            return;
        }
        match mandar {
            Some(alterno) => self.accion_principal(alterno, true, tx),
            None => tx.focus(crate::compositor::ESCRIBIR, false),
        }
    }

    /// Agrega un texto donde está el cursor del borrador de ese hilo.
    pub fn poner_en(&mut self, key: &ThreadKey, dicho: &str) {
        let t = &mut self.comp.estado_mut(Some(key)).texto;
        let (a, b) = (t.anchor.min(t.focus), t.anchor.max(t.focus));
        let texto = separado(&t.text[..a], dicho, &t.text[b..]);
        t.insert(&texto);
        match self.activo.as_ref() == Some(key) {
            true => self.escribio(),
            false => self.comp.guardar(),
        }
    }

    pub fn poll_dictado(&mut self, tx: &mut Tx) -> bool {
        let mut cambio = false;
        while let Some((_, cartas)) = &self.dictado.cartas
            && let Ok((turno, carta)) = cartas.try_recv()
        {
            if turno != self.dictado.turno {
                continue;
            }
            cambio = true;
            match carta {
                Carta::Estado(e) => self.dictado.estado = e,
                Carta::Grabando(mic, cinta, barras) => {
                    self.dictado.fase = Fase::Grabando(Grabacion {
                        mic,
                        cinta,
                        barras,
                        desde: self.reloj,
                    });
                }
                Carta::Ofrece(o) => self.dictado.fase = Fase::Ofrece(o),
                // Un avance puede llegar después del final.
                Carta::Baja(..)
                    if !matches!(self.dictado.fase, Fase::Empezando | Fase::Bajando(..)) => {}
                Carta::Baja(o, va) => {
                    // La estaba bajando otro: se espera con él.
                    if matches!(self.dictado.fase, Fase::Empezando) {
                        self.dictado.fase = Fase::Ofrece(o.clone());
                        self.bajar_modelo_de_voz();
                    }
                    self.dictado.fase = Fase::Bajando(o, va);
                }
                Carta::Bajado(Ok(si)) => {
                    self.dictado.fase = match si {
                        true => Fase::Aviso("The voice model is ready", self.reloj + 2.0 * AVISO),
                        false => Fase::Quieto,
                    }
                }
                Carta::Dicho(Ok(d)) if d.is_empty() => self.no_se_oyo(),
                Carta::Dicho(Ok(d)) => {
                    self.dictado.fase = Fase::Quieto;
                    self.poner_dicho(&d, tx);
                }
                Carta::Dicho(Err(dice)) => {
                    self.dictado.mandar = None;
                    let audio = match std::mem::take(&mut self.dictado.fase) {
                        Fase::Transcribiendo(a) => Some(a),
                        _ => None,
                    };
                    self.dictado.fase = Fase::Falla {
                        dice,
                        audio,
                        permiso: false,
                    };
                }
                Carta::Bajado(Err(dice)) => {
                    self.dictado.fase = Fase::Falla {
                        dice,
                        audio: None,
                        permiso: false,
                    }
                }
                Carta::NoEmpezo { dice, permiso } => {
                    self.dictado.fase = Fase::Falla {
                        dice,
                        audio: None,
                        permiso,
                    }
                }
            }
        }
        let falta = match &self.dictado.fase {
            Fase::Grabando(g) => {
                // Si el micrófono se fue, lo que llegó a oírse no se pierde.
                if !g.mic.is_running() || self.reloj - g.desde >= MAXIMO {
                    self.terminar_dictado();
                    cambio = true;
                }
                Some(MIRAR)
            }
            Fase::Aviso(_, hasta) => {
                let falta = hasta - self.reloj;
                if falta <= 0.0 {
                    self.dictado.fase = Fase::Quieto;
                    cambio = true;
                }
                Some(falta.max(0.0) + 0.02)
            }
            _ => None,
        };
        if let Some(f) = falta {
            tx.wake_after_key(DESPERTAR, Duration::from_secs_f64(f));
        }
        cambio
    }
}
