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
    Accion, CANTIDAD, Copia, Deshacer, HORA, Hace, Que, Quien, RENOMBRAR, Renglon, enlace_de,
    menu_de_copias, menu_de_fila, menu_de_pausa, menu_de_titulo,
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
    let menu = |f: fn(&mut Row)| dicen(&menu_de_fila(&fila(f), Quien::default()));
    let final_ = [
        "-Rename…",
        "Regenerate title",
        "-Copy link",
        "Copy other",
        "-Archive",
        "Delete…",
    ];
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
            "Regenerate title",
            "-Copy link",
            "Copy other",
            "-Archive (off)",
            "Delete…"
        ]
    );
    // En una búsqueda no se renombra; una sesión que solo mira no hace nada.
    let hallada = Quien {
        hallada: true,
        ..Quien::default()
    };
    let hallada = menu_de_fila(&fila(|_| {}), hallada);
    assert!(dicen(&hallada).contains(&"-Rename… (off)".to_string()));
    let solo_mira = Quien {
        solo_mira: true,
        ..Quien::default()
    };
    // Copiar no cambia nada: se puede siempre.
    let puede: Vec<_> = menu_de_fila(&fila(|_| {}), solo_mira)
        .into_iter()
        .filter(|r| !r.apagado)
        .map(|r| r.dice)
        .collect();
    assert_eq!(puede, ["Copy link", "Copy other"]);
    // Mientras el servidor piensa otro título no se le pide otro.
    assert!(menu(|r| r.retitling = true).contains(&"Regenerating… (off)".to_string()));
}

#[test]
fn el_menu_del_titulo_es_el_de_t3_con_dibujos() {
    let abierto = Quien {
        abierto: true,
        ..Quien::default()
    };
    let m = menu_de_titulo(&fila(|_| {}), abierto, Some("riego"));
    assert_eq!(
        dicen(&m),
        [
            "New thread on riego",
            "Pin thread",
            "Settle thread",
            "Snooze",
            "-Rename thread",
            "Regenerate title",
            "Mark unread",
            "-Copy link",
            "Copy other",
            "-Archive thread",
            "Delete"
        ]
    );
    assert!(m.iter().all(|r| r.dibujo.is_some()));
    assert_eq!((&*m[1].detalle, &*m[2].detalle), ("⇧⌘P", "⇧⌘S"));
    // En la fila los atajos se muestran solo si es la del hilo abierto.
    let atajos = |q| menu_de_fila(&fila(|_| {}), q)[0].detalle.clone();
    assert_eq!((&*atajos(abierto), &*atajos(Quien::default())), ("⇧⌘P", ""));
    assert_eq!(
        dicen(&menu_de_copias(true, false)),
        ["Thread ID", "-Branch", "Path"]
    );
    assert_eq!(dicen(&menu_de_copias(false, false)), ["Thread ID", "-Path"]);
}

