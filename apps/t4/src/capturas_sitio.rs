//! `T4_CAPTURAS=carpeta`: lo que muestra el sitio (`sitio/`), con hilos inventados.

use std::sync::Arc;

use serde_json::json;
use t3_state::sidebar::{Connection, Section, Sidebar};

use crate::devices_pruebas::guardar_foto;
use crate::hilo::Abierto;
use crate::medir::{Banco, banco};
use crate::pruebas::{cuadros, proyeccion};
use crate::{inventada, spec};

const PEDIDO: &str = "The tide chart is wrong at night. Can you find out why and fix it?";
const RESPUESTA: &str = "Fixed. `height` was passing **hours** to `sin()` as if they were radians, \
so the curve drifted and went negative after dark.\n\n```rust\npub fn height(hour: f32) -> f32 {\n    \
let phase = hour / TIDE_HOURS * TAU;\n    MEAN + SWING * phase.sin()\n}\n```\n\n\
- The period is now a constant, `TIDE_HOURS`\n- Three new tests cover high tide, low tide and midnight\n\n\
Want me to open a pull request?";

fn lista(ahora: i64) -> Sidebar {
    let mut l = inventada::variada(ahora);
    let sobran = [
        "Notes",
        "Reachable again soon",
        "On a machine that is off",
        "A guest asked for a review",
        "Flaky upload test",
        "Long research on storage engines and why each of them behaves so differently",
        "Remind me about the invoice",
        "Prepare the workspace",
        "Some day",
    ];
    for estante in &mut l.shelves {
        estante.rows.retain(|r| !sobran.contains(&&*r.title));
        if estante.section == Section::Settled {
            estante.rows.truncate(3);
        }
    }
    for e in &mut l.environments {
        e.link = Connection::Online;
    }
    l
}

fn sacar(nombre: &str, tamano: (f32, f32)) {
    let mut sp = spec();
    sp.setup = Some(|s, avisar| s.vista.setup(avisar, true));
    (sp.size, sp.min_size) = (tamano, None);
    let mut rt: Banco = banco(sp, 2.0, 60.0).unwrap();
    let s = rt.state_mut();
    let todo = lista(s.ahora_ms());
    let filas = todo.shelves.iter().flat_map(|e| &e.rows);
    let fila = filas.into_iter().find(|r| r.title == "Add dark mode");
    let mut fila = (**fila.unwrap()).clone();
    fila.title = "Fix the tide chart".into();
    fila.unread = false;
    let key = fila.key.clone();
    let mut todo = todo;
    for r in todo.shelves.iter_mut().flat_map(|e| &mut e.rows) {
        if r.key == key {
            *r = Arc::new(fila.clone());
        }
    }
    s.congelar(Arc::new(todo));
    cuadros(&mut rt, 4);
    let items = json!([
        { "type": "user_message", "runId": "t", "messageId": "m", "text": PEDIDO, "status": "completed",
          "startedAt": "2026-01-01T00:00:00.000Z", "completedAt": "2026-01-01T00:00:00.000Z" },
        { "type": "command_execution", "runId": "t", "status": "completed", "title": "Ran command",
          "input": "cargo test tide", "exitCode": 0, "output": "test result: ok. 3 passed",
          "startedAt": "2026-01-01T00:00:20.000Z", "completedAt": "2026-01-01T00:00:40.000Z" },
        { "type": "assistant_message", "runId": "t", "messageId": "r", "text": RESPUESTA,
          "status": "completed", "streaming": false,
          "startedAt": "2026-01-01T00:00:44.000Z", "completedAt": "2026-01-01T00:00:48.000Z" },
    ]);
    let mut p = proyeccion(&key.thread, items);
    p.thread = json!({ "id": &*key.thread, "title": "Fix the tide chart", "projectId": "p",
        "runtimeMode": "full-access", "interactionMode": "default",
        "modelSelection": { "instanceId": "claudeAgent", "model": "claude-haiku-4-5" } })
    .into();
    p.runs.push(
        json!({ "id": "t", "ordinal": 0, "status": "completed", "userMessageId": "m",
            "startedAt": "2026-01-01T00:00:00.000Z", "completedAt": "2026-01-01T00:00:48.000Z" })
        .into(),
    );
    rt.update(|s, tx| {
        let config = crate::pruebas_compositor::config();
        s.comp.de_prueba(&key.environment, Some(config));
        s.hilos.insert(0, Abierto::quieto(key.clone(), p));
        s.poner_activo(key);
        tx.request_poll();
    });
    cuadros(&mut rt, 30);
    guardar_foto(&mut rt, nombre);
}

#[test]
#[ignore = "guarda capturas"]
fn capturas_del_sitio() {
    sacar("mac", (1240.0, 780.0));
    sacar("phone", (390.0, 844.0));
}
