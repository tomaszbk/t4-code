//! Un hilo de prueba: su carpeta, su proxy, y tres copias locales que lo siguen en vivo.
//!
//! - `window`: como abriría la app. Ventana acotada, sin repetir textos, y páginas viejas a pedido.
//! - `whole`: el hilo entero, sin recortes.
//! - `saved`: arranca de una copia guardada en medio del turno y se pone al día.
//!
//! Los comandos van por una conexión directa: lo que se prueba cortando es el seguimiento.

use std::collections::{BTreeSet, HashMap};
use std::path::Path;
use std::process::Command as Process;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use t3_state::{
    Command, Effect, Link, Live, Options, Phase, Projection, Sent, Snapshot, Thread, order,
};
use t3_wire::{Client, Session, new_id};

use crate::Outcome;
use crate::compare::{as_value, compare};
use crate::proxy::Proxy;
use crate::tape::Tape;

pub const LIMIT: Duration = Duration::from_secs(35);
const WHOLE: Options = Options {
    window: false,
    dedupe: false,
    text_deltas: true,
};

pub struct Stage {
    pub name: &'static str,
    pub project: String,
    pub thread: String,
    pub session: Session,
    pub client: Client,
    pub proxy: Proxy,
    pub link: Link,
    pub tape: Tape,
    pub cuts: u32,
    window: Option<Live>,
    whole: Option<Live>,
    saved: Option<Snapshot>,
    explained: Mutex<BTreeSet<String>>,
}

/// Cada mensaje del servidor con el local del mismo id.
fn pairs<'a>(
    server: &'a Value,
    local: &'a mut Value,
) -> impl Iterator<Item = (&'a Value, &'a mut Value)> {
    let theirs = server["messages"].as_array().into_iter().flatten();
    let theirs: HashMap<_, _> = theirs.map(|m| (m["id"].to_string(), m)).collect();
    let ours = local["messages"].as_array_mut().into_iter().flatten();
    ours.filter_map(move |m| Some((*theirs.get(&m["id"].to_string())?, m)))
}

/// Lo que dio un hilo.
pub struct Report {
    pub name: &'static str,
    pub diffs: Vec<String>,
    pub notes: Vec<String>,
    pub thread: String,
    pub server: Value,
    pub tape: String,
    pub line: String,
}

pub fn is_over(run: &Value) -> bool {
    !matches!(
        run["status"].as_str(),
        Some("preparing" | "queued" | "starting" | "running" | "waiting")
    )
}

fn git(folder: &Path, args: &[&str]) -> Outcome {
    let ok = Process::new("git")
        .current_dir(folder)
        .args(["-c", "user.name=anon", "-c", "user.email=anon@example.com"])
        .args(args)
        .output()?
        .status
        .success();
    ok.then_some(()).ok_or_else(|| "git falló".into())
}

impl Stage {
    pub fn new(name: &'static str, session: &Session, root: &Path) -> Outcome<Stage> {
        let folder = root.join(name);
        std::fs::create_dir_all(&folder)?;
        std::fs::write(folder.join("hola.txt"), "hola\n")?;
        git(&folder, &["init", "-q"])?;
        git(&folder, &["add", "."])?;
        git(&folder, &["commit", "-qm", "inicio"])?;
        let project = new_id();
        session.post(
            "/api/projects/mutate",
            &json!({
                "type": "project.create", "commandId": new_id(), "projectId": project,
                "title": name, "workspaceRoot": folder,
            }),
        )?;
        let proxy = Proxy::start(session.base().trim_start_matches("http://"))?;
        let through = format!("http://127.0.0.1:{}", proxy.port);
        Ok(Stage {
            name,

            project,
            thread: new_id(),
            client: Client::connect(session)?,
            link: Link::open(Session::new(&through, session.token().to_string()))?,
            session: session.clone(),
            proxy,
            tape: Tape::default(),
            cuts: 0,
            window: None,
            whole: None,
            saved: None,
            explained: Mutex::default(),
        })
    }

    /// Crea el hilo con su primer mensaje y empieza a seguirlo.
    pub fn launch(&mut self, model: &str, text: &str, extra: Value) -> Outcome {
        self.launch_unwatched(model, text, extra)?;
        self.watch()
    }

    pub fn launch_unwatched(&mut self, model: &str, text: &str, extra: Value) -> Outcome {
        let mut payload = json!({
            "threadId": self.thread, "projectId": self.project, "title": self.name,
            "modelSelection": selection(model),
            "runtimeMode": "full-access", "interactionMode": "default",
            "workspaceStrategy": { "type": "root" },
            "initialMessage": { "text": text, "attachments": [] },
        });
        for (name, value) in extra.as_object().into_iter().flatten() {
            payload[name] = value.clone();
        }
        let effect = Effect::Thread {
            thread: self.thread.clone(),
        };
        self.accepted(Command::new("orchestration.launchThread", payload, effect))?;
        Ok(())
    }

