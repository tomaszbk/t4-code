//! La página Providers de Settings: elegir uno, prenderlo, cambiarle algo, qué modelos se ofrecen,
//! agregar otro y entrar a su cuenta. Las reglas están en [`t3_actions::providers`].

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Arc, Mutex, PoisonError};

use rune::{SecretInput, TextEdit, Tx};
use serde_json::{Value, json};
use t3_actions::providers::{self, ACP, Agent, Field, Kind, ModelRow, Row, SignIn, SignInFeed};
use t3_actions::{Config, Failure, Server};

use crate::ajustes::Pagina;
use crate::app::App;

pub const NOMBRE: &str = "displayName";

/// Un campo de texto del proveedor elegido, y lo que tenía al llenarlo.
pub struct Campo {
    pub clave: &'static str,
    pub texto: TextEdit,
    guardado: String,
}

#[derive(Default)]
pub struct Campos {
    de: Option<(Arc<str>, String)>,
    pub todos: Vec<Campo>,
    pub secreto: SecretInput,
}

/// Lo que se agrega.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Tipo {
    #[default]
    Codex,
    Claude,
    Antigravity,
    /// Uno del registro de ACP.
    Agente,
    /// Un programa de esa computadora que habla ACP.
    Comando,
}

impl Tipo {
    pub const TODOS: [Self; 5] = [
        Self::Codex,
        Self::Claude,
        Self::Antigravity,
        Self::Agente,
        Self::Comando,
    ];

    pub fn driver(self) -> &'static str {
        match self {
            Self::Codex => "codex",
            Self::Claude => "claudeAgent",
            Self::Antigravity => "antigravity",
            Self::Agente | Self::Comando => ACP,
        }
    }

    pub fn dice(self) -> &'static str {
        match self {
            Self::Codex => "Codex",
            Self::Claude => "Claude",
            Self::Antigravity => "Antigravity",
            Self::Agente => "ACP Registry",
            Self::Comando => "Local ACP",
        }
    }

    /// Para distinguirlos en la ventana.
    pub fn driver_y_modo(self) -> &'static str {
        match self {
            Self::Comando => "local",
            _ => self.driver(),
        }
    }

    /// La carpeta de la cuenta: con otra, entra otra cuenta.
    pub fn carpeta(self) -> Option<&'static Field> {
        let mut todos = providers::fields(self.driver()).iter();
        todos.find(|f| f.key == "homePath")
    }
}

/// Lo que se está por agregar.
#[derive(Default)]
pub struct Agregar {
    pub tipo: Tipo,
    pub nombre: TextEdit,
    pub carpeta: TextEdit,
    pub comando: TextEdit,
    pub busca: TextEdit,
    /// Los del registro que coinciden. `None` mientras se buscan.
    pub agentes: Option<Result<Vec<Agent>, String>>,
    pub mandando: bool,
    pub falla: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pregunta {
    Borrar,
    Volver,
    Salir,
}

/// Los ajustes como van a quedar, hasta que el servidor los mande.
struct Encima {
    ajustes: Arc<Value>,
    /// Los que mandaba cuando se tocó: con otros, vale lo que diga él.
    base: Arc<Value>,
    viajan: usize,
}

enum Llegada {
    Ajustes(Arc<str>, Result<Value, String>),
    Nuevo(Arc<str>, String, Result<Value, String>),
    Mirados(Result<(), String>),
    Actualizado(String, Result<(), String>),
    Agentes(u64, Result<Vec<Agent>, String>),
    Entrada(Result<(), String>),
}

type Trabajo = Box<dyn FnOnce() -> Llegada + Send>;

/// Los cambios se mandan de a uno y en orden: cada uno lleva el proveedor entero.
#[derive(Default)]
struct Cola {
    faltan: VecDeque<Trabajo>,
    andando: bool,
}

#[derive(Default)]
pub struct Proveedores {
    elegido: Option<String>,
    pub campos: Campos,
    pub filtro: TextEdit,
    /// El modelo que se está escribiendo a mano.
    pub propio: Option<TextEdit>,
    pub agregar: Option<Agregar>,
    pub pregunta: Option<Pregunta>,
    pub falla: Option<String>,
    /// El correo de la cuenta, a la vista.
    pub correo: bool,
    /// Lo que se copió del navegador al entrar a una cuenta.
    pub vuelta: SecretInput,
    pub mirando: bool,
    pub entrando: bool,
    actualizando: HashSet<String>,
    /// Los modelos recién tocados no se mueven de su grupo: si estaban escondidos.
    quietos: HashMap<String, bool>,
    encima: HashMap<Arc<str>, Encima>,
    entrada: Option<(Arc<str>, String, SignInFeed)>,
    /// La última que se dibujó.
    vista: Option<Arc<SignIn>>,
    busquedas: u64,
    cola: Arc<Mutex<Cola>>,
    buzon: Arc<Mutex<Vec<Llegada>>>,
}

fn abrir<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

fn dicho<T>(como: Result<T, Failure>) -> Result<T, String> {
    como.map_err(|e| e.to_string())
}

/// La conexión que se puede tocar y lo que hay elegido en ella.
pub struct Elegido {
    pub servidor: Arc<str>,
    pub config: Arc<Config>,
    pub row: Row,
}

impl App {
    /// La configuración de un servidor contando lo que recién se tocó.
    pub fn config_de_proveedores(&self, id: &str) -> Option<Arc<Config>> {
        let config = self.comp.config(id)?;
        Some(match self.ajustes.prov.encima.get(id) {
            Some(e) => Arc::new(Config {
                settings: e.ajustes.clone(),
                ..(*config).clone()
            }),
            None => config,
        })
    }

