//! Los ajustes que guarda cada servidor: son los mismos en T3 y acá. Los nombres y los textos son los de
//! `apps/web/src/components/settings/` de T3 Code (MIT), y lo que viene de fábrica, el de
//! `packages/contracts/src/settings.ts`.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use serde_json::{Value, json};
use t3_actions::{Config, Server};

use crate::ajustes::Pagina;
use crate::app::App;

/// Lo que se guarda al elegir una opción.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Valor {
    /// Sin elegir: lo decide el servidor.
    Nada,
    Texto(&'static str),
    Numero(i64),
}

impl Valor {
    pub fn json(self) -> Value {
        match self {
            Self::Nada => Value::Null,
            Self::Texto(t) => t.into(),
            Self::Numero(n) => n.into(),
        }
    }
}

pub enum Control {
    Perilla,
    /// La primera es la que vale si el servidor no dice nada.
    Una(&'static [(Valor, &'static str)]),
    /// Un modelo de los que ofrece ese servidor, y cómo se llama no elegir ninguno.
    Modelo(&'static str),
}

pub struct Fila {
    pub clave: &'static str,
    pub pagina: Pagina,
    pub grupo: &'static str,
    pub titulo: &'static str,
    pub detalle: &'static str,
    /// Cómo se llama en los ajustes del servidor.
    pub campo: &'static str,
    pub control: Control,
    /// Se muestra según cómo está otro.
    pub si: fn(&Value) -> bool,
}

/// El servidor no los nombra mientras nadie los cambió.
const CALLADOS: [&str; 2] = ["defaultThreadEnvMode", "idleCompaction"];

const fn siempre(_: &Value) -> bool {
    true
}

fn cierra_solos(v: &Value) -> bool {
    !v["sidebarAutoSettleAfterDays"].is_null()
}

macro_rules! filas {
    ($($clave:literal $pagina:ident $grupo:literal $campo:literal $control:expr, $si:expr,
       $titulo:literal $detalle:literal;)*) => {
        &[$(Fila {
            clave: $clave,
            pagina: Pagina::$pagina,
            grupo: $grupo,
            titulo: $titulo,
            detalle: $detalle,
            campo: $campo,
            control: $control,
            si: $si,
        }),*]
    };
}

use Control::{Modelo, Perilla, Una};
use Valor::{Nada, Numero, Texto};

