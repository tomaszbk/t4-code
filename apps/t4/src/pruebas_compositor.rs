//! El compositor sin ventana y sin red: un servidor de mentira anota lo que se le pide.

use rune::{Key, KeyEvent, Mods};
use serde_json::{Value, json};
use t3_actions::{Config, Failure, InteractionMode, Pending, Receipt, RuntimeMode};
use t3_state::Projection;
use t3_state::sidebar::ThreadKey;

use crate::compositor::{Boton, ESCRIBIR, Paso};
use crate::hilo::Abierto;
use crate::medir::Banco;
use crate::obrero::{Que, Tarea, Vuelta};
use crate::pruebas::{clic, cuadros, hay, nueva, proyeccion, tecla};

/// Un servidor con dos proveedores: uno completo y otro que no planifica ni edita solo.
pub fn config() -> Config {
    let niveles = |todos: &[&str]| -> Vec<Value> {
        let uno =
            |v: &&str| json!({ "id": v.to_lowercase(), "label": v, "isDefault": *v == "High" });
        todos.iter().map(uno).collect()
    };
    Config::read(&json!({
        "environment": { "environmentId": "e", "label": "Prueba", "serverVersion": "0.1.17",
            "capabilities": { "freshContext": true, "fileAttachments": { "maxUploadBytes": 52428800 } } },
        "settings": { "defaultRuntimeMode": "full-access", "providerInstances": {
            "claudeAgent": { "driver": "claudeAgent", "enabled": true },
            "eco": { "driver": "acpRegistry", "enabled": true } } },
        "providers": [
            { "instanceId": "claudeAgent", "driver": "claudeAgent", "displayName": "Claude", "enabled": true,
              "installed": true, "status": "ready", "auth": { "status": "authenticated" }, "showInteractionModeToggle": true,
              "models": [
                { "slug": "opus", "name": "Claude Opus 5.6", "shortName": "Opus 5.6", "isDefault": true, "capabilities": { "optionDescriptors": [
                    { "id": "effort", "label": "Effort", "type": "select", "role": "reasoning",
                      "options": niveles(&["Low", "Medium", "High", "Max"]) },
                    { "id": "fastMode", "label": "Fast mode", "type": "boolean" } ] } },
                { "slug": "sonnet", "name": "Claude Sonnet 5.6", "shortName": "Sonnet 5.6" },
                { "slug": "viejo", "name": "Claude Viejo", "isLegacy": true } ] },
            { "instanceId": "eco", "driver": "acpRegistry", "displayName": "Eco", "enabled": true, "installed": true,
              "status": "ready", "supportedRuntimeModes": ["approval-required", "full-access"],
              "models": [{ "slug": "eco-1", "name": "Eco 1" }] },
        ],
    }))
}

pub fn key() -> ThreadKey {
    ThreadKey {
        environment: "e".into(),
        thread: "h".into(),
    }
}

/// Un hilo con sus turnos: `(id, estado, texto)`.
pub fn hilo(turnos: &[(&str, &str, &str)]) -> Projection {
    let mut p = proyeccion(
        "h",
        json!([{ "type": "user_message", "status": "completed", "text": "hola" }]),
    );
    p.thread = json!({ "id": "h", "title": "Inventado", "projectId": "p", "runtimeMode": "full-access",
        "interactionMode": "default", "modelSelection": { "instanceId": "claudeAgent", "model": "opus" } })
    .into();
    for (i, (id, estado, texto)) in turnos.iter().enumerate() {
        let mensaje = format!("m-{id}");
        p.runs.push(
            json!({ "id": id, "ordinal": i, "status": estado, "userMessageId": mensaje, "queuePosition": i,
                    "startedAt": "2026-01-01T00:00:00.000Z" })
            .into(),
        );
        p.messages
            .push(json!({ "id": mensaje, "text": texto }).into());
    }
    p
}

pub fn poner(rt: &mut Banco, p: Projection) {
    rt.update(|s, tx| {
        s.hilos.retain(|a| a.key != key());
        s.hilos.insert(0, Abierto::quieto(key(), p));
        s.poner_activo(key());
        tx.request_poll();
    });
    cuadros(rt, 3);
}

