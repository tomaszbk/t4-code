//! Un servidor al que se le piden cosas, y la regla para mandar un comando una sola vez.
//!
//! ```text
//!   mandar ──► aceptado / rechazado
//!      │
//!      └─(se cortó)─► esperar la conexión ─► consultar ─► ya estaba hecho
//!              ▲                                │
//!              └────(se cortó otra vez)─────────┴─► no está, o no se puede saber:
//!                                                   mandar EL MISMO commandId
//! ```
//!
//! Repetir el mismo `commandId` no lo ejecuta dos veces: el servidor guarda un recibo por comando y
//! devuelve el resultado anterior. La consulta evita depender solo de eso.

use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use t3_state::{Check, Command, Effect, Link, LinkState, Projection, Sent};
use t3_wire::{Client, Error, Session};

use crate::failure::Failure;

pub(crate) const DISPATCH: &str = "orchestration.dispatchCommand";
pub(crate) const LAUNCH: &str = "orchestration.launchThread";
const PATIENCE: Duration = Duration::from_secs(20);
/// Cada cuánto se insiste con conectar mientras algo espera.
const RETRY: Duration = Duration::from_secs(2);
/// Cortes seguidos que se toleran antes de devolver [`Failure::Uncertain`].
const TRIES: u32 = 4;

/// Las acciones sobre un servidor. Se clona barato. **Todo bloquea**: llamarlo fuera del hilo de la
/// interfaz.
#[derive(Clone)]
pub struct Server {
    link: Link,
    patience: Duration,
}

/// Cómo se ve en el servidor que un comando quedó hecho.
type Seen = Arc<dyn Fn(&Value) -> bool + Send + Sync>;

#[derive(Clone)]
enum Proof {
    /// La trae el propio comando.
    Command,
    /// Mirando la proyección entera del hilo.
    Thread { thread: String, seen: Seen },
    /// Existe el proyecto.
    Project { id: String },
}

/// Un comando que quedó en duda, listo para terminarlo. No muestra lo que lleva adentro.
#[derive(Clone)]
pub struct Pending(Box<Doubt>);

#[derive(Clone)]
struct Doubt {
    command: Command,
    proof: Proof,
}

impl std::fmt::Debug for Pending {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Pending({})", self.0.command.id())
    }
}

impl Pending {
    pub fn id(&self) -> &str {
        self.0.command.id()
    }

    pub(crate) fn payload(&self) -> &Value {
        self.0.command.payload()
    }

    pub(crate) fn new(method: &str, payload: Value, effect: Effect) -> Pending {
        Pending(Box::new(Doubt {
            command: Command::new(method, payload, effect),
            proof: Proof::Command,
        }))
    }

    /// Un comando sobre un hilo, que se da por hecho cuando `seen` lo ve en la proyección.
    pub(crate) fn on_thread(
        thread: &str,
        mut payload: Value,
        seen: impl Fn(&Value) -> bool + Send + Sync + 'static,
    ) -> Pending {
        payload["threadId"] = thread.into();
        Pending(Box::new(Doubt {
            command: Command::new(DISPATCH, payload, Effect::Unknown),
            proof: Proof::Thread {
                thread: thread.into(),
                seen: Arc::new(seen),
            },
        }))
    }

    pub(crate) fn project(payload: Value, id: &str) -> Pending {
        Pending(Box::new(Doubt {
            command: Command::new("projects.mutate", payload, Effect::Unknown),
            proof: Proof::Project { id: id.into() },
        }))
    }

    fn check(&self, session: &Session) -> Result<Check, Error> {
        match &self.0.proof {
            Proof::Command => self.0.command.check(session),
            Proof::Thread { thread, seen } => {
                let body = match session.get(&t3_wire::auth::thread_path(thread)) {
                    Ok(body) => body,
                    Err(Error::Http { status: 404, .. }) => return Ok(Check::Missing),
                    Err(error) => return Err(error),
                };
                let snapshot: Value = t3_wire::json::parse(body.get())?;
                Ok(found(seen(&snapshot["projection"])))
            }
            Proof::Project { id } => {
                let body: Value = t3_wire::json::parse(session.get("/api/projects")?.get())?;
                let all = body["projects"].as_array();
                Ok(found(all.is_some_and(|all| {
                    all.iter().any(|one| one["id"] == id.as_str())
                })))
            }
        }
    }
}

