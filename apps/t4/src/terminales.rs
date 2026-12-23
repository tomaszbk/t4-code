//! Las terminales del hilo, en un cajón debajo del chat.
//!
//! Corren en el servidor: cerrar la app o esconder el cajón no las termina, y otra ventana ve las
//! mismas. El emulador y su dibujo son de OpenCode; acá se decide qué terminales hay, cuál se ve y
//! se llevan las teclas y lo que escriben.
//!
//! Comportamiento de T3 Code (MIT): `apps/web/src/components/chat/useChatTerminalActions.ts`,
//! `components/terminal/useThreadTerminalActions.ts` y `terminalUiStateStore.ts`. Se dibuja en
//! `terminales_ver.rs`.

use std::collections::{HashMap, HashSet};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use opencode_feature_terminal_surface as superficie;
use rune::{Ime, Key, KeyEvent, PhysicalKeyCode, Tx};
use rune_knobs::Knobs;
use superficie::grid::SCREEN_KEY;
use superficie::{TerminalKeyIntercept, TerminalPane, TerminalSurfaceHost};
use t3_actions::terminal::{Input, Known, Output, Place, Terminal, Terminals, label, next_id};
use t3_actions::{Feed, Server};
use t3_state::sidebar::ThreadKey;
use terminal::{StreamOut, TerminalConfig};

use crate::app::App;
use crate::compositor::ESCRIBIR;

pub const ALTO: f32 = 280.0;
pub const MINIMO: f32 = 180.0;
/// La letra de los códigos, entre las del emulador, y su tamaño: los de T3.
pub const LETRA: usize = 2;
pub const TAMANO: f32 = 13.0;
/// Lo que se le deja al encabezado y al compositor.
const RESTO: f32 = 52.0 + 130.0;
/// La respuesta segura al cerrar una.
pub const NO: &str = "cerrar-terminal-no";
/// Lo que puede tardar el servidor en darse cuenta de que en una terminal corre algo.
const ENTERARSE: Duration = Duration::from_secs(4);
/// Cuántos hilos se recuerdan con el cajón abierto.
const RECORDADOS: usize = 200;

/// El de un hilo.
#[derive(Default)]
pub struct Cajon {
    pub abierto: bool,
    pub ids: Vec<String>,
    pub activa: Option<String>,
    /// Las que el servidor ya nombró. Si deja de nombrar una, la cerraron.
    vistas: HashSet<String>,
    /// En qué arranque del servidor se vieron.
    arranque: String,
    /// Se está pidiendo que terminen: el servidor las nombra hasta que lo hace.
    cerrando: HashSet<String>,
}

impl Cajon {
    fn agregar(&mut self, id: &str) {
        if !self.ids.iter().any(|i| i == id) {
            self.ids.push(id.to_owned());
        }
        self.activa = Some(id.to_owned());
        self.abierto = true;
    }

    /// Si era la que se veía, pasa a la que quedó en su lugar. Sin ninguna, el cajón se cierra.
    fn quitar(&mut self, id: &str) {
        let Some(n) = self.ids.iter().position(|i| i == id) else {
            return;
        };
        self.ids.remove(n);
        self.vistas.remove(id);
        if self.activa.as_deref() == Some(id) {
            self.activa = self.ids.get(n).or(self.ids.last()).cloned();
        }
        self.abierto &= !self.ids.is_empty();
    }

    /// Lo que hay en el servidor. Las recién pedidas todavía no están ahí.
    fn poner_al_dia(&mut self, arranque: &str, hay: &[&Known]) -> bool {
        let antes = (self.ids.clone(), self.activa.clone(), self.abierto);
        // Si el servidor se reinició, las que faltan no las cerró nadie: se vuelven a abrir.
        if self.arranque != arranque {
            arranque.clone_into(&mut self.arranque);
            self.vistas.clear();
        }
        let nombra = |id: &str| hay.iter().any(|k| k.id == id);
        for ida in self.ids.clone() {
            if self.vistas.contains(&ida) && !nombra(&ida) {
                self.quitar(&ida);
            }
        }
        self.cerrando.retain(|id| nombra(id));
        let mut nuevas = Vec::new();
        for k in hay {
            if self.cerrando.contains(&k.id) {
                continue;
            }
            self.vistas.insert(k.id.clone());
            if !self.ids.contains(&k.id) {
                nuevas.push(k.id.clone());
            }
        }
        // El servidor las manda por la última usada: acá van en el orden en que se abrieron.
        nuevas.sort_by_key(|id| (id.len(), id.clone()));
        self.ids.extend(nuevas);
        if self.activa.is_none() {
            self.activa = self.ids.first().cloned();
        }
        antes != (self.ids.clone(), self.activa.clone(), self.abierto)
    }
}