    pub fn watch(&mut self) -> Outcome {
        let tape = self.tape.clone();
        let link = || self.link.clone();
        self.window = Some(Live::open_tapped(
            link(),
            Thread::new(self.thread.clone(), Options::default()),
            move |tap| tape.write(tap),
        )?);
        let whole = Thread::new(self.thread.clone(), WHOLE);
        self.whole = Some(Live::open(link(), whole, || {})?);
        Ok(())
    }

    /// Cierra y vuelve a abrir la copia acotada: así arranca de una ventana y no de lo que vio pasar.
    pub fn reopen(&mut self) -> Outcome {
        std::thread::sleep(Duration::from_millis(1_500));
        self.window = None;
        self.whole = None;
        self.tape = Tape::default();
        self.watch()
    }

    pub fn note(&self, note: String) {
        self.explained.lock().unwrap().insert(note);
    }

    pub fn window(&self) -> &Live {
        self.window.as_ref().expect("falta watch()")
    }

    pub fn whole(&self) -> &Live {
        self.whole.as_ref().expect("falta watch()")
    }

    fn accepted(&self, command: Command) -> Outcome<Value> {
        match command.send(&self.client) {
            Sent::Accepted(value) => Ok(value),
            Sent::Rejected(error) => Err(format!("rechazado: {error}").into()),
            Sent::Uncertain => Err("se cortó la conexión directa".into()),
        }
    }

    /// Manda un comando del protocolo sobre este hilo.
    pub fn command(&self, mut payload: Value) -> Outcome<Value> {
        if payload["threadId"].is_null() && payload["type"] != "thread.fork" {
            payload["threadId"] = self.thread.clone().into();
        }
        if matches!(
            payload["type"].as_str(),
            Some("message.dispatch" | "thread.fork")
        ) {
            payload["createdBy"] = "user".into();
            payload["creationSource"] = "web".into();
        }
        self.accepted(Command::new(
            "orchestration.dispatchCommand",
            payload,
            Effect::Unknown,
        ))
    }

    /// Un mensaje al hilo. `mode` es el `dispatchMode`.
    pub fn say(&self, text: &str, mode: Value, extra: Value) -> Outcome<String> {
        let message = new_id();
        let mut payload = json!({
            "type": "message.dispatch", "messageId": message, "text": text,
            "attachments": [], "dispatchMode": mode,
        });
        for (name, value) in extra.as_object().into_iter().flatten() {
            payload[name] = value.clone();
        }
        self.command(payload)?;
        Ok(message)
    }

    /// Espera a que el estado local cumpla algo.
    pub fn wait<R>(&self, what: &str, mut f: impl FnMut(&Projection) -> Option<R>) -> Outcome<R> {
        self.whole()
            .wait(LIMIT, |thread| thread.projection().and_then(&mut f))
            .ok_or_else(|| format!("no pasó a tiempo: {what}").into())
    }

    /// Espera a que haya `runs` turnos y todos hayan terminado.
    pub fn idle(&self, runs: usize) -> Outcome {
        self.wait(&format!("{runs} turnos terminados"), |p| {
            (p.runs.len() >= runs && p.runs.iter().all(|r| is_over(r))).then_some(())
        })
    }

    pub fn running(&self) -> Outcome<String> {
        self.wait("un turno en marcha", |p| {
            let run = p.runs.iter().rev().find(|r| r["status"] == "running")?;
            // Con el turno ya entregado al agente: antes no se lo puede redirigir.
            p.provider_turns.iter().find(|t| t["status"] == "running")?;
            Some(run["id"].as_str()?.to_string())
        })
    }

    /// Espera una aprobación o pregunta pendiente.
    pub fn request(&self) -> Outcome<Value> {
        self.wait("un pedido pendiente", |p| {
            let found = p.runtime_requests.iter().find(|r| r["status"] == "pending");
            found.map(|r| Value::clone(r))
        })
    }

    /// Espera `n` cambios más que ahora, de cualquier clase, ya aplicados.
    pub fn moving(&self, n: u32) -> Outcome {
        let changes = |t: &Thread| t.counters().text_deltas + t.counters().events;
        let from = self.window().read(changes);
        self.window()
            .wait(LIMIT, |t| {
                (t.phase() == Phase::Live && changes(t) >= from + n).then_some(())
            })
            .ok_or_else(|| "el hilo se quedó quieto".into())
    }

