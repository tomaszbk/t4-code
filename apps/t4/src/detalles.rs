//! El panel de detalles del hilo: en qué PC y en qué carpeta trabaja, con qué abrirla, la rama y
//! cuánto cambió. Solo muestra: acá no se hacen commits ni se cambia de rama.
//!
//! Comportamiento de T3 Code (MIT): `apps/web/src/components/chat/{ThreadDetailsPanel,
//! ThreadDetailsCard,OpenInPicker}.tsx`, `threadDetailsCardLayout.ts`, `BranchToolbar.tsx` y
//! `GitActionsControl.tsx`. Se dibuja en `detalles_ver.rs`.

use std::collections::HashSet;
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex, PoisonError};

use rune::Tx;
use t3_actions::folder::{EDITORS, FILE_MANAGER};
use t3_actions::{Changes, Feed, FolderStatus, Server};
use t3_state::sidebar::{Row, ThreadKey};

use crate::app::App;
use crate::archivos::Archivo;
use crate::barra_acciones::{Accion, NO_ABRIO};
use crate::cambios::Movidas;
use crate::nuevo::campo;
use crate::panel::Contenido;

/// El ancho del panel y cuánto se separa del borde.
pub const FICHA: f32 = 280.0;
pub const ORILLA: f32 = 12.0;
/// La columna del hilo y su margen a cada lado.
const COLUMNA: f32 = 736.0;
const MARGEN: f32 = 48.0;
/// Entre la columna y el panel.
const AIRE: f32 = 32.0;
/// Con menos que esto para el hilo o de alto, el panel no se queda al costado: se abre encima.
const CHAT_MINIMO: f32 = 640.0;
const ALTO_MINIMO: f32 = 160.0;
/// Cuántos hilos se recuerdan con el panel cerrado.
const RECORDADOS: usize = 500;

/// Dónde va la columna del hilo en el ancho que hay.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Columna {
    pub ancho: f32,
    /// Lo que se deja libre a la derecha; en lo que queda, la columna va centrada.
    pub derecha: f32,
}

/// `cabe`: si el panel puede quedarse al costado.
pub fn cabe(chat: f32, alto: f32) -> bool {
    chat - FICHA - ORILLA - AIRE - MARGEN >= CHAT_MINIMO && alto >= ALTO_MINIMO
}

/// `con_ficha`: el panel está al costado. La columna se corre lo justo para no quedar debajo.
pub fn columna(chat: f32, con_ficha: bool) -> Columna {
    let entera = COLUMNA.min(chat - 2.0 * MARGEN).max(0.0);
    if !con_ficha {
        return Columna {
            ancho: entera,
            derecha: 0.0,
        };
    }
    let tope = chat - FICHA - ORILLA - AIRE;
    let ancho = entera.min(tope - MARGEN);
    let izquierda = ((chat - ancho) / 2.0).min(tope - ancho).max(MARGEN);
    Columna {
        ancho,
        derecha: (chat - 2.0 * izquierda - ancho).max(0.0),
    }
}

/// Lo que se sabe de la carpeta.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Visto {
    pub es_repo: bool,
    pub rama: Option<String>,
    /// `None`: todavía se está contando.
    pub cambios: Option<Changes>,
}

/// Lo contado contra la rama base. Adentro, `None`: no hay con qué comparar.
type Contado = Arc<Mutex<Option<Option<Changes>>>>;

/// La carpeta que se está siguiendo.
struct Mirada {
    entorno: Arc<str>,
    carpeta: String,
    estado: Feed<FolderStatus>,
    contado: Contado,
    contar: Sender<()>,
}

