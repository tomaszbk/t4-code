//! Casos portados de T3 Code: `packages/client-runtime/src/state/orchestrationV2Projection.test.ts`,
//! `packages/shared/src/orchestrationV2Timeline.test.ts` y `orchestrationV2DedupedBodies.test.ts`.
//!
//! No se portan los que miden identidad de objetos de JavaScript (`getProjectionArrayReplacementIndex`,
//! `toBe`): acá la proyección se modifica en el lugar. En su lugar están las pruebas de costo del final.

use std::sync::Arc;

use serde_json::{Value, json};
use t3_state::bodies;
use t3_state::timeline::{Visibility, is_visible};
use t3_state::{Applied, Partial, Projection, ReduceError, Reducer};

const NOW: &str = "2026-06-20T00:00:00.000Z";
const LATER: &str = "2026-06-20T00:00:01.000Z";
const LATER_STILL: &str = "2026-06-20T00:00:02.000Z";
const THREAD: &str = "thread-reducer";

fn with(mut base: Value, fields: Value) -> Value {
    for (key, value) in fields.as_object().unwrap() {
        base[key] = value.clone();
    }
    base
}

fn run(id: &str, status: &str) -> Value {
    json!({
        "id": id, "threadId": THREAD, "ordinal": 1, "status": status,
        "requestedAt": NOW, "startedAt": NOW, "completedAt": NOW,
    })
}

fn item(id: &str, kind: &str, ordinal: i64) -> Value {
    json!({
        "id": id, "threadId": THREAD, "runId": "run-reducer", "nodeId": null, "ordinal": ordinal,
        "status": "completed", "title": null, "startedAt": NOW, "completedAt": NOW, "updatedAt": NOW,
        "type": kind,
    })
}

fn command(id: &str, output: &str, ordinal: i64) -> Value {
    with(
        item(id, "command_execution", ordinal),
        json!({ "input": "pwd", "output": output, "exitCode": 0 }),
    )
}

fn local(item: &Value) -> Value {
    json!({
        "visibility": "local", "sourceThreadId": item["threadId"], "sourceItemId": item["id"], "item": item,
    })
}

fn inherited(item: &Value, thread: &str) -> Value {
    with(
        local(item),
        json!({ "visibility": "inherited", "sourceThreadId": thread }),
    )
}

