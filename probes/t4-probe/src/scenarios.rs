//! Los hilos de prueba. Casi todos usan agentes con guion, que no gastan ningún modelo.

use serde_json::{Value, json};
use t3_state::{Check, Command, Effect, Sent};

use crate::Outcome;
use crate::stage::{Stage, is_over, selection};

const HAIKU: &str = "claudeAgent/claude-haiku-4-5";
const GUION: &str = "guion/guion";

pub type Scenario = fn(&mut Stage) -> Outcome;

pub const ALL: &[(&str, Scenario)] = &[
    // Primero los más largos, para que todos entren en un minuto.
    ("subagente", subagente),
    ("texto-congelado", texto_congelado),
    ("muchos-cortes", muchos_cortes),
    ("largo", largo),
    ("sin-red-un-rato", sin_red_un_rato),
    ("texto-emojis", texto_emojis),
    ("herramientas-sin-fin", herramientas_sin_fin),
    ("comando-cortado", comando_cortado),
    ("comandos", comandos),
    ("archivos", archivos),
    ("busquedas", busquedas),
    ("plan-y-tareas", plan_y_tareas),
    ("aprobaciones", aprobaciones),
    ("pregunta", pregunta),
    ("interrupcion", interrupcion),
    ("cola", cola),
    ("redirigir", redirigir),
    ("segundo-plano", segundo_plano),
    ("error", error),
    ("otro-modelo", otro_modelo),
    ("bifurcacion", bifurcacion),
    ("volver-atras", volver_atras),
    ("claude-herramientas", claude_herramientas),
    ("claude-compactacion", claude_compactacion),
];

pub fn guion(steps: &str) -> String {
    format!("guion\n{}\nfin", steps.trim())
}

fn now() -> Value {
    json!({ "type": "start_immediately" })
}

fn none() -> Value {
    json!({})
}

/// Trozos de 7 unidades UTF-16: varios parten un emoji al medio.
const EMOJIS: &str = "dicta 45 7 Señal número uno: ñandú, café y corazón. 😀👩‍👩‍👧‍👦 🇦🇷 é (combinado) \\n\\nSegundo párrafo con 漢字, عربى y más emojis 🎉🎊🥳 para mover las posiciones. \\n\\nTercero: 𝕌𝕥𝕗-𝟙𝟞 fuera del plano básico 🧑🏽‍🚀🧑🏽‍🚀🧑🏽‍🚀. \\n\\nCuarto párrafo, después del corte: ¿llegó todo? ¡Sí! 🌈🦄 \\n\\n```rust\\nlet x = \"🦀\";\\n```\\n\\nQuinto y último, con acentos: áéíóú ÁÉÍÓÚ üÜ. 🏁";

fn texto_emojis(s: &mut Stage) -> Outcome {
    s.launch(GUION, &guion(EMOJIS), none())?;
    s.streaming(2)?;
    s.cut();
    s.idle(1)
}

fn texto_congelado(s: &mut Stage) -> Outcome {
    let long: String = (1..=30)
        .map(|i| format!("Párrafo {i} con ñ y 😀. \\n\\n"))
        .collect();
    s.launch(GUION, &guion(&format!("dicta 180 5 {long}")), none())?;
    s.streaming(3)?;
    // El corte por silencio tarda 15 s; el turno dura unos 25.
    let from = std::time::Instant::now();
    s.freeze();
    let link = s.link.clone();
    s.wait("la reconexión", |_| (link.connections() > 1).then_some(()))?;
    s.note(format!(
        "notó la red congelada y reconectó en {:.1?}",
        from.elapsed()
    ));
    s.idle(1)
}

fn muchos_cortes(s: &mut Stage) -> Outcome {
    // Texto en vivo y herramientas mezclados, con un corte cada poco.
    let steps: String = (1..=6)
        .map(|i| {
            format!("dicta 80 5 Tramo {i}: 🐙 va y viene, señor. \\n\\nSigue un poco más, con más texto. \\n\\nOtro párrafo 🧉 del tramo. \\n\\ny termina.\ncomando echo {i} | {i}\n")
        })
        .collect();
    s.launch(GUION, &guion(&steps), none())?;
    for _ in 0..6 {
        s.moving(3)?;
        s.cut();
        // Cada caída seguida espera más (hasta minutos). Acá se avisa que la red volvió.
        std::thread::sleep(std::time::Duration::from_millis(300));
        s.link.retry();
    }
    s.idle(1)
}

