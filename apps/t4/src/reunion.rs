//! Anotar una reunión: lo que suena en esta Mac (los demás) y el micrófono (uno), pasados a texto
//! mientras se habla por el modelo de voz de un servidor de T3.
//!
//! La idea es de Hex (https://github.com/anomalyco/hex, MIT). El audio nunca toca el disco.
//!
//! ```text
//!  escuchar ─(pedazos)─► pasar a texto ─► acta ─► un archivo por reunión
//! ```

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use rune::{AudioInputConfig, AudioInputStream, Tx, WakeKey, Waker};
use t3_wire::voice::{self, SAMPLE_RATE, Status};
use t3_wire::{Error, Session};
use t4_reunion::{Acta, Cortador, Dicho, Libreta, Parte, Quien};

use crate::almacen::Almacen;
use crate::app::App;
use crate::dictado;
use crate::navegador_red::hilo;

/// Se pidió para la computadora, y lo que suena se escucha con Core Audio.
pub const SE_PUEDE: bool = cfg!(target_os = "macos");

const DESPERTAR: WakeKey = WakeKey::new(0x7434_0022);
/// Cada cuánto se junta lo que se oyó.
const PASO: Duration = Duration::from_millis(100);
/// Cuánto se espera para volver a probar si el servidor no contesta.
const REINTENTO: Duration = Duration::from_millis(if cfg!(test) { 20 } else { 3_000 });
/// Si el servidor contesta que no, cuántas veces se insiste con el mismo pedazo. Dice que no, por
/// ejemplo, mientras transcribe un dictado.
const INSISTIR: usize = 10;
/// Lo mismo si no contesta: unos diez minutos.
const ESPERAR: usize = 200;
/// Un micrófono que no manda nada se cortó: al ponerse o sacarse unos auriculares, por ejemplo.
const CORTADO: Duration = Duration::from_secs(3);
/// Pasado esto sin que suene nada, puede que falte el permiso.
pub const CALLADO: f64 = 20.0;

/// Agrega lo que llegó desde la última vez, a 16 kHz.
type Oido = Box<dyn FnMut(&mut Vec<f32>)>;

/// De dónde sale lo que se escucha.
pub struct Fuentes {
    pub mic: Oido,
    /// `Err`: por qué no se puede oír a los demás.
    pub sistema: Result<Oido, String>,
    /// Milisegundos desde que empezó.
    pub van: Box<dyn FnMut() -> u64>,
}

/// Lo que impide empezar.
pub enum Traba {
    SinMicrofono,
    Otra(String),
}

type Abrir = fn() -> Result<Fuentes, Traba>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Paso {
    Empezando,
    Grabando,
    /// Falta pasar a texto lo último.
    Terminando,
}

/// La reunión que se está anotando.
pub struct Curso {
    pub acta: Acta,
    pub paso: Paso,
    pub desde: f64,
    /// Ya sonó algo de los demás.
    pub suenan: bool,
    /// Por qué no se oye a los demás.
    pub sordo: Option<String>,
    /// El servidor no contesta; lo que falta espera.
    pub atrasado: bool,
    parar: Arc<AtomicBool>,
}

pub enum Falla {
    Dice(String),
    SinMicrofono,
}

enum Carta {
    Empezo(Option<String>),
    Suenan,
    Dicho(Dicho),
    Atrasado(bool),
    Perdido,
    /// Cuánto duró.
    Termino(u64),
    Falta(Arc<str>, Box<dictado::Carta>),
    NoEmpezo(Falla),
}

type Cartas = (Sender<(u64, Carta)>, Receiver<(u64, Carta)>);

pub struct Reunion {
    pub abierta: bool,
    /// Las de antes, la última primero.
    pub actas: Vec<Acta>,
    /// La que se está leyendo.
    pub mirada: Option<String>,
    /// La que se pidió borrar.
    pub borrando: Option<String>,
    pub curso: Option<Curso>,
    pub falla: Option<Falla>,
    libreta: Option<Libreta>,
    turno: u64,
    cartas: Option<Cartas>,
    pub abrir: Abrir,
}

impl Default for Reunion {
    fn default() -> Self {
        Self {
            abierta: false,
            actas: Vec::new(),
            mirada: None,
            borrando: None,
            curso: None,
            falla: None,
            libreta: None,
            turno: 0,
            cartas: None,
            // Las pruebas no escuchan a nadie.
            abrir: match cfg!(test) {
                true => || Err(Traba::Otra("Not in tests.".into())),
                false => de_verdad,
            },
        }
    }
}

