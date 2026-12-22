//! El filtro por proyecto, sin ventana: elegir uno o varios, buscar, y lo que queda en la lista.

use std::sync::Arc;

use rune::{Key, Mods};
use serde_json::{Value, json};
use t3_state::sidebar::{Section, ThreadKey};

use crate::app::App;
use crate::barra::Fila;
use crate::inventada;
use crate::medir::Banco;
use crate::pruebas::{clic, cuadros, hay, nueva, tecla};
use crate::pruebas_compositor::{con, escribir};

/// La lista inventada, con dos proyectos: `p` tiene todos los hilos menos los de `q`.
fn con_dos() -> Banco {
    nueva(|s| {
        let mut lado = inventada::variada(s.ahora_ms());
        for estante in &mut lado.shelves {
            for r in &mut estante.rows {
                let mut fila = (**r).clone();
                fila.key.environment = "local".into();
                fila.group = None;
                if fila.project == "relay" {
                    fila.project_id = "q".into();
                }
                *r = Arc::new(fila);
            }
        }
        s.servidores = vec![("local".into(), "Laptop".into())];
        let p = |id: &str, t: &str| -> Arc<Value> {
            Arc::new(json!({ "id": id, "title": t, "workspaceRoot": format!("/u/yo/{t}") }))
        };
        let todos = vec![p("p", "atlas"), p("q", "relay"), p("z", "vacio")];
        s.nuevos.recuerdo.proyectos.insert("local".into(), todos);
        s.congelar(Arc::new(lado));
        s.rehacer_filtro();
    })
}

/// En qué renglón del menú está ese proyecto.
fn renglon(rt: &Banco, nombre: &str) -> String {
    let todos = rt.state().filtro.renglones();
    let n = todos
        .iter()
        .position(|r| matches!(r, crate::filtro::Renglon::Uno(p) if p.nombre == nombre));
    format!("filtro-{}", n.unwrap())
}

fn proyectos(s: &App) -> Vec<String> {
    let hilos = s.barra.filas.iter().filter_map(Fila::hilo);
    let mut ids: Vec<_> = hilos.map(|r| r.project_id.clone()).collect();
    ids.sort();
    ids.dedup();
    ids
}

#[test]
fn deja_solo_el_elegido_y_se_saca() {
    let mut rt = con_dos();
    let todas = rt.state().barra.filas.len();
    clic(&mut rt, "filtrar");
    assert!(hay(&rt, "filtro"));
    let q = renglon(&rt, "relay");
    clic(&mut rt, &q);
    assert!(!hay(&rt, "filtro"), "elegir uno cierra el menú");
    assert_eq!(proyectos(rt.state()), ["q"]);
    clic(&mut rt, "filtrar");
    // "All projects".
    clic(&mut rt, "filtro-1");
    assert_eq!(rt.state().barra.filas.len(), todas);
}

#[test]
fn con_mayusculas_se_suman_y_el_menu_sigue_abierto() {
    let mut rt = con_dos();
    let mayus = Mods {
        shift: true,
        ..Mods::default()
    };
    clic(&mut rt, "filtrar");
    tecla(&mut rt, Key::Down);
    con(&mut rt, Key::Enter, mayus);
    tecla(&mut rt, Key::Down);
    con(&mut rt, Key::Enter, mayus);
    assert_eq!(rt.state().filtro.elegidos.len(), 2);
    assert!(hay(&rt, "filtro"));
    con(&mut rt, Key::Enter, mayus);
    assert_eq!(rt.state().filtro.elegidos.len(), 1, "otra vez lo saca");
    tecla(&mut rt, Key::Escape);
    assert!(!hay(&rt, "filtro"));
}

#[test]
fn se_busca_por_nombre() {
    let mut rt = con_dos();
    clic(&mut rt, "filtrar");
    escribir(&mut rt, "REL");
    assert_eq!(rt.state().filtro.renglones().len(), 1);
    tecla(&mut rt, Key::Enter);
    assert_eq!(proyectos(rt.state()), ["q"]);
    clic(&mut rt, "filtrar");
    escribir(&mut rt, "nada de nada");
    assert!(hay(&rt, "filtro-nada"));
    clic(&mut rt, "filtro-fondo");
    assert!(!hay(&rt, "filtro"));
    assert_eq!(proyectos(rt.state()), ["q"], "cerrar no cambia lo elegido");
}

#[test]
fn si_no_queda_ninguno_lo_dice_y_ofrece_volver() {
    let mut rt = con_dos();
    clic(&mut rt, "filtrar");
    let z = renglon(&rt, "vacio");
    clic(&mut rt, &z);
    assert!(hay(&rt, "filtro-vacio"));
    assert_eq!(rt.state().filtro_vacio(), "No threads in vacio yet");
    clic(&mut rt, "filtro-todos");
    assert!(rt.state().filtro.elegidos.is_empty());
    assert!(!hay(&rt, "filtro-vacio"));
}

#[test]
fn un_hilo_nuevo_va_al_proyecto_del_filtro() {
    let mut rt = con_dos();
    clic(&mut rt, "filtrar");
    let q = renglon(&rt, "relay");
    clic(&mut rt, &q);
    clic(&mut rt, "nuevo");
    assert_eq!(
        rt.state().borrador().map(|b| b.id().to_owned()),
        Some("q".into())
    );
}

#[test]
fn abrir_uno_de_otro_proyecto_saca_el_filtro() {
    let mut rt = con_dos();
    clic(&mut rt, "filtrar");
    let q = renglon(&rt, "relay");
    clic(&mut rt, &q);
    let lado = rt.state().barra.lado.clone();
    let filas = |s: Section| lado.shelves.iter().filter(move |e| e.section == s);
    let otro: ThreadKey = filas(Section::Active)
        .flat_map(|e| &e.rows)
        .find(|r| r.project_id == "p")
        .map(|r| r.key.clone())
        .unwrap();
    rt.update(|s, tx| s.abrir(&otro, tx));
    cuadros(&mut rt, 4);
    assert!(rt.state().filtro.elegidos.is_empty());
}

#[test]
fn un_elegido_que_no_esta_no_esconde_nada() {
    let mut rt = con_dos();
    let todas = rt.state().barra.filas.len();
    rt.update(|s, _| {
        s.filtro.elegidos = vec!["local:se-fue".into()];
        s.rehacer_filtro();
    });
    assert_eq!(rt.state().barra.filas.len(), todas);
}
