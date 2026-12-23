//! Favoritos, responder, bifurcar, volver atrás y empezar de cero, sin ventana.

use rune::{Key, Mods};
use serde_json::{Value, json};
use t3_actions::{Failure, Receipt};
use t3_state::Projection;
use t3_state::projection::VisibleItem;

use crate::adjuntos::{Adjunto, Subida};
use crate::compositor::{Boton, FAVORITOS, Menu, Traba};
use crate::medir::Banco;
use crate::obrero::{Que, Tarea, Vuelta};
use crate::pruebas::{clic, cuadros, hay};
use crate::pruebas_compositor::{
    abierta, acciones, con, contestar, escribir, escrito, hilo, key, pedido, poner,
};

/// Lo último que se le pidió al servidor sobre los favoritos.
fn estrella(rt: &Banco) -> Option<(String, bool)> {
    pedido(rt).into_iter().find_map(|t| match t {
        Tarea::Favorito { cual, cambios, .. } => {
            Some((cual.1, cambios[0]["favorite"].as_bool().unwrap()))
        }
        _ => None,
    })
}

#[test]
fn un_favorito_se_pone_se_ve_primero_y_se_saca() {
    let mut rt = abierta(hilo(&[]));
    let abrir = |rt: &mut Banco| {
        rt.update(|s, tx| {
            s.comp.menu = None;
            s.abrir_menu(Menu::Modelo, tx);
        });
        cuadros(rt, 2);
    };
    abrir(&mut rt);
    assert_eq!(rt.state().comp.selector.agente, "claudeAgent");
    clic(&mut rt, "agente-favorites");
    assert!(!hay(&rt, "modelo-claudeAgent-opus"));
    clic(&mut rt, "agente-claudeAgent");
    pedido(&rt);
    // La estrella no elige el modelo.
    clic(&mut rt, "estrella-claudeAgent-sonnet");
    assert_eq!(estrella(&rt), Some(("sonnet".into(), true)));
    assert_eq!(rt.state().comp.datos.modelo, "Opus 5.6");
    assert_eq!(rt.state().comp.menu, Some(Menu::Modelo));

    // La próxima vez se empieza por los favoritos.
    abrir(&mut rt);
    assert_eq!(rt.state().comp.selector.agente, FAVORITOS);
    assert!(hay(&rt, "modelo-claudeAgent-sonnet") && !hay(&rt, "modelo-claudeAgent-opus"));
    clic(&mut rt, "estrella-claudeAgent-sonnet");
    assert_eq!(estrella(&rt), Some(("sonnet".into(), false)));
    assert!(!hay(&rt, "modelo-claudeAgent-sonnet"));

    // Si el servidor no quiso, se dice y queda como estaba.
    clic(&mut rt, "agente-claudeAgent");
    clic(&mut rt, "estrella-claudeAgent-sonnet");
    let v = Vuelta::Favorito {
        entorno: "e".into(),
        cual: ("claudeAgent".into(), "sonnet".into()),
        como: Err(Failure::Offline),
    };
    contestar(&mut rt, v);
    assert!(hay(&rt, "modelos-falla"));
    assert!(rt.state().comp.datos.favoritos.is_empty());
}

#[test]
fn el_menu_de_la_barra_no_corre_el_chat() {
    let mut rt = abierta(hilo(&[]));
    let caja = |rt: &Banco| rt.runtime().find("compositor").unwrap();
    let antes = caja(&rt);
    escribir(&mut rt, "/");
    assert!(hay(&rt, "menciones-lista"));
    assert_eq!(caja(&rt), antes);
    let lista = rt.runtime().find("menciones-lista").unwrap();
    assert!(lista.1 < antes.1, "la lista va arriba de la caja");
}