/// Una proyección vacía con los campos dados. Las filas se numeran solas.
fn projection(fields: Value) -> Projection {
    let mut base = json!({
        "thread": { "id": THREAD, "title": "Reducer", "activeProviderThreadId": null, "updatedAt": NOW, "lastVisitedAt": null },
        "updatedAt": NOW,
    });
    for field in [
        "runs",
        "attempts",
        "nodes",
        "subagents",
        "providerSessions",
        "providerThreads",
        "providerTurns",
        "runtimeRequests",
        "messages",
        "plans",
        "turnItems",
        "checkpointScopes",
        "checkpoints",
        "contextHandoffs",
        "contextTransfers",
        "visibleTurnItems",
    ] {
        base[field] = json!([]);
    }
    let mut full = with(base, fields);
    for (at, row) in full["visibleTurnItems"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .enumerate()
    {
        row["position"] = at.into();
    }
    serde_json::from_value(full).unwrap()
}

/// Ventana con esos ítems propios, todos visibles.
fn window(runs: Value, items: &[Value]) -> Projection {
    projection(json!({
        "runs": runs, "turnItems": items, "visibleTurnItems": items.iter().map(local).collect::<Vec<_>>(),
    }))
}

fn event(kind: &str, payload: Value) -> Value {
    json!({ "id": "event", "type": kind, "threadId": THREAD, "occurredAt": NOW, "payload": payload })
}

fn at(event: Value, when: &str) -> Value {
    with(event, json!({ "occurredAt": when }))
}

fn apply(base: Projection, events: &[Value], partial: Option<Partial>) -> Projection {
    let mut reducer = Reducer::new(base);
    for event in events {
        reducer.apply_event(event.clone(), partial).unwrap();
    }
    check_shared(&reducer);
    reducer.into_projection()
}

/// Las filas propias tienen que compartir el registro con `turn_items`, y la numeración ser corrida.
fn check_shared(reducer: &Reducer) {
    let p = reducer.projection();
    for (at, row) in p.visible_turn_items.iter().enumerate() {
        assert_eq!(row.position, at as u64);
        if row.visibility == "local" {
            let mut items = p.turn_items.iter();
            assert!(
                items.any(|item| Arc::ptr_eq(item, &row.item)),
                "{}",
                row.source_item_id
            );
        }
    }
}

fn visible(p: &Projection) -> Vec<&str> {
    p.visible_turn_items
        .iter()
        .map(|row| row.item["id"].as_str().unwrap())
        .collect()
}

fn ids(records: &[Arc<Value>]) -> Vec<&str> {
    records.iter().map(|r| r["id"].as_str().unwrap()).collect()
}

fn partial(latest: i64) -> Option<Partial> {
    Some(Partial {
        latest_local_turn_ordinal: Some(latest),
    })
}

#[test]
fn enlace_de_pr_sin_reemplazar_los_demas() {
    let link = |number: u64| json!({ "host": "github.com", "repository": "a/b", "number": number, "source": "manual" });
    let mut base = projection(json!({}));
    Arc::make_mut(&mut base.thread)["pullRequests"] = json!([link(1), link(2)]);
    let updated = with(link(2), json!({ "source": "agent" }));
    let next = apply(
        base,
        &[at(
            event("thread.pull-request-link-updated", updated.clone()),
            LATER,
        )],
        None,
    );
    assert_eq!(next.thread["pullRequests"], json!([link(1), updated]));
    assert_eq!(next.updated_at, NOW);
}

#[test]
fn hora_de_actividad() {
    let thread = json!({ "id": THREAD, "updatedAt": NOW, "archivedAt": null });
    let updated = |kind: &str, payload: Value| {
        apply(
            projection(json!({})),
            &[at(event(kind, payload), LATER)],
            None,
        )
        .updated_at
    };
    assert_eq!(updated("thread.pull-request-synced", thread.clone()), NOW);
    assert_eq!(updated("thread.visited", thread.clone()), NOW);
    assert_eq!(updated("thread.archived", thread.clone()), LATER);
    assert_eq!(
        updated("provider-session.updated", json!({ "id": "s" })),
        NOW
    );
    assert_eq!(updated("checkpoint.rollback-requested", json!({})), LATER);
    // La limpieza después de una caída no cuenta como actividad.
    let cleanup = with(
        at(event("turn-item.updated", command("stale", "", 1)), LATER),
        json!({ "cleanup": true }),
    );
    let next = apply(projection(json!({})), &[cleanup], None);
    assert_eq!((next.turn_items.len(), next.updated_at.as_str()), (1, NOW));
}

#[test]
fn hilo_ajeno_desconocido_o_borrado() {
    let mut reducer = Reducer::new(projection(json!({})));
    let other = with(
        event("node.updated", json!({ "id": "n" })),
        json!({ "threadId": "otro" }),
    );
    assert_eq!(reducer.apply_event(other, None), Ok(Applied::Ignored));
    assert_eq!(
        reducer.apply_event(event("thread.del-futuro", json!({ "x": 1 })), None),
        Ok(Applied::Ignored)
    );
    assert_eq!(
        reducer.apply_event(event("thread.deleted", json!({})), None),
        Ok(Applied::Deleted)
    );
    assert!(matches!(
        reducer.apply_event(event("node.updated", json!(3)), None),
        Err(ReduceError::Malformed(_))
    ));
    assert_eq!(*reducer.projection(), projection(json!({})));
}

#[test]
fn reemplaza_solo_la_fila_y_conserva_deferred_work() {
    let work = json!({ "cursor": "remaining-work", "itemCount": 100, "lastOrdinal": 101 });
    let first = with(
        command("item-first", "first", 1),
        json!({ "deferredWork": work }),
    );
    let second = command("item-second", "second", 1);
    let updated = command("item-first", "streamed output", 1);
    let next = apply(
        window(
            json!([run("run-reducer", "completed")]),
            &[first, second.clone()],
        ),
        &[event("turn-item.updated", updated.clone())],
        None,
    );
    assert_eq!(
        *next.visible_turn_items[0].item,
        with(updated, json!({ "deferredWork": work }))
    );
    assert_eq!(*next.visible_turn_items[1].item, second);
}

#[test]
fn inserta_por_ordinal() {
    let queued = command("item-queued-future", "queued", 300);
    let active = command("item-active-assistant", "done", 201);
    let next = apply(
        window(json!([]), &[queued]),
        &[event("turn-item.updated", active)],
        None,
    );
    assert_eq!(
        visible(&next),
        ["item-active-assistant", "item-queued-future"]
    );
}

#[test]
fn mueve_un_item_a_su_nuevo_ordinal() {
    let old = with(
        command("item-inherited", "parent", 0),
        json!({ "threadId": "parent" }),
    );
    let items = [
        command("item-a", "a", 1),
        command("item-b", "b", 2),
        command("item-c", "c", 2),
    ];
    let mut rows = vec![inherited(&old, "parent")];
    rows.extend(items.iter().map(local));
    let mut reducer = Reducer::new(projection(
        json!({ "turnItems": items, "visibleTurnItems": rows }),
    ));
    reducer
        .apply_event(
            event("turn-item.updated", command("item-a", "moved", 2)),
            None,
        )
        .unwrap();
    // Con el mismo ordinal ordena por id: item-a sigue antes que item-b.
    assert_eq!(
        visible(reducer.projection()),
        ["item-inherited", "item-a", "item-b", "item-c"]
    );
    reducer
        .apply_event(
            event("turn-item.updated", command("item-a", "later", 3)),
            None,
        )
        .unwrap();
    assert_eq!(
        visible(reducer.projection()),
        ["item-inherited", "item-b", "item-c", "item-a"]
    );
    assert_eq!(
        ids(&reducer.projection().turn_items),
        ["item-a", "item-b", "item-c"]
    );
    check_shared(&reducer);
    // El índice de filas sigue bien después de mover.
    reducer
        .apply_event(event("turn-item.updated", command("item-c", "c2", 0)), None)
        .unwrap();
    assert_eq!(
        visible(reducer.projection()),
        ["item-inherited", "item-c", "item-b", "item-a"]
    );
    check_shared(&reducer);
}

#[test]
fn ventana_turno_encolado_que_arranca_despues_de_otro() {
    let of = |id: &str, run: &str, ordinal| with(command(id, id, ordinal), json!({ "runId": run }));
    let steer = [
        of("item-steer-user", "run-steer", 3_000_001),
        of("item-steer-reply", "run-steer", 3_000_002),
    ];
    let runs = json!([
        run("run-reducer", "completed"),
        run("run-queued", "queued"),
        run("run-steer", "completed")
    ]);
    let events = [
        event(
            "turn-item.updated",
            of("item-queued-user", "run-queued", 2_000_001),
        ),
        event("run.updated", run("run-queued", "running")),
        event(
            "turn-item.updated",
            of("item-queued-reply", "run-queued", 2_000_002),
        ),
        event("run.updated", run("run-queued", "completed")),
    ];
    let next = apply(window(runs, &steer), &events, partial(3_000_002));
    assert_eq!(
        visible(&next),
        [
            "item-queued-user",
            "item-queued-reply",
            "item-steer-user",
            "item-steer-reply"
        ]
    );
    assert!(ids(&next.turn_items).contains(&"item-queued-reply"));
}

#[test]
fn ventana_item_de_un_turno_en_curso() {
    let of = |id: &str, run: &str, ordinal| with(command(id, id, ordinal), json!({ "runId": run }));
    let steer = [of("item-steer-user", "run-steer", 3_000_001)];
    let runs = json!([run("run-queued", "running"), run("run-steer", "completed")]);
    let reply = event(
        "turn-item.updated",
        of("item-running-reply", "run-queued", 2_000_003),
    );
    assert_eq!(
        visible(&apply(window(runs, &steer), &[reply], partial(3_000_002))),
        ["item-running-reply", "item-steer-user"]
    );
}

#[test]
fn ventana_item_viejo_fuera_o_dentro() {
    let of = |id: &str, run: &str, ordinal| with(command(id, id, ordinal), json!({ "runId": run }));
    let rows = [
        of("item-first", "run-steer", 3_000_001),
        of("item-later", "run-steer", 3_000_003),
    ];
    let runs = json!([
        run("run-reducer", "completed"),
        run("run-steer", "completed")
    ]);
    let late = |run: &str| {
        at(
            event("turn-item.updated", of("item-late", run, 3_000_002)),
            LATER,
        )
    };
    let kept = apply(
        window(runs.clone(), &rows),
        &[late("run-steer")],
        partial(3_000_003),
    );
    assert_eq!(visible(&kept), ["item-first", "item-late", "item-later"]);
    // De un turno terminado que no está en la ventana: solo se mueve la hora del hilo, como en el
    // servidor.
    let base = window(runs, &rows);
    let mut touched = base.clone();
    Arc::make_mut(&mut touched.thread)["updatedAt"] = LATER.into();
    touched.updated_at = LATER.into();
    assert_eq!(
        apply(base, &[late("run-reducer")], partial(3_000_003)),
        touched
    );
}

#[test]
fn mensaje_que_vuelve_a_la_cola() {
    let queued_run = |status: &str| {
        with(
            run("run-requeued", status),
            json!({ "ordinal": 2, "startedAt": null }),
        )
    };
    let reply = command("item-reply", "reply", 102);
    let steer = with(
        item("item-steer", "user_message", 101),
        json!({ "messageId": "m", "inputIntent": "steer", "text": "steer" }),
    );
    let queued = |status: &str| {
        with(
            steer.clone(),
            json!({ "runId": "run-requeued", "inputIntent": "queued_turn", "status": status }),
        )
    };
    let item_event = |item: Value| event("turn-item.updated", item);
    let run_event = |status: &str| event("run.updated", queued_run(status));

    let accepted = apply(
        projection(json!({})),
        &[
            event("run.updated", run("run-reducer", "running")),
            item_event(steer.clone()),
            item_event(reply),
        ],
        None,
    );
    assert_eq!(visible(&accepted), ["item-steer", "item-reply"]);
    let requeued = apply(
        accepted,
        &[run_event("queued"), item_event(queued("pending"))],
        None,
    );
    assert_eq!(visible(&requeued), ["item-reply"]);
    // El servidor publica el ítem y el turno en cualquier orden.
    let (starting, dispatched) = (run_event("starting"), item_event(queued("completed")));
    for order in [
        [dispatched.clone(), starting.clone()],
        [starting, dispatched],
    ] {
        assert_eq!(
            visible(&apply(requeued.clone(), &order, None)),
            ["item-steer", "item-reply"]
        );
    }
    assert_eq!(
        visible(&apply(requeued.clone(), &[run_event("cancelled")], None)),
        ["item-reply"]
    );

    // Una ventana tomada mientras estaba en la cola omite el ítem, y la respuesta lo deja bajo la marca.
    let mut bounded = requeued;
    bounded.turn_items.retain(|item| item["id"] != "item-steer");
    let retained = apply(
        bounded.clone(),
        &[item_event(queued("failed"))],
        partial(102),
    );
    assert_eq!(visible(&retained), ["item-reply"]);
    assert_eq!(
        visible(&apply(retained, &[run_event("failed")], partial(102))),
        ["item-steer", "item-reply"]
    );
    // Salir de la cola no inventa un ítem que nunca llegó.
    assert_eq!(
        visible(&apply(bounded, &[run_event("failed")], partial(102))),
        ["item-reply"]
    );
}

#[test]
fn deshacer_oculta_solo_lo_propio() {
    let (old, mine) = (
        command("item-inherited", "", 1),
        command("item-local", "", 1),
    );
    let base = projection(json!({
        "runs": [run("run-reducer", "completed")], "turnItems": [mine],
        "visibleTurnItems": [inherited(&old, "thread-source"), local(&mine)],
    }));
    let next = apply(
        base,
        &[event("run.updated", run("run-reducer", "rolled_back"))],
        None,
    );
    assert_eq!(visible(&next), ["item-inherited"]);
}

#[test]
fn turno_conserva_su_resultado() {
    let first = with(
        run("run-reducer", "running"),
        json!({ "output": { "ok": true } }),
    );
    let next = apply(
        projection(json!({ "runs": [first] })),
        &[event("run.updated", run("run-reducer", "completed"))],
        None,
    );
    assert_eq!(next.runs[0]["output"], json!({ "ok": true }));
    let submitted = event(
        "run.output-submitted",
        json!({ "runId": "run-reducer", "output": 2 }),
    );
    assert_eq!(apply(next, &[submitted], None).runs[0]["output"], 2);
}

#[test]
fn ids_repetidos_como_una_busqueda_completa() {
    let node = |id: String, status: &str| json!({ "id": id, "status": status });
    let mut nodes = vec![node("node-0".into(), "pending")];
    nodes.extend((0..300).map(|n| node(format!("node-{n}"), "completed")));
    let mut items = vec![command("item-0", "duplicate", 0)];
    items.extend((0..300).map(|n| command(&format!("item-{n}"), "before", n)));
    let mut reducer = Reducer::new(projection(json!({ "nodes": nodes, "turnItems": items })));
    let targets = [0, 5].into_iter().chain(300..440).chain([300, 301, 0]);
    for (step, target) in targets.enumerate() {
        let fresh = node(format!("node-{target}"), "running");
        reducer
            .apply_event(event("node.updated", fresh.clone()), None)
            .unwrap();
        // Los nodos reemplazan la primera coincidencia; los ítems, la última.
        match nodes.iter().position(|n| n["id"] == fresh["id"]) {
            Some(at) => nodes[at] = fresh,
            None => nodes.push(fresh),
        }
        let fresh = command(&format!("item-{target}"), &format!("v{step}"), target);
        reducer
            .apply_event(event("turn-item.updated", fresh.clone()), None)
            .unwrap();
        match items.iter().rposition(|n| n["id"] == fresh["id"]) {
            Some(at) => items[at] = fresh,
            None => items.push(fresh),
        }
    }
    let p = serde_json::to_value(reducer.projection()).unwrap();
    assert_eq!(p["nodes"], json!(nodes));
    assert_eq!(p["turnItems"], json!(items));
}

#[test]
fn restaura_cuerpos_repetidos() {
    let reply = with(
        item("item-reply", "assistant_message", 400),
        json!({ "messageId": "m", "text": "the full reply", "streaming": false }),
    );
    let agent = json!({ "id": "node-deduped", "prompt": "the task brief", "result": null, "status": "running" });
    let base = projection(
        json!({ "messages": [{ "id": "m", "text": "the full reply" }], "subagents": [agent] }),
    );
    for options in [None, partial(300)] {
        let blank = with(reply.clone(), json!({ "text": "", "textOmitted": true }));
        let next = apply(base.clone(), &[event("turn-item.updated", blank)], options);
        assert_eq!(*next.turn_items[0], reply);
        assert_eq!(*next.visible_turn_items[0].item, reply);
    }
    let progressed = with(
        agent.clone(),
        json!({ "prompt": "", "promptOmitted": true, "progress": "step 2" }),
    );
    let next = apply(base, &[event("subagent.updated", progressed)], None);
    assert_eq!(
        *next.subagents[0],
        with(agent, json!({ "progress": "step 2" }))
    );
}

#[test]
fn restaura_un_estado_inicial_recortado() {
    let files = json!([{ "path": "src/a.ts", "kind": "modified", "additions": 3, "deletions": 1 }]);
    let message = |id: &str, text: &str| {
        with(
            item(&format!("i-{id}"), "assistant_message", 1),
            json!({ "messageId": id, "text": text }),
        )
    };
    let full = [
        message("m-1", "hi there"),
        with(
            item("cp", "checkpoint", 2),
            json!({ "checkpointId": "c-1", "files": files }),
        ),
        with(
            item("task", "subagent", 3),
            json!({ "subagentId": "s", "prompt": "do the task", "result": "partial" }),
        ),
    ];
    let blank = [
        with(message("m-1", ""), json!({ "textOmitted": true })),
        with(
            full[1].clone(),
            json!({ "files": [], "filesOmitted": true }),
        ),
        with(
            full[2].clone(),
            json!({ "prompt": "", "promptOmitted": true }),
        ),
    ];
    // La fila heredada nombra un mensaje que acá también existe, pero es de otro hilo.
    let foreign = with(
        message("m-1", ""),
        json!({ "id": "foreign", "threadId": "parent", "textOmitted": true }),
    );
    let build = |items: &[Value], turn_items: &[Value]| {
        let mut rows = vec![inherited(&foreign, "parent")];
        rows.extend(items.iter().map(local));
        projection(json!({
            "messages": [{ "id": "m-1", "text": "hi there" }], "checkpoints": [{ "id": "c-1", "files": files }],
            "subagents": [{ "id": "s", "prompt": "do the task", "result": "final" }],
            "turnItems": turn_items, "visibleTurnItems": rows,
        }))
    };
    let mut deduped = build(&blank, &[]);
    bodies::restore_omitted_items(&mut deduped);
    bodies::restore_snapshot(&mut deduped);
    assert_eq!(deduped, build(&full, &full));
}

#[test]
fn restaura_un_subagente_resumido() {
    let restore = |mut value: Value, previous: Value| {
        bodies::restore_subagent(&mut value, Some(&previous));
        value
    };
    let preview = json!({ "prompt": "preview…", "result": "result…", "promptOmitted": true, "resultOmitted": true });
    let blank =
        json!({ "prompt": "", "result": null, "promptOmitted": true, "resultOmitted": true });
    assert_eq!(
        restore(blank, preview),
        json!({ "prompt": "preview…", "result": "result…", "promptOmitted": true, "resultOmitted": true })
    );
    let settled =
        json!({ "prompt": "", "result": "settled…", "promptOmitted": true, "resultOmitted": true });
    assert_eq!(
        restore(settled, json!({ "prompt": "full", "result": null })),
        json!({ "prompt": "full", "result": "settled…", "resultOmitted": true })
    );
}

#[test]
fn restaura_archivos_de_checkpoint_solo_si_estan_todos() {
    let compacted = with(
        item("cp", "checkpoint", 1),
        json!({ "checkpointId": "c", "files": [], "filesTotal": { "count": 2 }, "filesOmitted": true }),
    );
    let restore = |files: Value| {
        let records = [Arc::new(json!({ "id": "c", "files": files }))];
        let mut value = compacted.clone();
        bodies::restore_item(&mut value, &bodies::Indexed::new(&[], &records, &[]));
        value
    };
    assert_eq!(restore(json!([])), compacted);
    assert_eq!(
        restore(json!([1])),
        with(compacted.clone(), json!({ "files": [1] }))
    );
    let whole = restore(json!([1, 2]));
    assert_eq!(whole["files"], json!([1, 2]));
    assert!(whole.get("filesOmitted").is_none() && whole.get("filesTotal").is_none());
}

#[test]
fn hilo_de_proveedor_activo() {
    let provider = |id: &str, fields: Value| {
        with(
            json!({ "id": id, "appThreadId": THREAD, "status": "active", "firstRunOrdinal": 1, "nativeThreadRef": null, "providerSessionId": null }),
            fields,
        )
    };
    let active = |payload: Value| {
        apply(
            projection(json!({})),
            &[event("provider-thread.updated", payload)],
            None,
        )
        .thread["activeProviderThreadId"]
            .clone()
    };
    assert_eq!(active(provider("next", json!({}))), "next");
    assert_eq!(
        active(provider(
            "queued",
            json!({ "status": "not_loaded", "firstRunOrdinal": null })
        )),
        Value::Null
    );
    assert_eq!(
        active(provider("foreign", json!({ "appThreadId": "other" }))),
        Value::Null
    );
}

#[test]
fn uso_de_tokens_que_no_se_repite() {
    let base = projection(
        json!({ "providerTurns": [{ "id": "t", "tokenUsage": 7, "completedAt": null }] }),
    );
    let next = |payload: Value| {
        apply(
            base.clone(),
            &[event("provider-turn.updated", payload)],
            None,
        )
        .provider_turns[0]
            .get("tokenUsage")
            .cloned()
    };
    assert_eq!(
        next(json!({ "id": "t", "completedAt": NOW, "nativeTurnRef": null })),
        Some(json!(7))
    );
    assert_eq!(
        next(
            json!({ "id": "t", "completedAt": NOW, "turnTokenUsage": 1, "nativeTurnRef": { "driver": "opencode" } })
        ),
        None
    );
}

// --- Texto en vivo ---

fn streaming(id: &str, kind: &str, ordinal: i64, fields: Value) -> Value {
    with(
        with(
            item(id, kind, ordinal),
            json!({ "status": "running", "completedAt": null, "streaming": true }),
        ),
        fields,
    )
}

fn live(text: &str) -> Projection {
    let items = [
        streaming(
            "reply",
            "assistant_message",
            1,
            json!({ "messageId": "msg", "text": text }),
        ),
        streaming(
            "thought",
            "reasoning",
            2,
            json!({ "text": "Think", "deferredWork": { "cursor": "w" } }),
        ),
        streaming(
            "plan-item",
            "proposed_plan",
            3,
            json!({ "planId": "plan", "markdown": "# Plan" }),
        ),
    ];
    let mut base = window(json!([run("run-reducer", "running")]), &items);
    base.messages = vec![Arc::new(
        json!({ "id": "msg", "text": text, "streaming": true, "updatedAt": NOW }),
    )];
    base.plans = vec![Arc::new(
        json!({ "id": "plan", "kind": "proposed_plan", "status": "draft", "markdown": "# Plan" }),
    )];
    base
}

fn delta(target: &str, id: &str, offset: usize, chunk: &str, fields: Value) -> Value {
    with(
        json!({ "kind": "text-delta", "sequence": 1, "target": target, "id": id, "offset": offset, "chunk": chunk, "occurredAt": LATER }),
        fields,
    )
}

#[test]
fn delta_de_mensaje_y_su_fila() {
    let mut reducer = Reducer::new(live("Hel"));
    let mirrored = json!({ "mirrorItemId": "reply", "updatedAt": NOW, "mirrorUpdatedAt": LATER });
    reducer
        .apply_text_delta(&delta("message", "msg", 3, "lo", mirrored), None)
        .unwrap();
    let p = reducer.projection();
    assert_eq!(
        (&p.messages[0]["text"], &p.messages[0]["updatedAt"]),
        (&json!("Hello"), &json!(NOW))
    );
    assert_eq!(
        (&p.turn_items[0]["text"], &p.turn_items[0]["updatedAt"]),
        (&json!("Hello"), &json!(LATER))
    );
    assert_eq!(p.turn_items[0]["completedAt"], Value::Null);
    assert_eq!(p.updated_at, LATER);
    check_shared(&reducer);
    let done = json!({ "mirrorItemId": "reply", "done": true, "occurredAt": LATER_STILL });
    reducer
        .apply_text_delta(&delta("message", "msg", 5, "!", done), None)
        .unwrap();
    let p = reducer.projection();
    assert_eq!(
        *p.messages[0],
        json!({ "id": "msg", "text": "Hello!", "streaming": false, "updatedAt": LATER_STILL })
    );
    let row = &p.visible_turn_items[0].item;
    assert_eq!(
        (&row["text"], &row["status"], &row["completedAt"]),
        (&json!("Hello!"), &json!("completed"), &json!(LATER_STILL))
    );
    assert_eq!(row["streaming"], false);
    check_shared(&reducer);
}

#[test]
fn delta_de_razonamiento_y_de_plan() {
    let mut reducer = Reducer::new(live("Hel"));
    reducer
        .apply_text_delta(
            &delta("turn-item", "thought", 5, "ing...", json!({ "done": true })),
            None,
        )
        .unwrap();
    reducer
        .apply_text_delta(
            &delta(
                "plan",
                "plan",
                6,
                "\n1. Ship",
                json!({ "mirrorItemId": "plan-item" }),
            ),
            None,
        )
        .unwrap();
    let p = reducer.projection();
    assert_eq!(
        (&p.turn_items[1]["text"], &p.turn_items[1]["status"]),
        (&json!("Thinking..."), &json!("completed"))
    );
    assert_eq!(p.turn_items[1]["deferredWork"], json!({ "cursor": "w" }));
    assert_eq!(p.plans[0]["markdown"], "# Plan\n1. Ship");
    assert_eq!(
        (&p.turn_items[2]["markdown"], &p.turn_items[2]["updatedAt"]),
        (&json!("# Plan\n1. Ship"), &json!(LATER))
    );
}

#[test]
fn delta_que_no_encaja_no_cambia_nada() {
    let mut reducer = Reducer::new(live("Hel"));
    let before = reducer.projection().clone();
    let cases = [
        delta("message", "msg", 99, "!", json!({})),
        delta("message", "missing", 0, "!", json!({})),
        delta("turn-item", "missing", 0, "!", json!({})),
        // El mensaje encaja pero su fila no: tampoco puede quedar a medias.
        delta(
            "message",
            "msg",
            3,
            "!",
            json!({ "mirrorItemId": "thought" }),
        ),
        delta(
            "message",
            "msg",
            3,
            "!",
            json!({ "mirrorItemId": "missing" }),
        ),
        delta("plan", "plan", 6, "!", json!({ "mirrorItemId": "reply" })),
    ];
    for case in cases {
        assert!(
            matches!(
                reducer.apply_text_delta(&case, None),
                Err(ReduceError::Mismatch(_))
            ),
            "{case}"
        );
        assert_eq!(*reducer.projection(), before);
    }
    let mut closed = live("Hel");
    Arc::make_mut(&mut closed.messages[0])["streaming"] = json!(false);
    assert!(
        Reducer::new(closed)
            .apply_text_delta(&delta("message", "msg", 3, "!", json!({})), None)
            .is_err()
    );
}

#[test]
fn offsets_en_unidades_utf16() {
    // "Hé👋🏽" son 11 bytes, 4 caracteres y 6 unidades UTF-16.
    let text = "Hé👋🏽";
    assert_eq!((text.len(), text.chars().count()), (11, 4));
    for wrong in [11, 4] {
        assert!(
            Reducer::new(live(text))
                .apply_text_delta(&delta("message", "msg", wrong, "!", json!({})), None)
                .is_err()
        );
    }
    let mut reducer = Reducer::new(live(text));
    let mut offset = 6;
    for chunk in ["ñ", "👩‍💻", " a", "😀😀", "."] {
        reducer
            .apply_text_delta(
                &delta(
                    "message",
                    "msg",
                    offset,
                    chunk,
                    json!({ "mirrorItemId": "reply" }),
                ),
                None,
            )
            .unwrap();
        offset += chunk.encode_utf16().count();
    }
    assert_eq!(reducer.projection().messages[0]["text"], "Hé👋🏽ñ👩‍💻 a😀😀.");
    // Un evento completo reemplaza el texto y el largo recordado con él.
    let whole = json!({ "id": "msg", "text": "corto", "streaming": true });
    reducer
        .apply_event(event("message.updated", whole), None)
        .unwrap();
    reducer
        .apply_text_delta(&delta("message", "msg", 5, "!", json!({})), None)
        .unwrap();
    assert_eq!(reducer.projection().messages[0]["text"], "corto!");
}

#[test]
fn razonamiento_resumido_al_terminar() {
    let streamed = format!(
        "**Old heading**\n\n{}",
        "Full live reasoning trace streamed to an open row. ".repeat(10)
    );
    let wrong = "**Correct heading**\nFull live reasoning trace…";
    for (preview, expected) in [
        (
            "**Old heading**\nFull live reasoning trace…",
            streamed.as_str(),
        ),
        (wrong, wrong),
    ] {
        let open = streaming("r", "reasoning", 10, json!({ "text": streamed }));
        let settled = with(
            item("r", "reasoning", 10),
            json!({ "text": preview, "textOmitted": true, "streaming": false }),
        );
        let next = apply(
            projection(json!({})),
            &[
                event("turn-item.updated", open),
                event("turn-item.updated", settled),
            ],
            None,
        );
        assert_eq!(
            (
                &next.turn_items[0]["text"],
                &next.turn_items[0]["textOmitted"]
            ),
            (&json!(expected), &json!(true))
        );
    }
}

// --- Visibilidad ---

fn both(item: &Value, runs: &[Value], attempts: &[Value], items: &[Value]) -> bool {
    let arcs = |values: &[Value]| values.iter().cloned().map(Arc::new).collect::<Vec<_>>();
    let (runs, attempts, items) = (arcs(runs), arcs(attempts), arcs(items));
    let point = is_visible(item, &runs, &attempts, &items);
    let indexed = Visibility::new(&runs, &attempts, &items).is_none_or(|v| v.shows(item));
    assert_eq!(point, indexed, "{item}");
    point
}

#[test]
fn filas_de_interrupcion() {
    let result = json!({ "type": "run_interrupt_result", "runId": "r", "nodeId": "n" });
    let request =
        |run: &str| json!({ "type": "run_interrupt_request", "runId": run, "nodeId": "otro" });
    let attempt = |status: &str| json!({ "runId": "r", "rootNodeId": "n", "status": status });
    let superseded = [attempt("superseded")];
    let run = |status: &str| [json!({ "id": "r", "status": status })];
    assert!(!both(
        &result,
        &run("running"),
        &superseded,
        std::slice::from_ref(&result)
    ));
    assert!(both(
        &result,
        &run("running"),
        &superseded,
        &[request("r"), result.clone()]
    ));
    assert!(!both(
        &result,
        &run("rolled_back"),
        &superseded,
        &[request("r"), result.clone()]
    ));
    assert!(!both(
        &result,
        &run("running"),
        &superseded,
        &[request("otro"), result.clone()]
    ));
    let cancelled = with(request("r"), json!({ "status": "cancelled" }));
    assert!(!both(&result, &run("running"), &superseded, &[cancelled]));
    assert!(both(
        &result,
        &run("interrupted"),
        &[attempt("interrupted")],
        &[]
    ));
    let unknown = with(result.clone(), json!({ "nodeId": "x" }));
    assert!(both(&unknown, &[], &superseded, &[]));
}

#[test]
fn filas_segun_el_estado_del_turno() {
    let row = |kind: &str, intent: Option<&str>, run: Value| json!({ "type": kind, "inputIntent": intent, "runId": run, "nodeId": "n" });
    let rows = [
        row("user_message", Some("queued_turn"), json!("r")),
        row("user_message", Some("turn_start"), json!("r")),
        row("user_message", Some("steer"), json!("r")),
        row("assistant_message", Some("queued_turn"), json!("r")),
        row("run_interrupt_result", None, json!("r")),
        row("user_message", Some("queued_turn"), Value::Null),
        row("user_message", Some("queued_turn"), json!("otro")),
    ];
    let hidden = |run: Value| -> Vec<usize> {
        (0..rows.len())
            .filter(|&at| !both(&rows[at], std::slice::from_ref(&run), &[], &rows))
            .collect()
    };
    for status in [
        "preparing",
        "starting",
        "running",
        "waiting",
        "completed",
        "interrupted",
        "failed",
    ] {
        assert_eq!(
            hidden(json!({ "id": "r", "status": status })),
            [0usize; 0],
            "{status}"
        );
    }
    assert_eq!(hidden(json!({ "id": "r", "status": "queued" })), [0]);
    assert_eq!(hidden(json!({ "id": "r", "status": "cancelled" })), [0]);
    assert_eq!(
        hidden(json!({ "id": "r", "status": "cancelled", "startedAt": NOW })),
        [0usize; 0]
    );
    assert_eq!(
        hidden(json!({ "id": "r", "status": "rolled_back" })),
        [0, 1, 2, 3, 4]
    );
}

// --- Costo ---

/// Segundos para recibir `chunks` fragmentos en un hilo de `rows` filas.
fn stream(rows: i64, chunks: usize) -> f64 {
    let mut items: Vec<Value> = (0..rows)
        .map(|n| command(&format!("old-{n}"), "", n))
        .collect();
    items.push(streaming(
        "reply",
        "assistant_message",
        rows,
        json!({ "messageId": "msg", "text": "é" }),
    ));
    let mut base = window(json!([run("run-reducer", "running")]), &items);
    base.messages = vec![Arc::new(
        json!({ "id": "msg", "text": "é", "streaming": true }),
    )];
    let mut reducer = Reducer::new(base);
    let chunk = "canción 👋 ".repeat(4);
    let size = chunk.encode_utf16().count();
    let started = std::time::Instant::now();
    for n in 0..chunks {
        let next = delta(
            "message",
            "msg",
            1 + n * size,
            &chunk,
            json!({ "mirrorItemId": "reply" }),
        );
        reducer.apply_text_delta(&next, None).unwrap();
    }
    let spent = started.elapsed().as_secs_f64();
    let text = reducer.projection().messages[0]["text"].as_str().unwrap();
    assert_eq!(text.encode_utf16().count(), 1 + chunks * size);
    spent
}

#[test]
fn el_texto_en_vivo_no_es_cuadratico() {
    stream(10, 2_000);
    let (small, large) = (stream(10, 5_000), stream(10, 40_000));
    // 8 veces más texto: lineal daría 8 y cuadrático 64.
    assert!(large < small * 24.0, "{small:.4} s → {large:.4} s");
    let long_thread = stream(20_000, 5_000);
    assert!(
        long_thread < small * 6.0 + 0.02,
        "{small:.4} s → {long_thread:.4} s con 20.000 filas"
    );
}