impl Reunion {
    pub fn recordar(&mut self, a: &Almacen) {
        self.libreta = Some(Libreta(a.raiz().join("meetings")));
    }

    /// La que se está leyendo, o la que se está anotando.
    pub fn a_la_vista(&self) -> Option<&Acta> {
        match &self.mirada {
            Some(id) => self.actas.iter().find(|a| a.id == *id),
            None => self.curso.as_ref().map(|c| &c.acta),
        }
    }
}

/// El micrófono abierto por un rato largo. Si se corta, se vuelve a abrir.
#[derive(Default)]
pub(crate) struct Mic {
    abierto: Option<AudioInputStream>,
    llega: Arc<Mutex<Vec<f32>>>,
    visto: Option<Instant>,
}

impl Mic {
    pub fn abrir(&mut self) -> Result<(), rune::AudioInputError> {
        self.abierto = None;
        self.visto = Some(Instant::now());
        let llega = self.llega.clone();
        let config = AudioInputConfig::new(SAMPLE_RATE, 1).on_samples(move |m| {
            let mut l = llega.lock().unwrap_or_else(PoisonError::into_inner);
            l.extend_from_slice(m);
        });
        self.abierto = Some(AudioInputStream::open(config)?);
        Ok(())
    }

    pub fn leer(&mut self, sale: &mut Vec<f32>) {
        let mut l = self.llega.lock().unwrap_or_else(PoisonError::into_inner);
        let hay = !l.is_empty();
        sale.append(&mut l);
        drop(l);
        if hay {
            self.visto = Some(Instant::now());
        } else if self.visto.is_some_and(|v| v.elapsed() > CORTADO) {
            let _ = self.abrir();
        }
    }
}

#[cfg(target_os = "macos")]
fn sistema() -> Result<Oido, String> {
    use t4_reunion::{Permiso, Sistema, pedir_permiso, permiso};
    const NO: &str = "T4 is not allowed to record this Mac's sound.";
    let puede = match permiso() {
        Permiso::Si => true,
        Permiso::No => false,
        Permiso::Falta => {
            let (tx, rx) = channel();
            // Si no se puede preguntar, lo pregunta macOS al empezar.
            let pregunto = pedir_permiso(move |si| {
                let _ = tx.send(si);
            });
            !pregunto || rx.recv() == Ok(true)
        }
    };
    if !puede {
        return Err(NO.into());
    }
    let mut s = Sistema::abrir()?;
    Ok(Box::new(move |sale| s.leer(sale)))
}

#[cfg(not(target_os = "macos"))]
fn sistema() -> Result<Oido, String> {
    Err("Only on a Mac.".into())
}

fn de_verdad() -> Result<Fuentes, Traba> {
    if !dictado::hay_permiso() {
        return Err(Traba::SinMicrofono);
    }
    let sistema = sistema();
    let mut mic = Mic::default();
    // Sin micrófono se puede escuchar igual a los demás; se vuelve a probar mientras tanto.
    if let Err(e) = mic.abrir()
        && sistema.is_err()
    {
        return Err(Traba::Otra(format!("The microphone could not start: {e}.")));
    }
    let desde = Instant::now();
    Ok(Fuentes {
        mic: Box::new(move |sale| mic.leer(sale)),
        sistema,
        van: Box::new(move || desde.elapsed().as_millis() as u64),
    })
}

/// Por donde contesta una reunión.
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

/// Escucha hasta que se le pida parar, y manda a transcribir cada pedazo.
fn escuchar(mut de: Fuentes, parar: &AtomicBool, sale: &Sender<Parte>, correo: &Correo) -> u64 {
    let mut yo = Cortador::nuevo(Quien::Yo);
    let mut ellos = Cortador::nuevo(Quien::Ellos);
    let mut oido = Vec::new();
    let mut sonaron = false;
    loop {
        // Se mira antes de leer: lo último que se dijo también entra.
        let ultima = parar.load(Ordering::Relaxed);
        oido.clear();
        (de.mic)(&mut oido);
        let mio = oido.len();
        if let Ok(sistema) = &mut de.sistema {
            sistema(&mut oido);
        }
        let van = (de.van)();
        let mut partes = yo.entra(&oido[..mio], van);
        partes.extend(ellos.entra(&oido[mio..], van));
        if ultima {
            partes.extend(yo.termina(van));
            partes.extend(ellos.termina(van));
        }
        for p in partes {
            let _ = sale.send(p);
        }
        if ellos.sono && !sonaron {
            sonaron = true;
            correo.mandar(Carta::Suenan);
        }
        if ultima {
            return van;
        }
        std::thread::sleep(PASO);
    }
}