/// Dos turnos terminados con su respuesta, y a los que se puede volver.
pub fn charla() -> Projection {
    let mut p = hilo(&[]);
    let mut hilo = (*p.thread).clone();
    hilo["activeProviderThreadId"] = "pt".into();
    hilo["worktreePath"] = "/w".into();
    p.thread = hilo.into();
    p.provider_threads.push(
        json!({ "id": "pt", "providerSessionId": "s", "providerInstanceId": "claudeAgent",
            "firstRunOrdinal": 1, "lastRunOrdinal": 2 })
        .into(),
    );
    let punto = |n: i64| {
        json!({ "id": format!("c{n}"), "scopeId": "sc", "status": "ready", "runId": format!("r{n}"),
            "ordinalWithinScope": n, "appRunOrdinal": if n == 0 { Value::Null } else { n.into() } })
    };
    p.checkpoints.push(punto(0).into());
    p.visible_turn_items.clear();
    p.turn_items.clear();
    for n in 1..=2 {
        p.checkpoints.push(punto(n).into());
        p.runs.push(
            json!({ "id": format!("r{n}"), "ordinal": n, "status": "completed",
                "activeAttemptId": format!("a{n}"), "userMessageId": format!("mu{n}"),
                "startedAt": "2026-01-01T00:00:00.000Z",
                "completedAt": "2026-01-01T00:01:00.000Z" })
            .into(),
        );
        p.provider_turns.push(
            json!({ "id": format!("t{n}"), "ordinal": n, "runAttemptId": format!("a{n}"),
                "providerThreadId": "pt" })
            .into(),
        );
        for (tipo, id, dice) in [
            ("user_message", format!("u{n}"), format!("pedido {n}")),
            (
                "assistant_message",
                format!("s{n}"),
                format!("respuesta {n}"),
            ),
        ] {
            let item: t3_state::projection::Record =
                json!({ "id": id, "type": tipo, "status": "completed",
                "runId": format!("r{n}"), "messageId": format!("m{id}"), "text": dice,
                "threadId": "h", "inputIntent": "turn_start", "createdBy": "user",
                "attachments": [], "streaming": false, "ordinal": p.turn_items.len(),
                "startedAt": "2026-01-01T00:00:00.000Z", "completedAt": "2026-01-01T00:01:00.000Z",
                "updatedAt": "2026-01-01T00:01:00.000Z" })
                .into();
            p.messages
                .push(json!({ "id": format!("m{id}"), "text": dice }).into());
            p.visible_turn_items.push(VisibleItem {
                position: p.turn_items.len() as u64,
                visibility: "local".into(),
                source_thread_id: "h".into(),
                source_item_id: id,
                item: item.clone(),
            });
            p.turn_items.push(item);
        }
    }
    p
}

fn bien() -> Result<Receipt, Failure> {
    Ok(Receipt {
        value: Value::Null,
        recovered: false,
    })
}

/// Lo que va en el último mensaje mandado, y el envío para contestarlo.
pub fn mandado(rt: &Banco) -> (Value, String) {
    let uno = pedido(rt).into_iter().find_map(|t| match t {
        Tarea::Mensaje { pending, .. } => {
            Some((pending.saved().unwrap().clone(), pending.id().to_owned()))
        }
        _ => None,
    });
    uno.expect("no salió ningún mensaje")
}

fn salio(rt: &Banco) -> bool {
    let mut todo = pedido(rt).into_iter();
    todo.any(|t| matches!(t, Tarea::Mensaje { .. }))
}

#[test]
fn contestar_una_respuesta() {
    let mut rt = abierta(charla());
    rt.update(|s, tx| s.responder("s1", tx));
    cuadros(&mut rt, 2);
    assert!(hay(&rt, "responde"));
    clic(&mut rt, "responde-sacar");
    assert!(!hay(&rt, "responde"));

    rt.update(|s, tx| s.responder("s1", tx));
    cuadros(&mut rt, 2);
    // Sin decir nada no se manda.
    con(&mut rt, Key::Enter, Mods::default());
    assert!(pedido(&rt).is_empty() && hay(&rt, "responde"));
    escribir(&mut rt, "por qué");
    con(&mut rt, Key::Enter, Mods::default());
    let (va, id) = mandado(&rt);
    let texto = "[respuesta 1](t3-context://v1/response/response_ms1) por qué";
    assert_eq!(va["text"], texto);
    let r = &va["context"]["records"][0];
    assert_eq!(
        (&r["kind"], &r["itemId"]),
        (&json!("response"), &json!("s1"))
    );
    assert_eq!(r["citation"]["text"], "respuesta 1");
    assert_eq!(r["citation"]["threadId"], "h");
    assert!(!hay(&rt, "responde"));

    // Si no salió, vuelve lo escrito y a qué contestaba.
    contestar(
        &mut rt,
        Vuelta::Mensaje {
            key: key(),
            id,
            como: Err(Failure::Offline),
        },
    );
    assert_eq!(escrito(&rt), "por qué");
    assert!(hay(&rt, "responde"));
}

