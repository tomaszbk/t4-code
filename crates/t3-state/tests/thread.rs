//! La máquina de estados de un hilo abierto, sin red.

use std::time::Duration;

use serde_json::{Value, json};
use t3_state::{Options, Phase, Request, Step, Thread};
use t3_wire::Error;

const NOW: &str = "2026-06-20T00:00:00.000Z";

fn snapshot(sequence: u64, text: &str) -> Value {
    let item = json!({
        "id": "i1", "threadId": "t", "runId": "r", "ordinal": 1, "type": "assistant_message",
        "messageId": "m1", "status": "running", "streaming": true, "text": text,
        "startedAt": NOW, "completedAt": null, "updatedAt": NOW,
    });
    json!({
        "snapshotSequence": sequence,
        "projection": {
            "thread": { "id": "t", "updatedAt": NOW },
            "runs": [{ "id": "r", "ordinal": 1, "status": "running" }],
            "attempts": [], "nodes": [], "subagents": [], "providerSessions": [],
            "providerThreads": [], "providerTurns": [], "runtimeRequests": [],
            "messages": [{
                "id": "m1", "runId": "r", "role": "assistant", "text": text, "streaming": true,
                "createdAt": NOW, "updatedAt": NOW,
            }],
            "plans": [], "turnItems": [item.clone()], "checkpointScopes": [], "checkpoints": [],
            "contextHandoffs": [], "contextTransfers": [],
            "visibleTurnItems": [{
                "position": 0, "visibility": "local", "sourceThreadId": "t",
                "sourceItemId": "i1", "item": item,
            }],
            "updatedAt": NOW,
        },
    })
}

fn delta(sequence: u64, offset: u64, chunk: &str) -> Value {
    json!({
        "kind": "text-delta", "sequence": sequence, "target": "message", "id": "m1",
        "mirrorItemId": "i1", "offset": offset, "chunk": chunk, "occurredAt": NOW,
    })
}

fn synchronized() -> Value {
    json!({ "kind": "synchronized" })
}

fn text(thread: &Thread) -> &str {
    thread.projection().unwrap().messages[0]["text"]
        .as_str()
        .unwrap()
}

fn input(request: Request) -> Value {
    match request {
        Request::Subscribe(input) => input,
        other => panic!("esperaba una suscripción: {other:?}"),
    }
}

/// Ya abierto: estado inicial por HTTP en 10, y al día.
fn live() -> Thread {
    let mut thread = Thread::new("t", Options::default());
    let Request::Snapshot(path) = thread.begin() else {
        panic!("primero el estado inicial");
    };
    assert!(path.starts_with("/api/orchestration/threads/t/bounded?"));
    assert_eq!(thread.phase(), Phase::Loading);
    thread.snapshot(&snapshot(10, "a😀").to_string());
    assert_eq!(input(thread.begin())["afterSequence"], 10);
    assert_eq!(thread.phase(), Phase::CatchingUp);
    assert_eq!(
        thread.receive([synchronized()]),
        Step::Continue { changed: true }
    );
    assert_eq!(thread.phase(), Phase::Live);
    thread
}

#[test]
fn retoma_sin_duplicar_ni_perder() {
    let mut thread = live();
    thread.receive([delta(11, 3, "b")]);
    assert_eq!(text(&thread), "a😀b");
    thread.lost();
    assert_eq!(thread.phase(), Phase::Offline);
    assert_eq!(text(&thread), "a😀b", "lo que había se sigue viendo");
    assert_eq!(input(thread.begin())["afterSequence"], 11);
    // El servidor repite uno ya aplicado. Hasta `synchronized` no se dibuja nada.
    let quiet = Step::Continue { changed: false };
    assert_eq!(
        thread.receive([delta(11, 3, "b"), delta(12, 4, "c")]),
        quiet
    );
    assert_eq!(text(&thread), "a😀b");
    thread.receive([synchronized()]);
    assert_eq!(text(&thread), "a😀bc");
    assert_eq!(thread.counters().repeated, 1);
}

#[test]
fn un_corte_descarta_lo_retenido() {
    let mut thread = live();
    thread.lost();
    thread.begin();
    thread.receive([delta(11, 3, "b")]);
    thread.lost();
    assert_eq!(input(thread.begin())["afterSequence"], 10);
    thread.receive([delta(11, 3, "b"), synchronized()]);
    assert_eq!(text(&thread), "a😀b");
}

#[test]
fn si_un_fragmento_no_encaja_pide_todo_de_nuevo() {
    let mut thread = live();
    for round in 1..=4 {
        let step = thread.receive([delta(20 + round, 99, "x")]);
        let wait = [0, 0, 250, 500][round as usize - 1];
        assert_eq!(step, Step::Restart(Duration::from_millis(wait)));
        assert_eq!(text(&thread), "a😀", "lo anterior no se rompe");
        assert!(matches!(thread.begin(), Request::Snapshot(_)));
        thread.snapshot(&snapshot(20 + round, "a😀").to_string());
        let asked = input(thread.begin());
        // Después de dos veces deja de pedir fragmentos.
        assert_eq!(
            asked["acceptTextDeltas"].is_null(),
            round >= 2,
            "vuelta {round}"
        );
        thread.receive([synchronized()]);
    }
    assert_eq!(thread.counters().resyncs, 4);
}

