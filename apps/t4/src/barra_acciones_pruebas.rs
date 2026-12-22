//! Las acciones de la barra: qué se ofrece, cómo se pide y qué pasa si falla. Con datos inventados y,
//! las que dicen `ignore`, contra un servidor de prueba (`T4_HOME`).

use std::sync::Arc;

use rune::{Key, KeyEvent, Mods};
use serde_json::json;
use t3_actions::snooze;
use t3_state::sidebar::{Can, Row, Section, ThreadKey};

use crate::app::App;
use crate::barra::{self, LISTA};
use crate::barra_acciones::{
    Accion, CANTIDAD, HORA, Hace, RENOMBRAR, Renglon, menu_de_fila, menu_de_pausa,
};
use crate::barra_acciones_ver::clave_renglon;
use crate::inventada;
use crate::medir::Banco;
use crate::pruebas::{clic, cuadros, hay, nueva, tecla};

fn fila(cambiar: impl FnOnce(&mut Row)) -> Row {
    let lado = inventada::variada(1_000_000_000);
    let mut r = (*lado.shelves[1].rows[0]).clone();
    cambiar(&mut r);
    r
}

fn dicen(m: &[Renglon]) -> Vec<String> {
    m.iter()
        .map(|r| {
            let raya = if r.raya { "-" } else { "" };
            let apagado = if r.apagado { " (off)" } else { "" };
            format!("{raya}{}{apagado}", r.dice)
        })
        .collect()
}

#[test]
fn el_menu_ofrece_lo_que_corresponde_al_estado() {
    let menu = |f: fn(&mut Row)| dicen(&menu_de_fila(&fila(f), false, false));
    let final_ = ["-Rename…", "-Archive"];
    let con = |primeras: &[&str]| -> Vec<String> {
        primeras
            .iter()
            .chain(&final_)
            .map(|d| d.to_string())
            .collect()
    };
    assert_eq!(
        menu(|_| {}),
        con(&["Pin", "Snooze", "Settle", "Mark unread"])
    );
    assert_eq!(
        menu(|r| (r.pinned, r.section) = (true, Section::Pinned)),
        con(&["Unpin", "Snooze", "Settle", "Mark unread"])
    );
    // Uno pausado o cerrado puede seguir fijado: la acción sale del dato, no de la sección.
    assert_eq!(
        menu(|r| (r.pinned, r.section) = (true, Section::Snoozed)),
        con(&["Unpin", "Wake", "Settle", "Mark unread"])
    );
    assert_eq!(
        menu(|r| r.section = Section::Settled),
        con(&["Pin", "Snooze", "Un-settle", "Mark unread"])
    );
    // Trabajando, recién mandado: ni archivar, ni pausar, ni marcar.
    assert_eq!(
        menu(|r| r.can = Can::default()),
        [
            "Pin",
            "Snooze (off)",
            "Settle",
            "-Rename…",
            "-Archive (off)"
        ]
    );
    // En una búsqueda no se renombra; una sesión que solo mira no hace nada.
    let hallada = menu_de_fila(&fila(|_| {}), false, true);
    assert!(dicen(&hallada).contains(&"-Rename… (off)".to_string()));
    assert!(
        menu_de_fila(&fila(|_| {}), true, false)
            .iter()
            .all(|r| r.apagado)
    );
}

#[test]
fn las_opciones_de_tiempo_son_las_de_t3() {
    let ajustes = json!({ "snoozePresets": [{ "kind": "after", "minutes": 60 }] });
    let tiempos = snooze::presets(&ajustes, 1_000_000_000, false);
    let m = menu_de_pausa(&tiempos, false);
    assert_eq!(dicen(&m), ["In 1 hour", "Indefinitely", "-Custom…"]);
    assert!(!m[0].detalle.is_empty() && m[1].detalle.is_empty());
    let m = menu_de_pausa(&tiempos, true);
    assert_eq!(
        dicen(&m),
        [
            "Dismiss Woke notification",
            "-In 1 hour",
            "Indefinitely",
            "-Custom…"
        ]
    );
}

fn con_lista() -> Banco {
    nueva(|s| {
        s.congelar(Arc::new(inventada::variada(s.ahora_ms())));
        s.acciones.a_mano = true;
    })
}

fn de(rt: &Banco, titulo: &str) -> ThreadKey {
    let lado = &rt.state().barra.lado;
    let r = lado.shelves.iter().flat_map(|s| &s.rows);
    r.clone().find(|r| r.title == titulo).unwrap().key.clone()
}

