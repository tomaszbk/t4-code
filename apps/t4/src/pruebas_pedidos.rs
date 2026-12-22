//! Lo que piden los agentes, sin ventana: primero sin red y al final contra un servidor de prueba.

use std::sync::Arc;

use rune::{Key, Mods};
use serde_json::{Value, json};
use t3_actions::Failure;
use t3_actions::requests::{ChildRequests, Requests};
use t3_state::Projection;
use t3_state::shell::family::Asking;
use t3_state::sidebar::ThreadKey;

use crate::compositor::ESCRIBIR;
use crate::hilo::Abierto;
use crate::inventada;
use crate::medir::Banco;
use crate::obrero::{Que, Tarea, Vuelta};
use crate::pedidos::{Clave, RESPONDER};
use crate::pruebas::{clic, cuadros, hay, nueva, tecla};
use crate::pruebas_compositor::{
    abierta, acciones, con, config, contestar, escribir, escrito, hilo, key, listo, pedido, poner,
};

/// Un hilo que trabaja y espera esto: `(pedido, renglón)`.
fn espera(todo: &[(Value, Value)]) -> Projection {
    let mut p = hilo(&[("r", "running", "hola")]);
    for (pedido, item) in todo {
        if !pedido.is_null() {
            p.runtime_requests.push(pedido.clone().into());
        }
        p.turn_items.push(item.clone().into());
    }
    p
}

fn aprobacion(motivo: bool) -> (Value, Value) {
    (
        json!({ "id": "a", "kind": "command", "status": "pending",
                "responseCapability": { "type": "live", "supportsFeedback": motivo } }),
        json!({ "id": "ia", "type": "approval_request", "requestId": "a", "prompt": "rm -rf dist" }),
    )
}

/// Tres preguntas: elegir una, elegir varias, y elegir o escribir.
fn preguntas(como: &str) -> (Value, Value) {
    let opciones = |todas: &[&str]| -> Vec<Value> {
        todas
            .iter()
            .map(|o| json!({ "label": o, "description": "" }))
            .collect()
    };
    (
        json!({ "id": "q", "kind": "user_input", "status": "pending", "responseCapability": { "type": como } }),
        json!({ "id": "iq", "type": "user_input_request", "requestId": "q", "questions": [
            { "id": "base", "header": "Base", "question": "¿Cuál?", "allowCustomAnswer": false,
              "options": opciones(&["Redis", "Postgres"]) },
            { "id": "cuales", "header": "Cuáles", "question": "¿Cuáles?", "allowCustomAnswer": false,
              "multiSelect": true, "options": opciones(&["Uno", "Dos", "Tres"]) },
            { "id": "libre", "header": "Libre", "question": "¿Cómo?", "options": opciones(&["Así", "Asá"]) },
        ] }),
    )
}

fn secreto() -> (Value, Value) {
    let item = json!({ "id": "s", "type": "secret_request", "label": "NPM_TOKEN", "secretStatus": "pending",
        "reason": "Para publicar." });
    (Value::Null, item)
}

fn suyo(id: &str) -> Clave {
    (key(), id.into())
}

fn alt() -> Mods {
    Mods {
        alt: true,
        ..Mods::default()
    }
}

fn letra(c: &str) -> Key {
    Key::Text(c.into())
}

fn contesta(rt: &mut Banco, k: ThreadKey, id: &str, como: Result<(), Failure>) {
    let como = como.and_then(|()| listo());
    let que = Que::Pedido(id.into());
    contestar(rt, Vuelta::Accion { key: k, que, como });
}

fn enfocado(rt: &mut Banco) -> Option<String> {
    let mut donde = None;
    rt.update(|_, tx| donde = tx.focused().map(str::to_owned));
    donde
}

/// Por qué pregunta va, y qué se contestó de `una`.
fn va(rt: &Banco, una: &str) -> (usize, Vec<usize>, Option<String>) {
    let c = rt.state().ped.contestando(&suyo("q")).unwrap();
    let a = c.dadas[una].clone();
    (c.cual, a.chosen, a.text)
}

