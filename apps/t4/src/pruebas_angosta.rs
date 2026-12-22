//! La vista de un celular: una pantalla por vez, y nada se sale por los costados.

use std::sync::Arc;

use rune::Key;

use crate::medir::{Banco, banco};
use crate::pruebas::{clic, cuadros, hay, tecla};
use crate::{barra, inventada, spec};

const ANCHO: f32 = 360.0;

fn celular() -> Banco {
    let mut sp = spec();
    sp.setup = Some(|s, avisar| s.vista.setup(avisar, true));
    (sp.size, sp.min_size) = ((ANCHO, 780.0), None);
    let mut rt = banco(sp, 1.0, 60.0).unwrap();
    let s = rt.state_mut();
    s.congelar(Arc::new(inventada::variada(s.ahora_ms())));
    cuadros(&mut rt, 4);
    rt
}

fn con_hilo() -> Banco {
    let mut rt = celular();
    let filas = rt.state().barra.lado.shelves.iter().flat_map(|s| &s.rows);
    let fila = filas.map(|r| barra::clave(&r.key)).next().unwrap();
    clic(&mut rt, &fila);
    rt
}

fn lugar(rt: &Banco, clave: &str) -> [f32; 4] {
    let mut todos = rt.runtime().elements().into_iter();
    let e = todos.rfind(|e| e.key.as_deref() == Some(clave));
    e.unwrap_or_else(|| panic!("no está {clave}")).rect
}

fn entra(rt: &Banco, clave: &str) {
    let [x, _, ancho, _] = lugar(rt, clave);
    // La vista está agrandada: la ventana mide menos puntos.
    let tope = ANCHO / rt.state().lupa.get() + 0.5;
    assert!(
        x >= -0.5 && x + ancho <= tope,
        "{clave} va de {x} a {}",
        x + ancho
    );
}

#[test]
fn se_ve_la_lista_o_el_chat_y_atras_vuelve() {
    let mut rt = celular();
    assert!(!hay(&rt, "compositor"), "al abrir está la lista");
    let filas = rt.state().barra.lado.shelves.iter().flat_map(|s| &s.rows);
    let fila = filas.map(|r| barra::clave(&r.key)).next().unwrap();
    entra(&rt, &fila);
    clic(&mut rt, &fila);
    assert!(hay(&rt, "compositor") && !hay(&rt, &fila));
    for clave in ["compositor", "titulo-hilo", "ver-archivos", "terminal"] {
        entra(&rt, clave);
    }
    // El botón Atrás de Android llega como Escape.
    tecla(&mut rt, Key::Escape);
    assert!(hay(&rt, &fila) && !hay(&rt, "compositor"));
}

#[test]
fn abrir_un_hilo_no_levanta_el_teclado() {
    let rt = con_hilo();
    assert!(!rt.state().escrito().texto.focused);
}

#[test]
fn la_caja_es_un_renglon_hasta_que_se_la_toca() {
    let mut rt = con_hilo();
    let alto = |rt: &Banco| lugar(rt, "compositor")[3];
    let cerrada = alto(&rt);
    clic(&mut rt, crate::compositor::ESCRIBIR);
    cuadros(&mut rt, 20);
    assert!(rt.state().escrito().texto.focused);
    assert!(alto(&rt) > cerrada + 20.0, "{cerrada} y {}", alto(&rt));
}

#[test]
fn el_panel_y_devices_ocupan_todo_y_atras_los_cierra() {
    let mut rt = con_hilo();
    clic(&mut rt, "ver-archivos");
    assert!(!hay(&rt, "compositor"));
    tecla(&mut rt, Key::Escape);
    assert!(hay(&rt, "compositor"));
    tecla(&mut rt, Key::Escape);
    rt.update(|s, tx| s.abrir_devices(true, tx));
    cuadros(&mut rt, 4);
    assert!(rt.state().devices.abierta);
    tecla(&mut rt, Key::Escape);
    assert!(!rt.state().devices.abierta && !hay(&rt, "compositor"));
}