fn centro(rt: &Banco, key: &str) -> (f32, f32) {
    let punto = rt.runtime().find(key);
    punto.unwrap_or_else(|| panic!("no está {key}"))
}

/// Pone el puntero sobre la fila, lejos de sus botones.
fn encima(rt: &mut Banco, key: &ThreadKey) {
    let (_, y) = centro(rt, &barra::clave(key));
    rt.runtime_mut().pointer_move(60.0, y);
    cuadros(rt, 3);
}

fn clic_derecho(rt: &mut Banco, key: &ThreadKey) {
    let (_, y) = centro(rt, &barra::clave(key));
    rt.runtime_mut().pointer_move(60.0, y);
    rt.runtime_mut().secondary_down(60.0, y);
    rt.runtime_mut().secondary_up(60.0, y);
    cuadros(rt, 3);
}

fn renglon(rt: &Banco, dice: &str) -> String {
    let m = rt.state().acciones.menu.as_ref().expect("no hay menú");
    let en = |de: &[Renglon], costado| {
        let n = de.iter().position(|r| r.dice == dice)?;
        Some(clave_renglon(n, costado))
    };
    en(&m.renglones, false)
        .or_else(|| en(&m.costado.as_ref()?.0, true))
        .unwrap_or_else(|| panic!("no dice {dice}"))
}

fn elegir(rt: &mut Banco, dice: &str) {
    let k = renglon(rt, dice);
    clic(rt, &k);
}

fn contestar(rt: &mut Banco, como: Result<(), &str>) -> (ThreadKey, Accion) {
    let hecho = rt.state_mut().acciones.contestar(como);
    rt.update(|_, tx| tx.request_poll());
    cuadros(rt, 3);
    hecho
}

fn enfocar(rt: &mut Banco, key: &ThreadKey) {
    let k = barra::clave(key);
    rt.update(|s, tx| {
        s.barra.cursor = Some(k);
        tx.focus(LISTA, false);
    });
    cuadros(rt, 2);
}

fn tecla_con(rt: &mut Banco, key: Key, mods: Mods) {
    rt.runtime_mut().key(KeyEvent { key, mods });
    cuadros(rt, 2);
}

fn pedidas(rt: &Banco) -> Vec<Accion> {
    rt.state().acciones.pedidas()
}

fn falla(rt: &Banco) -> Option<(&'static str, &str)> {
    let c = rt.state().acciones.carteles.last()?;
    Some((c.titulo, &c.detalle))
}

#[test]
fn el_clic_derecho_abre_el_menu_y_no_el_hilo() {
    let mut rt = con_lista();
    let k = de(&rt, "Approve the migration");
    clic_derecho(&mut rt, &k);
    assert!(hay(&rt, "menu-hilo"));
    assert_eq!(rt.state().activo, None);
    elegir(&mut rt, "Pin");
    assert!(!hay(&rt, "menu-hilo"));
    assert_eq!(contestar(&mut rt, Ok(())), (k, Accion::Fijar));
    assert_eq!(falla(&rt), None);
}

#[test]
fn tocar_afuera_cierra_el_menu_sin_hacer_nada() {
    let mut rt = con_lista();
    let k = de(&rt, "Approve the migration");
    clic_derecho(&mut rt, &k);
    let rt_ = rt.runtime_mut();
    rt_.pointer_move(900.0, 600.0);
    rt_.pointer_down(900.0, 600.0);
    rt_.pointer_up(900.0, 600.0);
    cuadros(&mut rt, 3);
    assert!(!hay(&rt, "menu-hilo") && pedidas(&rt).is_empty());
}

