//! La ventana entera sin ventana: clics, teclado y estados, con datos inventados.

use std::sync::Arc;

use rune::{Key, KeyEvent, Mods};
use serde_json::{Value, json};
use t3_state::sidebar::{Connection, Row, Section, Status, ThreadKey};
use t3_state::{Phase, Projection};

use crate::app::App;
use crate::barra::{self, Fila};
use crate::globos::{Clase, Lugar, Que};
use crate::hilo::Abierto;
use crate::medir::{Banco, banco};
use crate::{inventada, spec};

pub fn nueva(preparada: impl FnOnce(&mut App)) -> Banco {
    let mut sp = spec();
    // Las pruebas no leen la carpeta de datos de nadie.
    sp.setup = Some(|s, avisar| s.vista.setup(avisar, true));
    let mut rt = banco(sp, 1.0, 60.0).unwrap();
    preparada(rt.state_mut());
    cuadros(&mut rt, 4);
    rt
}

fn con_lista() -> Banco {
    nueva(|s| s.congelar(Arc::new(inventada::variada(s.ahora_ms()))))
}

pub fn cuadros(rt: &mut Banco, n: usize) {
    rt.step_frames(n).unwrap();
}

pub fn hay(rt: &Banco, key: &str) -> bool {
    rt.runtime().find(key).is_some()
}

pub fn tecla(rt: &mut Banco, key: Key) {
    rt.runtime_mut().key(KeyEvent {
        key,
        mods: Mods::default(),
    });
    cuadros(rt, 2);
}

fn clave_de(rt: &Banco, titulo: &str) -> String {
    let r = rt
        .state()
        .barra
        .lado
        .shelves
        .iter()
        .flat_map(|s| &s.rows)
        .find(|r| r.title == titulo);
    barra::clave(&r.unwrap().key)
}

pub fn clic(rt: &mut Banco, key: &str) {
    rt.runtime_mut().click(key);
    cuadros(rt, 3);
}

/// Una proyección con lo mínimo: un pedido y una respuesta.
pub fn proyeccion(id: &str, items: Value) -> Projection {
    let visibles: Vec<Value> = items
        .as_array()
        .unwrap()
        .iter()
        .enumerate()
        .map(|(i, item)| {
            let mut item = item.clone();
            item["id"] = format!("item-{i}").into();
            item["threadId"] = id.into();
            item["createdAt"] = "2026-01-01T00:00:00.000Z".into();
            item["updatedAt"] = "2026-01-01T00:00:00.000Z".into();
            item["ordinal"] = i.into();
            json!({"id": format!("v-{i}"), "position": i, "threadId": id, "visibility": "local",
                   "sourceThreadId": id, "sourceItemId": item["id"], "item": item})
        })
        .collect();
    serde_json::from_value(json!({
        "thread": {"id": id, "title": "Inventado"},
        "runs": [], "attempts": [], "nodes": [], "subagents": [], "providerSessions": [], "providerThreads": [],
        "providerTurns": [], "runtimeRequests": [], "messages": [], "plans": [], "turnItems": [],
        "checkpointScopes": [], "checkpoints": [], "contextHandoffs": [], "contextTransfers": [],
        "updatedAt": "2026-01-01T00:00:00.000Z",
        "visibleTurnItems": visibles,
    }))
    .unwrap()
}

#[test]
fn un_clic_abre_el_hilo_y_muestra_algo_en_el_primer_cuadro() {
    let mut rt = con_lista();
    assert!(hay(&rt, "sin-hilo"));
    let k = clave_de(&rt, "Approve the migration");
    rt.runtime_mut().click(&k);
    cuadros(&mut rt, 1);
    let activo = rt.state().activo.clone().unwrap();
    assert_eq!(barra::clave(&activo), k);
    // No hay red ni copia: tiene que decir que está cargando, no quedar en blanco.
    assert!(hay(&rt, "cargando"));
    assert!(hay(&rt, "titulo-hilo") && hay(&rt, "compositor"));
}

