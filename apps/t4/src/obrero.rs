//! Las acciones sobre un servidor, fuera del hilo de la interfaz.
//!
//! Cada servidor tiene un obrero que hace de a una y en orden: así un cambio de permisos o de modelo
//! llega antes que el mensaje que se manda después. Lo que no puede esperar en esa fila (interrumpir,
//! preguntar qué se permite) va en un hilo suelto. Los resultados quedan en un buzón que la interfaz
//! recoge sin esperar.

use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use rune::Waker;
use t3_actions::requests::{ChildRequests, Requests};
use t3_actions::{Failure, InteractionMode, Pending, Receipt, RuntimeMode, Selection, Server};
use t3_state::sidebar::ThreadKey;

use crate::borradores::Bandeja;

/// Una acción sobre un hilo, para saber después qué fue lo que terminó.
#[derive(Clone, Debug, PartialEq)]
pub enum Que {
    Parar,
    Seguir,
    Modelo(Selection),
    Permisos(RuntimeMode),
    Plan(InteractionMode),
    /// Mover, sacar o mandar ya un mensaje de la cola, por su turno.
    Cola(String),
    /// Cambiarle el texto.
    Edicion(String),
    /// Contestar una aprobación, unas preguntas o un secreto, por su id.
    Pedido(String),
}

type Trabajo = Box<dyn FnOnce(&Server) -> Result<Receipt, Failure> + Send>;

pub enum Tarea {
    Mensaje {
        key: ThreadKey,
        pending: Pending,
        /// Ya pudo haber salido una vez: primero se pregunta.
        dudoso: bool,
    },
    Accion {
        key: ThreadKey,
        que: Que,
        hacer: Trabajo,
    },
    /// Si la sesión puede escribir.
    Permiso(Arc<str>),
    /// Qué permisos veda la configuración del agente en una carpeta.
    Vedados {
        entorno: Arc<str>,
        agente: String,
        carpeta: String,
    },
    /// Lo que esperan los subagentes de un hilo: `(hilo, título)`.
    Hijos {
        padre: ThreadKey,
        hilos: Vec<(String, String)>,
    },
}

pub enum Vuelta {
    Mensaje {
        key: ThreadKey,
        id: String,
        como: Result<Receipt, Failure>,
    },
    Accion {
        key: ThreadKey,
        que: Que,
        como: Result<Receipt, Failure>,
    },
    Permiso(Arc<str>, Result<bool, Failure>),
    Vedados {
        entorno: Arc<str>,
        agente: String,
        carpeta: String,
        modos: Vec<(RuntimeMode, String)>,
    },
    Hijos {
        padre: ThreadKey,
        como: Result<Vec<ChildRequests>, Failure>,
    },
}

#[derive(Default)]
pub struct Buzon(Mutex<Vec<Vuelta>>);

impl Buzon {
    fn dejar(&self, v: Vuelta) {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(v);
    }

    pub fn recoger(&self) -> Vec<Vuelta> {
        // Si alguien está dejando algo justo ahora, al terminar avisa.
        self.0
            .try_lock()
            .map(|mut v| std::mem::take(&mut *v))
            .unwrap_or_default()
    }
}

/// Cuánto espera cada acción a que vuelva la red.
const PACIENCIA: Duration = Duration::from_secs(10);

#[derive(Clone)]
struct Puesto {
    server: Server,
    bandeja: Bandeja,
    buzon: Arc<Buzon>,
    avisar: Waker,
}

impl Puesto {
    fn hacer(&self, t: Tarea) {
        let s = &self.server;
        let vuelta = match t {
            Tarea::Mensaje {
                key,
                pending,
                dudoso,
            } => {
                let id = pending.id().to_owned();
                let como = if dudoso {
                    s.finish(pending)
                } else {
                    match self.bandeja.poner(&key.environment, &pending) {
                        Ok(()) => s.deliver(pending),
                        // Sin la copia, un corte podría hacer que se mande dos veces.
                        Err(e) => Err(Failure::NotAllowed(format!(
                            "Could not save the message before sending it: {e}"
                        ))),
                    }
                };
                if !matches!(como, Err(Failure::Uncertain(_))) {
                    self.bandeja.sacar(&id);
                }
                Vuelta::Mensaje { key, id, como }
            }
            Tarea::Accion { key, que, hacer } => Vuelta::Accion {
                key,
                que,
                como: hacer(s),
            },
            Tarea::Permiso(entorno) => Vuelta::Permiso(entorno, s.can_operate()),
            Tarea::Vedados {
                entorno,
                agente,
                carpeta,
            } => Vuelta::Vedados {
                // Sin respuesta no se veda nada: si no se puede, lo dice el servidor.
                modos: s.blocked_modes(&agente, &carpeta).unwrap_or_default(),
                entorno,
                agente,
                carpeta,
            },
            Tarea::Hijos { padre, hilos } => Vuelta::Hijos {
                padre,
                como: hilos
                    .into_iter()
                    .map(|(thread, title)| {
                        let requests = Requests::read(&s.thread(&thread)?);
                        Ok(ChildRequests {
                            thread,
                            title,
                            requests,
                        })
                    })
                    .collect(),
            },
        };
        self.buzon.dejar(vuelta);
        (self.avisar)();
    }
}

/// Por dónde se le piden cosas a un servidor.
pub enum Obrero {
    Puesto {
        fila: Sender<Tarea>,
        suelto: Box<dyn Fn(Tarea)>,
    },
    /// Para las pruebas: anota lo que se le pide.
    #[cfg(test)]
    Anota(std::cell::RefCell<Vec<Tarea>>),
}

impl Obrero {
    pub fn nuevo(
        server: Server,
        bandeja: Bandeja,
        buzon: Arc<Buzon>,
        avisar: Waker,
    ) -> std::io::Result<Obrero> {
        let puesto = Puesto {
            server: server.with_patience(PACIENCIA),
            bandeja,
            buzon,
            avisar,
        };
        let (fila, cola) = channel();
        let suyo = puesto.clone();
        std::thread::Builder::new()
            .name("t4-obrero".into())
            .spawn(move || {
                for t in cola {
                    suyo.hacer(t);
                }
            })?;
        let suelto = move |t| {
            let p = puesto.clone();
            std::thread::spawn(move || p.hacer(t));
        };
        Ok(Obrero::Puesto {
            fila,
            suelto: Box::new(suelto),
        })
    }

    pub fn encolar(&self, t: Tarea) {
        match self {
            Obrero::Puesto { fila, .. } => _ = fila.send(t),
            #[cfg(test)]
            Obrero::Anota(todo) => todo.borrow_mut().push(t),
        }
    }

    /// Sin esperar a lo que haya en la fila.
    pub fn ya(&self, t: Tarea) {
        match self {
            Obrero::Puesto { suelto, .. } => suelto(t),
            #[cfg(test)]
            Obrero::Anota(todo) => todo.borrow_mut().push(t),
        }
    }
}
