//! Usage con la ventana entera, sin ventana: con datos inventados y, las que dicen `ignore`,
//! contra un servidor armado con `tools/test-server/uso.mjs`.
//!
//!     T4_HOME=… cargo test -p t4 -- --ignored uso_en_vivo

use rune::{Key, KeyEvent, Mods};
use serde_json::{Value, json};
use t3_actions::Config;
use t3_actions::usage::{Agent, Summary};

use crate::app::App;
use crate::medir::Banco;
use crate::pruebas::con_servidor::{abrir_en, casa, esperar};
use crate::pruebas::{clic, cuadros, hay, nueva, tecla};
use crate::uso::{Lectura, Menu, Metrica};

const HORA: i64 = 3_600_000;

fn hora(ms: i64) -> String {
    jiff::Timestamp::from_millisecond(ms).unwrap().to_string()
}

/// Una cuenta de Codex con un vale, en un servidor que ya tiene permiso para leer su consumo.
fn config(ahora: i64, permiso: Option<&str>) -> Config {
    let ventana = json!({ "id": "primary", "kind": "session", "label": "Session",
        "usedPercent": 62, "resetsAt": hora(ahora + 2 * HORA), "windowDurationMins": 300 });
    let mut instancia = json!({ "driver": "codex", "enabled": true, "config": {} });
    if let Some(p) = permiso {
        instancia["usageAccess"] = p.into();
    }
    Config::read(&json!({
        "providers": [{
            "instanceId": "codex", "driver": "codex", "displayName": "Codex", "enabled": true,
            "installed": true, "auth": { "status": "authenticated", "email": "ana@example.com" },
            "usageLimits": {
                "checkedAt": hora(ahora), "windows": [ventana],
                "resetCredits": { "availableCount": 1, "nextCreditId": "c1",
                                  "nextExpiresAt": hora(ahora + 48 * HORA) },
            },
        }],
        "settings": { "providerInstances": { "codex": instancia } },
    }))
}

fn gasto(ahora: i64, preguntar: bool) -> Summary {
    let dia = hora(ahora)[..10].to_owned();
    let uno = |agente: &str, modelo: &str, costo: f64, tokens: u64| {
        json!({
            "day": dia, "provider": agente, "model": modelo, "costUsd": costo,
            "totals": { "uncachedInputTokens": tokens, "cachedInputTokens": 0,
                        "cacheCreationTokens": 0, "outputTokens": 0, "reasoningTokens": 0 },
            "cacheSavingsUsd": 0, "costSource": "modelPriced", "records": 1,
            "unpricedRecords": 0, "sessions": 1,
        })
    };
    let fuente = |agente: &str| {
        json!({
            "fingerprint": { "hostId": "h", "provider": agente, "resolvedHomePath": "/h",
                             "volumeId": "1:2" },
            "status": "ok", "scannedFiles": 1, "skippedFiles": 0, "malformedRecords": 0,
            "distinctSessions": 1, "message": null,
        })
    };
    let pide: Value = match preguntar {
        true => json!([{ "instanceId": "codex", "driver": "codex" }]),
        false => json!([]),
    };
    Summary::read(&json!({
        "contractVersion": 6, "readAt": hora(ahora),
        "buckets": [uno("claude", "opus", 3.0, 100), uno("codex", "gpt", 1.0, 300)],
        "sources": [fuente("claude"), fuente("codex")],
        "accessRequests": pide,
    }))
}

fn leer(s: &mut App, preguntar: bool) {
    let mut l = Lectura::default();
    l.lee = Some(true);
    l.maneja = true;
    l.resumen = Some(gasto(s.ahora_ms(), preguntar));
    s.uso.lecturas.insert("e".into(), l);
    s.sumar_uso();
}

fn con_uso(permiso: Option<&str>) -> Banco {
    let mut rt = nueva(|s| {
        s.comp.de_prueba("e", Some(config(s.ahora_ms(), permiso)));
        s.servidores = vec![("e".into(), "Laptop".into())];
    });
    clic(&mut rt, "uso");
    rt.update(|s, _| leer(s, permiso.is_none()));
    cuadros(&mut rt, 3);
    rt
}

