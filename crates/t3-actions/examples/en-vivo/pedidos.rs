//! Aprobaciones, preguntas, lo que piden los subagentes y los secretos.

use std::collections::HashMap;

use serde_json::json;
use t3_actions::config::RuntimeMode;
use t3_actions::requests::{Decision, Questions};
use t3_actions::{Message, Requests, Selection};
use t3_state::Projection;

use crate::stage::{Outcome, Stage, heard, script, wait_for};

fn supervised(t: &Stage, selection: Selection, text: &str) -> Outcome<String> {
    let mut new = t.new_thread()?;
    new.selection = selection;
    new.runtime_mode = RuntimeMode::ApprovalRequired;
    t.server.launch(&new, Some(&Message::new(text)))?;
    Ok(new.id)
}

pub fn asks(t: &mut Stage) -> Outcome {
    let guion = Selection::new("guion", "guion");
    let steps = script(&[
        "permiso borrar-todo",
        "permiso otra-cosa",
        "permiso la-ultima",
    ]);
    let thread = supervised(t, guion.clone(), &steps)?;
    let next = |t: &Stage, old: &str| -> Outcome<t3_actions::requests::Approval> {
        let p = t.wait("pedir permiso", &thread, |p| {
            Requests::read(p)
                .approvals
                .iter()
                .any(|a| a.id != old && !a.detail.is_empty())
        })?;
        Ok(Requests::read(&p)
            .approvals
            .into_iter()
            .find(|a| a.id != old)
            .ok_or("no está")?)
    };
    let first = next(t, "")?;
    t.check(
        "aprobación: se ve qué pide",
        first.detail.contains("borrar-todo"),
    );
    println!(
        "dato  {}: opciones → {:?}",
        t.name,
        first
            .options
            .iter()
            .map(|o| (o.decision, o.label.as_str()))
            .collect::<Vec<_>>()
    );
    t.server.decide(&thread, &first, Decision::Accept, None)?;
    let second = next(t, &first.id)?;
    let again = t.server.decide(&thread, &first, Decision::Decline, None);
    t.refused("contestar otra vez algo ya contestado", again);
    t.server.decide(&thread, &second, Decision::Decline, None)?;
    let third = next(t, &second.id)?;
    t.server.decide(&thread, &third, Decision::Cancel, None)?;
    let p = t.idle(&thread)?;
    t.check(
        "aprobar, rechazar y cancelar",
        Requests::read(&p).is_empty(),
    );
    let statuses: Vec<&str> = p
        .runtime_requests
        .iter()
        .map(|r| t3_state::record::str_of(r, "status"))
        .collect();
    println!("dato  {}: cómo quedaron → {statuses:?}", t.name);

    // Preguntas, con el agente de T3 que las hace.
    let asker = Selection::new("devReplay", "question");
    let open = |p: &Projection| Requests::read(p).questions.into_iter().next();
    let ask = |t: &Stage| -> Outcome<(String, Questions)> {
        let thread = supervised(t, asker.clone(), "preguntame")?;
        let p = t.wait("preguntar", &thread, |p| open(p).is_some())?;
        Ok((thread, open(&p).ok_or("no está")?))
    };
    let (thread, asked) = ask(t)?;
    println!(
        "dato  {}: {} preguntas, se puede descartar: {}, sigue con un mensaje: {}",
        t.name,
        asked.questions.len(),
        asked.dismissible,
        asked.answered_by_message
    );
    let nothing = t.server.answer(&thread, &asked, &HashMap::new(), None);
    if asked.answers(&HashMap::new()).is_none() {
        t.refused("mandar sin contestar", nothing);
    }
    let mut given = HashMap::new();
    for (at, question) in asked.questions.iter().enumerate() {
        let mut answer = question.start();
        if at == 0 && question.free_text {
            answer.write("algo mío");
        } else {
            answer.toggle(question, 0);
        }
        given.insert(question.id.clone(), answer);
    }
    let expected = asked.answers(&given).ok_or("falta contestar")?;
    t.server.answer(&thread, &asked, &given, None)?;
    let p = t.wait("contestar", &thread, |p| {
        Requests::read(p).questions.iter().all(|q| q.id != asked.id)
    })?;
    t.check(
        "contestar preguntas",
        p.turn_items
            .iter()
            .any(|item| item["questionAnswer"]["answers"] == json!(expected)),
    );
    println!("dato  {}: lo contestado → {expected:?}", t.name);
    let (thread, asked) = ask(t)?;
    let closed = t.server.dismiss(&thread, &asked);
    if asked.dismissible {
        closed?;
        t.wait("descartar", &thread, |p| open(p).is_none())?;
        t.check("descartar preguntas", true);
    } else {
        t.refused("descartar cuando no se puede", closed);
        let run = t3_actions::Turn::read(&t.server.thread(&thread)?)
            .active
            .ok_or("sin turno")?;
        t.server.interrupt(&thread, &run)?;
        t.wait("cerrar al interrumpir", &thread, |p| open(p).is_none())?;
        t.check("interrumpir cierra la pregunta", true);
    }

    // Un subagente que pide permiso: se ve y se contesta desde el padre.
    let child = json!({ "task": script(&["permiso cosa-del-hijo", "di hijo-listo"]),
        "target": { "providerInstanceId": "guion", "model": "guion" }, "mode": "async",
        "runtimeMode": "approval-required", "title": "Hijo" });
    let parent = supervised(
        t,
        guion,
        &script(&[&format!("mcp delegate_task {child}"), "espera 6000"]),
    )?;
    let found = wait_for("que el hijo pida", || {
        let shell = t.server.shell()?;
        let rows = shell["threads"].as_array().into_iter().flatten();
        let child = rows
            .filter(|row| row["lineage"]["parentThreadId"] == *parent)
            .find(|row| !row["pendingRuntimeRequest"].is_null());
        child
            .map(|row| {
                let thread = row["id"].as_str().unwrap_or_default().to_owned();
                let requests = Requests::read(&t.server.thread(&thread)?);
                Ok((thread, row["title"] == "Hijo", requests))
            })
            .transpose()
    })?;
    let (child, named, requests) = found;
    t.check(
        "pedido de un subagente",
        named && requests.approvals[0].detail.contains("cosa-del-hijo"),
    );
    t.server
        .decide(&child, &requests.approvals[0], Decision::Accept, None)?;
    t.wait("que el hijo siga", &child, |p| {
        heard(p).contains("hijo-listo")
    })?;
    t.check(
        "contestarle al subagente",
        Requests::read(&t.server.thread(&child)?)
            .approvals
            .is_empty(),
    );
    Ok(())
}

