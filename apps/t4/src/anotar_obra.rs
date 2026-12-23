//! El trabajo de una anotación, sin nada de interfaz: escucha, sigue al puntero, saca las fotos y
//! junta cada «acá» con la foto de lo que se estaba señalando.
//!
//! ```text
//!  puntero quieto mientras se habla ─► foto por las dudas ─┐
//!  voz ─► pedazo ─► texto ─► cuándo se dijo «acá» ─────────┴─► la foto de ese momento, y las demás se tiran
//! ```

use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use t4_anotar::{Dicho, Encuadre, Nota, ubicar};
use t4_reunion::{Cortador, FRECUENCIA, Parte, Quien};

/// Más bajo que esto no es alguien hablando.
const VOZ: f32 = 0.006;
/// Se sigue «hablando» este rato después de la última palabra.
const HABLANDO: u64 = 1_200;
/// Con el puntero quieto este rato, se está señalando algo.
const QUIETO: u64 = 150;
/// Cuánto se tiene que mover para que sea otra cosa, en puntos.
const OTRO_LUGAR: f64 = 8.0;
/// Aunque no se mueva: puede haber cambiado lo que hay abajo.
const CADA: u64 = 2_000;
/// A esta distancia de un «acá», la foto pedida a mano es la de ese «acá».
const CERCA_A_MANO: u64 = 2_500;
const CERCA: u64 = 3_000;
/// Un segundo «esto» sin moverse y enseguida habla de lo mismo.
const LO_MISMO: u64 = 2_500;
const MISMO_LUGAR: f64 = 40.0;

pub type Punto = [f64; 2];
pub type Leer = Box<dyn FnMut(&mut Vec<f32>) + Send>;
pub type Sacar = Box<dyn Fn(Encuadre, Option<Punto>) -> Result<Vec<u8>, String> + Send + Sync>;
pub type Oir = Arc<dyn Fn(&[i16]) -> Option<String> + Send + Sync>;

/// El micrófono y quien lo pasa a texto.
pub struct Voz {
    pub mic: Leer,
    /// Insiste. `None`: no hubo caso.
    pub oir: Oir,
}

/// Con qué se mira y se escucha.
pub struct Sentidos {
    pub puntero: Box<dyn FnMut() -> Punto>,
    pub sacar: Sacar,
    /// Tarda en llegar: hay que cargar el modelo, y quizás pregunta macOS.
    pub voz: Receiver<Result<Voz, String>>,
    /// Milisegundos desde que empezó.
    pub van: Box<dyn FnMut() -> u64>,
    pub paso: Duration,
}

pub enum Orden {
    /// Con lo dibujado, y hace cuánto se terminó de dibujar.
    Foto {
        con_tinta: bool,
        hace: u64,
    },
    Encuadre(Encuadre),
    Pausar(bool),
    Terminar,
    Tirar,
}

pub enum Aviso {
    /// Escucha, o por qué no.
    Voz(Result<(), String>),
    Foto {
        van: usize,
        con_tinta: bool,
    },
    NoSalio(String),
    Atrasado,
}

#[derive(Debug, Default, PartialEq)]
pub struct Hecha {
    pub texto: String,
    /// En el orden en que las nombra el texto.
    pub fotos: Vec<Vec<u8>>,
    /// Algo de lo que se dijo no se pudo pasar a texto.
    pub perdido: bool,
}

struct Foto {
    id: u64,
    en: u64,
    /// Hasta cuándo valió: el puntero se fue, o se sacó otra.
    hasta: Option<u64>,
    punto: Punto,
    a_mano: bool,
    /// Está nombrada en el texto.
    puesta: bool,
    jpeg: Option<Vec<u8>>,
}

impl Foto {
    /// Cuánto le erra a ese momento. Lo que vale es dónde estaba el puntero al decirlo: la que
    /// sigue puede estar más cerca y ser de otra cosa.
    fn lejos_de(&self, en: u64) -> u64 {
        match self.hasta {
            _ if en < self.en => self.en - en,
            Some(hasta) => en.saturating_sub(hasta),
            None => 0,
        }
    }
}

type Fotos = Mutex<Vec<Foto>>;

fn abiertas(f: &Fotos) -> MutexGuard<'_, Vec<Foto>> {
    f.lock().unwrap_or_else(PoisonError::into_inner)
}

