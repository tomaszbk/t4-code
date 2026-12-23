use std::sync::Arc;

use opencode_kit::model::{Message, NoticeKind};
use serde_json::{Value, json};
use t3_state::{Projection, VisibleItem};

use super::*;

fn muestra() -> Projection {
    serde_json::from_str(include_str!("../../../fixtures/items/todos.json")).unwrap()
}

fn item(p: &mut Projection, i: usize) -> &mut Value {
    Arc::make_mut(&mut p.visible_turn_items[i].item)
}

fn buscar(p: &Projection, tipo: &str) -> usize {
    p.visible_turn_items
        .iter()
        .position(|v| v.item["type"] == tipo)
        .unwrap()
}

/// Lo que se ve de un transcript, sin las marcas internas de cada edición.
fn resumen(t: &Transcript) -> Vec<String> {
    t.messages
        .iter()
        .map(|m| match m {
            Message::Assistant(a) => {
                let partes: Vec<_> = a
                    .parts
                    .iter()
                    .map(|p| match p {
                        Part::Text { text } => format!("texto {}", text.as_cow()),
                        Part::Reasoning { text, .. } => format!("razona {}", text.as_cow()),
                        Part::Tool(t) => {
                            format!(
                                "{} {:?} {} {}",
                                &*t.name,
                                t.status,
                                t.payload.input(),
                                t.payload.metadata()
                            )
                        }
                    })
                    .collect();
                format!("{} {:?} {:?} {:?}", a.id, a.completed, a.cold, partes)
            }
            Message::User { id, text } => format!("{id} usuario {}", text.as_cow()),
            Message::Notice(n) => format!("{n:?}"),
            otro => format!("{otro:?}"),
        })
        .collect()
}

/// Al día por partes tiene que dar lo mismo que armar todo de nuevo.
#[track_caller]
fn igual_que_de_cero(h: &Hilo, p: &Projection) {
    assert_eq!(resumen(&h.t), resumen(&Hilo::nuevo(p).t));
}

#[test]
fn cada_tipo_sale_en_algo() {
    let p = muestra();
    let h = Hilo::nuevo(&p);
    for tipo in t3_wire::model::TIPOS {
        let i = buscar(&p, tipo);
        let espera = p.visible_turn_items[i].item["secretStatus"] == "pending";
        if ["approval_request", "user_input_request"].contains(tipo) || espera {
            continue;
        }
        assert!(h.ranuras[i].cuantos > 0, "{tipo} no se dibuja");
    }
    assert!(h.ranuras[buscar(&p, "holograma")].cuantos > 0);
}

/// Mientras esperan se contestan al pie del hilo; resueltos, quedan en su lugar.
#[test]
fn lo_que_espera_respuesta_aparece_al_resolverse() {
    let mut p = muestra();
    for (tipo, campo, espera, listo) in [
        ("approval_request", "status", "pending", "completed"),
        ("user_input_request", "status", "pending", "cancelled"),
        ("secret_request", "secretStatus", "pending", "saved"),
    ] {
        let i = buscar(&p, tipo);
        let campos = item(&mut p, i).as_object_mut().unwrap();
        campos.remove("questionAnswer");
        campos.insert(campo.into(), espera.into());
        let mut h = Hilo::nuevo(&p);
        assert_eq!(h.ranuras[i].cuantos, 0, "{tipo}");
        item(&mut p, i)[campo] = listo.into();
        h.sync(&p);
        assert!(h.ranuras[i].cuantos > 0, "{tipo}");
        igual_que_de_cero(&h, &p);
    }
}

#[test]
fn los_ids_no_se_repiten() {
    let h = Hilo::nuevo(&muestra());
    let mut ids: Vec<_> = h.t.messages.iter().map(|m| m.id().to_owned()).collect();
    let antes = ids.len();
    ids.sort();
    ids.dedup();
    assert_eq!(ids.len(), antes);
}

#[test]
fn sin_cambios_no_hace_nada() {
    let p = muestra();
    let mut h = Hilo::nuevo(&p);
    let v = h.version();
    assert_eq!(h.sync(&p.clone()), NADA);
    assert_eq!(h.version(), v);
}