#[test]
fn la_fila_del_turno_en_marcha_cuenta_los_segundos() {
    let key = ThreadKey {
        environment: "e".into(),
        thread: "h".into(),
    };
    let items = json!([{ "type": "user_message", "runId": "t", "messageId": "m", "text": "Hola",
                         "status": "completed" }]);
    let mut p = proyeccion("h", items);
    let turno = json!({ "id": "t", "ordinal": 0, "status": "running", "userMessageId": "m",
                        "startedAt": "2026-01-01T00:00:00.000Z" });
    p.runs.push(turno.into());
    let mut rt = nueva(|_| {});
    rt.update(|s, tx| {
        s.hilos.insert(0, Abierto::quieto(key.clone(), p));
        s.poner_activo(key);
        tx.request_poll();
    });
    cuadros(&mut rt, 3);
    assert!(hay(&rt, "working-for"));
    let antes = rt.state().trabajo.get();
    assert!(
        antes.starts_with("Working for ") && antes.ends_with('s'),
        "{antes}"
    );
    cuadros(&mut rt, 75);
    assert_ne!(rt.state().trabajo.get(), antes);
}

/// Los mismos hilos, todos en Settled: ahí las filas llevan sus enlaces.
fn con_terminados(retocar: impl FnOnce(&mut Row)) -> Banco {
    nueva(|s| {
        let mut lado = inventada::variada(s.ahora_ms());
        let filas = lado.shelves.iter_mut().flat_map(|s| s.rows.drain(..));
        let mut filas: Vec<_> = filas.collect();
        for r in &mut filas {
            let r = Arc::make_mut(r);
            (r.section, r.group) = (Section::Settled, None);
        }
        retocar(Arc::make_mut(&mut filas[0]));
        lado.shelves.retain(|s| s.section == Section::Settled);
        lado.shelves[0].rows = filas;
        s.barra.plegadas.clear();
        s.congelar(Arc::new(lado));
    })
}

/// Un hilo de los de arriba son dos renglones: ni la computadora ni los enlaces.
#[test]
fn las_tarjetas_no_llevan_enlaces() {
    let rt = con_lista();
    for (clase, cuantos) in [(Clase::Pr, 1), (Clase::Issue, 1)] {
        let que = con_enlaces(&rt, clase, cuantos);
        let Que::Enlaces(k, ..) = &que else { continue };
        assert!(hay(&rt, &barra::clave(k)) && !hay(&rt, &que.ancla()));
    }
}

/// Lo terminado no dice «Done»: solo la hora, en gris, hasta que se lo abre.
#[test]
fn lo_terminado_no_llama_la_atencion() {
    let dice = |rt: &Banco| {
        let todos = rt.runtime().elements();
        todos.iter().any(|e| e.text.as_deref() == Some("Done"))
    };
    let sin_leer = |r: &mut Row| (r.status, r.unread) = (Status::Ready, true);
    assert!(!dice(&con_terminados(sin_leer)));
    assert!(dice(&con_lista()), "en los de arriba sí");
}

/// La primera fila con esa cantidad de enlaces.
fn con_enlaces(rt: &Banco, clase: Clase, cuantos: usize) -> Que {
    let mut filas = rt.state().barra.lado.shelves.iter().flat_map(|s| &s.rows);
    let r = filas.find(|r| match clase {
        Clase::Pr => r.pull_requests.len() == cuantos,
        Clase::Issue => r.issues.len() == cuantos,
    });
    Que::Enlaces(r.unwrap().key.clone(), clase, Lugar::Barra)
}

#[test]
fn el_enlace_de_un_pr_va_al_navegador_y_no_abre_el_hilo() {
    let mut rt = con_terminados(|_| {});
    let pr = con_enlaces(&rt, Clase::Pr, 1).ancla();
    clic(&mut rt, &pr);
    // Sin ventana Rune anota la dirección en lugar de abrirla.
    assert_eq!(
        rt.runtime_mut().take_url_requests(),
        ["https://example.com/atlas/pull/128"]
    );
    assert!(rt.state().activo.is_none());
    let issue = con_enlaces(&rt, Clase::Issue, 1).ancla();
    clic(&mut rt, &issue);
    assert_eq!(
        rt.runtime_mut().take_url_requests(),
        ["https://example.com/atlas/issues/77"]
    );
}

/// Pone el puntero en el medio de algo y espera lo que tarda en abrirse o cerrarse una tarjeta.
fn puntero_en(rt: &mut Banco, clave: &str) {
    let (x, y) = rt.runtime().find(clave).unwrap();
    rt.runtime_mut().pointer_move(x, y);
    cuadros(rt, 20);
}