fn lejos([a, b]: Punto, [x, y]: Punto) -> f64 {
    (a - x).hypot(b - y)
}

fn muestras(ms: u64) -> usize {
    ms as usize * FRECUENCIA as usize / 1_000
}

/// El último «acá»: cuándo y dónde.
type Ultima = Option<(u64, Punto)>;

/// Le pone a lo que se dijo las fotos que le tocan.
fn colocar(p: &Parte, texto: String, fotos: &Fotos, ultima: &mut Ultima, oir: &Oir) -> Dicho {
    let hasta = p.desde + p.pcm.len() as u64 * 1_000 / u64::from(FRECUENCIA);
    let senas = ubicar(&texto, &p.pcm, |pcm| oir(pcm));
    let mut puestas = Vec::new();
    {
        let mut fotos = abiertas(fotos);
        for u in senas {
            let en = p.desde + u.en as u64 * 1_000 / u64::from(FRECUENCIA);
            let cual = |a_mano: bool, max: u64| {
                let todas = fotos.iter().enumerate().filter(|(_, f)| f.a_mano == a_mano);
                let cerca = todas.map(|(n, f)| (f.lejos_de(en), n));
                cerca.filter(|(d, _)| *d <= max).min().map(|(_, n)| n)
            };
            let Some(n) = cual(true, CERCA_A_MANO).or_else(|| cual(false, CERCA)) else {
                continue;
            };
            let f = &mut fotos[n];
            let repite = ultima.is_some_and(|(antes, donde)| {
                en.abs_diff(antes) <= LO_MISMO && lejos(donde, f.punto) <= MISMO_LUGAR
            });
            *ultima = Some((en, f.punto));
            if repite && (!f.a_mano || f.puesta) {
                continue;
            }
            f.puesta = true;
            puestas.push((u.palabra, f.id));
        }
    }
    // Las pedidas a mano que no nombró van donde se iba hablando.
    let sin_nombrar: Vec<(u64, u64)> = abiertas(fotos)
        .iter()
        .filter(|f| f.a_mano && !f.puesta && (p.desde..=hasta).contains(&f.en))
        .map(|f| (f.id, f.en))
        .collect();
    let total = texto.split_whitespace().count();
    for (id, en) in sin_nombrar {
        let corte = muestras(en - p.desde).min(p.pcm.len());
        let Some(antes) = oir(&p.pcm[..corte]).filter(|_| total > 0) else {
            continue;
        };
        let palabra = antes.split_whitespace().count().clamp(1, total) - 1;
        puestas.push((palabra, id));
        if let Some(f) = abiertas(fotos).iter_mut().find(|f| f.id == id) {
            f.puesta = true;
        }
    }
    // Las sacadas por las dudas que ya no pueden ser de nadie.
    abiertas(fotos).retain(|f| {
        let sirve = f.hasta.is_none_or(|h| h + CERCA >= hasta);
        f.a_mano || f.puesta || sirve
    });
    puestas.sort_unstable();
    Dicho {
        desde: p.desde,
        hasta,
        texto,
        fotos: puestas,
    }
}

struct Pedido {
    id: u64,
    encuadre: Encuadre,
    punto: Option<Punto>,
    con_tinta: bool,
    a_mano: bool,
}

/// Hasta que se termine. `None`: se tiró.
pub fn trabajar(
    mut s: Sentidos,
    ordenes: &Receiver<Orden>,
    avisar: &(dyn Fn(Aviso) + Sync),
) -> Option<Hecha> {
    let fotos = Fotos::default();
    let sacar = &s.sacar;
    let (pide, pedidos) = channel::<Pedido>();
    let (habla, partes) = channel::<(Parte, Oir)>();
    let (termino, dichos, perdido) = std::thread::scope(|hilos| {
        let fotografo = hilos.spawn(|| fotografiar(sacar, pedidos, &fotos, avisar));
        let oyente = hilos.spawn(|| pasar_a_texto(partes, &fotos, avisar));
        let bucle = Bucle {
            puntero: &mut s.puntero,
            voz: &s.voz,
            van: &mut s.van,
            paso: s.paso,
        };
        let termino = bucle.correr(ordenes, &fotos, pide, habla, avisar);
        let _ = fotografo.join();
        let (dichos, perdido) = oyente.join().unwrap_or_default();
        (termino, dichos, perdido)
    });
    if !termino {
        return None;
    }
    let mut fotos = fotos.into_inner().unwrap_or_else(PoisonError::into_inner);
    fotos.retain(|f| f.jpeg.is_some() && (f.a_mano || f.puesta));
    let salio = |id: u64| fotos.iter().any(|f| f.id == id);
    let mut dichos: Vec<Dicho> = dichos;
    for d in &mut dichos {
        d.fotos.retain(|(_, id)| salio(*id));
    }
    let sueltas = fotos.iter().filter(|f| !f.puesta);
    let nota = Nota {
        sueltas: sueltas.map(|f| (f.en, f.id)).collect(),
        dichos,
    };
    let (texto, orden) = nota.armar();
    let jpeg = |id: u64| fotos.iter().find(|f| f.id == id)?.jpeg.clone();
    Some(Hecha {
        texto,
        fotos: orden.into_iter().filter_map(jpeg).collect(),
        perdido,
    })
}

