//! Turnos, cola y adjuntos.

use serde_json::json;
use t3_actions::messages::Edit;
use t3_actions::{
    Attachment, Delivery, Message, Selection, SendNow, Turn, Upload, attachments,
    config::InteractionMode, config::RuntimeMode,
};
use t3_state::Projection;
use t3_state::record::str_of;

use crate::stage::{Outcome, Stage, heard, said, script};

pub fn turns(t: &mut Stage) -> Outcome {
    let long = ["di empiezo", "espera 15000", "di fin"];
    let thread = t.thread(&long)?;
    let p = t.running(&thread)?;
    let turn = Turn::read(&p);
    t.check("trabajando: se puede interrumpir", turn.can_interrupt);
    t.check("trabajando: se puede redirigir", turn.can_steer);

    let steer = Message {
        delivery: turn.delivery(Delivery::Steer, false),
        ..Message::new(script(&["di redirigido"]))
    };
    t.server.send(&thread, &steer)?;
    let p = t.idle(&thread)?;
    t.check(
        "redirigir: contesta lo nuevo sin esperar lo viejo",
        heard(&p).contains("redirigido"),
    );
    t.check("redirigir: el mensaje está una vez", said(&p).len() == 2);
    t.check(
        "sin trabajar: enviar es directo",
        Turn::read(&p).delivery(Delivery::Steer, false) == Delivery::Auto,
    );

    t.server.send(&thread, &Message::new(script(&long)))?;
    let turn = Turn::read(&t.running(&thread)?);
    let run = turn.active.clone().ok_or("no hay turno")?;
    let queued = Message {
        delivery: Delivery::Queue,
        ..Message::new(script(&["di soltado"]))
    };
    t.server.send(&thread, &queued)?;
    t.server.interrupt(&thread, &run)?;
    let p = t.wait("interrumpir", &thread, |p| Turn::read(p).active.is_none())?;
    let turn = Turn::read(&p);
    t.check(
        "interrumpir: el turno quedó cortado",
        p.runs
            .iter()
            .any(|r| str_of(r, "id") == run && str_of(r, "status") == "interrupted"),
    );
    t.check(
        "interrumpir: la cola queda detenida",
        turn.held && turn.queue.len() == 1,
    );
    // El guion no sabe retomar una sesión: no se ofrece, y lo que sale es soltar la cola.
    t.check(
        "interrumpir: seguir no se ofrece si el agente no sabe",
        turn.resumable.is_none() && turn.can_resume,
    );
    let again = t.server.interrupt(&thread, &run);
    t.refused("interrumpir lo que ya paró", again);

    // Mandado igual, el servidor lo entiende como "seguir" y el turno falla con ese motivo.
    t.server.continue_run(&thread, &run)?;
    let p = t.wait("seguir", &thread, |p| {
        p.runs.iter().any(|r| {
            str_of(r, "manualContinuationOfRunId") == run && str_of(r, "status") == "failed"
        })
    })?;
    t.check(
        "seguir: el servidor confirma que este agente no sabe",
        serde_json::to_string(&p.turn_items)?.contains("cannot resume without a new message"),
    );
    t.server.resume_queue(&thread)?;
    t.wait("soltar la cola", &thread, |p| heard(p).contains("soltado"))?;
    t.check("soltar la cola", true);
    t.idle(&thread)?;

    t.server
        .set_runtime_mode(&thread, RuntimeMode::ApprovalRequired)?;
    t.server
        .set_interaction_mode(&thread, InteractionMode::Plan)?;
    let p = t.server.thread(&thread)?;
    t.check(
        "modo de permisos y modo plan",
        str_of(&p.thread, "runtimeMode") == "approval-required"
            && str_of(&p.thread, "interactionMode") == "plan",
    );
    let empty = t.server.send(&thread, &Message::new("  "));
    t.refused("mensaje vacío", empty);
    let nowhere = t.server.send("no-existe", &Message::new("hola"));
    t.refused("hilo que no existe", nowhere);
    // Sin turno ni nada de fondo no hay qué parar: el servidor lo acepta igual o lo explica.
    println!(
        "dato  {}: parar sin trabajo → {:?}",
        t.name,
        t.server.stop_background(&thread).map(|_| "aceptado")
    );
    Ok(())
}