#[test]
fn el_enlace_es_el_de_t3() {
    let key = |e: &str, t: &str| ThreadKey {
        environment: e.into(),
        thread: t.into(),
    };
    assert_eq!(
        enlace_de(&key("a1-b_2", "x.y z/ñ")),
        "https://app.t3.codes/threads/a1-b_2/x%2Ey%20z%2F%C3%B1"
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

/// Con un hilo que trabaja en una copia aparte.
fn con_copia() -> Banco {
    let mut rt = con_lista();
    rt.update(|s, _| {
        let mut lado = (*s.barra.lado).clone();
        let fila = Arc::make_mut(&mut lado.shelves[1].rows[1]);
        fila.worktree = Some("/tmp/atlas-read".into());
        s.congelar(Arc::new(lado));
    });
    cuadros(&mut rt, 2);
    rt
}
const EN_COPIA: &str = "Which colour should the header use?";

/// Abre un hilo de la lista inventada.
fn abierto(rt: &mut Banco, titulo: &str) -> ThreadKey {
    let k = de(rt, titulo);
    clic(rt, &barra::clave(&k));
    assert_eq!(rt.state().activo.as_ref(), Some(&k));
    k
}

#[test]
fn el_titulo_abre_su_menu_y_con_dos_clics_se_cambia() {
    let mut rt = con_lista();
    let k = abierto(&mut rt, "Approve the migration");
    clic(&mut rt, "titulo-hilo");
    assert!(hay(&rt, "menu-hilo"));
    elegir(&mut rt, "Pin thread");
    assert_eq!(contestar(&mut rt, Ok(())), (k.clone(), Accion::Fijar));
    // Dos clics seguidos en el mismo lugar.
    let (x, y) = centro(&rt, "titulo-hilo");
    for _ in 0..2 {
        rt.runtime_mut().pointer_move(x, y);
        rt.runtime_mut().pointer_down(x, y);
        rt.runtime_mut().pointer_up(x, y);
        cuadros(&mut rt, 1);
    }
    cuadros(&mut rt, 3);
    assert!(!hay(&rt, "menu-hilo") && !hay(&rt, "titulo-hilo"));
    // El campo está arriba y no en la fila.
    assert!(centro(&rt, RENOMBRAR).0 > rt.state().barra.ancho);
    for c in "Otro nombre".chars() {
        tecla(&mut rt, Key::Text(c.to_string()));
    }
    tecla(&mut rt, Key::Enter);
    let nuevo = Accion::Renombrar("Otro nombre".into());
    assert_eq!(pedidas(&rt), [nuevo]);
    assert!(hay(&rt, "titulo-hilo"));
}

#[test]
fn los_atajos_son_para_el_hilo_abierto() {
    let mut rt = con_lista();
    let mods = Mods {
        cmd: true,
        shift: true,
        ..Mods::default()
    };
    tecla_con(&mut rt, Key::Command('p'), mods);
    assert!(pedidas(&rt).is_empty());
    abierto(&mut rt, "Approve the migration");
    tecla_con(&mut rt, Key::Command('p'), mods);
    tecla_con(&mut rt, Key::Command('s'), mods);
    assert_eq!(pedidas(&rt), [Accion::Fijar, Accion::Cerrar]);
}

#[test]
fn copiar_lo_que_el_hilo_tiene() {
    let mut rt = con_copia();
    let k = de(&rt, EN_COPIA);
    clic_derecho(&mut rt, &k);
    elegir(&mut rt, "Copy other");
    assert!(hay(&rt, "menu-copias"));
    elegir(&mut rt, "Path");
    assert!(!hay(&rt, "menu-hilo"));
    assert_eq!(falla(&rt), None);
    // Sin copia propia y sin conocer el proyecto no hay ruta.
    let k = de(&rt, "Approve the migration");
    clic_derecho(&mut rt, &k);
    elegir(&mut rt, "Copy other");
    elegir(&mut rt, "Path");
    assert_eq!(falla(&rt).map(|f| f.0), Some("Path unavailable"));
}

#[test]
fn borrar_pide_confirmacion_y_pasa_al_que_sigue() {
    let mut rt = con_lista();
    let k = abierto(&mut rt, "Approve the migration");
    clic(&mut rt, "titulo-hilo");
    elegir(&mut rt, "Delete");
    assert!(hay(&rt, "borrar-dialogo") && pedidas(&rt).is_empty());
    // Escape es la respuesta segura.
    tecla(&mut rt, Key::Escape);
    assert!(!hay(&rt, "borrar-dialogo") && pedidas(&rt).is_empty());
    clic(&mut rt, "titulo-hilo");
    elegir(&mut rt, "Delete");
    clic(&mut rt, "borrar-si");
    assert!(!hay(&rt, "borrar-dialogo"));
    // Si el servidor dice que no, sigue ahí.
    contestar(&mut rt, Err("The thread is busy right now."));
    assert_eq!(falla(&rt).map(|f| f.0), Some("Failed to delete thread"));
    assert_eq!(rt.state().activo.as_ref(), Some(&k));
    clic(&mut rt, "titulo-hilo");
    elegir(&mut rt, "Delete");
    clic(&mut rt, "borrar-si");
    assert_eq!(contestar(&mut rt, Ok(())), (k.clone(), Accion::Borrar));
    let ahora = rt.state().activo.clone();
    assert!(ahora.is_some() && ahora != Some(k.clone()));
    assert!(!rt.state().hilos.iter().any(|a| a.key == k));
}

#[test]
fn si_la_copia_queda_sola_pregunta_que_hacer_con_ella() {
    let copia = Copia {
        proyecto: "p".into(),
        ruta: "/tmp/atlas-read".into(),
    };
    for (sola, si) in [(false, false), (true, false), (true, true)] {
        let mut rt = con_copia();
        let k = de(&rt, EN_COPIA);
        clic_derecho(&mut rt, &k);
        elegir(&mut rt, "Delete…");
        clic(&mut rt, "borrar-si");
        assert_eq!(pedidas(&rt), [Accion::Huerfana(copia.clone())]);
        rt.state_mut().acciones.contestar_si(Ok(sola));
        rt.update(|_, tx| tx.request_poll());
        cuadros(&mut rt, 3);
        assert_eq!(hay(&rt, "borrar-dialogo"), sola);
        if sola {
            clic(&mut rt, if si { "borrar-si" } else { "borrar-no" });
        }
        // El hilo se borra igual; la copia, solo si se dijo que sí.
        assert_eq!(contestar(&mut rt, Ok(())).1, Accion::Borrar);
        let queda = match si {
            true => vec![Accion::BorrarCopia(copia.clone())],
            false => Vec::new(),
        };
        assert_eq!(pedidas(&rt), queda);
    }
}

#[test]
fn otro_titulo_dice_como_termino() {
    for (como, dice) in [
        ("failed", Some("Failed to regenerate thread title")),
        ("unchanged", Some("Title kept")),
        ("renamed", None),
    ] {
        let mut rt = con_lista();
        let k = de(&rt, "Approve the migration");
        clic_derecho(&mut rt, &k);
        elegir(&mut rt, "Regenerate title");
        assert_eq!(contestar(&mut rt, Ok(())).1, Accion::Retitular);
        assert_eq!(falla(&rt), None);
        let mut lado = (*rt.state().barra.lado).clone();
        let fila = Arc::make_mut(&mut lado.shelves[1].rows[0]);
        fila.retitled = Some(t3_state::sidebar::Retitled {
            request: "r1".into(),
            status: como.into(),
            message: None,
        });
        rt.update(|s, tx| {
            s.congelar(Arc::new(lado));
            tx.request_poll();
        });
        cuadros(&mut rt, 3);
        assert_eq!(falla(&rt).map(|f| f.0), dice, "{como}");
    }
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
    assert_eq!(mirado(&rt), "Delete…");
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
fn pasar_al_hilo_de_al_lado_y_dar_la_vuelta() {
    let mut rt = con_lista();
    let hilos: Vec<_> = {
        let filas = rt.state().barra.filas.iter();
        filas
            .filter_map(barra::Fila::hilo)
            .map(|r| r.key.clone())
            .collect()
    };
    let cmd = Mods {
        cmd: true,
        shift: true,
        ..Mods::default()
    };
    let ctrl = Mods {
        ctrl: true,
        ..Mods::default()
    };
    let abierto = |rt: &Banco| rt.state().activo.clone().unwrap();
    rt.update(|s, tx| s.abrir(&hilos[0], tx));
    cuadros(&mut rt, 2);
    tecla_con(&mut rt, Key::Command(']'), cmd);
    assert_eq!(abierto(&rt), hilos[1]);
    tecla_con(&mut rt, Key::Tab, ctrl);
    assert_eq!(abierto(&rt), hilos[2]);
    tecla_con(
        &mut rt,
        Key::Tab,
        Mods {
            shift: true,
            ..ctrl
        },
    );
    tecla_con(&mut rt, Key::Command('{'), cmd);
    assert_eq!(abierto(&rt), hilos[0]);
    tecla_con(&mut rt, Key::Command('['), cmd);
    assert_eq!(Some(abierto(&rt)), hilos.last().cloned());
    tecla_con(&mut rt, Key::Command(']'), cmd);
    assert_eq!(abierto(&rt), hilos[0]);
    // Sin ⇧ sigue siendo volver al anterior.
    tecla_con(
        &mut rt,
        Key::Command('['),
        Mods {
            cmd: true,
            ..Mods::default()
        },
    );
    assert_eq!(Some(abierto(&rt)), hilos.last().cloned());
}

#[test]
fn lo_archivado_se_puede_deshacer_un_rato() {
    let mut rt = con_lista();
    let k = de(&rt, "Notes");
    clic(&mut rt, &barra::clave(&k));
    rt.update(|s, _| s.hacer_con(&k, Accion::Archivar));
    contestar(&mut rt, Ok(()));
    assert_eq!(rt.state().activo, None);
    clic(&mut rt, "hecho-deshacer");
    assert_eq!(pedidas(&rt), [Accion::Deshacer(Deshacer::Archivar)]);
    // Si el servidor no quiere, sigue archivado y no se lo muestra abierto.
    contestar(&mut rt, Err("no"));
    assert_eq!(rt.state().activo, None);
    rt.update(|s, _| s.hacer_con(&k, Accion::Archivar));
    contestar(&mut rt, Ok(()));
    rt.update(|s, tx| s.abrir(&k, tx));
    rt.update(|s, _| s.hacer_con(&k, Accion::Archivar));
    contestar(&mut rt, Ok(()));
    clic(&mut rt, "hecho-deshacer");
    contestar(&mut rt, Ok(()));
    assert_eq!(rt.state().activo.as_ref(), Some(&k));
    rt.update(|s, _| s.hacer_con(&k, Accion::Archivar));
    contestar(&mut rt, Ok(()));
    assert!(hay(&rt, "hecho-deshacer"));
    cuadros(&mut rt, 60 * 6);
    assert!(!hay(&rt, "hecho-deshacer"));
}

#[test]
fn cerrar_posponer_y_desfijar_se_deshacen_volviendo_a_como_estaba() {
    let mut rt = con_lista();
    let fijado = {
        let mut r = rt.state().barra.filas.iter().filter_map(barra::Fila::hilo);
        r.find(|r| r.pinned).unwrap().key.clone()
    };
    let cmd = Mods {
        cmd: true,
        ..Mods::default()
    };
    let hecho = |rt: &mut Banco, k: &ThreadKey, a: Accion| {
        rt.update(|s, _| s.hacer_con(k, a));
        contestar(rt, Ok(()));
        assert!(hay(rt, "hecho-deshacer"));
    };
    let cerrar = Deshacer::Cerrar {
        reabierto: None,
        fijado: true,
        pausa: None,
    };
    let desfijar = Deshacer::Desfijar { pausa: None };
    let posponer = Deshacer::Posponer { pausa: None };
    for (accion, vuelta) in [
        (Accion::Cerrar, cerrar),
        (Accion::Desfijar, desfijar),
        (Accion::Posponer(1), posponer),
    ] {
        hecho(&mut rt, &fijado, accion);
        assert_eq!(rt.state().acciones.se_puede_deshacer(), Some(vuelta));
        tecla_con(&mut rt, Key::Command('z'), cmd);
        assert_eq!(pedidas(&rt), [Accion::Deshacer(vuelta)]);
        assert!(!hay(&rt, "hecho-deshacer"));
        contestar(&mut rt, Ok(()));
        // Deshacer no se deshace.
        assert!(!hay(&rt, "hecho-deshacer"));
    }

    // Lo que se haga después con ese hilo gana; con otro, no lo toca.
    let otro = de(&rt, "Notes");
    hecho(&mut rt, &fijado, Accion::Cerrar);
    rt.update(|s, _| s.hacer_con(&otro, Accion::Fijar));
    contestar(&mut rt, Ok(()));
    assert!(hay(&rt, "hecho-deshacer"));
    rt.update(|s, _| s.hacer_con(&fijado, Accion::Reabrir));
    cuadros(&mut rt, 2);
    assert!(!hay(&rt, "hecho-deshacer"));
    contestar(&mut rt, Ok(()));
    // Aunque la segunda se pida antes de que conteste la primera.
    rt.update(|s, _| s.hacer_con(&fijado, Accion::Posponer(1)));
    rt.update(|s, _| s.hacer_con(&fijado, Accion::Fijar));
    contestar(&mut rt, Ok(()));
    assert!(!hay(&rt, "hecho-deshacer"));
    // Si no salió, no hay nada que deshacer.
    contestar(&mut rt, Ok(()));
    rt.update(|s, _| s.hacer_con(&otro, Accion::Cerrar));
    contestar(&mut rt, Err("no"));
    assert!(!hay(&rt, "hecho-deshacer"));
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
fn la_hora_de_posponer_se_escribe_como_se_eligio() {
    use crate::ajustes::Hora;
    for (hora, con_letras) in [(Hora::Doce, true), (Hora::Veinticuatro, false)] {
        let mut rt = con_lista();
        rt.update(|s, tx| s.preferir(|p| p.timestamp_format = hora, tx));
        let k = de(&rt, "Approve the migration");
        abrir_medida(&mut rt, &k);
        let escrita = rt
            .state()
            .acciones
            .medida
            .as_ref()
            .unwrap()
            .hora
            .text
            .clone();
        assert_eq!(escrita.ends_with('M'), con_letras, "{escrita}");
        // Tal como la propone, se acepta.
        clic(&mut rt, "pausa-si");
        assert_eq!(pedidas(&rt).len(), 1, "{escrita}");
    }
}

#[test]
fn los_textos_no_usan_palabras_prohibidas() {
    let malas = ["environment", "linked", "peer", "route"];
    let r = fila(|_| {});
    let mut dichos = dicen(&menu_de_fila(&r, Quien::default()));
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
    let m = menu_de_fila(&fila(|_| {}), Quien::default());
    let hace: Vec<_> = m.into_iter().map(|r| r.hace).collect();
    assert_eq!(
        hace,
        [
            Hace::Pedir(Accion::Fijar),
            Hace::Pausas,
            Hace::Pedir(Accion::Cerrar),
            Hace::Pedir(Accion::NoLeido),
            Hace::Renombrar,
            Hace::Pedir(Accion::Retitular),
            Hace::Copiar(Que::Enlace),
            Hace::Copias,
            Hace::Pedir(Accion::Archivar),
            Hace::Borrar,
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
        // Fijado y cerrado: deshacer lo deja fijado. Y sin fijar, vuelve a estarlo.
        del_menu(&mut rt, &k, &["Pin"]);
        hasta(&mut rt, &k, "fijado otra vez", |r| r.pinned);
        for (accion, dice) in [(Accion::Cerrar, "Settled"), (Accion::Desfijar, "Unpinned")] {
            rt.update(|s, _| s.hacer_con(&k, accion));
            esperar(&mut rt, dice, |rt| hay(rt, "hecho-deshacer"));
            hasta(&mut rt, &k, dice, |r| !r.pinned);
            clic(&mut rt, "hecho-deshacer");
            hasta(&mut rt, &k, "de vuelta fijado", |r| {
                r.section == Section::Pinned
            });
        }
        del_boton(&mut rt, &k, "soltar");
        hasta(&mut rt, &k, "sin fijar otra vez", |r| !r.pinned);
        rt.update(|s, _| s.hacer_con(&k, Accion::Posponer(s.ahora_ms() + 3_600_000)));
        hasta(&mut rt, &k, "pausado", |r| r.section == Section::Snoozed);
        esperar(&mut rt, "deshacer la pausa", |rt| hay(rt, "hecho-deshacer"));
        clic(&mut rt, "hecho-deshacer");
        hasta(&mut rt, &k, "sin pausa", |r| r.section == Section::Active);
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
            rt.state().barra.fila_de(&k).is_none() && hay(rt, "hecho-deshacer")
        });
        clic(&mut rt, "hecho-deshacer");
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

    /// Un hilo en el proyecto de esa carpeta, con copia de trabajo propia si `rama` dice de cuál.
    fn hilo_en(server: &Server, carpeta: &std::path::Path, rama: Option<&str>) -> String {
        use t3_actions::{Message, Selection, Workspace};
        let p = server
            .add_project(&carpeta.to_string_lossy(), true)
            .unwrap();
        let mut nuevo = server
            .new_thread(
                &server.config().unwrap(),
                &p.row,
                Some(&Selection::new("guion", "guion")),
                0,
            )
            .unwrap();
        assert_eq!(
            nuevo.selection.instance, "guion",
            "contestaría uno de verdad"
        );
        nuevo.runtime_mode = RuntimeMode::FullAccess;
        nuevo.workspace = match rama {
            Some(base) => Workspace::Worktree {
                base: base.into(),
                from_origin: false,
            },
            None => Workspace::Project,
        };
        let m = Message::new("guion\ndi Hola.\nfin");
        server.launch(&nuevo, Some(&m)).unwrap();
        nuevo.id
    }

    /// Un repositorio nuevo, con un commit en `main`.
    fn repositorio() -> std::path::PathBuf {
        let raiz = casa().join(format!("repo-{}", t3_wire::new_id()));
        std::fs::create_dir_all(&raiz).unwrap();
        for args in [
            &["init", "-q", "-b", "main"][..],
            &[
                "-c",
                "user.name=Ana",
                "-c",
                "user.email=ana@example.com",
                "commit",
                "-q",
                "--allow-empty",
                "-m",
                "Uno",
            ],
        ] {
            let git = std::process::Command::new("git")
                .arg("-C")
                .arg(&raiz)
                .args(args)
                .status();
            assert!(git.unwrap().success());
        }
        raiz
    }

    #[test]
    #[ignore = "necesita un servidor de prueba"]
    fn en_vivo_borrar_un_hilo() {
        let (mut rt, server, k) = con_hilo();
        rt.update(|s, tx| s.abrir(&k, tx));
        cuadros(&mut rt, 3);
        del_menu(&mut rt, &k, &["Delete…"]);
        clic(&mut rt, "borrar-no");
        assert!(!hay(&rt, "borrar-dialogo"));
        del_menu(&mut rt, &k, &["Delete…"]);
        clic(&mut rt, "borrar-si");
        esperar(&mut rt, "que se borre", |rt| {
            assert_eq!(falla(rt), None);
            rt.state().barra.fila_de(&k).is_none()
        });
        assert_ne!(rt.state().activo.as_ref(), Some(&k));
        let lista = server.shell().unwrap();
        let mut hilos = lista["threads"].as_array().unwrap().iter();
        assert!(!hilos.any(|t| t["id"] == *k.thread));
    }

    /// La copia de trabajo que solo usaba el hilo: se pregunta, y se queda o se va según lo elegido.
    #[test]
    #[ignore = "necesita un servidor de prueba"]
    fn en_vivo_borrar_un_hilo_con_su_copia() {
        let (mut rt, server, uno) = con_hilo();
        let repo = repositorio();
        for se_va in [false, true] {
            let k = ThreadKey {
                environment: uno.environment.clone(),
                thread: hilo_en(&server, &repo, Some("main")).into(),
            };
            hasta(&mut rt, &k, "la copia", |r| {
                r.worktree.is_some() && r.can.unread
            });
            let copia = rt.state().barra.fila_de(&k).unwrap().worktree.clone();
            let copia = std::path::PathBuf::from(copia.unwrap());
            assert!(copia.is_dir());
            del_menu(&mut rt, &k, &["Delete…"]);
            clic(&mut rt, "borrar-si");
            esperar(&mut rt, "la segunda pregunta", |rt| {
                assert_eq!(falla(rt), None);
                hay(rt, "borrar-dialogo")
            });
            clic(&mut rt, if se_va { "borrar-si" } else { "borrar-no" });
            esperar(&mut rt, "que se borre", |rt| {
                assert_eq!(falla(rt), None);
                rt.state().barra.fila_de(&k).is_none()
            });
            if se_va {
                esperar(&mut rt, "que se vaya la copia", |rt| {
                    assert_eq!(falla(rt), None);
                    !copia.exists()
                });
            } else {
                assert!(copia.is_dir(), "la copia se queda");
            }
        }
    }

    #[test]
    #[ignore = "necesita un servidor de prueba"]
    fn en_vivo_otro_titulo_y_atajos() {
        let (mut rt, _server, k) = con_hilo();
        del_menu(&mut rt, &k, &["Rename…"]);
        escribir_nombre(&mut rt, "Lo escribí yo");
        tecla(&mut rt, Key::Enter);
        hasta(&mut rt, &k, "el nombre", |r| r.title == "Lo escribí yo");
        // El título lo escribe el agente de guion: siempre el mismo.
        del_menu(&mut rt, &k, &["Regenerate title"]);
        hasta(&mut rt, &k, "otro título", |r| {
            r.title == "Título del guion" && !r.retitling
        });
        rt.update(|s, tx| s.abrir(&k, tx));
        cuadros(&mut rt, 3);
        let atajo = |rt: &mut Banco, letra| {
            let mods = Mods {
                cmd: true,
                shift: true,
                ..Mods::default()
            };
            rt.runtime_mut().key(KeyEvent {
                key: Key::Command(letra),
                mods,
            });
            cuadros(rt, 3);
        };
        atajo(&mut rt, 'p');
        hasta(&mut rt, &k, "fijado", |r| r.pinned);
        atajo(&mut rt, 'p');
        hasta(&mut rt, &k, "sin fijar", |r| !r.pinned);
        atajo(&mut rt, 's');
        hasta(&mut rt, &k, "cerrado", |r| r.section == Section::Settled);
        // Cerrado el que se ve, se pasa a otro.
        assert_ne!(rt.state().activo.as_ref(), Some(&k));
        rt.update(|s, tx| s.abrir(&k, tx));
        cuadros(&mut rt, 3);
        atajo(&mut rt, 's');
        hasta(&mut rt, &k, "reabierto", |r| r.section == Section::Active);
    }

    /// Rama y cambios los cuenta el servidor.
    #[test]
    #[ignore = "necesita un servidor de prueba"]
    fn en_vivo_el_panel_dice_rama_y_cambios() {
        let (mut rt, server, uno) = con_hilo();
        let repo = repositorio();
        let k = ThreadKey {
            environment: uno.environment.clone(),
            thread: hilo_en(&server, &repo, None).into(),
        };
        std::fs::write(repo.join("nota.txt"), "una\ndos\n").unwrap();
        hasta(&mut rt, &k, "que conteste", |r| r.can.unread);
        rt.update(|s, tx| s.abrir(&k, tx));
        let dice = |rt: &Banco, que: &str| {
            let todos = rt.runtime().elements();
            todos.iter().any(|e| e.text.as_deref() == Some(que))
        };
        esperar(&mut rt, "la rama y los cambios", |rt| {
            dice(rt, "main") && dice(rt, "+2")
        });
        // En el filtro está su proyecto, y elegirlo deja solo este hilo.
        clic(&mut rt, "filtrar");
        let nombre = repo.file_name().unwrap().to_string_lossy().into_owned();
        esperar(&mut rt, "el proyecto", |rt| {
            rt.state().filtro.todos.iter().any(|p| p.nombre == nombre)
        });
        crate::pruebas_compositor::escribir(&mut rt, &nombre);
        tecla(&mut rt, Key::Enter);
        cuadros(&mut rt, 3);
        let filas = rt.state().barra.filas.iter().filter_map(barra::Fila::hilo);
        let claves: Vec<_> = filas.map(|r| r.key.clone()).collect();
        assert_eq!(claves, [k]);
    }
}

#[test]
fn se_pregunta_antes_solo_si_se_eligio() {
    let mut rt = con_lista();
    let k = de(&rt, "Notes");
    let soltar = format!("soltar-{}", barra::clave(&k));
    rt.update(|s, tx| s.preferir(|p| p.confirm_thread_unpin = true, tx));
    clic(&mut rt, &soltar);
    assert!(hay(&rt, "desfijar-dialogo") && pedidas(&rt).is_empty());
    clic(&mut rt, "desfijar-no");
    assert!(!hay(&rt, "desfijar-dialogo") && pedidas(&rt).is_empty());
    clic(&mut rt, &soltar);
    clic(&mut rt, "desfijar-si");
    assert_eq!(pedidas(&rt), [Accion::Desfijar]);
    // Borrar sin preguntar.
    let mut rt = con_lista();
    let k = de(&rt, "Approve the migration");
    rt.update(|s, tx| s.preferir(|p| p.confirm_thread_delete = false, tx));
    clic_derecho(&mut rt, &k);
    elegir(&mut rt, "Delete…");
    assert!(!hay(&rt, "borrar-dialogo"));
    assert_eq!(pedidas(&rt), [Accion::Borrar]);
}