#[test]
fn una_aprobacion_se_contesta_una_vez_y_se_va() {
    let mut rt = abierta(espera(&[aprobacion(false)]));
    assert!(hay(&rt, "aprobacion-a") && hay(&rt, ESCRIBIR));
    clic(&mut rt, "accept-a");
    clic(&mut rt, "decline-a");
    assert_eq!(acciones(&rt), [Que::Pedido("a".into())]);
    contesta(&mut rt, key(), "a", Ok(()));
    assert!(
        !hay(&rt, "aprobacion-a"),
        "no espera a que el hilo lo muestre"
    );

    // Si no llegó, queda para volver a contestarla y dice por qué.
    let mut rt = abierta(espera(&[aprobacion(false)]));
    clic(&mut rt, "mas-a");
    assert!(hay(&rt, "menu-acceptForSession") && hay(&rt, "menu-cancel"));
    clic(&mut rt, "menu-acceptForSession");
    assert!(!hay(&rt, "menu-aprobacion"));
    assert_eq!(acciones(&rt).len(), 1);
    contesta(&mut rt, key(), "a", Err(Failure::Offline));
    assert!(hay(&rt, "falla-a"));
    clic(&mut rt, "decline-a");
    assert_eq!(acciones(&rt).len(), 1);
}

#[test]
fn lo_contestado_en_otro_lado_se_cierra_solo() {
    let mut rt = abierta(espera(&[aprobacion(false), preguntas("live"), secreto()]));
    assert!(hay(&rt, "aprobacion-a") && hay(&rt, "pregunta") && hay(&rt, "secreto-s"));
    clic(&mut rt, "mas-a");
    poner(&mut rt, espera(&[]));
    for que in [
        "aprobacion-a",
        "menu-aprobacion",
        "pregunta",
        "secreto-s",
        "pedidos",
    ] {
        assert!(!hay(&rt, que), "{que}");
    }
    assert!(hay(&rt, ESCRIBIR) && rt.state().comp.menu.is_none());
}

#[test]
fn un_mensaje_rechaza_y_le_dice_que_hacer() {
    let mut rt = abierta(espera(&[aprobacion(true)]));
    escribir(&mut rt, "mejor no");
    tecla(&mut rt, Key::Enter);
    assert_eq!(acciones(&rt), [Que::Pedido("a".into())]);
    assert_eq!(escrito(&rt), "");
    contesta(&mut rt, key(), "a", Err(Failure::Offline));
    assert_eq!(escrito(&rt), "mejor no", "lo escrito no se pierde");
}

#[test]
fn las_preguntas_se_contestan_con_el_teclado() {
    let mut rt = abierta(espera(&[preguntas("live")]));
    assert!(!hay(&rt, ESCRIBIR) && !hay(&rt, RESPONDER));
    // Un número elige, y al rato pasa sola a la siguiente.
    tecla(&mut rt, letra("2"));
    assert_eq!(va(&rt, "base"), (0, vec![1], None));
    cuadros(&mut rt, 20);
    assert_eq!(va(&rt, "base").0, 1);
    // De varias, se marcan y desmarcan sin pasar.
    for n in ["1", "3", "1", "9"] {
        tecla(&mut rt, letra(n));
    }
    cuadros(&mut rt, 20);
    assert_eq!(va(&rt, "cuales"), (1, vec![2], None));
    tecla(&mut rt, Key::Enter);
    // En la que admite texto el foco va al campo: un número se escribe, y con ⌥ elige.
    cuadros(&mut rt, 3);
    assert_eq!(enfocado(&mut rt).as_deref(), Some(RESPONDER));
    tecla(&mut rt, letra("7"));
    assert_eq!(va(&rt, "libre"), (2, vec![], Some("7".into())));
    clic(&mut rt, "pregunta-anterior");
    assert_eq!(va(&rt, "cuales"), (1, vec![2], None));
    clic(&mut rt, "siguiente-pregunta");
    assert_eq!(va(&rt, "libre").2.as_deref(), Some("7"));
    con(&mut rt, letra("2"), alt());
    assert_eq!(va(&rt, "libre"), (2, vec![1], None));
    // Lo que se había escrito a mano vuelve al mensaje.
    assert_eq!(escrito(&rt), "7");
    assert!(acciones(&rt).is_empty());
    cuadros(&mut rt, 20);
    tecla(&mut rt, Key::Enter);
    assert_eq!(acciones(&rt), [Que::Pedido("q".into())], "una sola vez");
    contesta(&mut rt, key(), "q", Ok(()));
    assert!(hay(&rt, ESCRIBIR));
    assert_eq!(enfocado(&mut rt).as_deref(), Some(ESCRIBIR));
}

