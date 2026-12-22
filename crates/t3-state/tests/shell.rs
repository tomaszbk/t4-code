//! La lista contra el cliente oficial: mismas secciones, mismo orden, mismos estados.
//!
//! `tools/oracle` corre las funciones reales de T3 Code sobre casos inventados y grabados, y guarda lo
//! que muestran en `fixtures/shell/`. Acá se repite cada caso y se compara. Sin Node y sin red.
//! `T4_ORACLE=<archivo>` agrega otro archivo, para probar más semillas.

use std::collections::HashSet;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::{Value, json};
use t3_state::Request;
use t3_state::shell::list::{Memory, Preferences, Source, arrange};
use t3_state::shell::record::Strings;
use t3_state::shell::rules::Phase;
use t3_state::shell::settled::{self, Load, Page, Pages};
use t3_state::shell::state::{Config, Identity, Next, State};
use t3_state::sidebar::{Connection, Section};

#[path = "../../../tools/oracle/shown.rs"]
mod shown;
use shown::shown;

struct Server {
    id: Arc<str>,
    phase: Phase,
    state: State,
    config: Config,
    pages: Pages,
    missing: HashSet<Arc<str>>,
}

fn identity() -> Option<Identity> {
    Some(Identity {
        server_version: "prueba".into(),
        database_migration: None,
        omit_idle_subagents: true,
        omit_older_settled: true,
    })
}

impl Server {
    fn reset_pages(&mut self) {
        self.missing.clear();
        self.pages = match self.state.cut() {
            Some(cut) if self.state.generation() > 0 => Pages::below(cut),
            _ => Pages::default(),
        };
    }

    fn apply(&mut self, op: &Value, now: i64) {
        let generation = self.state.generation();
        match op["do"].as_str().unwrap() {
            "phase" => {
                self.phase = match op["phase"].as_str().unwrap() {
                    "connected" => Phase::Connected,
                    "connecting" => Phase::Connecting,
                    "reconnecting" => Phase::Reconnecting,
                    _ => Phase::Offline,
                }
            }
            "config" => {
                self.config.receive(&op["event"]);
            }
            "cache" => {
                // Pasa por el formato del disco.
                self.state.begin(identity(), now);
                self.state.snapshot(&op["body"], now);
                let saved = serde_json::to_string(&self.state).unwrap();
                self.state = serde_json::from_str::<State>(&saved).unwrap().restored();
                self.state.begin(identity(), now);
                self.reset_pages();
                return;
            }
            "snapshot" => {
                self.state.begin(identity(), now);
                self.state.snapshot(&op["body"], now);
                self.state.begin(identity(), now);
            }
            "items" => {
                let next = self.state.receive(op["items"].as_array().unwrap(), now);
                assert!(matches!(next, Next::Continue { .. }), "{next:?}");
            }
            "lost" => {
                self.state.lost();
                self.state.begin(identity(), now);
            }
            "gone" => {
                self.missing.insert(op["thread"].as_str().unwrap().into());
            }
            "page" => self.pages.add(Page::read(&op["body"]).unwrap()),
            "page-failed" => self.pages.load = Load::Failed,
            "counts" => {
                let strings = Strings::read(op["body"].get("ids"));
                let counts = settled::counts(&op["body"]["counts"], &strings);
                self.state.set_counts(counts);
            }
            other => panic!("no conozco {other}"),
        }
        if self.state.generation() != generation {
            self.reset_pages();
        }
    }
}

/// Repite un caso. Devuelve cuántas veces comparó, o la primera diferencia.
fn replay(scenario: &Value) -> Result<usize, String> {
    let ids: Vec<Arc<str>> = serde_json::from_value(scenario["servers"].clone()).unwrap();
    let mut servers: Vec<Server> = ids
        .iter()
        .map(|id| Server {
            id: id.clone(),
            phase: Phase::Connecting,
            state: State::default(),
            config: Config::default(),
            pages: Pages::default(),
            missing: HashSet::new(),
        })
        .collect();
    let preferences = Preferences {
        working_shelf: scenario["working"] == true,
    };
    let (mut memory, mut limit) = (Memory::default(), settled::FIRST);
    let mut compared = 0;
    for (at, step) in scenario["steps"].as_array().unwrap().iter().enumerate() {
        let now = step["at"].as_i64().unwrap();
        for op in step["ops"].as_array().unwrap() {
            match op["server"].as_u64() {
                Some(server) => servers[server as usize].apply(op, now),
                None => limit += settled::PAGE,
            }
        }
        let mut refresh_at = None;
        for expected in step["expect"].as_array().unwrap() {
            let now = expected["at"].as_i64().unwrap();
            let mut run = |now: i64| {
                let sources: Vec<_> = servers
                    .iter()
                    .map(|server| Source {
                        id: &server.id,
                        name: "",
                        phase: server.phase,
                        connection: Connection::Online,
                        state: &server.state,
                        config: &server.config,
                        pages: &server.pages,
                        missing: &server.missing,
                    })
                    .collect();
                arrange(&sources, &mut memory, preferences, limit, now)
            };
            // Los momentos en que la lista pide recalcularse sola, antes de este.
            while let Some(due) = refresh_at.filter(|due| *due < now) {
                refresh_at = run(due).0.refresh_at;
            }
            let (sidebar, wants) = run(now);
            refresh_at = sidebar.refresh_at;
            let place = format!("{}, paso {at}, momento {now}", scenario["name"]);
            let ours = shown(&sidebar, &ids);
            let theirs = expected["shelves"].as_array().unwrap();
            for (section, (ours, theirs)) in ours.iter().zip(theirs).enumerate() {
                if ours != theirs {
                    let section = sidebar.shelves[section].section;
                    let lines = |rows: &Value| {
                        let rows = rows.as_array().unwrap().iter();
                        rows.map(|r| format!("\n    {r}")).collect::<String>()
                    };
                    return Err(format!(
                        "{place}, {section:?}\n  T4{}\n  T3{}",
                        lines(ours),
                        lines(theirs)
                    ));
                }
            }
            let more = sidebar.shelves[Section::Settled as usize].more;
            if json!([more, wants.pages]) != json!([expected["more"], expected["pages"]]) {
                return Err(format!(
                    "{place}: faltan {more} y pide {:?}, y T3 {} y {}",
                    wants.pages, expected["more"], expected["pages"]
                ));
            }
            compared += 1;
        }
    }
    Ok(compared)
}

