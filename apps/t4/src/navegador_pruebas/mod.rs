//! El panel y el navegador sin ventana. La primera parte no usa red; `con_servidor` usa el Chromium
//! de un servidor de prueba.

mod con_servidor;
mod mirar;
mod sesiones;
pub mod sitio;

use rune::{Key, KeyEvent, Mods};
use serde_json::{Value, json};
use t3_state::sidebar::ThreadKey;
use t3_wire::preview::{List, TabEvent};

use crate::medir::{Banco, banco};
use crate::navegador::{DIRECCION, Estado};
use crate::navegador_red::Aviso;
use crate::panel::Contenido;
use crate::spec;

fn hilo(id: &str) -> ThreadKey {
    ThreadKey {
        environment: "e1".into(),
        thread: id.into(),
    }
}

/// La app con el hilo `h` abierto y ningún servidor.
fn nueva() -> Banco {
    let mut sp = spec();
    sp.setup = Some(|s, avisar| {
        s.vista.setup(avisar.clone(), true);
        s.nav.con_avisador(avisar);
    });
    let mut rt = banco(sp, 1.0, 60.0).unwrap();
    rt.state_mut().poner_activo(hilo("h"));
    rt.step_frames(3).unwrap();
    rt
}

fn atajo(rt: &mut Banco, letra: char, alt: bool, shift: bool) {
    let mut mods = Mods::NONE;
    (mods.cmd, mods.logo, mods.alt, mods.shift) = (true, true, alt, shift);
    rt.runtime_mut().key(KeyEvent {
        key: Key::Command(letra),
        mods,
    });
    rt.step_frames(3).unwrap();
}

fn hay(rt: &Banco, key: &str) -> bool {
    rt.runtime().find(key).is_some()
}

fn clic(rt: &mut Banco, key: &str) {
    assert!(hay(rt, key), "no está {key}");
    rt.runtime_mut().click(key);
    rt.step_frames(3).unwrap();
}

fn escribir(rt: &mut Banco, texto: &str) {
    for c in texto.chars() {
        rt.runtime_mut().key(KeyEvent {
            key: Key::Text(c.into()),
            mods: Mods::NONE,
        });
    }
    rt.step_frames(2).unwrap();
}

fn enter(rt: &mut Banco) {
    rt.runtime_mut().key(KeyEvent {
        key: Key::Enter,
        mods: Mods::NONE,
    });
    rt.step_frames(3).unwrap();
}

fn tab(hilo: &str, id: &str, mas: Value) -> Value {
    let mut t = json!({
        "threadId": hilo, "tabId": id, "runtime": "server",
        "navStatus": {"_tag": "Success", "url": format!("http://localhost:1/{id}"), "title": id},
        "viewport": {"_tag": "fill"},
    });
    for (k, v) in mas.as_object().unwrap() {
        t[k] = v.clone();
    }
    t
}

fn lista(rt: &mut Banco, h: &str, tabs: Vec<Value>, revision: u64) {
    let l: List =
        serde_json::from_value(json!({"sessions": tabs, "serverEpoch": "a", "revision": revision}))
            .unwrap();
    let _ = rt.state().nav.salida.tx.send(Aviso::Lista(hilo(h), Ok(l)));
    rt.update(|_, tx| tx.request_poll());
    rt.step_frames(3).unwrap();
}

fn evento(rt: &mut Banco, e: Value, revision: u64) {
    let evento: TabEvent = serde_json::from_value(e).unwrap();
    let _ = rt.state().nav.salida.tx.send(Aviso::Evento {
        entorno: "e1".into(),
        evento,
        revision,
        epoca: "a".into(),
    });
    rt.update(|_, tx| tx.request_poll());
    rt.step_frames(3).unwrap();
}

fn abrio(rt: &mut Banco, h: &str, id: &str, mas: Value, revision: u64) {
    evento(
        rt,
        json!({"type": "opened", "snapshot": tab(h, id, mas)}),
        revision,
    );
}