#[test]
fn el_menu_se_maneja_con_el_teclado() {
    let mut rt = con_lista();
    let k = de(&rt, "Approve the migration");
    enfocar(&mut rt, &k);
    tecla(&mut rt, Key::ContextMenu);
    assert!(hay(&rt, "menu-hilo"));
    let mirado = |rt: &Banco| {
        let m = rt.state().acciones.menu.as_ref().unwrap();
        m.renglones[m.mirado.unwrap()].dice.clone()
    };
    assert_eq!(mirado(&rt), "Pin");
    tecla(&mut rt, Key::Up);
    assert_eq!(mirado(&rt), "Archive");
    tecla(&mut rt, Key::Home);
    tecla(&mut rt, Key::Down);
    assert_eq!(mirado(&rt), "Snooze");
    tecla(&mut rt, Key::Right);
    assert!(hay(&rt, "menu-tiempos"));
    tecla(&mut rt, Key::Left);
    assert!(!hay(&rt, "menu-tiempos") && hay(&rt, "menu-hilo"));
    tecla(&mut rt, Key::Right);
    tecla(&mut rt, Key::Enter);
    assert!(!hay(&rt, "menu-hilo"));
    let ahora = rt.state().ahora_ms();
    let [Accion::Posponer(hasta)] = pedidas(&rt)[..] else {
        panic!("{:?}", pedidas(&rt))
    };
    assert!((hasta - ahora - 3_600_000).abs() < 60_000, "{hasta}");
    // Escape cierra, y el teclado vuelve a la lista.
    tecla_con(
        &mut rt,
        Key::Enter,
        Mods {
            ctrl: true,
            ..Mods::default()
        },
    );
    assert!(hay(&rt, "menu-hilo"));
    tecla(&mut rt, Key::Escape);
    assert!(!hay(&rt, "menu-hilo"));
    let antes = rt.state().barra.cursor.clone();
    tecla(&mut rt, Key::Down);
    assert_ne!(rt.state().barra.cursor, antes);
}

#[test]
fn los_botones_aparecen_con_el_puntero_y_no_abren_el_hilo() {
    let mut rt = con_lista();
    let k = de(&rt, "Approve the migration");
    let (cerrar, pausar) = (
        format!("cerrar-{}", barra::clave(&k)),
        format!("pausar-{}", barra::clave(&k)),
    );
    assert!(!hay(&rt, &cerrar));
    encima(&mut rt, &k);
    assert!(hay(&rt, &cerrar) && hay(&rt, &pausar));
    clic(&mut rt, &pausar);
    assert!(hay(&rt, "menu-hilo"));
    // El botón sigue mientras su menú está abierto.
    assert!(hay(&rt, &pausar));
    elegir(&mut rt, "Indefinitely");
    assert_eq!(pedidas(&rt), [Accion::Posponer(snooze::INDEFINITE)]);
    contestar(&mut rt, Ok(()));
    encima(&mut rt, &k);
    clic(&mut rt, &cerrar);
    assert_eq!(pedidas(&rt), [Accion::Cerrar]);
    assert_eq!(rt.state().activo, None);
    // Al salir vuelve el estado.
    rt.runtime_mut().pointer_move(900.0, 500.0);
    cuadros(&mut rt, 3);
    assert!(!hay(&rt, &cerrar));
    // La fijada se suelta desde su pin.
    let k = de(&rt, "Notes");
    clic(&mut rt, &format!("soltar-{}", barra::clave(&k)));
    assert_eq!(pedidas(&rt).last(), Some(&Accion::Desfijar));
}

fn escribir_nombre(rt: &mut Banco, nombre: &str) {
    assert!(hay(rt, RENOMBRAR));
    // Arranca con todo elegido: lo escrito lo reemplaza.
    tecla(rt, Key::Text(nombre.into()));
}

fn titulo_visto(rt: &Banco, k: &ThreadKey) -> String {
    let s = rt.state();
    let r = s.barra.fila_de(k).unwrap();
    s.acciones.titulo_puesto(k).unwrap_or(&r.title).to_owned()
}

#[test]
fn renombrar_en_la_fila_y_volver_atras_si_falla() {
    let mut rt = con_lista();
    let k = de(&rt, "Notes");
    enfocar(&mut rt, &k);
    tecla(&mut rt, Key::Function(2));
    escribir_nombre(&mut rt, "Otro nombre");
    tecla(&mut rt, Key::Enter);
    assert!(!hay(&rt, RENOMBRAR));
    // Se ve enseguida, y vuelve al de antes si el servidor dice que no.
    assert_eq!(titulo_visto(&rt, &k), "Otro nombre");
    contestar(&mut rt, Err("No."));
    assert_eq!(titulo_visto(&rt, &k), "Notes");
    assert_eq!(falla(&rt), Some(("Failed to rename thread", "No.")));
    // Escape no cambia nada; el mismo nombre no molesta al servidor; vacío se avisa.
    enfocar(&mut rt, &k);
    tecla(&mut rt, Key::Function(2));
    escribir_nombre(&mut rt, "Nada");
    tecla(&mut rt, Key::Escape);
    tecla(&mut rt, Key::Function(2));
    tecla(&mut rt, Key::Enter);
    assert!(pedidas(&rt).is_empty());
    tecla(&mut rt, Key::Function(2));
    escribir_nombre(&mut rt, " ");
    // Salir del campo confirma, como en T3.
    rt.update(|_, tx| tx.focus(barra::BUSCAR, false));
    cuadros(&mut rt, 3);
    assert!(!hay(&rt, RENOMBRAR) && pedidas(&rt).is_empty());
    assert_eq!(falla(&rt), Some(("Thread title cannot be empty", "")));
}