#[test]
fn el_texto_en_vivo_agrega_solo_lo_nuevo() {
    let mut p = muestra();
    for tipo in ["assistant_message", "reasoning"] {
        let i = buscar(&p, tipo);
        *item(&mut p, i) = {
            let mut v = (*p.visible_turn_items[i].item).clone();
            v["status"] = "running".into();
            v["streaming"] = true.into();
            v["text"] = "".into();
            v
        };
        let mut h = Hilo::nuevo(&p);
        let m = h.ranuras[i].desde;
        let mut texto = String::new();
        for pedazo in ["Hola ", "ñandú 🌊", "\n\n- uno", "\n- dos"] {
            texto.push_str(pedazo);
            item(&mut p, i)["text"] = texto.clone().into();
            let rev = h.t.structural_rev();
            assert_eq!(h.sync(&p), m, "{tipo}");
            assert_eq!(
                h.t.structural_rev(),
                rev,
                "rearmó el índice por un pedazo de {tipo}"
            );
            igual_que_de_cero(&h, &p);
            if tipo == "assistant_message" {
                let prueba = h.t.text_append_proof(m, 0);
                assert!(
                    prueba.is_some(),
                    "session-view perdió la prueba de que solo creció"
                );
            }
        }
        // Termina.
        item(&mut p, i)["streaming"] = false.into();
        item(&mut p, i)["status"] = "completed".into();
        assert_eq!(h.sync(&p), m);
        igual_que_de_cero(&h, &p);
    }
}

#[test]
fn una_correccion_reemplaza_el_texto() {
    let mut p = muestra();
    let i = buscar(&p, "assistant_message");
    item(&mut p, i)["streaming"] = true.into();
    item(&mut p, i)["status"] = "running".into();
    let mut h = Hilo::nuevo(&p);
    item(&mut p, i)["text"] = "Otra cosa".into();
    assert_eq!(h.sync(&p), h.ranuras[i].desde);
    igual_que_de_cero(&h, &p);
}

#[test]
fn una_herramienta_que_avanza() {
    let mut p = muestra();
    let i = buscar(&p, "command_execution");
    item(&mut p, i)["status"] = "running".into();
    item(&mut p, i)["output"] = Value::Null;
    let mut h = Hilo::nuevo(&p);
    let vista = h.version();
    item(&mut p, i)["status"] = "completed".into();
    item(&mut p, i)["output"] = "listo".into();
    let desde = h.sync(&p);
    assert_eq!(desde, h.ranuras[i].desde);
    assert_eq!(h.cambio_desde(vista), Some(desde));
    assert_eq!(h.cambio_desde(h.version()), Some(h.t.messages.len()));
    igual_que_de_cero(&h, &p);
}

#[test]
fn filas_que_entran_salen_y_se_esconden() {
    let entera = muestra();
    let mut p = entera.clone();
    p.visible_turn_items.truncate(10);
    let mut h = Hilo::nuevo(&p);
    // De a una al final, como en vivo.
    for v in &entera.visible_turn_items[10..] {
        p.visible_turn_items.push(v.clone());
        h.sync(&p);
    }
    igual_que_de_cero(&h, &p);
    // Una en el medio.
    let nueva =
        json!({"id": "nueva", "type": "system_notice", "status": "completed", "message": "Hola"});
    let fila = VisibleItem {
        item: Arc::new(nueva),
        ..p.visible_turn_items[20].clone()
    };
    p.visible_turn_items.insert(20, fila);
    h.sync(&p);
    igual_que_de_cero(&h, &p);
    // Se van.
    p.visible_turn_items.drain(18..30);
    h.sync(&p);
    igual_que_de_cero(&h, &p);
    // Un pedido de detenerse desaparece cuando se cumple.
    let i = buscar(&p, "run_interrupt_request");
    item(&mut p, i)["status"] = "completed".into();
    h.sync(&p);
    igual_que_de_cero(&h, &p);
    p.visible_turn_items.clear();
    h.sync(&p);
    assert!(h.t.messages.is_empty());
}

#[test]
fn los_archivos_quedan_en_su_pedido() {
    let p = muestra();
    let h = Hilo::nuevo(&p);
    let i = buscar(&p, "checkpoint");
    let pedido = p.visible_turn_items[..i]
        .iter()
        .rfind(|v| v.item["type"] == "user_message")
        .unwrap();
    let archivos = h.archivos(pedido.item["id"].as_str().unwrap());
    assert_eq!(archivos.len(), 3);
    assert_eq!(
        (archivos[0].estado, archivos[1].estado, archivos[2].estado),
        ("modified", "added", "deleted")
    );
}