pub fn abierta(p: Projection) -> Banco {
    let mut rt = nueva(|s| s.comp.de_prueba("e", Some(config())));
    poner(&mut rt, p);
    rt
}

pub fn escribir(rt: &mut Banco, que: &str) {
    rt.update(|_, tx| tx.focus(ESCRIBIR, false));
    cuadros(rt, 1);
    for c in que.chars() {
        tecla(rt, Key::Text(c.to_string()));
    }
}

pub fn con(rt: &mut Banco, key: Key, mods: Mods) {
    rt.runtime_mut().key(KeyEvent { key, mods });
    cuadros(rt, 2);
}

pub fn escrito(rt: &Banco) -> &str {
    &rt.state().escrito().texto.text
}

pub fn pedido(rt: &Banco) -> Vec<Tarea> {
    rt.state().comp.anotado("e")
}

/// El único mensaje que se mandó.
fn mandado(rt: &Banco) -> (Pending, bool) {
    let mut todo = pedido(rt);
    assert_eq!(todo.len(), 1);
    match todo.remove(0) {
        Tarea::Mensaje {
            pending, dudoso, ..
        } => (pending, dudoso),
        _ => panic!("no era un mensaje"),
    }
}

pub fn acciones(rt: &Banco) -> Vec<Que> {
    let todo = pedido(rt).into_iter();
    todo.filter_map(|t| match t {
        Tarea::Accion { que, .. } => Some(que),
        _ => None,
    })
    .collect()
}

pub fn contestar(rt: &mut Banco, v: Vuelta) {
    rt.update(|s, tx| {
        let ahora = s.reloj;
        s.comp.contestar(v, ahora);
        tx.request_poll();
    });
    cuadros(rt, 2);
}

pub fn listo() -> Result<Receipt, Failure> {
    Ok(Receipt {
        value: Value::Null,
        recovered: false,
    })
}

#[test]
fn se_escribe_en_varias_lineas_y_se_manda() {
    let mut rt = abierta(hilo(&[]));
    assert_eq!(boton(&rt), Boton::Enviar);
    escribir(&mut rt, "hola");
    con(
        &mut rt,
        Key::Enter,
        Mods {
            shift: true,
            ..Mods::default()
        },
    );
    escribir(&mut rt, "chau");
    assert_eq!(escrito(&rt), "hola\nchau");
    tecla(&mut rt, Key::Enter);
    let (p, dudoso) = mandado(&rt);
    let dicho = p.saved().unwrap();
    assert_eq!(
        (dicho["text"].as_str(), dudoso),
        (Some("hola\nchau"), false)
    );
    assert_eq!(dicho["deliveryIntent"], "auto");
    assert_eq!(escrito(&rt), "");
    // Recién se anuncia si tarda.
    let fila = format!("envio-{}", p.id());
    assert!(!hay(&rt, &fila));
    cuadros(&mut rt, 40);
    assert!(hay(&rt, &fila));
    let v = Vuelta::Mensaje {
        key: key(),
        id: p.id().into(),
        como: listo(),
    };
    contestar(&mut rt, v);
    let mut con_el = hilo(&[]);
    con_el
        .messages
        .push(json!({ "id": dicho["messageId"], "text": "hola\nchau" }).into());
    poner(&mut rt, con_el);
    assert!(!hay(&rt, &fila));
}

fn boton(rt: &Banco) -> Boton {
    let s = rt.state();
    s.comp.boton(&key(), s.reloj, false)
}

#[test]
fn uno_en_duda_se_termina_una_sola_vez() {
    let mut rt = abierta(hilo(&[]));
    escribir(&mut rt, "importante");
    tecla(&mut rt, Key::Enter);
    let (p, _) = mandado(&rt);
    let id = p.id().to_owned();
    let v = Vuelta::Mensaje {
        key: key(),
        id: id.clone(),
        como: Err(Failure::Uncertain(p)),
    };
    contestar(&mut rt, v);
    assert!(hay(&rt, &format!("envio-{id}")));
    assert!(pedido(&rt).is_empty(), "no hay que insistir enseguida");
    // Al rato se pregunta por el mismo, y no se vuelve a mandar otro.
    cuadros(&mut rt, 60 * 6);
    let (otra, dudoso) = mandado(&rt);
    assert_eq!((otra.id(), dudoso), (id.as_str(), true));
    cuadros(&mut rt, 60 * 6);
    assert!(pedido(&rt).is_empty());
    assert!(matches!(rt.state().escrito().envios[0].paso, Paso::Duda(_)));
}

