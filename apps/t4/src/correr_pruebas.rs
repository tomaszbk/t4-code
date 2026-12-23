//! Correr los comandos de una respuesta, sin ventana.

use std::time::{Duration, Instant};

use serde_json::json;

use crate::correr::{Estado, Llega, comando_de, de_terminal, mostrado};
use crate::medir::Banco;
use crate::pruebas::{clic, cuadros, hay, proyeccion};
use crate::pruebas_compositor::{abierta, hilo};

fn con_comandos(comandos: &[&str]) -> Banco {
    let bloques = comandos.iter().map(|c| format!("```bash\n{c}\n```\n\n"));
    let dice = format!("Corré esto:\n\n{}Y listo.", bloques.collect::<String>());
    let mut p = proyeccion(
        "h",
        json!([
            { "type": "user_message", "status": "completed", "messageId": "m-0", "text": "hola" },
            { "type": "assistant_message", "status": "completed", "messageId": "m-1", "text": dice },
        ]),
    );
    p.thread = hilo(&[]).thread;
    let mut rt = abierta(p);
    cuadros(&mut rt, 4);
    rt
}

/// El único bloque con algo.
fn suyo(rt: &Banco) -> u64 {
    let key = rt.state().activo.clone().unwrap();
    rt.state().corre.corriendo(&key).next().unwrap().0
}

fn dice(b: u64) -> (Estado, String) {
    mostrado(|m| {
        let d = &m.corridas[&b];
        (d.estado.clone(), d.renglones.texto.clone())
    })
}

fn llega(rt: &mut Banco, b: u64, que: Llega) {
    rt.update(|s, tx| {
        s.corre.llega(b, que);
        tx.request_poll();
    });
    cuadros(rt, 3);
}

#[test]
fn que_se_puede_correr() {
    let da = |c| comando_de(Some("bash"), c);
    assert_eq!(da("npm test -- --watch\n").unwrap(), "npm test -- --watch");
    assert_eq!(da("  ls \n").unwrap(), "ls");
    assert_eq!(comando_de(Some("ts"), "ls\n"), None);
    assert_eq!(comando_de(None, "ls\n"), None);
    // Varios van en orden, sin lo que no se corre.
    let varios = "# primero\ncd app # ahí\n\nnpm i\nnpm run dev &\necho ya\n";
    assert_eq!(da(varios).unwrap(), "cd app; npm i; npm run dev & echo ya");
    assert_eq!(da("echo A\\&\necho B\n").unwrap(), "echo A\\&; echo B");
    assert_eq!(da("echo A\\\\&\necho B\n").unwrap(), "echo A\\\\& echo B");
    assert_eq!(da("ls &&\n"), None);
    let entre_comillas = "echo \"a # b\" 'c # d' nix#x\n";
    assert_eq!(da(entre_comillas).unwrap(), entre_comillas.trim());
    for no in [
        "\n",
        "# nada\n",
        "ls \\\n",
        "ls \\\n  -l\n",
        "rm\u{202e}x\n",
        "ls\u{200b}\n",
        "ls\x1b[A\n",
        "echo 'a\nb'\n",
        "if true\nthen ls\nfi\n",
        "cat <<EOF\nhola\nEOF\n",
        "ls |\nwc\n",
        "f() {\nls\n}\n",
    ] {
        assert_eq!(da(no), None, "{no:?}");
    }
}