impl Mirada {
    fn nueva(
        server: Server,
        entorno: Arc<str>,
        carpeta: String,
        movidas: Movidas,
        avisar: rune::Waker,
    ) -> Option<Self> {
        let contado = Contado::default();
        let (contar, pedidos) = channel::<()>();
        let (aviso, cwd, dentro) = (avisar.clone(), carpeta.clone(), contado.clone());
        let otro = Server::new(server.link().clone());
        std::thread::Builder::new()
            .name("t4-carpeta".into())
            .spawn(move || {
                // Termina cuando se suelta la mirada, que es quien pide.
                while pedidos.recv().is_ok() {
                    // Muchos cambios seguidos se cuentan una vez.
                    while pedidos.try_recv().is_ok() {}
                    let total = otro.branch_changes(&cwd).ok().flatten();
                    *dentro.lock().unwrap_or_else(PoisonError::into_inner) = Some(total);
                    aviso();
                }
            })
            .ok()?;
        let otra_vez = contar.clone();
        let estado = server.watch_folder(&carpeta, move || {
            let _ = otra_vez.send(());
            movidas.una();
            avisar();
        });
        Some(Self {
            entorno,
            carpeta,
            estado: estado.ok()?,
            contado,
            contar,
        })
    }

    fn visto(&self) -> Option<Visto> {
        let e = self.estado.get()?;
        let contado = self.contado.lock().unwrap_or_else(PoisonError::into_inner);
        let cambios = contado.clone().map(|c| c.unwrap_or(e.changes.clone()));
        Some(Visto {
            es_repo: e.is_repo,
            rama: e.branch.clone(),
            cambios,
        })
    }
}

#[derive(Default)]
pub struct Detalles {
    /// Los hilos con el panel cerrado, el último primero. Como en T3, arranca abierto.
    pub cerrados: Vec<String>,
    /// Con qué se abre la carpeta, si se eligió.
    pub programa: Option<String>,
    /// Abierto encima, porque al costado no entra.
    pub encima: bool,
    /// Eligiendo con qué abrir.
    pub menu: bool,
    pub visto: Option<Visto>,
    mirada: Option<Mirada>,
    movidas: Movidas,
    /// Hasta dónde se vio trabajar al agente, y en qué hilo.
    trabajo: Option<(ThreadKey, String)>,
    /// Los servidores a los que ya se les pidieron los proyectos.
    pedidos: HashSet<Arc<str>>,
}

impl Detalles {
    /// Sube cuando cambia algo en la carpeta que se sigue.
    pub fn movidas(&self) -> u64 {
        self.movidas.total()
    }

    pub fn olvidar(&mut self, entorno: &Arc<str>) {
        self.pedidos.remove(entorno);
        if self.mirada.as_ref().is_some_and(|m| m.entorno == *entorno) {
            (self.mirada, self.visto) = (None, None);
        }
    }
}

fn clave(k: &ThreadKey) -> String {
    format!("{}/{}", k.environment, k.thread)
}

/// Dónde trabaja el hilo.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Trabaja {
    /// Vacía: todavía no se sabe.
    pub carpeta: String,
    /// Una copia aparte, y no la carpeta del proyecto.
    pub copia: bool,
    pub rama: Option<String>,
}

impl App {
    /// La fila del hilo abierto. Un subagente no tiene: vale la de quien lo lanzó.
    pub fn fila_abierta(&self) -> Option<&Arc<Row>> {
        let propia = self.activo.as_ref().and_then(|k| self.barra.fila_de(k));
        propia.or_else(|| self.barra.fila_de(&self.ped.padre.as_ref()?.0))
    }