/// Un turno que despertó un subagente no tiene pedido: sus archivos van con el de antes. Y la
/// herramienta que lanzó a uno de otra computadora no se repite al lado de su fila.
#[test]
fn un_turno_despertado() {
    let mut p = muestra();
    let suelto = |i: usize, turno: &str, mut item: Value| {
        item["id"] = format!("i-{i}").into();
        item["threadId"] = "h".into();
        item["runId"] = turno.into();
        item["ordinal"] = i.into();
        for c in ["createdAt", "startedAt", "completedAt", "updatedAt"] {
            item[c] = "2026-01-01T00:00:00.000Z".into();
        }
        if item["status"].is_null() {
            item["status"] = "completed".into();
        }
        let v = json!({ "id": format!("v-{i}"), "position": i, "threadId": "h",
            "visibility": "local", "sourceThreadId": "h", "sourceItemId": item["id"], "item": item });
        serde_json::from_value::<VisibleItem>(v).unwrap()
    };
    let lanza = |estado: &str| {
        json!({ "type": "dynamic_tool", "status": estado, "input": {},
                                       "toolName": "mcp__t3-code__delegate_task" })
    };
    let todos = [
        (
            "t1",
            json!({ "type": "user_message", "text": "Hacelo", "messageId": "m" }),
        ),
        ("t1", lanza("completed")),
        ("t1", lanza("failed")),
        (
            "t1",
            json!({ "type": "subagent", "subagentId": "tarea", "driver": "remote", "prompt": "x",
            "providerInstanceId": "codex",
            "remoteChild": { "environmentId": "b", "label": "Torre", "threadId": "lejos" } }),
        ),
        (
            "t2",
            json!({ "type": "notification", "summary": "Terminó", "outcome": "completed",
            "source": { "kind": "delegated_task", "taskIds": ["tarea"] } }),
        ),
        (
            "t2",
            json!({ "type": "checkpoint", "checkpointId": "c", "files": [
            { "path": "a.rs", "kind": "modified", "additions": 1, "deletions": 0 }] }),
        ),
    ];
    let todos = todos.into_iter().enumerate();
    p.visible_turn_items = todos.map(|(i, (t, item))| suelto(i, t, item)).collect();
    let h = Hilo::nuevo(&p);
    let dice = resumen(&h.t).join("\n");
    assert_eq!(
        dice.matches("delegate_task").count(),
        1,
        "la que falló sí: {dice}"
    );
    let vuelve = h.t.messages.iter().find_map(|m| match m {
        Message::Notice(n) => match &n.kind {
            NoticeKind::Finished(f) => f.child.as_deref(),
            _ => None,
        },
        _ => None,
    });
    assert_eq!(vuelve, Some("lejos"));
    let descansos =
        h.t.messages
            .iter()
            .filter(|m| m.id().ends_with("#descanso"));
    assert_eq!(descansos.count(), 1);
    assert_eq!(h.archivos("i-0").len(), 1);
}

#[test]
fn un_item_roto_no_rompe_el_hilo() {
    for raro in [
        json!(null),
        json!({"type": 3}),
        json!({"type": "todo_list", "steps": "no"}),
        json!({"type": "user_message"}),
    ] {
        let mut p = muestra();
        p.visible_turn_items.truncate(1);
        p.visible_turn_items[0].item = Arc::new(raro);
        Hilo::nuevo(&p);
    }
}