    pub fn proveedor_elegido(&self) -> Option<Elegido> {
        let (servidor, _) = self.servidor_de_ajustes()?;
        if !self.conectado(&servidor) {
            return None;
        }
        let config = self.config_de_proveedores(&servidor)?;
        let mut todos = config.provider_rows();
        let cual = self.ajustes.prov.elegido.as_ref();
        let n = todos.iter().position(|r| Some(&r.instance) == cual);
        (!todos.is_empty()).then(|| Elegido {
            row: todos.swap_remove(n.unwrap_or(0)),
            servidor,
            config,
        })
    }

    pub fn modelos_del_elegido(&self, e: &Elegido) -> Vec<ModelRow> {
        e.config.model_rows(&e.row, &self.ajustes.prov.quietos)
    }

    pub fn elegir_proveedor(&mut self, instancia: &str) {
        self.guardar_campos();
        let p = &mut self.ajustes.prov;
        p.elegido = Some(instancia.to_owned());
        p.agregar = None;
        self.olvidar_lo_abierto();
        self.asegurar_campos();
    }

    /// Lo que es de la vista de un proveedor y no de otro.
    fn olvidar_lo_abierto(&mut self) {
        let p = &mut self.ajustes.prov;
        p.filtro = TextEdit::default();
        p.propio = None;
        p.quietos.clear();
        p.falla = None;
        p.correo = false;
        p.vuelta = SecretInput::empty();
    }

    /// Al irse de la página, o de Settings: lo escrito se guarda y no queda nada a medias.
    pub fn dejar_proveedores(&mut self) {
        self.guardar_campos();
        self.olvidar_lo_abierto();
        let p = &mut self.ajustes.prov;
        p.agregar = None;
        p.pregunta = None;
        p.entrada = None;
        p.campos = Campos::default();
    }

    fn se_ven_los_proveedores(&self) -> bool {
        self.ajustes.abierto && self.ajustes.pagina == Pagina::Providers
    }

    /// Los campos dicen lo guardado, salvo donde se está escribiendo.
    pub fn asegurar_campos(&mut self) {
        if !self.se_ven_los_proveedores() {
            return;
        }
        let Some(e) = self.proveedor_elegido() else {
            return;
        };
        let quien = Some((e.servidor.clone(), e.row.instance.clone()));
        let campos = &mut self.ajustes.prov.campos;
        if campos.de != quien {
            *campos = Campos {
                de: quien,
                ..Campos::default()
            };
        }
        let nombre = e.row.saved[NOMBRE].as_str().unwrap_or("").to_owned();
        let de_config = e.row.fields();
        let de_config = de_config.filter(|f| matches!(f.kind, Kind::Text | Kind::Args));
        let mut deben = vec![(NOMBRE, nombre)];
        deben.extend(de_config.map(|f| (f.key, f.shown(e.row.config(f.key)))));
        campos
            .todos
            .retain(|c| deben.iter().any(|d| d.0 == c.clave));
        for (clave, guardado) in deben {
            match campos.todos.iter_mut().find(|c| c.clave == clave) {
                Some(c) if c.guardado == guardado => {}
                Some(c) => {
                    if *c.texto.text == *c.guardado {
                        c.texto = TextEdit::new(&guardado);
                    }
                    c.guardado = guardado;
                }
                None => campos.todos.push(Campo {
                    clave,
                    texto: TextEdit::new(&guardado),
                    guardado,
                }),
            }
        }
        self.seguir_entrada(&e);
    }