fn herramientas_sin_fin(s: &mut Stage) -> Outcome {
    s.launch("devReplay/bench-stream", "transmití", none())?;
    for _ in 0..3 {
        s.moving(6)?;
        s.cut();
    }
    s.moving(6)?;
    let run = s.running()?;
    s.command(json!({ "type": "run.interrupt", "runId": run }))?;
    s.idle(1)
}

fn sin_red_un_rato(s: &mut Stage) -> Outcome {
    let long: String = (1..=12)
        .map(|i| format!("Renglón {i}: aún así. 🚲 \\n\\n"))
        .collect();
    let steps = format!("dicta 100 6 {long}\ncomando ls | hola.txt\ndi Listo. ✅");
    s.launch(GUION, &guion(&steps), none())?;
    s.streaming(1)?;
    s.save();
    s.cuts += 1;
    // El turno termina con el cliente desconectado.
    s.proxy.down(true);
    std::thread::sleep(std::time::Duration::from_secs(8));
    s.proxy.down(false);
    s.idle(1)
}

/// La conexión muere con un comando en camino. Nunca se reenvía solo: primero se pregunta.
fn comando_cortado(s: &mut Stage) -> Outcome {
    s.launch(GUION, &guion("di Primero."), none())?;
    s.idle(1)?;
    for (turn, arrives) in [(2, true), (3, false)] {
        let client = s.link.client().ok_or("sin conexión")?;
        let message = t3_wire::new_id();
        let command = Command::new(
            "orchestration.dispatchCommand",
            json!({
                "type": "message.dispatch", "threadId": s.thread, "messageId": message,
                "createdBy": "user", "creationSource": "web", "attachments": [],
                "text": guion(&format!("di Turno {turn}, una sola vez ☝️.")), "dispatchMode": now(),
            }),
            Effect::Message {
                thread: s.thread.clone(),
                message: message.clone(),
            },
        );
        if arrives {
            s.proxy.mute();
        } else {
            s.proxy.freeze();
        }
        let sent = std::thread::scope(|scope| {
            let sending = scope.spawn(|| command.send(&client));
            std::thread::sleep(std::time::Duration::from_millis(700));
            s.cut();
            sending.join().unwrap()
        });
        if !matches!(sent, Sent::Uncertain) {
            return Err(format!("tenía que quedar en duda: {sent:?}").into());
        }
        s.link.retry();
        let client = s.link.client().ok_or("sin conexión")?;
        let found = command.check(&s.link.session())?;
        if found != (if arrives { Check::Done } else { Check::Missing }) {
            return Err(format!("llegó: {arrives}, y la consulta dijo {found:?}").into());
        }
        // Repetir el mismo commandId es inofensivo aunque ya se haya ejecutado.
        for _ in 0..2 {
            let Sent::Accepted(_) = command.send(&client) else {
                return Err("no aceptó la repetición".into());
            };
        }
        s.idle(turn)?;
        let copies = s.wait("los mensajes", |p| {
            Some(
                p.messages
                    .iter()
                    .filter(|m| m["id"] == message.as_str())
                    .count(),
            )
        })?;
        let runs = s.wait("los turnos", |p| Some(p.runs.len()))?;
        if (copies, runs) != (1, turn) {
            return Err(format!("{copies} mensajes y {runs} turnos").into());
        }
    }
    Ok(())
}

fn comandos(s: &mut Stage) -> Outcome {
    s.launch("devReplay/command-output", "corré", none())?;
    s.idle(1)?;
    s.command(json!({ "type": "thread.model-selection.set", "modelSelection": selection(GUION) }))?;
    let steps = "comando printf 'hola 🌍' | hola 🌍\ncomando-falla false | código 1\ndi Uno anduvo y otro no.";
    s.say(
        &guion(steps),
        now(),
        json!({ "modelSelection": selection(GUION) }),
    )?;
    s.idle(2)
}