#[test]
fn el_turno_en_marcha_lleva_su_fila() {
    let marcas = |h: &Hilo| -> Vec<usize> {
        let marca = |m: &Message| m.id().ends_with(TRABAJANDO);
        (0..h.t.messages.len())
            .filter(|i| marca(&h.t.messages[*i]))
            .collect()
    };
    let mut p = muestra();
    let mut h = Hilo::nuevo(&p);
    assert_eq!(marcas(&h), [0; 0]);
    let i = p
        .visible_turn_items
        .iter()
        .rposition(|v| v.item["type"] == "user_message" && v.item["runId"].is_string())
        .unwrap();
    let turno = p.visible_turn_items[i].item["runId"].clone();
    let r = p.runs.iter().position(|r| r["id"] == turno).unwrap();
    let estado = |p: &mut Projection, e: &str| {
        let run = Arc::make_mut(&mut p.runs[r]);
        run["status"] = e.into();
        run["startedAt"] = "2026-01-02T03:04:05.000Z".into();
    };
    estado(&mut p, "running");
    h.sync(&p);
    igual_que_de_cero(&h, &p);
    assert_eq!(h.trabaja_desde(), ms("2026-01-02T03:04:05.000Z"));
    let m = marcas(&h);
    assert_eq!(m.len(), 1);
    assert!(matches!(h.t.messages[m[0] - 1], Message::User { .. }));
    // Lo que llega después no la mueve ni rearma desde el principio.
    let version = h.version();
    let otro = VisibleItem {
        item: Arc::new(json!({"id": "x", "type": "system_notice", "message": "Hola"})),
        ..p.visible_turn_items[i].clone()
    };
    p.visible_turn_items.push(otro);
    let fin = h.t.messages.len();
    assert_eq!(h.sync(&p), fin);
    assert_eq!(h.cambio_desde(version), Some(fin));
    assert_eq!(marcas(&h), m);
    estado(&mut p, "completed");
    h.sync(&p);
    igual_que_de_cero(&h, &p);
    assert_eq!(marcas(&h), [0; 0]);
    assert_eq!(h.trabaja_desde(), None);
}

#[test]
fn un_pedido_que_cita() {
    let ref_ = "[Hola, esto](t3-context://v1/response/response_m-1)";
    assert_eq!(
        sin_cita(&format!("{ref_} ¿por qué?")),
        (Some("Hola, esto"), "¿por qué?")
    );
    for otro in [
        "¿por qué?",
        "[a](https://b.c) d",
        "[a](t3-context://v1/thread/t) d",
    ] {
        assert_eq!(sin_cita(otro), (None, otro));
    }

    let mut p = muestra();
    let n = buscar(&p, "user_message");
    let i = item(&mut p, n);
    i["text"] = format!("{ref_} ¿por qué?").into();
    let id = i["id"].as_str().unwrap().to_owned();
    let t = Hilo::nuevo(&p).t;
    let en = t.messages.iter().position(|m| m.id() == id).unwrap();
    assert!(matches!(&t.messages[en], Message::User { text, .. } if text.as_cow() == "¿por qué?"));
}

/// Los títulos son los de `providerErrorPresentation`, de T3.
#[test]
fn que_dice_un_error_del_proveedor() {
    let otra = |max: Value| json!({"attempt": 2, "maxAttempts": max, "retryDelayMs": 1000});
    let una = json!({"attempt": 1, "maxAttempts": null, "retryDelayMs": null});
    for (clase, titulo, estado, retry, dice) in [
        (
            "unknown",
            json!(null),
            "failed",
            json!(null),
            "Provider error",
        ),
        (
            "unknown",
            json!("  "),
            "failed",
            json!(null),
            "Provider error",
        ),
        (
            "unknown",
            json!(" Se cayó "),
            "failed",
            json!(null),
            "Se cayó",
        ),
        (
            "usage_limit",
            json!("Se cayó"),
            "failed",
            json!(null),
            "Usage limit reached",
        ),
        (
            "unknown",
            json!("Se cayó"),
            "failed",
            una.clone(),
            "Provider error after 1 retry",
        ),
        (
            "usage_limit",
            json!(null),
            "failed",
            otra(json!(5)),
            "Usage limit reached after 2/5 retries",
        ),
        (
            "unknown",
            json!(null),
            "cancelled",
            otra(json!(null)),
            "Provider retry stopped (2)",
        ),
        (
            "unknown",
            json!(null),
            "completed",
            otra(json!(5)),
            "Provider recovered (2/5 retries)",
        ),
        (
            "unknown",
            json!(null),
            "completed",
            una,
            "Provider recovered (1 retry)",
        ),
    ] {
        let mut p = muestra();
        let i = buscar(&p, "error");
        p.visible_turn_items = vec![p.visible_turn_items[i].clone()];
        let campos = item(&mut p, 0);
        campos["title"] = titulo;
        campos["status"] = estado.into();
        campos["retry"] = retry;
        campos["failure"] = json!({"class": clase, "message": "El motivo"});
        let h = Hilo::nuevo(&p);
        match &h.t.messages[0] {
            Message::Assistant(a) => {
                let falla = a.failure().unwrap();
                assert_eq!(falla.body.as_deref(), Some(dice));
                assert_eq!(&*falla.message, "El motivo");
            }
            Message::Notice(n) => assert_eq!(n.kind, NoticeKind::Text(dice.into())),
            otro => panic!("{otro:?}"),
        }
    }
}

