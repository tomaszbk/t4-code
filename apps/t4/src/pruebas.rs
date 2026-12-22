//! La ventana entera sin ventana: clics, teclado y estados, con datos inventados.

use std::sync::Arc;

use rune::{Key, KeyEvent, Mods};
use serde_json::{Value, json};
use t3_state::sidebar::{Connection, ThreadKey};
use t3_state::{Phase, Projection};

use crate::app::App;
use crate::barra::{self, Fila};
use crate::hilo::Abierto;
use crate::medir::{Banco, banco};
use crate::{inventada, spec};

fn nueva(preparada: impl FnOnce(&mut App)) -> Banco {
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

fn cuadros(rt: &mut Banco, n: usize) {
    rt.step_frames(n).unwrap();
}

fn hay(rt: &Banco, key: &str) -> bool {
    rt.runtime().find(key).is_some()
}

fn tecla(rt: &mut Banco, key: Key) {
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

fn clic(rt: &mut Banco, key: &str) {
    rt.runtime_mut().click(key);
    cuadros(rt, 3);
}

/// Una proyección con lo mínimo: un pedido y una respuesta.
fn proyeccion(id: &str, items: Value) -> Projection {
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
fn el_enlace_de_un_pr_va_al_navegador_y_no_abre_el_hilo() {
    let mut rt = con_lista();
    clic(&mut rt, "pr-128");
    // Sin ventana Rune anota la dirección en lugar de abrirla.
    assert_eq!(
        rt.runtime_mut().take_url_requests(),
        ["https://example.com/atlas/pull/128"]
    );
    assert!(rt.state().activo.is_none());
    clic(&mut rt, "issue-77");
    assert_eq!(
        rt.runtime_mut().take_url_requests(),
        ["https://example.com/atlas/issues/77"]
    );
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
        tecla(&mut rt, Key::Text(c.to_string().into()));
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
