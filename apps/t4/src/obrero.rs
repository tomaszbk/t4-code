//! Las acciones sobre un servidor, fuera del hilo de la interfaz.
//!
//! Cada servidor tiene un obrero que hace de a una y en orden: así un cambio de permisos o de modelo
//! llega antes que el mensaje que se manda después. Lo que no puede esperar en esa fila (interrumpir,
//! preguntar qué se permite) va en un hilo suelto. Los resultados quedan en un buzón que la interfaz
//! recoge sin esperar.

use std::path::PathBuf;
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use rune::{SecretString, Waker};
use serde_json::Value;
use t3_actions::mentions::Entry;
use t3_actions::requests::{ChildRequests, Requests};
use t3_actions::{
    Attachment, Branch, Config, Failure, Folder, InteractionMode, Message, NewThread, Pending,
    Project, Receipt, Reply, Rewind, RuntimeMode, Selection, Server, Workspace,
};
use t3_state::sidebar::ThreadKey;

use crate::adjuntos::{self, Adjunto, Subir};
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
    /// Crear el hilo que sale de este: el nuevo.
    Bifurcar(ThreadKey),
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
    /// Crear un hilo con su primer mensaje.
    Lanzar(Box<Lanzar>),
    /// Dónde trabajaría un hilo nuevo, y qué ramas hay.
    Lugar {
        key: ThreadKey,
        config: Arc<Config>,
        proyecto: Arc<Value>,
    },
    Ramas {
        key: ThreadKey,
        carpeta: String,
        busca: String,
    },
    Proyectos(Arc<str>),
    Subir(Subir),
    /// Lo elegido en un celular, que no tiene ruta.
    Copiar {
        key: ThreadKey,
        elegidos: Vec<rune::FileHandle>,
        max: Option<u64>,
        carpeta: PathBuf,
    },
    /// Borra algo que se subió y no se va a mandar.
    Descartar(String),
    /// Qué carpetas hay en una.
    Mirar {
        entorno: Arc<str>,
        ruta: String,
    },
    /// Un proyecto en esa carpeta. `crear`: la carpeta todavía no existe.
    Sumar {
        entorno: Arc<str>,
        ruta: String,
        crear: bool,
    },
    /// Los archivos de una carpeta que se parecen a lo escrito después de `@`.
    Archivos {
        carpeta: String,
        busca: String,
    },
    /// Que un agente mire de nuevo sus comandos y skills. Llegan con la configuración.
    Skills {
        agente: String,
        carpeta: String,
    },
    /// Una clave para el agente. Vuelve el archivo donde quedó.
    GuardarClave {
        key: ThreadKey,
        nombre: String,
        valor: SecretString,
    },
    /// Poner o sacar un modelo de los favoritos.
    Favorito {
        entorno: Arc<str>,
        /// El agente y el modelo.
        cual: (String, String),
        cambios: Value,
    },
    /// Volver un hilo a antes de un pedido.
    Volver(Box<Volver>),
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

#[derive(Debug)]
pub struct Lanzar {
    pub key: ThreadKey,
    /// Con qué nombre lo espera el compositor.
    pub id: String,
    pub nuevo: NewThread,
    /// Todavía no se sabía dónde trabaja: se averigua antes de crearlo.
    pub averiguar: Option<(Arc<Config>, Arc<Value>)>,
    pub mensaje: Message,
}

/// Editar un pedido viejo: lo que dice vuelve al compositor.
pub struct Volver {
    pub key: ThreadKey,
    pub a: Rewind,
    /// También los archivos.
    pub archivos: bool,
    pub adjuntos: Vec<Attachment>,
    /// Dónde dejar sus adjuntos, que el servidor borra al volver.
    pub carpeta: PathBuf,
}

