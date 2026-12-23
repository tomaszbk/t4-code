//! Anotar la pantalla: una barra flotante para dibujar, encuadrar y sacar fotos mientras se habla.
//! Al terminar queda todo en el borrador del hilo donde se empezó, para revisarlo.
//!
//! La idea es de Hex (https://github.com/anomalyco/hex, MIT). Son tres ventanas de Rune: lo dibujado,
//! que sale en las fotos, y el marco y la barra, que no.

use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use rune::{AppHandle, OverlayHandle, OverlayInput, Tx};
use t3_state::sidebar::ThreadKey;
use t3_wire::Session;
use t4_anotar::{Camara, Encuadre, Rect, nombre, pantalla_de, permiso, puntero, rect_de};

use crate::anotar_obra::{Aviso, Hecha, Orden, Sentidos, Voz, trabajar};
use crate::anotar_ver::{Barra, Marco, Tinta, abrir_barra, abrir_marco, abrir_tinta};
use crate::app::App;
use crate::dictado;
use crate::navegador_red::hilo;
use crate::reunion::{Mic, transcribir};

const PASO: Duration = Duration::from_millis(50);
/// Cuántas veces se prueba con un pedazo si el servidor no contesta: medio minuto.
const ESPERAR: usize = 10;

/// Lo que comparten las tres ventanas y el que trabaja.
pub struct Sala {
    pub ordenes: Sender<Orden>,
    pub tinta: OnceLock<OverlayHandle<Tinta>>,
    pub marco: OnceLock<OverlayHandle<Marco>>,
    pub barra: OnceLock<OverlayHandle<Barra>>,
    /// La pantalla donde se abrió.
    pub pantalla: Rect,
}

impl Sala {
    pub fn abrir(mango: &AppHandle<App>, oscuro: bool) -> (Arc<Sala>, Receiver<Orden>) {
        let (ordenes, recibe) = channel();
        let sala = Arc::new(Sala {
            ordenes,
            tinta: OnceLock::new(),
            marco: OnceLock::new(),
            barra: OnceLock::new(),
            pantalla: pantalla_de(puntero()).rect,
        });
        let _ = sala.tinta.set(abrir_tinta(mango, &sala));
        let _ = sala.marco.set(abrir_marco(mango, &sala));
        let _ = sala.barra.set(abrir_barra(mango, &sala, oscuro));
        (sala, recibe)
    }

    pub fn ordenar(&self, o: Orden) {
        let _ = self.ordenes.send(o);
    }

    pub fn en_tinta(&self, f: impl FnOnce(&mut Tinta, &mut Tx) + Send + 'static) {
        if let Some(t) = self.tinta.get() {
            t.update(f);
        }
    }

    pub fn en_marco(&self, f: impl FnOnce(&mut Marco, &mut Tx) + Send + 'static) {
        if let Some(m) = self.marco.get() {
            m.update(f);
        }
    }

    pub fn en_barra(&self, f: impl FnOnce(&mut Barra, &mut Tx) + Send + 'static) {
        if let Some(b) = self.barra.get() {
            b.update(f);
        }
    }

    /// Para dibujar o elegir hay que recibir los clics; si no, pasan a lo de abajo.
    pub fn atrapar(&self, tinta: bool, marco: bool) {
        let como = |si| match si {
            true => OverlayInput::All,
            false => OverlayInput::None,
        };
        if let Some(t) = self.tinta.get() {
            t.set_input(como(tinta));
        }
        if let Some(m) = self.marco.get() {
            m.set_input(como(marco));
        }
    }

    fn cerrar(&self) {
        if let Some(t) = self.tinta.get() {
            t.close();
        }
        if let Some(m) = self.marco.get() {
            m.close();
        }
        if let Some(b) = self.barra.get() {
            b.close();
        }
    }
}

struct Curso {
    para: ThreadKey,
    sala: Arc<Sala>,
}

#[derive(Default)]
pub struct Anotar {
    curso: Option<Curso>,
    turno: u64,
    /// Ya se le hizo olvidar a macOS el permiso de la firma anterior: una sola vez, o borraría el nuevo.
    pub repedido: bool,
    pub mango: Option<AppHandle<App>>,
}

impl Anotar {
    pub fn en_curso(&self) -> bool {
        self.curso.is_some()
    }
}

/// Abre el micrófono y prepara quien lo pasa a texto, o dice por qué no hay voz.
fn voz(sesion: &Session) -> Result<Voz, String> {
    let estado = dictado::listo(sesion).map_err(|que| match *que {
        dictado::Carta::NoEmpezo { dice, .. } => dice,
        _ => "No voice yet: press the microphone next to Send once to download its model.".into(),
    })?;
    if !dictado::hay_permiso() {
        return Err("T4 can't use the microphone.".into());
    }
    let mut mic = Mic::default();
    let no = |e| format!("The microphone could not start: {e}.");
    mic.abrir().map_err(no)?;
    let sesion = sesion.clone();
    let preparar = sesion.clone();
    hilo("t4-anotar-modelo", move || {
        let _ = t3_wire::voice::prepare(&preparar);
    });
    Ok(Voz {
        mic: Box::new(move |sale| mic.leer(sale)),
        oir: Arc::new(move |pcm| transcribir(&sesion, &estado, pcm, ESPERAR, &|_| {})),
    })
}