#[test]
fn los_botones_de_cada_mensaje_y_la_cita() {
    let mut p = charla();
    let u2 = p
        .visible_turn_items
        .iter_mut()
        .find(|v| v.source_item_id == "u2");
    let mut item = (*u2.as_ref().unwrap().item).clone();
    item["text"] = "[respuesta 1](t3-context://v1/response/response_ms1) por qué".into();
    item["freshContext"] = true.into();
    u2.unwrap().item = item.into();
    let mut rt = abierta(p);
    assert!(hay(&rt, "cita") && hay(&rt, "sesion-nueva"));
    let x = |rt: &Banco, clave: &str| {
        rt.runtime()
            .find(clave)
            .unwrap_or_else(|| panic!("{clave}"))
            .0
    };
    assert!(
        x(&rt, "editar-u2") < x(&rt, "copy-u2"),
        "como en T3: editar, copiar, enlace"
    );
    assert!(x(&rt, "bifurcar-s2") < x(&rt, "responder-s2"));
    clic(&mut rt, "responder-s2");
    assert!(hay(&rt, "responde"));
}

#[test]
fn tocar_la_cita_lleva_al_principio_de_la_respuesta() {
    let mut p = charla();
    let larga = "Un párrafo.\n\n".repeat(80);
    let cita = "[respuesta 1](t3-context://v1/response/response_ms1) por qué";
    for v in &mut p.visible_turn_items {
        let mut item = (*v.item).clone();
        match &*v.source_item_id {
            "s1" | "s2" => item["text"] = larga.clone().into(),
            "u2" => item["text"] = cita.into(),
            _ => continue,
        }
        v.item = item.into();
    }
    let contexto = json!({ "version": 1, "records": [{ "version": 1, "kind": "response",
        "contextId": "response_ms1", "label": "respuesta 1", "itemId": "s1",
        "citation": { "version": 1, "environmentId": "e", "threadId": "h", "messageId": "ms1",
            "text": "Un párrafo.", "start": 0, "end": 11, "prefix": "", "suffix": "" } }] });
    let suyo = p.messages.iter_mut().find(|m| m["id"] == "mu2").unwrap();
    *suyo = json!({ "id": "mu2", "text": cita, "context": contexto }).into();
    let mut rt = abierta(p);
    rt.update(|s, tx| s.ir_a_la_citada("h", "u2", tx));
    cuadros(&mut rt, 4);
    let arriba = |rt: &Banco, clave: &str| {
        let mut e = rt.runtime().elements().into_iter();
        let e = e.rfind(|e| e.key.as_deref() == Some(clave));
        e.map(|e| e.rect[1])
    };
    let vista = arriba(&rt, "scroll-h").unwrap();
    let fila = arriba(&rt, "t-s1-0").expect("se ve la respuesta");
    assert!((fila - vista - 24.0).abs() < 2.0, "{fila} contra {vista}");
    assert!(rt.state().va_a.is_none());
}

#[test]
fn empezar_de_cero() {
    let mut rt = abierta(charla());
    escribir(&mut rt, "/cl");
    assert!(hay(&rt, "mencion-/clear"));
    con(&mut rt, Key::Enter, Mods::default());
    assert!(hay(&rt, "de-cero") && escrito(&rt).is_empty());
    assert!(!salio(&rt), "todavía no se manda nada");
    clic(&mut rt, "de-cero-sacar");
    assert!(!hay(&rt, "de-cero"));

    // Escrito entero y mandado hace lo mismo, y no va al agente.
    escribir(&mut rt, "/clear ");
    con(&mut rt, Key::Enter, Mods::default());
    assert!(hay(&rt, "de-cero") && !salio(&rt));
    escribir(&mut rt, "hola");
    con(&mut rt, Key::Enter, Mods::default());
    let (va, _) = mandado(&rt);
    assert_eq!(
        (&va["freshContext"], &va["text"]),
        (&json!(true), &json!("hola"))
    );
    // Vale para un mensaje solo.
    assert!(!hay(&rt, "de-cero"));

    // Con el agente trabajando espera su turno, no se mete en el medio.
    let mut p = charla();
    p.runs
        .push(json!({ "id": "r3", "ordinal": 3, "status": "running" }).into());
    poner(&mut rt, p);
    rt.update(|s, _| s.poner_de_cero(true));
    escribir(&mut rt, "otra");
    let boton = |rt: &Banco| rt.state().comp.boton(&key(), rt.state().reloj, false);
    assert_eq!(boton(&rt), Boton::ALaCola);
    con(&mut rt, Key::Enter, Mods::default());
    assert_eq!(mandado(&rt).0["dispatchMode"]["type"], "queue_after_active");
}