    /// Espera a que el texto en vivo vaya por la mitad: `n` fragmentos más que ahora.
    pub fn streaming(&self, n: u32) -> Outcome {
        let from = self.window().read(|t| t.counters().text_deltas);
        self.window()
            .wait(LIMIT, |t| {
                (t.phase() == Phase::Live && t.counters().text_deltas >= from + n).then_some(())
            })
            .ok_or_else(|| "no llegó texto en vivo".into())
    }

    /// Guarda una copia, como haría la app al cerrarse, para retomar de ahí al final.
    pub fn save(&mut self) {
        let copy = self.whole().read(Thread::save);
        // Ida y vuelta por el disco: lo que se retoma es lo que se leyó.
        self.saved = copy.map(|s| {
            let text = serde_json::to_string(&s).expect("se puede escribir");
            serde_json::from_str(&text).expect("se puede leer")
        });
    }

    pub fn cut(&mut self) {
        self.save();
        assert!(self.proxy.cut() > 0, "no había nada que cortar");
        self.cuts += 1;
    }

    pub fn freeze(&mut self) {
        self.save();
        assert!(self.proxy.freeze() > 0, "no había nada que congelar");
        self.cuts += 1;
    }

    fn server(&self) -> Outcome<Value> {
        // Sin el proxy, y el hilo entero: `getThreadProjection` devuelve solo una ventana.
        let path = format!("/api/orchestration/threads/{}", self.thread);
        Ok(t3_wire::json::parse(self.session.get(&path)?.get())?)
    }

    /// Compara una copia local contra el servidor cuando los dos están en la misma secuencia.
    /// Devuelve las diferencias y el estado del servidor.
    fn against_server(&self, live: &Live) -> Outcome<(Vec<String>, Value)> {
        let until = Instant::now() + Duration::from_secs(20);
        loop {
            let snapshot = self.server()?;
            let sequence = snapshot["snapshotSequence"].as_u64().unwrap_or(0);
            // Darle tiempo a llegar. Si se pasó, el hilo sigue cambiando: volver a pedir.
            let local = live.wait(Duration::from_secs(3), |t| {
                (t.phase() == Phase::Live && t.sequence() >= sequence)
                    .then(|| (t.sequence(), t.projection().map(ordered)))
            });
            match local {
                Some((at, Some(local))) if at == sequence => {
                    let mut server = snapshot["projection"].clone();
                    let mut local = local;
                    self.set_children_aside(&mut server, &mut local)?;
                    let mut notes = Vec::new();
                    Self::explained(&server, &mut local, &mut notes);
                    for note in notes {
                        self.note(note);
                    }
                    return Ok((compare(&server, &local), snapshot["projection"].clone()));
                }
                _ if Instant::now() < until => {}
                _ => {
                    let at =
                        live.read(|t| (t.phase(), t.sequence(), t.error().map(str::to_string)));
                    return Err(
                        format!("nunca coincidió la secuencia: {sequence}, acá {at:?}").into(),
                    );
                }
            }
        }
    }

    /// Las dos diferencias que ningún cliente puede evitar, porque el servidor no manda el dato.
    /// Se quitan solo si tienen exactamente la causa explicada, y se cuentan.
    fn explained(server: &Value, local: &mut Value, notes: &mut Vec<String>) {
        // `undefined` viaja como `null` en los eventos del WebSocket, y como campo ausente por HTTP.
        // Pasa al fijar un hilo: `Orchestrator.ts` escribe `lastSnoozeWakeAt: thread.lastSnoozeWakeAt`.
        if server["thread"].get("lastSnoozeWakeAt").is_none()
            && local["thread"].get("lastSnoozeWakeAt") == Some(&Value::Null)
            && let Some(thread) = local["thread"].as_object_mut()
        {
            thread.remove("lastSnoozeWakeAt");
            notes.push("lastSnoozeWakeAt: null por evento, ausente por HTTP".into());
        }
        // Un mensaje viejo no viene ni en la ventana ni en la página: se rearma con su ítem, como hace
        // `threadHistoryMerge.ts`, y le queda la hora del ítem y no la del mensaje.
        let mut rebuilt = 0;
        for (theirs, ours) in pairs(server, local) {
            let item = server["turnItems"].as_array().and_then(|all| {
                all.iter()
                    .find(|i| i["messageId"] == theirs["id"] && i["type"] == "user_message")
            });
            let Some(item) = item else { continue };
            if ours["createdAt"] != theirs["createdAt"] && ours["createdAt"] == item["startedAt"] {
                ours["createdAt"] = theirs["createdAt"].clone();
                if ours["updatedAt"] == item["updatedAt"] {
                    ours["updatedAt"] = theirs["updatedAt"].clone();
                }
                rebuilt += 1;
            }
        }
        if rebuilt > 0 {
            notes.push(format!("{rebuilt} mensajes viejos con la hora de su ítem"));
        }
    }