fn files() -> Vec<PathBuf> {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/shell");
    let files = std::fs::read_dir(folder).expect("faltan los casos");
    let mut files: Vec<_> = files.map(|f| f.unwrap().path()).collect();
    files.retain(|file| file.extension().is_some_and(|e| e == "gz"));
    files.extend(std::env::var_os("T4_ORACLE").map(PathBuf::from));
    files.sort();
    files
}

#[test]
fn igual_al_cliente_oficial() {
    let (mut scenarios, mut compared, mut wrong) = (0, 0, Vec::new());
    for file in files() {
        let lines = BufReader::new(flate2::read::GzDecoder::new(
            std::fs::File::open(&file).unwrap(),
        ));
        for line in lines.lines() {
            scenarios += 1;
            match replay(&t3_wire::json::parse(&line.unwrap()).unwrap()) {
                Ok(times) => compared += times,
                Err(difference) => wrong.push(difference),
            }
        }
    }
    println!(
        "{scenarios} casos, {compared} comparaciones, {} distintos",
        wrong.len()
    );
    assert!(scenarios > 0);
    if !wrong.is_empty() {
        let first: Vec<_> = wrong.iter().take(3).map(String::as_str).collect();
        panic!(
            "{} de {scenarios} casos distintos:\n{}",
            wrong.len(),
            first.join("\n")
        );
    }
}

fn started() -> State {
    let body = json!({
        "snapshotSequence": 5, "projects": [{ "id": "p", "title": "Proyecto" }], "archivedThreads": [],
        "threads": [{ "id": "a", "projectId": "p", "title": "A", "createdAt": "2026-01-01T00:00:00.000Z" }],
        "compactShell": true,
    });
    let mut state = State::default();
    assert!(matches!(state.begin(identity(), 0), Request::Snapshot(_)));
    state.snapshot(&body, 0);
    let Request::Subscribe(input) = state.begin(identity(), 0) else {
        panic!("después del estado inicial va la suscripción");
    };
    assert_eq!(input["afterSequence"], 5);
    assert!(input.get("httpSnapshotFallback").is_none());
    state.receive(
        &[json!({ "kind": "synchronized", "throughSequence": 7 })],
        0,
    );
    assert!(state.is_live());
    assert_eq!(state.sequence(), 7);
    state
}

#[test]
fn retoma_desde_donde_quedo() {
    let mut state = started();
    state.lost();
    let hour = 60 * 60 * 1_000;
    let Request::Subscribe(input) = state.begin(identity(), hour) else {
        panic!("tenía de dónde retomar");
    };
    assert_eq!(input["afterSequence"], 7);
    assert_eq!(input["httpSnapshotFallback"], true);
    // El servidor no puede retomar: de cero, sin sacar las filas de la vista.
    let next = state.receive(&[json!({ "kind": "snapshot-required" })], hour);
    assert_eq!(next, Next::Restart(std::time::Duration::ZERO));
    assert_eq!(state.threads().len(), 1);
    assert!(matches!(
        state.begin(identity(), hour),
        Request::Snapshot(_)
    ));
    // El HTTP falla: el estado inicial va por el socket.
    state.snapshot_failed();
    let Request::Subscribe(input) = state.begin(identity(), hour) else {
        panic!("esperaba la suscripción");
    };
    assert!(input.get("afterSequence").is_none());
}

#[test]
fn una_copia_vieja_o_de_otra_version_no_se_retoma() {
    let mut other = identity().unwrap();
    other.server_version = "otra".into();
    for (identity, now) in [
        (identity(), 13 * 60 * 60 * 1_000),
        (Some(other), 0),
        (None, 0),
    ] {
        let mut state = started();
        state.lost();
        assert!(matches!(state.begin(identity, now), Request::Snapshot(_)));
        assert_eq!(state.threads().len(), 1, "mientras tanto se sigue viendo");
    }
}

#[test]
fn lo_desconocido_no_rompe() {
    let mut state = started();
    let odd = [
        json!({ "kind": "algo.nuevo", "sequence": 8 }),
        json!({ "kind": "otra cosa" }),
        json!({ "kind": "thread.patched", "sequence": 9, "location": "active", "threadId": "a",
            "patch": { "status": "inventado", "campoNuevo": { "x": 1 }, "tags": null } }),
    ];
    assert!(matches!(state.receive(&odd, 0), Next::Continue { .. }));
    assert_eq!((state.sequence(), state.threads().len()), (9, 1));
    // Un cambio para un hilo que no está: se perdió algo.
    let lost = json!({ "kind": "thread.patched", "sequence": 10, "location": "active",
        "threadId": "z", "patch": { "title": "Z" } });
    assert!(matches!(state.receive(&[lost], 0), Next::Restart(_)));
}
