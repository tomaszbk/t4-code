//! «Worked for»: lo que hizo un turno queda plegado abajo de una fila, y se ve todo al abrirla.

use serde_json::{Value, json};

use crate::medir::Banco;
use crate::pruebas::{cuadros, proyeccion};
use crate::pruebas_compositor::abierta;

fn hora(s: u32) -> String {
    format!("2026-01-01T00:{:02}:{:02}.000Z", s / 60, s % 60)
}

/// Un ítem de ese turno, entre esos dos segundos.
fn item(turno: &str, desde: u32, hasta: u32, mut que: Value) -> Value {
    que["runId"] = turno.into();
    que["startedAt"] = hora(desde).into();
    que["completedAt"] = hora(hasta).into();
    if que["status"].is_null() {
        que["status"] = "completed".into();
    }
    que
}

fn comando(turno: &str, desde: u32, hasta: u32, dice: &str) -> Value {
    let que = json!({ "type": "command_execution", "input": dice, "output": "", "exitCode": 0 });
    item(turno, desde, hasta, que)
}

fn dice(turno: &str, en: u32, texto: &str) -> Value {
    let que = json!({ "type": "assistant_message", "text": texto, "streaming": false,
                      "messageId": format!("m-{en}") });
    item(turno, en, en + 1, que)
}

fn subagente(turno: &str, estado: &str, hijo: &str) -> Value {
    let que = json!({ "type": "subagent", "status": estado, "subagentId": format!("s-{hijo}"),
        "driver": "codex", "providerInstanceId": "codex", "childThreadId": hijo,
        "title": format!("Revisar {hijo}"), "prompt": "Mirá esto", "result": "Está bien" });
    item(turno, 20, 40, que)
}

const FINAL: &str = "Quedó andando: el subagente revisó los cambios y no encontró nada, y las \
                     pruebas pasan todas en las dos computadoras que hay para probar.";

/// Un pedido, un subagente que vuelve cuando el turno ya terminó, y el turno que despierta.
fn despertado(estado: &str) -> Value {
    let pedido = json!({ "type": "user_message", "text": "Hacelo", "messageId": "m" });
    let aviso = json!({ "type": "notification", "summary": "Terminó", "outcome": "completed",
        "source": { "kind": "subagent", "childThreadId": "hijo", "taskIds": ["s-hijo"] } });
    json!([
        item("t1", 0, 0, pedido),
        dice("t1", 5, "Primero miro cómo está"),
        comando("t1", 10, 15, "ls crates"),
        subagente("t1", estado, "hijo"),
        dice("t1", 59, "Espero al subagente."),
        item("t2", 300, 300, aviso),
        comando("t2", 305, 310, "cargo test"),
        dice("t2", 329, FINAL),
    ])
}

fn se_ve(rt: &Banco, que: &str) -> bool {
    let mut todos = rt.runtime().elements().into_iter();
    let en = |t: &Option<String>| t.as_deref().is_some_and(|t| t.contains(que));
    todos.any(|e| en(&e.label) || en(&e.text))
}

fn tocar(rt: &mut Banco, que: &str) {
    let todos = rt.runtime().elements();
    let e = todos
        .iter()
        .find(|e| e.label.as_deref().is_some_and(|l| l.starts_with(que)));
    let [x, y, _, alto] = e.unwrap_or_else(|| panic!("no está {que}")).rect;
    let (x, y) = (x + 20.0, y + alto / 2.0);
    let r = rt.runtime_mut();
    r.pointer_move(x, y);
    r.pointer_down(x, y);
    r.pointer_up(x, y);
    cuadros(rt, 40);
}

#[test]
fn se_pliega_todo_junto_y_al_abrirlo_esta_todo() {
    let mut rt = abierta(proyeccion("h", despertado("completed")));
    cuadros(&mut rt, 10);
    // Los dos turnos son un solo trabajo, sin contar la espera.
    assert!(se_ve(&rt, "Worked for 1m 30s"));
    let adentro = ["Primero miro", "Espero al subagente", "Revisar hijo"];
    for que in adentro {
        assert!(!se_ve(&rt, que), "{que}");
    }
    assert!(se_ve(&rt, "Quedó andando"));
    tocar(&mut rt, "Worked for");
    for que in adentro {
        assert!(se_ve(&rt, que), "{que}");
    }
    tocar(&mut rt, "Worked for");
    assert!(!se_ve(&rt, "Primero miro"));
}

#[test]
fn un_subagente_que_sigue_no_se_esconde() {
    for estado in ["running", "failed"] {
        let rt = abierta(proyeccion("h", despertado(estado)));
        assert!(se_ve(&rt, "Revisar hijo"), "{estado}");
        assert!(!se_ve(&rt, "Primero miro"));
    }
}