#[test]
fn una_pregunta_se_descarta_y_lo_escrito_queda() {
    let mut rt = abierta(espera(&[preguntas("live")]));
    assert!(!hay(&rt, "descartar-pregunta"), "el agente está esperando");
    poner(&mut rt, espera(&[]));
    poner(&mut rt, espera(&[preguntas("message")]));
    for n in ["1", "2"] {
        tecla(&mut rt, letra(n));
        cuadros(&mut rt, 20);
    }
    tecla(&mut rt, Key::Enter);
    escribir_respuesta(&mut rt, "con calma");
    clic(&mut rt, "descartar-pregunta");
    assert_eq!(acciones(&rt), [Que::Pedido("q".into())]);
    assert_eq!(escrito(&rt), "con calma");
}

fn escribir_respuesta(rt: &mut Banco, que: &str) {
    cuadros(rt, 3);
    assert_eq!(enfocado(rt).as_deref(), Some(RESPONDER));
    for c in que.chars() {
        tecla(rt, letra(&c.to_string()));
    }
}

/// Responder un texto sigue lo elegido para enviar mensajes.
#[test]
fn con_cmd_enter_para_mandar_enter_no_manda_la_respuesta() {
    use crate::ajustes::Envio;
    let mut rt = abierta(espera(&[preguntas("live")]));
    rt.update(|s, tx| s.preferir(|p| p.send_shortcut = Envio::ModEnter, tx));
    for n in ["1", "2"] {
        tecla(&mut rt, letra(n));
        cuadros(&mut rt, 20);
    }
    tecla(&mut rt, Key::Enter);
    escribir_respuesta(&mut rt, "a");
    tecla(&mut rt, Key::Enter);
    tecla(&mut rt, letra("b"));
    assert!(acciones(&rt).is_empty());
    assert_eq!(va(&rt, "libre").2.as_deref(), Some("a\nb"));
    let cmd = Mods {
        cmd: true,
        ..Mods::default()
    };
    con(&mut rt, Key::Enter, cmd);
    assert_eq!(acciones(&rt), [Que::Pedido("q".into())]);
}

const VALOR: &str = "npm_inventado_123";

fn escribir_secreto(rt: &mut Banco) {
    rt.update(|_, tx| tx.focus("secreto-0-s", false));
    cuadros(rt, 1);
    for c in VALOR.chars() {
        tecla(rt, letra(&c.to_string()));
    }
}

fn lleno(rt: &Banco) -> bool {
    let campos = rt.state().ped.campos(&suyo("s"));
    campos.iter().any(|c| c.expose_secret(|v| v == VALOR))
}

/// Lo que Rune sabe del campo: lo que se dibuja y lo que lee un lector de pantalla.
fn a_la_vista(rt: &Banco) -> String {
    format!("{:?}", rt.runtime().find("secreto-0-s"))
}

