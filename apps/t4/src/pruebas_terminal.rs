//! Las terminales, sin ventana.

use opencode_feature_terminal_surface::grid::SCREEN_KEY;
use rune::{Key, Mods};

use crate::compositor::ESCRIBIR;
use crate::medir::Banco;
use crate::pruebas::{clic, cuadros, hay, tecla};
use crate::pruebas_compositor::{abierta, con, hilo};
use crate::terminales::{NO, ficha};

const CMD: Mods = Mods {
    cmd: true,
    ..Mods::NONE
};

fn foco(rt: &mut Banco) -> Option<String> {
    let mut donde = None;
    rt.update(|_, tx| donde = tx.focused().map(str::to_owned));
    donde
}

fn ids(rt: &Banco) -> Vec<String> {
    let s = rt.state();
    s.cajon_abierto()
        .map(|(_, c)| c.ids.clone())
        .unwrap_or_default()
}

#[test]
fn el_cajon_se_abre_se_agrandan_y_se_cierran_preguntando() {
    let mut rt = abierta(hilo(&[]));
    let alto = |rt: &Banco| rt.runtime().find("compositor").unwrap().1;
    let antes = alto(&rt);
    con(&mut rt, Key::Command('j'), CMD);
    cuadros(&mut rt, 2);
    assert!(hay(&rt, "terminal-cajon") && !hay(&rt, "terminal-lista"));
    assert_eq!(ids(&rt), ["term-1"]);
    // El compositor sube con su animación.
    cuadros(&mut rt, 90);
    assert!((antes - alto(&rt) - 280.0).abs() < 1.0, "el chat se achica");

    clic(&mut rt, "terminal-nueva");
    clic(&mut rt, "terminal-nueva");
    assert_eq!(ids(&rt), ["term-1", "term-2", "term-3"]);
    assert!(hay(&rt, "terminal-lista") && !hay(&rt, "terminal-botones"));
    clic(&mut rt, "terminal-term-1");
    let se_ve = |rt: &Banco| rt.state().terminal_a_la_vista();
    let key = rt.state().activo.clone().unwrap();
    assert_eq!(se_ve(&rt), Some(ficha(&(key, "term-1".into()))));

    // La respuesta segura tiene el foco, y ningún atajo actúa detrás.
    clic(&mut rt, "terminal-cerrar");
    cuadros(&mut rt, 2);
    assert_eq!(foco(&mut rt).as_deref(), Some(NO));
    con(&mut rt, Key::Command('j'), CMD);
    assert!(hay(&rt, "terminal-cajon"));
    // Enter contesta lo que tiene el foco: que no.
    for sale in [Key::Enter, Key::Escape] {
        tecla(&mut rt, sale);
        cuadros(&mut rt, 30);
        assert!(rt.state().term.cerrar.is_none());
        assert_eq!(ids(&rt).len(), 3);
        clic(&mut rt, "terminal-cerrar");
    }
    tecla(&mut rt, Key::Tab);
    tecla(&mut rt, Key::Enter);
    cuadros(&mut rt, 30);
    assert_eq!(ids(&rt).len(), 2, "con Tab se llega a Confirm");
    for _ in 0..2 {
        clic(&mut rt, "terminal-cerrar");
        clic(&mut rt, "cerrar-terminal-si");
        cuadros(&mut rt, 2);
    }
    assert!(!hay(&rt, "terminal-cajon"));
    assert_eq!(foco(&mut rt).as_deref(), Some(ESCRIBIR));
}