    pub fn trabaja_en(&self) -> Trabaja {
        if let Some(n) = self.borrador() {
            return Trabaja {
                carpeta: n.raiz().to_owned(),
                ..Default::default()
            };
        }
        let Some(a) = self.abierto() else {
            return Trabaja::default();
        };
        let hilo = a.proyeccion.as_ref().map(|p| &p.thread);
        let dato = |c: &str| {
            let v = hilo?[c].as_str().filter(|v| !v.is_empty())?;
            Some(v.to_owned())
        };
        let r = self.fila_abierta();
        let rama = dato("branch").or_else(|| r?.branch.clone());
        if let Some(carpeta) = dato("worktreePath").or_else(|| r?.worktree.clone()) {
            return Trabaja {
                carpeta,
                copia: true,
                rama,
            };
        }
        let proyecto = dato("projectId").or_else(|| Some(r?.project_id.to_string()));
        let raiz = proyecto.and_then(|p| self.raiz_de(&a.key.environment, &p));
        Trabaja {
            carpeta: raiz.unwrap_or_else(|| a.carpeta.clone()),
            copia: false,
            rama,
        }
    }

    /// La del proyecto del hilo abierto, aunque trabaje en una copia.
    pub fn raiz_del_hilo(&self) -> Option<String> {
        let a = self.abierto()?;
        let suyo = a
            .proyeccion
            .as_ref()
            .and_then(|p| p.thread["projectId"].as_str());
        let fila = self.fila_abierta().map(|r| &*r.project_id);
        self.raiz_de(&a.key.environment, suyo.or(fila)?)
    }

    /// La carpeta de un proyecto, si ya se conoce.
    pub fn raiz_de(&self, entorno: &str, proyecto: &str) -> Option<String> {
        let suyos = self.nuevos.recuerdo.proyectos.get(entorno)?;
        let p = suyos.iter().find(|p| campo(p, "id") == proyecto)?;
        Some(campo(p, "workspaceRoot").to_owned())
    }

    /// El ancho que queda para el hilo entre la barra y el panel derecho.
    pub fn ancho_chat(&self) -> f32 {
        let ventana = self.ancho.get();
        let barra = if self.barra.oculta {
            0.0
        } else {
            self.barra.ancho
        };
        let panel = match self.panel_abierto() {
            true => self.panel.ancho_en(ventana, ventana - barra),
            false => 0.0,
        };
        ventana - barra - panel
    }

    /// Entre el encabezado y la terminal.
    fn cabe_ficha(&self) -> bool {
        let alto = self.alto.get() - 52.0 - self.alto_del_cajon();
        cabe(self.ancho_chat(), alto)
    }

    /// El panel se ve al costado del hilo.
    pub fn ficha_al_costado(&self) -> bool {
        let abierta = |k| !self.detalles.cerrados.contains(&clave(k));
        self.cabe_ficha() && self.abierto().is_some_and(|a| abierta(&a.key))
    }

    pub fn ficha_encima(&self) -> bool {
        self.detalles.encima && !self.cabe_ficha() && self.abierto().is_some()
    }

    pub fn columna(&self) -> Columna {
        columna(self.ancho_chat(), self.ficha_al_costado())
    }

    pub fn alternar_detalles(&mut self, tx: &mut Tx) {
        let Some(k) = self.activo.as_ref().map(clave) else {
            return;
        };
        self.detalles.menu = false;
        if !self.cabe_ficha() {
            self.detalles.encima = !self.detalles.encima;
        } else if self.detalles.cerrados.contains(&k) {
            self.detalles.cerrados.retain(|c| *c != k);
        } else {
            self.detalles.cerrados.insert(0, k);
            self.detalles.cerrados.truncate(RECORDADOS);
        }
        self.anotar(tx);
    }

    /// Con qué se puede abrir la carpeta, en orden. `None`: esa PC no es esta, o no deja.
    pub fn programas(&self) -> Option<Vec<(&'static str, &'static str)>> {
        let k = self.activo.as_ref()?;
        if self.comp.solo_mira(&k.environment) || !self.es_esta_pc(&k.environment) {
            return None;
        }
        let hay = &self.comp.config(&k.environment)?.editors;
        let todos = EDITORS.iter().filter(|(id, _)| hay.iter().any(|h| h == id));
        Some(todos.copied().collect())
    }