#[test]
fn un_secreto_no_queda_en_ningun_lado() {
    let mut rt = abierta(espera(&[secreto()]));
    // Escribir sin elegir dónde no va al mensaje: podría ser el secreto.
    rt.update(|_, tx| tx.blur());
    tecla(&mut rt, letra("n"));
    assert_eq!(escrito(&rt), "");
    escribir_secreto(&mut rt);
    assert!(lleno(&rt) && !a_la_vista(&rt).contains(VALOR));
    // Aunque se lo esté mirando, una captura no lo guarda.
    clic(&mut rt, "ver-0-s");
    assert!(rt.state().ped.campos(&suyo("s"))[0].is_revealed());
    rt.update(|s, _| s.ped.tapar());
    assert!(!rt.state().ped.campos(&suyo("s"))[0].is_revealed() && lleno(&rt));

    clic(&mut rt, "guardar-s");
    assert_eq!(acciones(&rt), [Que::Pedido("s".into())]);
    assert!(!lleno(&rt), "mientras viaja, el campo está vacío");
    contesta(&mut rt, key(), "s", Err(Failure::Offline));
    assert!(hay(&rt, "falla-s"));
    assert!(lleno(&rt), "no hay que buscarlo de nuevo");
    assert!(!a_la_vista(&rt).contains(VALOR));
    assert_eq!(escrito(&rt), "");

    // Al irse a otro hilo se olvida.
    let otro = ThreadKey {
        thread: "otro".into(),
        ..key()
    };
    abrir(&mut rt, otro, hilo(&[]));
    poner(&mut rt, espera(&[secreto()]));
    assert!(hay(&rt, "secreto-s") && !lleno(&rt));
    clic(&mut rt, "negar-s");
    contesta(&mut rt, key(), "s", Ok(()));
    assert!(!hay(&rt, "secreto-s"));
}

fn abrir(rt: &mut Banco, k: ThreadKey, p: Projection) {
    rt.update(|s, tx| {
        s.hilos.retain(|a| a.key != k);
        s.hilos.insert(0, Abierto::quieto(k.clone(), p));
        s.poner_activo(k);
        tx.request_poll();
    });
    cuadros(rt, 3);
}

fn hijo() -> ThreadKey {
    ThreadKey {
        thread: "hijo".into(),
        ..key()
    }
}

fn llega_familia(rt: &mut Banco, esperan: Vec<Asking>) {
    rt.update(|s, tx| {
        s.familia = esperan;
        s.llego_lista();
        tx.request_poll();
    });
    cuadros(rt, 3);
}

#[test]
fn lo_de_un_subagente_se_contesta_desde_el_padre() {
    let mut p = espera(&[]);
    p.turn_items.push(
        json!({ "id": "t", "type": "subagent", "status": "running", "childThreadId": "hijo", "title": "Revisar" })
            .into(),
    );
    let mut rt = abierta(p);
    let pide = |todo| Vuelta::Hijos {
        padre: key(),
        como: Ok(vec![ChildRequests {
            thread: "hijo".into(),
            title: "Revisar".into(),
            requests: Requests::read(&espera(todo)),
        }]),
    };
    llega_familia(
        &mut rt,
        vec![Asking {
            thread: "hijo".into(),
            title: "Revisar".into(),
            through: "hijo".into(),
            at: None,
        }],
    );
    assert!(rt.state().ped.espera("hijo"));
    let leer = |t: &Tarea| matches!(t, Tarea::Hijos { hilos, .. } if hilos[0].0 == "hijo");
    assert!(pedido(&rt).iter().any(leer));
    contestar(
        &mut rt,
        pide(&[aprobacion(false), secreto(), preguntas("live")]),
    );
    // Lo que se escribe ahí es del hijo, no del padre.
    assert!(hay(&rt, "aprobacion-a") && hay(&rt, "secreto-s") && hay(&rt, "pregunta-hijo"));
    assert!(
        hay(&rt, ESCRIBIR),
        "la pregunta de otro no tapa el compositor"
    );
    clic(&mut rt, "accept-a");
    let todo = pedido(&rt);
    let va = |t: &Tarea| matches!(t, Tarea::Accion { key: k, que: Que::Pedido(id), .. } if *k == hijo() && id == "a");
    assert!(todo.iter().any(va), "se le contesta al hilo que preguntó");
    contesta(&mut rt, hijo(), "a", Ok(()));
    assert!(!hay(&rt, "aprobacion-a") && hay(&rt, "secreto-s"));
    // Alguien contestó el resto: se cierra sin esperar a leerlo.
    llega_familia(&mut rt, vec![]);
    assert!(!hay(&rt, "pedidos"));
}

