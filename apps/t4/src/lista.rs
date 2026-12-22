//! PROVISORIO, hasta que esté `t3_state::shells` (mitad 1A).
//!
//! Tiene los mismos nombres y firmas que ese módulo, así que la unión es cambiar el `use`. Lee la
//! lista entera por HTTP cada pocos segundos y ordena con reglas mínimas: alcanza para probar la
//! interfaz contra servidores de verdad, y nada más.

use std::io;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::time::Duration;

use serde_json::Value;
use t3_state::sidebar::{
    Connection, Environment, Link as Enlace, Row, Section, Shelf, Sidebar, Status, ThreadKey,
};
use t3_state::{Link, LinkState};

pub struct Server {
    pub id: Arc<str>,
    pub name: String,
    pub link: Link,
}

struct Lugar {
    servidor: Server,
    filas: Vec<Arc<Row>>,
    leida: bool,
}

struct Dentro {
    lugares: Vec<Lugar>,
    ultima: Option<Arc<Sidebar>>,
}

pub struct Shells(Arc<Mutex<Dentro>>);

fn tomar(m: &Mutex<Dentro>) -> MutexGuard<'_, Dentro> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Shells {
    pub fn open(
        servers: Vec<Server>,
        _cache: Option<PathBuf>,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> io::Result<Shells> {
        let wake = Arc::new(wake);
        let enlaces: Vec<Link> = servers.iter().map(|s| s.link.clone()).collect();
        let dentro = Arc::new(Mutex::new(Dentro {
            lugares: servers
                .into_iter()
                .map(|servidor| Lugar {
                    servidor,
                    filas: Vec::new(),
                    leida: false,
                })
                .collect(),
            ultima: None,
        }));
        for (i, link) in enlaces.into_iter().enumerate() {
            let (dentro, wake) = (Arc::downgrade(&dentro), wake.clone());
            std::thread::Builder::new()
                .name("t4-lista".into())
                .spawn(move || leer_siempre(i, &link, &dentro, &*wake))?;
        }
        Ok(Shells(dentro))
    }

    pub fn sidebar(&self, _now_ms: i64) -> Arc<Sidebar> {
        let mut d = tomar(&self.0);
        let nueva = armar(&d.lugares);
        match &d.ultima {
            Some(u) if **u == nueva => u.clone(),
            _ => d.ultima.insert(Arc::new(nueva)).clone(),
        }
    }

    pub fn more_settled(&self) {}
}

fn leer_siempre(i: usize, link: &Link, dentro: &Weak<Mutex<Dentro>>, wake: &dyn Fn()) {
    let mut antes = None;
    loop {
        let estado = conexion(&link.state(), false);
        let conectado = estado == Connection::Online;
        let filas = conectado
            .then(|| link.session().get("/api/orchestration/shell").ok())
            .flatten()
            .and_then(|b| serde_json::from_str::<Value>(b.get()).ok());
        let Some(d) = dentro.upgrade() else { return };
        if let Some(v) = filas {
            let mut d = tomar(&d);
            let id = d.lugares[i].servidor.id.clone();
            d.lugares[i].filas = leer_filas(&v, &id);
            d.lugares[i].leida = true;
            drop(d);
            wake();
        }
        drop(d);
        if antes.as_ref() != Some(&estado) {
            antes = Some(estado);
            wake();
        }
        std::thread::sleep(Duration::from_millis(if conectado { 3000 } else { 100 }));
    }
}

fn conexion(estado: &LinkState, antes: bool) -> Connection {
    match estado {
        LinkState::Connected => Connection::Online,
        LinkState::Connecting if antes => Connection::Reconnecting,
        LinkState::Connecting => Connection::Connecting,
        LinkState::Waiting { .. } => Connection::Reconnecting,
        LinkState::Blocked(e) => Connection::Offline(e.to_string()),
        LinkState::Closed => Connection::Offline("closed".into()),
    }
}