#[test]
fn dos_clics_en_el_hilo_abierto_lo_renombran() {
    let mut rt = con_lista();
    let k = de(&rt, "Notes");
    let fila = barra::clave(&k);
    clic(&mut rt, &fila);
    assert_eq!(rt.state().activo.as_ref(), Some(&k));
    clic(&mut rt, &fila);
    assert!(hay(&rt, RENOMBRAR));
}

#[test]
fn si_falla_la_fila_no_cambia_y_se_dice_por_que() {
    let mut rt = con_lista();
    let k = de(&rt, "Approve the migration");
    clic(&mut rt, &barra::clave(&k));
    let antes = rt.state().barra.fila_de(&k).cloned();
    clic_derecho(&mut rt, &k);
    elegir(&mut rt, "Archive");
    contestar(&mut rt, Err("The thread is running."));
    assert_eq!(rt.state().barra.fila_de(&k).cloned(), antes);
    // El hilo abierto sigue abierto.
    assert_eq!(rt.state().activo.as_ref(), Some(&k));
    assert_eq!(
        falla(&rt),
        Some(("Failed to archive thread", "The thread is running."))
    );
    let id = rt.state().acciones.carteles[0].id;
    assert!(hay(&rt, &format!("fallo-{id}")));
    // Se va solo.
    cuadros(&mut rt, 60 * 9);
    assert!(rt.state().acciones.carteles.is_empty());
    // Sin conexión no espera nada: lo dice en el momento.
    rt.state_mut().acciones.a_mano = false;
    clic_derecho(&mut rt, &k);
    elegir(&mut rt, "Settle");
    assert_eq!(
        falla(&rt),
        Some(("Failed to settle thread", "Not connected. Nothing changed."))
    );
}

#[test]
fn al_cerrar_el_hilo_abierto_pasa_al_que_sigue() {
    let mut rt = con_lista();
    let titulos = |rt: &Banco| {
        let s = rt.state();
        let k = s.activo.clone();
        k.and_then(|k| s.barra.fila_de(&k).map(|r| r.title.clone()))
    };
    let k = de(&rt, "Approve the migration");
    clic(&mut rt, &barra::clave(&k));
    rt.update(|s, _| s.hacer_con(&k, Accion::Cerrar));
    contestar(&mut rt, Ok(()));
    let sigue = "Which colour should the header use?";
    assert_eq!(titulos(&rt).as_deref(), Some(sigue));
    // Si mientras tanto se abrió otro, se queda ahí.
    let otro = de(&rt, sigue);
    rt.update(|s, _| s.hacer_con(&otro, Accion::Posponer(1)));
    let notas = de(&rt, "Notes");
    clic(&mut rt, &barra::clave(&notas));
    contestar(&mut rt, Ok(()));
    assert_eq!(titulos(&rt).as_deref(), Some("Notes"));
}

#[test]
fn lo_archivado_se_puede_deshacer_un_rato() {
    let mut rt = con_lista();
    let k = de(&rt, "Notes");
    clic(&mut rt, &barra::clave(&k));
    rt.update(|s, _| s.hacer_con(&k, Accion::Archivar));
    contestar(&mut rt, Ok(()));
    assert_eq!(rt.state().activo, None);
    clic(&mut rt, "archivado-deshacer");
    assert_eq!(pedidas(&rt), [Accion::Desarchivar]);
    assert_eq!(rt.state().activo.as_ref(), Some(&k));
    contestar(&mut rt, Ok(()));
    rt.update(|s, _| s.hacer_con(&k, Accion::Archivar));
    contestar(&mut rt, Ok(()));
    assert!(hay(&rt, "archivado-deshacer"));
    cuadros(&mut rt, 60 * 6);
    assert!(!hay(&rt, "archivado-deshacer"));
}