#[test]
fn se_entra_a_un_subagente_y_se_vuelve() {
    let mut rt = abierta(espera(&[]));
    rt.update(|s, tx| s.abrir_subagente("hijo", tx));
    cuadros(&mut rt, 2);
    assert_eq!(rt.state().activo, Some(hijo()));
    let mut p = hilo(&[]);
    p.thread = json!({ "id": "hijo", "title": "Revisar", "creationSource": "provider",
        "lineage": { "parentThreadId": "h", "relationshipToParent": "subagent" } })
    .into();
    p.nodes.push(
        json!({ "id": "n", "kind": "root_turn", "runId": null, "status": "completed",
                "startedAt": "2026-01-01T00:00:00.000Z", "completedAt": "2026-01-01T00:01:05.000Z" })
        .into(),
    );
    abrir(&mut rt, hijo(), p);
    // Corre adentro del proveedor: no se le puede escribir.
    assert!(hay(&rt, "subagente") && !hay(&rt, ESCRIBIR));
    let interno = rt.state().ped.interno.clone().unwrap();
    assert_eq!(
        crate::pedidos_ver::como_va(&interno, 0),
        "Completed in 1m 5s"
    );
    clic(&mut rt, "hilo-padre");
    assert_eq!(rt.state().activo, Some(key()));
}

#[test]
fn lo_que_llega_mientras_se_escribe_espera_la_pausa() {
    let mut rt = abierta(espera(&[]));
    escribir(&mut rt, "hol");
    poner(&mut rt, espera(&[aprobacion(false), preguntas("live")]));
    assert!(hay(&rt, ESCRIBIR) && !hay(&rt, "pregunta") && !hay(&rt, "aprobacion-a"));
    tecla(&mut rt, letra("a"));
    assert_eq!(escrito(&rt), "hola");
    cuadros(&mut rt, 100);
    assert!(hay(&rt, "pregunta") && hay(&rt, "aprobacion-a"));
    assert_eq!(escrito(&rt), "hola");
}

#[test]
fn si_solo_se_mira_no_hay_botones() {
    let mut rt = nueva(|s| {
        s.comp.de_prueba("e", Some(config()));
        s.comp.permitir("e", false);
    });
    poner(
        &mut rt,
        espera(&[aprobacion(false), preguntas("live"), secreto()]),
    );
    assert!(hay(&rt, "aprobacion-a") && hay(&rt, "secreto-s") && hay(&rt, "pregunta-ajena"));
    for que in [
        "accept-a",
        "decline-a",
        "mas-a",
        "guardar-s",
        "secreto-0-s",
        "pregunta",
    ] {
        assert!(!hay(&rt, que), "{que}");
    }
}

#[test]
fn el_atajo_recorre_los_hilos_que_esperan() {
    let mut rt = nueva(|s| s.congelar(Arc::new(inventada::variada(s.ahora_ms()))));
    let mayus = Mods {
        cmd: true,
        shift: true,
        ..Mods::default()
    };
    let mut vistos = Vec::new();
    for _ in 0..12 {
        con(&mut rt, Key::Command('u'), mayus);
        vistos.push(rt.state().activo.clone().unwrap());
    }
    let lado = &rt.state().barra.lado;
    let filas = || lado.shelves.iter().flat_map(|s| &s.rows);
    use t3_state::sidebar::Status::*;
    let esperan: Vec<_> = filas()
        .filter(|r| matches!(r.status, Approval | Input | Action | Request))
        .map(|r| r.key.clone())
        .collect();
    assert!(esperan.len() > 1);
    // En el orden de la barra, y al final vuelve al principio.
    for (n, k) in vistos.iter().enumerate() {
        assert_eq!(*k, esperan[n % esperan.len()]);
    }
}

/// Un flujo de cada uno contra un servidor de prueba, con el agente de guion.
///
///     T4_HOME=… cargo test -p t4 -- --ignored pedidos::en_vivo
mod en_vivo {
    use std::path::Path;

    use t3_actions::{Message, NewThread, Pending, RuntimeMode, Selection, Server};
    use t3_state::Link;

    use super::*;
    use crate::almacen::Almacen;
    use crate::pruebas::con_servidor::{abrir, abrir_en, casa, esperar, hilos};

    struct Vivo {
        rt: Banco,
        servidor: Server,
        hilo: NewThread,
    }