#[test]
fn lo_que_se_abre_no_se_tapa_entre_si() {
    let mut rt = abierta(hilo(&[]));
    let medida = |rt: &mut Banco, ancho: f32, alto: f32| {
        rt.resize((ancho, alto), 1.0).unwrap();
        cuadros(rt, 4);
    };
    medida(&mut rt, 1280.0, 820.0);
    con(&mut rt, Key::Command('j'), CMD);
    cuadros(&mut rt, 2);
    assert!(rt.state().ficha_al_costado());
    // Los detalles no caen sobre la terminal: con poco alto se abren encima, si se piden.
    medida(&mut rt, 1280.0, 480.0);
    assert!(hay(&rt, "terminal-cajon") && !rt.state().ficha_al_costado());
    con(&mut rt, Key::Command('j'), CMD);
    cuadros(&mut rt, 2);
    assert!(rt.state().ficha_al_costado());

    // En una ventana angosta el panel va en lugar del chat, y pedir la terminal lo vuelve a mostrar.
    medida(&mut rt, 700.0, 600.0);
    rt.update(|s, tx| s.abrir_panel(true, tx));
    cuadros(&mut rt, 2);
    assert!(hay(&rt, "panel-derecho") && !hay(&rt, "chat") && !hay(&rt, "panel-entero"));
    con(&mut rt, Key::Command('j'), CMD);
    cuadros(&mut rt, 2);
    assert!(hay(&rt, "chat") && hay(&rt, "terminal-cajon") && !hay(&rt, "panel-derecho"));
    // Con la terminal ya abierta detrás del panel, la muestra en vez de cerrarla.
    rt.update(|s, tx| s.abrir_panel(true, tx));
    cuadros(&mut rt, 2);
    con(&mut rt, Key::Command('j'), CMD);
    cuadros(&mut rt, 2);
    assert!(hay(&rt, "terminal-cajon"));
    medida(&mut rt, 1280.0, 820.0);
    rt.update(|s, tx| s.abrir_panel(true, tx));
    cuadros(&mut rt, 2);
    assert!(hay(&rt, "chat") && hay(&rt, "panel-derecho") && hay(&rt, "panel-entero"));
}

/// Con el panel en el lugar del chat no se escribe a ciegas, y buscar lo vuelve a mostrar.
#[test]
fn no_se_escribe_en_un_chat_tapado() {
    let mut rt = abierta(hilo(&[]));
    rt.resize((700.0, 600.0), 1.0).unwrap();
    crate::pruebas_compositor::escribir(&mut rt, "a");
    rt.update(|s, tx| s.abrir_panel(true, tx));
    cuadros(&mut rt, 2);
    tecla(&mut rt, Key::Text("b".into()));
    assert_eq!(crate::pruebas_compositor::escrito(&rt), "a");
    con(&mut rt, Key::Command('f'), CMD);
    assert!(hay(&rt, "chat") && !hay(&rt, "panel-derecho"));
    tecla(&mut rt, Key::Text("c".into()));
    assert_eq!(crate::pruebas_compositor::escrito(&rt), "a");
    assert_eq!(rt.state().buscar.abierta.as_ref().unwrap().que(), "c");
}

/// Al volver a un hilo el teclado va a donde se había escrito por última vez.
#[test]
fn el_teclado_vuelve_a_la_terminal_del_hilo() {
    let mut rt = abierta(hilo(&[]));
    let este = rt.state().activo.clone().unwrap();
    let mut otro = este.clone();
    otro.thread = "otro".into();
    // Sin servidor la terminal no llega a mostrarse: se mira a cuál iría.
    let ida_y_vuelta = |rt: &mut Banco| {
        rt.update(|s, tx| s.abrir(&otro, tx));
        cuadros(rt, 2);
        let mut va = (true, false);
        rt.update(|s, tx| {
            va.0 = s.volver_a_la_terminal(tx);
            s.abrir(&este, tx);
            va.1 = s.volver_a_la_terminal(tx);
        });
        cuadros(rt, 2);
        va
    };
    assert_eq!(ida_y_vuelta(&mut rt), (false, false));
    con(&mut rt, Key::Command('j'), CMD);
    assert_eq!(ida_y_vuelta(&mut rt), (false, true));
    rt.update(|_, tx| tx.focus(ESCRIBIR, false));
    cuadros(&mut rt, 2);
    assert_eq!(ida_y_vuelta(&mut rt), (false, false));
}

#[test]
fn lo_que_recien_empezo_no_recibe_otro_comando() {
    let mut rt = abierta(hilo(&[]));
    for _ in 0..2 {
        rt.update(|s, tx| s.correr_en_terminal("sleep 60", tx));
        cuadros(&mut rt, 2);
    }
    assert_eq!(ids(&rt), ["term-1", "term-2"]);
}

fn pantalla(rt: &Banco) -> Option<String> {
    let pane = &rt.state().term.superficie;
    let ficha = rt.state().terminal_a_la_vista()?;
    let mut todas = pane.workspaces.values().flat_map(|w| &w.tabs);
    let t = todas.find(|t| t.id == ficha)?;
    let filas = &t.session.snapshot().screen_rows;
    let dice: Vec<_> = filas.iter().map(|f| f.text.trim_end().to_owned()).collect();
    Some(dice.join("\n"))
}

fn dice(rt: &Banco, que: &str) -> bool {
    pantalla(rt).is_some_and(|p| p.lines().any(|l| l == que))
}