fn abrir_medida(rt: &mut Banco, k: &ThreadKey) {
    encima(rt, k);
    clic(rt, &format!("pausar-{}", barra::clave(k)));
    elegir(rt, "Custom…");
    assert!(hay(rt, "pausa-dialogo"));
}

#[test]
fn posponer_hasta_otro_momento() {
    let mut rt = con_lista();
    let k = de(&rt, "Approve the migration");
    abrir_medida(&mut rt, &k);
    // Una hora que no existe no se acepta.
    rt.update(|s, _| {
        let m = s.acciones.medida.as_mut().unwrap();
        m.hora = rune::TextEdit::new("25:99");
    });
    cuadros(&mut rt, 2);
    clic(&mut rt, "pausa-si");
    assert!(hay(&rt, "pausa-dialogo") && pedidas(&rt).is_empty());
    let error = |rt: &Banco| rt.state().acciones.medida.as_ref().unwrap().falla;
    assert!(error(&rt).is_some());
    // El calendario no deja elegir ayer; Escape lo cierra a él y después al diálogo.
    clic(&mut rt, "pausa-fecha");
    assert!(hay(&rt, "pausa-calendario"));
    tecla(&mut rt, Key::Escape);
    assert!(!hay(&rt, "pausa-calendario") && hay(&rt, "pausa-dialogo"));
    clic(&mut rt, "pausa-duracion");
    assert!(hay(&rt, CANTIDAD) && !hay(&rt, HORA) && error(&rt).is_none());
    clic(&mut rt, "unidad-dias");
    clic(&mut rt, "pausa-si");
    assert!(!hay(&rt, "pausa-dialogo"));
    let ahora = rt.state().ahora_ms();
    let [Accion::Posponer(hasta)] = pedidas(&rt)[..] else {
        panic!("{:?}", pedidas(&rt))
    };
    assert!((hasta - ahora - 2 * 86_400_000).abs() < 60_000);
    abrir_medida(&mut rt, &k);
    tecla(&mut rt, Key::Escape);
    assert!(!hay(&rt, "pausa-dialogo"));
}

#[test]
fn los_textos_no_usan_palabras_prohibidas() {
    let malas = ["environment", "linked", "peer", "route"];
    let r = fila(|_| {});
    let mut dichos = dicen(&menu_de_fila(&r, false, false));
    dichos.extend(dicen(&menu_de_pausa(
        &snooze::presets(&json!({}), 1_000_000_000, false),
        true,
    )));
    for d in dichos {
        assert!(!malas.iter().any(|m| d.to_lowercase().contains(m)), "{d}");
    }
}

/// `T4_CAPTURAS=carpeta`: los menús, los botones y los diálogos, en claro y en oscuro.
#[test]
#[ignore = "guarda capturas"]
fn capturas_de_las_acciones() {
    use crate::devices_pruebas::guardar_foto;
    let aprobar = "Approve the migration";
    let nueva_ = || {
        let mut rt = con_lista();
        rt.update(|s: &mut App, _| s.barra.ancho = 300.0);
        cuadros(&mut rt, 3);
        rt
    };
    let mut rt = nueva_();
    let k = de(&rt, aprobar);
    clic_derecho(&mut rt, &k);
    let pausa = renglon(&rt, "Snooze");
    let (x, y) = centro(&rt, &pausa);
    rt.runtime_mut().pointer_move(x, y);
    cuadros(&mut rt, 3);
    assert!(hay(&rt, "menu-tiempos"));
    guardar_foto(&mut rt, "acciones-menu");

    let mut rt = nueva_();
    let k = de(&rt, "Remind me about the invoice");
    rt.update(|_, tx| tx.scroll_into_view(barra::clave(&k)));
    cuadros(&mut rt, 40);
    encima(&mut rt, &k);
    guardar_foto(&mut rt, "acciones-botones");
    clic(&mut rt, &format!("pausar-{}", barra::clave(&k)));
    guardar_foto(&mut rt, "acciones-pausa");

    let mut rt = nueva_();
    let k = de(&rt, "Notes");
    clic(&mut rt, &barra::clave(&k));
    rt.update(|s, _| s.hacer_con(&k, Accion::Archivar));
    contestar(&mut rt, Err("Stop the running turn first."));
    let otro = de(&rt, aprobar);
    rt.update(|s, _| s.hacer_con(&otro, Accion::Archivar));
    contestar(&mut rt, Ok(()));
    enfocar(&mut rt, &k);
    tecla(&mut rt, Key::Function(2));
    guardar_foto(&mut rt, "acciones-renombrar");

    let mut rt = nueva_();
    let k = de(&rt, aprobar);
    abrir_medida(&mut rt, &k);
    clic(&mut rt, "pausa-fecha");
    guardar_foto(&mut rt, "acciones-otra-fecha");
    clic(&mut rt, "pausa-fecha");
    clic(&mut rt, "pausa-duracion");
    guardar_foto(&mut rt, "acciones-duracion");
}