/// Lo que decía un pedido.
#[derive(Clone, Debug, Default)]
pub struct Pedido {
    pub texto: String,
    pub responde: Option<Reply>,
    pub adjuntos: Vec<Attachment>,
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
    Lugar {
        key: ThreadKey,
        proyecto: Arc<Value>,
        /// `None`: no se pudo saber.
        como: Option<(Workspace, Vec<Branch>)>,
    },
    Ramas {
        key: ThreadKey,
        busca: String,
        ramas: Vec<Branch>,
    },
    Proyectos(Arc<str>, Result<Vec<Project>, Failure>),
    Subido {
        id: String,
        como: Result<Attachment, Failure>,
    },
    Copiados(ThreadKey, Vec<Result<Adjunto, String>>),
    /// Cuánto va de una subida, de 0 a 1.
    Avance(String, f32),
    /// Una imagen que se achicó, o que estaba en un formato que el modelo no lee.
    Convertido {
        id: String,
        ruta: PathBuf,
        nombre: String,
        tam: u64,
    },
    Carpeta {
        entorno: Arc<str>,
        ruta: String,
        como: Result<Folder, Failure>,
    },
    Sumado(Arc<str>, Result<Project, Failure>),
    Archivos {
        carpeta: String,
        busca: String,
        como: Result<Vec<Entry>, Failure>,
    },
    Skills {
        agente: String,
        carpeta: String,
    },
    ClaveGuardada {
        key: ThreadKey,
        nombre: String,
        como: Result<String, Failure>,
    },
    Favorito {
        entorno: Arc<str>,
        cual: (String, String),
        como: Result<(), Failure>,
    },
    /// Los archivos del pedido que se edita. Llegan antes de que termine de volver.
    Recuperados(ThreadKey, Vec<Adjunto>),
    Volvio {
        key: ThreadKey,
        como: Result<(), Failure>,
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
                let como = self.mandar(&key, pending, dudoso);
                Vuelta::Mensaje { key, id, como }
            }
            Tarea::Lanzar(l) => {
                let Lanzar {
                    key,
                    id,
                    mut nuevo,
                    averiguar,
                    mensaje,
                } = *l;
                let donde = averiguar.map_or(Ok(None), |(config, proyecto)| {
                    s.workspace(&config, &proyecto).map(Some)
                });
                let como = donde
                    .and_then(|donde| {
                        nuevo.workspace = donde.unwrap_or(nuevo.workspace.clone());
                        Pending::launch(&nuevo, &mensaje)
                    })
                    .and_then(|pending| self.mandar(&key, pending, false));
                Vuelta::Mensaje { key, id, como }
            }
            Tarea::Lugar {
                key,
                config,
                proyecto,
            } => {
                let raiz = proyecto["workspaceRoot"].as_str().unwrap_or_default();
                let como = s
                    .workspace(&config, &proyecto)
                    .and_then(|donde| Ok((donde, s.branches(raiz, "")?)));
                Vuelta::Lugar {
                    key,
                    como: como.ok(),
                    proyecto,
                }
            }
            Tarea::Ramas {
                key,
                carpeta,
                busca,
            } => Vuelta::Ramas {
                key,
                ramas: s.branches(&carpeta, &busca).unwrap_or_default(),
                busca,
            },
            Tarea::Copiar {
                key,
                elegidos,
                max,
                carpeta,
            } => {
                let copias = elegidos.iter().map(|f| adjuntos::copiar(f, max, &carpeta));
                Vuelta::Copiados(key, copias.collect())
            }
            Tarea::Subir(a) => a.hacer(s, &|v| self.dejar(v)),
            Tarea::Descartar(id) => {
                // Mejor esfuerzo: lo que no se borre ahora lo borra el servidor al vencer.
                let _ = s.discard_upload(&id);
                return;
            }
            Tarea::Proyectos(entorno) => Vuelta::Proyectos(entorno, s.projects()),
            Tarea::Mirar { entorno, ruta } => Vuelta::Carpeta {
                como: s.browse(&ruta),
                entorno,
                ruta,
            },
            Tarea::Sumar {
                entorno,
                ruta,
                crear,
            } => Vuelta::Sumado(entorno, s.add_project(&ruta, crear)),
            Tarea::Accion { key, que, hacer } => Vuelta::Accion {
                key,
                que,
                como: hacer(s),
            },
            Tarea::Archivos { carpeta, busca } => Vuelta::Archivos {
                como: s.search_files(&carpeta, &busca),
                carpeta,
                busca,
            },
            Tarea::Skills { agente, carpeta } => {
                // Si no se pudo, quedan los que ya se conocían.
                let _ = s.refresh_folder(&agente, &carpeta);
                Vuelta::Skills { agente, carpeta }
            }
            Tarea::GuardarClave { key, nombre, valor } => Vuelta::ClaveGuardada {
                como: valor.expose_secret(|v| s.store_pasted_secret(&key.thread, v)),
                key,
                nombre,
            },
            Tarea::Favorito {
                entorno,
                cual,
                cambios,
            } => Vuelta::Favorito {
                como: s.set_favorites(&cambios),
                entorno,
                cual,
            },
            Tarea::Volver(v) => {
                let Volver {
                    key,
                    a,
                    archivos,
                    adjuntos,
                    carpeta,
                } = *v;
                let como = adjuntos::recuperar(s, &adjuntos, &carpeta).and_then(|copias| {
                    if !copias.is_empty() {
                        self.dejar(Vuelta::Recuperados(key.clone(), copias));
                    }
                    s.rewind(&key.thread, &a, archivos)
                });
                Vuelta::Volvio { key, como }
            }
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
        self.dejar(vuelta);
    }

    fn dejar(&self, v: Vuelta) {
        self.buzon.dejar(v);
        (self.avisar)();
    }

    /// Manda un mensaje, o termina uno en duda, con su copia en el disco mientras tanto.
    fn mandar(&self, key: &ThreadKey, pending: Pending, dudoso: bool) -> Result<Receipt, Failure> {
        let id = pending.id().to_owned();
        let como = if dudoso {
            self.server.finish(pending)
        } else {
            match self.bandeja.poner(&key.environment, &pending) {
                Ok(()) => self.server.deliver(pending),
                // Sin la copia, un corte podría hacer que se mande dos veces.
                Err(e) => Err(Failure::NotAllowed(format!(
                    "Could not save the message before sending it: {e}"
                ))),
            }
        };
        if !matches!(como, Err(Failure::Uncertain(_))) {
            self.bandeja.sacar(&id);
        }
        como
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