fn fotografiar(
    sacar: &(dyn Fn(Encuadre, Option<Punto>) -> Result<Vec<u8>, String> + Send + Sync),
    pedidos: Receiver<Pedido>,
    fotos: &Fotos,
    avisar: &(dyn Fn(Aviso) + Sync),
) {
    for p in pedidos {
        // Lo dibujado ya señala: el aro estorba.
        let salio = sacar(p.encuadre, p.punto.filter(|_| !p.con_tinta));
        let mut todas = abiertas(fotos);
        match salio {
            Ok(jpeg) => {
                if let Some(f) = todas.iter_mut().find(|f| f.id == p.id) {
                    f.jpeg = Some(jpeg);
                }
                let van = todas.iter().filter(|f| f.a_mano && f.jpeg.is_some());
                let van = van.count();
                drop(todas);
                if p.a_mano {
                    avisar(Aviso::Foto {
                        van,
                        con_tinta: p.con_tinta,
                    });
                }
            }
            Err(por) => {
                todas.retain(|f| f.id != p.id);
                drop(todas);
                if p.a_mano {
                    avisar(Aviso::NoSalio(por));
                }
            }
        }
    }
}

fn pasar_a_texto(
    partes: Receiver<(Parte, Oir)>,
    fotos: &Fotos,
    avisar: &(dyn Fn(Aviso) + Sync),
) -> (Vec<Dicho>, bool) {
    let mut dichos = Vec::new();
    let mut perdido = false;
    let mut ultima = None;
    for (p, oir) in partes {
        match oir(&p.pcm) {
            Some(texto) => dichos.push(colocar(&p, texto, fotos, &mut ultima, &oir)),
            None => {
                perdido = true;
                avisar(Aviso::Atrasado);
            }
        }
    }
    (dichos, perdido)
}

struct Bucle<'a> {
    puntero: &'a mut dyn FnMut() -> Punto,
    voz: &'a Receiver<Result<Voz, String>>,
    van: &'a mut dyn FnMut() -> u64,
    paso: Duration,
}