#[test]
fn html_render_acepta_sobres_mcp_execute_y_rechaza_errores() {
    for (herramienta, salida, esperado) in [
        (
            "mcp__t3-code__html_render",
            json!({"htmlRender": {"attachmentId": "a1", "title": "Grafico", "height": 300}}),
            Some("a1"),
        ),
        (
            "t3-code.html_render",
            json!({"structuredContent": {"htmlRender": {"attachmentId": "a2", "title": "Tabla"}}}),
            Some("a2"),
        ),
        (
            "execute",
            json!({"content": [{"type": "text", "text": "{\"htmlRender\":{\"attachmentId\":\"a3\",\"title\":\"CodeMode\"}}"}]}),
            Some("a3"),
        ),
        (
            "mcp__t3-code__html_render",
            json!({"isError": true, "htmlRender": {"attachmentId": "a4", "title": "Fallo"}}),
            None,
        ),
    ] {
        let mut p = muestra();
        let mut v = p.visible_turn_items[0].clone();
        v.source_item_id = "h1".into();
        v.item = Arc::new(json!({
            "id": "h1",
            "threadId": "t1",
            "type": "dynamic_tool",
            "status": "completed",
            "toolName": herramienta,
            "output": salida,
            "updatedAt": "2026-01-01T00:00:00Z",
        }));
        p.visible_turn_items = vec![v];
        let h = Hilo::nuevo(&p);
        let texto = match &h.t.messages[0] {
            Message::Assistant(a) => match a.parts.first() {
                Some(Part::Text { text }) => Some(text.as_cow().into_owned()),
                _ => None,
            },
            _ => None,
        };
        match esperado {
            Some(id) => {
                let t = texto.expect("debia emitir bloque t4-host");
                assert!(t.starts_with("~~~~~~~~t4-host\nhtml:"), "{t}");
                assert!(t.contains(&format!("\"id\":\"{id}\"")), "{t}");
            }
            None => assert!(texto.is_none(), "error no debe emitir tarjeta: {texto:?}"),
        }
    }
}

#[test]
fn adjuntos_de_respuesta_e_imagenes_de_herramienta_se_mapean() {
    let mut p = muestra();
    let base = p.visible_turn_items[0].clone();
    let mut v1 = base.clone();
    v1.source_item_id = "a1".into();
    v1.item = Arc::new(json!({
        "id": "a1",
        "threadId": "t1",
        "type": "assistant_message",
        "status": "completed",
        "streaming": false,
        "text": "Aca va",
        "attachments": [{
            "type": "image", "id": "img-1", "name": "foto", "mimeType": "image/jpeg", "sizeBytes": 100
        }],
        "updatedAt": "2026-01-01T00:00:00Z",
    }));
    let mut v2 = base;
    v2.source_item_id = "d1".into();
    v2.item = Arc::new(json!({
        "id": "d1",
        "threadId": "t1",
        "type": "dynamic_tool",
        "status": "completed",
        "toolName": "preview_screenshot",
        "output": {"content": [{"type": "image", "mimeType": "image/png"}]},
        "updatedAt": "2026-01-01T00:00:01Z",
    }));
    p.visible_turn_items = vec![v1, v2];
    let h = Hilo::nuevo(&p);
    let Message::Assistant(a) = &h.t.messages[0] else {
        panic!("esperaba respuesta");
    };
    let Some(Part::Text { text }) = a.parts.first() else {
        panic!("esperaba texto");
    };
    assert!(
        text.as_cow().contains("/__t3_att__/t1/img-1/foto.jpg"),
        "{}",
        text.as_cow()
    );
    let Message::Assistant(d) = &h.t.messages[1] else {
        panic!("esperaba herramienta");
    };
    let Some(Part::Tool(t)) = d.parts.first() else {
        panic!("esperaba Part::Tool");
    };
    let files = t.files();
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].media.as_deref(), Some("t3-tool-img|t1|d1|0"));
}