#[test]
fn lo_que_no_salio_vuelve_sin_pisar_lo_nuevo() {
    let mut rt = abierta(hilo(&[]));
    escribir(&mut rt, "primero");
    tecla(&mut rt, Key::Enter);
    let (p, _) = mandado(&rt);
    escribir(&mut rt, "segundo");
    let v = Vuelta::Mensaje {
        key: key(),
        id: p.id().into(),
        como: Err(Failure::Offline),
    };
    contestar(&mut rt, v);
    assert_eq!(escrito(&rt), "primero\n\nsegundo");
    assert!(hay(&rt, "compositor-error"));
    clic(&mut rt, "cerrar-error");
    assert!(!hay(&rt, "compositor-error"));
}

#[test]
fn cada_hilo_guarda_su_borrador() {
    let mut rt = abierta(hilo(&[]));
    escribir(&mut rt, "para h");
    let otro = ThreadKey {
        thread: "otro".into(),
        ..key()
    };
    rt.update(|s, _| s.poner_activo(otro));
    cuadros(&mut rt, 2);
    assert_eq!(escrito(&rt), "");
    rt.update(|s, _| s.poner_activo(key()));
    cuadros(&mut rt, 2);
    assert_eq!(escrito(&rt), "para h");
    // Escribir sin foco en ningún lado también va al compositor.
    rt.update(|_, tx| tx.blur());
    cuadros(&mut rt, 1);
    tecla(&mut rt, Key::Text("!".into()));
    assert_eq!(escrito(&rt), "para h!");
}

#[test]
fn sin_permiso_o_sin_red_no_se_manda_y_se_dice() {
    let mut rt = nueva(|_| {});
    poner(&mut rt, hilo(&[]));
    escribir(&mut rt, "hola");
    tecla(&mut rt, Key::Enter);
    assert_eq!(escrito(&rt), "hola", "sin conexión el texto se queda");
    assert!(hay(&rt, "compositor-error"));

    let mut rt = abierta(hilo(&[("r1", "running", "uno"), ("r2", "queued", "dos")]));
    rt.update(|s, tx| {
        s.comp.permitir("e", false);
        tx.request_poll();
    });
    cuadros(&mut rt, 2);
    assert!(hay(&rt, "solo-lectura") && !hay(&rt, "compositor"));
    assert!(hay(&rt, "cola-r2") && !hay(&rt, "sacar-r2"));
    tecla(&mut rt, Key::Text("x".into()));
    assert!(pedido(&rt).is_empty());
}

#[test]
fn con_el_agente_trabajando_se_para_se_redirige_o_se_encola() {
    let mut rt = abierta(hilo(&[("r1", "running", "uno")]));
    assert_eq!(boton(&rt), Boton::Parar);
    // Intro sin nada escrito no lo para.
    escribir(&mut rt, "");
    tecla(&mut rt, Key::Enter);
    assert!(pedido(&rt).is_empty());
    clic(&mut rt, "parar");
    assert_eq!(acciones(&rt), [Que::Parar]);
    assert_eq!(boton(&rt), Boton::Parando);
    let mut otra = abierta(hilo(&[("r1", "running", "uno")]));
    escribir(&mut otra, "");
    tecla(&mut otra, Key::Escape);
    assert_eq!(acciones(&otra), [Que::Parar], "Esc también lo para");

    escribir(&mut rt, "ya");
    assert_eq!(boton(&rt), Boton::Redirigir);
    tecla(&mut rt, Key::Enter);
    let intencion = |p: Pending| p.saved().unwrap().clone();
    assert_eq!(intencion(mandado(&rt).0)["deliveryIntent"], "steer");
    escribir(&mut rt, "despues");
    con(
        &mut rt,
        Key::Enter,
        Mods {
            cmd: true,
            ..Mods::default()
        },
    );
    assert_eq!(
        intencion(mandado(&rt).0)["dispatchMode"]["type"],
        "queue_after_active"
    );
}

