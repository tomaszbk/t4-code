//! Las acciones de la lista.

use serde_json::Value;
use t3_actions::snooze::{self, INDEFINITE};
use t3_actions::{Message, Selection, Turn};
use t3_state::projection::Record;
use t3_state::record::{id, is_nil, millis, str_of};

use crate::stage::{Outcome, Stage, heard, now, script};

pub fn run(t: &mut Stage) -> Outcome {
    let thread = t.thread(&["di primero"])?;
    t.idle(&thread)?;
    let row = |t: &Stage| -> Outcome<Record> { Ok(t.server.thread(&thread)?.thread) };
    let shell = |t: &Stage| -> Outcome<Value> {
        t.server.shell()?["threads"]
            .as_array()
            .and_then(|all| all.iter().find(|one| id(one) == thread).cloned())
            .ok_or("no está en la lista".into())
    };

    let menu = snooze::presets(&t.config.settings, now(), false);
    println!(
        "dato  {}: menú de pausar → {}",
        t.name,
        menu.iter()
            .map(|p| format!("{} ({})", p.label, p.when))
            .collect::<Vec<_>>()
            .join(", ")
    );
    t.check(
        "se puede pausar",
        snooze::can_snooze(&shell(t)?, false, now()),
    );
    let until = snooze::pick(&menu[0], now()).ok_or("ya pasó")?;
    t.server.snooze(&thread, until)?;
    t.check("pausar", millis(&*row(t)?, "snoozedUntil") == until);
    t.server.wake(&thread)?;
    t.check("despertar", is_nil(&*row(t)?, "snoozedUntil"));
    t.server.snooze(&thread, INDEFINITE)?;
    t.check(
        "pausar para siempre",
        millis(&*row(t)?, "snoozedUntil") == INDEFINITE,
    );
    let past = t.server.snooze(&thread, now() - 1000);
    t.refused("pausar hasta ayer", past);

    t.server.pin(&thread)?;
    let now_row = row(t)?;
    t.check(
        "fijar también despierta",
        !is_nil(&now_row, "pinnedAt") && is_nil(&now_row, "snoozedUntil"),
    );
    t.server.settle(&thread)?;
    let now_row = row(t)?;
    t.check(
        "resolver también quita el fijado",
        str_of(&now_row, "settledOverride") == "settled" && is_nil(&now_row, "pinnedAt"),
    );
    t.server.unsettle(&thread)?;
    t.check(
        "volver a activos",
        str_of(&*row(t)?, "settledOverride") == "active",
    );
    t.server.pin(&thread)?;
    t.server.unpin(&thread)?;
    t.check("quitar el fijado", is_nil(&*row(t)?, "pinnedAt"));

    let seen = now();
    t.server.visit(&thread, seen, true)?;
    t.check("visitar", millis(&*row(t)?, "lastVisitedAt") == seen);
    t.server.visit(&thread, seen - 60_000, false)?;
    t.check(
        "una visita vieja no retrocede",
        millis(&*row(t)?, "lastVisitedAt") == seen,
    );
    t.server.mark_unread(&thread)?;
    let listed = shell(t)?;
    t.check(
        "marcar no leído",
        millis(&listed, "lastVisitedAt") < millis(&listed, "latestRunCompletedAt"),
    );

    t.server.rename(&thread, "  Otro título  ")?;
    t.check("renombrar", str_of(&*row(t)?, "title") == "Otro título");
    let empty = t.server.rename(&thread, " ");
    t.refused("título vacío", empty);

    t.server.retitle(&thread)?;
    t.wait("otro título", &thread, |p| {
        str_of(&p.thread, "title") == "Título del guion"
    })?;
    t.check("pedir otro título", true);

    t.server
        .set_model(&thread, &Selection::new("guion", "guion-2"))?;
    t.server
        .send(&thread, &Message::new(script(&["di con el dos"])))?;
    let p = t.wait("contestar", &thread, |p| heard(p).contains("con el dos"))?;
    let last = p.runs.last().ok_or("sin turnos")?;
    t.check(
        "cambiar modelo: el turno siguiente lo usa",
        str_of(&last["modelSelection"], "model") == "guion-2",
    );
    t.idle(&thread)?;
    let other = Selection::new("devReplay", "command-output");
    match t.server.set_model(&thread, &other) {
        Ok(_) => t.check(
            "cambiar a otro proveedor",
            Selection::read(&row(t)?["modelSelection"]).is_some_and(|now| now.same(&other)),
        ),
        Err(why) => println!("dato  {}: cambiar a otro proveedor → {why}", t.name),
    }

    t.server.archive(&thread)?;
    let gone = shell(t).is_err();
    t.check(
        "archivar: sale de la lista y sigue existiendo",
        gone && !is_nil(&*row(t)?, "archivedAt"),
    );
    t.server.unarchive(&thread)?;
    t.check("desarchivar: vuelve", shell(t).is_ok());

    let busy = t.thread(&["espera 9000"])?;
    let p = t.running(&busy)?;
    println!(
        "dato  {}: archivar uno que trabaja → {:?}",
        t.name,
        t.server
            .archive(&busy)
            .map(|_| "aceptado")
            .map_err(|why| why.to_string())
    );
    println!(
        "dato  {}: resolver uno que trabaja → {:?}",
        t.name,
        t.server
            .settle(&busy)
            .map(|_| "aceptado")
            .map_err(|why| why.to_string())
    );
    if let Some(run) = Turn::read(&p).active {
        let _ = t.server.unarchive(&busy);
        let _ = t.server.interrupt(&busy, &run);
    }
    let unread = t.new_thread()?;
    t.server.launch(&unread, None)?;
    let nothing = t.server.mark_unread(&unread.id);
    t.refused("marcar no leído uno sin turnos", nothing);
    Ok(())
}
