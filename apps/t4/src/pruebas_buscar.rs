//! Buscar en el hilo, sin ventana. Lo que contesta el servidor se inventa acá.

use rune::{Key, Mods};
use serde_json::{Value, json};
use t3_actions::Failure;
use t3_actions::find::{Found, Match};
use t3_state::Projection;

use crate::buscar::{BUSCAR, Pregunta};
use crate::buscar_ver::cuenta;
use crate::compositor::ESCRIBIR;
use crate::medir::Banco;
use crate::pruebas::{clic, cuadros, hay, proyeccion, tecla};
use crate::pruebas_compositor::{abierta, con};

const CMD: Mods = Mods {
    cmd: true,
    ..Mods::NONE
};

/// Un hilo largo: `pan` está en el primer pedido, en la primera respuesta (dos veces) y al final.
fn largo() -> Projection {
    let mut items = vec![
        json!({ "type": "user_message", "status": "completed", "messageId": "m-0", "text": "quiero PAN" }),
        json!({ "type": "assistant_message", "status": "completed", "messageId": "m-1",
            "text": "Un **pan** casero.\n\nY otro pan más." }),
    ];
    for i in 0..40 {
        items.push(json!({ "type": "user_message", "status": "completed", "text": format!("pregunta {i}") }));
        items.push(json!({ "type": "assistant_message", "status": "completed",
            "text": format!("respuesta {i}\n\ncon dos renglones") }));
    }
    items.push(json!({ "type": "assistant_message", "status": "completed", "messageId": "m-9", "text": "chau pan" }));
    proyeccion("h", Value::Array(items))
}

fn hallado(index: usize, entry: &str, occurrence: usize) -> Found {
    Found::read(&json!({ "totalMatches": 4, "activeIndex": index,
        "match": { "entryId": entry, "occurrence": occurrence },
        "navigation": [
            { "entryId": "m-0", "startIndex": 0, "count": 1 },
            { "entryId": "m-1", "startIndex": 1, "count": 2 },
            { "entryId": "m-9", "startIndex": 3, "count": 1 } ] }))
}

fn llega(rt: &mut Banco, r: Result<Found, Failure>) {
    rt.update(|s, tx| {
        s.llego_busqueda(r);
        tx.request_poll();
    });
    cuadros(rt, 6);
}

fn dice(rt: &Banco) -> String {
    cuenta(rt.state().buscar.abierta.as_ref().unwrap())
}

fn pan(rt: &mut Banco) {
    con(rt, Key::Command('f'), CMD);
    cuadros(rt, 2);
    for c in "pan".chars() {
        tecla(rt, Key::Text(c.to_string()));
    }
    cuadros(rt, 20);
}

fn foco(rt: &mut Banco) -> Option<String> {
    let mut donde = None;
    rt.update(|_, tx| donde = tx.focused().map(str::to_owned));
    donde
}

fn a_la_vista(rt: &Banco) -> Vec<String> {
    let s = rt.state();
    s.vista.ends.recall.marks("h").visible()
}