#[test]
fn la_cola_se_ordena_se_edita_y_se_vacia() {
    let turnos = [
        ("r1", "running", "uno"),
        ("r2", "queued", "dos"),
        ("r3", "queued", "tres"),
    ];
    let mut rt = abierta(hilo(&turnos));
    clic(&mut rt, "subir-r2");
    assert!(pedido(&rt).is_empty(), "ya es el primero");
    let cola = |r: &str| Que::Cola(r.into());
    clic(&mut rt, "subir-r3");
    assert_eq!(acciones(&rt), [cola("r3")]);
    // Mientras se guarda no se le puede pedir otra cosa.
    assert!(!hay(&rt, "sacar-r3"));
    let v = Vuelta::Accion {
        key: key(),
        que: cola("r3"),
        como: listo(),
    };
    contestar(&mut rt, v);
    clic(&mut rt, "sacar-r3");
    assert_eq!(acciones(&rt), [cola("r3")]);

    let ctrl = Mods {
        ctrl: true,
        ..Mods::default()
    };
    let mut otra = abierta(hilo(&[
        ("r1", "starting", "uno"),
        ("r2", "queued", "dos"),
        ("r3", "queued", "tres"),
    ]));
    con(&mut otra, Key::Enter, ctrl);
    assert_eq!(acciones(&otra), [cola("r2")], "⌃↵ manda ya el primero");

    escribir(&mut rt, "borrador");
    clic(&mut rt, "editar-r2");
    assert_eq!(escrito(&rt), "dos");
    assert_eq!(boton(&rt), Boton::GuardarEdicion);
    tecla(&mut rt, Key::Escape);
    assert_eq!(escrito(&rt), "borrador");
    clic(&mut rt, "editar-r2");
    escribir(&mut rt, "!");
    tecla(&mut rt, Key::Enter);
    let edicion = Que::Edicion("r2".into());
    assert_eq!(acciones(&rt), std::slice::from_ref(&edicion));
    let v = Vuelta::Accion {
        key: key(),
        que: edicion,
        como: listo(),
    };
    contestar(&mut rt, v);
    assert_eq!(escrito(&rt), "borrador");

    // Si sale mientras se lo cambia, no se pierde nada de lo escrito.
    clic(&mut rt, "editar-r2");
    escribir(&mut rt, "?");
    poner(&mut rt, hilo(&[("r1", "running", "uno")]));
    assert_eq!(escrito(&rt), "dos?\n\nborrador");
    assert!(hay(&rt, "compositor-error"));
}