pub static FILAS: &[Fila] = filas! {
    "servidor-buscar-versiones" Providers "Updates" "enableProviderUpdateChecks" Perilla, siempre,
        "Provider update checks"
        "Check installed provider CLIs for newer available versions and fetch model catalog updates. When off, new models may not appear.";
    "servidor-actualizar-agentes" Providers "Updates" "autoUpdateProviders" Perilla, siempre,
        "Automatically update provider CLIs"
        "Install newer provider CLIs when no agent is working. Needs provider update checks; pinned or manually installed CLIs are left alone.";

    "servidor-modelo" Threads "New threads" "defaultModelSelection" Modelo("Automatic"), siempre,
        "Model" "Default model for new threads. Projects can override it.";
    "servidor-modelo-reserva" Threads "New threads" "fallbackModelSelection" Modelo("None"), siempre,
        "Fallback model" "Used for new threads when the default model's provider is out of usage.";
    "servidor-permisos" Threads "New threads" "defaultRuntimeMode" Una(&[
            (Texto("full-access"), "Full access"),
            (Texto("auto"), "Auto"),
            (Texto("auto-accept-edits"), "Auto-accept edits"),
            (Texto("approval-required"), "Supervised"),
        ]), siempre,
        "Permissions" "Default permissions for new threads. Projects can override them.";
    "servidor-lugar" Threads "New threads" "defaultThreadEnvMode" Una(&[
            (Texto("local"), "Current checkout"),
            (Texto("worktree"), "New worktree"),
        ]), siempre,
        "Workspace" "Where new threads start. Projects and their t3.json can override it.";
    "servidor-cerrar-dias" Threads "Settling" "sidebarAutoSettleAfterDays" Una(&[
            (Nada, "Never"),
            (Numero(1), "After 1 day"),
            (Numero(3), "After 3 days"),
            (Numero(7), "After 7 days"),
            (Numero(14), "After 14 days"),
            (Numero(30), "After 30 days"),
        ]), siempre,
        "Auto-settle inactive threads"
        "Sidebar threads with no activity for this long settle automatically. Any new activity un-settles them.";
    "servidor-cerrar-con-pr" Threads "Settling" "sidebarAutoSettleKeepPullRequests" Perilla, cierra_solos,
        "Keep threads with a PR"
        "Inactivity does not settle threads with a pull request. Merge and close still do.";
    "servidor-cerrar-unidos" Threads "Settling" "sidebarAutoSettleOnMerge" Perilla, siempre,
        "Auto-settle merged threads"
        "Settle a thread when its pull request merges. Closed pull requests still settle automatically.";
    "servidor-seguir-limite" Threads "Usage limits" "autoResumeLimitedThreads" Perilla, siempre,
        "Resume after usage limits"
        "Automatically resume threads when their usage limits reset. You can cancel auto-resume in each thread.";
    "servidor-pausar-limite" Threads "Usage limits" "snoozeLimitedThreads" Perilla, siempre,
        "Snooze until limits reset"
        "Snooze threads until their usage limits reset. Enable auto-resume to continue the agent after the reset.";
    "servidor-parrafos" Threads "Agent" "responseStreamingMode" Una(&[
            (Texto("paragraph"), "Show finished paragraphs"),
            (Texto("turn"), "Wait for the full response"),
        ]), siempre,
        "Response streaming" "When the text of a response appears.";
    "servidor-compactar" Threads "Agent" "idleCompaction" Una(&[
            (Texto("onReturn"), "When you return"),
            (Texto("beforeCacheExpires"), "Before the cache expires (beta)"),
            (Texto("off"), "Never"),
        ]), siempre,
        "Compact idle threads"
        "When to compact an idle Claude thread over 200,000 tokens: after you return, just before its prompt cache expires, or never. Each Claude provider can override this.";

    "servidor-navegador" Browser "Agents" "enableAgentBrowserAccess" Perilla, siempre,
        "Agent browser access" "Allow agents to use the shared browser. Projects can override it.";

    "servidor-traer" SourceControl "Repository" "defaultAutoPull" Perilla, siempre,
        "Automatically pull"
        "Keeps the default branch current when the checkout has no local changes or commits. Projects can override it.";
    "servidor-unir" SourceControl "Pull requests" "pullRequestMergeMethod" Una(&[
            (Nada, "Last selected"),
            (Texto("merge"), "Merge"),
            (Texto("squash"), "Squash and merge"),
            (Texto("rebase"), "Rebase and merge"),
        ]), siempre,
        "Default merge method" "Pull requests start with this method in T3 Code.";
    "servidor-creditos" SourceControl "Pull requests" "removeAgentCreditsOnMerge" Perilla, siempre,
        "Remove agent credits when merging"
        "Remove recognized agent credit lines from merge and squash messages on hosts that support it, keeping human co-authors.";

    "servidor-desde-remoto" Worktrees "New worktrees" "newWorktreesStartFromOrigin" Perilla, siempre,
        "Start from remote"
        "Uses the latest commit of the base branch\u{2019}s tracked remote branch, even if its name differs. Uses your local branch if that remote branch is missing.";
    "servidor-submodulos" Worktrees "New worktrees" "worktreeSubmodules" Una(&[
            (Nada, "Project default"),
            (Texto("recursive"), "Recursive"),
            (Texto("top-level"), "Top level only"),
            (Texto("none"), "Skip"),
        ]), siempre,
        "Submodules"
        "How new worktrees populate git submodules. Projects and their t3.json can override it.";
    "servidor-nombre-rama" Worktrees "New worktrees" "branchNamingMode" Una(&[
            (Texto("static"), "Static prefix"),
            (Texto("semantic"), "Semantic prefix"),
            (Texto("custom"), "Custom instructions"),
        ]), siempre,
        "Worktree branch naming"
        "Choose how new worktree branches are named from your first message. The prefix and the instructions are written in T3 Code.";

    "servidor-despierta" Maintenance "Computer" "keepAwakeWhileAgentsWork" Perilla, siempre,
        "Keep awake while agents work"
        "Stop the computer from going to sleep while agents are working, and let it sleep once they finish. Closing a laptop lid still puts it to sleep.";
    "servidor-continuar" Maintenance "Computer" "continueThreadsAfterServerUpdate" Perilla, siempre,
        "Continue threads after restarts"
        "Automatically resume interrupted threads after an update, crash, or machine restart.";
};

impl Fila {
    /// Un servidor viejo no conoce todos.
    pub fn se_muestra(&self, ajustes: &Value) -> bool {
        (ajustes.get(self.campo).is_some() || CALLADOS.contains(&self.campo)) && (self.si)(ajustes)
    }

