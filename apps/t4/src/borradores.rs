//! Lo que el usuario escribió y todavía no llegó al servidor, guardado en la carpeta de datos.
//!
//! - `drafts.json`: el borrador de cada hilo.
//! - `new-thread.json`: el último proyecto elegido y los que se conocen.
//! - `attachments/`: las imágenes pegadas que todavía no se mandaron (`adjuntos.rs`).
//! - `outbox/<commandId>.json`: un mensaje que se está mandando. Se escribe **antes** de mandarlo y se
//!   borra al saber qué pasó, así que cerrar la app en el medio no lo pierde ni lo repite.

use std::fs;
use std::io;
use std::os::unix::fs::DirBuilderExt;
use std::path::PathBuf;
use std::sync::mpsc::{Sender, channel};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use t3_actions::Pending;

use crate::adjuntos::AdjuntoGuardado;
use crate::almacen::{Almacen, escribir, leer};

/// Lo escrito en un hilo.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Guardado {
    pub entorno: String,
    pub hilo: String,
    pub texto: String,
    /// El modelo elegido, si todavía no está en el hilo.
    pub modelo: Option<Value>,
    /// Un mensaje de la cola que se estaba cambiando: su turno y el texto nuevo.
    pub edicion: Option<(String, String)>,
    pub adjuntos: Vec<AdjuntoGuardado>,
    /// La respuesta que contesta.
    pub responde: Option<Value>,
    /// El hilo todavía no existe.
    pub nuevo: Option<NuevoGuardado>,
}

/// Lo elegido para un hilo que se crea al mandar el primer mensaje.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct NuevoGuardado {
    /// La fila del proyecto, como la da el servidor.
    pub proyecto: Value,
    pub previo: Option<Value>,
    /// Se eligió dónde trabaja: en una copia que sale de esa rama (y si es la del remoto), o en la
    /// carpeta del proyecto.
    pub elegida: bool,
    pub copia: Option<(String, bool)>,
    pub permisos: Option<String>,
    pub planea: bool,
    pub desde: i64,
    /// Lo que se estaba mandando: hasta que está en la bandeja, solo queda acá.
    pub saliendo: String,
    pub saliendo_con: Vec<AdjuntoGuardado>,
}

/// Un mensaje que salió, o iba a salir, y no se sabe si llegó.
#[derive(Serialize, Deserialize)]
struct Saliendo {
    entorno: String,
    comando: Value,
}

/// Escribe un archivo en un hilo propio: siempre lo último, sin que la interfaz espere al disco.
pub struct Escritor<T>(Option<(Sender<T>, std::thread::JoinHandle<()>)>);

impl<T: Serialize + Send + 'static> Escritor<T> {
    pub fn nuevo(a: &Almacen, archivo: &str) -> io::Result<Self> {
        let ruta = a.raiz().join(archivo);
        let (deja, toma) = channel::<T>();
        let hilo = std::thread::Builder::new()
            .name("t4-borradores".into())
            .spawn(move || {
                while let Ok(mut ultimo) = toma.recv() {
                    ultimo = toma.try_iter().last().unwrap_or(ultimo);
                    if let Err(e) = escribir(&ruta, &ultimo) {
                        eprintln!("t4: could not save {}: {e}", ruta.display());
                    }
                    // Escribiendo de corrido alcanza con guardar de a ratos.
                    std::thread::sleep(Duration::from_millis(20));
                }
            })?;
        Ok(Escritor(Some((deja, hilo))))
    }

    pub fn guardar(&self, que: T) {
        if let Some((deja, _)) = &self.0 {
            let _ = deja.send(que);
        }
    }
}

impl<T> Drop for Escritor<T> {
    /// Al salir espera a que termine de escribir.
    fn drop(&mut self) {
        if let Some((deja, hilo)) = self.0.take() {
            drop(deja);
            let _ = hilo.join();
        }
    }
}

/// Los borradores.
pub const BORRADORES: &str = "drafts.json";

pub fn guardados(a: &Almacen) -> Vec<Guardado> {
    leer(&a.raiz().join(BORRADORES)).unwrap_or_else(|e| {
        eprintln!("t4: could not read the drafts: {e}");
        Vec::new()
    })
}

/// La carpeta de lo que está saliendo. Solo la tocan los hilos de trabajo, menos al arrancar.
#[derive(Clone)]
pub struct Bandeja(PathBuf);

impl Bandeja {
    pub fn en(a: &Almacen) -> Bandeja {
        Bandeja(a.raiz().join("outbox"))
    }

    fn ruta(&self, id: &str) -> PathBuf {
        self.0.join(format!("{id}.json"))
    }

    pub fn poner(&self, entorno: &str, p: &Pending) -> io::Result<()> {
        let Some(comando) = p.saved().cloned() else {
            return Ok(());
        };
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&self.0)?;
        let saliendo = Saliendo {
            entorno: entorno.to_owned(),
            comando,
        };
        escribir(&self.ruta(p.id()), &saliendo)
    }

    pub fn sacar(&self, id: &str) {
        let _ = fs::remove_file(self.ruta(id));
    }

    /// Lo que quedó sin terminar la última vez: servidor y mensaje.
    pub fn pendientes(&self) -> Vec<(String, Pending)> {
        let Ok(archivos) = fs::read_dir(&self.0) else {
            return Vec::new();
        };
        let mut todos: Vec<_> = archivos
            .flatten()
            .filter(|f| f.path().extension().is_some_and(|e| e == "json"))
            .filter_map(|f| {
                let cuando = f.metadata().and_then(|m| m.modified()).ok()?;
                let s: Option<Saliendo> = leer(&f.path()).ok()?;
                let s = s?;
                Some((cuando, s.entorno, Pending::restore(s.comando)?))
            })
            .collect();
        todos.sort_by_key(|(cuando, ..)| *cuando);
        todos.into_iter().map(|(_, e, p)| (e, p)).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use t3_actions::Message;

    #[test]
    fn lo_escrito_sobrevive_a_un_cierre() {
        let raiz = std::env::temp_dir().join(format!("t4-borradores-{}", t3_wire::new_id()));
        let a = Almacen::en(raiz.clone()).unwrap();
        assert!(guardados(&a).is_empty());
        let uno = |texto: &str| Guardado {
            entorno: "e".into(),
            hilo: "h".into(),
            texto: texto.into(),
            ..Default::default()
        };
        let escritor = Escritor::nuevo(&a, BORRADORES).unwrap();
        for texto in ["h", "ho", "hola"] {
            escritor.guardar(vec![uno(texto)]);
        }
        drop(escritor);
        assert_eq!(guardados(&a), [uno("hola")]);

        let b = Bandeja::en(&a);
        assert!(b.pendientes().is_empty());
        let p = Pending::message("h", &Message::new("hola")).unwrap();
        b.poner("e", &p).unwrap();
        let vuelta = b.pendientes();
        assert_eq!(vuelta.len(), 1);
        assert_eq!((vuelta[0].0.as_str(), vuelta[0].1.id()), ("e", p.id()));
        assert_eq!(vuelta[0].1.saved(), p.saved());
        b.sacar(p.id());
        assert!(b.pendientes().is_empty());
        fs::remove_dir_all(raiz).unwrap();
    }
}