#[test]
fn varios_pr_son_una_insignia_y_se_ven_al_senalarla() {
    let mut rt = con_terminados(|r| {
        r.pull_requests = (0..14)
            .map(|n| t3_state::sidebar::Link {
                number: 200 + n,
                label: format!("#{}", 200 + n),
                url: format!("https://example.com/atlas/pull/{}", 200 + n),
                title: format!("Un cambio con un nombre largo que no entra entero, {n}"),
                state: if n == 13 { "open" } else { "merged" }.into(),
            })
            .collect();
    });
    let pr = |n: usize| format!("globo-enlace-{n}");
    let ancla = con_enlaces(&rt, Clase::Pr, 14).ancla();
    puntero_en(&mut rt, &ancla);
    assert!(hay(&rt, &pr(7)) && !hay(&rt, &pr(8)));
    if std::env::var_os("T4_CAPTURAS").is_some() {
        crate::devices_pruebas::guardar_foto(&mut rt, "globo-pr");
        puntero_en(&mut rt, &ancla);
    }
    // El puntero pasa a la tarjeta y sigue abierta.
    puntero_en(&mut rt, "globo-mas");
    clic(&mut rt, "globo-mas");
    cuadros(&mut rt, 3);
    assert!(!hay(&rt, "globo-mas") && hay(&rt, &pr(13)));
    // El abierto va primero.
    clic(&mut rt, &pr(0));
    assert_eq!(
        rt.runtime_mut().take_url_requests(),
        ["https://example.com/atlas/pull/213"]
    );
    cuadros(&mut rt, 3);
    assert!(!hay(&rt, "globo"));

    // Al irse se cierra. Con un clic queda hasta tocar afuera.
    puntero_en(&mut rt, "barra-buscar");
    puntero_en(&mut rt, &ancla);
    assert!(hay(&rt, "globo"));
    puntero_en(&mut rt, "barra-buscar");
    assert!(!hay(&rt, "globo"));
    clic(&mut rt, &ancla);
    puntero_en(&mut rt, "barra-buscar");
    assert!(hay(&rt, "globo") && rt.state().activo.is_none());
    tecla(&mut rt, Key::Escape);
    cuadros(&mut rt, 3);
    assert!(!hay(&rt, "globo"));
}

#[test]
fn los_equipos_se_ven_solo_al_senalar_devices() {
    let mut rt = con_lista();
    let id = rt.state().barra.lado.environments[0].id.to_string();
    let equipo = format!("equipo-{id}");
    assert!(!hay(&rt, &equipo));
    puntero_en(&mut rt, crate::globos::EQUIPOS);
    assert!(hay(&rt, &equipo));
    if std::env::var_os("T4_CAPTURAS").is_some() {
        crate::devices_pruebas::guardar_foto(&mut rt, "globo-equipos");
        puntero_en(&mut rt, crate::globos::EQUIPOS);
    }
    clic(&mut rt, crate::globos::EQUIPOS);
    cuadros(&mut rt, 3);
    assert!(rt.state().devices.abierta && !hay(&rt, "globo"));
}

/// Con la lista llena, abrir Snoozed no se lleva Settled fuera de la vista.
#[test]
fn las_secciones_cerradas_quedan_al_pie() {
    let mut rt = con_lista();
    let ventana = rt.read_rgba_buffer().unwrap().height as f32;
    let y = |rt: &Banco, k: &str| rt.runtime().find(k).map(|n| n.1);
    rt.update(|s, _| {
        for k in ["seccion:working", "seccion:snoozed", "seccion:settled"] {
            s.barra.plegadas.insert(k.into());
        }
        s.barra.rehacer();
    });
    cuadros(&mut rt, 3);
    assert_eq!(rt.state().barra.al_pie, 3);
    clic(&mut rt, "seccion:snoozed");
    cuadros(&mut rt, 30);
    assert_eq!(rt.state().barra.al_pie, 1);
    let settled = y(&rt, "seccion:settled").unwrap();
    assert!(settled < ventana - 48.0, "{settled} de {ventana}");
    let snoozed = y(&rt, "seccion:snoozed").unwrap();
    assert!(snoozed < settled, "{snoozed}");
    crate::devices_pruebas::guardar_foto(&mut rt, "snoozed-abierta");
}