fn archivos(s: &mut Stage) -> Outcome {
    let first = "edita nuevo.txt |  | uno\\ndos\\n\nedita hola.txt | hola\\n | hola, señal 📡\\n\ndi Hecho.";
    s.launch(GUION, &guion(first), none())?;
    s.idle(1)?;
    s.save();
    s.say(
        &guion("edita nuevo.txt | uno\\ndos\\n | uno\\ntres\\n\ndi Cambiado."),
        now(),
        none(),
    )?;
    s.idle(2)
}

fn busquedas(s: &mut Stage) -> Outcome {
    let steps = "piensa Miro qué hay.\nbusca ho.a | hola.txt:1:hola\nlee hola.txt | hola\nweb qué es un ñandú | Un ave grande.\nespera 300\ndi Encontré **una** línea.";
    s.launch(GUION, &guion(steps), none())?;
    s.idle(1)
}

fn plan_y_tareas(s: &mut Stage) -> Outcome {
    s.launch("devReplay/todo-list", "planificá", none())?;
    s.idle(1)?;
    s.command(json!({ "type": "thread.interaction-mode.set", "interactionMode": "plan" }))?;
    let steps =
        "plan mirar; tocar; probar\nespera 400\nplan-hecho mirar; tocar; probar\ndi Plan cumplido.";
    s.say(
        &guion(steps),
        now(),
        json!({ "modelSelection": selection(GUION) }),
    )?;
    s.idle(2)
}

fn aprobaciones(s: &mut Stage) -> Outcome {
    let steps = "permiso rm viejo.txt\npermiso rm otro.txt\ndi Pregunté dos veces.";
    s.launch(
        GUION,
        &guion(steps),
        json!({ "runtimeMode": "approval-required" }),
    )?;
    for decision in ["accept", "decline"] {
        let request = s.request()?;
        // La respuesta sale mientras el que sigue el hilo está cortado.
        s.cut();
        s.command(json!({
            "type": "runtime-request.respond", "requestId": request["id"], "decision": decision,
        }))?;
        let id = request["id"].clone();
        s.wait("la respuesta", |p| {
            p.runtime_requests
                .iter()
                .any(|r| r["id"] == id && r["status"] != "pending")
                .then_some(())
        })?;
    }
    s.idle(1)
}

fn pregunta(s: &mut Stage) -> Outcome {
    s.launch("devReplay/question", "preguntame", none())?;
    let request = s.request()?;
    s.save();
    let id = request["id"].clone();
    let questions = s.wait("la tarjeta", |p| {
        let item = p
            .turn_items
            .iter()
            .find(|i| i["type"] == "user_input_request")?;
        Some(item["questions"].clone())
    })?;
    let mut answers = json!({});
    for q in questions.as_array().into_iter().flatten() {
        let label = &q["options"][0]["label"];
        let answer = if label.is_null() {
            json!("ñandú 🪶")
        } else {
            label.clone()
        };
        answers[q["id"].as_str().unwrap_or("?")] = answer;
    }
    s.command(json!({ "type": "runtime-request.respond", "requestId": id, "answers": answers }))?;
    s.idle(1)
}

fn interrupcion(s: &mut Stage) -> Outcome {
    let long: String = (1..=40).map(|i| format!("Línea {i}. \\n\\n")).collect();
    s.launch(GUION, &guion(&format!("dicta 90 6 {long}")), none())?;
    s.streaming(2)?;
    let run = s.running()?;
    s.command(json!({ "type": "run.interrupt", "runId": run }))?;
    s.cut();
    s.idle(1)?;
    s.say(&guion("di Seguimos."), now(), none())?;
    s.idle(2)
}