/// Una terminal: su hilo y su id.
pub type Quien = (ThreadKey, String);

enum Aviso {
    /// Ya muestra lo que decía, y acepta lo que se escriba.
    Lista(String),
    /// El programa terminó, o la cerraron desde otro lado.
    Termino(Quien),
    Cerrada(Quien),
}

pub struct Terminales {
    /// Lo del emulador: las que están abiertas acá, por hilo.
    pub superficie: TerminalPane,
    pub cajones: HashMap<ThreadKey, Cajon>,
    pub alto: f32,
    /// La que se pregunta si cerrar.
    pub cerrar: Option<Quien>,
    /// El teclado está en otro campo.
    pub escribe_en_otro: bool,
    /// Los hilos donde se escribió en el chat después que en la terminal.
    en_el_chat: HashSet<ThreadKey>,
    /// Las que se están mirando, por su ficha.
    abiertas: HashMap<String, Terminal>,
    /// De esas, las que ya se pueden usar.
    listas: HashSet<String>,
    /// Los comandos que esperan a que la suya abra.
    por_correr: Vec<(String, String)>,
    /// Cuándo se apretó Enter en cada una por última vez: puede estar ocupada y no saberse.
    entro: Arc<Mutex<HashMap<String, Instant>>>,
    /// Las que hay en cada servidor.
    conocidas: HashMap<Arc<str>, Feed<Terminals>>,
    /// Los hilos que quedaron con el cajón abierto la vez pasada, como `servidor/hilo`.
    recordados: Vec<String>,
    avisos: (Sender<Aviso>, Receiver<Aviso>),
}

impl Default for Terminales {
    fn default() -> Self {
        Self {
            superficie: TerminalPane::default(),
            cajones: HashMap::new(),
            alto: ALTO,
            cerrar: None,
            escribe_en_otro: false,
            en_el_chat: HashSet::new(),
            abiertas: HashMap::new(),
            listas: HashSet::new(),
            por_correr: Vec::new(),
            entro: Arc::default(),
            conocidas: HashMap::new(),
            recordados: Vec::new(),
            avisos: channel(),
        }
    }
}

impl Terminales {
    pub fn recordar(&mut self, alto: Option<f32>, abiertos: Vec<String>) {
        self.alto = alto.filter(|a| a.is_finite()).unwrap_or(ALTO).max(MINIMO);
        self.recordados = abiertos;
    }

    pub fn abiertos(&self) -> Vec<String> {
        let ya = self.cajones.iter().filter(|(_, c)| c.abierto);
        let mut todos: Vec<_> = ya.map(|(k, _)| clave(k)).collect();
        todos.sort();
        todos.extend(self.recordados.iter().cloned());
        todos.truncate(RECORDADOS);
        todos
    }
}

fn clave(k: &ThreadKey) -> String {
    format!("{}/{}", k.environment, k.thread)
}

/// Cómo la nombra el emulador. Los ids se repiten de un hilo a otro.
pub fn ficha((key, id): &Quien) -> String {
    format!("{}/{id}", key.thread)
}

fn grupo(key: &ThreadKey) -> String {
    superficie::workspace_key("fixture", &key.thread)
}

