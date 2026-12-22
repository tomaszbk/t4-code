//! Un servidor de prueba: lo que se le pide, y una grabación aparte de lo que manda.

use std::path::Path;
use std::process::{Command as Process, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use t3_state::shell::settled::{self, Cut, Page, Pages};
use t3_state::shell::{record::Strings, time};
use t3_state::{Link, Server};
use t3_wire::{Client, Session, new_id};

use crate::proxy::Proxy;
use crate::{Outcome, now};

pub const SHELL: &str =
    "/api/orchestration/shell?omitIdleSubagents=1&omitOlderSettled=1&compactShell=1&compactIds=1";

/// Lo que pasó, en orden, con la forma que lee `tools/oracle`.
#[derive(Default)]
pub struct Tape {
    pub steps: Vec<Value>,
    pub last: Option<Instant>,
}

impl Tape {
    pub fn push(&mut self, ops: Vec<Value>) {
        // Dos servidores escriben a la vez: la hora no puede ir para atrás.
        let before = self.steps.last().and_then(|step| step["at"].as_i64());
        let at = now().max(before.unwrap_or(0));
        self.steps.push(json!({ "at": at, "ops": ops }));
        self.last = Some(Instant::now());
    }
}

pub struct Site {
    pub at: usize,
    pub port: u16,
    pub id: Arc<str>,
    pub session: Session,
    pub client: Client,
    pub proxy: Proxy,
    pub project: String,
    pages: Pages,
}

impl Site {
    pub fn new(at: usize, port: u16) -> Outcome<Site> {
        let base = format!("http://127.0.0.1:{port}");
        let token = std::fs::read_to_string(format!(".local/token-{port}"))?;
        let session = Session::new(&base, token.trim().to_string());
        let id = t3_wire::auth::discover(&base)?.environment_id;
        let folder = std::path::absolute(format!(".local/lista/{port}"))?;
        std::fs::create_dir_all(&folder)?;
        let project = new_id();
        let input = json!({
            "type": "project.create", "commandId": new_id(), "projectId": project,
            "title": format!("Proyecto {port}"), "workspaceRoot": folder,
        });
        // Un proyecto por carpeta: si ya está de una corrida anterior, se usa ese.
        let project = match session.post("/api/projects/mutate", &input) {
            Ok(_) => project,
            Err(error) => {
                let shell: Value =
                    t3_wire::json::parse(session.get("/api/orchestration/shell")?.get())?;
                let mut projects = shell["projects"].as_array().into_iter().flatten();
                let known = projects.find(|p| p["workspaceRoot"] == json!(folder));
                known.ok_or(error)?["id"].as_str().unwrap_or("").to_string()
            }
        };
        Ok(Site {
            at,
            port,
            id: id.into(),
            client: Client::connect(&session)?,
            proxy: Proxy::start(&format!("127.0.0.1:{port}"))?,
            session,
            project,
            pages: Pages::default(),
        })
    }

    /// Como lo ve la app: por el proxy, para poder romperle la red.
    pub fn server(&self) -> Outcome<Server> {
        let base = format!("http://127.0.0.1:{}", self.proxy.port);
        Ok(Server {
            id: self.id.clone(),
            name: format!("Servidor {}", self.port),
            link: Link::open(Session::new(&base, self.session.token().to_string()))?,
        })
    }

    pub fn direct(&self) -> Outcome<Server> {
        Ok(Server {
            id: self.id.clone(),
            name: format!("Servidor {}", self.port),
            link: Link::open(self.session.clone())?,
        })
    }

    pub fn command(&self, mut payload: Value) -> Outcome {
        payload["commandId"] = new_id().into();
        self.client
            .call("orchestration.dispatchCommand", &payload)?;
        Ok(())
    }

    /// Le hace algo a un hilo.
    pub fn act(&self, thread: &str, kind: &str, extra: Value) -> Outcome {
        let mut payload = extra;
        payload["type"] = kind.into();
        payload["threadId"] = thread.into();
        self.command(payload)
    }

    /// Un hilo sin turnos.
    pub fn create(&self, id: &str, title: &str) -> Outcome {
        self.command(json!({
            "type": "thread.create", "createdBy": "user", "creationSource": "web", "threadId": id,
            "projectId": self.project, "title": title, "runtimeMode": "full-access",
            "modelSelection": { "instanceId": "guion", "model": "guion" },
            "interactionMode": "default", "branch": null, "worktreePath": null,
        }))
    }

    /// Un hilo cuyo agente sigue los pasos dados.
    pub fn launch(&self, title: &str, steps: &str, mode: &str) -> Outcome<String> {
        let thread = new_id();
        let input = json!({
            "commandId": new_id(), "threadId": thread, "projectId": self.project, "title": title,
            "modelSelection": { "instanceId": "guion", "model": "guion" }, "runtimeMode": mode,
            "interactionMode": "default", "workspaceStrategy": { "type": "root" },
            "initialMessage": { "messageId": new_id(), "text": format!("guion\n{steps}\nfin"), "attachments": [] },
        });
        self.client.call("orchestration.launchThread", &input)?;
        Ok(thread)
    }

    pub fn shell(&self) -> Outcome<Value> {
        Ok(t3_wire::json::parse(self.session.get(SHELL)?.get())?)
    }

    /// Graba el estado inicial y todo lo que venga después, por una conexión aparte.
    pub fn record(&mut self, tape: &Arc<Mutex<Tape>>) -> Outcome {
        let server = self.at;
        let config = self.client.subscribe("subscribeServerConfig", &json!({}));
        let config: Value = t3_wire::json::parse(config.next().ok_or("sin ajustes")??.get())?;
        let body = self.shell()?;
        let cut = Cut::read(&body["olderSettled"], &Strings::read(body.get("ids")));
        self.pages = cut.as_ref().map_or_else(Pages::default, Pages::below);
        let input = json!({
            "afterSequence": body["snapshotSequence"], "requestCompletionMarker": true,
            "compactShell": true, "compactIds": true, "acceptShellDeltas": true,
            "omitIdleSubagents": true, "omitOlderSettled": true,
        });
        tape.lock().unwrap().push(vec![
            json!({ "do": "phase", "server": server, "phase": "connected" }),
            json!({ "do": "config", "server": server, "event": slim(&config) }),
            json!({ "do": "snapshot", "server": server, "body": body }),
        ]);
        let (client, tape) = (self.client.clone(), tape.clone());
        std::thread::spawn(move || {
            let items = client.subscribe("orchestration.subscribeShell", &input);
            while let Some(Ok(item)) = items.next() {
                let Ok(item) = t3_wire::json::parse::<Value>(item.get()) else {
                    return;
                };
                if item.get("resolvedRepositoryIdentityRoots").is_none() {
                    let op = json!({ "do": "items", "server": server, "items": [item] });
                    tape.lock().unwrap().push(vec![op]);
                }
            }
        });
        Ok(())
    }

    /// Pide otra página de Settled, igual que el cliente oficial. `None` si no hay más.
    pub fn page(&mut self) -> Outcome<Option<(Value, usize)>> {
        let Some(input) = self.pages.request() else {
            return Ok(None);
        };
        let body = self.client.call(settled::METHOD, &input)?;
        let body: Value = t3_wire::json::parse(body.get())?;
        let page = Page::read(&body).ok_or("página ilegible")?;
        let rows = page.threads.len();
        self.pages.add(page);
        Ok(Some((
            json!({ "do": "page", "server": self.at, "body": body }),
            rows,
        )))
    }

    /// Los totales de Settled que da el servidor ahora.
    pub fn counts(&self, cut: &Cut) -> Outcome<Value> {
        let input = json!({ "before": { "settledAt": time::iso(cut.before) }, "limit": 0 });
        let body = self.client.call(settled::METHOD, &input)?;
        let body: Value = t3_wire::json::parse(body.get())?;
        Ok(json!({ "do": "counts", "server": self.at, "body": body }))
    }

    fn pid_file(&self) -> String {
        format!(".local/server-{}.pid", self.port)
    }

    /// Apaga el servidor que levantó esta prueba, por su PID.
    pub fn stop(&self) -> Outcome {
        let pid = std::fs::read_to_string(self.pid_file())?;
        let kill = |signal: &str| {
            let done = Process::new("kill")
                .args([signal, pid.trim()])
                .stderr(Stdio::null())
                .status();
            done.is_ok_and(|status| status.success())
        };
        kill("-TERM");
        let since = Instant::now();
        while kill("-0") {
            if since.elapsed() > Duration::from_secs(15) {
                return Err("el servidor no se apagó".into());
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        Ok(())
    }

    pub fn start(&self) -> Outcome {
        let log = std::fs::File::options()
            .append(true)
            .create(true)
            .open(format!(".local/server-{}.log", self.port))?;
        let child = Process::new("tools/test-server/t3-test.sh")
            .arg("serve")
            .env("T4_TEST_PORT", self.port.to_string())
            .env(
                "T4_TEST_BASE",
                std::path::absolute(format!(".local/t3-{}", self.port))?,
            )
            .stdin(Stdio::null())
            .stdout(log.try_clone()?)
            .stderr(log)
            .spawn()?;
        std::fs::write(self.pid_file(), child.id().to_string())?;
        Ok(())
    }
}

/// Solo los ajustes que mira la lista: los demás tienen rutas de este equipo.
fn slim(event: &Value) -> Value {
    let config = &event["config"];
    let settings = &config["settings"];
    let providers = config["providers"].as_array().into_iter().flatten();
    json!({ "type": "snapshot", "config": {
        "settings": {
            "threadGroupsEnabled": settings["threadGroupsEnabled"],
            "hideTaggedThreads": settings["hideTaggedThreads"],
            "hiddenThreadTags": settings["hiddenThreadTags"],
        },
        "providers": providers
            .map(|p| json!({ "instanceId": p["instanceId"], "driver": p["driver"] }))
            .collect::<Vec<_>>(),
    }})
}

/// Quita de la grabación lo que identifica a este equipo.
pub fn clean(tape: &str) -> Outcome<String> {
    let here = std::path::absolute(Path::new("."))?;
    let home = std::env::var("HOME")?;
    Ok(tape
        .replace(&*here.to_string_lossy(), "/prueba")
        .replace(&home, "/casa"))
}