#[test]
fn bifurcar_abre_el_hilo_nuevo() {
    let mut rt = abierta(charla());
    escribir(&mut rt, "/fork");
    assert!(hay(&rt, "mencion-/fork"));
    con(&mut rt, Key::Enter, Mods::default());
    assert!(escrito(&rt).is_empty());
    let Some(Que::Bifurcar(nuevo)) = acciones(&rt).pop() else {
        panic!("no se bifurcó");
    };
    // Mientras se crea no se ofrece otra vez.
    assert!(!rt.state().puede_bifurcar());
    let version = rt.state().version_de_respuesta("h", "s1");
    contestar(
        &mut rt,
        Vuelta::Accion {
            key: key(),
            que: Que::Bifurcar(nuevo.clone()),
            como: bien(),
        },
    );
    assert_eq!(rt.state().activo.as_ref(), Some(&nuevo));

    poner(&mut rt, charla());
    assert_ne!(rt.state().version_de_respuesta("h", "s1"), version);
    let de = rt.state().se_bifurca("h", "s1").unwrap().0;
    assert_eq!((&*de.thread, &*de.run), ("h", "r1"));
    // Un turno que termina en otra cosa: los botones son de lo último que dijo el agente.
    let mut p = charla();
    let mut error = p.visible_turn_items[1].clone();
    error.item = json!({ "id": "x1", "type": "error", "status": "failed", "runId": "r1" }).into();
    p.visible_turn_items.insert(2, error);
    poner(&mut rt, p);
    let respuesta = |id: &str| rt.state().respuesta("h", id).map(|v| v.item["id"].clone());
    assert_eq!(respuesta("x1#aviso"), Some(json!("s1")));
    assert_eq!(respuesta("s2"), Some(json!("s2")));
    // Un pedido no se bifurca.
    assert!(rt.state().se_bifurca("h", "u1").is_none());
    let p = session_view::palette::pal(true);
    let botones = crate::acciones_ver::de_una_respuesta(rt.state(), &p, "h", "s1");
    assert_eq!(botones.len(), 2);

    // Si no se pudo, se dice y se puede probar otra vez.
    rt.update(|s, _| s.bifurcar(de));
    let que = acciones(&rt).pop().unwrap();
    contestar(
        &mut rt,
        Vuelta::Accion {
            key: key(),
            que,
            como: Err(Failure::Offline),
        },
    );
    let falla = rt.state().escrito().error.clone().unwrap();
    assert!(
        falla.starts_with("Failed to fork this response."),
        "{falla}"
    );
    assert!(rt.state().puede_bifurcar());
}