    /// Escucha cómo va la cuenta del que se ve, si se puede entrar desde acá.
    fn seguir_entrada(&mut self, e: &Elegido) {
        let sirve = e
            .row
            .live
            .as_ref()
            .is_some_and(|p| p.can_sign_in || (p.driver == ACP && p.installed));
        let p = &mut self.ajustes.prov;
        let ya = p.entrada.as_ref();
        if ya.is_some_and(|(s, i, _)| *s == e.servidor && *i == e.row.instance) && sirve {
            return;
        }
        p.entrada = None;
        let (true, Some(enlace), Some(avisar)) =
            (sirve, self.enlaces.get(&e.servidor), self.avisar.clone())
        else {
            return;
        };
        let feed = Server::new(enlace.clone()).watch_sign_in(&e.row.instance, move || avisar());
        p.entrada = feed
            .ok()
            .map(|f| (e.servidor.clone(), e.row.instance.clone(), f));
    }

    pub fn entrada_del_elegido(&self) -> Option<Arc<SignIn>> {
        self.ajustes.prov.entrada.as_ref()?.2.get()
    }

    // ---- guardar ----

    fn avisar_despues(&self) -> impl Fn(Llegada) + Send + use<> {
        let (buzon, avisar) = (self.ajustes.prov.buzon.clone(), self.avisar.clone());
        move |que| {
            abrir(&buzon).push(que);
            if let Some(avisar) = &avisar {
                avisar();
            }
        }
    }

    /// Algo que no espera a nada: va en su propio hilo.
    fn aparte(&self, id: &str, que: impl FnOnce(&Server) -> Llegada + Send + 'static) -> bool {
        let Some(enlace) = self.enlaces.get(id).cloned() else {
            return false;
        };
        let avisar = self.avisar_despues();
        std::thread::spawn(move || avisar(que(&Server::new(enlace))));
        true
    }

    fn en_fila(&self, trabajo: Trabajo) {
        let cola = self.ajustes.prov.cola.clone();
        {
            let mut c = abrir(&cola);
            c.faltan.push_back(trabajo);
            if std::mem::replace(&mut c.andando, true) {
                return;
            }
        }
        let avisar = self.avisar_despues();
        std::thread::spawn(move || {
            loop {
                let sigue = {
                    let mut c = abrir(&cola);
                    let sigue = c.faltan.pop_front();
                    c.andando = sigue.is_some();
                    sigue
                };
                let Some(trabajo) = sigue else { return };
                avisar(trabajo());
            }
        });
    }

    /// Cambia los ajustes acá ya, y en el servidor cuando le toque.
    fn cambiar_ajustes(
        &mut self,
        id: &Arc<str>,
        cambio: impl FnOnce(&mut Value),
        mandar: impl FnOnce(&Server) -> Result<Value, Failure> + Send + 'static,
    ) {
        let (Some(enlace), Some(config)) = (self.enlaces.get(id).cloned(), self.comp.config(id))
        else {
            return;
        };
        let p = &mut self.ajustes.prov;
        p.falla = None;
        let e = p.encima.entry(id.clone()).or_insert_with(|| Encima {
            ajustes: config.settings.clone(),
            base: config.settings.clone(),
            viajan: 0,
        });
        e.base = config.settings.clone();
        e.viajan += 1;
        cambio(Arc::make_mut(&mut e.ajustes));
        let id = id.clone();
        self.en_fila(Box::new(move || {
            Llegada::Ajustes(id, dicho(mandar(&Server::new(enlace))))
        }));
    }