fn found(yes: bool) -> Check {
    if yes { Check::Done } else { Check::Missing }
}

/// Un comando que el servidor aceptó.
#[derive(Debug, Clone, PartialEq)]
pub struct Receipt {
    /// La respuesta. `Null` si se perdió en un corte y se comprobó por otro lado.
    pub value: Value,
    /// Hubo un corte en el medio.
    pub recovered: bool,
}

impl Server {
    pub fn new(link: Link) -> Server {
        Server {
            link,
            patience: PATIENCE,
        }
    }

    /// Cuánto esperar la conexión antes de darse por vencido. Por defecto, 20 s.
    pub fn with_patience(mut self, patience: Duration) -> Server {
        self.patience = patience;
        self
    }

    pub fn link(&self) -> &Link {
        &self.link
    }

    /// Si esta sesión puede hacer algo o solo mirar. `sessionGrantsScope` de
    /// `packages/contracts/src/auth.ts` (T3 Code, MIT): los permisos finos, si vienen, reemplazan a los
    /// de la sesión.
    pub fn can_operate(&self) -> Result<bool, Failure> {
        self.grants("orchestration:operate")
    }

    pub(crate) fn grants(&self, scope: &str) -> Result<bool, Failure> {
        Ok(granted(&self.get("/api/auth/session")?, scope))
    }

    fn client(&self) -> Result<Client, Failure> {
        let until = Instant::now() + self.patience;
        let mut wait = Duration::ZERO;
        loop {
            if let Some(client) = self.link.client_within(wait) {
                return Ok(client);
            }
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() || matches!(self.link.state(), LinkState::Closed) {
                return Err(Failure::Offline);
            }
            // Alguien está esperando: no tiene sentido aguardar la pausa entre intentos, que crece con
            // cada caída seguida.
            if matches!(self.link.state(), LinkState::Waiting { .. }) {
                self.link.retry();
            }
            wait = left.min(RETRY);
        }
    }

    /// Espera a que vuelva la conexión.
    pub(crate) fn wait_online(&self) -> Result<(), Failure> {
        self.client().map(|_| ())
    }

    /// Para lo que no puede fallar por usar una conexión HTTP guardada que murió en el último corte.
    fn fresh(&self) -> Session {
        let session = self.link.session();
        Session::new(session.base(), session.token().into())
    }

    pub(crate) fn run(&self, pending: Pending) -> Result<Receipt, Failure> {
        self.complete(pending, false)
    }

    /// Termina un comando que quedó en duda: consulta, y solo si no está hecho lo vuelve a mandar igual.
    pub fn finish(&self, pending: Pending) -> Result<Receipt, Failure> {
        self.complete(pending, true)
    }

    fn complete(&self, pending: Pending, mut doubtful: bool) -> Result<Receipt, Failure> {
        for _ in 0..TRIES {
            let client = match self.client() {
                Ok(client) => client,
                Err(_) if doubtful => break,
                Err(offline) => return Err(offline),
            };
            if doubtful {
                match pending.check(&self.fresh()) {
                    Ok(Check::Done) => {
                        return Ok(Receipt {
                            value: Value::Null,
                            recovered: true,
                        });
                    }
                    Ok(Check::Missing | Check::Unknown) => {}
                    // Sin poder consultar, no se repite.
                    Err(_) => {
                        std::thread::sleep(Duration::from_millis(300));
                        continue;
                    }
                }
            }
            match pending.0.command.send(&client) {
                Sent::Accepted(value) => {
                    return Ok(Receipt {
                        value,
                        recovered: doubtful,
                    });
                }
                Sent::Rejected(error) => return Err(Failure::from_error(error)),
                Sent::Uncertain => doubtful = true,
            }
        }
        Err(Failure::Uncertain(pending))
    }