impl Bucle<'_> {
    /// `false`: se tiró.
    fn correr(
        self,
        ordenes: &Receiver<Orden>,
        fotos: &Fotos,
        pide: Sender<Pedido>,
        habla: Sender<(Parte, Oir)>,
        avisar: &(dyn Fn(Aviso) + Sync),
    ) -> bool {
        let mut voz: Option<Voz> = None;
        let mut yo = Cortador::nuevo(Quien::Yo);
        let mut encuadre = Encuadre::default();
        let mut pausa = false;
        let mut proxima = 1u64;
        let mut oido = Vec::new();
        // Cuándo se habló por última vez, y dónde está el puntero desde cuándo.
        let mut hablo: Option<u64> = None;
        let mut parado = ((self.puntero)(), 0u64);
        // La última sacada por las dudas.
        let mut antes: Option<(Punto, u64)> = None;
        loop {
            let ahora = (self.van)();
            let donde = (self.puntero)();
            if let Ok(v) = self.voz.try_recv() {
                avisar(Aviso::Voz(v.as_ref().map(|_| ()).map_err(Clone::clone)));
                voz = v.ok();
            }
            oido.clear();
            if let Some(v) = &mut voz {
                (v.mic)(&mut oido);
            }
            if pausa {
                oido.clear();
            }
            let fuerza = oido.iter().map(|m| m * m).sum::<f32>() / oido.len().max(1) as f32;
            if fuerza.sqrt() > VOZ {
                hablo = Some(ahora);
            }
            let mut salen = yo.entra(&oido, ahora);
            let mut sacar = |encuadre: Encuadre, a_mano: bool, con_tinta: bool, en: u64| {
                let id = proxima;
                proxima += 1;
                abiertas(fotos).push(Foto {
                    id,
                    en,
                    hasta: a_mano.then_some(en),
                    punto: donde,
                    a_mano,
                    puesta: false,
                    jpeg: None,
                });
                let _ = pide.send(Pedido {
                    id,
                    encuadre,
                    punto: Some(donde),
                    con_tinta,
                    a_mano,
                });
            };
            let mut fin = None;
            loop {
                match ordenes.try_recv() {
                    Ok(Orden::Foto { con_tinta, hace }) => {
                        sacar(encuadre, true, con_tinta, ahora.saturating_sub(hace));
                    }
                    // Vale para las que se saquen desde ahora.
                    Ok(Orden::Encuadre(e)) => encuadre = e,
                    Ok(Orden::Pausar(si)) => {
                        pausa = si;
                        salen.extend(yo.termina(ahora));
                    }
                    Ok(Orden::Terminar) => fin = Some(true),
                    Ok(Orden::Tirar) | Err(TryRecvError::Disconnected) => fin = Some(false),
                    Err(TryRecvError::Empty) => break,
                }
                if fin.is_some() {
                    break;
                }
            }
            if lejos(donde, parado.0) > 1.0 {
                parado = (donde, ahora);
            }
            let vencer = |fuera: &dyn Fn(&Foto) -> bool| {
                for f in abiertas(fotos).iter_mut() {
                    if f.hasta.is_none() && fuera(f) {
                        f.hasta = Some(ahora);
                    }
                }
            };
            vencer(&|f| lejos(f.punto, donde) > OTRO_LUGAR);
            let hablando = hablo.is_some_and(|h| ahora.saturating_sub(h) <= HABLANDO);
            let senala = match antes {
                None => true,
                Some((punto, cuando)) => {
                    let otro = lejos(punto, donde) > OTRO_LUGAR;
                    otro && ahora - parado.1 >= QUIETO || ahora - cuando >= CADA
                }
            };
            if hablando && senala && !pausa && fin.is_none() {
                antes = Some((donde, ahora));
                vencer(&|_| true);
                sacar(encuadre, false, false, ahora);
            }
            if fin == Some(true) {
                salen.extend(yo.termina(ahora));
            }
            if fin != Some(false)
                && let Some(v) = &voz
            {
                for p in salen {
                    let _ = habla.send((p, v.oir.clone()));
                }
            }
            if let Some(fin) = fin {
                return fin;
            }
            std::thread::sleep(self.paso);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Alguien que dice una palabra por segundo desde el segundo 1, y después se calla.
    fn voz(frase: &'static str) -> Voz {
        let palabras: Vec<&str> = frase.split_whitespace().collect();
        let habla = palabras.len() * 16_000;
        let mut en = 0;
        Voz {
            mic: Box::new(move |sale| {
                let trozo = (en..en + 800).map(|n| match (16_000..16_000 + habla).contains(&n) {
                    true => (n as f32 * 0.1).sin() * 0.2,
                    false => 0.0,
                });
                sale.extend(trozo);
                en += 800;
            }),
            // El pedazo empieza un rato antes de la voz: lo que está en cero no cuenta.
            oir: Arc::new(move |pcm| {
                let suena = pcm.iter().filter(|m| **m != 0).count();
                let van = (suena as f32 / 15_990.0) as usize;
                Some(palabras[..van.min(palabras.len())].join(" "))
            }),
        }
    }

    /// Corre `segundos` de 50 ms por vuelta. Cada foto dice dónde estaba el puntero.
    fn correr(
        frase: &'static str,
        segundos: u64,
        puntero: fn(u64) -> Punto,
        ordenes: Vec<(u64, Orden)>,
    ) -> (Option<Hecha>, usize) {
        let (da, voz_) = channel();
        let _ = da.send(match frase {
            "" => Err("No.".to_owned()),
            _ => Ok(voz(frase)),
        });
        let (manda, recibe) = channel();
        let mut ordenes = ordenes;
        ordenes.push((segundos * 1_000, Orden::Terminar));
        let ahora = Arc::new(std::sync::atomic::AtomicU64::new(0));
        let reloj = ahora.clone();
        let mut faltan = ordenes.into_iter().peekable();
        let sacadas = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let cuenta = sacadas.clone();
        let s = Sentidos {
            puntero: Box::new(move || puntero(ahora.load(std::sync::atomic::Ordering::SeqCst))),
            sacar: Box::new(move |e, p| {
                cuenta.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                Ok(format!("{e:?} {p:?}").into_bytes())
            }),
            voz: voz_,
            van: Box::new(move || {
                let va = reloj.fetch_add(50, std::sync::atomic::Ordering::SeqCst) + 50;
                while let Some((_, o)) = faltan.next_if(|(en, _)| *en <= va) {
                    let _ = manda.send(o);
                }
                va
            }),
            paso: Duration::ZERO,
        };
        let hecha = trabajar(s, &recibe, &|_| {});
        let van = sacadas.load(std::sync::atomic::Ordering::SeqCst);
        (hecha, van)
    }

    fn texto(f: &[u8]) -> String {
        String::from_utf8(f.to_vec()).unwrap()
    }

    #[test]
    fn cada_aca_se_queda_con_lo_que_se_senalaba() {
        // Señala una cosa hasta el segundo 5, y después otra.
        let puntero = |ms: u64| match ms {
            // Se va enseguida de nombrarlo: la foto siguiente queda más cerca que la suya.
            ..3_200 => [100.0, 100.0],
            _ => [700.0, 300.0],
        };
        let frase = "bueno acá cambiá el texto y acá, alineá todo";
        let (hecha, sacadas) = correr(frase, 14, puntero, Vec::new());
        let hecha = hecha.unwrap();
        assert_eq!(
            hecha.texto,
            "bueno acá [mark-1] cambiá el texto y acá [mark-2], alineá todo"
        );
        let fotos: Vec<_> = hecha.fotos.iter().map(|f| texto(f)).collect();
        assert_eq!(
            fotos,
            [
                "Pantalla Some([100.0, 100.0])",
                "Pantalla Some([700.0, 300.0])"
            ]
        );
        // Una cada dos segundos, no una por vuelta.
        assert!((4..=8).contains(&sacadas), "{sacadas}");
    }

    #[test]
    fn lo_dibujado_manda_y_no_se_repite_lo_mismo() {
        let area = Encuadre::Area(t4_anotar::Rect {
            w: 9.0,
            h: 9.0,
            ..Default::default()
        });
        let ordenes = vec![
            (500, Orden::Encuadre(area)),
            (
                5_500,
                Orden::Foto {
                    con_tinta: true,
                    hace: 1_500,
                },
            ),
        ];
        let frase = "mirá esto de acá que quedó torcido";
        let (hecha, _) = correr(frase, 12, |_| [5.0, 5.0], ordenes);
        let hecha = hecha.unwrap();
        assert_eq!(hecha.texto, "mirá esto [mark-1] de acá que quedó torcido");
        assert_eq!(hecha.fotos.len(), 1);
        assert!(
            texto(&hecha.fotos[0]).starts_with("Area") && texto(&hecha.fotos[0]).ends_with("None")
        );
    }

    #[test]
    fn sin_voz_quedan_las_fotos_en_orden_y_se_puede_tirar_todo() {
        let foto = |en| {
            let con_tinta = false;
            (en, Orden::Foto { con_tinta, hace: 0 })
        };
        let puntero = |ms: u64| [ms as f64, 0.0];
        let (hecha, sacadas) = correr("", 5, puntero, vec![foto(1_000), foto(3_000)]);
        let hecha = hecha.unwrap();
        assert_eq!((&*hecha.texto, sacadas), ("[mark-1]\n[mark-2]", 2));
        assert_eq!(texto(&hecha.fotos[1]), "Pantalla Some([3000.0, 0.0])");
        let (tirada, _) = correr("acá no", 5, puntero, vec![(3_000, Orden::Tirar)]);
        assert_eq!(tirada, None);
    }

    #[test]
    fn una_foto_entre_dos_palabras_queda_ahi() {
        let ordenes = vec![(
            4_100,
            Orden::Foto {
                con_tinta: false,
                hace: 0,
            },
        )];
        let (hecha, _) = correr("uno dos tres cuatro cinco", 10, |_| [1.0, 1.0], ordenes);
        assert_eq!(hecha.unwrap().texto, "uno dos tres [mark-1] cuatro cinco");
    }
}