fn titulos(rt: &Banco, h: &str) -> Vec<String> {
    let s = rt.state();
    s.panel.hilos.get(&hilo(h)).map_or_else(Vec::new, |p| {
        p.pestanas
            .iter()
            .map(|c| match c {
                Contenido::Navegador(id) => s.cara_navegador(*id).titulo,
                Contenido::Ramas => "Branches".into(),
                Contenido::Cambios => "Diff".into(),
                c => format!("{c:?}"),
            })
            .collect()
    })
}

fn se_ve(rt: &Banco) -> Option<String> {
    let id = rt.state().navegador_a_la_vista()?;
    Some(rt.state().cara_navegador(id).titulo)
}

#[test]
fn el_panel_se_abre_con_el_boton_y_con_el_teclado() {
    let mut rt = nueva();
    assert!(!hay(&rt, "panel-derecho"));
    // Sin fila en la barra el encabezado no tiene botones; el atajo anda igual.
    atajo(&mut rt, 'b', true, false);
    assert!(hay(&rt, "panel-derecho") && hay(&rt, "lanzador"));
    assert!(!rt.state().barra.oculta, "Cmd+B solo es de la barra");
    atajo(&mut rt, 'b', false, false);
    assert!(rt.state().barra.oculta && hay(&rt, "panel-derecho"));
    atajo(&mut rt, 'e', true, false);
    assert!(!hay(&rt, "chat"), "entero, el panel tapa el chat");
    atajo(&mut rt, 'e', true, false);
    assert!(hay(&rt, "chat"));
    clic(&mut rt, "panel");
    assert!(!hay(&rt, "panel-derecho"));

    // Cmd+Mayús+J abre el navegador, y otra vez lo esconde. Cmd+T suma otra y Cmd+W la cierra.
    atajo(&mut rt, 'j', false, true);
    assert!(hay(&rt, "navegador-vacio"));
    let mut foco = None;
    rt.update(|_, tx| foco = tx.focused().map(str::to_owned));
    assert_eq!(foco.as_deref(), Some(DIRECCION));
    atajo(&mut rt, 't', false, false);
    assert_eq!(titulos(&rt, "h"), ["New tab", "New tab"]);
    atajo(&mut rt, 'w', false, false);
    atajo(&mut rt, 'j', false, true);
    assert!(!hay(&rt, "panel-derecho"));
    atajo(&mut rt, 'j', false, true);
    assert_eq!(titulos(&rt, "h"), ["New tab"], "vuelve a la que había");

    // Cada hilo tiene su panel.
    rt.update(|s, _| s.poner_activo(hilo("otro")));
    rt.step_frames(3).unwrap();
    assert!(!hay(&rt, "panel-derecho"));
}

#[test]
fn el_ancho_se_arrastra_y_se_acuerda() {
    let mut rt = nueva();
    atajo(&mut rt, 'b', true, false);
    let x = 1280.0 - 484.0;
    rt.runtime_mut().pointer_move(x, 300.0);
    rt.runtime_mut().pointer_down(x, 300.0);
    rt.runtime_mut().pointer_move(x + 60.0, 300.0);
    rt.runtime_mut().pointer_up(x + 60.0, 300.0);
    rt.step_frames(2).unwrap();
    let antes = rt.state().panel.ancho;
    rt.runtime_mut().pointer_move(1279.0 - antes, 300.0);
    rt.runtime_mut().pointer_down(1279.0 - antes, 300.0);
    rt.runtime_mut().pointer_move(1279.0 - antes + 100.0, 300.0);
    rt.runtime_mut().pointer_up(1279.0 - antes + 100.0, 300.0);
    rt.step_frames(2).unwrap();
    assert_eq!(rt.state().panel.ancho, antes - 100.0);
}