    /// Una lectura: si se corta, se repite.
    pub(crate) fn read(&self, method: &str, payload: &Value) -> Result<Value, Failure> {
        for _ in 0..TRIES {
            match self.client()?.call(method, payload) {
                Ok(body) => return t3_wire::json::parse(body.get()).map_err(Failure::Wire),
                Err(Error::Disconnected | Error::Transport(_)) => {}
                Err(error) => return Err(Failure::from_error(error)),
            }
        }
        Err(Failure::Offline)
    }

    /// Algo que cambia el servidor y no lleva `commandId`: se manda una vez y nunca se repite solo.
    pub(crate) fn once(&self, method: &str, payload: &Value) -> Result<Value, Failure> {
        match self.client()?.call(method, payload) {
            Ok(body) => t3_wire::json::parse(body.get()).map_err(Failure::Wire),
            Err(Error::Disconnected | Error::Transport(_)) => Err(Failure::Cut),
            Err(error) => Err(Failure::from_error(error)),
        }
    }

    /// GET por HTTP. Como toda lectura, si se corta se repite.
    pub(crate) fn get(&self, path: &str) -> Result<Value, Failure> {
        let mut tries = 1;
        let mut session = self.link.session();
        loop {
            match session.get(path) {
                Ok(body) => return t3_wire::json::parse(body.get()).map_err(Failure::Wire),
                Err(Error::Disconnected | Error::Transport(_)) if tries < TRIES => {
                    tries += 1;
                    session = self.fresh();
                    std::thread::sleep(Duration::from_millis(300));
                    self.wait_online()?;
                }
                Err(Error::Disconnected | Error::Transport(_)) => return Err(Failure::Offline),
                Err(error) => return Err(Failure::from_error(error)),
            }
        }
    }

    /// POST por HTTP que cambia algo: una sola vez.
    pub(crate) fn post(&self, path: &str, body: &Value) -> Result<Value, Failure> {
        self.fresh().post(path, body).map_err(|error| match error {
            Error::Disconnected | Error::Transport(_) => Failure::Cut,
            error => Failure::from_error(error),
        })
    }

    /// El hilo entero, leído ahora. Para reglas sueltas; un hilo abierto ya lo tiene en `Live`.
    pub fn thread(&self, id: &str) -> Result<Projection, Failure> {
        let mut snapshot = self.get(&t3_wire::auth::thread_path(id))?;
        serde_json::from_value(snapshot["projection"].take())
            .map_err(|error| Failure::Wire(error.into()))
    }

    /// Proyectos e hilos de la lista, tal como los manda el servidor.
    pub fn shell(&self) -> Result<Value, Failure> {
        self.get("/api/orchestration/shell")
    }

    /// Un comando sobre un hilo.
    pub(crate) fn on_thread(
        &self,
        thread: &str,
        payload: Value,
        seen: impl Fn(&Value) -> bool + Send + Sync + 'static,
    ) -> Result<Receipt, Failure> {
        self.run(Pending::on_thread(thread, payload, seen))
    }
}

pub(crate) fn granted(session: &Value, scope: &str) -> bool {
    let granted = session["permissions"]
        .as_array()
        .or(session["scopes"].as_array());
    granted.is_some_and(|all| all.iter().any(|one| one == scope))
}

/// `{ "type": kind }`, para agregarle campos.
pub(crate) fn typed(kind: &str) -> Value {
    json!({ "type": kind })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn una_sesion_de_solo_lectura() {
        let (read, both) = (
            json!(["orchestration:read"]),
            json!(["orchestration:read", "orchestration:operate"]),
        );
        let operates = |session: Value| granted(&session, "orchestration:operate");
        assert!(operates(json!({ "scopes": both })));
        assert!(!operates(json!({ "scopes": read })));
        assert!(!operates(json!({ "scopes": both, "permissions": read })));
        assert!(!operates(json!({ "authenticated": false })));
    }
}