#[test]
fn editar_un_pedido() {
    let mut rt = abierta(charla());
    let entero = charla().visible_turn_items.len();
    assert_eq!(rt.state().se_edita("h", "u2"), Some(true));
    assert_eq!(rt.state().se_edita("h", "s2"), None);
    escribir(&mut rt, "antes");
    clic(&mut rt, "editar-u2");
    assert!(hay(&rt, "volver"));
    clic(&mut rt, "volver-no");
    assert!(!hay(&rt, "volver") && pedido(&rt).is_empty());

    clic(&mut rt, "editar-u2");
    clic(&mut rt, "volver-si");
    let Some(Tarea::Volver(v)) = pedido(&rt).pop() else {
        panic!("no se pidió volver");
    };
    assert!(!v.archivos);
    // En el acto: lo que decía ya se puede cambiar, y lo que sigue no se ve.
    let se_ven = |rt: &Banco| {
        let p = rt.state().abierto().unwrap().proyeccion.as_ref().unwrap();
        p.visible_turn_items.len()
    };
    assert_eq!(escrito(&rt), "antes\n\npedido 2");
    assert!(rt.state().pedido("h", "u2").is_none() && rt.state().pedido("h", "u1").is_some());
    assert_eq!(rt.state().comp.traba(&key()), Some(Traba::Volviendo));
    let vuelta = |como: Result<(), Failure>| Vuelta::Volvio { key: key(), como };

    let nota = json!({ "type": "file", "id": "a1", "name": "nota.txt", "mimeType": "text/plain",
        "sizeBytes": 1 });
    let copia = || {
        let mut a = Adjunto::del_servidor(t3_actions::Attachment::read(&nota).unwrap());
        a.paso = Subida::Listo(t3_actions::Attachment::read(&nota).unwrap());
        a
    };
    // Si no se pudo, el hilo se ve entero y lo escrito queda.
    contestar(&mut rt, Vuelta::Recuperados(key(), vec![copia()]));
    contestar(&mut rt, vuelta(Err(Failure::Offline)));
    assert_eq!(escrito(&rt), "antes\n\npedido 2");
    assert_eq!(rt.state().escrito().adjuntos.len(), 1);
    assert!(rt.state().escrito().error.is_some());
    assert_eq!(se_ven(&rt), entero);
    // Probar otra vez no lo pone dos veces.
    rt.update(|s, _| s.escrito_mut().texto.clear());
    escribir(&mut rt, "pedido 2");
    clic(&mut rt, "editar-u2");
    clic(&mut rt, "volver-si");
    assert_eq!(escrito(&rt), "pedido 2");
    // Una orden de T4 no se pierde: espera a que se pueda.
    pedido(&rt);
    rt.update(|s, _| {
        s.escrito_mut().adjuntos.clear();
        s.escrito_mut().texto.clear();
    });
    escribir(&mut rt, "/fork");
    clic(&mut rt, "enviar");
    assert_eq!(escrito(&rt), "/fork");
    assert!(rt.state().escrito().error.is_some());
    contestar(&mut rt, vuelta(Err(Failure::Offline)));
    rt.update(|s, _| s.escrito_mut().texto.clear());

    // Mandado tal cual y sin poder volver: vuelve entero.
    clic(&mut rt, "editar-u2");
    clic(&mut rt, "volver-si");
    clic(&mut rt, "enviar");
    assert!(escrito(&rt).is_empty());
    // Con algo saliendo no se edita otro.
    assert_eq!(rt.state().se_edita("h", "u1"), Some(false));
    contestar(&mut rt, Vuelta::Recuperados(key(), vec![copia()]));
    contestar(&mut rt, vuelta(Err(Failure::Offline)));
    assert_eq!(escrito(&rt), "pedido 2");
    assert_eq!(rt.state().escrito().adjuntos.len(), 1);
    rt.update(|s, _| s.escrito_mut().adjuntos.clear());

    // Lo que se manda mientras tanto espera, con el archivo que llega después.
    clic(&mut rt, "editar-u2");
    clic(&mut rt, "volver-si");
    pedido(&rt);
    rt.update(|s, _| s.escrito_mut().texto.clear());
    escribir(&mut rt, "otro 2");
    clic(&mut rt, "enviar");
    contestar(&mut rt, Vuelta::Recuperados(key(), vec![copia()]));
    assert!(escrito(&rt).is_empty() && rt.state().escrito().envios[0].adjuntos.len() == 1);
    let mensajes = |rt: &Banco| {
        let todos = pedido(rt).into_iter();
        todos.filter(|t| matches!(t, Tarea::Mensaje { .. })).count()
    };
    assert_eq!(mensajes(&rt), 0);
    // Sin poder volver, no sale: vuelve a lo escrito.
    contestar(&mut rt, vuelta(Err(Failure::Offline)));
    assert_eq!(escrito(&rt), "otro 2");
    assert!(rt.state().escrito().envios.is_empty());
    assert_eq!(rt.state().escrito().adjuntos.len(), 1);
    rt.update(|s, _| s.escrito_mut().adjuntos.clear());

    clic(&mut rt, "editar-u2");
    clic(&mut rt, "volver-si");
    rt.update(|s, _| s.escrito_mut().texto.clear());
    escribir(&mut rt, "otra vez 2");
    clic(&mut rt, "enviar");
    assert_eq!(mensajes(&rt), 0);
    contestar(&mut rt, vuelta(Ok(())));
    assert_eq!(mensajes(&rt), 1);
    assert_eq!(rt.state().comp.traba(&key()), None);
    // El hilo sigue sin lo de antes aunque el servidor todavía no lo haya contado.
    assert!(se_ven(&rt) < entero);

    let enlace = rt.state().enlace_de("h", "u1").unwrap();
    assert_eq!(enlace, "https://app.t3.codes/new?prompt=pedido+1");
    clic(&mut rt, "enlace-u1");
    assert_eq!(rt.state().version_de_pedido("h", "u1") % 2, 1);
}