#[test]
fn abrir_settled_no_se_estira_de_a_poco() {
    let mut rt = con_lista();
    rt.update(|s, _| {
        let mut lado = (*s.barra.lado).clone();
        // Pocos arriba: Settled está contra el pie y al abrirse sube.
        lado.shelves
            .retain(|s| matches!(s.section, Section::Pinned | Section::Settled));
        let settled = lado
            .shelves
            .iter_mut()
            .find(|s| s.section == Section::Settled);
        let settled = settled.unwrap();
        let base = settled.rows[0].clone();
        settled.rows = (0..200)
            .map(|n| {
                let mut r = (*base).clone();
                r.key.thread = format!("cerrado-{n}").into();
                r.group = None;
                Arc::new(r)
            })
            .collect();
        s.barra.plegadas.insert("seccion:settled".into());
        s.congelar(Arc::new(lado));
    });
    cuadros(&mut rt, 60);
    let dibujado = |rt: &mut Banco| rt.read_rgba_buffer().unwrap().bytes;
    let cerrada = dibujado(&mut rt);
    clic(&mut rt, "seccion:settled");
    let enseguida = dibujado(&mut rt);
    cuadros(&mut rt, 120);
    let al_final = dibujado(&mut rt);
    let distintos = |a: &[u8], b: &[u8]| a.iter().zip(b).filter(|(a, b)| a != b).count();
    assert!(distintos(&cerrada, &al_final) > 10_000, "no se abrió");
    let faltaba = distintos(&enseguida, &al_final);
    assert!(faltaba < 500, "todavía se movía: {faltaba}");
}

#[test]
fn solo_se_abren_direcciones_web() {
    let mut rt = con_lista();
    for url in [
        "file:///etc/passwd",
        "javascript:alert(1)",
        "vscode://x",
        "",
    ] {
        rt.update(|_, tx| barra::abrir_url(url, tx));
    }
    assert!(rt.runtime_mut().take_url_requests().is_empty());
}

#[test]
fn el_teclado_recorre_pliega_y_abre() {
    let mut rt = con_lista();
    rt.update(|_, tx| tx.focus(barra::LISTA, false));
    cuadros(&mut rt, 2);
    tecla(&mut rt, Key::Down);
    tecla(&mut rt, Key::Down);
    tecla(&mut rt, Key::Enter);
    let segunda = rt.state().barra.filas[1].clave().into_owned();
    assert_eq!(rt.state().activo.as_ref().map(barra::clave), Some(segunda));

    // Hasta la última fila, que está fuera de la vista: se la trae.
    tecla(&mut rt, Key::End);
    cuadros(&mut rt, 60);
    assert!(hay(&rt, "mas"));
    rt.state_mut().barra.cursor = Some("seccion:settled".into());
    tecla(&mut rt, Key::Left);
    assert!(
        !rt.state()
            .barra
            .filas
            .iter()
            .any(|f| matches!(f, Fila::Mas(_)))
    );
    tecla(&mut rt, Key::Left);
    assert!(
        rt.state().barra.plegadas.contains("seccion:settled"),
        "ya estaba cerrada"
    );
    tecla(&mut rt, Key::Right);
    assert!(
        rt.state()
            .barra
            .filas
            .iter()
            .any(|f| matches!(f, Fila::Mas(_)))
    );
}

#[test]
fn buscar_filtra_y_escape_vuelve() {
    let mut rt = con_lista();
    let todas = rt.state().barra.filas.len();
    tecla(&mut rt, Key::Command('k'));
    for c in "dark".chars() {
        tecla(&mut rt, Key::Text(c.to_string()));
    }
    cuadros(&mut rt, 2);
    assert_eq!(rt.state().barra.buscar.text, "dark");
    assert_eq!(rt.state().barra.filas.len(), 1);
    tecla(&mut rt, Key::Enter);
    assert_eq!(
        rt.state()
            .barra
            .fila_de(rt.state().activo.as_ref().unwrap())
            .unwrap()
            .title,
        "Add dark mode"
    );
    tecla(&mut rt, Key::Escape);
    assert_eq!(rt.state().barra.filas.len(), todas);
}