/// El comando de un bloque de código, si se puede correr con un clic. Uno de varios renglones no, ni
/// uno con caracteres que no se ven: lo que se lee tiene que ser lo que se corre.
pub fn comando_de(lenguaje: Option<&str>, codigo: &str) -> Option<String> {
    let shell = matches!(
        lenguaje?,
        "sh" | "bash" | "zsh" | "fish" | "shell" | "powershell" | "pwsh"
    );
    let codigo = codigo.strip_suffix('\n').unwrap_or(codigo);
    let comando = codigo.trim();
    let escondido = |c: char| {
        c.is_control()
            || matches!(c, '\u{ad}' | '\u{600}'..='\u{605}' | '\u{61c}' | '\u{6dd}' | '\u{70f}'
                | '\u{890}'..='\u{891}' | '\u{8e2}' | '\u{180e}' | '\u{200b}'..='\u{200f}'
                | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}'
                | '\u{fff9}'..='\u{fffb}' | '\u{110bd}' | '\u{110cd}' | '\u{13430}'..='\u{1343f}'
                | '\u{1bca0}'..='\u{1bca3}' | '\u{1d173}'..='\u{1d17a}' | '\u{e0001}'
                | '\u{e0020}'..='\u{e007f}')
    };
    let se_puede =
        shell && !comando.is_empty() && !comando.ends_with('\\') && !codigo.contains(escondido);
    se_puede.then(|| comando.to_owned())
}

/// El alto con el que entra en la ventana.
pub fn alto_en(pedido: f32, ventana: f32) -> f32 {
    let tope = (ventana * 0.75).floor().max(MINIMO);
    pedido
        .round()
        .max(MINIMO)
        .min(tope.min((ventana - RESTO).max(0.0)))
}

/// La letra de las terminales, para el emulador.
pub fn letra(tamano: f32) -> Knobs {
    let mut k = Knobs::default();
    k.set(&superficie::TERM_FONT, LETRA as f32);
    k.set(&superficie::TERM_SIZE, tamano);
    k
}

impl Terminales {
    fn anotar_enter(&self, ficha: &str) {
        let mut entro = self.entro.lock().unwrap_or_else(PoisonError::into_inner);
        entro.retain(|_, t| t.elapsed() < ENTERARSE);
        entro.insert(ficha.to_owned(), Instant::now());
    }
}

impl App {
    /// El hilo abierto, si puede tener terminales.
    pub fn hilo_con_terminal(&self) -> Option<&ThreadKey> {
        let key = self.activo.as_ref()?;
        let puede = self.borrador().is_none()
            && !self.devices.abierta
            && !self.comp.solo_mira(&key.environment);
        puede.then_some(key)
    }

    pub fn cajon_abierto(&self) -> Option<(&ThreadKey, &Cajon)> {
        let key = self.hilo_con_terminal()?;
        let c = self.term.cajones.get(key).filter(|c| c.abierto)?;
        Some((key, c))
    }

    /// Lo que ocupa el cajón debajo del chat.
    pub fn alto_del_cajon(&self) -> f32 {
        match self.cajon_abierto() {
            // En una pantalla angosta va en lugar del chat.
            Some(_) if self.angosta() => self.alto.get() - crate::chat::ENCABEZADO_ANGOSTO,
            Some(_) => alto_en(self.term.alto, self.alto.get()),
            None => 0.0,
        }
    }

    /// La ficha de la que se está viendo.
    pub fn terminal_a_la_vista(&self) -> Option<String> {
        if self.chat_tapado() {
            return None;
        }
        let (key, c) = self.cajon_abierto()?;
        Some(ficha(&(key.clone(), c.activa.clone()?)))
    }

    /// Cómo se llama en la lista.
    pub fn nombre_de_terminal(&self, key: &ThreadKey, id: &str) -> String {
        let hay = self.conocidas_de(key);
        let suyo = hay.iter().find(|k| k.id == id && !k.label.is_empty());
        suyo.map_or_else(|| label(id), |k| k.label.clone())
    }

    fn conocidas_de(&self, key: &ThreadKey) -> Vec<Known> {
        let feed = self.term.conocidas.get(&key.environment);
        let todas = feed.and_then(Feed::get);
        let suyas = todas.iter().flat_map(|t| &t.all);
        suyas.filter(|k| k.thread == *key.thread).cloned().collect()
    }

