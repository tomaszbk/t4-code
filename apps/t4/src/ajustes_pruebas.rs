//! Settings con la ventana entera, sin ventana.

use std::sync::Arc;

use rune::{Key, KeyEvent, Mods};

use crate::ajustes::{Avisar, Colores, Envio, Hora, Pagina, Preferencias};
use crate::inventada;
use crate::medir::Banco;
use crate::pruebas::{clic, cuadros, hay, nueva, tecla};

fn cmd(rt: &mut Banco, l: char) {
    let mods = Mods {
        cmd: true,
        ..Mods::default()
    };
    rt.runtime_mut().key(KeyEvent {
        key: Key::Command(l),
        mods,
    });
    cuadros(rt, 3);
}

fn abierta() -> Banco {
    let mut rt = nueva(|s| s.congelar(Arc::new(inventada::variada(s.ahora_ms()))));
    clic(&mut rt, "ajustes");
    rt
}

fn pref(rt: &Banco) -> &Preferencias {
    &rt.state().ajustes.pref
}

#[test]
fn se_abre_y_se_cierra_y_no_deja_pasar_teclas() {
    let mut rt = abierta();
    assert!(hay(&rt, "ajustes-ventana"));
    let barra = rt.state().barra.oculta;
    cmd(&mut rt, 'b');
    assert_eq!(rt.state().barra.oculta, barra);
    clic(&mut rt, "ajustes-ventana");
    assert!(hay(&rt, "ajustes-ventana"));
    tecla(&mut rt, Key::Escape);
    assert!(!hay(&rt, "ajustes-ventana"));
    cmd(&mut rt, ',');
    assert!(hay(&rt, "ajustes-ventana"));
    // ⌘U pasa a Usage, y ⌘, vuelve.
    cmd(&mut rt, 'u');
    assert!(!hay(&rt, "ajustes-ventana") && hay(&rt, "uso-ventana"));
    cmd(&mut rt, ',');
    assert!(hay(&rt, "ajustes-ventana") && !hay(&rt, "uso-ventana"));
    clic(&mut rt, "ajustes-cerrar");
    assert!(!hay(&rt, "ajustes-ventana"));
}

#[test]
fn cada_control_cambia_lo_suyo_y_restaurar_vuelve_todo() {
    let mut rt = abierta();
    assert!(!hay(&rt, "ajustes-restaurar"));
    clic(&mut rt, "ajuste-avisos");
    assert!(hay(&rt, "ajustes-lista"));
    // Escape cierra la lista y no la ventana.
    tecla(&mut rt, Key::Escape);
    assert!(!hay(&rt, "ajustes-lista") && hay(&rt, "ajustes-ventana"));
    clic(&mut rt, "ajuste-avisos");
    clic(&mut rt, "ajuste-avisos-0");
    assert_eq!(pref(&rt).notification_mode, Avisar::Off);
    assert!(!hay(&rt, "ajustes-lista"));
    // Sin avisos, cuáles no se puede elegir.
    clic(&mut rt, "ajuste-solo-si-hace-falta");
    assert!(!pref(&rt).notifications_only_when_needed);
    clic(&mut rt, "ajuste-avisos-adentro");
    assert!(!pref(&rt).in_app_notifications_enabled);
    clic(&mut rt, "ajuste-desfijar");
    assert!(pref(&rt).confirm_thread_unpin);
    clic(&mut rt, "ajustes-Chat");
    assert_eq!(rt.state().ajustes.pagina, Pagina::Chat);
    clic(&mut rt, "ajuste-envio");
    clic(&mut rt, "ajuste-envio-2");
    assert_eq!(pref(&rt).send_shortcut, Envio::ModEnter);
    let cambiados = pref(&rt).cambiados();
    assert_eq!(
        cambiados,
        [
            "Thread notifications",
            "In-app notifications",
            "Unpin confirmation",
            "Send shortcut"
        ]
    );
    clic(&mut rt, "ajustes-restaurar");
    clic(&mut rt, "ajustes-restaurar-no");
    assert_eq!(pref(&rt).cambiados(), cambiados);
    clic(&mut rt, "ajustes-restaurar");
    clic(&mut rt, "ajustes-restaurar-si");
    assert_eq!(*pref(&rt), Preferencias::default());
    assert!(!hay(&rt, "ajustes-restaurar") && hay(&rt, "ajustes-ventana"));
}

#[test]
fn el_tema_elegido_manda_sobre_el_del_sistema() {
    let mut rt = abierta();
    clic(&mut rt, "ajustes-Appearance");
    for (clave, elegido, oscuro) in [
        ("ajuste-light", Colores::Light, false),
        ("ajuste-dark", Colores::Dark, true),
    ] {
        clic(&mut rt, clave);
        assert_eq!(pref(&rt).color_scheme, elegido);
        assert_eq!(rt.state().tema().oscuro, oscuro);
    }
    // Lo pedido en la línea de comandos va primero.
    rt.update(|s, tx| {
        s.forzado = Some(false);
        tx.request_poll();
    });
    cuadros(&mut rt, 2);
    assert!(!rt.state().tema().oscuro);
}

