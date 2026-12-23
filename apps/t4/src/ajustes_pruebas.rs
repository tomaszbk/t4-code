//! Settings con la ventana entera, sin ventana.

use std::sync::Arc;

use rune::{Key, KeyEvent, Mods};
use serde_json::{Value, json};
use t3_actions::{Config, Server};

use crate::ajustes::{Avisar, Buscador, Colores, Envio, Hora, Pagina, Preferencias, Seguir};
use crate::ajustes_servidor::{Control, FILAS};
use crate::devices_pruebas::guardar_foto;
use crate::inventada;
use crate::medir::Banco;
use crate::pruebas::con_servidor::{abrir_en, casa, esperar};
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

pub fn abierta() -> Banco {
    let mut rt = nueva(|s| s.congelar(Arc::new(inventada::variada(s.ahora_ms()))));
    clic(&mut rt, "ajustes");
    rt
}

/// Lo trae a la vista y lo aprieta.
pub fn clic_abajo(rt: &mut Banco, clave: &str) {
    rt.update(|_, tx| tx.scroll_into_view(clave));
    cuadros(rt, 40);
    clic(rt, clave);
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
    clic_abajo(&mut rt, "ajuste-hora");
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

/// Lo que manda un servidor nuevo.
pub fn de_fabrica() -> Value {
    json!({
        "enableProviderUpdateChecks": true, "autoUpdateProviders": false,
        "defaultModelSelection": null, "fallbackModelSelection": null,
        "defaultRuntimeMode": "full-access", "sidebarAutoSettleAfterDays": 7,
        "sidebarAutoSettleKeepPullRequests": false, "sidebarAutoSettleOnMerge": true,
        "autoResumeLimitedThreads": false, "snoozeLimitedThreads": false,
        "responseStreamingMode": "paragraph", "compactIdleThreads": false,
        "enableAgentBrowserAccess": true, "defaultAutoPull": false,
        "pullRequestMergeMethod": null, "removeAgentCreditsOnMerge": false,
        "newWorktreesStartFromOrigin": true, "worktreeSubmodules": null,
        "branchNamingMode": "static", "keepAwakeWhileAgentsWork": true,
        "continueThreadsAfterServerUpdate": true,
    })
}

fn con_servidor() -> Banco {
    let mut rt = abierta();
    rt.update(|s, _| {
        let id = s.barra.lado.environments[0].id.clone();
        let modelo = |slug: &str, name: &str| json!({ "slug": slug, "name": name });
        let config = Config::read(&json!({
            "providers": [{
                "instanceId": "codex", "driver": "codex", "displayName": "Codex",
                "enabled": true, "installed": true,
                "models": [modelo("grande", "Grande"), modelo("chico", "Chico")],
            }],
            "settings": de_fabrica(),
        }));
        s.servidores = vec![(id.clone(), "Laptop".into())];
        s.comp.de_prueba(&id, Some(config));
    });
    cuadros(&mut rt, 3);
    rt
}

#[test]
fn los_de_aca_cambian_lo_suyo() {
    let mut rt = abierta();
    clic(&mut rt, "ajustes-Chat");
    clic(&mut rt, "ajuste-seguir");
    clic(&mut rt, "ajuste-seguir-0");
    assert_eq!(pref(&rt).follow_up_behavior, Seguir::Queue);
    assert_eq!(rt.state().comp.seguir, t3_actions::Delivery::Queue);
    clic(&mut rt, "ajuste-skills");
    assert!(!pref(&rt).show_skills_in_slash_menu);
    clic(&mut rt, "ajustes-Diffs");
    clic(&mut rt, "ajuste-disposicion");
    clic(&mut rt, "ajuste-disposicion-1");
    clic(&mut rt, "ajuste-renglones");
    clic(&mut rt, "ajuste-espacios");
    let c = &rt.state().cambios.ajustes;
    assert!(c.partido && c.sin_ajuste && c.con_espacios);
    clic(&mut rt, "ajuste-archivos");
    clic(&mut rt, "ajuste-archivos-0");
    assert!(!pref(&rt).diff_files_collapsed);
    clic(&mut rt, "ajustes-Browser");
    clic(&mut rt, "ajuste-enlaces");
    clic(&mut rt, "ajuste-enlaces-1");
    assert!(rt.state().nav.enlaces_adentro);
    clic(&mut rt, "ajuste-buscador");
    clic(&mut rt, "ajuste-buscador-1");
    assert_eq!(pref(&rt).browser_search_engine, Buscador::Google);
    clic(&mut rt, "ajustes-Appearance");
    clic(&mut rt, "ajuste-letra");
    clic(&mut rt, "ajuste-letra-6");
    assert_eq!(pref(&rt).font_size_terminal, 16);
    assert_eq!(rt.state().ajustes_cambiados().len(), 9);
    clic(&mut rt, "ajustes-restaurar");
    clic(&mut rt, "ajustes-restaurar-si");
    assert!(rt.state().ajustes_cambiados().is_empty());
}

#[test]
fn archivar_pregunta_si_se_pidio() {
    use crate::barra_acciones::Accion;
    let mut rt = nueva(|s| s.congelar(Arc::new(inventada::variada(s.ahora_ms()))));
    let key = crate::pruebas::con_servidor::hilos(&rt)[0].clone();
    rt.update(|s, tx| s.preferir(|p| p.confirm_thread_archive = true, tx));
    rt.update(|s, _| s.pedir_con(&key, Accion::Archivar));
    cuadros(&mut rt, 2);
    assert!(hay(&rt, "archivar-dialogo"));
    clic(&mut rt, "archivar-no");
    assert!(!hay(&rt, "archivar-dialogo") && rt.state().acciones.archivar.is_none());
}

#[test]
fn los_del_servidor_se_ven_cada_uno_en_su_pagina() {
    let mut rt = con_servidor();
    for f in FILAS {
        clic(&mut rt, &format!("ajustes-{}", f.pagina.dice()));
        assert!(hay(&rt, f.clave), "{}", f.titulo);
        if !matches!(f.control, Control::Perilla) {
            clic_abajo(&mut rt, f.clave);
            assert!(hay(&rt, "ajustes-lista"), "{}", f.titulo);
            tecla(&mut rt, Key::Escape);
        }
    }
    // Sin conexión no se puede tocar nada.
    rt.update(|s, _| s.comp.de_prueba(&s.servidores[0].0.clone(), None));
    clic(&mut rt, "ajustes-Maintenance");
    assert!(!hay(&rt, "servidor-despierta"));
}

#[test]
#[ignore = "guarda imágenes"]
fn capturas_de_ajustes() {
    let mut rt = con_servidor();
    for p in Pagina::TODAS {
        clic(&mut rt, &format!("ajustes-{}", p.dice()));
        guardar_foto(&mut rt, &format!("ajustes-{}", p.dice()));
    }
    rt.update(|s, _| {
        s.servidores.push(("otra".into(), "Cloud box".into()));
        s.barra.lado = Arc::new({
            let mut lado = (*s.barra.lado).clone();
            for r in lado.shelves.iter_mut().flat_map(|s| &mut s.rows) {
                Arc::make_mut(r).providers = vec!["antigravity".into()];
            }
            lado
        });
        s.barra.rehacer();
    });
    clic(&mut rt, "ajustes-Threads");
    guardar_foto(&mut rt, "ajustes-dos");
    rt.update(|s, tx| s.abrir_ajustes(false, tx));
    guardar_foto(&mut rt, "antigravity");
    rt.update(|s, tx| s.abrir_ajustes(true, tx));
    clic(&mut rt, "ajustes-Threads");
    clic(&mut rt, "servidor-modelo");
    guardar_foto(&mut rt, "ajustes-lista");
    tecla(&mut rt, Key::Escape);
    rt.resize((400.0, 860.0), 2.0).unwrap();
    cuadros(&mut rt, 4);
    guardar_foto(&mut rt, "ajustes-celular");
}

/// Cambia todos de verdad, uno por uno, y los deja como estaban.
#[test]
#[ignore = "necesita un servidor de prueba"]
fn ajustes_en_vivo_se_guardan_en_el_servidor() {
    let mut rt = abrir_en(&casa());
    rt.update(|s, tx| s.abrir_ajustes(true, tx));
    let config = |rt: &Banco| {
        let s = rt.state();
        let id = s.servidores.first()?.0.clone();
        s.comp.config(&id).filter(|_| s.conectado(&id))
    };
    esperar(&mut rt, "la configuración", |rt| config(rt).is_some());
    let sesion = crate::almacen::Almacen::en(casa())
        .unwrap()
        .servidores()
        .unwrap()[0]
        .sesion();
    assert!(!sesion.base().contains("3773"));
    let servidor = Server::new(t3_state::Link::open(sesion).unwrap());
    let id = rt.state().servidores[0].0.clone();
    for f in FILAS {
        let c = config(&rt).unwrap();
        assert!(
            c.settings.get(f.campo).is_some() || f.valor(&c.settings) != Value::Null,
            "{}",
            f.campo
        );
        let antes = f.valor(&c.settings);
        let otro = match f.control {
            Control::Perilla => Value::Bool(antes != Value::Bool(true)),
            _ => {
                let todas = f.opciones(&c).into_iter().map(|o| o.0);
                let mut otras = todas.filter(|v| !f.es(v, &antes));
                otras
                    .next()
                    .unwrap_or_else(|| panic!("{} sin opciones", f.campo))
            }
        };
        for valor in [otro, antes] {
            rt.update(|s, _| s.ajustar_servidor(id.clone(), f.campo, valor.clone()));
            esperar(&mut rt, f.campo, |rt| {
                let falla = &rt.state().ajustes.servidor.falla;
                assert!(falla.is_none(), "{}: {falla:?}", f.campo);
                f.es(&f.valor(&config(rt).unwrap().settings), &valor)
            });
            let visto = servidor.config().unwrap();
            assert!(f.es(&f.valor(&visto.settings), &valor), "{}", f.campo);
        }
    }
}