    /// Corre algo adentro, o recién se le mandó algo.
    pub fn ocupada(&self, key: &ThreadKey, id: &str) -> bool {
        let entro = self
            .term
            .entro
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let recien = entro.get(&ficha(&(key.clone(), id.to_owned())));
        recien.is_some_and(|t| t.elapsed() < ENTERARSE)
            || self.conocidas_de(key).iter().any(|k| k.id == id && k.busy)
    }

    fn cajon_mut(&mut self) -> Option<&mut Cajon> {
        let key = self.hilo_con_terminal()?.clone();
        Some(self.term.cajones.entry(key).or_default())
    }

    fn enfocar_terminal(&mut self, tx: &mut Tx) {
        self.descubrir_chat();
        self.term.escribe_en_otro = false;
        tx.focus_when_shown(SCREEN_KEY, false);
        self.anotar(tx);
        tx.request_poll();
    }

    /// Al entrar a un hilo, el teclado va a su terminal si está abierta y era lo último que se usó.
    /// T3: `restoreFocusOnThreadEnter`.
    pub fn volver_a_la_terminal(&mut self, tx: &mut Tx) -> bool {
        let va = !self.chat_tapado()
            && (self.cajon_abierto()).is_some_and(|(key, _)| !self.term.en_el_chat.contains(key));
        if va {
            self.enfocar_terminal(tx);
        }
        va
    }

    /// ⌘J. Al abrirlo sin ninguna, muestra una que ya corra en el servidor, o abre la primera.
    pub fn alternar_terminal(&mut self, tx: &mut Tx) {
        let Some(key) = self.hilo_con_terminal().cloned() else {
            return;
        };
        let hay = self.conocidas_de(&key);
        let tapada = self.chat_tapado();
        let c = self.term.cajones.entry(key).or_default();
        if c.abierto && !tapada {
            c.abierto = false;
            self.a_escribir(tx);
            self.anotar(tx);
            tx.request_poll();
            return;
        }
        if c.ids.is_empty() {
            let libre = |k: &&Known| !c.cerrando.contains(&k.id);
            let corre = hay.iter().filter(libre).find(|k| k.busy);
            let ya = corre.or_else(|| hay.iter().find(libre));
            let id = ya.map_or_else(
                || next_id(c.cerrando.iter().map(String::as_str)),
                |k| k.id.clone(),
            );
            c.agregar(&id);
        }
        c.abierto = true;
        self.enfocar_terminal(tx);
    }

    /// Otra en la misma carpeta. Devuelve su id.
    pub fn nueva_terminal(&mut self, tx: &mut Tx) -> Option<String> {
        let key = self.hilo_con_terminal()?.clone();
        let hay = self.conocidas_de(&key);
        let c = self.term.cajones.entry(key).or_default();
        let usados = hay.iter().map(|k| &k.id).chain(&c.ids).chain(&c.cerrando);
        let id = next_id(usados.map(String::as_str));
        c.agregar(&id);
        self.enfocar_terminal(tx);
        Some(id)
    }

    /// Corre algo en una terminal libre del hilo, la que se ve si se puede, o en una nueva.
    pub fn correr_en_terminal(&mut self, comando: &str, tx: &mut Tx) {
        let Some(key) = self.hilo_con_terminal().cloned() else {
            return;
        };
        let c = self.term.cajones.get(&key);
        // Las que no se llaman como las de la app las abrió un guion del proyecto.
        let libre = |id: &&String| {
            label(id) != **id
                && c.is_some_and(|c| !c.cerrando.contains(*id))
                && !self.ocupada(&key, id)
        };
        let vista = c.and_then(|c| c.activa.as_ref()).filter(libre);
        let otra = || c?.ids.iter().find(libre);
        let id = match vista.or_else(otra).cloned() {
            Some(id) => {
                let c = self.term.cajones.entry(key.clone()).or_default();
                c.agregar(&id);
                self.enfocar_terminal(tx);
                id
            }
            None => self.nueva_terminal(tx).expect("el hilo acepta terminales"),
        };
        let f = ficha(&(key, id));
        self.term.anotar_enter(&f);
        self.term.por_correr.push((f, format!("{comando}\r")));
        self.correr_lo_pendiente();
    }