#[test]
fn busca_cuenta_marca_y_salta() {
    let mut rt = abierta(largo());
    assert!(!hay(&rt, "buscar"));
    pan(&mut rt);
    assert!(hay(&rt, "buscar"));
    assert_eq!(dice(&rt), "Searching…");
    // Una sola pregunta para las tres letras, desde lo que se está viendo.
    let pedidas = rt.state().buscar.pedidas.clone();
    assert_eq!(pedidas.len(), 1, "{pedidas:?}");
    assert_eq!(pedidas[0].que, "pan");
    // Al final del hilo se ve la última respuesta, y ya está marcada.
    let desde = pedidas[0].desde.as_ref().unwrap();
    assert!(desde.occurrence <= 1, "{desde:?}");
    assert_ne!(rt.state().version_de_busqueda("t-item-82-0"), 0);

    // Está arriba de todo: la vista va ahí.
    llega(&mut rt, Ok(hallado(1, "m-1", 0)));
    assert_eq!(dice(&rt), "2/4");
    let ven = a_la_vista(&rt);
    let s = rt.state();
    let respuesta = ven.iter().find(|f| f.starts_with("t-")).unwrap().clone();
    let (partes, elegida) = s.lugares_de_busqueda(&respuesta).unwrap();
    assert_eq!((partes.len(), elegida), (2, Some(0)), "{ven:?}");

    // La próxima está cerca: no hace falta preguntar.
    let antes = s.version_de_busqueda(&respuesta);
    con(&mut rt, Key::Command('g'), CMD);
    assert_eq!(dice(&rt), "3/4");
    assert_eq!(
        rt.state().lugares_de_busqueda(&respuesta).unwrap().1,
        Some(1)
    );
    assert_ne!(rt.state().version_de_busqueda(&respuesta), antes);
    tecla(&mut rt, Key::Enter);
    cuadros(&mut rt, 6);
    assert_eq!(dice(&rt), "4/4");
    assert!(!a_la_vista(&rt).contains(&respuesta));
    // Da la vuelta, y para atrás también.
    clic(&mut rt, "buscar-siguiente");
    assert_eq!(dice(&rt), "1/4");
    con(
        &mut rt,
        Key::Enter,
        Mods {
            shift: true,
            ..Mods::NONE
        },
    );
    assert_eq!(dice(&rt), "4/4");
    assert_eq!(rt.state().buscar.pedidas.len(), 1);

    // Escape la cierra, saca las marcas y vuelve a donde se escribe.
    tecla(&mut rt, Key::Escape);
    cuadros(&mut rt, 2);
    assert!(!hay(&rt, "buscar"));
    assert_eq!(rt.state().version_de_busqueda(&respuesta), 0);
    assert_eq!(foco(&mut rt).as_deref(), Some(ESCRIBIR));

    // También se cierra desde el compositor.
    pan(&mut rt);
    clic(&mut rt, ESCRIBIR);
    assert_eq!(foco(&mut rt).as_deref(), Some(ESCRIBIR));
    tecla(&mut rt, Key::Escape);
    cuadros(&mut rt, 2);
    assert!(!hay(&rt, "buscar"));
}

#[test]
fn nada_un_fallo_y_lo_que_llega_tarde() {
    let mut rt = abierta(largo());
    pan(&mut rt);
    llega(&mut rt, Ok(Found::default()));
    assert_eq!(dice(&rt), "0/0");
    clic(&mut rt, "buscar-siguiente");
    assert_eq!(rt.state().buscar.pedidas.len(), 1);

    llega(&mut rt, Err(Failure::Offline));
    assert_eq!(dice(&rt), "Search failed");
    clic(&mut rt, "buscar-de-nuevo");
    cuadros(&mut rt, 3);
    assert_eq!(dice(&rt), "Searching…");
    assert_eq!(rt.state().buscar.pedidas.len(), 2);

    // Se borra todo: no queda nada para contar ni para preguntar.
    for _ in 0..3 {
        tecla(&mut rt, Key::Backspace);
    }
    llega(&mut rt, Ok(hallado(0, "m-0", 0)));
    assert_eq!(rt.state().buscar.pedidas.len(), 2);
}

#[test]
fn lo_lejano_se_pregunta_desde_la_elegida() {
    let mut rt = abierta(largo());
    pan(&mut rt);
    let lejos = json!({ "totalMatches": 90, "activeIndex": 0, "match": { "entryId": "m-0", "occurrence": 0 },
        "navigation": [{ "entryId": "m-0", "startIndex": 0, "count": 1 }] });
    llega(&mut rt, Ok(Found::read(&lejos)));
    for _ in 0..2 {
        con(&mut rt, Key::Command('g'), Mods { shift: true, ..CMD });
    }
    cuadros(&mut rt, 3);
    let desde = Some(Match {
        entry: "m-0".into(),
        occurrence: 0,
    });
    let pedidas = &rt.state().buscar.pedidas;
    // Se sigue viendo dónde se estaba hasta que contesta.
    assert_eq!(
        pedidas.last(),
        Some(&Pregunta {
            que: "pan".into(),
            desde,
            corridas: -2
        })
    );
    assert_eq!(dice(&rt), "1/90");
}