/// Un subagente y un comando que siguen por su cuenta.
pub fn background(t: &mut Stage) -> Outcome {
    let replay = |t: &Stage, model: &str| -> Outcome<String> {
        let mut new = t.new_thread()?;
        new.selection = Selection::new("devReplay2", model);
        t.server.launch(&new, Some(&Message::new("dale")))?;
        Ok(new.id)
    };
    let shell = replay(t, "background-shell")?;
    let live = |p: &Projection| {
        p.provider_threads.iter().any(|one| {
            one["pendingBackgroundTasks"]
                .as_array()
                .is_some_and(|all| !all.is_empty())
        })
    };
    t.wait("algo de fondo", &shell, live)?;
    t.server.stop_background(&shell)?;
    t.wait("parar lo de fondo", &shell, |p| !live(p))?;
    t.check("parar lo de fondo", true);

    let child = json!({ "task": script(&["espera 30000"]),
        "target": { "providerInstanceId": "guion", "model": "guion" }, "mode": "async", "title": "Hijo" });
    let parent = t.thread(&[&format!("mcp delegate_task {child}"), "espera 30000"])?;
    let p = t.wait("lanzar un subagente", &parent, |p| {
        p.subagents
            .iter()
            .any(|one| str_of(one, "status") == "running")
    })?;
    let one = &p.subagents[0];
    let own = str_of(one, "childThreadId").to_string();
    t.running(&own)?;
    t.server.stop_subagent(&parent, str_of(one, "id"))?;
    t.wait("parar el subagente", &own, |p| {
        Turn::read(p).active.is_none()
    })?;
    let p = t.server.thread(&parent)?;
    t.check(
        "parar un subagente no para al que lo lanzó",
        Turn::read(&p).active.is_some(),
    );
    println!(
        "dato  {}: el subagente quedó → {}",
        t.name,
        str_of(&p.subagents[0], "status")
    );
    let gone = t.server.stop_subagent(&parent, "no-existe");
    t.refused("parar un subagente que no está", gone);
    t.server.interrupt(
        &parent,
        Turn::read(&p).active.as_deref().ok_or("sin turno")?,
    )?;
    Ok(())
}

pub fn queue(t: &mut Stage) -> Outcome {
    let thread = t.thread(&["di ocupado", "espera 14000"])?;
    t.running(&thread)?;
    for name in ["uno", "dos", "tres", "cuatro"] {
        let message = Message {
            delivery: Delivery::Queue,
            ..Message::new(script(&[&format!("di dije-{name}")]))
        };
        t.server.send(&thread, &message)?;
    }
    let read = |t: &Stage| -> Outcome<Turn> { Ok(Turn::read(&t.server.thread(&thread)?)) };
    let names = |turn: &Turn| -> Vec<String> {
        turn.queue
            .iter()
            .map(|q| q.text.lines().nth(1).unwrap_or("").replace("di dije-", ""))
            .collect()
    };
    let turn = read(t)?;
    t.check(
        "poner en cola: cuatro, en orden",
        names(&turn) == ["uno", "dos", "tres", "cuatro"],
    );

    let before = turn.move_up(2).flatten().map(str::to_string);
    t.server
        .move_queued(&thread, &turn.queue[2].run, before.as_deref())?;
    let turn = read(t)?;
    t.check(
        "subir un lugar",
        names(&turn) == ["uno", "tres", "dos", "cuatro"],
    );
    let after = turn.move_down(2).ok_or("no baja")?.map(str::to_string);
    t.server
        .move_queued(&thread, &turn.queue[2].run, after.as_deref())?;
    let turn = read(t)?;
    t.check(
        "bajar al final",
        names(&turn) == ["uno", "tres", "cuatro", "dos"],
    );

    let edit = Edit {
        text: script(&["di dije-editado"]),
        ..Edit::default()
    };
    t.server.edit_queued(&thread, &turn.queue[1].run, &edit)?;
    t.server.cancel_queued(&thread, &turn.queue[2].run)?;
    let turn = read(t)?;
    t.check(
        "editar y cancelar",
        names(&turn) == ["uno", "editado", "dos"],
    );
    let gone = t.server.edit_queued(&thread, "no-existe", &edit);
    t.refused("editar uno que no está", gone);

    let active = turn.active.clone().ok_or("no hay turno")?;
    t.check(
        "enviar ya entra en el turno",
        turn.queue[2].send_now == Some(SendNow::Steer),
    );
    t.server
        .promote_queued(&thread, &turn.queue[2].run, &active)?;
    let p = t.wait("enviar ya", &thread, |p| heard(p).contains("dije-dos"))?;
    t.check("enviar ya: pasó antes que los otros", {
        let text = heard(&p);
        let at = |name: &str| text.find(name).unwrap_or(usize::MAX);
        at("dije-dos") < at("dije-uno")
    });
    let p = t.wait("vaciar la cola", &thread, |p| {
        heard(p).contains("dije-editado")
    })?;
    t.check(
        "la cola sale sola y sin lo cancelado",
        heard(&p).contains("dije-uno") && !heard(&p).contains("dije-cuatro"),
    );
    t.idle(&thread)?;

    // Con la cola detenida: soltar uno, y después todo.
    t.server
        .send(&thread, &Message::new(script(&["espera 14000"])))?;
    let turn = Turn::read(&t.running(&thread)?);
    for name in ["cinco", "seis", "siete"] {
        let message = Message {
            delivery: Delivery::Queue,
            ..Message::new(script(&[&format!("di dije-{name}")]))
        };
        t.server.send(&thread, &message)?;
    }
    t.server
        .interrupt(&thread, turn.active.as_deref().ok_or("no hay turno")?)?;
    let p = t.wait("interrumpir", &thread, |p| Turn::read(p).active.is_none())?;
    let turn = Turn::read(&p);
    t.check(
        "detenida: se puede enviar uno",
        turn.queue[1].send_now == Some(SendNow::Start),
    );
    t.server.start_queued(&thread, &turn.queue[1].run)?;
    t.wait("enviar uno", &thread, |p| heard(p).contains("dije-seis"))?;
    t.server.resume_queue(&thread)?;
    let p = t.wait("soltar la cola", &thread, |p| {
        heard(p).contains("dije-cinco") && heard(p).contains("dije-siete")
    })?;
    t.check("enviar uno y soltar la cola", !Turn::read(&p).held);
    Ok(())
}