#[test]
fn editar_pregunta_solo_si_hay_algo_que_perder() {
    let con = |archivos: Value| {
        let mut p = charla();
        for c in &mut p.checkpoints {
            let mut uno = (**c).clone();
            uno["files"] = archivos.clone();
            *c = uno.into();
        }
        abierta(p)
    };
    // El último, sin cambios: directo.
    let mut rt = con(json!([]));
    clic(&mut rt, "editar-u2");
    assert!(!hay(&rt, "volver"));
    assert_eq!(escrito(&rt), "pedido 2");
    assert!(matches!(pedido(&rt).pop(), Some(Tarea::Volver(v)) if !v.archivos));
    // Uno de más arriba se lleva lo que sigue: pregunta, pero no por los archivos.
    let mut rt = con(json!([]));
    clic(&mut rt, "editar-u1");
    assert!(hay(&rt, "volver") && !hay(&rt, "volver-archivos"));
    // Con archivos cambiados, las dos salidas.
    let mut rt = con(json!([{ "path": "a", "kind": "modified", "additions": 1, "deletions": 0 }]));
    clic(&mut rt, "editar-u2");
    assert!(hay(&rt, "volver") && hay(&rt, "volver-archivos"));
    clic(&mut rt, "volver-archivos");
    assert!(matches!(pedido(&rt).pop(), Some(Tarea::Volver(v)) if v.archivos));
}

mod en_vivo {
    use t3_actions::{Message, Pending, Server, Workspace};
    use t3_state::Link;
    use t3_state::sidebar::ThreadKey;

    use super::*;
    use crate::almacen::Almacen;
    use crate::pruebas::con_servidor::{abrir, abrir_en, casa, esperar};
    use crate::pruebas_nuevo::en_vivo::dicho;

    fn guion(dice: &str) -> String {
        format!("guion\ndi {dice}\nfin")
    }

    fn proyeccion(rt: &Banco) -> &Projection {
        rt.state().abierto().unwrap().proyeccion.as_ref().unwrap()
    }

    fn mandar(rt: &mut Banco, texto: &str) {
        rt.update(|s, tx| {
            s.escrito_mut().texto.replace_text(texto);
            tx.focus(crate::compositor::ESCRIBIR, false);
        });
        cuadros(rt, 2);
        con(rt, Key::Enter, Mods::default());
    }

    /// El ítem de la última fila de ese tipo que dice eso.
    fn fila(rt: &Banco, tipo: &str, dice: &str) -> String {
        let mut todas = proyeccion(rt).visible_turn_items.iter().rev();
        let una = todas.find(|v| {
            v.item["type"] == tipo && v.item["text"].as_str().is_some_and(|t| t.contains(dice))
        });
        una.unwrap().item["id"].as_str().unwrap().to_owned()
    }

    fn quieto(rt: &Banco) -> bool {
        let e = rt.state().escrito();
        e.envios.is_empty() && rt.state().comp.datos.turno.active.is_none()
    }

