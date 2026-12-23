//! Los hilos que se ven en la barra se traen antes de abrirlos: con el servidor en otra computadora,
//! pedirlos recién al tocarlos se nota. Queda la copia de siempre, que es lo primero que se muestra
//! al abrir, y lo que falte llega después.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, UNIX_EPOCH};

use rune::{Tx, WakeKey};
use t3_state::cache::{save_thread, saved_at};
use t3_state::sidebar::{Connection, Section, Sidebar, Status, ThreadKey};
use t3_state::thread::Request;
use t3_state::{Link, Options, Thread};

use crate::app::App;

/// Cuántos de cada servidor. En el teléfono, menos: puede estar con los datos.
const CUANTOS: usize = if cfg!(target_os = "android") { 6 } else { 12 };
/// Cuánto se deja el puntero sobre una fila para pensar que se la va a abrir.
const APUNTADO: f64 = 0.08;
const DESPIERTA: WakeKey = WakeKey::new(0x7434_00f0);

#[derive(Default)]
pub struct Precarga {
    /// La lista con la que se decidió la última vez.
    lista: Option<Arc<Sidebar>>,
    /// De cuándo es lo que ya se trajo.
    traidos: HashMap<ThreadKey, i64>,
    /// Los servidores a los que se les está pidiendo, de a un hilo.
    ocupados: Arc<Mutex<HashSet<Arc<str>>>>,
    apunta: Option<(ThreadKey, f64)>,
    #[cfg(test)]
    pub apagada: bool,
}

fn tomar(o: &Mutex<HashSet<Arc<str>>>) -> MutexGuard<'_, HashSet<Arc<str>>> {
    o.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Lo que hay que traer de cada servidor, y de cuándo es.
fn faltan(
    lista: &Sidebar,
    traidos: &HashMap<ThreadKey, i64>,
    abiertos: &HashSet<ThreadKey>,
) -> HashMap<Arc<str>, Vec<(ThreadKey, i64)>> {
    let mut todos: HashMap<_, Vec<_>> = HashMap::new();
    let conectados = lista.environments.iter();
    for e in conectados.filter(|e| e.link == Connection::Online) {
        todos.insert(e.id.clone(), Vec::new());
    }
    let mut vistos: HashMap<&Arc<str>, usize> = HashMap::new();
    let a_mano = |s: Section| matches!(s, Section::Pinned | Section::Active | Section::Working);
    let filas = lista.shelves.iter().filter(|s| a_mano(s.section));
    for r in filas.flat_map(|s| &s.rows) {
        let Some(suyos) = todos.get_mut(&r.key.environment) else {
            continue;
        };
        let van = vistos.entry(&r.key.environment).or_default();
        *van += 1;
        if *van > CUANTOS || abiertos.contains(&r.key) {
            continue;
        }
        let at = r.at.unwrap_or(0);
        let toca = match traidos.get(&r.key) {
            // El que trabaja cambia todo el tiempo: se vuelve a traer cuando para.
            Some(antes) => *antes < at && r.status != Status::Working,
            None => true,
        };
        if toca {
            suyos.push((r.key.clone(), at));
        }
    }
    todos.retain(|_, suyos| !suyos.is_empty());
    todos
}

/// Trae un hilo y deja la copia, salvo que ya haya una así de nueva.
fn traer(link: &Link, copias: &std::path::Path, key: &ThreadKey, at: i64) {
    let guardado = saved_at(copias, key).and_then(|t| t.duration_since(UNIX_EPOCH).ok());
    if guardado.is_some_and(|t| t.as_millis() as i64 >= at) {
        return;
    }
    let mut hilo = Thread::new(key.thread.to_string(), Options::default());
    let Request::Snapshot(ruta) = hilo.begin() else {
        return;
    };
    // Si no se puede, se trae al abrirlo, como siempre.
    if let Ok(cuerpo) = link.session().get(&ruta) {
        hilo.snapshot(cuerpo.get());
        let _ = save_thread(copias, key, &hilo);
    }
}

impl App {
    /// El puntero pasa por una fila: si se queda, su hilo se trae aunque no sea de los primeros.
    pub fn apuntar_hilo(&mut self, key: &ThreadKey, dentro: bool, tx: &mut Tx) {
        let p = &mut self.precarga;
        if dentro {
            p.apunta = Some((key.clone(), self.reloj + APUNTADO));
            tx.wake_after_key(DESPIERTA, Duration::from_secs_f64(APUNTADO));
        } else if p.apunta.as_ref().is_some_and(|a| a.0 == *key) {
            p.apunta = None;
        }
    }

    pub fn poll_precarga(&mut self) {
        #[cfg(test)]
        if self.precarga.apagada {
            return;
        }
        let Some(copias) = self.almacen.as_ref().map(|a| a.copias()) else {
            return;
        };
        let lista = self.barra.lado.clone();
        let ahora = self.reloj;
        let apuntado = self.precarga.apunta.take_if(|a| a.1 <= ahora);
        let igual = self.precarga.lista.as_ref();
        let igual = igual.is_some_and(|l| Arc::ptr_eq(l, &lista));
        if igual && apuntado.is_none() {
            return;
        }
        let abiertos: HashSet<_> = self.hilos.iter().map(|a| a.key.clone()).collect();
        if let Some((key, _)) = apuntado {
            let conectado = self.conectado(&key.environment);
            if conectado && !abiertos.contains(&key) && !self.precarga.traidos.contains_key(&key) {
                self.traer_aparte(key.environment.clone(), vec![(key, 0)], &copias, false);
            }
        }
        if igual {
            return;
        }
        let ocupados = self.precarga.ocupados.clone();
        let mut despues = false;
        for (id, suyos) in faltan(&lista, &self.precarga.traidos, &abiertos) {
            if tomar(&ocupados).contains(&id) {
                despues = true;
                continue;
            }
            self.traer_aparte(id, suyos, &copias, true);
        }
        // Con uno ocupado se vuelve a mirar cuando avise.
        self.precarga.lista = (!despues).then_some(lista);
    }