#[test]
fn antes_de_bajar_chromium_se_pregunta() {
    let mut rt = nueva();
    atajo(&mut rt, 'j', false, true);
    escribir(&mut rt, "localhost:5173");
    enter(&mut rt);
    assert!(hay(&rt, "navegador-permiso"));
    let p = &rt.state().nav.pestanas[0];
    assert!(matches!(&p.estado, Estado::Permiso(u) if u == "http://localhost:5173/"));
    clic(&mut rt, "permiso-no");
    assert_eq!(
        rt.runtime_mut().take_url_requests(),
        ["http://localhost:5173/"]
    );
    assert!(rt.state().nav.con_chromium.is_empty(), "no es un permiso");
    clic(&mut rt, "permiso-si");
    assert!(rt.state().nav.con_chromium.contains("e1"));
    // Sin servidor lo dice, con la dirección para probar de nuevo.
    assert!(hay(&rt, "navegador-fallo"));
}

#[test]
fn las_pestanas_del_agente_aparecen_solas() {
    let mut rt = nueva();
    // Lo que ya estaba se suma sin abrir el panel.
    lista(
        &mut rt,
        "h",
        vec![tab("h", "vieja", json!({"reveal": true}))],
        5,
    );
    assert_eq!(titulos(&rt, "h"), ["vieja"]);
    assert!(!rt.state().panel_abierto());
    // Una escondida tampoco lo abre; una a mostrar, sí.
    abrio(&mut rt, "h", "muda", json!({"reveal": false}), 6);
    assert!(!rt.state().panel_abierto());
    abrio(&mut rt, "h", "nueva", json!({"reveal": true}), 7);
    assert_eq!(se_ve(&rt).as_deref(), Some("nueva"));
    // Un evento repetido o atrasado no hace nada.
    abrio(&mut rt, "h", "tarde", json!({"reveal": true}), 7);
    assert_eq!(titulos(&rt, "h"), ["vieja", "muda", "nueva"]);
    // En otro hilo queda listo para cuando se vaya ahí.
    abrio(&mut rt, "otro", "lejos", json!({"reveal": true}), 8);
    assert_eq!(se_ve(&rt).as_deref(), Some("nueva"));
    rt.update(|s, _| s.poner_activo(hilo("otro")));
    rt.step_frames(2).unwrap();
    assert_eq!(se_ve(&rt).as_deref(), Some("lejos"));
}

#[test]
fn el_agente_no_tapa_lo_que_se_esta_usando() {
    let mut rt = nueva();
    lista(&mut rt, "h", vec![], 1);
    abrio(&mut rt, "h", "mia", json!({"reveal": true}), 2);
    let id = rt.state().navegador_a_la_vista().unwrap();
    rt.update(|s, tx| {
        let ev = KeyEvent {
            key: Key::Text("a".into()),
            mods: Mods::NONE,
        };
        s.tecla(id, &ev, t3_wire::preview::KeyAction::Down, tx);
    });
    abrio(&mut rt, "h", "suya", json!({"reveal": true}), 3);
    assert_eq!(se_ve(&rt).as_deref(), Some("mia"));
    // Un pedido firme sí. El mismo pedido no se atiende dos veces.
    let firme = json!({"revealRequest": {"id": "r1", "force": true}});
    evento(
        &mut rt,
        json!({"type": "navigated", "snapshot": tab("h", "suya", firme.clone())}),
        4,
    );
    assert_eq!(se_ve(&rt).as_deref(), Some("suya"));
    rt.update(|s, tx| s.elegir(Contenido::Navegador(id), tx));
    evento(
        &mut rt,
        json!({"type": "navigated", "snapshot": tab("h", "suya", firme)}),
        5,
    );
    assert_eq!(se_ve(&rt).as_deref(), Some("mia"));
    // Un popup de la página que se usa se muestra, y al cerrarse vuelve a la que lo abrió.
    abrio(&mut rt, "h", "popup", json!({"openerTabId": "mia"}), 6);
    assert_eq!(se_ve(&rt).as_deref(), Some("popup"));
    evento(
        &mut rt,
        json!({"type": "closed", "threadId": "h", "tabId": "popup"}),
        7,
    );
    assert_eq!(se_ve(&rt).as_deref(), Some("mia"));
}