#[test]
fn es_de_ese_hilo_y_vuelve_a_abrirse() {
    let mut rt = abierta(largo());
    pan(&mut rt);
    llega(&mut rt, Ok(hallado(0, "m-0", 0)));
    // Con la barra abierta, ⌘F vuelve al campo con todo elegido.
    rt.update(|_, tx| tx.focus(ESCRIBIR, false));
    con(&mut rt, Key::Command('f'), CMD);
    assert_eq!(foco(&mut rt).as_deref(), Some(BUSCAR));
    tecla(&mut rt, Key::Text("x".into()));
    assert_eq!(rt.state().buscar.abierta.as_ref().unwrap().texto.text, "x");
    // Otro hilo no la hereda.
    rt.update(|s, tx| {
        s.activo = None;
        tx.request_poll();
    });
    cuadros(&mut rt, 2);
    assert!(rt.state().buscar.abierta.is_none());
    con(&mut rt, Key::Command('f'), CMD);
    assert!(rt.state().buscar.abierta.is_none());
}

#[test]
fn empieza_por_la_primera_que_se_ve() {
    // Una respuesta más alta que la ventana, con una en cada párrafo.
    let texto: String = (0..60).map(|i| format!("pan {i}\n\n")).collect();
    let mut rt = abierta(proyeccion(
        "h",
        json!([
            { "type": "user_message", "status": "completed", "messageId": "m-0", "text": "hola" },
            { "type": "assistant_message", "status": "completed", "messageId": "m-1", "text": texto },
        ]),
    ));
    pan(&mut rt);
    let desde = rt.state().buscar.pedidas[0].desde.clone().unwrap();
    assert_eq!(desde.entry, "m-1");
    assert!((20..60).contains(&desde.occurrence), "{desde:?}");
    // Ya se ve: a lo sumo se corre para que la barrita no la tape.
    let lugar = |rt: &Banco| rt.runtime().scroll_offset_f64("scroll-h").unwrap().1;
    let antes = lugar(&rt);
    let n = desde.occurrence;
    let va = json!({ "totalMatches": 60, "activeIndex": n, "match": { "entryId": "m-1", "occurrence": n },
        "navigation": [{ "entryId": "m-1", "startIndex": 0, "count": 60 }] });
    llega(&mut rt, Ok(Found::read(&va)));
    assert_eq!(dice(&rt), format!("{}/60", n + 1));
    assert!(
        (lugar(&rt) - antes).abs() <= 97.0,
        "{antes} pasó a {}",
        lugar(&rt)
    );
}

/// La primera de un hilo largo está en lo que la app todavía no cargó.
#[test]
#[ignore = "necesita un servidor de prueba"]
fn un_hilo_en_el_servidor() {
    use crate::pruebas::con_servidor::{abrir, abrir_en, casa, esperar, hilos};
    let largo = std::env::var("T4_HILO").expect("falta T4_HILO");
    let _ = std::fs::remove_dir_all(casa().join("cache"));
    let mut rt = abrir_en(&casa());
    let el_largo = |rt: &Banco| hilos(rt).into_iter().find(|k| *k.thread == *largo);
    esperar(&mut rt, "el hilo en la barra", |rt| el_largo(rt).is_some());
    let key = el_largo(&rt).unwrap();
    abrir(&mut rt, &key);
    assert!(rt.state().abierto().unwrap().hay_vieja);

    con(&mut rt, Key::Command('f'), CMD);
    cuadros(&mut rt, 2);
    tecla(&mut rt, Key::Text("e".into()));
    let hallado = |rt: &Banco| rt.state().buscar.abierta.as_ref()?.hallado.clone();
    esperar(&mut rt, "cuántas hay", |rt| hallado(rt).is_some());
    let f = hallado(&rt).unwrap();
    assert!(f.total > 1, "{f:?}");
    // Ya hay una a la vista: no se fue a buscar historia.
    assert!(rt.state().abierto().unwrap().hay_vieja);

    rt.update(|s, tx| s.pasar_a_otra(-(f.index as isize), tx));
    let elegida = |rt: &Banco| {
        let s = rt.state();
        let ven = s.vista.ends.recall.marks(&largo).visible();
        ven.into_iter()
            .find(|f| s.lugares_de_busqueda(f).is_some_and(|h| h.1.is_some()))
    };
    esperar(&mut rt, "la primera del hilo", |rt| {
        hallado(rt).is_some_and(|f| f.index == 0) && elegida(rt).is_some()
    });
    assert_eq!(dice(&rt), format!("1/{}", f.total));
}
