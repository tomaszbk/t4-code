//! Un grupo de pruebas: su conexión, su carpeta, y cómo anotar lo comprobado.

use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde_json::Value;
use t3_actions::{Config, Failure, Message, NewThread, Selection, Server};
use t3_state::record::{id, str_of};
use t3_state::{Link, Projection};
use t3_wire::Session;

pub type Outcome<T = ()> = Result<T, Box<dyn std::error::Error + Send + Sync>>;
pub const LIMIT: Duration = Duration::from_secs(20);

pub struct Stage {
    pub name: &'static str,
    pub server: Server,
    pub config: Config,
    /// La fila del proyecto de este grupo.
    pub project: Value,
    pub root: String,
    pub failed: usize,
}

pub fn port(which: &str, fallback: &str) -> String {
    std::env::var(which).unwrap_or_else(|_| fallback.into())
}

pub fn session(port: &str) -> Outcome<Session> {
    let token = std::fs::read_to_string(format!(".local/token-{port}"))?;
    Ok(Session::new(
        &format!("http://127.0.0.1:{port}"),
        token.trim().into(),
    ))
}

pub fn connect(session: Session) -> Outcome<Server> {
    Ok(Server::new(Link::open(session)?).with_patience(Duration::from_secs(10)))
}

pub fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_millis() as i64)
}

pub fn wait_for<T>(what: &str, mut find: impl FnMut() -> Outcome<Option<T>>) -> Outcome<T> {
    let until = Instant::now() + LIMIT;
    while Instant::now() < until {
        if let Some(found) = find()? {
            return Ok(found);
        }
        std::thread::sleep(Duration::from_millis(80));
    }
    Err(format!("no pasó: {what}").into())
}

/// El agente con guion y su prompt.
pub fn script(steps: &[&str]) -> String {
    format!("guion\n{}\nfin", steps.join("\n"))
}

impl Stage {
    pub fn new(name: &'static str) -> Outcome<Stage> {
        let server = connect(session(&port("T4_A", "3907"))?)?;
        let config = server.config()?;
        let root = std::env::current_dir()?
            .join(".local/en-vivo")
            .join(t3_wire::new_id())
            .to_string_lossy()
            .into_owned();
        let made = server.add_project(&root, true)?;
        let shell = server.shell()?;
        let project = shell["projects"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|one| id(one) == made.id)
            .cloned()
            .ok_or("el proyecto no está en la lista")?;
        Ok(Stage {
            name,
            server,
            config,
            project,
            root,
            failed: 0,
        })
    }

    pub fn check(&mut self, what: &str, ok: bool) {
        if ok {
            println!("ok    {}: {what}", self.name);
        } else {
            self.fail(what);
        }
    }

    pub fn fail(&mut self, what: &str) {
        println!("FALLA {}: {what}", self.name);
        self.failed += 1;
    }

    /// Que el servidor, o una regla nuestra, haya dicho que no.
    pub fn refused<T: std::fmt::Debug>(&mut self, what: &str, got: Result<T, Failure>) {
        match got {
            Err(why @ (Failure::Refused(_) | Failure::NotAllowed(_))) => {
                println!("ok    {}: {what} — «{why}»", self.name);
            }
            other => self.fail(&format!("{what}: se esperaba un no, y dio {other:?}")),
        }
    }

    pub fn new_thread(&self) -> Outcome<NewThread> {
        let guion = Selection::new("guion", "guion");
        Ok(self
            .server
            .new_thread(&self.config, &self.project, Some(&guion), now())?)
    }

    /// Un hilo que hace esos pasos.
    pub fn thread(&self, steps: &[&str]) -> Outcome<String> {
        let mut new = self.new_thread()?;
        new.selection = Selection::new("guion", "guion");
        self.server
            .launch(&new, Some(&Message::new(script(steps))))?;
        Ok(new.id)
    }

    pub fn wait(
        &self,
        what: &str,
        thread: &str,
        ok: impl Fn(&Projection) -> bool,
    ) -> Outcome<Projection> {
        wait_for(what, || {
            Ok(match self.server.thread(thread) {
                Ok(found) if ok(&found) => Some(found),
                Ok(_) => None,
                Err(Failure::Refused(why)) if why.status == Some(404) => None,
                Err(error) => return Err(error.into()),
            })
        })
    }

    /// Todos los turnos terminaron.
    pub fn idle(&self, thread: &str) -> Outcome<Projection> {
        self.wait("terminar el turno", thread, |p| {
            !p.runs.is_empty()
                && p.runs.iter().all(|run| {
                    matches!(
                        str_of(run, "status"),
                        "completed" | "failed" | "interrupted" | "cancelled"
                    )
                })
        })
    }

    pub fn running(&self, thread: &str) -> Outcome<Projection> {
        self.wait("empezar el turno", thread, |p| {
            p.runs.iter().any(|run| str_of(run, "status") == "running")
                && p.provider_turns
                    .iter()
                    .any(|turn| str_of(turn, "status") == "running")
        })
    }
}

/// Los textos que mandó el usuario.
pub fn said(p: &Projection) -> Vec<&str> {
    p.messages
        .iter()
        .filter(|one| str_of(one, "role") == "user")
        .map(|one| str_of(one, "text"))
        .collect()
}

/// Lo que contestó el agente, junto.
pub fn heard(p: &Projection) -> String {
    p.messages
        .iter()
        .filter(|one| str_of(one, "role") == "assistant")
        .map(|one| str_of(one, "text"))
        .collect::<Vec<_>>()
        .join("\n")
}