fn con(rt: &mut Banco, key: Key, mods: Mods) {
    rt.runtime_mut().key(KeyEvent { key, mods });
    cuadros(rt, 3);
}

fn letra(rt: &mut Banco, l: &str) {
    tecla(rt, Key::Text(l.into()));
}

fn cmd(l: char, shift: bool, alt: bool) -> (Key, Mods) {
    let mods = Mods {
        cmd: true,
        shift,
        alt,
        ..Mods::default()
    };
    (Key::Command(l), mods)
}

fn total(rt: &Banco) -> f64 {
    rt.state().uso.mostrado.as_ref().unwrap().suma.total.cost
}

const CUENTA: &str = "uso-cuenta-Session-primary-";

/// La barra de la única cuenta.
fn cuenta(rt: &Banco) -> String {
    let s = rt.state();
    let cuentas = s.con_lugares(t3_actions::limits::accounts);
    format!("{CUENTA}{}", cuentas[0].key)
}

#[test]
fn se_abre_y_se_cierra_con_el_boton_y_el_teclado() {
    let mut rt = con_uso(Some("allowed"));
    assert!(hay(&rt, "uso-ventana"));
    let (k, m) = cmd('u', false, false);
    con(&mut rt, k.clone(), m);
    assert!(!hay(&rt, "uso-ventana"));
    con(&mut rt, k, m);
    assert!(hay(&rt, "uso-ventana"));
    // Primero el menú, después la ventana.
    clic(&mut rt, "uso-agentes");
    assert_eq!(rt.state().uso.menu, Some(Menu::Agentes));
    tecla(&mut rt, Key::Escape);
    assert!(hay(&rt, "uso-ventana") && rt.state().uso.menu.is_none());
    tecla(&mut rt, Key::Escape);
    assert!(!hay(&rt, "uso-ventana"));
    clic(&mut rt, "uso");
    clic(&mut rt, "uso-cerrar");
    assert!(!hay(&rt, "uso-ventana"));
}

#[test]
fn las_letras_cambian_la_metrica_y_los_atajos_el_periodo() {
    let mut rt = con_uso(Some("allowed"));
    assert_eq!(rt.state().uso.metrica, Metrica::Limites);
    // En los límites no hay período que elegir.
    let (k, m) = cmd('1', true, false);
    con(&mut rt, k.clone(), m);
    assert_eq!(rt.state().uso.dias, 30);
    assert!(!hay(&rt, "uso-1"));
    letra(&mut rt, "t");
    assert_eq!(rt.state().uso.metrica, Metrica::Tokens);
    letra(&mut rt, "c");
    assert_eq!(rt.state().uso.metrica, Metrica::Costo);
    assert!(hay(&rt, "uso-grafico") && hay(&rt, "uso-por-modelo"));
    con(&mut rt, k, m);
    assert_eq!(rt.state().uso.dias, 1);
    let (k, m) = cmd('4', false, true);
    con(&mut rt, k, m);
    assert_eq!(rt.state().uso.dias, 90);
    // Al volver a abrir queda como estaba.
    let g = rt.state().uso.guardado();
    let mut otro = crate::uso::Uso::default();
    otro.recordar(&g);
    assert_eq!((otro.metrica, otro.dias), (Metrica::Costo, 90));
}