#[test]
fn modelo_esfuerzo_permisos_y_plan() {
    // Empezar a planificar no se ofrece; un hilo que ya planifica se puede sacar.
    let mut rt = abierta(hilo(&[]));
    assert!(!hay(&rt, "modo-plan"));
    let mut p = hilo(&[]);
    let mut planea = (*p.thread).clone();
    planea["interactionMode"] = "plan".into();
    p.thread = planea.into();
    poner(&mut rt, p);
    clic(&mut rt, "modo-plan");
    assert_eq!(acciones(&rt), [Que::Plan(InteractionMode::Default)]);

    let mut rt = abierta(hilo(&[]));
    clic(&mut rt, "elegir-modelo");
    assert!(hay(&rt, "menu-modelo") && hay(&rt, "opcion-effort-max"));
    assert!(!hay(&rt, "modelo-claudeAgent-viejo"));
    clic(&mut rt, "opcion-effort-max");
    clic(&mut rt, "velocidad-fast");
    let modelo = |q: &Que| match q {
        Que::Modelo(s) => s.json(),
        _ => panic!("{q:?}"),
    };
    let dos = acciones(&rt);
    assert_eq!(
        modelo(&dos[1])["options"],
        json!([{ "id": "effort", "value": "max" }, { "id": "fastMode", "value": true }])
    );
    // Buscar y elegir con el teclado. Otro proveedor espera al próximo mensaje.
    for c in "eco".chars() {
        tecla(&mut rt, Key::Text(c.to_string()));
    }
    tecla(&mut rt, Key::Enter);
    assert!(acciones(&rt).is_empty());
    tecla(&mut rt, Key::Escape);
    assert!(!hay(&rt, "menu-modelo"));
    assert_eq!(rt.state().comp.datos.modelo, "Eco 1");
    escribir(&mut rt, "hola");
    tecla(&mut rt, Key::Enter);
    let (p, _) = mandado(&rt);
    assert_eq!(p.saved().unwrap()["modelSelection"]["instanceId"], "eco");

    // Eco no sabe aceptar solo los cambios.
    assert!(pedido(&rt).is_empty());
    clic(&mut rt, "elegir-modelo");
    clic(&mut rt, "permisos-del-pie");
    assert!(hay(&rt, "menu-permisos"));
    clic(&mut rt, "permisos-auto-accept-edits");
    assert!(acciones(&rt).is_empty());
    clic(&mut rt, "permisos-approval-required");
    assert_eq!(
        acciones(&rt),
        [Que::Permisos(RuntimeMode::ApprovalRequired)]
    );
    assert!(hay(&rt, "elegir-permisos"), "ya no son los de siempre");
}