    fn correr_lo_pendiente(&mut self) {
        let t = &mut self.term;
        let (ya, falta) = std::mem::take(&mut t.por_correr)
            .into_iter()
            .partition(|(f, _)| t.listas.contains(f));
        t.por_correr = falta;
        for (f, comando) in ya {
            let tabs = t
                .superficie
                .workspaces
                .values_mut()
                .flat_map(|w| &mut w.tabs);
            if let Some(tab) = tabs.into_iter().find(|t| *t.id == *f) {
                tab.session.write_bytes(comando.into_bytes());
            }
        }
    }

    pub fn elegir_terminal(&mut self, id: &str, tx: &mut Tx) {
        if let Some(c) = self.cajon_mut() {
            c.activa = Some(id.to_owned());
        }
        self.enfocar_terminal(tx);
    }

    fn recorrer_terminales(&mut self, delta: isize, tx: &mut Tx) {
        let Some((_, c)) = self.cajon_abierto() else {
            return;
        };
        let en = c.ids.iter().position(|i| Some(i) == c.activa.as_ref());
        let n = c.ids.len() as isize;
        if let Some(en) = en.filter(|_| n > 1) {
            let otra = c.ids[(en as isize + delta).rem_euclid(n) as usize].clone();
            self.elegir_terminal(&otra, tx);
        }
    }

    /// Cerrarla termina lo que esté corriendo: antes se pregunta.
    pub fn pedir_cerrar_terminal(&mut self, id: Option<String>, tx: &mut Tx) {
        let Some((key, c)) = self.cajon_abierto() else {
            return;
        };
        if let Some(id) = id.or_else(|| c.activa.clone()) {
            self.term.cerrar = Some((key.clone(), id));
            if !self.ajustes.pref.confirm_terminal_close {
                self.responder_cerrar_terminal(true, tx);
            }
        }
    }

    pub fn responder_cerrar_terminal(&mut self, si: bool, tx: &mut Tx) {
        let Some(quien) = self.term.cerrar.take() else {
            return;
        };
        if si {
            self.cerrar_terminal(&quien, tx);
        }
        match self.cajon_abierto() {
            Some(_) => self.enfocar_terminal(tx),
            None => self.a_escribir(tx),
        }
    }

    /// La termina en el servidor y la saca.
    fn cerrar_terminal(&mut self, quien: &Quien, tx: &mut Tx) {
        let (key, id) = quien;
        self.sacar_terminal(quien, tx);
        let c = self.term.cajones.entry(key.clone()).or_default();
        c.cerrando.insert(id.clone());
        if let Some(l) = self.enlaces.get(&key.environment).cloned() {
            let (hilo, id) = (key.thread.clone(), id.clone());
            std::thread::spawn(move || {
                if let Err(e) = Server::new(l).close_terminal(&hilo, &id) {
                    eprintln!("t4: could not close {id}: {e}");
                }
            });
        }
    }

    fn sacar_terminal(&mut self, quien: &Quien, tx: &mut Tx) {
        let f = ficha(quien);
        self.term.abiertas.remove(&f);
        self.term.por_correr.retain(|(cual, _)| *cual != f);
        superficie::close_terminal_tab(self, &grupo(&quien.0), &f, tx);
        if let Some(c) = self.term.cajones.get_mut(&quien.0) {
            c.quitar(&quien.1);
        }
        self.anotar(tx);
    }