    /// El servidor hace la vuelta pero acá no llega la respuesta, y la red tarda en volver.
    #[test]
    #[ignore = "necesita un servidor de prueba"]
    fn editar_y_mandar_aunque_se_corte_la_red() {
        let sesion = Almacen::en(casa()).unwrap().servidores().unwrap()[0].sesion();
        assert!(!sesion.base().contains("3773"));
        let proxy =
            crate::proxy::Proxy::start(sesion.base().trim_start_matches("http://")).unwrap();
        let directo = Server::new(Link::open(sesion).unwrap());
        let id = crate::devices_pruebas::hilo_de_guion(
            &directo,
            "di Uno.",
            t3_actions::RuntimeMode::FullAccess,
        );
        let mut rt = abrir_en(&crate::pruebas_nuevo::en_vivo::detras_de(&proxy, "volver"));
        esperar(&mut rt, "el hilo", |rt| {
            crate::pruebas::con_servidor::de(rt, &id).is_some()
        });
        let key = crate::pruebas::con_servidor::de(&rt, &id).unwrap();
        abrir(&mut rt, &key);
        esperar(&mut rt, "la respuesta", |rt| {
            dicho(rt).contains("Uno.") && quieto(rt)
        });
        let uno = fila(&rt, "user_message", "Uno.");
        esperar(&mut rt, "poder volver", |rt| {
            rt.state().se_edita(&key.thread, &uno) == Some(true)
        });
        proxy.mute();
        rt.update(|s, tx| s.editar_desde(&uno, tx));
        cuadros(&mut rt, 2);
        rt.update(|s, _| s.escrito_mut().texto.clear());
        mandar(&mut rt, &guion("Corregido."));
        std::thread::sleep(std::time::Duration::from_millis(700));
        proxy.down(true);
        for _ in 0..15 {
            cuadros(&mut rt, 1);
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        assert!(
            rt.state().escrito().volviendo,
            "{:?}",
            rt.state().escrito().error
        );
        proxy.down(false);
        esperar(&mut rt, "lo corregido", |rt| {
            dicho(rt).contains("Corregido.") && quieto(rt)
        });
        let p = directo.thread(&id).unwrap();
        let suyos = p.visible_turn_items.iter();
        let suyos = suyos.filter(|v| v.item["type"] == "user_message");
        assert_eq!(suyos.count(), 1);
        assert_eq!(rt.state().escrito().error, None);
    }

    #[test]
    #[ignore = "necesita un servidor de prueba"]
    fn contestar_bifurcar_empezar_de_cero_y_volver() {
        let sesion = Almacen::en(casa()).unwrap().servidores().unwrap()[0].sesion();
        assert!(!sesion.base().contains("3773"));
        let directo = Server::new(Link::open(sesion).unwrap());
        let config = directo.config().unwrap();
        assert!(
            config.providers.iter().any(|p| p.instance == "guion"),
            "este servidor no tiene el agente de guion: contestaría uno de verdad"
        );
        let mut rt = abrir_en(&casa());
        esperar(&mut rt, "la lista", |rt| {
            !rt.state().barra.lado.shelves.is_empty()
        });
        let entorno = rt.state().servidores[0].0.clone();
        let proyectos = directo.shell().unwrap()["projects"].clone();
        let proyecto = proyectos.as_array().unwrap().iter();
        let proyecto = proyecto
            .rev()
            .find(|p| {
                let raiz = std::path::Path::new(p["workspaceRoot"].as_str().unwrap_or_default());
                raiz.ends_with("proyecto-de-prueba") && raiz.is_dir()
            })
            .expect("falta el proyecto de prueba");
        let guion_ =
            t3_actions::Selection::read(&json!({ "instanceId": "guion", "model": "guion" }));
        let mut nuevo = directo
            .new_thread(&config, proyecto, guion_.as_ref(), 0)
            .unwrap();
        nuevo.selection = guion_.unwrap();
        nuevo.workspace = Workspace::Project;
        let primero = Pending::launch(&nuevo, &Message::new(guion("Uno."))).unwrap();
        directo.deliver(primero).unwrap();
        let key = ThreadKey {
            environment: entorno.clone(),
            thread: nuevo.id.as_str().into(),
        };
        abrir(&mut rt, &key);
        esperar(&mut rt, "la primera respuesta", |rt| {
            dicho(rt).contains("Uno.") && quieto(rt)
        });

        // Contestar: el servidor recibe a qué, y el agente también.
        let uno = fila(&rt, "assistant_message", "Uno.");
        rt.update(|s, tx| s.responder(&uno, tx));
        let archivo = casa().join("nota.txt");
        std::fs::write(&archivo, "una nota").unwrap();
        rt.update(|s, _| s.adjuntar(std::slice::from_ref(&archivo)));
        // La referencia va en el primer renglón, y `guion` tiene que estar solo en el suyo.
        mandar(&mut rt, &format!("¿Seguro?\n{}", guion("Dos.")));
        esperar(&mut rt, "la segunda respuesta", |rt| {
            dicho(rt).contains("Dos.") && quieto(rt)
        });
        let suyo = |rt: &Banco| {
            let mut todos = proyeccion(rt).messages.iter().rev();
            todos.find(|m| m["role"] == "user").unwrap().clone()
        };
        let citada = &suyo(&rt)["context"]["records"][0]["citation"];
        assert_eq!(citada["text"], "Uno.");

        // Bifurcar abre otro hilo con lo mismo.
        mandar(&mut rt, "/fork");
        esperar(&mut rt, "el hilo nuevo", |rt| {
            rt.state().activo.as_ref() != Some(&key)
        });
        esperar(&mut rt, "lo que ya se habló", |rt| {
            let a = rt.state().abierto().unwrap();
            let items = a.proyeccion.iter().flat_map(|p| &p.visible_turn_items);
            items.filter(|v| v.visibility == "inherited").count() >= 4
        });
        abrir(&mut rt, &key);

        // Volver al último pedido: el hilo lo pierde y el compositor lo recupera.
        let dos = fila(&rt, "user_message", "Dos.");
        esperar(&mut rt, "poder volver", |rt| {
            rt.state().se_edita(&key.thread, &dos) == Some(true)
        });
        // Es el último y no cambió archivos: no pregunta.
        rt.update(|s, tx| s.editar_desde(&dos, tx));
        cuadros(&mut rt, 2);
        // El texto está en el acto; el servidor termina después.
        assert!(rt.state().escrito().volviendo);
        assert!(escrito(&rt).contains("Dos."));
        let desde = std::time::Instant::now();
        esperar(&mut rt, "lo que decía", |rt| {
            !rt.state().escrito().volviendo
        });
        println!("el servidor tardó {:?} en volver", desde.elapsed());
        assert_eq!(rt.state().escrito().error, None);
        let e = rt.state().escrito();
        assert_eq!(&*e.texto.text, format!("¿Seguro?\n{}", guion("Dos.")));
        assert!(e.responde.is_some());
        esperar(&mut rt, "su archivo", |rt| {
            let suyos = &rt.state().escrito().adjuntos;
            suyos.len() == 1 && matches!(suyos[0].paso, crate::adjuntos::Subida::Listo(_))
        });
        esperar(&mut rt, "el hilo sin ese pedido", |rt| {
            let mut items = proyeccion(rt).visible_turn_items.iter();
            !items.any(|v| v.item["id"] == *dos)
        });
        rt.update(|s, _| {
            let id = s.escrito().adjuntos[0].id.clone();
            s.sacar_adjunto(&id);
            s.dejar_de_responder();
            s.escrito_mut().texto.clear();
        });

        // Editar y mandar sin esperar: sale una vez, después de volver. Se cuentan los pedidos: al volver, el
        // agente de guion relee la historia y contesta con el primero.
        let pedidos = |rt: &Banco, dice: &str| {
            let todos = proyeccion(rt).visible_turn_items.iter();
            let suyos = todos.filter(|v| v.item["type"] == "user_message");
            let dicen = suyos.filter(|v| v.item["text"].as_str().is_some_and(|t| t.contains(dice)));
            dicen.count()
        };
        mandar(&mut rt, &guion("A corregir."));
        esperar(&mut rt, "lo que se va a corregir", |rt| {
            pedidos(rt, "A corregir.") == 1 && quieto(rt)
        });
        let mal = fila(&rt, "user_message", "A corregir.");
        esperar(&mut rt, "poder volver otra vez", |rt| {
            rt.state().se_edita(&key.thread, &mal) == Some(true)
        });
        rt.update(|s, tx| s.editar_desde(&mal, tx));
        cuadros(&mut rt, 2);
        rt.update(|s, _| s.escrito_mut().texto.clear());
        mandar(&mut rt, &guion("Corregido."));
        assert!(rt.state().escrito().volviendo && escrito(&rt).is_empty());
        esperar(&mut rt, "lo corregido", |rt| {
            pedidos(rt, "Corregido.") == 1 && quieto(rt)
        });
        assert_eq!(pedidos(&rt, "A corregir."), 0);

        // Empezar de cero.
        mandar(&mut rt, "/clear");
        assert!(hay(&rt, "de-cero"));
        mandar(&mut rt, &guion("Tres."));
        esperar(&mut rt, "la tercera respuesta", |rt| {
            dicho(rt).contains("Tres.") && quieto(rt)
        });
        let ultimo = proyeccion(&rt).runs.last().unwrap().clone();
        assert_eq!(ultimo["freshContext"], true);
    }
}

/// Un turno que terminó sin contestar nada no sigue pensando.
#[test]
fn solo_piensa_mientras_el_servidor_trabaja() {
    let dice = |estado: &str| {
        let mut p = charla();
        p.visible_turn_items.retain(|v| &*v.source_item_id != "s2");
        let mut run = (*p.runs[1]).clone();
        run["status"] = estado.into();
        p.runs[1] = run.into();
        let mut rt = abierta(p);
        cuadros(&mut rt, 60);
        let todos = rt.runtime().elements();
        todos.iter().any(|e| e.text.as_deref() == Some("Thinking"))
    };
    assert!(dice("running"));
    assert!(!dice("completed"));
}