    /// Guarda el proveedor elegido como tiene que quedar.
    fn guardar_proveedor(&mut self, e: &Elegido, nuevo: Value) {
        let (instancia, manda) = (e.row.instance.clone(), nuevo.clone());
        let clave = instancia.clone();
        self.cambiar_ajustes(
            &e.servidor,
            |a| a["providerInstances"][&clave] = nuevo,
            move |s| s.save_provider(&instancia, &manda),
        );
    }

    /// Prende o apaga uno de la lista.
    pub fn prender_proveedor(&mut self, instancia: &str, si: bool) {
        self.guardar_campos();
        let Some((servidor, _)) = self.servidor_de_ajustes() else {
            return;
        };
        let Some(config) = self.config_de_proveedores(&servidor) else {
            return;
        };
        let suyo = config.provider_rows();
        let Some(row) = suyo.into_iter().find(|r| r.instance == instancia) else {
            return;
        };
        let mut nuevo = row.with("enabled", Some(si.into()));
        // Las versiones viejas lo guardaban adentro, y apagado ahí gana.
        if si && nuevo["config"]["enabled"] == false {
            nuevo["config"]["enabled"] = true.into();
        }
        let e = Elegido {
            servidor,
            config,
            row,
        };
        self.guardar_proveedor(&e, nuevo);
    }

    pub fn leer_consumo(&mut self, si: bool) {
        let Some(e) = self.proveedor_elegido() else {
            return;
        };
        let vale = if si { "allowed" } else { "denied" };
        let nuevo = e.row.with("usageAccess", Some(vale.into()));
        self.guardar_proveedor(&e, nuevo);
    }

    /// Lo escrito en un campo, al salir de él o con Enter.
    pub fn guardar_campo(&mut self, clave: &'static str) {
        let Some(e) = self.proveedor_elegido() else {
            return;
        };
        let quien = (e.servidor.clone(), e.row.instance.clone());
        let p = &mut self.ajustes.prov;
        if p.campos.de.as_ref() != Some(&quien) {
            return;
        }
        let Some(c) = p.campos.todos.iter_mut().find(|c| c.clave == clave) else {
            return;
        };
        let escrito = c.texto.text.trim().to_owned();
        if escrito == c.guardado {
            return;
        }
        let nuevo = if clave == NOMBRE {
            let vale = (!escrito.is_empty()).then(|| escrito.as_str().into());
            e.row.with(NOMBRE, vale)
        } else {
            let Some(f) = e.row.fields().find(|f| f.key == clave) else {
                return;
            };
            match f.parse(&escrito) {
                Ok(vale) => e.row.with_config(clave, vale),
                Err(por) => {
                    p.falla = Some(format!("{}: {por}", f.title));
                    return;
                }
            }
        };
        c.guardado = escrito;
        self.guardar_proveedor(&e, nuevo);
    }

    pub fn guardar_campos(&mut self) {
        let campos = self.ajustes.prov.campos.todos.iter();
        let claves: Vec<_> = campos.map(|c| c.clave).collect();
        for clave in claves {
            self.guardar_campo(clave);
        }
        self.guardar_secreto();
    }

    pub fn guardar_secreto(&mut self) {
        if self
            .ajustes
            .prov
            .campos
            .secreto
            .expose_secret(str::is_empty)
        {
            return;
        }
        let Some(e) = self.proveedor_elegido() else {
            return;
        };
        let Some(f) = e.row.fields().find(|f| f.kind == Kind::Secret) else {
            return;
        };
        let valor = self.ajustes.prov.campos.secreto.take_secret();
        let valor = valor.expose_secret(|v| v.trim().to_owned());
        self.elegir_en_campo(f.key, valor.into());
    }

    pub fn elegir_en_campo(&mut self, clave: &'static str, valor: Value) {
        self.ajustes.lista = None;
        if let Some(e) = self.proveedor_elegido() {
            let nuevo = e.row.with_config(clave, Some(valor));
            self.guardar_proveedor(&e, nuevo);
            self.asegurar_campos();
        }
    }

    // ---- sus modelos ----