fn cola(s: &mut Stage) -> Outcome {
    s.launch(
        GUION,
        &guion("di Primero.\nespera 4000\ndi Fin del primero."),
        none(),
    )?;
    s.running()?;
    let queue = || json!({ "type": "queue_after_active" });
    for text in ["di Segundo.", "di Tercero.", "di Se cancela."] {
        s.say(&guion(text), queue(), none())?;
    }
    let queued = s.wait("tres en cola", |p| {
        let q: Vec<Value> = p
            .runs
            .iter()
            .filter(|r| r["status"] == "queued")
            .map(|r| r["id"].clone())
            .collect();
        (q.len() == 3).then_some(q)
    })?;
    s.cut();
    s.command(json!({ "type": "queued-run.cancel", "runId": queued[2] }))?;
    s.command(
        json!({ "type": "queued-run.reorder", "runId": queued[1], "beforeRunId": queued[0] }),
    )?;
    s.command(json!({ "type": "queued-run.edit", "runId": queued[0], "text": guion("di Segundo, editado ✏️.") }))?;
    s.idle(3)
}

fn redirigir(s: &mut Stage) -> Outcome {
    s.launch(GUION, &guion("di Empiezo.\nespera 6000\ndi Tarde."), none())?;
    let run = s.running()?;
    s.say(
        &guion("di Cambio de rumbo."),
        json!({ "type": "restart_active", "targetRunId": run }),
        none(),
    )?;
    s.wait("el turno nuevo", |p| {
        let said = |m: &std::sync::Arc<Value>| {
            m["role"] == "assistant" && m["text"].as_str().is_some_and(|t| t.contains("rumbo"))
        };
        (p.messages.iter().any(said) && p.runs.iter().all(|r| is_over(r))).then_some(())
    })
}

fn subagente(s: &mut Stage) -> Outcome {
    s.launch("devReplay2/subagents", "delegá", none())?;
    s.wait("un subagente", |p| (!p.subagents.is_empty()).then_some(()))?;
    s.cut();
    s.idle(1)?;
    s.wait("subagentes terminados", |p| {
        p.subagents
            .iter()
            .all(|a| {
                !matches!(
                    a["status"].as_str(),
                    Some("pending" | "running" | "waiting")
                )
            })
            .then_some(())
    })
}

fn segundo_plano(s: &mut Stage) -> Outcome {
    s.launch("devReplay2/background-shell", "dejá algo corriendo", none())?;
    s.idle(1)?;
    s.save();
    // El comando sigue después del turno.
    std::thread::sleep(std::time::Duration::from_secs(5));
    Ok(())
}

fn error(s: &mut Stage) -> Outcome {
    s.launch(
        GUION,
        &guion("di Voy a fallar.\nerror se rompió a propósito 💥"),
        none(),
    )?;
    s.idle(1)?;
    s.say(
        &guion("di Ahora se muere el proceso.\nmuere"),
        now(),
        none(),
    )?;
    s.idle(2)?;
    s.say(&guion("di Volví."), now(), none())?;
    s.idle(3)
}

fn otro_modelo(s: &mut Stage) -> Outcome {
    s.launch(
        "devReplay/showcase",
        "mostrá",
        json!({ "runtimeMode": "approval-required" }),
    )?;
    let request = s.request()?;
    s.command(json!({ "type": "runtime-request.respond", "requestId": request["id"], "decision": "accept" }))?;
    s.idle(1)?;
    // Otro proveedor en el mismo hilo: T3 le pasa el contexto.
    s.say(
        &guion("di Soy otro."),
        now(),
        json!({ "modelSelection": selection(GUION) }),
    )?;
    s.idle(2)?;
    s.say(
        &guion("di Y otro más."),
        now(),
        json!({ "modelSelection": selection("guion/guion-2") }),
    )?;
    s.idle(3)?;
    s.command(json!({ "type": "thread.metadata.update", "title": "Título con ñ 🎯" }))?;
    s.command(json!({ "type": "thread.pin" }))?;
    Ok(())
}

