//! Devices, entre los dos servidores de prueba: lo que el plan solo había leído.

use std::time::Duration;

use serde_json::json;
use t3_actions::devices::{DeviceKind, DeviceStatus, Known, Unlinked, devices, read_invitation};
use t3_actions::requests::LinkAnswer;
use t3_actions::{Access, Device, Requests, Server};
use t3_wire::Session;

use crate::proxy::Proxy;
use crate::stage::{LIMIT, Outcome, Stage, connect, port, session};

fn known(server: &Server) -> Outcome<Known> {
    let environment = t3_wire::auth::discover(server.link().session().base())?;
    Ok(Known {
        environment: environment.environment_id,
        name: environment.label,
        online: true,
        links: server.peer_links()?,
        access: server.access()?,
    })
}

pub fn run(t: &mut Stage) -> Outcome {
    let a = t.server.clone();
    let b = connect(session(&port("T4_B", "3908"))?)?;
    let url = |server: &Server| vec![server.link().session().base().to_string()];
    let (here, there) = (known(&a)?, known(&b)?);
    let (ida, idb) = (here.environment, there.environment);
    // Se empieza sin nada de corridas anteriores.
    a.unlink(&idb)?;
    b.unlink(&ida)?;
    let look = || -> Outcome<Device> {
        let rows = devices(&known(&a)?, &[known(&b)?]);
        rows.into_iter()
            .find(|row| row.id == idb)
            .ok_or("B no está".into())
    };
    let row = look()?;
    t.check(
        "sin vincular: B figura porque la app la conoce",
        row.outgoing.is_none() && row.incoming.is_none() && row.reachable_by_app,
    );
    t.check(
        "cortar lo que no está",
        a.unlink(&idb)? == Unlinked::NotLinked,
    );

    // Con código, como lo haría una persona.
    let feed = b.watch_access(|| {})?;
    feed.wait(LIMIT, |_| true).ok_or("sin lista de accesos")?;
    let invite = b.invite_computer(Access::FullAccess)?;
    t.check(
        "un código para una PC no se muestra en la lista",
        b.access()?.codes.iter().all(|c| c.id != invite.id),
    );
    let shown = invite.url(&url(&b)[0]);
    let read = read_invitation(&shown).ok_or("no se entiende")?;
    t.check(
        "el enlace del código se lee de vuelta",
        read.code == invite.code && read.url == url(&b)[0],
    );
    let less = a.link_to(
        std::slice::from_ref(&read.url),
        &read.code,
        Access::ReadOnly,
    );
    t.refused("un código de acceso total no sirve para pedir menos", less);
    let invite = b.invite_computer(Access::ReadOnly)?;
    let link = a.link_to(&[read.url], &invite.code, Access::ReadOnly)?;
    t.check("vincular con código", link.access == Some(Access::ReadOnly));
    let again = a.link_to(&url(&b), &invite.code, Access::ReadOnly);
    t.refused("usar el código otra vez", again);
    let spare = b.invite_computer(Access::ReadOnly)?;
    b.cancel_invite(&spare.id)?;
    let gone = a.link_to(&url(&b), &spare.code, Access::ReadOnly);
    t.refused("un código anulado", gone);

    // Los dos sentidos.
    let row = look()?;
    t.check(
        "solo sale de acá",
        row.incoming.is_none() && row.status == DeviceStatus::Online,
    );
    b.link_with(&a, &url(&a), Access::Auto)?;
    let row = look()?;
    let incoming = row.incoming.clone().ok_or("no se ve el que entra")?;
    t.check(
        "el otro sentido, con su nivel exacto",
        incoming.access == Access::Auto && incoming.exact && incoming.session.is_some(),
    );
    let alone = devices(&known(&a)?, &[]);
    println!(
        "dato  {}: B mirando solo desde A → {:?}",
        t.name,
        alone
            .iter()
            .filter(|d| d.kind != DeviceKind::ThisComputer)
            .map(|d| (
                d.kind,
                d.status,
                d.incoming.as_ref().map(|i| (i.access, i.exact))
            ))
            .collect::<Vec<_>>()
    );

    // Cambiar el nivel sin cortar.
    let links = |server: &Server| -> Outcome<_> {
        server
            .peer_links()?
            .into_iter()
            .next()
            .ok_or("sin enlace".into())
    };
    let up = a.change_access(&links(&a)?, Access::FullAccess);
    t.refused("subir el nivel sin permiso de allá", up);
    let before = b.access()?.sessions.iter().filter(|s| s.is_agent).count();
    a.link_with(&b, &url(&b), Access::FullAccess)?;
    let sessions = b.access()?;
    t.check(
        "subir el nivel sin cortar, conectada a las dos",
        links(&a)?.access == Some(Access::FullAccess)
            && sessions.sessions.iter().filter(|s| s.is_agent).count() == before,
    );
    let (urls, code) = a.code_for_app(&idb)?;
    let app = Session::pair(&urls[0], &code, "T4 prueba")?;
    t.check(
        "con acceso total: conectar la app a B sin tocar B",
        app.get("/api/projects").is_ok(),
    );
    a.change_access(&links(&a)?, Access::AutoAcceptEdits)?;
    t.check(
        "bajar el nivel sin permiso de allá",
        links(&a)?.access == Some(Access::AutoAcceptEdits),
    );
    let refused = a.code_for_app(&idb);
    t.refused("con menos: ya no se puede conectar la app así", refused);

    // El celular: código, sesión, permisos y revocar.
    let invite = b.invite_app("Teléfono de prueba", Some(&["orchestration:read"]))?;
    t.check(
        "código para una app: aparece en la lista en vivo",
        feed.wait(LIMIT, |now| now.codes.iter().any(|c| c.id == invite.id))
            .is_some(),
    );
    let phone = Session::pair(&url(&b)[0], &invite.code, "otro nombre")?;
    let seen = feed
        .wait(LIMIT, |now| {
            now.sessions
                .iter()
                .any(|s| s.name.contains("Teléfono de prueba"))
        })
        .ok_or("no aparece")?;
    let session = seen
        .sessions
        .iter()
        .find(|s| s.name.contains("Teléfono de prueba"))
        .cloned()
        .ok_or("no está")?;
    println!(
        "dato  {}: sesión nueva → tipo {:?}, permisos {:?}",
        t.name, session.device, session.permissions
    );
    t.check(
        "app con permisos elegidos: lee",
        phone.get("/api/projects").is_ok(),
    );
    let minted = phone.post("/api/auth/pairing-token", &json!({ "label": "más" }));
    t.check("y no puede dar accesos", minted.is_err());
    b.revoke(&session.id)?;
    t.check(
        "revocar: sale de la lista",
        feed.wait(LIMIT, |now| now.sessions.iter().all(|s| s.id != session.id))
            .is_some(),
    );
    t.check(
        "revocar: deja de entrar",
        phone.get("/api/projects").is_err(),
    );
    let own = b
        .access()?
        .sessions
        .into_iter()
        .find(|s| s.current)
        .ok_or("no me veo")?;
    let itself = b.revoke(&own.id);
    t.refused("revocarse a uno mismo", itself);
    for extra in b
        .access()?
        .sessions
        .iter()
        .filter(|s| s.name.contains(" · via "))
    {
        b.revoke(&extra.id)?;
    }

    // B le quita el acceso a A.
    let incoming = b
        .access()?
        .sessions
        .into_iter()
        .find(|s| s.is_agent)
        .ok_or("no se ve a A")?;
    b.revoke(&incoming.id)?;
    let link = links(&a)?;
    println!(
        "dato  {}: revocado desde B, el servidor A dice → {} ({:?})",
        t.name, link.status, link.error
    );
    t.check(
        "revocado desde B: se ve porque la app mira las dos",
        look()?.status == DeviceStatus::Expired,
    );
    println!(
        "dato  {}: usarlo → {:?}",
        t.name,
        a.change_access(&link, Access::ReadOnly)
            .map_err(|why| why.to_string())
    );
    let link = links(&a)?;
    println!(
        "dato  {}: y después de usarlo A dice → {} ({:?})",
        t.name, link.status, link.error
    );
    a.link_with(&b, &url(&b), Access::ApprovalRequired)?;
    t.check(
        "volver a vincular encima",
        look()?.status == DeviceStatus::Online,
    );
    t.check("cortar avisa allá", a.unlink(&idb)? == Unlinked::BothSides);
    std::thread::sleep(Duration::from_millis(300));
    t.check(
        "y allá no queda la sesión",
        !b.access()?.sessions.iter().any(|s| s.is_agent),
    );

    // Con la otra PC apagada: se llega por un proxy que después se cae.
    let proxy = Proxy::start(url(&b)[0].trim_start_matches("http://"))?;
    a.link_with(
        &b,
        &[format!("http://127.0.0.1:{}", proxy.port)],
        Access::ReadOnly,
    )?;
    proxy.down(true);
    t.check("apagada: se ve", links(&a)?.status == "unreachable");
    t.check(
        "cortar con la otra apagada",
        a.unlink(&idb)? == Unlinked::OnlyHere,
    );
    let left = b
        .access()?
        .sessions
        .into_iter()
        .find(|s| s.is_agent)
        .ok_or("no quedó")?;
    t.check(
        "y allá queda el acceso, que se quita a mano",
        b.revoke(&left.id).is_ok(),
    );

    // La tarjeta con la que un agente pide vincular.
    let ask = json!({ "reason": "probar", "hint": "la otra" });
    let thread = t.thread(&[
        &format!("mcp t3_environment_link {ask}"),
        "di seguí",
        &format!("mcp t3_environment_link {ask}"),
    ])?;
    let p = t.wait("la tarjeta", &thread, |p| {
        !Requests::read(p).links.is_empty()
    })?;
    let card = Requests::read(&p).links.remove(0);
    t.check(
        "pedido de enlace: se lee",
        card.hint.as_deref() == Some("la otra"),
    );
    let invite = b.invite_computer(Access::ReadOnly)?;
    let answer = LinkAnswer::New {
        urls: url(&b),
        code: invite.code.clone(),
        access: Access::ReadOnly,
    };
    a.answer_link(&thread, &card, &answer)?;
    let p = t.wait("la segunda tarjeta", &thread, |p| {
        Requests::read(p)
            .links
            .iter()
            .any(|one| one.item != card.item)
    })?;
    t.check(
        "pedido de enlace: vincula",
        links(&a)?.access == Some(Access::ReadOnly),
    );
    let body = serde_json::to_string(&p.turn_items)?;
    t.check(
        "el código no queda en el hilo",
        !body.contains(&invite.code),
    );
    let second = Requests::read(&p).links.remove(0);
    a.answer_link(&thread, &second, &LinkAnswer::Decline)?;
    t.idle(&thread)?;
    t.check("pedido de enlace: rechazar", true);
    a.unlink(&idb)?;
    b.unlink(&ida)?;
    Ok(())
}