#[test]
fn el_menu_dice_que_hace_cada_renglon() {
    let m = menu_de_fila(&fila(|_| {}), false, false);
    let hace: Vec<_> = m.into_iter().map(|r| r.hace).collect();
    assert_eq!(
        hace,
        [
            Hace::Pedir(Accion::Fijar),
            Hace::Pausas,
            Hace::Pedir(Accion::Cerrar),
            Hace::Pedir(Accion::NoLeido),
            Hace::Renombrar,
            Hace::Pedir(Accion::Archivar),
        ]
    );
}

/// Contra un servidor de prueba, con el agente de guion.
mod en_vivo {
    use super::*;
    use crate::devices_pruebas::{accion, conectado, de as servidor, hilo_de_guion};
    use crate::pruebas::con_servidor::{abrir_en, casa, esperar};
    use t3_actions::{RuntimeMode, Server};

    /// La app abierta y un hilo nuevo que ya contestó.
    fn con_hilo() -> (Banco, Server, ThreadKey) {
        let s = servidor(&casa());
        let server = accion(&s);
        let hilo = hilo_de_guion(&server, "di Hola.", RuntimeMode::FullAccess);
        let mut rt = abrir_en(&casa());
        rt.update(|s, _| {
            s.barra.plegadas.clear();
            s.barra.rehacer();
        });
        esperar(&mut rt, "la conexión", |rt| conectado(rt, &s.id));
        let k = ThreadKey {
            environment: s.id.as_str().into(),
            thread: hilo.into(),
        };
        hasta(&mut rt, &k, "que conteste", |r| r.can.unread);
        (rt, server, k)
    }

    fn hasta(rt: &mut Banco, k: &ThreadKey, que: &str, listo: impl Fn(&Row) -> bool) {
        esperar(rt, que, |rt| {
            assert_eq!(falla(rt), None, "{que}");
            rt.state().barra.fila_de(k).is_some_and(|r| listo(r))
        });
    }