    /// Un hilo que pide permiso para todo, abierto en la app, con este guion en marcha.
    fn arrancar(pasos: &[&str]) -> Vivo {
        let sesion = Almacen::en(casa()).unwrap().servidores().unwrap()[0].sesion();
        assert!(!sesion.base().contains("3773"));
        let servidor = Server::new(Link::open(sesion).unwrap());
        let carpeta = casa().join("proyecto-de-prueba");
        let proyecto = servidor
            .add_project(&carpeta.to_string_lossy(), true)
            .unwrap();
        let mut hilo = servidor
            .new_thread(
                &servidor.config().unwrap(),
                &json!({ "id": proyecto.id, "workspaceRoot": carpeta }),
                Some(&Selection::new("guion", "guion")),
                0,
            )
            .unwrap();
        assert_eq!(
            hilo.selection.instance, "guion",
            "este servidor no tiene el agente de guion: contestaría uno de verdad"
        );
        hilo.runtime_mode = RuntimeMode::ApprovalRequired;
        servidor.launch(&hilo, None).unwrap();
        let mut rt = abrir_en(&casa());
        let esta = |rt: &Banco| hilos(rt).into_iter().find(|k| *k.thread == *hilo.id);
        esperar(&mut rt, "el hilo en la barra", |rt| esta(rt).is_some());
        let k = esta(&rt).unwrap();
        abrir(&mut rt, &k);
        let v = Vivo { rt, servidor, hilo };
        v.mandar(pasos);
        v
    }

    impl Vivo {
        fn mandar(&self, pasos: &[&str]) {
            let m = Message::new(format!("guion\n{}\nfin", pasos.join("\n")));
            let p = Pending::message(&self.hilo.id, &m).unwrap();
            self.servidor.deliver(p).unwrap();
        }

        fn aparece(&mut self, empieza: &str) -> String {
            let clave = |rt: &Banco| -> Option<String> {
                let ped = &rt.state().ped;
                let de = |r: &Requests| {
                    let a = r.approvals.iter().map(|a| format!("accept-{}", a.id));
                    let q = r.questions.iter().map(|_| "siguiente-pregunta".to_owned());
                    let s = r.secrets.iter().map(|s| format!("guardar-{}", s.item));
                    a.chain(q).chain(s).find(|c| c.starts_with(empieza))
                };
                let hijos = ped.hijos.iter().find_map(|h| de(&h.requests));
                de(&ped.propios).or(hijos).filter(|c| hay(rt, c))
            };
            esperar(&mut self.rt, empieza, |rt| clave(rt).is_some());
            clave(&self.rt).unwrap()
        }

        fn dice(&mut self, que: &str) -> String {
            esperar(&mut self.rt, que, |rt| dicho(rt).contains(que));
            dicho(&self.rt)
        }
    }

    fn dicho(rt: &Banco) -> String {
        let p = rt.state().abierto().and_then(|a| a.proyeccion.as_ref());
        let suyos = p.into_iter().flat_map(|p| &p.messages);
        let suyos = suyos.filter(|m| m["role"] == "assistant");
        suyos.filter_map(|m| m["text"].as_str()).collect()
    }

    #[test]
    #[ignore = "necesita un servidor de prueba"]
    fn una_aprobacion() {
        let mut v = arrancar(&["permiso rm -rf dist", "permiso rm -rf otra", "di Listo."]);
        let primera = v.aparece("accept-");
        clic(&mut v.rt, &primera);
        esperar(&mut v.rt, "la segunda", |rt| {
            let a = rt.state().aprobacion_abierta();
            a.is_some_and(|a| a.detail.contains("otra"))
        });
        // La segunda se rechaza desde otro lado: acá se cierra sola.
        let p = v.servidor.thread(&v.hilo.id).unwrap();
        let a = Requests::read(&p).approvals.remove(0);
        let no = t3_actions::requests::Decision::Decline;
        v.servidor.decide(&v.hilo.id, &a, no, None).unwrap();
        esperar(&mut v.rt, "que se cierre", |rt| !hay(rt, "pedidos"));
        v.dice("Listo.");
    }