/// Un PNG de 1×1.
const PIXEL: &[u8] = &[
    0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, 0, 0, 0, 0x0d, b'I', b'H', b'D', b'R', 0, 0, 0,
    1, 0, 0, 0, 1, 8, 6, 0, 0, 0, 0x1f, 0x15, 0xc4, 0x89, 0, 0, 0, 0x0a, b'I', b'D', b'A', b'T',
    0x78, 0x9c, 0x63, 0, 1, 0, 0, 5, 0, 1, 0x0d, 0x0a, 0x2d, 0xb4, 0, 0, 0, 0, b'I', b'E', b'N',
    b'D', 0xae, 0x42, 0x60, 0x82,
];

fn download(url: &str) -> Outcome<Vec<u8>> {
    Ok(ureq::get(url).call()?.body_mut().read_to_vec()?)
}

pub fn attachments(t: &mut Stage) -> Outcome {
    let max = attachments::max_file_bytes(&t.config);
    t.check(
        "el servidor anuncia el tope",
        max >= attachments::MAX_FILE_BYTES,
    );
    let png = Upload::bytes("punto.png", None, PIXEL);
    let image = t
        .server
        .upload(&png, &mut &PIXEL[..], max, &mut |_, _| true)?;

    let body: Vec<u8> = (0..3_000_000u32).map(|n| (n % 251) as u8).collect();
    let path = std::path::Path::new(&t.root).join("ñandú grande.bin");
    std::fs::write(&path, &body)?;
    let mut seen = Vec::new();
    let file = t
        .server
        .upload_file(&Upload::file(&path)?, max, &mut |sent, total| {
            seen.push((sent, total));
            true
        })?;
    t.check(
        "progreso: crece hasta el total",
        seen.len() > 5 && seen.is_sorted() && seen.last() == Some(&(3_000_000, 3_000_000)),
    );

    let thread = t.thread(&["di listo"])?;
    t.idle(&thread)?;
    let message = Message {
        attachments: vec![image.clone(), file.clone()],
        ..Message::new("miralos")
    };
    t.server.send(&thread, &message)?;
    let p = t.idle(&thread)?;
    let sent = p
        .messages
        .iter()
        .find(|m| str_of(m, "id") == message.id)
        .ok_or("no está")?;
    let there = Attachment::all(&sent["attachments"]);
    // El servidor les pone otro id al recibirlos.
    let brief = |all: &[Attachment]| -> Vec<_> {
        all.iter()
            .map(|one| (one.kind.clone(), one.name.clone(), one.size))
            .collect()
    };
    t.check(
        "mandar con adjuntos",
        brief(&there) == brief(&[image, file]),
    );
    let url = t.server.attachment_url(&there[0].id)?;
    t.check("ver una imagen recibida", download(&url.url)? == PIXEL);
    println!(
        "dato  {}: medidas {:?}, vence en {} min",
        t.name,
        url.size,
        (url.expires_at - crate::stage::now()) / 60_000
    );
    let url = t.server.attachment_url(&there[1].id)?;
    t.check(
        "bajar un archivo recibido, igual byte a byte",
        download(&url.url)? == body,
    );

    let spare = t
        .server
        .upload(&png, &mut &PIXEL[..], max, &mut |_, _| true)?;
    t.server.discard_upload(&spare.id)?;
    let gone = t.server.attachment_url(&spare.id);
    t.refused("borrar lo que no se mandó", gone);
    let cancelled = t
        .server
        .upload_file(&Upload::file(&path)?, max, &mut |sent, _| sent < 500_000);
    t.refused("cancelar a mitad", cancelled);
    let mut short = Upload::bytes("corto.bin", None, &body);
    short.size += 10;
    let failed = t
        .server
        .upload(&short, &mut &body[..], max, &mut |_, _| true);
    t.check(
        "un archivo que se achicó mientras subía falla",
        failed.is_err(),
    );
    let empty = t.server.upload(
        &Upload::bytes("nada", None, b""),
        &mut &b""[..],
        max,
        &mut |_, _| true,
    );
    t.refused("archivo vacío", empty);

    // Una imagen de más de 10 MB viaja como archivo.
    let mut big = PIXEL.to_vec();
    big.resize(11 * 1024 * 1024, 0);
    let upload = Upload::bytes("grande.png", None, &big);
    let sent = t
        .server
        .upload(&upload, &mut &big[..], max, &mut |_, _| true)?;
    t.server.send(
        &thread,
        &Message {
            attachments: vec![sent],
            ..Message::new("")
        },
    )?;
    t.idle(&thread)?;
    t.check("imagen de 11 MB como archivo, sin texto", true);
    Ok(())
}