#[test]
fn un_evento_ilegible_lleva_a_un_estado_inicial() {
    let mut thread = live();
    let broken = json!({
        "kind": "event", "sequence": 11,
        "event": { "type": "run.updated", "threadId": "t", "occurredAt": NOW, "payload": {} },
    });
    assert_eq!(thread.receive([broken]), Step::Restart(Duration::ZERO));
    assert!(matches!(thread.begin(), Request::Snapshot(_)));
}

#[test]
fn tipos_nuevos_no_rompen() {
    let mut thread = live();
    let odd = json!({ "kind": "algo-nuevo", "sequence": 11 });
    let event = json!({
        "kind": "event", "sequence": 12,
        "event": { "type": "algo.nuevo", "threadId": "t", "occurredAt": NOW, "payload": {} },
    });
    assert_eq!(
        thread.receive([odd, event]),
        Step::Continue { changed: false }
    );
    assert_eq!((thread.sequence(), thread.counters().ignored), (12, 2));
}

#[test]
fn sin_http_el_estado_inicial_va_por_el_socket() {
    let mut thread = Thread::new("t", Options::default());
    thread.begin();
    let down = Error::Transport("x".into());
    assert_eq!(thread.snapshot_failed(&down), Step::Restart(Duration::ZERO));
    let asked = input(thread.begin());
    assert!(asked["afterSequence"].is_null());
    assert_eq!(asked["acceptBoundedSnapshot"], true);
    let mut first = snapshot(10, "hola");
    first["kind"] = "snapshot".into();
    thread.receive([first, delta(11, 4, "!"), synchronized()]);
    assert_eq!((text(&thread), thread.phase()), ("hola!", Phase::Live));
}

#[test]
fn un_hilo_que_todavia_no_existe() {
    let mut thread = Thread::new("t", Options::default());
    let missing = Error::Http {
        status: 404,
        body: String::new(),
    };
    for wait in [250, 500] {
        assert!(matches!(thread.begin(), Request::Snapshot(_)));
        assert_eq!(
            thread.snapshot_failed(&missing),
            Step::Restart(Duration::from_millis(wait))
        );
        assert_eq!(thread.phase(), Phase::Missing);
    }
}

#[test]
fn borrado() {
    let mut thread = live();
    let gone = json!({
        "kind": "event", "sequence": 11,
        "event": { "type": "thread.deleted", "threadId": "t", "occurredAt": NOW, "payload": {} },
    });
    assert_eq!(thread.receive([gone]), Step::Deleted);
    assert_eq!(thread.phase(), Phase::Deleted);
    assert!(thread.projection().is_none());
}

#[test]
fn arranca_de_una_copia_guardada() {
    let mut thread = live();
    thread.receive([delta(11, 3, "b")]);
    let saved = serde_json::to_string(&thread.save().unwrap()).unwrap();
    let open = |saved: &str| {
        Thread::from_saved(
            "t",
            Options::default(),
            serde_json::from_str(saved).unwrap(),
        )
    };
    let mut again = open(&saved);
    // Se ve antes de conectar, y sigue desde donde estaba.
    assert_eq!(text(&again), "a😀b");
    assert_eq!(input(again.begin())["afterSequence"], 11);
    again.receive([delta(12, 4, "c"), synchronized()]);
    assert_eq!(text(&again), "a😀bc");

    // Con un subagente en marcha la copia se muestra, pero se pide el estado inicial.
    let mut busy: Value = serde_json::from_str(&saved).unwrap();
    busy["projection"]["subagents"] = json!([{ "id": "s", "status": "running" }]);
    let mut again = open(&busy.to_string());
    assert!(again.projection().is_some());
    assert!(matches!(again.begin(), Request::Snapshot(_)));

    // La copia de otro hilo no se usa.
    let other = Thread::from_saved(
        "otro",
        Options::default(),
        serde_json::from_str(&saved).unwrap(),
    );
    assert!(other.projection().is_none());
}

/// Los hilos que crean los agentes tienen ids con `:` y `%`. Sin codificar, el servidor contesta 404.
#[test]
fn ids_con_porciento_en_la_ruta() {
    let id = "thread:delegated-task:command%3Amcp%3Aabc";
    let mut thread = Thread::new(id, Options::default());
    let Request::Snapshot(path) = thread.begin() else {
        panic!("esperaba el estado inicial");
    };
    let encoded = "thread%3Adelegated-task%3Acommand%253Amcp%253Aabc";
    assert!(path.starts_with(&format!("/api/orchestration/threads/{encoded}/bounded")));
}