    /// Las sesiones de proveedor de los subagentes no se comparan acá.
    ///
    /// El servidor las suma al hilo padre cuando lo lee entero (`readProjection`, la consulta de
    /// `provider_threads` por `subagents.provider_thread_id`), pero son del hilo hijo: sus cambios
    /// viajan solo por la suscripción del hijo, y un cliente que siguió al padre no puede tenerlas.
    /// Se comprueba que cada una sea exactamente la que da el hijo; si no, es una diferencia.
    fn set_children_aside(&self, server: &mut Value, local: &mut Value) -> Outcome {
        let foreign = |r: &Value| {
            r["appThreadId"]
                .as_str()
                .is_some_and(|owner| owner != self.thread)
        };
        let Some(all) = server["providerThreads"].as_array_mut() else {
            return Ok(());
        };
        let mut rest = Vec::new();
        for record in std::mem::take(all) {
            if !foreign(&record) {
                rest.push(record);
                continue;
            }
            let owner = record["appThreadId"].as_str().unwrap_or("");
            let path = format!("/api/orchestration/threads/{owner}");
            let child: Value = t3_wire::json::parse(self.session.get(&path)?.get())?;
            let own = child["projection"]["providerThreads"].as_array();
            if !own.is_some_and(|own| own.contains(&record)) {
                return Err(format!("{owner} no tiene la sesión que muestra el padre").into());
            }
            self.note("las sesiones de los subagentes están en sus propios hilos, iguales".into());
        }
        *all = rest;
        if let Some(all) = local["providerThreads"].as_array_mut() {
            all.retain(|r| !foreign(r));
        }
        Ok(())
    }

    pub fn finish(mut self) -> Outcome<Report> {
        // Los últimos eventos (checkpoint, título) llegan después del final del turno.
        std::thread::sleep(Duration::from_millis(1_500));
        let mut diffs = Vec::new();
        let mut notes = Vec::new();
        let tag = |from: &str, found: Vec<String>| -> Vec<String> {
            found.into_iter().map(|d| format!("{from} {d}")).collect()
        };

        let (found, _) = self.against_server(self.whole())?;
        diffs.extend(tag("entero", found));

        let partial = self.window().read(|t| t.history().is_partial());
        let mut pages = 0;
        while self.window().load_older()? {
            pages += 1;
        }
        let (found, server) = self.against_server(self.window())?;
        if partial {
            // Una ventana no trae los registros internos de los turnos viejos: el servidor no los manda
            // ni en la ventana ni en las páginas. Las filas, los ítems y los mensajes sí tienen que estar.
            let rows = |d: &String| {
                [".visibleTurnItems", ".turnItems", ".messages"]
                    .iter()
                    .any(|list| d.starts_with(list))
            };
            let (rows, rest): (Vec<_>, Vec<_>) = found.into_iter().partition(rows);
            diffs.extend(tag("ventana", rows));
            if !rest.is_empty() {
                notes.push(format!(
                    "{} registros viejos fuera de la ventana",
                    rest.len()
                ));
            }
        } else {
            diffs.extend(tag("ventana", found));
        }

        if let Some(saved) = self.saved.take() {
            let from = saved.snapshot_sequence;
            let thread = Thread::from_saved(self.thread.clone(), WHOLE, saved);
            let live = Live::open(self.link.clone(), thread, || {})?;
            let (found, _) = self.against_server(&live)?;
            diffs.extend(tag("guardado", found));
            let c = live.read(Thread::counters);
            notes.push(format!(
                "copia guardada en {from}: {} eventos, {} estados iniciales",
                c.events, c.snapshots
            ));
        }

        let c = self.window().read(Thread::counters);
        let count = |list: &str| server[list].as_array().map_or(0, Vec::len);
        let line = format!(
            "{} turnos · {} filas · {} eventos · {} fragmentos · {} cortes · {} conexiones · {} resincronizaciones · {pages} páginas",
            count("runs"),
            count("visibleTurnItems"),
            c.events,
            c.text_deltas,
            self.cuts,
            self.link.connections(),
            c.resyncs,
        );
        notes.extend(std::mem::take(&mut *self.explained.lock().unwrap()));
        self.window = None;
        self.whole = None;
        self.link.close();
        Ok(Report {
            name: self.name,
            diffs,
            notes,
            thread: self.thread.clone(),
            server,
            tape: self.tape.text(),
            line,
        })
    }
}

/// Con las listas en el orden del servidor, que es el único paso previo a comparar.
fn ordered(projection: &Projection) -> Value {
    let mut projection = projection.clone();
    order::like_server(&mut projection);
    as_value(&projection)
}

pub fn selection(model: &str) -> Value {
    let (instance, model) = model.split_once('/').expect("proveedor/modelo");
    json!({ "instanceId": instance, "model": model })
}