    /// Empieza a mirarla. Si no existe, el servidor la crea. `false`: todavía no se puede.
    fn mirar_terminal(&mut self, quien: &Quien) -> Result<bool, String> {
        let (key, id) = quien;
        let ficha = ficha(quien);
        let link = self.enlaces.get(&key.environment).cloned();
        let trabaja = self.trabaja_en();
        let (Some(link), false) = (link, trabaja.carpeta.is_empty()) else {
            return Ok(false);
        };
        let place = Place {
            thread: key.thread.to_string(),
            terminal: id.clone(),
            root: self
                .raiz_del_hilo()
                .unwrap_or_else(|| trabaja.carpeta.clone()),
            worktree: trabaja.copia.then(|| trabaja.carpeta.clone()),
            cwd: trabaja.carpeta,
        };
        let (para, teclas) = channel();
        let (entro, suya) = (self.term.entro.clone(), ficha.clone());
        let sink = Box::new(move |sale: StreamOut<'_>| {
            if matches!(sale, StreamOut::Input(b) if b.contains(&b'\r')) {
                let mut entro = entro.lock().unwrap_or_else(PoisonError::into_inner);
                entro.insert(suya.clone(), Instant::now());
            }
            let _ = para.send(match sale {
                StreamOut::Input(b) => Input::Keys(b.to_vec()),
                StreamOut::Reply(b) => Input::Reply(b.to_vec()),
                StreamOut::Resize { cols, rows } => Input::Size(cols, rows),
            });
        });
        let config = TerminalConfig {
            theme: self.terminal_theme(self.tema().oscuro),
            ..TerminalConfig::default()
        };
        self.term
            .superficie
            .painted_dark
            .set(Some(config.theme.dark));
        let titulo = label(id);
        let mango = superficie::insert_remote_terminal(
            self,
            &grupo(key),
            &ficha,
            &titulo,
            1,
            config,
            sink,
        )?;
        let (avisos, avisar) = (self.term.avisos.0.clone(), self.avisar.clone());
        let quien = quien.clone();
        let esta = ficha.clone();
        self.term.listas.remove(&ficha);
        let on = move |llega: Output| {
            let aviso = match llega {
                Output::Start(historia) => {
                    // Desde cero: al reconectar vuelve a venir entera.
                    mango.feed("\x1bc");
                    mango.replay(historia);
                    Aviso::Lista(esta.clone())
                }
                Output::Text(t) => return mango.feed(t),
                Output::Cleared(sigue) => {
                    mango.feed("\x1bc");
                    return mango.feed(sigue);
                }
                Output::Error(por) => return mango.feed(format!("\r\n[terminal] {por}\r\n")),
                Output::Exited => Aviso::Termino(quien.clone()),
                Output::Closed => Aviso::Cerrada(quien.clone()),
            };
            let _ = avisos.send(aviso);
            if let Some(a) = &avisar {
                a();
            }
        };
        let abierta = Terminal::open(link, place, teclas, on).map_err(|e| e.to_string())?;
        self.term.abiertas.insert(ficha, abierta);
        Ok(true)
    }

    pub fn poll_terminales(&mut self, tx: &mut Tx) -> bool {
        let mut cambio = false;
        let en = tx.focused();
        let (nadie, en_terminal) = (en.is_none(), en == Some(SCREEN_KEY));
        self.term.escribe_en_otro = en.is_some() && !en_terminal && en != Some(crate::barra::LISTA);
        if let Some(key) = self.activo.clone() {
            match en {
                Some(ESCRIBIR) => drop(self.term.en_el_chat.insert(key)),
                Some(SCREEN_KEY) => drop(self.term.en_el_chat.remove(&key)),
                _ => {}
            }
        }
        while let Ok(a) = self.term.avisos.1.try_recv() {
            let (quien, termino) = match a {
                Aviso::Lista(f) => {
                    self.term.listas.insert(f);
                    self.correr_lo_pendiente();
                    continue;
                }
                Aviso::Termino(q) => (q, true),
                Aviso::Cerrada(q) => (q, false),
            };
            let se_veia = self.terminal_a_la_vista() == Some(ficha(&quien));
            match termino {
                true => self.cerrar_terminal(&quien, tx),
                false => self.sacar_terminal(&quien, tx),
            }
            if self.term.cerrar.as_ref() == Some(&quien) {
                self.term.cerrar = None;
            }
            if se_veia && en_terminal {
                match self.cajon_abierto() {
                    Some(_) => self.enfocar_terminal(tx),
                    None => self.a_escribir(tx),
                }
            }
            cambio = true;
        }
        if let Some(key) = self.hilo_con_terminal().cloned() {
            let estaba = self.cajon_abierto().is_some();
            cambio |= self.poner_al_dia_cajon(&key);
            // Volvió a aparecer al arrancar: sigue donde estaba, si no se empezó otra cosa.
            if !estaba && nadie {
                self.volver_a_la_terminal(tx);
            }
        }
        if let Some((key, c)) = self.cajon_abierto()
            && let Some(id) = c.activa.clone()
        {
            let quien = (key.clone(), id);
            let f = ficha(&quien);
            if !self.term.abiertas.contains_key(&f) {
                cambio |= self.mirar_terminal(&quien).unwrap_or_else(|e| {
                    eprintln!("t4: could not show {f}: {e}");
                    if let Some(c) = self.cajon_mut() {
                        c.abierto = false;
                    }
                    true
                });
            }
            if let Some(w) = self.term.superficie.workspaces.get_mut(&grupo(&quien.0)) {
                w.active = Some(f);
            }
        }
        // El emulador olvida las de los hilos que hace mucho no se miran.
        let t = &mut self.term;
        let hay: HashSet<&str> = (t.superficie.workspaces.values())
            .flat_map(|w| w.tabs.iter().map(|t| &*t.id))
            .collect();
        t.abiertas.retain(|f, _| hay.contains(&**f));
        t.listas.retain(|f| hay.contains(&**f));
        cambio | superficie::poll_panel(self, tx)
    }

    fn poner_al_dia_cajon(&mut self, key: &ThreadKey) -> bool {
        if !self.term.conocidas.contains_key(&key.environment)
            && let Some(l) = self.enlaces.get(&key.environment)
        {
            let avisar = self.avisar.clone().unwrap_or_else(|| Arc::new(|| {}));
            if let Ok(f) = Server::new(l.clone()).watch_terminals(move || avisar()) {
                self.term.conocidas.insert(key.environment.clone(), f);
            }
        }
        let feed = self.term.conocidas.get(&key.environment);
        let Some(todas) = feed.and_then(Feed::get) else {
            return false;
        };
        let suyas = todas.all.iter().filter(|k| k.thread == *key.thread);
        let suyas: Vec<_> = suyas.collect();
        let c = self.term.cajones.entry(key.clone()).or_default();
        let mut cambio = c.poner_al_dia(&todas.manager, &suyas);
        // Quedó abierto la última vez, y su terminal sigue ahí.
        let k = clave(key);
        if let Some(n) = self.term.recordados.iter().position(|r| *r == k) {
            self.term.recordados.remove(n);
            c.abierto |= !c.ids.is_empty();
            cambio |= c.abierto;
        }
        cambio
    }

    /// Escribe en la que se ve, como si se tecleara.
    pub fn escribir_en_la_terminal(&mut self, bytes: &[u8]) {
        let Some((key, f)) = self.activo.clone().zip(self.terminal_a_la_vista()) else {
            return;
        };
        if let Some(t) = superficie::terminal_tab_mut(self, &grupo(&key), &f) {
            t.session.write_bytes(bytes.to_vec());
        }
    }
}

