//! Cortes de red con comandos en camino. Lo que importa: cada cosa pasa **una** vez.

use std::time::Duration;

use t3_actions::snooze::INDEFINITE;
use t3_actions::{Delivery, Failure, Message, Receipt, Turn};
use t3_state::record::{id, millis, str_of};

use crate::proxy::Proxy;
use crate::stage::{Outcome, Stage, connect, port, said, script, session};
use t3_wire::Session;

/// Corre `act` con la red rota por `break_it`, y la corta del todo un rato después.
fn during<T: Send>(
    proxy: &Proxy,
    break_it: impl FnOnce(&Proxy),
    act: impl FnOnce() -> T + Send,
) -> T {
    break_it(proxy);
    std::thread::scope(|scope| {
        let acting = scope.spawn(act);
        std::thread::sleep(Duration::from_millis(700));
        proxy.cut();
        acting.join().expect("la acción no entra en pánico")
    })
}

pub fn run(t: &mut Stage) -> Outcome {
    let direct = session(&port("T4_A", "3907"))?;
    let proxy = Proxy::start(direct.base().trim_start_matches("http://"))?;
    let far = Session::new(
        &format!("http://127.0.0.1:{}", proxy.port),
        direct.token().into(),
    );
    let server = connect(far)?;
    server.config()?;
    let lost_reply = |proxy: &Proxy| proxy.mute();
    let lost_request = |proxy: &Proxy| {
        proxy.freeze();
    };

    let thread = t.thread(&["di uno"])?;
    t.idle(&thread)?;
    let message = Message::new(script(&["di dos"]));
    let got = during(&proxy, lost_reply, || server.send(&thread, &message))?;
    t.check("se perdió la respuesta: se dio cuenta solo", got.recovered);
    let message = Message::new(script(&["di tres"]));
    let got = during(&proxy, lost_request, || server.send(&thread, &message))?;
    t.check("se perdió el pedido: lo volvió a mandar", got.recovered);
    let p = t.idle(&thread)?;
    t.check(
        "cada mensaje está una sola vez y con un solo turno",
        said(&p).len() == 3 && p.runs.len() == 3,
    );

    let mut new = t.new_thread()?;
    new.selection.model = "guion".into();
    let first = Message::new(script(&["di hola"]));
    let got = during(&proxy, lost_reply, || server.launch(&new, Some(&first)))?;
    t.idle(&new.id)?;
    let same = t.server.shell()?["threads"]
        .as_array()
        .map_or(0, |all| all.iter().filter(|one| id(one) == new.id).count());
    t.check(
        "crear hilo: uno solo",
        got.recovered && same == 1 && said(&t.server.thread(&new.id)?).len() == 1,
    );

    let folder = format!("{}/adentro", t.root);
    let made = during(&proxy, lost_reply, || server.add_project(&folder, true))?;
    let count = t.server.shell()?["projects"].as_array().map_or(0, |all| {
        all.iter()
            .filter(|one| {
                str_of(one, "workspaceRoot").ends_with("/adentro")
                    && str_of(one, "workspaceRoot")
                        .contains(t.root.rsplit('/').next().unwrap_or("?"))
            })
            .count()
    });
    t.check(
        "crear proyecto: uno solo",
        count == 1 && !made.id.is_empty(),
    );

    let got: Receipt = during(&proxy, lost_reply, || server.snooze(&thread, INDEFINITE))?;
    t.check(
        "pausar",
        got.recovered && millis(&*t.server.thread(&thread)?.thread, "snoozedUntil") == INDEFINITE,
    );
    let got = during(&proxy, lost_request, || server.rename(&thread, "Con corte"))?;
    t.check(
        "renombrar",
        got.recovered && str_of(&*t.server.thread(&thread)?.thread, "title") == "Con corte",
    );

    // La cola, con el turno trabajando.
    let busy = t.thread(&["espera 20000"])?;
    t.running(&busy)?;
    let queued = Message {
        delivery: Delivery::Queue,
        ..Message::new(script(&["di x"]))
    };
    during(&proxy, lost_reply, || server.send(&busy, &queued))?;
    let turn = Turn::read(&t.server.thread(&busy)?);
    t.check("poner en cola: uno solo", turn.queue.len() == 1);
    during(&proxy, lost_reply, || {
        server.cancel_queued(&busy, &turn.queue[0].run)
    })?;
    t.check(
        "cancelar de la cola",
        Turn::read(&t.server.thread(&busy)?).queue.is_empty(),
    );
    let run = turn.active.ok_or("no hay turno")?;
    during(&proxy, lost_reply, || server.interrupt(&busy, &run))?;
    t.wait("interrumpir", &busy, |p| Turn::read(p).active.is_none())?;
    t.check("interrumpir", true);

    // La red no vuelve a tiempo: queda en duda, y se termina después.
    let impatient = server.clone().with_patience(Duration::from_secs(1));
    let message = Message::new(script(&["di cuatro"]));
    let got = during(
        &proxy,
        |proxy| {
            proxy.mute();
            let proxy = proxy.clone();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(600));
                proxy.down(true);
            });
        },
        || impatient.send(&thread, &message),
    );
    proxy.down(false);
    match got {
        Err(Failure::Uncertain(pending)) => {
            t.check("sin red: queda en duda y no se inventa un resultado", true);
            let done = server.finish(pending)?;
            t.check("terminarlo al volver", done.recovered);
        }
        other => t.fail(&format!("se esperaba una duda, y dio {other:?}")),
    }
    let p = t.idle(&thread)?;
    t.check(
        "al final, cuatro mensajes y cuatro turnos",
        said(&p).len() == 4 && p.runs.len() == 4,
    );
    Ok(())
}