    fn es_esta_pc(&self, entorno: &Arc<str>) -> bool {
        #[cfg(test)]
        if self.enlaces.is_empty() {
            return true;
        }
        let l = self.enlaces.get(entorno);
        l.is_some_and(|l| es_local(l.session().base()))
    }

    /// El elegido si está; si no, el primero.
    pub fn programa_preferido(&self) -> Option<(&'static str, &'static str)> {
        let hay = self.programas()?;
        let elegido = self.detalles.programa.as_deref();
        let mut todos = hay.iter();
        todos
            .find(|(id, _)| Some(*id) == elegido)
            .or(hay.first())
            .copied()
    }

    pub fn abrir_carpeta(&mut self) {
        let Some(k) = self.activo.clone() else { return };
        let carpeta = self.trabaja_en().carpeta;
        if let Some((programa, _)) = self.programa_preferido()
            && !carpeta.is_empty()
        {
            self.detalles.programa = Some(programa.into());
            self.hacer_con(&k, Accion::AbrirCarpeta { carpeta, programa });
        }
    }

    /// Un archivo nombrado en el chat, con el mismo programa que la carpeta. En Finder se lo señala
    /// sin abrirlo: el agente puede haber nombrado un programa, y tocarlo no tiene que ejecutarlo.
    pub fn abrir_archivo(&mut self, a: &Archivo, tx: &mut Tx) {
        self.abrir_con(a, self.programa_preferido().map(|p| p.0), tx);
    }

    pub fn abrir_con(&mut self, a: &Archivo, programa: Option<&'static str>, tx: &mut Tx) {
        let Some(k) = self.activo.clone() else { return };
        let carpeta = self.trabaja_en().carpeta;
        let ruta = a.en(&carpeta);
        let no = match programa {
            None => Err("Files only open for projects on this computer.".to_owned()),
            Some(_) if !ruta.is_absolute() || !ruta.exists() => {
                Err(format!("{} is not there.", a.ruta))
            }
            Some(programa) => Ok(programa),
        };
        match no {
            Err(por) => self.acciones.cartel(NO_ABRIO, por, self.reloj),
            Ok(FILE_MANAGER) => {
                if let Err(e) = tx.reveal_path(&ruta) {
                    self.acciones.cartel(NO_ABRIO, e.to_string(), self.reloj);
                }
            }
            Ok(programa) => {
                let ruta = ruta.to_string_lossy().into_owned();
                let lugar = (a.linea, a.columna());
                let accion = Accion::AbrirArchivo {
                    ruta,
                    lugar,
                    carpeta,
                    programa,
                };
                self.hacer_con(&k, accion);
            }
        }
    }

    pub fn elegir_programa(&mut self, id: &str, tx: &mut Tx) {
        self.detalles.menu = false;
        self.detalles.programa = Some(id.into());
        self.anotar(tx);
    }

    /// Sigue la carpeta del hilo abierto mientras se ven el panel o los cambios. `true` si cambió algo.
    pub fn poll_detalles(&mut self) -> bool {
        if self.detalles.encima && self.cabe_ficha() {
            self.detalles.encima = false;
        }
        let entorno = self.activo.as_ref().map(|k| k.environment.clone());
        let enlace = entorno.as_ref().and_then(|e| self.enlaces.get(e)).cloned();
        let (Some(entorno), Some(enlace)) = (entorno, enlace) else {
            self.detalles.mirada = None;
            return false;
        };
        let hace_falta = self.ficha_al_costado()
            || self.ficha_encima()
            || self.a_la_vista() == Some(Contenido::Cambios)
            || self.se_ven_archivos();
        if self.devices.abierta || !hace_falta {
            // Sin soltar lo último visto: al volver a abrirlo no parpadea.
            self.detalles.mirada = None;
            return false;
        }
        self.pedir_lo_que_falta(&entorno, &enlace);
        let carpeta = self.trabaja_en().carpeta;
        let d = &mut self.detalles;
        let misma = |m: &Mirada| m.entorno == entorno && m.carpeta == carpeta;
        if !d.mirada.as_ref().is_some_and(misma) {
            let habia = d.visto.take().is_some();
            d.mirada = None;
            if !carpeta.is_empty() {
                let avisar = self.avisar.clone().unwrap_or_else(|| Arc::new(|| {}));
                d.mirada = Mirada::nueva(
                    Server::new(enlace),
                    entorno,
                    carpeta,
                    d.movidas.de_nuevo(),
                    avisar,
                );
            }
            return habia;
        }
        self.mirar_trabajo();
        let d = &mut self.detalles;
        let visto = d.mirada.as_ref().and_then(Mirada::visto);
        if visto.is_none() || visto == d.visto {
            return false;
        }
        d.visto = visto;
        true
    }