    pub fn ofrecer_modelo(&mut self, modelo: &str, si: bool) {
        let Some(e) = self.proveedor_elegido() else {
            return;
        };
        let todos = self.modelos_del_elegido(&e);
        if let Some(m) = todos.iter().find(|m| m.model.slug == modelo) {
            let quietos = &mut self.ajustes.prov.quietos;
            quietos.entry(modelo.to_owned()).or_insert(m.hidden);
        }
        self.esconder(&e, vec![modelo.to_owned()], !si);
    }

    /// Todos los que trae, de una. Acá sí se reacomodan.
    pub fn ofrecer_todos(&mut self, si: bool) {
        let Some(e) = self.proveedor_elegido() else {
            return;
        };
        self.ajustes.prov.quietos.clear();
        let todos = e.row.live.iter().flat_map(|p| &p.models);
        let suyos = todos.filter(|m| !m.is_custom).map(|m| m.slug.clone());
        self.esconder(&e, suyos.collect(), !si);
    }

    fn esconder(&mut self, e: &Elegido, modelos: Vec<String>, escondidos: bool) {
        if modelos.is_empty() {
            return;
        }
        let quien = e.row.instance.clone();
        let cambios: Value = modelos
            .iter()
            .map(|m| json!({ "provider": quien, "model": m, "hidden": escondidos }))
            .collect();
        self.cambiar_ajustes(
            &e.servidor,
            |a| {
                let suyas = &mut a["providerModelPreferences"][&quien]["hiddenModels"];
                let mut todos = suyas.as_array().cloned().unwrap_or_default();
                todos.retain(|x| !modelos.iter().any(|m| x == m));
                if escondidos {
                    todos.extend(modelos.into_iter().map(Value::from));
                }
                *suyas = todos.into();
            },
            move |s| s.patch_models(&json!({ "setModelsHidden": cambios })),
        );
    }

    pub fn preferir_modelo(&mut self, modelo: &str, si: bool) {
        let Some(e) = self.proveedor_elegido() else {
            return;
        };
        let cambios = e.config.favorite_changes(&e.row.instance, modelo, si);
        let aca = cambios.clone();
        self.cambiar_ajustes(
            &e.servidor,
            |a| {
                let mut todos = a["favorites"].as_array().cloned().unwrap_or_default();
                for c in aca.as_array().into_iter().flatten() {
                    todos.retain(|f| f["provider"] != c["provider"] || f["model"] != c["model"]);
                }
                if si {
                    todos.push(json!({ "provider": e.row.instance, "model": modelo }));
                }
                a["favorites"] = todos.into();
            },
            move |s| s.patch_models(&json!({ "setModelFavorites": cambios })),
        );
    }

    /// Lo cambia de lugar con el de al lado, si es de su grupo.
    pub fn mover_modelo(&mut self, modelo: &str, baja: bool) {
        let Some(e) = self.proveedor_elegido() else {
            return;
        };
        let mut todos = self.modelos_del_elegido(&e);
        let Some(n) = todos.iter().position(|m| m.model.slug == modelo) else {
            return;
        };
        let otro = if baja { n + 1 } else { n.wrapping_sub(1) };
        if todos.get(otro).is_none_or(|o| o.group != todos[n].group) {
            return;
        }
        todos.swap(n, otro);
        let orden: Value = todos.into_iter().map(|m| m.model.slug).collect();
        let quien = e.row.instance.clone();
        let cambio = json!({ "provider": quien, "modelOrder": orden });
        self.cambiar_ajustes(
            &e.servidor,
            |a| a["providerModelPreferences"][&quien]["modelOrder"] = orden,
            move |s| s.patch_models(&json!({ "setProviderModelOrder": cambio })),
        );
    }

    pub fn escribir_modelo(&mut self, si: bool, tx: &mut Tx) {
        let p = &mut self.ajustes.prov;
        p.propio = si.then(TextEdit::default);
        p.falla = None;
        if si {
            tx.focus(crate::proveedores_ver::PROPIO, false);
        }
    }

    pub fn agregar_modelo(&mut self) {
        let Some(e) = self.proveedor_elegido() else {
            return;
        };
        let p = &mut self.ajustes.prov;
        let Some(escrito) = p.propio.as_ref().map(|t| t.text.to_string()) else {
            return;
        };
        match e.row.with_model(&escrito) {
            Ok(nuevo) => {
                p.propio = None;
                p.filtro = TextEdit::default();
                self.guardar_proveedor(&e, nuevo);
            }
            Err(por) => p.falla = Some(por),
        }
    }

