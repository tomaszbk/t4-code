//! Favoritos, responder, bifurcar, volver atrás y empezar de cero, sin ventana.

use t3_actions::Failure;

use crate::compositor::{FAVORITOS, Menu};
use crate::medir::Banco;
use crate::obrero::{Tarea, Vuelta};
use crate::pruebas::{clic, cuadros, hay};
use crate::pruebas_compositor::{abierta, contestar, escribir, hilo, pedido};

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