    /// El servidor avisa al terminar el turno. Mientras tanto, cada herramienta que termina pudo
    /// haber tocado la carpeta.
    fn mirar_trabajo(&mut self) {
        let p = self.abierto().and_then(|a| a.proyeccion.as_ref());
        let (Some(key), Some(p)) = (self.activo.clone(), p) else {
            return;
        };
        let ahora = (key, t3_actions::review::workspace_revision(p));
        let d = &mut self.detalles;
        if d.trabajo.as_ref() == Some(&ahora) {
            return;
        }
        let mismo = d.trabajo.as_ref().is_some_and(|t| t.0 == ahora.0);
        d.trabajo = Some(ahora);
        if let Some(m) = d.mirada.as_ref().filter(|_| mismo) {
            let _ = m.contar.send(());
            d.movidas.sumar();
        }
    }

    /// Los programas de la PC y las carpetas de sus proyectos.
    fn pedir_lo_que_falta(&mut self, entorno: &Arc<str>, enlace: &t3_state::Link) {
        if !self.conectado(entorno) || self.detalles.pedidos.contains(entorno) {
            return;
        }
        self.detalles.pedidos.insert(entorno.clone());
        self.comp.reconectar(entorno, enlace);
        self.pedir_proyectos(entorno);
    }
}

/// Lo que corre en esta PC se puede abrir acá.
fn es_local(base: &str) -> bool {
    let sin = base.split_once("://").map_or(base, |(_, r)| r);
    let host = sin.split('/').next().unwrap_or_default();
    let host = match host.strip_prefix('[') {
        Some(v6) => v6.split(']').next().unwrap_or_default(),
        None => host.split(':').next().unwrap_or_default(),
    };
    let ip = host.parse::<std::net::IpAddr>();
    host == "localhost" || ip.is_ok_and(|ip| ip.is_loopback())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Los números son los que se midieron en T3 a 1280 y a 1600 de ancho, con la barra de 256.
    #[test]
    fn la_columna_se_corre_como_en_t3() {
        let en = |chat, con| {
            let c = columna(chat, con);
            ((chat - c.derecha - c.ancho) / 2.0, c.ancho)
        };
        assert_eq!(en(1024.0, true), (48.0, 652.0));
        assert_eq!(en(1024.0, false), (144.0, 736.0));
        assert_eq!(en(1344.0, true), (284.0, 736.0));
        assert_eq!(en(2000.0, true), (632.0, 736.0));
        assert_eq!(en(500.0, false), (48.0, 404.0));
        assert!(cabe(1012.0, 700.0) && !cabe(1011.0, 700.0) && !cabe(1200.0, 159.0));
    }

    #[test]
    fn que_es_esta_pc() {
        for si in [
            "http://127.0.0.1:3910",
            "http://localhost:1/",
            "http://[::1]:3910",
        ] {
            assert!(es_local(si), "{si}");
        }
        for no in [
            "https://pc.example.com",
            "http://10.0.0.1:3773",
            "https://127x.example.com",
        ] {
            assert!(!es_local(no), "{no}");
        }
    }
}