#[test]
fn se_ve_en_el_lugar_y_se_frena_desde_los_detalles() {
    let mut rt = con_comandos(&["npm run dev"]);
    assert!(hay(&rt, "correr") && !hay(&rt, "salida"));
    // El hilo es de esta PC: no hace falta elegir.
    assert!(!hay(&rt, "correr-aca"));
    clic(&mut rt, "correr");
    cuadros(&mut rt, 3);
    let b = suyo(&rt);
    assert!(hay(&rt, "salida") && hay(&rt, "frenar") && !hay(&rt, "correr"));
    assert!(!hay(&rt, "terminal-cajon"), "no abre la terminal");
    let en_detalles = format!("corre-{b:x}");
    assert!(hay(&rt, &en_detalles));

    let verde = "listo en \x1b[32mhttp://localhost:3000\x1b[0m\r\n\x1b[1A\x1b[2Ksirviendo\r\n";
    llega(&mut rt, b, Llega::Texto(verde.into()));
    assert_eq!(dice(b), (Estado::Corriendo, "sirviendo".into()));
    assert!(hay(&rt, "salida-texto"));

    clic(&mut rt, &format!("frenar-{b:x}"));
    cuadros(&mut rt, 3);
    assert_eq!(dice(b), (Estado::Frenado, "sirviendo".into()));
    assert!(!hay(&rt, &en_detalles) && hay(&rt, "salida") && hay(&rt, "correr"));
    // Lo que llegue tarde no lo revive.
    llega(&mut rt, b, Llega::Termino(Some(0)));
    assert_eq!(dice(b).0, Estado::Frenado);
    clic(&mut rt, "sacar-salida");
    cuadros(&mut rt, 3);
    assert!(!hay(&rt, "salida"));
}

#[test]
fn el_mismo_comando_dos_veces_corre_en_el_que_se_toca() {
    let mut rt = con_comandos(&["ls", "ls"]);
    clic(&mut rt, "correr");
    cuadros(&mut rt, 3);
    let b = suyo(&rt);
    llega(&mut rt, b, Llega::Texto("a\r\n".into()));
    llega(&mut rt, b, Llega::Termino(Some(2)));
    assert_eq!(dice(b), (Estado::Termino(Some(2)), "a".into()));
    assert_eq!(mostrado(|m| m.corridas.len()), 1);
}

#[test]
#[cfg(target_os = "macos")]
fn en_un_hilo_de_otra_pc_se_elige_donde() {
    let mut rt = con_comandos(&["echo aca-$((40+2))"]);
    rt.update(|s, _| s.corre.en_otra_pc = true);
    rt.update(|_, tx| tx.request_poll());
    cuadros(&mut rt, 3);
    assert!(hay(&rt, "correr") && hay(&rt, "correr-aca"));
    clic(&mut rt, "correr-aca");
    let termino = |_: &Banco| {
        mostrado(|m| (m.corridas.values()).any(|d| d.estado == Estado::Termino(Some(0))))
    };
    esperar(&mut rt, "que termine", termino);
    let d = mostrado(|m| m.corridas.values().next().unwrap().clone());
    assert_eq!(d.renglones.texto, "aca-42");
    assert_eq!(d.donde.as_deref(), Some("This PC"));
}

#[test]
fn que_otro_limpie_la_terminal_no_lo_frena() {
    let mut rt = con_comandos(&["ls"]);
    clic(&mut rt, "correr");
    cuadros(&mut rt, 3);
    let b = suyo(&rt);
    llega(&mut rt, b, Llega::Texto("uno\r\n".into()));
    llega(&mut rt, b, Llega::Limpia(String::new()));
    llega(&mut rt, b, Llega::Texto("dos\r\n".into()));
    assert_eq!(dice(b), (Estado::Corriendo, "dos".into()));
}

#[test]
fn los_colores_y_lo_que_escribe_mucho() {
    let mut rt = con_comandos(&["ls"]);
    clic(&mut rt, "correr");
    cuadros(&mut rt, 3);
    let b = suyo(&rt);
    let mut todo = String::new();
    for n in 0..2000 {
        todo.push_str(&format!("\x1b[31mrojo\x1b[0m {n}\r\n"));
    }
    llega(&mut rt, b, Llega::Texto(todo.into()));
    let r = mostrado(|m| m.corridas[&b].renglones.clone());
    assert!(r.texto.ends_with("rojo 1999") && !r.texto.contains("rojo 3\n"));
    assert_eq!(&r.texto[r.colores[0].0.clone()], "rojo");
    // Un renglón que no entra es uno solo, y se parte según el ancho.
    let largo = "x".repeat(500);
    llega(&mut rt, b, Llega::Texto(format!("{largo}\r\n").into()));
    assert!(dice(b).1.lines().any(|l| l == largo));
}

#[test]
fn las_terminales_de_un_comando_se_reconocen() {
    assert_eq!(de_terminal("t4-run-00000000000000ff-1a"), Some(255));
    assert_eq!(de_terminal("term-1"), None);
    assert_eq!(de_terminal("t4-run-x"), None);
}