fn escribir(rt: &mut Banco, que: &str) {
    for c in que.chars() {
        tecla(rt, Key::Text(c.to_string()));
    }
    tecla(rt, Key::Enter);
}

/// El servidor se corta y vuelve sin ninguna terminal: la que se veía sigue ahí, con otro programa,
/// y nada de lo que se teclea va a parar al chat. `T4_CORTAR` y `T4_LEVANTAR` son los comandos.
#[test]
#[ignore = "corta un servidor de prueba"]
fn la_terminal_vuelve_despues_de_un_corte() {
    use crate::pruebas::con_servidor::{abrir, abrir_en, casa, de, esperar, hilo_de_guion, orden};
    let (servidor, hilo) = hilo_de_guion(&casa());
    let mut rt = abrir_en(&casa());
    esperar(&mut rt, "el hilo", |rt| de(rt, &hilo.id).is_some());
    let key = de(&rt, &hilo.id).unwrap();
    abrir(&mut rt, &key);
    if !hay(&rt, "terminal-cajon") {
        con(&mut rt, Key::Command('j'), CMD);
    }
    esperar(&mut rt, "la terminal", |rt| {
        pantalla(rt).is_some_and(|p| !p.trim().is_empty())
    });
    let antes = ids(&rt);
    escribir(&mut rt, "marca=$((40+2)); echo hay-$marca");
    esperar(&mut rt, "lo que contesta", |rt| dice(rt, "hay-42"));

    orden("T4_CORTAR");
    for _ in 0..60 {
        cuadros(&mut rt, 1);
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert_eq!(foco(&mut rt).as_deref(), Some(SCREEN_KEY));
    escribir(&mut rt, "echo en-el-corte");
    orden("T4_LEVANTAR");
    let desde = std::time::Instant::now();
    // La variable se fue con el programa de antes.
    while !dice(&rt, "hay-") {
        assert!(desde.elapsed().as_secs() < 40, "{:?}", pantalla(&rt));
        escribir(&mut rt, "echo hay-$marca");
        for _ in 0..50 {
            cuadros(&mut rt, 1);
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        assert_eq!(foco(&mut rt).as_deref(), Some(SCREEN_KEY));
    }
    assert_eq!(ids(&rt), antes);
    assert_eq!(crate::pruebas_compositor::escrito(&rt), "");
    escribir(&mut rt, "exit");
    esperar(&mut rt, "que se cierre", |rt| ids(rt).len() < antes.len());
    servidor.archive(&hilo.id).ok();
}

/// Al arrancar con el cajón abierto se sigue escribiendo en la terminal.
#[test]
#[ignore = "necesita un servidor de prueba"]
fn al_arrancar_el_teclado_vuelve_a_la_terminal() {
    use crate::pruebas::con_servidor::{abrir, abrir_en, casa, de, esperar, hilo_de_guion};
    let casa = casa();
    let (servidor, hilo) = hilo_de_guion(&casa);
    let mut rt = abrir_en(&casa);
    esperar(&mut rt, "el hilo", |rt| de(rt, &hilo.id).is_some());
    let key = de(&rt, &hilo.id).unwrap();
    abrir(&mut rt, &key);
    if !hay(&rt, "terminal-cajon") {
        con(&mut rt, Key::Command('j'), CMD);
    }
    let lista = |rt: &Banco| pantalla(rt).is_some_and(|p| !p.trim().is_empty());
    esperar(&mut rt, "la terminal", lista);
    rt.update(|s, _| s.guardar_ya());
    drop(rt);
    let mut rt = abrir_en(&casa);
    esperar(&mut rt, "la terminal otra vez", lista);
    assert_eq!(foco(&mut rt).as_deref(), Some(SCREEN_KEY));
    escribir(&mut rt, "echo al-$((40+2))");
    esperar(&mut rt, "lo que contesta", |rt| dice(rt, "al-42"));
    let antes = ids(&rt).len();
    escribir(&mut rt, "exit");
    esperar(&mut rt, "que se cierre", |rt| ids(rt).len() < antes);
    servidor.archive(&hilo.id).ok();
}

/// Contra un servidor de prueba: escribir, cambiar de tamaño, volver a mirarla y que termine.
#[test]
#[ignore = "necesita un servidor de prueba"]
fn una_terminal_en_el_servidor() {
    use crate::pruebas::con_servidor::{abrir, abrir_en, casa, de, esperar, hilo_de_guion};
    let (servidor, hilo) = hilo_de_guion(&casa());
    let mut rt = abrir_en(&casa());
    esperar(&mut rt, "el hilo", |rt| de(rt, &hilo.id).is_some());
    let key = de(&rt, &hilo.id).unwrap();
    abrir(&mut rt, &key);

    con(&mut rt, Key::Command('j'), CMD);
    esperar(&mut rt, "el teclado", |rt| {
        rt.state().terminal_a_la_vista().is_some()
            && pantalla(rt).is_some_and(|p| !p.trim().is_empty())
    });
    assert_eq!(foco(&mut rt).as_deref(), Some(SCREEN_KEY));
    escribir(
        &mut rt,
        "echo hola-$((40+2)); basename \"$T3CODE_PROJECT_ROOT\" | wc -l | tr -d ' '",
    );
    esperar(&mut rt, "lo que contesta", |rt| {
        dice(rt, "hola-42") && dice(rt, "1")
    });

    // Los atajos de la app no llegan al programa, y los demás sí.
    con(&mut rt, Key::Command('w'), CMD);
    esperar(&mut rt, "la pregunta", |rt| {
        hay(rt, "cerrar-terminal-dialogo")
    });
    tecla(&mut rt, Key::Escape);
    esperar(&mut rt, "que se vaya", |rt| {
        !hay(rt, "cerrar-terminal-dialogo")
    });
    esperar(&mut rt, "el teclado de vuelta", |rt| {
        !rt.state().term.escribe_en_otro
    });
    con(&mut rt, Key::Command('k'), CMD);
    esperar(&mut rt, "la pantalla limpia", |rt| !dice(rt, "hola-42"));
    escribir(&mut rt, "echo hola-$((40+2))");
    esperar(&mut rt, "lo que contesta", |rt| dice(rt, "hola-42"));

    // El botón de un bloque de código usa esta cuando está libre; con algo corriendo, abre otra.
    let ocupada = |rt: &Banco| {
        let s = rt.state();
        let (key, c) = s.cajon_abierto().unwrap();
        s.ocupada(key, &c.ids[0])
    };
    esperar(&mut rt, "que se libere", |rt| !ocupada(rt));
    rt.update(|s, tx| s.correr_en_terminal("echo corri-$((1+1)); sleep 60", tx));
    esperar(&mut rt, "lo que corre", |rt| dice(rt, "corri-2"));
    assert_eq!(ids(&rt).len(), 1);
    rt.update(|s, tx| s.correr_en_terminal("echo otra-$((1+2))", tx));
    esperar(&mut rt, "la nueva", |rt| dice(rt, "otra-3"));
    assert_eq!(ids(&rt).len(), 2);
    escribir(&mut rt, "exit");
    esperar(&mut rt, "que se cierre", |rt| ids(rt).len() == 1);
    con(
        &mut rt,
        Key::Text("c".into()),
        Mods {
            ctrl: true,
            ..Mods::NONE
        },
    );
    esperar(&mut rt, "que se libere", |rt| !ocupada(rt));

    // El programa se entera del tamaño de la ventana.
    let filas = |rt: &Banco| {
        let w = &rt.state().term.superficie.workspaces;
        let t = w.values().flat_map(|w| &w.tabs).next().unwrap();
        t.session.snapshot().rows
    };
    let antes = filas(&rt);
    rt.update(|s, tx| {
        s.term.alto = 420.0;
        tx.request_poll();
    });
    esperar(&mut rt, "más renglones", |rt| filas(rt) > antes);
    let n = filas(&rt);
    escribir(&mut rt, "echo filas-$(stty size | cut -d' ' -f1)");
    esperar(&mut rt, "el tamaño", |rt| dice(rt, &format!("filas-{n}")));

    // Otra app la ve con lo que ya decía.
    let mut otra = abrir_en(&casa());
    esperar(&mut otra, "el hilo", |rt| de(rt, &hilo.id).is_some());
    abrir(&mut otra, &key);
    if !hay(&otra, "terminal-cajon") {
        con(&mut otra, Key::Command('j'), CMD);
    }
    esperar(&mut otra, "la historia", |rt| dice(rt, "hola-42"));
    assert_eq!(ids(&otra), ids(&rt));

    // Al terminar el programa se va de las dos.
    escribir(&mut rt, "exit");
    esperar(&mut rt, "que se cierre", |rt| !hay(rt, "terminal-cajon"));
    esperar(&mut otra, "que se cierre allá", |rt| {
        !hay(rt, "terminal-cajon")
    });
    servidor.archive(&hilo.id).ok();
}