/// Las tarjetas de secretos. El valor no tiene que aparecer nunca en el hilo.
pub fn cards(t: &mut Stage) -> Outcome {
    let value = format!("valor-{}", t3_wire::new_id());
    let one = json!({ "label": "Clave", "reason": "probar", "url": "https://example.com/x" });
    let two = json!({ "label": "Cuenta", "reason": "probar", "delivery": "file", "fields": [
        { "name": "email", "label": "Correo", "secret": false },
        { "name": "clave", "label": "Clave" },
        { "name": "extra", "label": "Extra", "optional": true } ] });
    let thread = t.thread(&[
        &format!("mcp request_secret {one}"),
        &format!("mcp request_secret {two}"),
        &format!("mcp request_secret {one}"),
        "di terminé",
    ])?;
    let mut last = String::new();
    let mut next = |t: &Stage| -> Outcome<_> {
        let p = t.wait("pedir un secreto", &thread, |p| {
            Requests::read(p).secrets.iter().any(|s| s.item != last)
        })?;
        let found = Requests::read(&p)
            .secrets
            .into_iter()
            .find(|s| s.item != last)
            .ok_or("no está")?;
        last.clone_from(&found.item);
        Ok(found)
    };
    let asked = next(t)?;
    t.check(
        "secreto: un solo campo, con su enlace",
        asked.fields.len() == 1 && asked.fields[0].hidden && asked.url.is_some(),
    );
    let empty = t.server.give_secret(&thread, &asked, &[" "]);
    t.refused("secreto vacío", empty);
    t.server.give_secret(&thread, &asked, &[&value])?;
    let asked = next(t)?;
    t.check(
        "secreto: varios campos",
        asked.fields.len() == 3 && !asked.fields[0].hidden && asked.fields[2].optional,
    );
    t.server
        .give_secret(&thread, &asked, &["alguien@example.invalid", &value])?;
    let asked = next(t)?;
    t.server.decline_secret(&thread, &asked)?;
    let p = t.idle(&thread)?;
    t.check(
        "secreto: entregado dos veces y rechazado una",
        heard(&p).contains("terminé"),
    );

    let stored = t.server.store_pasted_secret(&thread, &value)?;
    t.check(
        "clave pegada: queda en un archivo",
        std::fs::read_to_string(&stored)?.trim() == value,
    );
    let body = t
        .server
        .link()
        .session()
        .get(&t3_wire::auth::thread_path(&thread))?;
    t.check(
        "el valor no está en ninguna parte del hilo",
        !body.get().contains(&value),
    );
    let agent = std::fs::read_to_string(&stored).is_ok();
    t.check("el agente puede leer el archivo", agent);
    let _ = std::fs::remove_file(stored);
    Ok(())
}