    pub fn sacar_modelo(&mut self, modelo: &str) {
        if let Some(e) = self.proveedor_elegido() {
            let nuevo = e.row.without_model(modelo);
            self.guardar_proveedor(&e, nuevo);
        }
    }

    // ---- la cuenta ----

    fn con_la_cuenta(
        &mut self,
        que: impl FnOnce(&Server, &str) -> Result<(), Failure> + Send + 'static,
    ) {
        let Some(e) = self.proveedor_elegido() else {
            return;
        };
        if self.ajustes.prov.entrando {
            return;
        }
        self.ajustes.prov.falla = None;
        let quien = e.row.instance;
        let va = self.aparte(&e.servidor, move |s| {
            Llegada::Entrada(dicho(que(s, &quien)))
        });
        self.ajustes.prov.entrando = va;
    }

    pub fn entrar_a_la_cuenta(&mut self) {
        let Some((id, _)) = self.servidor_de_ajustes() else {
            return;
        };
        let base = self.enlaces.get(&id).map(|l| l.session().base().to_owned());
        let aca = base.is_some_and(|b| crate::devices::es_local(&b));
        self.con_la_cuenta(move |s, quien| s.sign_in(quien, aca));
    }

    pub fn dejar_la_entrada(&mut self) {
        if let Some(flujo) = self.entrada_del_elegido().and_then(|e| e.flow.clone()) {
            self.con_la_cuenta(move |s, quien| s.cancel_sign_in(quien, &flujo));
        }
    }

    /// Abre la página donde se entra; si el agente lo pide, primero se le dice que sí.
    pub fn abrir_la_entrada(&mut self, tx: &mut Tx) {
        let Some(e) = self.entrada_del_elegido() else {
            return;
        };
        let Some(url) = &e.url else { return };
        crate::barra::abrir_url(url, tx);
        if let (
            providers::Ask::Browser {
                consent: Some(cual),
                ..
            },
            Some(flujo),
        ) = (&e.ask, &e.flow)
        {
            let (cual, flujo) = (cual.clone(), flujo.clone());
            self.con_la_cuenta(move |s, quien| s.accept_sign_in(quien, &flujo, &cual));
        }
    }

    /// Lo que devolvió el navegador.
    pub fn terminar_la_entrada(&mut self) {
        let Some(flujo) = self.entrada_del_elegido().and_then(|e| e.flow.clone()) else {
            return;
        };
        let p = &mut self.ajustes.prov;
        if p.entrando || p.vuelta.expose_secret(|v| v.trim().is_empty()) {
            return;
        }
        let dicho = p.vuelta.take_secret();
        self.con_la_cuenta(move |s, quien| {
            dicho.expose_secret(|v| s.finish_sign_in(quien, &flujo, v))
        });
    }

    // ---- la lista ----

    pub fn responder_proveedor(&mut self, si: bool, _: &mut Tx) {
        let Some(que) = self.ajustes.prov.pregunta.take().filter(|_| si) else {
            return;
        };
        let Some(e) = self.proveedor_elegido() else {
            return;
        };
        if que == Pregunta::Salir {
            self.con_la_cuenta(|s, quien| s.sign_out(quien));
            return;
        }
        // Lo que se estaba escribiendo ya no va a ningún lado.
        let p = &mut self.ajustes.prov;
        p.campos = Campos::default();
        if que == Pregunta::Borrar {
            p.elegido = None;
        }
        let instancia = e.row.instance.clone();
        let clave = instancia.clone();
        self.cambiar_ajustes(
            &e.servidor,
            |a| {
                if let Some(todos) = a["providerInstances"].as_object_mut() {
                    todos.remove(&clave);
                }
            },
            move |s| s.remove_provider(&instancia),
        );
        self.asegurar_campos();
    }

    pub fn mirar_proveedores(&mut self) {
        let Some((id, _)) = self.servidor_de_ajustes() else {
            return;
        };
        if !self.ajustes.prov.mirando {
            let va = self.aparte(&id, |s| Llegada::Mirados(dicho(s.refresh_providers())));
            self.ajustes.prov.mirando = va;
        }
    }