    /// Trae la fila a la vista. Un hilo nuevo cambia de lugar apenas el servidor lo termina de
    /// contar, así que se insiste hasta que se quede quieta.
    fn mostrar(rt: &mut Banco, k: &ThreadKey) {
        let fila = barra::clave(k);
        let mut antes = None;
        for _ in 0..40 {
            rt.update(|_, tx| tx.scroll_into_view(fila.clone()));
            cuadros(rt, 20);
            let ahora = rt.runtime().find(&fila);
            if ahora == antes && ahora.is_some_and(|(_, y)| (100.0..765.0).contains(&y)) {
                return;
            }
            antes = ahora;
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        panic!("la fila no queda a la vista: {antes:?}");
    }

    fn del_menu(rt: &mut Banco, k: &ThreadKey, camino: &[&str]) {
        mostrar(rt, k);
        clic_derecho(rt, k);
        for dice in camino {
            elegir(rt, dice);
        }
    }

    fn del_boton(rt: &mut Banco, k: &ThreadKey, boton: &str) {
        mostrar(rt, k);
        encima(rt, k);
        clic(rt, &format!("{boton}-{}", barra::clave(k)));
    }

    #[test]
    #[ignore = "necesita un servidor de prueba"]
    fn en_vivo_todas_las_acciones() {
        let (mut rt, _server, k) = con_hilo();
        del_menu(&mut rt, &k, &["Pin"]);
        hasta(&mut rt, &k, "fijado", |r| r.section == Section::Pinned);
        del_boton(&mut rt, &k, "soltar");
        hasta(&mut rt, &k, "sin fijar", |r| !r.pinned);
        del_menu(&mut rt, &k, &["Snooze", "In 1 hour"]);
        hasta(&mut rt, &k, "pausado", |r| r.section == Section::Snoozed);
        del_boton(&mut rt, &k, "despertar");
        hasta(&mut rt, &k, "despierto", |r| r.section == Section::Active);
        del_boton(&mut rt, &k, "cerrar");
        hasta(&mut rt, &k, "cerrado", |r| r.section == Section::Settled);
        del_menu(&mut rt, &k, &["Un-settle"]);
        hasta(&mut rt, &k, "reabierto", |r| r.section == Section::Active);
        del_menu(&mut rt, &k, &["Mark unread"]);
        hasta(&mut rt, &k, "sin leer", |r| r.unread);
        del_menu(&mut rt, &k, &["Rename…"]);
        escribir_nombre(&mut rt, "Un nombre nuevo");
        tecla(&mut rt, Key::Enter);
        assert_eq!(titulo_visto(&rt, &k), "Un nombre nuevo");
        hasta(&mut rt, &k, "el nombre", |r| r.title == "Un nombre nuevo");
        cuadros(&mut rt, 2);
        assert_eq!(rt.state().acciones.titulo_puesto(&k), None);
        del_menu(&mut rt, &k, &["Archive"]);
        esperar(&mut rt, "que se archive", |rt| {
            rt.state().barra.fila_de(&k).is_none() && hay(rt, "archivado-deshacer")
        });
        clic(&mut rt, "archivado-deshacer");
        hasta(&mut rt, &k, "de vuelta", |_| true);
        assert_eq!(rt.state().activo.as_ref().filter(|a| **a == k), None);
    }

    #[test]
    #[ignore = "necesita un servidor de prueba"]
    fn en_vivo_un_no_se_avisa() {
        let (mut rt, _server, k) = con_hilo();
        // Un hilo que no existe: el servidor contesta que no.
        let nadie = ThreadKey {
            thread: "no-existe".into(),
            ..k.clone()
        };
        rt.update(|s, _| s.hacer_con(&nadie, Accion::Archivar));
        esperar(&mut rt, "el aviso", |rt| falla(rt).is_some());
        let (titulo, detalle) = falla(&rt).unwrap();
        assert_eq!(titulo, "Failed to archive thread");
        assert_eq!(detalle, "The server did not accept the change.");
        // Con la conexión cortada no se espera nada, y la fila queda como estaba.
        let antes = rt.state().barra.fila_de(&k).unwrap().title.clone();
        mostrar(&mut rt, &k);
        rt.state().enlaces[&k.environment].close();
        rt.update(|s, tx| s.renombrar(&k, tx));
        cuadros(&mut rt, 3);
        escribir_nombre(&mut rt, "Sin red");
        tecla(&mut rt, Key::Enter);
        cuadros(&mut rt, 3);
        assert_eq!(
            falla(&rt),
            Some(("Failed to rename thread", "Not connected. Nothing changed."))
        );
        assert_eq!(titulo_visto(&rt, &k), antes);
    }

    #[test]
    #[ignore = "necesita un servidor de prueba"]
    fn en_vivo_abrir_un_hilo_lo_marca_como_visto() {
        let (mut rt, _server, k) = con_hilo();
        let sin_leer = |r: &Row| r.unread;
        del_menu(&mut rt, &k, &["Mark unread"]);
        hasta(&mut rt, &k, "sin leer", sin_leer);
        // Abierto, pero con la app atrás de otra: no se está viendo.
        rt.update(|s, tx| s.abrir(&k, tx));
        for _ in 0..60 {
            cuadros(&mut rt, 1);
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(sin_leer(rt.state().barra.fila_de(&k).unwrap()));
        rt.state_mut().avisos.al_frente = true;
        hasta(&mut rt, &k, "visto", |r| !r.unread);
        // Marcarlo como no leído mientras está abierto se respeta.
        del_menu(&mut rt, &k, &["Mark unread"]);
        hasta(&mut rt, &k, "sin leer otra vez", sin_leer);
        for _ in 0..100 {
            cuadros(&mut rt, 1);
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(sin_leer(rt.state().barra.fila_de(&k).unwrap()));
        // Irse y volver lo da por visto.
        rt.update(|s, tx| {
            s.activo = None;
            tx.request_poll();
        });
        cuadros(&mut rt, 3);
        rt.update(|s, tx| s.abrir(&k, tx));
        hasta(&mut rt, &k, "visto al volver", |r| !r.unread);
    }
}