#[test]
fn el_ancho_se_arrastra_con_limites() {
    let mut rt = con_lista();
    let mover = |rt: &mut Banco, de: f32, a: f32| {
        rt.runtime_mut().pointer_move(de, 500.0);
        rt.runtime_mut().pointer_down(de, 500.0);
        cuadros(rt, 1);
        for i in 1..=5 {
            rt.runtime_mut()
                .pointer_move(de + (a - de) * i as f32 / 5.0, 500.0);
            cuadros(rt, 1);
        }
        rt.runtime_mut().pointer_up(a, 500.0);
        cuadros(rt, 2);
    };
    mover(&mut rt, 255.0, 335.0);
    assert_eq!(rt.state().barra.ancho, 336.0);
    mover(&mut rt, 335.0, 20.0);
    assert_eq!(rt.state().barra.ancho, 208.0);
    clic(&mut rt, "plegar-barra");
    assert!(!hay(&rt, "barra") && hay(&rt, "desplegar-barra"));
    clic(&mut rt, "desplegar-barra");
    assert!(hay(&rt, "barra"));
}

#[test]
fn los_estados_se_dicen() {
    let mut rt = nueva(|_| {});
    assert!(hay(&rt, "sin-hilo") && hay(&rt, "barra-vacia"));
    assert_eq!(rt.state().sin_filas().0, "No servers");

    // Un servidor sin hilos.
    rt.update(|s, _| {
        let mut lado = inventada::variada(s.ahora_ms());
        lado.shelves
            .iter_mut()
            .for_each(|s| (s.rows.clear(), s.more = 0).1);
        lado.environments
            .iter_mut()
            .for_each(|e| e.link = Connection::Online);
        s.congelar(Arc::new(lado));
    });
    assert_eq!(rt.state().sin_filas().0, "No threads yet");

    // Sin conexión: con copia se lee igual y se avisa; sin copia se dice y se puede reintentar.
    let key = ThreadKey {
        environment: "local".into(),
        thread: "x".into(),
    };
    let k = key.clone();
    rt.update(move |s, _| {
        let mut lado = inventada::variada(s.ahora_ms());
        lado.environments[0].link = Connection::Offline("connection refused".into());
        s.congelar(Arc::new(lado));
        s.poner_activo(k);
    });
    cuadros(&mut rt, 2);
    assert!(hay(&rt, "error-hilo") && hay(&rt, "reintentar"));
    let p = proyeccion(
        "x",
        json!([{"type": "user_message", "status": "completed", "text": "hola"}]),
    );
    rt.update(move |s, _| s.hilos = vec![Abierto::quieto(key, p)]);
    cuadros(&mut rt, 2);
    assert!(hay(&rt, "aviso") && !hay(&rt, "error-hilo"));

    rt.update(|s, _| s.hilos[0].fase = Phase::Deleted);
    cuadros(&mut rt, 2);
    assert!(hay(&rt, "hilo-borrado"));
}