fn esperar(rt: &mut Banco, que: &str, mut listo: impl FnMut(&Banco) -> bool) {
    let desde = Instant::now();
    while !listo(rt) {
        let va = mostrado(|m| {
            let todas = m.corridas.values();
            let una = todas.map(|d| (d.estado.clone(), d.renglones.texto.clone()));
            una.collect::<Vec<_>>()
        });
        assert!(desde.elapsed() < Duration::from_secs(12), "{que}: {va:?}");
        rt.update(|_, tx| tx.request_poll());
        cuadros(rt, 1);
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Con el shell de verdad de esta Mac.
#[test]
#[cfg(target_os = "macos")]
fn en_esta_pc() {
    let mut rt = abierta(hilo(&[]));
    let en = |rt: &mut Banco, b: u64, que: &str| {
        rt.update(|s, _| s.correr_aca(b, que));
    };
    en(
        &mut rt,
        1,
        "printf 'a\\nb\\n'; test -t 1 && echo terminal; sh -c 'exit 3'",
    );
    esperar(&mut rt, "que termine", |_| dice(1).0 != Estado::Corriendo);
    assert_eq!(dice(1), (Estado::Termino(Some(3)), "a\nb\nterminal".into()));

    let marca = std::env::temp_dir().join(format!("t4-correr-{}", std::process::id()));
    // Uno que no hace caso cuando se le cierra la terminal.
    let que = format!(
        "sh -c 'trap \"\" HUP TERM; echo $$ > {}; echo va; while :; do sleep 1; done'",
        marca.display()
    );
    en(&mut rt, 2, &que);
    esperar(&mut rt, "que arranque", |_| dice(2).1 == "va");
    let pid = std::fs::read_to_string(&marca).unwrap();
    std::fs::remove_file(&marca).unwrap();
    let vive = || {
        let mut c = std::process::Command::new("kill");
        let sale = c
            .args(["-0", pid.trim()])
            .stderr(std::process::Stdio::null());
        sale.status().unwrap().success()
    };
    assert!(vive());
    rt.update(|s, _| s.frenar(2));
    esperar(&mut rt, "que se vaya", |_| !vive());
    assert_eq!(dice(2).0, Estado::Frenado);
}

/// Contra un servidor de prueba: lo que escribe, con qué código sale, frenarlo, verlo desde otra
/// app y llevarlo al cajón.
#[test]
#[ignore = "necesita un servidor de prueba"]
fn comandos_en_vivo() {
    use crate::pruebas::con_servidor::{abrir, abrir_en, casa, de, hilo_de_guion};
    let (servidor, hilo) = hilo_de_guion(&casa());
    let mut rt = abrir_en(&casa());
    esperar(&mut rt, "el hilo", |rt| de(rt, &hilo.id).is_some());
    let key = de(&rt, &hilo.id).unwrap();
    abrir(&mut rt, &key);
    esperar(&mut rt, "poder", |_| mostrado(|m| m.alla.is_some()));
    rt.update(|s, _| s.correr_alla(1, "echo hola-$((40+2)); sh -c 'exit 7'"));
    esperar(&mut rt, "que termine", |_| dice(1).0 != Estado::Corriendo);
    assert_eq!(dice(1), (Estado::Termino(Some(7)), "hola-42".into()));

    rt.update(|s, _| s.correr_alla(2, "echo sigue; sleep 300"));
    esperar(&mut rt, "que escriba", |_| dice(2).1 == "sigue");
    let del_servidor = |rt: &Banco| {
        let hay = rt.state().terminales_de(&key);
        hay.iter().filter(|k| de_terminal(&k.id).is_some()).count()
    };
    esperar(&mut rt, "una sola", |rt| del_servidor(rt) == 1);
    assert!(rt.state().term.cajones.values().all(|c| c.ids.is_empty()));
    // La app se cierra y se abre: sigue corriendo, y se la encuentra.
    drop(rt);
    let mut rt = abrir_en(&casa());
    esperar(&mut rt, "el hilo", |rt| de(rt, &hilo.id).is_some());
    abrir(&mut rt, &key);
    esperar(&mut rt, "que aparezca", |rt| {
        rt.state().corre.corriendo(&key).count() == 1
            && mostrado(|m| {
                m.corridas
                    .get(&2)
                    .is_some_and(|d| d.renglones.texto == "sigue")
            })
    });
    rt.update(|s, _| s.frenar(2));
    esperar(&mut rt, "que se cierre allá", |rt| del_servidor(rt) == 0);
    assert_eq!(dice(2), (Estado::Frenado, "sigue".into()));

    rt.update(|s, _| s.correr_alla(3, "echo pide; read x; echo dio-$x; sleep 300"));
    esperar(&mut rt, "que pida", |_| dice(3).1 == "pide");
    rt.update(|s, tx| s.corrida_a_la_terminal(3, tx));
    esperar(&mut rt, "el cajón", |rt| {
        hay(rt, "terminal-cajon") && del_servidor(rt) == 1
    });
    cuadros(&mut rt, 20);
    assert_eq!(rt.state().corre.corriendo(&key).count(), 0);
    servidor.archive(&hilo.id).ok();
}

/// Se frena sin conexión: al volver, allá también termina. `T4_CORTAR` y `T4_LEVANTAR` cortan la red
/// sin apagar el servidor.
#[test]
#[ignore = "corta la conexión con un servidor de prueba"]
fn frenar_sin_conexion() {
    use crate::pruebas::con_servidor::{abrir, abrir_en, casa, de, hilo_de_guion, orden};
    let (servidor, hilo) = hilo_de_guion(&casa());
    let mut rt = abrir_en(&casa());
    esperar(&mut rt, "el hilo", |rt| de(rt, &hilo.id).is_some());
    let key = de(&rt, &hilo.id).unwrap();
    abrir(&mut rt, &key);
    esperar(&mut rt, "poder", |_| mostrado(|m| m.alla.is_some()));
    rt.update(|s, _| s.correr_alla(1, "echo va; sleep 300"));
    esperar(&mut rt, "que escriba", |_| dice(1).1 == "va");
    orden("T4_CORTAR");
    let desde = Instant::now();
    while desde.elapsed() < Duration::from_secs(1) {
        cuadros(&mut rt, 1);
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(dice(1).0, Estado::Corriendo, "un corte no lo termina");
    rt.update(|s, _| s.frenar(1));
    orden("T4_LEVANTAR");
    esperar(&mut rt, "que termine allá", |rt| {
        let hay = rt.state().terminales_de(&key);
        !hay.iter().any(|k| de_terminal(&k.id).is_some())
    });
    servidor.archive(&hilo.id).ok();
}

/// `T4_CAPTURAS=carpeta`.
#[test]
#[ignore = "guarda capturas"]
fn capturas() {
    use crate::devices_pruebas::guardar_foto;
    let mut rt = con_comandos(&["npm run dev", "cargo test -p t4\ncargo clippy"]);
    guardar_foto(&mut rt, "comando-antes");
    rt.update(|s, _| s.corre.en_otra_pc = true);
    guardar_foto(&mut rt, "comando-otra-pc");
    rt.update(|s, _| s.corre.en_otra_pc = false);
    cuadros(&mut rt, 3);
    clic(&mut rt, "correr");
    cuadros(&mut rt, 3);
    let b = suyo(&rt);
    let va = "> web@0.1.0 dev\r\n> vite\r\n\r\n  \x1b[32m\x1b[1mVITE\x1b[0m v7.1.2  ready in \x1b[1m214\x1b[0m ms\r\n\r\n  \x1b[32m➜\x1b[0m  Local:   \x1b[36mhttp://localhost:5173/\x1b[0m\r\n";
    llega(&mut rt, b, Llega::Texto(va.into()));
    guardar_foto(&mut rt, "comando-corriendo");
    llega(&mut rt, b, Llega::Termino(Some(1)));
    guardar_foto(&mut rt, "comando-termino");
    rt.resize((390.0, 800.0), 1.0).unwrap();
    rt.update(|s, _| s.barra.oculta = true);
    rt.runtime_mut().set_touch_controls(true);
    guardar_foto(&mut rt, "comando-celular");
}