    fn traer_aparte(
        &mut self,
        id: Arc<str>,
        suyos: Vec<(ThreadKey, i64)>,
        copias: &std::path::Path,
        en_orden: bool,
    ) {
        let Some(link) = self.enlaces.get(&id).cloned() else {
            return;
        };
        self.precarga.traidos.extend(suyos.iter().cloned());
        let (ocupados, avisar) = (self.precarga.ocupados.clone(), self.avisador());
        let copias: PathBuf = copias.into();
        if en_orden {
            tomar(&ocupados).insert(id.clone());
        }
        let _ = std::thread::Builder::new()
            .name("t4-precarga".into())
            .spawn(move || {
                for (key, at) in suyos {
                    traer(&link, &copias, &key, at);
                }
                if en_orden {
                    tomar(&ocupados).remove(&id);
                    avisar();
                }
            });
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use crate::inventada;

    #[test]
    fn se_traen_los_que_estan_a_mano_y_una_sola_vez() {
        let mut lista = inventada::variada(1_800_000_000_000);
        for e in &mut lista.environments {
            e.link = Connection::Online;
        }
        let (mut traidos, nadie) = (HashMap::new(), HashSet::new());
        let primero: Vec<_> = faltan(&lista, &traidos, &nadie)
            .into_values()
            .flatten()
            .collect();
        assert!(!primero.is_empty());
        let seccion = |k: &ThreadKey| {
            let de = |s: &&t3_state::sidebar::Shelf| s.rows.iter().any(|r| r.key == *k);
            lista.shelves.iter().find(de).unwrap().section
        };
        for (k, _) in &primero {
            assert!(!matches!(seccion(k), Section::Snoozed | Section::Settled));
        }
        traidos.extend(primero.clone());
        assert!(faltan(&lista, &traidos, &nadie).is_empty());
        // Con algo nuevo se trae otra vez, salvo mientras trabaja o si ya está abierto.
        for (k, at) in &primero {
            *traidos.get_mut(k).unwrap() = at - 1;
        }
        let otra: Vec<_> = faltan(&lista, &traidos, &nadie)
            .into_values()
            .flatten()
            .collect();
        assert!(!otra.is_empty() && otra.len() <= primero.len());
        let abiertos = primero.into_iter().map(|p| p.0).collect();
        assert!(faltan(&lista, &HashMap::new(), &abiertos).is_empty());
        // Sin conexión no se pide nada.
        for e in &mut lista.environments {
            e.link = Connection::Reconnecting;
        }
        assert!(faltan(&lista, &HashMap::new(), &nadie).is_empty());
    }

    /// Con el servidor lejos: lo que tarda en verse un hilo que nunca se abrió, sin y con precarga.
    #[test]
    #[ignore = "necesita un servidor de prueba"]
    fn precarga_en_vivo() {
        use crate::pruebas::con_servidor::{abrir_en, casa, esperar, hilos};
        let sesion = crate::almacen::Almacen::en(casa()).unwrap();
        let sesion = sesion.servidores().unwrap()[0].sesion();
        assert!(!sesion.base().contains("3773"));
        let base = sesion.base().trim_start_matches("http://").to_owned();
        let proxy = crate::proxy::Proxy::start(&base).unwrap();
        proxy.slow(Duration::from_millis(80));
        let lejos = crate::pruebas_nuevo::en_vivo::detras_de(&proxy, "precarga");
        for con in [false, true] {
            let _ = std::fs::remove_dir_all(lejos.join("cache"));
            let mut rt = abrir_en(&lejos);
            if !con {
                // Ya vistos: no se trae ninguno.
                rt.update(|s, _| s.precarga.apagada = true);
            }
            esperar(&mut rt, "la barra", |rt| {
                let e = rt.state().barra.lado.environments.first();
                e.is_some_and(|e| e.link == Connection::Online) && !hilos(rt).is_empty()
            });
            let key = hilos(&rt)[0].clone();
            let copias = rt.state().almacen.as_ref().unwrap().copias();
            if con {
                esperar(&mut rt, "la copia", |_| saved_at(&copias, &key).is_some());
            }
            assert_eq!(saved_at(&copias, &key).is_some(), con);
            rt.update(|s, tx| s.abrir(&key, tx));
            esperar(&mut rt, "el hilo", |rt| {
                rt.state().abierto().is_some_and(|a| a.primero.is_some())
            });
            let tardo = rt.state().abierto().unwrap().primero.unwrap();
            println!("precarga={con}: {} ms", tardo.as_millis());
            assert_eq!(tardo < Duration::from_millis(100), con);
        }
    }
}
