//! Repite sin red lo que el servidor oficial mandó en cada hilo de prueba, con los cortes que hubo, y
//! compara el resultado con el hilo entero que devolvió al final.
//!
//! Las grabaciones están en `fixtures/threads/` y las hace `t4-probe record`.

use std::path::{Path, PathBuf};

use serde_json::{Value, json};
use t3_state::{Options, Phase, Request, Snapshot, Step, Thread, order};
use t3_wire::Error;

fn folder() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/threads")
}

fn tapes() -> Vec<PathBuf> {
    let files = std::fs::read_dir(folder()).expect("faltan las grabaciones");
    let mut tapes: Vec<_> = files
        .map(|f| f.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "jsonl"))
        .collect();
    tapes.sort();
    tapes
}

/// Vuelve a pasar la cinta. También revisa que el motor pida exactamente lo mismo que pidió en vivo.
fn replay(tape: &str, thread_id: &str) -> Thread {
    let mut thread = Thread::new(thread_id, Options::default());
    let mut listening = false;
    for (at, line) in tape.lines().enumerate() {
        let entry: Value = t3_wire::json::parse(line).unwrap();
        if let Some(asked) = entry.get("request") {
            let wants = match thread.begin() {
                Request::Snapshot(path) => json!(path),
                Request::Subscribe(input) => input,
            };
            assert_eq!(&wants, asked, "renglón {}", at + 1);
            listening = true;
        } else if let Some(body) = entry.get("snapshot") {
            thread.snapshot(&body.to_string());
        } else if let Some(status) = entry.get("failed") {
            thread.snapshot_failed(&match status.as_u64() {
                Some(status) => Error::Http {
                    status: status as u16,
                    body: String::new(),
                },
                None => Error::Disconnected,
            });
        } else if let Some(item) = entry.get("item") {
            // Después de pedir empezar de nuevo, lo que quedaba en la cola no cuenta.
            if listening {
                listening = matches!(thread.receive([item.clone()]), Step::Continue { .. });
            }
        } else if entry.get("lost").is_some() {
            thread.lost();
        } else if let Some(page) = entry.get("page") {
            let cursor = entry["cursor"].as_str().unwrap();
            assert!(thread.prepend(cursor, &page.to_string()).unwrap());
        } else {
            panic!("renglón {} desconocido", at + 1);
        }
    }
    thread
}

fn sorted(thread: &Thread) -> Value {
    let mut projection = thread.projection().unwrap().clone();
    order::like_server(&mut projection);
    serde_json::to_value(projection).unwrap()
}

fn check(tape: &Path) {
    let name = tape.file_stem().unwrap().to_str().unwrap();
    let read = |path: &Path| std::fs::read_to_string(path).unwrap();
    let server = read(&tape.with_extension("final.json"));
    let server: Value = t3_wire::json::parse(&server).unwrap();
    let id = server["thread"]["id"].as_str().unwrap();
    let thread = replay(&read(tape), id);
    assert_eq!(thread.phase(), Phase::Live, "{name}");
    let mut local = sorted(&thread);

    // Excepciones explicadas en docs/fase0/0A.md. Cada una pide su causa exacta.
    if server["thread"].get("lastSnoozeWakeAt").is_none()
        && local["thread"]["lastSnoozeWakeAt"].is_null()
    {
        local["thread"]
            .as_object_mut()
            .unwrap()
            .remove("lastSnoozeWakeAt");
    }
    let own = |r: &Value| r["appThreadId"].is_null() || r["appThreadId"] == id;
    let sessions = |all: &Value| -> Vec<Value> {
        let all = all["providerThreads"].as_array().unwrap();
        all.iter().filter(|r| own(r)).cloned().collect()
    };

    for list in server.as_object().unwrap().keys() {
        let (theirs, ours) = (&server[list], &local[list]);
        let paged = name == "largo";
        match list.as_str() {
            "providerThreads" if !paged => {
                assert_eq!(sessions(&server), sessions(&local), "{name} {list}")
            }
            // Ni la ventana ni las páginas traen estos registros de los turnos viejos.
            _ if paged
                && !matches!(
                    list.as_str(),
                    "thread" | "messages" | "turnItems" | "visibleTurnItems" | "updatedAt"
                ) => {}
            "messages" if paged => {
                let bare = |all: &Value| -> Vec<Value> {
                    let mut all = all.as_array().unwrap().clone();
                    for m in &mut all {
                        m["createdAt"].take();
                        m["updatedAt"].take();
                    }
                    all
                };
                assert_eq!(bare(theirs), bare(ours), "{name} {list}");
            }
            _ => assert_eq!(theirs, ours, "{name} {list}"),
        }
    }
}

#[test]
fn cada_hilo_termina_igual_al_servidor() {
    let tapes = tapes();
    assert!(tapes.len() >= 20, "hay {} grabaciones", tapes.len());
    std::thread::scope(|scope| {
        for tape in &tapes {
            scope.spawn(|| check(tape));
        }
    });
}

/// Guardar y volver a abrir en cualquier renglón da lo mismo que seguir de largo.
#[test]
fn una_copia_guardada_en_cualquier_punto_llega_al_mismo_final() {
    for name in ["texto-emojis", "cola", "aprobaciones"] {
        let tape = std::fs::read_to_string(folder().join(format!("{name}.jsonl"))).unwrap();
        let entries: Vec<Value> = tape
            .lines()
            .map(|l| t3_wire::json::parse(l).unwrap())
            .collect();
        let whole = sorted(&replay(&tape, entries_thread(&entries)));
        let items: Vec<&Value> = entries.iter().filter_map(|e| e.get("item")).collect();
        let first = entries.iter().find_map(|e| e.get("snapshot")).unwrap();
        for stop in 0..=items.len() {
            let mut thread = Thread::new(entries_thread(&entries), Options::default());
            thread.begin();
            thread.snapshot(&first.to_string());
            thread.begin();
            let feed = |thread: &mut Thread, items: &[&Value]| {
                thread.receive([json!({ "kind": "synchronized" })]);
                thread.receive(items.iter().copied().cloned());
            };
            feed(&mut thread, &items[..stop]);
            let copy = serde_json::to_string(&thread.save().unwrap()).unwrap();
            let copy: Snapshot = serde_json::from_str(&copy).unwrap();
            let mut again = Thread::from_saved(entries_thread(&entries), Options::default(), copy);
            again.begin();
            feed(&mut again, &items[stop..]);
            assert_eq!(sorted(&again), whole, "{name}, guardado en {stop}");
        }
    }
}

fn entries_thread(entries: &[Value]) -> &str {
    let snapshot = entries.iter().find_map(|e| e.get("snapshot")).unwrap();
    snapshot["projection"]["thread"]["id"].as_str().unwrap()
}