    pub fn se_actualiza(&self, instancia: &str) -> bool {
        self.ajustes.prov.actualizando.contains(instancia)
    }

    pub fn actualizar_proveedor(&mut self) {
        let Some(e) = self.proveedor_elegido() else {
            return;
        };
        let (driver, quien) = (e.row.driver, e.row.instance);
        if self.se_actualiza(&quien) {
            return;
        }
        let cual = quien.clone();
        let va = self.aparte(&e.servidor, move |s| {
            let como = dicho(s.update_provider(&driver, &quien));
            Llegada::Actualizado(quien, como)
        });
        if va {
            self.ajustes.prov.actualizando.insert(cual);
        }
    }

    // ---- agregar ----

    pub fn abrir_agregar(&mut self, si: bool, tx: &mut Tx) {
        self.guardar_campos();
        self.ajustes.prov.falla = None;
        self.ajustes.prov.agregar = si.then(Agregar::default);
        if si {
            tx.focus(crate::proveedores_ver::NUEVO, false);
        }
    }

    pub fn elegir_tipo(&mut self, tipo: Tipo) {
        if let Some(a) = &mut self.ajustes.prov.agregar {
            a.tipo = tipo;
            a.falla = None;
            if tipo == Tipo::Agente && !matches!(a.agentes, Some(Ok(_))) {
                self.buscar_agentes();
            }
        }
    }

    /// Los agentes del registro que coinciden con lo escrito.
    pub fn buscar_agentes(&mut self) {
        let Some((id, _)) = self.servidor_de_ajustes() else {
            return;
        };
        let p = &mut self.ajustes.prov;
        let Some(a) = &mut p.agregar else { return };
        p.busquedas += 1;
        let (vuelta, que) = (p.busquedas, a.busca.text.to_string());
        if !matches!(a.agentes, Some(Ok(_))) {
            a.agentes = None;
        }
        self.aparte(&id, move |s| {
            Llegada::Agentes(vuelta, dicho(s.search_agents(&que)))
        });
    }

    /// Agrega lo elegido; `agente` es el del registro.
    pub fn agregar_proveedor(&mut self, agente: Option<Agent>) {
        let Some((id, _)) = self.servidor_de_ajustes() else {
            return;
        };
        let Some(config) = self.config_de_proveedores(&id) else {
            return;
        };
        let Some(a) = &mut self.ajustes.prov.agregar else {
            return;
        };
        if a.mandando {
            return;
        }
        a.falla = None;
        let tipo = a.tipo;
        let escrito = |t: &TextEdit| t.text.trim().to_owned();
        let nombre = match (&agente, escrito(&a.nombre)) {
            (Some(agente), _) => agente.name.clone(),
            (None, n) if n.is_empty() => tipo.dice().to_owned(),
            (None, n) => n,
        };
        let mut suya = match (tipo, &agente) {
            // Sin esto, Codex lo instala y lo maneja T3 con una cuenta de ChatGPT.
            (Tipo::Codex, _) => json!({ "setupMode": "existing" }),
            (Tipo::Agente, Some(agente)) => json!({ "agentId": agente.id, "distribution": "auto" }),
            (Tipo::Agente, None) => return,
            (Tipo::Comando, _) => {
                let args = providers::fields(ACP).iter().find(|f| f.kind == Kind::Args);
                let args = args.expect("ACP los tiene");
                let partes = args.parse(&a.comando.text).ok().flatten();
                let mut partes = match partes {
                    Some(Value::Array(partes)) if !partes.is_empty() => partes,
                    _ => {
                        a.falla = Some("Executable is required.".into());
                        return;
                    }
                };
                let programa = partes.remove(0);
                json!({ "source": "local", "commandPath": programa, "commandArgs": partes })
            }
            _ => json!({}),
        };
        let carpeta = escrito(&a.carpeta);
        if tipo.carpeta().is_some() && !carpeta.is_empty() {
            suya["homePath"] = carpeta.into();
        }
        let mut nuevo = json!({
            "driver": tipo.driver(), "enabled": true, "displayName": nombre });
        if suya.as_object().is_some_and(|s| !s.is_empty()) {
            nuevo["config"] = suya;
        }
        let instancia = config.free_instance(tipo.driver(), &nombre);
        a.mandando = true;
        let servidor = id.clone();
        let va = self.aparte(&id, move |s| {
            let como = agente
                .map_or(Ok(None), |a| s.prepare_agent(&a.id).map(Some))
                .and_then(|cual| {
                    if let Some(cual) = cual {
                        nuevo["config"]["agentId"] = cual.into();
                    }
                    s.create_provider(&instancia, &nuevo)
                });
            Llegada::Nuevo(servidor, instancia, dicho(como))
        });
        if !va && let Some(a) = &mut self.ajustes.prov.agregar {
            a.mandando = false;
        }
    }