    /// Lo que está elegido, y lo que vale cuando no lo dice (`globalIdleCompaction`).
    pub fn valor(&self, ajustes: &Value) -> Value {
        let v = &ajustes[self.campo];
        if !v.is_null() {
            return v.clone();
        }
        if self.campo == "idleCompaction" {
            return match &ajustes["compactIdleThreads"] {
                Value::String(s) => s.as_str().into(),
                Value::Bool(true) => "beforeCacheExpires".into(),
                _ => "onReturn".into(),
            };
        }
        match self.control {
            Una([(primera, _), ..]) => primera.json(),
            _ => Value::Null,
        }
    }

    /// Lo que se puede elegir, con lo que dice cada uno.
    pub fn opciones(&self, config: &Config) -> Vec<(Value, String)> {
        match self.control {
            Perilla => Vec::new(),
            Una(todas) => {
                let mut todas: Vec<_> = todas.iter().map(|o| (o.0.json(), o.1.into())).collect();
                // En T3 los días se escriben.
                let actual = self.valor(&config.settings);
                if !todas.iter().any(|o: &(Value, String)| o.0 == actual) {
                    let dice = match actual.as_i64() {
                        Some(dias) => format!("After {dias} days"),
                        None => actual.as_str().unwrap_or("Custom").to_owned(),
                    };
                    todas.push((actual, dice));
                }
                todas
            }
            Modelo(ninguno) => {
                let usables = config.providers.iter().filter(|p| p.enabled && p.installed);
                let suyos = usables.flat_map(|p| {
                    let modelos = p.models.iter().filter(|m| !m.is_legacy && !m.is_missing);
                    modelos.map(|m| {
                        (
                            json!({ "instanceId": p.instance, "model": m.slug }),
                            format!("{} \u{b7} {}", p.name, m.name),
                        )
                    })
                });
                let mut todas = vec![(Value::Null, ninguno.to_owned())];
                todas.extend(suyos);
                todas
            }
        }
    }

    /// Si esa opción es la elegida. De un modelo no importan sus opciones, como el esfuerzo.
    pub fn es(&self, opcion: &Value, actual: &Value) -> bool {
        match self.control {
            Modelo(_) => ["instanceId", "model"]
                .iter()
                .all(|c| opcion[c] == actual[c]),
            _ => opcion == actual,
        }
    }

    pub fn dice(&self, actual: &Value, config: &Config) -> String {
        let todas = self.opciones(config);
        let elegida = todas.into_iter().find(|o| self.es(&o.0, actual));
        match (elegida, actual["model"].as_str()) {
            (Some(o), _) => o.1,
            // Uno que hoy no se ofrece.
            (None, Some(modelo)) => modelo.to_owned(),
            (None, None) => String::new(),
        }
    }
}

/// Lo que se eligió y el servidor todavía no confirmó.
struct Pendiente {
    valor: Value,
    /// Los ajustes de antes: con otros, manda lo que diga el servidor.
    antes: Arc<Value>,
    vuelta: u64,
    guardado: bool,
}