fn leer_filas(v: &Value, entorno: &Arc<str>) -> Vec<Arc<Row>> {
    let lista = |v: &Value| v.as_array().cloned().unwrap_or_default();
    let texto = |v: &Value| v.as_str().map(str::to_owned);
    let proyectos = lista(&v["projects"]);
    lista(&v["threads"])
        .iter()
        .filter(|t| t["archivedAt"].is_null() && t["deletedAt"].is_null())
        .map(|t| {
            let proyecto = proyectos.iter().find(|p| p["id"] == t["projectId"]);
            let fin = t["latestRunCompletedAt"].as_str();
            let at = fin
                .or(t["latestUserMessageAt"].as_str())
                .or(t["createdAt"].as_str());
            let status = match (
                t["status"].as_str(),
                t["pendingRuntimeRequest"]["kind"].as_str(),
            ) {
                (_, Some("user_input" | "user-input" | "question")) => Status::Input,
                (_, Some(_)) => Status::Approval,
                (Some("running" | "starting"), _) => Status::Working,
                (Some("preparing"), _) => Status::Preparing,
                (Some("waiting"), _) => Status::Input,
                (Some("failed"), _) => Status::Failed,
                _ => Status::Ready,
            };
            let section = match status {
                _ if !t["pinnedAt"].is_null() => Section::Pinned,
                Status::Working | Status::Preparing => Section::Working,
                _ if !t["settledAt"].is_null() => Section::Settled,
                _ if !t["snoozedUntil"].is_null() => Section::Snoozed,
                _ => Section::Active,
            };
            let unread = fin.is_some_and(|f| t["lastVisitedAt"].as_str().is_none_or(|v| v < f));
            Arc::new(Row {
                key: ThreadKey {
                    environment: entorno.clone(),
                    thread: t["id"].as_str().unwrap_or_default().into(),
                },
                title: texto(&t["title"]).unwrap_or_default(),
                section,
                status,
                unread,
                woke: false,
                recede: status == Status::Ready && !unread,
                project_id: texto(&t["projectId"]).unwrap_or_default(),
                project: proyecto
                    .and_then(|p| texto(&p["title"]))
                    .unwrap_or_default(),
                branch: texto(&t["branch"]),
                worktree: texto(&t["worktreePath"]),
                providers: vec![t["providerInstanceId"].as_str().unwrap_or_default().into()],
                model: texto(&t["modelSelection"]["model"]),
                at: at.and_then(t3_transcript::ms),
                working_since: t["activityRunStartedAt"]
                    .as_str()
                    .and_then(t3_transcript::ms),
                snoozed_until: t["snoozedUntil"].as_str().and_then(t3_transcript::ms),
                group: None,
                group_name: None,
                pull_requests: enlaces(&t["pullRequests"]),
                issues: enlaces(&t["issues"]),
            })
        })
        .collect()
}

fn enlaces(v: &Value) -> Vec<Enlace> {
    let texto = |v: &Value| v.as_str().unwrap_or_default().to_owned();
    v.as_array()
        .into_iter()
        .flatten()
        .filter_map(|e| {
            Some(Enlace {
                number: e["number"].as_u64()?,
                label: format!("#{}", e["number"]),
                url: texto(&e["url"]),
                title: texto(&e["title"]),
                state: texto(&e["state"]),
            })
        })
        .collect()
}

fn armar(lugares: &[Lugar]) -> Sidebar {
    use Section::*;
    let environments = lugares
        .iter()
        .map(|l| Environment {
            id: l.servidor.id.clone(),
            name: l.servidor.name.clone(),
            link: match conexion(&l.servidor.link.state(), l.leida) {
                Connection::Online if !l.leida => Connection::Connecting,
                otra => otra,
            },
        })
        .collect();
    let mut filas: Vec<_> = lugares
        .iter()
        .flat_map(|l| l.filas.iter().cloned())
        .collect();
    filas.sort_by_key(|r| std::cmp::Reverse(r.at));
    Sidebar {
        environments,
        shelves: [Pinned, Active, Working, Snoozed, Settled]
            .into_iter()
            .map(|section| Shelf {
                section,
                rows: filas
                    .iter()
                    .filter(|r| r.section == section)
                    .cloned()
                    .collect(),
                more: 0,
            })
            .collect(),
        refresh_at: None,
    }
}