fn sentidos(sesion: Option<Session>, sala: &Arc<Sala>) -> Sentidos {
    let (manda, voz_) = channel();
    hilo("t4-anotar-voz", move || {
        let _ = manda.send(match sesion {
            Some(s) => voz(&s),
            None => Err("No voice: connect a T3 Code server first.".into()),
        });
    });
    let (desde, foto) = (Instant::now(), sala.clone());
    Sentidos {
        puntero: Box::new(puntero),
        sacar: Box::new(move |que, punto| {
            let numeros = [
                foto.marco.get().and_then(OverlayHandle::window_number),
                foto.barra.get().and_then(OverlayHandle::window_number),
            ];
            let sin = numeros.into_iter().flatten().collect();
            Camara { sin }.sacar(que, punto)
        }),
        voz: voz_,
        van: Box::new(move || desde.elapsed().as_millis() as u64),
        paso: PASO,
    }
}

fn contar(sala: &Sala, a: Aviso) {
    match a {
        Aviso::Voz(v) => sala.en_barra(move |b, _| b.voz = Some(v)),
        Aviso::Foto { van, con_tinta } => {
            sala.en_barra(move |b, _| (b.fotos, b.falla) = (van, None));
            if con_tinta {
                sala.en_tinta(|t, _| t.limpiar());
            }
        }
        Aviso::NoSalio(por) => {
            sala.en_barra(move |b, _| b.falla = Some(format!("No picture: {por}.")));
            sala.en_tinta(|t, _| t.limpiar());
        }
        Aviso::Atrasado => sala.en_barra(|b, _| {
            b.falla = Some("Part of what you said could not be turned into text.".into());
        }),
    }
}

const AJUSTES_DE_PANTALLA: &str =
    "x-apple.systempreferences:com.apple.preference.security?Privacy_ScreenCapture";

fn sin_pantalla(primera: bool) -> &'static str {
    match primera {
        true => {
            "macOS needs your permission to take pictures of the screen. Allow T4 in the window it \
             just opened, then quit T4 and open it again."
        }
        false => {
            "Turn on T4 under Screen & System Audio Recording, then quit T4 and open it again. If it \
             is already on, remove it with the − button first and add it again."
        }
    }
}

impl App {
    /// El botón del compositor.
    pub fn anotar_pantalla(&mut self, tx: &mut Tx) {
        if self.anotar.en_curso() {
            return self.tirar_anotacion();
        }
        let (Some(key), Some(mango)) = (self.se_puede(), self.anotar.mango.clone()) else {
            return;
        };
        if !permiso() {
            let primera = !std::mem::replace(&mut self.anotar.repedido, true);
            self.escrito_mut().error = Some(sin_pantalla(primera).into());
            if !primera {
                // macOS pregunta una sola vez: después hay que ir a buscarlo.
                if let Err(e) = tx.open_url(AJUSTES_DE_PANTALLA) {
                    eprintln!("t4: could not open System Settings: {e}");
                }
                return;
            }
            self.guardar_ya();
            hilo("t4-permiso", || {
                t4_anotar::olvidar_permiso();
                t4_anotar::pedir_permiso();
            });
            return;
        }
        // Se usa el mismo micrófono.
        self.dejar_dictado();
        self.anotar.turno += 1;
        let turno = self.anotar.turno;
        let sesion = self.quien_transcribe();
        let sesion = sesion.and_then(|id| self.enlaces.get(&id).map(|l| l.session()));
        let (sala, recibe) = Sala::abrir(&mango, self.tema().oscuro);
        let suya = sala.clone();
        hilo("t4-anotar", move || {
            let s = sentidos(sesion, &suya);
            let hecha = trabajar(s, &recibe, &|a| contar(&suya, a));
            mango.update(move |s, tx| s.recibir_anotacion(turno, hecha, tx));
        });
        self.anotar.curso = Some(Curso { para: key, sala });
        tx.request_poll();
    }

    pub fn tirar_anotacion(&mut self) {
        if let Some(c) = &self.anotar.curso {
            c.sala.ordenar(Orden::Tirar);
        }
    }

    fn recibir_anotacion(&mut self, turno: u64, hecha: Option<Hecha>, tx: &mut Tx) {
        if turno != self.anotar.turno {
            return;
        }
        let Some(c) = self.anotar.curso.take() else {
            return;
        };
        c.sala.cerrar();
        if let Some(h) = hecha {
            self.poner_anotacion(&c.para, h);
            self.poner_activo(c.para);
            self.mostrar_el_chat(tx);
            tx.focus_window("main");
            if !rune::is_headless() {
                hilo("t4-al-frente", t4_anotar::al_frente);
            }
            self.a_escribir(tx);
        }
    }

    pub fn poner_anotacion(&mut self, key: &ThreadKey, h: Hecha) {
        let con_nombre = |(n, jpeg)| (format!("{}.jpg", nombre(n + 1)), jpeg);
        let fotos: Vec<_> = h.fotos.into_iter().enumerate().map(con_nombre).collect();
        self.poner_con_fotos(key, &h.texto, fotos);
        if h.perdido {
            let dice = "Part of what you said could not be turned into text.";
            self.comp.estado_mut(Some(key)).error = Some(dice.into());
        }
    }
}

/// Dónde dibujar el marco, contado desde la esquina de esa pantalla.
pub fn marco_en(que: Encuadre, pantalla: Rect) -> Option<Rect> {
    let r = match que {
        Encuadre::Pantalla => return None,
        Encuadre::Area(r) => r,
        Encuadre::Ventana(id) => rect_de(id)?,
    };
    let r = r.comun(pantalla);
    (r.w > 0.0 && r.h > 0.0).then_some(Rect {
        x: r.x - pantalla.x,
        y: r.y - pantalla.y,
        ..r
    })
}