/// Los atajos que valen con el teclado en cualquier lado. `None`: no son para la terminal.
pub fn tecla(s: &mut App, ev: &KeyEvent, tx: &mut Tx) -> Option<bool> {
    let m = ev.mods;
    if ev.key == Key::Command('j')
        && !m.alt
        && !m.ctrl
        && !m.shift
        && s.hilo_con_terminal().is_some()
    {
        if !tx.key_repeat() {
            s.alternar_terminal(tx);
        }
        return Some(true);
    }
    None
}

/// Con el teclado en la terminal, qué se hace acá y qué sigue siendo de la app. El resto lo recibe
/// el programa.
pub fn tecla_en_la_terminal(s: &mut App, ev: &KeyEvent, tx: &mut Tx) -> TerminalKeyIntercept {
    use TerminalKeyIntercept::{Consumed, Pass, SkipTerminal};
    let m = ev.mods;
    // El botón de atrás de Android. Para el programa está la tecla dibujada abajo.
    if ev.key == Key::Escape && s.angosta() {
        s.atras(tx);
        return Consumed;
    }
    let Key::Command(letra) = ev.key else {
        return Pass;
    };
    if m.alt {
        use PhysicalKeyCode::{KeyB, KeyE, KeyG};
        return match tx.physical_key() {
            Some(KeyB | KeyE | KeyG) => SkipTerminal,
            _ => Pass,
        };
    }
    if m.ctrl {
        return Pass;
    }
    match (letra, m.shift) {
        ('n', false) if tx.key_repeat() => {}
        ('n', false) => {
            s.nueva_terminal(tx);
        }
        ('w', false) => s.pedir_cerrar_terminal(None, tx),
        ('[' | '{', true) => s.recorrer_terminales(-1, tx),
        (']' | '}', true) => s.recorrer_terminales(1, tx),
        // El programa vuelve a dibujar su pantalla limpia.
        ('k', false) => s.escribir_en_la_terminal(b"\x0c"),
        // Los que siguen siendo de la app, como en T3.
        ('b' | '1'..='9', false) | ('j', _) => return SkipTerminal,
        _ => return Pass,
    }
    Consumed
}