/// Todo el camino contra un servidor de prueba, con el agente de guion: `T4_HOME` con él emparejado.
///
///     T4_HOME=… cargo test -p t4 -- --ignored una_charla_entera
#[test]
#[ignore = "necesita un servidor de prueba"]
fn una_charla_entera() {
    use crate::almacen::Almacen;
    use crate::borradores::Bandeja;
    use crate::pruebas::con_servidor::{abrir, abrir_en, casa, esperar, hilos};
    use t3_actions::{Message, Selection, Server};
    use t3_state::Link;

    let sesion = Almacen::en(casa()).unwrap().servidores().unwrap()[0].sesion();
    assert!(!sesion.base().contains("3773"));
    let servidor = Server::new(Link::open(sesion).unwrap());
    let carpeta = casa().join("proyecto-de-prueba");
    let proyecto = servidor
        .add_project(&carpeta.to_string_lossy(), true)
        .unwrap();
    let nuevo = servidor
        .new_thread(
            &servidor.config().unwrap(),
            &json!({ "id": proyecto.id, "workspaceRoot": carpeta }),
            Some(&Selection::new("guion", "guion")),
            0,
        )
        .unwrap();
    assert_eq!(
        nuevo.selection.instance, "guion",
        "este servidor no tiene el agente de guion: contestaría uno de verdad"
    );
    servidor.launch(&nuevo, None).unwrap();

    let mut rt = abrir_en(&casa());
    esperar(&mut rt, "el hilo en la barra", |rt| {
        hilos(rt).iter().any(|k| *k.thread == *nuevo.id)
    });
    let k = hilos(&rt)
        .into_iter()
        .find(|k| *k.thread == *nuevo.id)
        .unwrap();
    abrir(&mut rt, &k);
    esperar(&mut rt, "los modelos", |rt| {
        rt.state().comp.datos.proveedor.is_some()
    });
    let guion = |rt: &mut Banco, pasos: &[&str]| {
        for l in pasos {
            escribir(rt, l);
            let mayus = Mods {
                shift: true,
                ..Mods::default()
            };
            con(rt, Key::Enter, mayus);
        }
        escribir(rt, "fin");
    };
    // Lo que contestó el agente, según lo que se dibuja.
    let dicho = |rt: &Banco| -> String {
        let a = rt.state().abierto().unwrap();
        let p = a.proyeccion.as_ref().unwrap();
        let suyos = p.messages.iter().filter(|m| m["role"] == "assistant");
        suyos.filter_map(|m| m["text"].as_str()).collect()
    };
    let turno = |rt: &Banco| rt.state().comp.datos.turno.clone();

    // Escribir y mandar: el texto se va del compositor, y llega la respuesta.
    guion(&mut rt, &["guion", "di Primera respuesta."]);
    tecla(&mut rt, Key::Enter);
    assert_eq!(escrito(&rt), "");
    esperar(&mut rt, "la respuesta", |rt| {
        dicho(rt).contains("Primera respuesta.") && turno(rt).active.is_none()
    });
    assert!(rt.state().escrito().envios.is_empty());

    // Otro que tarda, y uno a la cola mientras tanto.
    guion(&mut rt, &["guion", "di Trabajando.", "espera 60000"]);
    tecla(&mut rt, Key::Enter);
    esperar(&mut rt, "que trabaje", |rt| {
        dicho(rt).contains("Trabajando.") && boton_de(rt) == Boton::Parar
    });
    guion(&mut rt, &["guion", "di Salió de la cola."]);
    let comando = Mods {
        cmd: true,
        ..Mods::default()
    };
    con(&mut rt, Key::Enter, comando);
    esperar(&mut rt, "la cola", |rt| turno(rt).queue.len() == 1);
    let run = turno(&rt).queue[0].run.clone();
    assert!(hay(&rt, &format!("cola-{run}")));
    clic(&mut rt, &format!("editar-{run}"));
    rt.update(|s, _| {
        s.escrito_mut()
            .texto
            .replace_text("guion\ndi Editado en la cola.\nfin");
    });
    tecla(&mut rt, Key::Enter);
    esperar(&mut rt, "el cambio", |rt| {
        turno(rt).queue[0].text.contains("Editado") && rt.state().escrito().edicion.is_none()
    });

    // Parar, cambiar de modelo y seguir con la cola.
    clic(&mut rt, "parar");
    esperar(&mut rt, "que pare", |rt| {
        turno(rt).active.is_none() && boton_de(rt) == Boton::Seguir
    });
    clic(&mut rt, "elegir-modelo");
    clic(&mut rt, "modelo-guion-guion-2");
    esperar(&mut rt, "el modelo", |rt| {
        let p = rt.state().abierto().unwrap().proyeccion.as_ref().unwrap();
        p.thread["modelSelection"]["model"] == "guion-2"
    });
    tecla(&mut rt, Key::Escape);
    clic(&mut rt, "elegir-modelo");
    clic(&mut rt, "permisos-del-pie");
    clic(&mut rt, "permisos-approval-required");
    esperar(&mut rt, "los permisos", |rt| {
        let p = rt.state().abierto().unwrap().proyeccion.as_ref().unwrap();
        p.thread["runtimeMode"] == "approval-required"
    });
    cuadros(&mut rt, 40);
    // Seguir retoma el turno cortado; la cola sigue detenida hasta que se la suelta.
    clic(&mut rt, "seguir");
    esperar(&mut rt, "que retome y termine", |rt| {
        let t = turno(rt);
        t.active.is_none() && t.resumable.is_none() && t.held
    });
    clic(&mut rt, &format!("ya-{run}"));
    esperar(&mut rt, "lo de la cola", |rt| {
        dicho(rt).contains("Editado en la cola.") && turno(rt).active.is_none()
    });
    assert!(!dicho(&rt).contains("Salió de la cola."));
    assert_eq!(rt.state().escrito().error, None);

    // Se cerró sin saber si dos mensajes salieron: uno había llegado y el otro no.
    drop(rt);
    let bandeja = Bandeja::en(&Almacen::en(casa()).unwrap());
    let preparar = |dice: &str| {
        let m = Message::new(format!("guion\ndi {dice}\nfin"));
        let p = Pending::message(&nuevo.id, &m).unwrap();
        bandeja.poner(&k.environment, &p).unwrap();
        p
    };
    servidor.deliver(preparar("Había llegado.")).unwrap();
    preparar("No había llegado.");
    let mut rt = abrir_en(&casa());
    esperar(&mut rt, "que se terminen los dos", |_| {
        bandeja.pendientes().is_empty()
    });
    abrir(&mut rt, &k);
    esperar(&mut rt, "las dos respuestas", |rt| {
        dicho(rt).contains("No había llegado.") && turno(rt).active.is_none()
    });
    for dice in ["di Había llegado.", "di No había llegado."] {
        let a = rt.state().abierto().unwrap();
        let mensajes = &a.proyeccion.as_ref().unwrap().messages;
        let veces = mensajes
            .iter()
            .filter(|m| m["role"] == "user" && m["text"].as_str().unwrap().contains(dice));
        assert_eq!(veces.count(), 1, "{dice}");
    }
    println!("hilo de prueba: {}", nuevo.id);
}