    #[test]
    #[ignore = "necesita un servidor de prueba"]
    fn unas_preguntas() {
        let mut v = arrancar(&[
            r#"pregunta Datos | {"type":"object","required":["base"],"properties":{"base":{"type":"string","title":"Base","oneOf":[{"const":"redis","title":"Redis"},{"const":"pg","title":"Postgres"}]},"nota":{"type":"string","title":"Nota"}}}"#,
        ]);
        v.aparece("siguiente-pregunta");
        tecla(&mut v.rt, letra("2"));
        cuadros(&mut v.rt, 20);
        escribir_respuesta(&mut v.rt, "sin apuro");
        tecla(&mut v.rt, Key::Enter);
        let todo = v.dice("respuesta: ");
        assert!(
            todo.contains(r#""base":"pg""#) && todo.contains("sin apuro"),
            "{todo}"
        );
        esperar(&mut v.rt, "el compositor", |rt| hay(rt, ESCRIBIR));
    }

    fn lo_tiene(carpeta: &Path, valor: &str) -> Vec<String> {
        let mut todos = Vec::new();
        for uno in std::fs::read_dir(carpeta).unwrap().flatten() {
            let ruta = uno.path();
            if uno.file_type().unwrap().is_dir() {
                todos.extend(lo_tiene(&ruta, valor));
            } else if let Ok(dice) = std::fs::read(&ruta)
                && dice.windows(valor.len()).any(|v| v == valor.as_bytes())
            {
                todos.push(ruta.display().to_string());
            }
        }
        todos
    }

    #[test]
    #[ignore = "necesita un servidor de prueba"]
    fn un_secreto() {
        let mut v = arrancar(&[
            r#"mcp request_secret {"label":"NPM_TOKEN","reason":"Para publicar.","delivery":"file"}"#,
            "di Listo.",
        ]);
        let guardar = v.aparece("guardar-");
        let campo = guardar.replace("guardar-", "secreto-0-");
        v.rt.update(|_, tx| tx.focus(campo, false));
        cuadros(&mut v.rt, 1);
        // Distinto cada vez: no puede haber quedado de otra corrida.
        let valor = format!("inventado-{}", v.hilo.id);
        for c in valor.chars() {
            tecla(&mut v.rt, letra(&c.to_string()));
        }
        tecla(&mut v.rt, Key::Enter);
        let todo = v.dice("Listo.");
        assert!(!hay(&v.rt, &guardar) && !todo.contains(&valor));
        // El agente recibió un archivo con el valor exacto.
        let ruta = todo
            .split('"')
            .find(|p| p.starts_with('/'))
            .expect("sin archivo");
        assert_eq!(std::fs::read_to_string(ruta).unwrap(), valor);
        // Lo que se guarda al cerrar también cuenta.
        drop(v.rt);
        std::thread::sleep(std::time::Duration::from_millis(500));
        assert_eq!(lo_tiene(&casa(), &valor), [""; 0]);
    }

    #[test]
    #[ignore = "necesita un servidor de prueba"]
    fn un_subagente() {
        let mut v = arrancar(&[
            r#"mcp delegate_task {"task":"guion\npermiso npm test\ndi Revisado.\nfin","title":"Revisar","runtimeMode":"approval-required"}"#,
        ]);
        let aprobar = v.aparece("accept-");
        let hijo = v.rt.state().ped.hijos[0].thread.clone();
        assert!(v.rt.state().ped.espera(&hijo));
        // Entrar, volver y contestarle desde el padre.
        clic(&mut v.rt, &format!("abrir-{hijo}"));
        esperar(&mut v.rt, "el subagente", |rt| hay(rt, "hilo-padre"));
        clic(&mut v.rt, "hilo-padre");
        assert_eq!(*v.rt.state().activo.as_ref().unwrap().thread, *v.hilo.id);
        v.aparece(&aprobar);
        clic(&mut v.rt, &aprobar);
        esperar(&mut v.rt, "que deje de esperar", |rt| {
            !hay(rt, "pedidos") && rt.state().ped.esperan.is_empty()
        });
        v.rt.update(|s, tx| s.abrir_subagente(&hijo, tx));
        v.dice("Revisado.");
    }
}