/// Pasa a texto un pedazo, insistiendo. `None`: no hubo caso.
pub(crate) fn transcribir(
    sesion: &Session,
    estado: &Status,
    pcm: &[i16],
    esperar: usize,
    atrasado: &dyn Fn(bool),
) -> Option<String> {
    let mut veces = 0;
    let texto = loop {
        let tope = match voice::transcribe(sesion, estado, pcm) {
            Ok(t) => break Some(t),
            Err(Error::Http { .. }) => INSISTIR.min(esperar),
            Err(_) => esperar,
        };
        veces += 1;
        if veces >= tope {
            break None;
        }
        if veces == 1 {
            atrasado(true);
        }
        std::thread::sleep(REINTENTO);
    };
    if veces > 0 {
        atrasado(false);
    }
    texto
}

fn anotar(sesion: &Session, servidor: Arc<str>, abrir: Abrir, parar: &AtomicBool, correo: &Correo) {
    let estado = match dictado::listo(sesion) {
        Ok(e) => e,
        Err(que) => return correo.mandar(Carta::Falta(servidor, que)),
    };
    let de = match abrir() {
        Ok(de) => de,
        Err(por) => {
            return correo.mandar(Carta::NoEmpezo(match por {
                Traba::SinMicrofono => Falla::SinMicrofono,
                Traba::Otra(dice) => Falla::Dice(dice),
            }));
        }
    };
    correo.mandar(Carta::Empezo(de.sistema.as_ref().err().cloned()));
    let (sale, entra) = channel::<Parte>();
    let duro = std::thread::scope(|s| {
        s.spawn(move || {
            // Se carga mientras llega lo primero.
            let _ = voice::prepare(sesion);
            for p in entra {
                let atrasado = |si| correo.mandar(Carta::Atrasado(si));
                let texto = transcribir(sesion, &estado, &p.pcm, ESPERAR, &atrasado);
                correo.mandar(match texto {
                    Some(texto) => Carta::Dicho(Dicho {
                        en: p.desde,
                        quien: p.quien,
                        texto,
                    }),
                    None => Carta::Perdido,
                });
            }
        });
        let duro = escuchar(de, parar, &sale, correo);
        // Sin quien mande, el otro termina con lo que tenga y se va.
        drop(sale);
        duro
    });
    correo.mandar(Carta::Termino(duro));
}

impl App {
    pub fn abrir_reuniones(&mut self, abrir: bool, tx: &mut Tx) {
        if self.reunion.abierta == abrir {
            return;
        }
        // Como la ventana de Usage: de una.
        tx.instant();
        self.reunion.abierta = abrir;
        self.reunion.mirada = None;
        self.reunion.borrando = None;
        if !abrir {
            self.reunion.falla = None;
            return;
        }
        tx.blur();
        if let Some(l) = &self.reunion.libreta {
            self.reunion.actas = l.todas();
        }
        tx.request_poll();
    }

    /// Lo de adentro primero.
    pub fn escape_en_reuniones(&mut self, tx: &mut Tx) {
        if self.reunion.mirada.take().is_none() && !tx.key_repeat() {
            self.abrir_reuniones(false, tx);
        }
    }

    /// El servidor que va a pasar a texto lo que se oiga, y su sesión.
    fn sesion_de_reunion(&self) -> Option<(Arc<str>, Session)> {
        let elegido = self.quien_transcribe();
        let id = elegido.or_else(|| self.enlaces.keys().next().cloned())?;
        let sesion = self.enlaces.get(&id)?.session();
        Some((id, sesion))
    }

    pub fn empezar_reunion(&mut self, tx: &mut Tx) {
        if self.reunion.curso.is_some() {
            return;
        }
        self.reunion.mirada = None;
        // Lo que haya quedado de otro intento.
        if matches!(self.dictado.fase, dictado::Fase::Falla { .. }) {
            self.dejar_dictado();
        }
        let Some((id, sesion)) = self.sesion_de_reunion() else {
            let dice = "Connect a T3 Code server first: it is what turns speech into text.";
            self.reunion.falla = Some(Falla::Dice(dice.into()));
            return;
        };
        self.reunion.falla = None;
        self.reunion.turno += 1;
        let ahora = self.ahora_ms();
        let parar = Arc::<AtomicBool>::default();
        self.reunion.curso = Some(Curso {
            acta: Acta {
                id: t3_wire::new_id(),
                titulo: format!("Meeting, {}", self.cuando_fue(ahora)),
                empezo: ahora.max(0) as u64,
                duro: None,
                dichos: Vec::new(),
            },
            paso: Paso::Empezando,
            desde: self.reloj,
            suenan: false,
            sordo: None,
            atrasado: false,
            parar: parar.clone(),
        });
        let (tx_, _) = self.reunion.cartas.get_or_insert_with(channel);
        let correo = Correo {
            tx: tx_.clone(),
            turno: self.reunion.turno,
            avisar: self.avisar.clone(),
        };
        let abrir = self.reunion.abrir;
        hilo("t4-reunion", move || {
            anotar(&sesion, id, abrir, &parar, &correo);
        });
        tx.request_poll();
    }