/// Al abrir sin copia: mientras prueba por primera vez, carga; que no llega se dice recién al fallar.
#[test]
fn mientras_conecta_no_dice_que_no_llega() {
    let calla = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let nadie = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let hacia = |l: &std::net::TcpListener| {
        let base = format!("http://{}", l.local_addr().unwrap());
        t3_state::Link::open(t3_wire::Session::new(&base, "x".into())).unwrap()
    };
    let con = |enlace: t3_state::Link| {
        let mut rt = nueva(|_| {});
        rt.update(move |s, _| {
            let mut lado = inventada::variada(s.ahora_ms());
            lado.environments[0].link = Connection::Reconnecting;
            let environment = lado.environments[0].id.clone();
            s.enlaces.insert(environment.clone(), enlace);
            s.congelar(Arc::new(lado));
            s.poner_activo(ThreadKey {
                environment,
                thread: "x".into(),
            });
        });
        cuadros(&mut rt, 2);
        rt
    };
    let rt = con(hacia(&calla));
    assert!(hay(&rt, "cargando") && !hay(&rt, "error-hilo"));

    let enlace = hacia(&nadie);
    drop(nadie);
    enlace.check();
    let desde = std::time::Instant::now();
    while enlace.failure().is_none() {
        assert!(desde.elapsed().as_secs() < 10);
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let rt = con(enlace);
    assert!(hay(&rt, "error-hilo") && hay(&rt, "reintentar"));
}

#[test]
fn mil_filas_solo_arman_las_que_se_ven() {
    let mut rt = nueva(|s| s.congelar(Arc::new(inventada::muchos(1000, s.ahora_ms()))));
    let armadas = |rt: &Banco| {
        rt.state()
            .barra
            .filas
            .iter()
            .filter(|f| hay(rt, &f.clave()))
            .count()
    };
    assert!((8..40).contains(&armadas(&rt)), "{}", armadas(&rt));
    rt.runtime_mut().pointer_move(120.0, 400.0);
    for _ in 0..30 {
        rt.runtime_mut().wheel(120.0, 400.0, -900.0);
        cuadros(&mut rt, 1);
    }
    assert!((8..60).contains(&armadas(&rt)), "{}", armadas(&rt));
    assert!(!hay(&rt, &rt.state().barra.filas[0].clave()));
}

#[test]
fn un_hilo_nuevo_se_ve_si_la_lista_esta_arriba_y_no_la_corre_si_no() {
    let mut lado = inventada::muchos(200, 0);
    let mut rt = nueva(|s| s.congelar(Arc::new(lado.clone())));
    let lugar = |rt: &Banco| rt.runtime().scroll_offset_f64("barra-rollo").unwrap().1;
    let mut entra = |rt: &mut Banco, id: &str| {
        let estante = lado.shelves.iter_mut().find(|s| !s.rows.is_empty());
        let filas = &mut estante.unwrap().rows;
        let mut nueva = (*filas[0]).clone();
        nueva.key.thread = id.into();
        filas.insert(0, Arc::new(nueva));
        let lado = Arc::new(lado.clone());
        rt.update(|s, _| s.congelar(lado));
        cuadros(rt, 3);
    };
    entra(&mut rt, "nuevo-1");
    assert_eq!(lugar(&rt), 0.0);
    rt.runtime_mut().pointer_move(120.0, 400.0);
    rt.runtime_mut().wheel(120.0, 400.0, -900.0);
    cuadros(&mut rt, 60);
    let antes = lugar(&rt);
    assert!(antes > 100.0, "{antes}");
    entra(&mut rt, "nuevo-2");
    assert!(lugar(&rt) > antes, "lo que se leía no se mueve");
}

/// Contra un servidor de prueba: `T4_HOME` con el 3904 emparejado y `T4_HILO` con un hilo largo.
///
///     T4_HOME=… T4_HILO=… cargo test -p t4 -- --ignored
pub mod con_servidor {
    use std::cell::RefCell;
    use std::path::{Path, PathBuf};
    use std::time::{Duration, Instant};

    use t3_actions::{NewThread, RuntimeMode, Selection, Server};

    use super::*;
    use crate::almacen::Almacen;

    thread_local!(static CASA: RefCell<PathBuf> = RefCell::default());

    pub fn abrir_en(casa: &Path) -> Banco {
        CASA.set(casa.to_owned());
        let mut sp = spec();
        sp.setup = Some(|s, avisar| {
            s.vista.setup(avisar.clone(), true);
            s.conectar(Almacen::en(CASA.take()).unwrap(), avisar)
                .unwrap();
        });
        banco(sp, 1.0, 60.0).unwrap()
    }

    pub fn esperar(rt: &mut Banco, que: &str, mut listo: impl FnMut(&Banco) -> bool) {
        let inicio = Instant::now();
        while !listo(rt) {
            assert!(inicio.elapsed() < Duration::from_secs(8), "no llegó: {que}");
            cuadros(rt, 1);
            std::thread::sleep(Duration::from_millis(4));
        }
    }

    pub fn casa() -> PathBuf {
        std::env::var_os("T4_HOME").expect("falta T4_HOME").into()
    }

    fn largo() -> String {
        std::env::var("T4_HILO").expect("falta T4_HILO")
    }

    /// Corta o levanta el servidor con el comando de esa variable, `T4_CORTAR` o `T4_LEVANTAR`.
    pub fn orden(cual: &str) {
        let que = std::env::var(cual).unwrap_or_else(|_| panic!("falta {cual}"));
        let sale = std::process::Command::new("sh").args(["-c", &que]).status();
        assert!(sale.unwrap().success());
    }

    /// Un hilo nuevo en `carpeta`, con el agente que repite un guion.
    pub fn hilo_de_guion(carpeta: &Path) -> (Server, NewThread) {
        let sesion = Almacen::en(casa()).unwrap().servidores().unwrap()[0].sesion();
        assert!(!sesion.base().contains("3773"));
        let servidor = Server::new(t3_state::Link::open(sesion).unwrap());
        let proyecto = servidor
            .add_project(&carpeta.to_string_lossy(), true)
            .unwrap();
        let proyecto = json!({ "id": proyecto.id, "workspaceRoot": carpeta });
        let guion = Selection::new("guion", "guion");
        let mut hilo = servidor
            .new_thread(&servidor.config().unwrap(), &proyecto, Some(&guion), 0)
            .unwrap();
        assert_eq!(
            hilo.selection.instance, "guion",
            "contestaría uno de verdad"
        );
        hilo.runtime_mode = RuntimeMode::FullAccess;
        servidor.launch(&hilo, None).unwrap();
        (servidor, hilo)
    }

    pub fn hilos(rt: &Banco) -> Vec<ThreadKey> {
        let filas = rt.state().barra.lado.shelves.iter().flat_map(|s| &s.rows);
        filas.map(|r| r.key.clone()).collect()
    }

    /// La fila de un hilo, por su id.
    pub fn de(rt: &Banco, id: &str) -> Option<ThreadKey> {
        hilos(rt).into_iter().find(|k| *k.thread == *id)
    }

    pub fn abrir(rt: &mut Banco, key: &ThreadKey) {
        rt.update(|s, tx| s.abrir(key, tx));
        esperar(rt, "el hilo", |rt| {
            rt.state()
                .abierto()
                .is_some_and(|a| a.hilo.is_some() && a.fase == Phase::Live)
        });
        cuadros(rt, 30);
    }

    fn mensajes(rt: &Banco) -> usize {
        let a = rt.state().abierto().unwrap();
        a.hilo.as_ref().unwrap().transcript().messages.len()
    }

    fn lugar(rt: &Banco) -> f64 {
        let id = &rt.state().activo.as_ref().unwrap().thread;
        rt.runtime()
            .scroll_offset_f64(&format!("scroll-{id}"))
            .unwrap()
            .1
    }

    #[test]
    #[ignore = "necesita un servidor de prueba"]
    fn al_subir_carga_lo_viejo_y_al_volver_queda_donde_estaba() {
        // Sin copias: que lo primero sea la ventana corta del servidor.
        let _ = std::fs::remove_dir_all(casa().join("cache"));
        let mut rt = abrir_en(&casa());
        // Puede haber más de un servidor: la barra se llena de a uno.
        let el_largo = |rt: &Banco| hilos(rt).into_iter().find(|k| *k.thread == *largo());
        esperar(&mut rt, "el hilo en la barra", |rt| el_largo(rt).is_some());
        let key = el_largo(&rt).unwrap();
        let mut todos = hilos(&rt);
        todos.retain(|k| k.environment == key.environment);
        abrir(&mut rt, &key);
        assert!(rt.state().abierto().unwrap().hay_vieja);
        let (antes, abajo) = (mensajes(&rt), lugar(&rt));
        rt.runtime_mut().pointer_move(760.0, 400.0);
        for _ in 0..400 {
            rt.runtime_mut().wheel(760.0, 400.0, 400.0);
            cuadros(&mut rt, 1);
            if mensajes(&rt) > antes {
                break;
            }
            std::thread::sleep(Duration::from_millis(3));
        }
        assert!(mensajes(&rt) > antes, "no cargó historia vieja");
        cuadros(&mut rt, 30);
        // Lo de arriba no empuja lo que se estaba leyendo.
        assert!(lugar(&rt) > abajo);

        let lee = |rt: &Banco| rt.state().vista.ends.place(&largo()).unwrap();
        let (fila, alto) = lee(&rt);
        for otros in [1..2, 1..7] {
            // Con el hilo en memoria, y después de que se cerró y vuelve de la copia.
            for k in todos[otros].iter().filter(|k| **k != key) {
                abrir(&mut rt, k);
            }
            abrir(&mut rt, &key);
            esperar(&mut rt, "su lugar", |rt| {
                !rt.state().vista.ends.due(&key.thread)
            });
            cuadros(&mut rt, 30);
            let (f, a) = lee(&rt);
            assert_eq!(f, fila);
            assert!((a - alto).abs() < 1.5, "{alto} pasó a {a}");
        }
    }

    /// Con el agente de repetición de T3, que no cuesta nada.
    #[test]
    #[ignore = "necesita un servidor de prueba"]
    fn un_hilo_nuevo_aparece_y_su_texto_crece() {
        let sesion = Almacen::en(casa())
            .unwrap()
            .servidores()
            .unwrap()
            .remove(0)
            .sesion();
        assert!(!sesion.base().contains("3773"));
        let lista: Value =
            serde_json::from_str(sesion.get("/api/orchestration/shell").unwrap().get()).unwrap();
        let hora = || {
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        };
        let id = |n: u32| {
            format!(
                "00000000-0000-4000-8000-{:012x}",
                (hora() as u64 + u64::from(n)) & 0xffff_ffff_ffff
            )
        };
        let hilo = id(1);
        let cliente = t3_wire::Client::connect(&sesion).unwrap();
        let mut rt = abrir_en(&casa());
        esperar(&mut rt, "la barra", |rt| !hilos(rt).is_empty());
        cliente
            .call(
                "orchestration.launchThread",
                &json!({
                    "commandId": id(2), "threadId": hilo, "projectId": lista["projects"][0]["id"],
                    "title": "Prueba de texto en vivo",
                    "modelSelection": {"instanceId": "devReplay", "model": "showcase"},
                    "runtimeMode": "full-access", "interactionMode": "default",
                    "workspaceStrategy": {"type": "root"},
                    "initialMessage": {"text": "Turno 1", "attachments": []},
                }),
            )
            .unwrap();
        esperar(&mut rt, "la fila nueva", |rt| {
            hilos(rt).iter().any(|k| *k.thread == *hilo)
        });
        let key = hilos(&rt).into_iter().find(|k| *k.thread == *hilo).unwrap();
        abrir(&mut rt, &key);
        let largo = |rt: &Banco| -> usize {
            let a = rt.state().abierto().unwrap();
            let mensajes = &a.hilo.as_ref().unwrap().transcript().messages;
            let partes = mensajes.iter().filter_map(|m| match m {
                opencode_kit::model::Message::Assistant(a) => Some(&a.parts),
                _ => None,
            });
            partes
                .flatten()
                .map(|p| match p {
                    opencode_kit::model::Part::Text { text } => text.as_cow().len(),
                    _ => 0,
                })
                .sum()
        };
        let (mut antes, mut pasos, inicio) = (largo(&rt), 0, Instant::now());
        while inicio.elapsed() < Duration::from_secs(5) && pasos < 3 {
            cuadros(&mut rt, 1);
            std::thread::sleep(Duration::from_millis(8));
            let ahora = largo(&rt);
            pasos += usize::from(ahora > antes);
            antes = ahora;
        }
        // Este agente reparte el texto; el servidor lo junta cada unos 400 ms.
        assert!(pasos >= 3, "el texto creció solo {pasos} veces");
    }

    #[test]
    #[ignore = "necesita un servidor de prueba"]
    fn sin_conexion_muestra_la_copia() {
        // Una copia ya guardada, y un servidor que no contesta.
        let casa_mala = std::env::temp_dir().join(format!("t4-sin-red-{}", std::process::id()));
        let (buena, mala) = (
            Almacen::en(casa()).unwrap(),
            Almacen::en(casa_mala.clone()).unwrap(),
        );
        let (mut servidor, key, copia) = buena
            .servidores()
            .unwrap()
            .into_iter()
            .find_map(|s| {
                let key = ThreadKey {
                    environment: s.id.clone().into(),
                    thread: largo().into(),
                };
                let copia = t3_state::cache::load_thread(&buena.copias(), &key)?;
                Some((s, key, copia))
            })
            .expect("falta la copia: corré antes la otra prueba");
        servidor.url = "http://127.0.0.1:9".into();
        mala.guardar_servidor(servidor).unwrap();
        let t = t3_state::Thread::from_saved(largo(), Default::default(), copia);
        t3_state::cache::save_thread(&mala.copias(), &key, &t).unwrap();

        let mut rt = abrir_en(&casa_mala);
        rt.update(|s, tx| s.abrir(&key, tx));
        esperar(&mut rt, "la copia", |rt| {
            rt.state().abierto().is_some_and(|a| a.hilo.is_some())
        });
        esperar(&mut rt, "el aviso", |rt| hay(rt, "aviso"));
        assert!(mensajes(&rt) > 0 && !hay(&rt, "error-hilo"));

        // Otro sin copia: lo dice, y se puede reintentar.
        let otro = ThreadKey {
            thread: "sin-copia".into(),
            ..key
        };
        rt.update(|s, tx| s.abrir(&otro, tx));
        esperar(&mut rt, "el error", |rt| {
            hay(rt, "error-hilo") && hay(rt, "reintentar")
        });
        std::fs::remove_dir_all(casa_mala).unwrap();
    }
}