#[test]
fn sacar_un_agente_o_un_equipo_lo_saca_de_la_suma() {
    let mut rt = con_uso(Some("allowed"));
    letra(&mut rt, "c");
    assert_eq!(total(&rt), 4.0);
    clic(&mut rt, "uso-agentes");
    clic(&mut rt, "uso-agente-claude");
    assert_eq!(total(&rt), 1.0);
    assert!(rt.state().uso.menu.is_some(), "se pueden tocar varios");
    clic(&mut rt, "uso-agente-todos");
    assert_eq!(total(&rt), 4.0);
    clic(&mut rt, "uso-menu-fondo");
    assert!(rt.state().uso.menu.is_none() && hay(&rt, "uso-ventana"));
    clic(&mut rt, "uso-equipos");
    clic(&mut rt, "uso-equipo-e");
    assert_eq!(total(&rt), 0.0);
    clic(&mut rt, "uso-equipo-e");
    assert_eq!(total(&rt), 4.0);
    assert!(rt.state().uso.equipos.is_none());
}

#[test]
fn abajo_se_reparte_por_modelo_o_por_dia() {
    let mut rt = con_uso(Some("allowed"));
    letra(&mut rt, "c");
    assert!(hay(&rt, "uso-por-modelo"));
    clic(&mut rt, "uso-dia");
    assert!(hay(&rt, "uso-por-periodo") && !hay(&rt, "uso-por-modelo"));
    clic(&mut rt, "uso-modelo");
    assert!(hay(&rt, "uso-por-modelo"));
}

#[test]
fn canjear_un_vale_pregunta_antes() {
    let mut rt = con_uso(Some("allowed"));
    let barra = cuenta(&rt);
    clic(&mut rt, &barra);
    assert!(hay(&rt, "uso-detalle"));
    clic(&mut rt, "uso-canjear-0");
    assert!(hay(&rt, "uso-canje-hoja") && !hay(&rt, "uso-detalle"));
    // Las letras no tocan lo de atrás.
    letra(&mut rt, "c");
    assert_eq!(rt.state().uso.metrica, Metrica::Limites);
    clic(&mut rt, "uso-canje-no");
    assert!(!hay(&rt, "uso-canje-hoja") && hay(&rt, "uso-ventana"));
    // Con Escape primero se va el globo.
    clic(&mut rt, &barra);
    tecla(&mut rt, Key::Escape);
    assert!(!hay(&rt, "uso-detalle") && hay(&rt, "uso-ventana"));
}

#[test]
fn el_correo_se_ve_recien_al_tocarlo() {
    let mut rt = con_uso(Some("allowed"));
    let barra = cuenta(&rt);
    clic(&mut rt, &barra);
    let a_la_vista = |rt: &Banco| rt.state().uso.detalle.as_ref().unwrap().correo_a_la_vista;
    assert!(!a_la_vista(&rt));
    clic(&mut rt, "uso-correo");
    assert!(a_la_vista(&rt));
}

#[test]
fn sin_permiso_pregunta_y_se_elige_de_quien() {
    let mut rt = con_uso(None);
    letra(&mut rt, "c");
    assert!(hay(&rt, "uso-permisos") && !hay(&rt, "uso-grafico"));
    clic(&mut rt, "uso-permiso-e/codex");
    assert!(rt.state().uso.negados.contains("e/codex"));
    clic(&mut rt, "uso-permiso-e/codex");
    assert!(rt.state().uso.negados.is_empty());
}

#[test]
fn en_una_ventana_angosta_entra_todo() {
    let mut rt = con_uso(Some("allowed"));
    for (ancho, alto) in [
        (420.0, 700.0),
        (760.0, 500.0),
        (1000.0, 900.0),
        (1900.0, 1100.0),
    ] {
        rt.resize((ancho, alto), 1.0).unwrap();
        cuadros(&mut rt, 4);
        for l in ["l", "t", "c"] {
            letra(&mut rt, l);
            cuadros(&mut rt, 4);
            for clave in ["uso-cerrar", "uso-actualizar"] {
                let (x, y) = rt.runtime().find(clave).unwrap();
                let entra = x >= 14.0 && y >= 14.0 && x + 14.0 <= ancho && y + 14.0 <= alto;
                assert!(entra, "{clave} en {ancho}: {x} {y}");
            }
        }
    }
}