fn boton_de(rt: &Banco) -> Boton {
    let s = rt.state();
    s.comp.boton(s.activo.as_ref().unwrap(), s.reloj, false)
}

#[test]
fn enter_manda_o_baja_de_renglon_segun_lo_elegido() {
    use crate::ajustes::Envio;
    let cmd = Mods {
        cmd: true,
        ..Mods::default()
    };
    let mut rt = abierta(hilo(&[]));
    rt.update(|s, tx| s.preferir(|p| p.send_shortcut = Envio::ModEnter, tx));
    escribir(&mut rt, "hola");
    tecla(&mut rt, Key::Enter);
    escribir(&mut rt, "chau");
    assert_eq!(escrito(&rt), "hola\nchau");
    assert!(pedido(&rt).is_empty());
    con(&mut rt, Key::Enter, cmd);
    let (p, _) = mandado(&rt);
    assert_eq!(p.saved().unwrap()["text"], "hola\nchau");
    // Solo con varios renglones.
    let mut rt = abierta(hilo(&[]));
    rt.update(|s, tx| s.preferir(|p| p.send_shortcut = Envio::ModEnterMultiline, tx));
    escribir(&mut rt, "uno");
    tecla(&mut rt, Key::Enter);
    assert_eq!(mandado(&rt).0.saved().unwrap()["text"], "uno");
    escribir(&mut rt, "dos\ntres");
    tecla(&mut rt, Key::Enter);
    assert_eq!(escrito(&rt), "dos\ntres\n");
}

#[test]
fn con_cmd_enter_para_mandar_lo_otro_lleva_shift() {
    use crate::ajustes::Envio;
    let mut rt = abierta(hilo(&[("r1", "running", "uno")]));
    let normal = {
        escribir(&mut rt, "normal");
        tecla(&mut rt, Key::Enter);
        mandado(&rt).0.saved().unwrap()["deliveryIntent"].clone()
    };
    let mut rt = abierta(hilo(&[("r1", "running", "uno")]));
    rt.update(|s, tx| s.preferir(|p| p.send_shortcut = Envio::ModEnter, tx));
    let mods = |shift| Mods {
        cmd: true,
        shift,
        ..Mods::default()
    };
    escribir(&mut rt, "con cmd");
    con(&mut rt, Key::Enter, mods(false));
    assert_eq!(mandado(&rt).0.saved().unwrap()["deliveryIntent"], normal);
    escribir(&mut rt, "con shift");
    con(&mut rt, Key::Enter, mods(true));
    assert_ne!(mandado(&rt).0.saved().unwrap()["deliveryIntent"], normal);
}

/// Con algo en la cola, ⇧⌘↵ manda lo escrito; sin nada escrito, adelanta el primero.
#[test]
fn con_cmd_enter_para_mandar_lo_otro_no_adelanta_la_cola_si_hay_algo_escrito() {
    use crate::ajustes::Envio;
    let mods = Mods {
        cmd: true,
        shift: true,
        ..Mods::default()
    };
    let mut rt = abierta(hilo(&[("r1", "starting", "uno"), ("r2", "queued", "dos")]));
    rt.update(|s, tx| s.preferir(|p| p.send_shortcut = Envio::ModEnter, tx));
    escribir(&mut rt, "tres");
    con(&mut rt, Key::Enter, mods);
    assert_eq!(mandado(&rt).0.saved().unwrap()["text"], "tres");
    assert!(acciones(&rt).is_empty());
    assert_eq!(escrito(&rt), "");
    con(&mut rt, Key::Enter, mods);
    assert_eq!(acciones(&rt), [Que::Cola("r2".into())]);
}