    // ---- lo que contesta el servidor ----

    pub fn poll_proveedores(&mut self) -> bool {
        let llego = std::mem::take(&mut *abrir(&self.ajustes.prov.buzon));
        let mut cambio = !llego.is_empty();
        for que in llego {
            self.llego_de_proveedores(que);
        }
        let (p, comp) = (&mut self.ajustes.prov, &self.comp);
        let antes = p.encima.len();
        p.encima.retain(|id, e| {
            let mismos = |c: Arc<Config>| Arc::ptr_eq(&c.settings, &e.base);
            e.viajan > 0 || comp.config(id).is_some_and(mismos)
        });
        cambio |= antes != p.encima.len();
        if self.se_ven_los_proveedores() {
            self.asegurar_campos();
            let ahora = self.entrada_del_elegido();
            let p = &mut self.ajustes.prov;
            cambio |= p.vista.as_deref() != ahora.as_deref();
            p.vista = ahora;
        }
        cambio
    }

    /// Los ajustes que devolvió valen hasta que mande otros.
    fn quedaron(&mut self, id: &Arc<str>, ajustes: Value) {
        let Some(config) = self.comp.config(id) else {
            return;
        };
        let e = Encima {
            ajustes: Arc::new(ajustes),
            base: config.settings.clone(),
            viajan: 0,
        };
        self.ajustes.prov.encima.insert(id.clone(), e);
    }

    fn llego_de_proveedores(&mut self, que: Llegada) {
        let p = &mut self.ajustes.prov;
        match que {
            Llegada::Ajustes(id, como) => {
                let Some(e) = p.encima.get_mut(&id) else {
                    return;
                };
                e.viajan = e.viajan.saturating_sub(1);
                let quedan = e.viajan;
                match como {
                    // Con otros en camino, lo de acá está más al día.
                    Ok(ajustes) if quedan == 0 => self.quedaron(&id, ajustes),
                    Ok(_) => {}
                    Err(por) => {
                        // Los que siguen llevan también lo que no se pudo: mejor lo del servidor.
                        p.encima.remove(&id);
                        p.falla = Some(format!("Setting not saved: {por}"));
                    }
                }
            }
            Llegada::Nuevo(id, instancia, como) => match como {
                Ok(ajustes) => {
                    if p.encima.get(&id).is_none_or(|e| e.viajan == 0) {
                        self.quedaron(&id, ajustes);
                    }
                    if self.ajustes.prov.agregar.is_some() {
                        self.elegir_proveedor(&instancia);
                    }
                }
                Err(por) => {
                    if let Some(a) = &mut p.agregar {
                        a.mandando = false;
                        a.falla = Some(por);
                    }
                }
            },
            Llegada::Mirados(como) => {
                p.mirando = false;
                p.falla = como.err().map(|por| format!("Could not refresh: {por}"));
            }
            Llegada::Actualizado(quien, como) => {
                p.actualizando.remove(&quien);
                if let Err(por) = como {
                    p.falla = Some(format!("Could not update: {por}"));
                }
            }
            Llegada::Agentes(vuelta, como) => {
                if let Some(a) = p.agregar.as_mut().filter(|_| p.busquedas == vuelta) {
                    a.agentes = Some(como);
                }
            }
            Llegada::Entrada(como) => {
                p.entrando = false;
                if let Err(por) = como {
                    p.falla = Some(format!("Sign-in failed: {por}"));
                }
            }
        }
    }
}