#[test]
#[ignore = "necesita un servidor armado con tools/test-server/uso.mjs"]
fn uso_en_vivo_lee_actualiza_y_canjea() {
    let mut rt = abrir_en(&casa());
    esperar(&mut rt, "la configuración", |rt| {
        let s = rt.state();
        s.servidores
            .iter()
            .all(|x| s.conectado(&x.0) && s.comp.config(&x.0).is_some())
    });
    rt.update(|s, tx| {
        s.abrir_uso(true, tx);
        s.elegir_metrica(Metrica::Limites, tx);
        s.elegir_periodo(7, tx);
        s.elegir_periodo(30, tx);
    });
    let cuentas = |rt: &Banco| rt.state().con_lugares(t3_actions::limits::accounts);
    esperar(&mut rt, "los límites", |rt| cuentas(rt).len() == 3);
    let con_vale = |rt: &Banco| {
        let ahora = rt.state().ahora_ms();
        let todas = cuentas(rt);
        let mut con = todas
            .iter()
            .filter_map(|a| Some((a.key.clone(), a.choices(ahora).into_iter().next()?)));
        con.next().unwrap()
    };
    let (clave, canje) = con_vale(&rt);
    esperar(&mut rt, "los permisos", |rt| {
        rt.state().puede_canjear(&canje.redeem.environment)
    });
    rt.update(|s, _| {
        s.uso.canje = Some((clave.clone(), canje));
        s.responder_canje(true);
    });
    esperar(&mut rt, "el canje", |rt| {
        rt.state().uso.canjes.contains_key(&clave)
    });
    assert_eq!(rt.state().uso.canjes[&clave], "Nothing to reset right now.");
    rt.update(|s, tx| s.elegir_metrica(Metrica::Costo, tx));
    esperar(&mut rt, "lo gastado", |rt| {
        let s = rt.state();
        s.uso.mostrado.is_some() && !s.cargando_uso().algo()
    });
    let antes = total(&rt);
    let suma = &rt.state().uso.mostrado.as_ref().unwrap().suma;
    assert!(antes > 1.0 && suma.agents.iter().any(|a| a.agent == Agent::Codex));
    rt.update(|s, _| s.actualizar_uso());
    assert!(rt.state().uso.actualizando());
    esperar(&mut rt, "lo nuevo", |rt| !rt.state().uso.actualizando());
    assert_eq!(total(&rt), antes);
    // Otro período mientras el anterior viene en camino: gana el último.
    rt.update(|s, tx| {
        s.elegir_periodo(90, tx);
        s.elegir_periodo(1, tx);
    });
    esperar(&mut rt, "las 24 horas", |rt| {
        let s = rt.state();
        !s.uso.de_antes() && !s.cargando_uso().algo()
    });
    assert!(total(&rt) < antes);
}

#[test]
fn se_puede_ver_lo_gastado_en_vez_de_lo_que_queda() {
    let mut rt = con_uso(Some("allowed"));
    let ve = |rt: &Banco| (rt.state().como_se_ve(38), rt.state().queda_o_va());
    assert_eq!(ve(&rt), (38, "left"));
    rt.update(|s, tx| s.preferir(|p| p.usage_limits_show_used = true, tx));
    cuadros(&mut rt, 3);
    assert_eq!(ve(&rt), (62, "used"));
    let barra = cuenta(&rt);
    assert!(hay(&rt, &barra));
}

#[test]
fn si_al_actualizar_falla_se_avisa_y_queda_lo_de_antes() {
    let mut rt = con_uso(Some("allowed"));
    let antes = total(&rt);
    let por = "This environment could not report usage.";
    assert_eq!(rt.state().falla_de_uso("e"), None);
    rt.update(|s, tx| {
        s.uso.que_falle("e", por);
        tx.request_poll();
    });
    cuadros(&mut rt, 3);
    assert_eq!(rt.state().falla_de_uso("e"), Some(por));
    assert_eq!(total(&rt), antes);
    // Al llegar otra lectura el aviso se va.
    rt.update(|s, _| leer(s, false));
    assert_eq!(rt.state().falla_de_uso("e"), None);
}