    pub fn terminar_reunion(&mut self) {
        if let Some(c) = &mut self.reunion.curso {
            c.parar.store(true, Ordering::Relaxed);
            c.paso = Paso::Terminando;
        }
    }

    /// `Dec 23, 3:45 PM`.
    pub fn cuando_fue(&self, ms: i64) -> String {
        format!(
            "{}, {}",
            crate::formato::dia(ms),
            crate::formato::hora(ms, self.doce())
        )
    }

    pub fn adjuntar_reunion(&mut self, tx: &mut Tx) {
        let Some(a) = self.reunion.a_la_vista() else {
            return;
        };
        let nombre = format!(
            "meeting-{}.md",
            crate::formato::para_archivo(a.empezo as i64)
        );
        let texto = a.markdown();
        self.abrir_reuniones(false, tx);
        self.adjuntar_hecho(&nombre, texto.into_bytes());
        self.a_escribir(tx);
    }

    pub fn responder_borrar_reunion(&mut self, si: bool, _: &mut Tx) {
        let Some(id) = self.reunion.borrando.take().filter(|_| si) else {
            return;
        };
        let borro = self.reunion.libreta.as_ref().map(|l| l.borrar(&id));
        if let Some(Err(e)) = borro {
            self.reunion.falla = Some(Falla::Dice(format!("It could not be deleted: {e}.")));
            return;
        }
        self.reunion.actas.retain(|a| a.id != id);
        self.reunion.mirada = None;
    }

    fn guardar_reunion(&mut self) {
        let Some(c) = &self.reunion.curso else { return };
        let guardo = self.reunion.libreta.as_ref().map(|l| l.guardar(&c.acta));
        if let Some(Err(e)) = guardo {
            self.reunion.falla = Some(Falla::Dice(format!(
                "The meeting could not be saved: {e}. Copy it before closing T4."
            )));
        }
    }

    pub fn poll_reunion(&mut self, tx: &mut Tx) -> bool {
        let mut cambio = false;
        while let Some((_, cartas)) = &self.reunion.cartas
            && let Ok((turno, carta)) = cartas.try_recv()
        {
            let Some(c) = &mut self.reunion.curso else {
                continue;
            };
            if turno != self.reunion.turno {
                continue;
            }
            cambio = true;
            match carta {
                Carta::Empezo(sordo) => {
                    // Pudo tardar: antes pregunta macOS.
                    c.desde = self.reloj;
                    c.sordo = sordo;
                    if c.paso == Paso::Empezando {
                        c.paso = Paso::Grabando;
                    }
                }
                Carta::Suenan => c.suenan = true,
                Carta::Atrasado(si) => c.atrasado = si,
                Carta::Dicho(d) => {
                    c.acta.agregar(d);
                    if !c.acta.dichos.is_empty() {
                        self.guardar_reunion();
                    }
                }
                Carta::Perdido => {
                    let dice = "Part of what was said could not be turned into text.";
                    self.reunion.falla = Some(Falla::Dice(dice.into()));
                }
                Carta::Termino(duro) => {
                    c.acta.duro = Some(duro);
                    if c.acta.dichos.is_empty() {
                        self.reunion.curso = None;
                        self.reunion
                            .falla
                            .get_or_insert(Falla::Dice("No speech was heard.".into()));
                        continue;
                    }
                    self.guardar_reunion();
                    if let Some(c) = self.reunion.curso.take() {
                        self.reunion.mirada = Some(c.acta.id.clone());
                        self.reunion.actas.insert(0, c.acta);
                    }
                }
                Carta::NoEmpezo(por) => {
                    self.reunion.curso = None;
                    self.reunion.falla = Some(por);
                }
                Carta::Falta(servidor, que) => {
                    self.reunion.curso = None;
                    self.falta_la_voz(servidor, *que);
                }
            }
        }
        // El reloj, si se está viendo.
        if self.reunion.abierta && self.reunion.curso.is_some() {
            tx.wake_after_key(DESPERTAR, Duration::from_millis(500));
            cambio = true;
        }
        cambio
    }
}