type Vuelta = (Arc<str>, &'static str, u64, Result<(), String>);

#[derive(Default)]
struct Ultimo {
    vuelta: AtomicU64,
    manda: Mutex<()>,
}

#[derive(Default)]
pub struct DelServidor {
    elegido: Option<Arc<str>>,
    pendientes: HashMap<(Arc<str>, &'static str), Pendiente>,
    pub falla: Option<String>,
    vueltas: u64,
    /// De cada uno, el último pedido, y quién lo está mandando.
    ultimos: HashMap<(Arc<str>, &'static str), Arc<Ultimo>>,
    buzon: Arc<Mutex<Vec<Vuelta>>>,
}

impl App {
    /// De qué servidor son los ajustes que se ven: el elegido, el del hilo abierto, o el primero.
    pub fn servidor_de_ajustes(&self) -> Option<(Arc<str>, &str)> {
        let hay = |id: &str| self.servidores.iter().find(|s| *s.0 == *id);
        let elegido = self.ajustes.servidor.elegido.as_deref().and_then(hay);
        let del_hilo = || self.activo.as_ref().and_then(|k| hay(&k.environment));
        let en_linea = || self.servidores.iter().find(|s| self.conectado(&s.0));
        let cual = elegido
            .or_else(del_hilo)
            .or_else(en_linea)
            .or(self.servidores.first())?;
        Some((cual.0.clone(), &cual.1))
    }

    pub fn elegir_servidor_de_ajustes(&mut self, id: Arc<str>) {
        self.dejar_proveedores();
        self.ajustes.servidor.elegido = Some(id);
        self.ajustes.servidor.falla = None;
        self.ajustes.lista = None;
        self.asegurar_campos();
    }

    /// Lo que está elegido, contando lo que recién se tocó.
    pub fn valor_del_servidor(&self, id: &Arc<str>, fila: &Fila, ajustes: &Value) -> Value {
        let pendiente = self
            .ajustes
            .servidor
            .pendientes
            .get(&(id.clone(), fila.campo));
        pendiente.map_or_else(|| fila.valor(ajustes), |p| p.valor.clone())
    }

    pub fn ajustar_servidor(&mut self, id: Arc<str>, campo: &'static str, valor: Value) {
        self.ajustes.lista = None;
        let (Some(enlace), Some(config)) = (self.enlaces.get(&id).cloned(), self.comp.config(&id))
        else {
            return;
        };
        let mio = &mut self.ajustes.servidor;
        mio.falla = None;
        mio.vueltas += 1;
        let vuelta = mio.vueltas;
        let pendiente = Pendiente {
            valor: valor.clone(),
            antes: config.settings.clone(),
            vuelta,
            guardado: false,
        };
        mio.pendientes.insert((id.clone(), campo), pendiente);
        let ultimo = mio.ultimos.entry((id.clone(), campo)).or_default();
        ultimo.vuelta.store(vuelta, Ordering::SeqCst);
        let ultimo = ultimo.clone();
        let (buzon, avisar) = (mio.buzon.clone(), self.avisar.clone());
        std::thread::spawn(move || {
            // De a uno, y sin los que ya se cambiaron por otro: así queda el último.
            let turno = ultimo.manda.lock().unwrap_or_else(PoisonError::into_inner);
            if ultimo.vuelta.load(Ordering::SeqCst) != vuelta {
                return;
            }
            let como = Server::new(enlace).set_setting(campo, &valor);
            drop(turno);
            let como = como.map_err(|e| e.to_string());
            let mut b = buzon.lock().unwrap_or_else(PoisonError::into_inner);
            b.push((id, campo, vuelta, como));
            drop(b);
            if let Some(avisar) = &avisar {
                avisar();
            }
        });
    }

    pub fn poll_ajustes(&mut self) -> bool {
        let buzon = self.ajustes.servidor.buzon.clone();
        let llego = std::mem::take(&mut *buzon.lock().unwrap_or_else(PoisonError::into_inner));
        let mio = &mut self.ajustes.servidor;
        if llego.is_empty() && mio.pendientes.is_empty() {
            return false;
        }
        for (id, campo, vuelta, como) in llego {
            let clave = (id, campo);
            // Se volvió a tocar: cuenta lo último.
            let Some(p) = mio
                .pendientes
                .get_mut(&clave)
                .filter(|p| p.vuelta == vuelta)
            else {
                continue;
            };
            match como {
                Ok(()) => p.guardado = true,
                Err(por) => {
                    mio.pendientes.remove(&clave);
                    mio.falla = Some(format!("Setting not saved: {por}"));
                }
            }
        }
        let comp = &self.comp;
        mio.pendientes.retain(|(id, campo), p| {
            let nuevos = comp
                .config(id)
                .filter(|c| !Arc::ptr_eq(&c.settings, &p.antes));
            let ya = nuevos.is_some_and(|c| p.guardado || c.settings[*campo] == p.valor);
            !ya
        });
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lo_que_no_dice_el_servidor() {
        let fila = |campo| FILAS.iter().find(|f| f.campo == campo).unwrap();
        let (compactar, dias) = (fila("idleCompaction"), fila("sidebarAutoSettleAfterDays"));
        let de = |v: Value| compactar.valor(&v);
        assert_eq!(de(json!({})), "onReturn");
        assert_eq!(
            de(json!({ "compactIdleThreads": true })),
            "beforeCacheExpires"
        );
        assert_eq!(
            de(json!({ "compactIdleThreads": true, "idleCompaction": "off" })),
            "off"
        );
        assert!(compactar.se_muestra(&json!({})));
        // De un servidor que no lo conoce no se muestra.
        assert!(!dias.se_muestra(&json!({})));
        let config = Config::read(&json!({ "settings": { "sidebarAutoSettleAfterDays": 5 } }));
        assert_eq!(
            dias.dice(&dias.valor(&config.settings), &config),
            "After 5 days"
        );
        let con_pr = fila("sidebarAutoSettleKeepPullRequests");
        let nunca = json!({ "sidebarAutoSettleAfterDays": null, "sidebarAutoSettleKeepPullRequests": true });
        assert!(!con_pr.se_muestra(&nunca) && dias.se_muestra(&nunca));
        assert_eq!(dias.dice(&dias.valor(&nunca), &config), "Never");
    }
}