/// El hilo que se compara es la copia, que hereda las filas del original.
fn bifurcacion(s: &mut Stage) -> Outcome {
    s.launch_unwatched(
        GUION,
        &guion("di Original 🌱.\ncomando ls | hola.txt"),
        none(),
    )?;
    let source = s.thread.clone();
    wait_server(s, &source)?;
    s.say(&guion("di Segundo turno."), now(), none())?;
    std::thread::sleep(std::time::Duration::from_secs(1));
    wait_server(s, &source)?;
    let copy = t3_wire::new_id();
    s.command(json!({
        "type": "thread.fork", "sourceThreadId": source, "targetThreadId": copy,
        "sourcePoint": { "type": "latest_stable" }, "title": "copia",
    }))?;
    s.thread = copy;
    s.watch()?;
    s.say(&guion("di Solo en la copia 🌿."), now(), none())?;
    s.idle(1)
}

fn wait_server(s: &Stage, thread: &str) -> Outcome {
    for _ in 0..80 {
        std::thread::sleep(std::time::Duration::from_millis(250));
        let body = s
            .session
            .get(&format!("/api/orchestration/threads/{thread}"))?;
        let all: Value = t3_wire::json::parse(body.get())?;
        let runs = all["projection"]["runs"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        if !runs.is_empty() && runs.iter().all(is_over) {
            return Ok(());
        }
    }
    Err("el hilo original no terminó".into())
}

fn volver_atras(s: &mut Stage) -> Outcome {
    for (i, text) in ["uno", "dos", "tres"].into_iter().enumerate() {
        let steps = guion(&format!(
            "edita paso.txt | {i} | {text}\\n\ndi Paso {text}."
        ));
        if i == 0 {
            s.launch(GUION, &steps, none())?;
        } else {
            s.say(&steps, now(), none())?;
        }
        s.idle(i + 1)?;
        std::thread::sleep(std::time::Duration::from_millis(800));
    }
    let checkpoint = s.wait("puntos de retorno", |p| {
        let mut ready: Vec<_> = p
            .checkpoints
            .iter()
            .filter(|c| c["status"] == "ready")
            .collect();
        ready.sort_by_key(|c| c["appRunOrdinal"].as_i64());
        (ready.len() >= 3).then(|| Value::clone(ready[ready.len() - 3]))
    })?;
    s.command(json!({
        "type": "checkpoint.rollback", "restoreFiles": false, "scopeId": checkpoint["scopeId"], "checkpointId": checkpoint["id"],
    }))?;
    s.wait("la vuelta atrás", |p| {
        p.runs
            .iter()
            .any(|r| r["status"] == "rolled_back")
            .then_some(())
    })?;
    let before = s.wait("turnos", |p| Some(p.runs.len()))?;
    s.say(&guion("di Otro camino."), now(), none())?;
    s.idle(before + 1)
}

/// Más turnos que la ventana: hay que pedir páginas viejas.
fn largo(s: &mut Stage) -> Outcome {
    s.launch("devReplay/bench-heavy", "turno 1", none())?;
    s.idle(1)?;
    for i in 2..=16 {
        if i % 5 == 0 {
            s.say(
                &format!("turno {i}"),
                now(),
                json!({ "modelSelection": selection("devReplay/bench-heavy") }),
            )?;
        } else {
            let steps = format!("piensa vuelta {i}\ncomando echo {i} | {i}\ndi Turno {i} 🔁.");
            s.say(
                &guion(&steps),
                now(),
                json!({ "modelSelection": selection(GUION) }),
            )?;
        }
        if i == 12 {
            s.cut();
        }
        s.idle(i)?;
    }
    s.reopen()
}

fn claude_herramientas(s: &mut Stage) -> Outcome {
    s.launch(HAIKU, "Usá la herramienta de escribir para crear nota.txt con la palabra ñandú, después corré `cat nota.txt` y contame en tres párrafos cortos qué hiciste, con un emoji.", none())?;
    s.wait("una herramienta", |p| {
        p.turn_items
            .iter()
            .any(|i| {
                matches!(
                    i["type"].as_str(),
                    Some("command_execution" | "file_change")
                )
            })
            .then_some(())
    })?;
    s.cut();
    s.idle(1)
}

fn claude_compactacion(s: &mut Stage) -> Outcome {
    s.launch(HAIKU, "Decí solo: hola", none())?;
    s.idle(1)?;
    s.say("/compact", now(), none())?;
    s.idle(2)?;
    s.save();
    s.say("Decí solo: chau", now(), none())?;
    s.idle(3)
}
