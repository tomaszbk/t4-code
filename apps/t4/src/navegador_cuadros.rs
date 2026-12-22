//! El camino de cada cuadro: del socket a la superficie que dibuja Rune, sin pasar por el hilo de la
//! interfaz.

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Instant;

use rune::native_surface::{ByteFrame, Format};
use rune::{ColorInfo, NativeSurface};

/// Un cuadro decodificado, para quien mide.
pub struct Decodificado<'a> {
    pub llego: Instant,
    pub listo: Instant,
    pub bytes: usize,
    pub ancho: usize,
    pub bgra: &'a [u8],
}

pub type Testigo = Box<dyn FnMut(&Decodificado) + Send>;

#[derive(Default)]
struct Espera {
    jpeg: Option<(Instant, Vec<u8>)>,
    cerrado: bool,
}

struct Comun {
    espera: Mutex<Espera>,
    hay: Condvar,
    testigo: Mutex<Option<Testigo>>,
    cuadros: AtomicU64,
    ancho: AtomicU32,
    /// Lo que quedó en la superficie es de una conexión anterior.
    viejo: AtomicBool,
}

/// La superficie de una pestaña y el hilo que la pinta. Guarda el último cuadro aunque se
/// desconecte, así volver a la pestaña la muestra enseguida.
#[derive(Clone)]
pub struct Pintor {
    pub superficie: NativeSurface,
    comun: Arc<Comun>,
}

impl Pintor {
    pub fn nuevo(superficie: NativeSurface) -> std::io::Result<Self> {
        let comun = Arc::new(Comun {
            espera: Mutex::default(),
            hay: Condvar::new(),
            testigo: Mutex::default(),
            cuadros: AtomicU64::new(0),
            ancho: AtomicU32::new(0),
            viejo: AtomicBool::new(false),
        });
        let (c, s) = (comun.clone(), superficie.clone());
        std::thread::Builder::new()
            .name("t4-cuadros".into())
            .spawn(move || pintar(&c, &s))?;
        Ok(Self { superficie, comun })
    }

    fn espera(&self) -> MutexGuard<'_, Espera> {
        self.comun
            .espera
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// Deja un solo JPEG esperando: si llega otro antes de decodificarlo, lo reemplaza.
    pub fn poner(&self, jpeg: Vec<u8>) {
        self.espera().jpeg = Some((Instant::now(), jpeg));
        self.comun.hay.notify_one();
    }

    pub fn cerrar(&self) {
        self.espera().cerrado = true;
        self.comun.hay.notify_one();
    }

    /// Cuántos cuadros dibujó.
    pub fn cuadros(&self) -> u64 {
        self.comun.cuadros.load(Ordering::Acquire)
    }

    pub fn envejecer(&self) {
        self.comun.viejo.store(true, Ordering::Release);
    }

    /// Si ya hay un cuadro de la conexión de ahora.
    pub fn al_dia(&self) -> bool {
        self.cuadros() > 0 && !self.comun.viejo.load(Ordering::Acquire)
    }

    /// El ancho en píxeles del último cuadro.
    pub fn ancho(&self) -> u32 {
        self.comun.ancho.load(Ordering::Relaxed)
    }

    pub fn mirar(&self, testigo: Option<Testigo>) {
        *self
            .comun
            .testigo
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = testigo;
    }
}

fn pintar(comun: &Comun, superficie: &NativeSurface) {
    loop {
        let (llego, jpeg) = {
            let mut espera = comun.espera.lock().unwrap_or_else(PoisonError::into_inner);
            loop {
                if espera.cerrado {
                    return;
                }
                if let Some(j) = espera.jpeg.take() {
                    break j;
                }
                espera = comun
                    .hay
                    .wait(espera)
                    .unwrap_or_else(PoisonError::into_inner);
            }
        };
        let Some((ancho, alto, bgra)) = t4_imagen::bgra(&jpeg) else {
            continue;
        };
        if let Some(testigo) = comun
            .testigo
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_mut()
        {
            testigo(&Decodificado {
                llego,
                listo: Instant::now(),
                bytes: jpeg.len(),
                ancho,
                bgra: &bgra,
            });
        }
        let cuadro = ByteFrame::new(
            ancho as u32,
            alto as u32,
            Format::Bgra,
            ColorInfo::default(),
            [bgra, Vec::new()],
        );
        let id = comun.cuadros.load(Ordering::Relaxed) + 1;
        if superficie.push_bytes(cuadro, id).is_ok() {
            comun.ancho.store(ancho as u32, Ordering::Relaxed);
            comun.viejo.store(false, Ordering::Release);
            comun.cuadros.store(id, Ordering::Release);
        }
    }
}