#[test]
fn la_hora_sigue_al_sistema_salvo_que_se_elija() {
    let mut s = crate::app::App::vacia();
    let tarde = 1_767_213_900_000;
    let dice = |s: &crate::app::App| crate::formato::hora(tarde, s.doce());
    assert!(dice(&s).ends_with('M'));
    s.ajustes.doce_del_sistema = false;
    assert!(!dice(&s).ends_with('M'));
    s.ajustes.pref.timestamp_format = Hora::Doce;
    assert!(dice(&s).ends_with('M'));
    s.ajustes.doce_del_sistema = true;
    s.ajustes.pref.timestamp_format = Hora::Veinticuatro;
    assert!(!dice(&s).ends_with('M'));
    // Preguntarle a macOS no falla.
    crate::formato::doce_en_el_sistema();
}

#[test]
fn entra_en_una_ventana_angosta() {
    let mut rt = abierta();
    rt.resize((420.0, 700.0), 1.0).unwrap();
    cuadros(&mut rt, 4);
    for pagina in Pagina::TODAS {
        clic(&mut rt, &format!("ajustes-{}", pagina.dice()));
        assert_eq!(rt.state().ajustes.pagina, pagina);
    }
    clic(&mut rt, "ajustes-General");
    let (x, _) = rt.runtime().find("ajuste-avisos").unwrap();
    assert!((56.0..420.0).contains(&x), "{x}");
}

#[test]
fn lo_elegido_se_guarda_y_se_vuelve_a_leer() {
    let casa = std::env::temp_dir().join(format!("t4-ajustes-{}", std::process::id()));
    let almacen = crate::almacen::Almacen::en(casa.clone()).unwrap();
    let guarda = crate::borradores::Escritor::nuevo(&almacen, crate::almacen::INTERFAZ).unwrap();
    let mut rt = nueva(|s| s.guarda_interfaz = Some(guarda));
    clic(&mut rt, "ajustes");
    // El formato de hora queda abajo de todo.
    rt.resize((1280.0, 1040.0), 1.0).unwrap();
    cuadros(&mut rt, 4);
    clic(&mut rt, "ajuste-hora");
    clic(&mut rt, "ajuste-hora-2");
    // Se guarda solo, al rato.
    cuadros(&mut rt, 60);
    // Al soltarlo termina de escribir.
    rt.update(|s, _| s.guarda_interfaz = None);
    assert_eq!(
        almacen.interfaz().ajustes.timestamp_format,
        Hora::Veinticuatro
    );
    std::fs::remove_dir_all(casa).unwrap();
}

/// Tab llega a todo, y con el teclado solo se puede cambiar algo.
#[test]
fn se_maneja_entera_con_el_teclado() {
    let mut rt = nueva(|s| s.congelar(Arc::new(inventada::variada(s.ahora_ms()))));
    cmd(&mut rt, ',');
    let enfocado = |rt: &mut Banco| {
        let mut en = None;
        rt.update(|_, tx| en = tx.focused().map(str::to_owned));
        en.unwrap_or_default()
    };
    let mut vistos = Vec::new();
    for _ in 0..40 {
        tecla(&mut rt, Key::Tab);
        cuadros(&mut rt, 2);
        vistos.push(enfocado(&mut rt));
    }
    for falta in [
        "ajustes-General",
        "ajustes-About",
        "ajustes-cerrar",
        "ajuste-avisos",
        "ajuste-hora",
    ] {
        assert!(
            vistos.iter().any(|v| v == falta),
            "no llega a {falta}: {vistos:?}"
        );
    }
    while enfocado(&mut rt) != "ajuste-avisos" {
        tecla(&mut rt, Key::Tab);
    }
    tecla(&mut rt, Key::Enter);
    cuadros(&mut rt, 2);
    assert!(hay(&rt, "ajustes-lista"));
    assert_eq!(enfocado(&mut rt), "ajuste-avisos-1", "la elegida");
    tecla(&mut rt, Key::Tab);
    tecla(&mut rt, Key::Enter);
    cuadros(&mut rt, 2);
    assert_eq!(pref(&rt).notification_mode, Avisar::Sound);
    assert_eq!(enfocado(&mut rt), "ajuste-avisos");
    assert!(!hay(&rt, "ajustes-lista"));
}

#[test]
fn restaurar_entra_en_una_ventana_angosta() {
    let mut rt = abierta();
    rt.update(|s, tx| s.preferir(|p| p.confirm_thread_unpin = true, tx));
    rt.resize((420.0, 700.0), 1.0).unwrap();
    cuadros(&mut rt, 4);
    clic(&mut rt, "ajustes-restaurar");
    let todos = rt.runtime().elements();
    let es = |e: &&rune::ElementInfo| e.key.as_deref() == Some("ajustes-restaurar-hoja");
    let [x, _, ancho, _] = todos.iter().find(es).unwrap().rect;
    assert!(x >= 0.0 && x + ancho <= 420.0, "{x} {ancho}");
}