/// Lo que se compone con el teclado (acentos, dictado) va a la terminal o a la página que lo tenga.
pub fn componer(s: &mut App, ime: &Ime, tx: &mut Tx) -> bool {
    superficie::ime_terminal(s, ime) || crate::navegador::componer(s, ime, tx)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hay(id: &str) -> Known {
        Known {
            thread: "h".into(),
            id: id.into(),
            label: String::new(),
            cwd: String::new(),
            running: true,
            busy: false,
        }
    }

    #[test]
    fn el_cajon_sigue_al_servidor() {
        let mut c = Cajon::default();
        c.agregar("term-1");
        // Recién pedida: el servidor todavía no la nombra, y no por eso se va.
        assert!(!c.poner_al_dia("x", &[]));
        let (a, b) = (hay("term-1"), hay("term-2"));
        assert!(c.poner_al_dia("x", &[&b, &a]));
        assert_eq!(c.ids, ["term-1", "term-2"]);
        assert_eq!(c.activa.as_deref(), Some("term-1"));
        // La cerraron desde otro lado.
        assert!(c.poner_al_dia("x", &[&b]));
        assert_eq!((c.activa.as_deref(), c.abierto), (Some("term-2"), true));

        // El servidor arrancó de nuevo y no tiene ninguna: la que se veía sigue, y se vuelve a abrir.
        assert!(!c.poner_al_dia("y", &[]));
        assert_eq!((c.activa.as_deref(), c.abierto), (Some("term-2"), true));
        assert!(!c.poner_al_dia("y", &[&b]));

        // Cerrada acá: mientras el servidor la siga nombrando no vuelve.
        c.quitar("term-2");
        c.cerrando.insert("term-2".into());
        assert!(!c.abierto);
        assert!(!c.poner_al_dia("y", &[&b]));
        assert!(!c.poner_al_dia("y", &[]));
        assert!(c.cerrando.is_empty() && c.ids.is_empty());
    }

    #[test]
    fn que_se_puede_correr() {
        let da = |l, c| comando_de(Some(l), c);
        assert_eq!(
            da("bash", "npm test -- --watch\n").as_deref(),
            Some("npm test -- --watch")
        );
        assert_eq!(da("zsh", "  ls \n").as_deref(), Some("ls"));
        assert_eq!(da("ts", "ls\n"), None);
        assert_eq!(comando_de(None, "ls\n"), None);
        for no in [
            "\n",
            "ls\npwd\n",
            "ls \\\n",
            "rm\u{202e}x\n",
            "ls\u{200b}\n",
            "ls\x1b[A\n",
        ] {
            assert_eq!(da("sh", no), None, "{no:?}");
        }
    }

    #[test]
    fn el_alto_entra_en_la_ventana() {
        assert_eq!(alto_en(280.0, 820.0), 280.0);
        assert_eq!(alto_en(50.0, 820.0), MINIMO);
        assert_eq!(alto_en(5_000.0, 820.0), 615.0);
        assert_eq!(alto_en(5_000.0, 480.0), 298.0);
    }
}