#[test]
fn la_falla_y_el_archivo_se_explican() {
    let mut rt = nueva();
    lista(&mut rt, "h", vec![], 1);
    abrio(&mut rt, "h", "a", json!({"reveal": true}), 2);
    evento(
        &mut rt,
        json!({"type": "failed", "threadId": "h", "tabId": "a", "url": "http://localhost:9/", "title": "",
               "code": -102, "description": "ERR_CONNECTION_REFUSED"}),
        3,
    );
    assert!(hay(&rt, "navegador-fallo") && hay(&rt, "fallo-recargar"));
    clic(&mut rt, "fallo-detalles");
    assert!(rt.state().nav.pestanas[0].detalles);
    evento(
        &mut rt,
        json!({"type": "failed", "threadId": "h", "tabId": "a", "url": "http://localhost:9/x.zip", "title": "",
               "code": -3, "description": "", "download": {"id": "d1", "fileName": "x.zip"}}),
        4,
    );
    assert!(hay(&rt, "fallo-bajar"));
    // Después de una lista nueva sin esa pestaña, ya no está.
    lista(&mut rt, "h", vec![], 9);
    assert!(titulos(&rt, "h").is_empty() && hay(&rt, "lanzador"));
}

#[test]
fn los_enlaces_del_chat_siguen_la_preferencia() {
    let mut rt = nueva();
    let abrir = |rt: &mut Banco, url: &str| {
        rt.update(|s, tx| s.abrir_enlace(url, tx));
        rt.step_frames(2).unwrap();
        rt.runtime_mut().take_url_requests()
    };
    // De fábrica, como T3: al del sistema.
    assert_eq!(
        abrir(&mut rt, "https://example.com/a"),
        ["https://example.com/a"]
    );
    rt.state_mut().nav.enlaces_adentro = true;
    assert!(abrir(&mut rt, "https://example.com/a").is_empty());
    assert!(hay(&rt, "navegador-permiso"));
    // El mismo enlace muestra la pestaña que ya está.
    assert!(abrir(&mut rt, "https://example.com/a").is_empty());
    assert_eq!(rt.state().nav.pestanas.len(), 1);
    // Los PR y los issues, siempre afuera.
    for u in [
        "https://github.com/a/b/pull/1",
        "https://github.com/a/b/issues/2",
    ] {
        assert_eq!(abrir(&mut rt, u), [u]);
    }
    for u in ["file:///etc/passwd", "javascript:alert(1)"] {
        assert!(abrir(&mut rt, u).is_empty());
    }
    assert_eq!(rt.state().nav.pestanas.len(), 1);
}

/// Con más páginas de las que entran, se llega a la última aunque la lista cambie en el camino.
#[test]
fn la_pantalla_de_inicio_se_desplaza() {
    let mut rt = nueva();
    let paginas = |desde: usize| {
        (desde..60)
            .map(|n| crate::navegador::Reciente {
                url: format!("http://localhost:1/{n}"),
                titulo: String::new(),
            })
            .collect::<Vec<_>>()
    };
    rt.state_mut().nav.recientes = paginas(30);
    rt.update(|s, tx| s.nueva_del_navegador(tx));
    rt.step_frames(3).unwrap();
    let entra = |rt: &Banco, key: &str| (0.0..900.0).contains(&rt.runtime().find(key).unwrap().1);
    assert!(!entra(&rt, "reciente-29"));
    rt.update(|_, tx| tx.scroll_into_view("reciente-29"));
    rt.step_frames(60).unwrap();
    assert!(entra(&rt, "reciente-29"));
    rt.update(|s, _| s.nav.recientes = paginas(20));
    rt.step_frames(3).unwrap();
    assert!(!entra(&rt, "reciente-39"));
    rt.update(|_, tx| tx.scroll_into_view("reciente-39"));
    rt.step_frames(60).unwrap();
    assert!(entra(&rt, "reciente-39"));
}
