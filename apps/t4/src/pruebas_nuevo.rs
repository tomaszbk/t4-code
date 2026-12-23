//! Empezar un hilo, sin ventana: primero sin red y al final contra un servidor de prueba, con un corte.

use std::sync::Arc;

use rune::{Key, Mods};
use serde_json::{Value, json};
use t3_actions::{Branch, Failure, Folder, InteractionMode, RuntimeMode, Workspace};

use crate::compositor::ESCRIBIR;
use crate::medir::Banco;
use crate::nuevo::{ELEGIR, Hoja};
use crate::obrero::{Lanzar, Tarea, Vuelta};
use crate::pruebas::{clic, hay, nueva, tecla};
use crate::pruebas_compositor::{con, config, contestar, escribir, escrito, listo, pedido};

fn proyecto(id: &str, titulo: &str) -> Arc<Value> {
    Arc::new(json!({ "id": id, "title": titulo, "workspaceRoot": format!("/u/yo/{titulo}") }))
}

/// Una PC con estos proyectos.
fn con_proyectos(todos: &[(&str, &str)]) -> Banco {
    let todos = todos.iter().map(|(id, t)| proyecto(id, t)).collect();
    nueva(|s| {
        s.comp.de_prueba("e", Some(config()));
        s.servidores = vec![("e".into(), "Laptop".into())];
        s.nuevos.recuerdo.proyectos.insert("e".into(), todos);
    })
}

pub fn cmd(rt: &mut Banco, letra: char, shift: bool) {
    let mods = Mods {
        cmd: true,
        shift,
        ..Mods::default()
    };
    con(rt, Key::Command(letra), mods);
}

fn lanzados(rt: &Banco) -> Vec<Lanzar> {
    let todo = pedido(rt).into_iter();
    todo.filter_map(|t| match t {
        Tarea::Lanzar(l) => Some(*l),
        _ => None,
    })
    .collect()
}

/// En qué proyecto está el borrador que se ve.
fn donde(rt: &Banco) -> Option<&str> {
    rt.state().borrador().map(|n| n.id())
}

fn ramas() -> Vec<Branch> {
    let una = |name: &str, current, is_default| Branch {
        name: name.into(),
        current,
        is_default,
        is_remote: false,
    };
    vec![una("main", false, true), una("arreglo", true, false)]
}

/// El agente va solo a la computadora que tiene más, y vuelve si se apaga.
#[test]
fn el_agente_corre_en_la_mas_grande() {
    let config = |quien: &str, cuenta: &str| {
        let uno = |id: &str, driver: &str, modelo: Value| {
            json!({ "instanceId": id, "driver": driver, "displayName": id, "enabled": true,
                "installed": true, "status": "ready", "auth": { "status": "unknown", "email": cuenta },
                "models": [modelo] })
        };
        t3_actions::Config::read(&json!({
            "environment": { "environmentId": quien, "label": quien },
            "settings": { "providerInstances": { "eco-asus-claude": { "driver": "acpRegistry", "enabled": true,
                "config": { "commandArgs": ["--host", "asus", "acp", "claude"] } } } },
            "providers": [
                uno("claudeAgent", "claudeAgent", json!({ "slug": "claude-opus-5-6", "name": "Claude Opus 5.6" })),
                uno("eco-asus-claude", "acpRegistry", json!({ "slug": "opus", "name": "Opus 5.6" })) ],
        }))
    };
    let mide = |nucleos: u64, cuenta: &str| {
        let recursos = json!({ "cpuCount": nucleos, "totalMemoryBytes": 32u64 << 30 });
        t3_actions::Machine::read(&recursos, &config("x", cuenta))
    };
    let empezar = |cuenta: &str| {
        let mut rt = nueva(|s| {
            let mut lado = crate::inventada::variada(s.ahora_ms());
            for (e, id) in lado.environments.iter_mut().zip(["e", "f"]) {
                (e.id, e.link) = (id.into(), t3_state::sidebar::Connection::Online);
            }
            s.congelar(Arc::new(lado));
            s.comp.de_prueba("e", Some(config("Laptop", "yo@casa")));
            s.servidores = vec![
                ("e".into(), "Laptop".into()),
                ("f".into(), "tzbk-asus".into()),
            ];
            let suyo = vec![proyecto("a", "atlas")];
            s.nuevos.recuerdo.proyectos.insert("e".into(), suyo);
            s.comp.maquinas.insert("e".into(), mide(8, "yo@casa"));
            s.comp.maquinas.insert("f".into(), mide(24, cuenta));
        });
        rt.update(|s, tx| {
            s.empezar_en(&"e".into(), proyecto("a", "atlas"), false, tx);
        });
        crate::pruebas::cuadros(&mut rt, 3);
        rt
    };
    let va = |rt: &Banco| rt.state().comp.datos.eleccion.clone().unwrap().instance;

    let mut rt = empezar("yo@casa");
    assert_eq!(va(&rt), "eco-asus-claude");
    assert_eq!(rt.state().comp.datos.agente(), Some("claudeAgent"));
    crate::devices_pruebas::guardar_foto(&mut rt, "donde");
    escribir(&mut rt, "arreglar el mapa");
    tecla(&mut rt, Key::Enter);
    let todos = lanzados(&rt);
    assert_eq!(todos[0].nuevo.selection.instance, "eco-asus-claude");
    // Lo que queda para el próximo es el agente, no la computadora.
    let recuerda = rt.state().nuevos.recuerdo.modelo.clone().unwrap();
    assert_eq!(recuerda["instanceId"], "claudeAgent");

    // La cuenta de otra persona no se usa sola.
    assert_eq!(va(&empezar("otra@persona")), "claudeAgent");

    // Se apagó antes de mandar.
    let mut rt = empezar("yo@casa");
    let mut lado = (*rt.state().barra.lado).clone();
    lado.environments[1].link = t3_state::sidebar::Connection::Connecting;
    rt.state_mut().congelar(Arc::new(lado));
    rt.update(|_, tx| tx.request_poll());
    crate::pruebas::cuadros(&mut rt, 3);
    assert_eq!(va(&rt), "claudeAgent");
}

/// Un hilo nuevo que se dejó a medias queda arriba de la lista; otro, con su lápiz.
#[test]
fn lo_que_quedo_sin_mandar_se_ve_en_la_barra() {
    let mut rt = con_proyectos(&[("a", "atlas"), ("b", "boreal")]);
    let lado = crate::inventada::variada(rt.state().ahora_ms());
    rt.state_mut().congelar(Arc::new(lado));
    let otro = rt.state().barra.filas[1].hilo().unwrap().key.clone();
    let nuevos = |rt: &Banco| {
        let filas = rt.state().barra.filas.iter();
        filas
            .filter(|f| matches!(f, crate::barra::Fila::Borrador(_)))
            .count()
    };
    let empezar = |rt: &mut Banco, proyecto: &str, dice: &str| {
        cmd(rt, 'n', false);
        if !hay(rt, "elegir") {
            clic(rt, "nuevo");
        }
        for l in proyecto.chars() {
            tecla(rt, Key::Text(l.to_string()));
        }
        tecla(rt, Key::Enter);
        assert!(rt.state().borrador().is_some());
        escribir(rt, dice);
        rt.state().activo.clone().unwrap()
    };
    let uno = empezar(&mut rt, "atlas", "arreglar el mapa");
    crate::pruebas::cuadros(&mut rt, 3);
    assert_eq!(nuevos(&rt), 0, "mientras se escribe no aparece");
    rt.update(|s, tx| s.abrir(&otro, tx));
    crate::pruebas::cuadros(&mut rt, 3);
    assert_eq!(nuevos(&rt), 1);
    assert_eq!(rt.state().barra.filas[0].key(), Some(&uno));
    let e = rt.state_mut().comp.hilos.entry(otro.clone()).or_default();
    e.texto.replace_text("falta esto");
    assert!(!rt.state().sin_mandar(&otro), "es el que se mira");
    let dos = rt.state().barra.filas[2].hilo().unwrap().key.clone();
    rt.update(|s, tx| s.abrir(&dos, tx));
    crate::pruebas::cuadros(&mut rt, 3);
    assert!(rt.state().sin_mandar(&otro));
    crate::devices_pruebas::guardar_foto(&mut rt, "borradores");

    // Se descarta con la cruz, y se puede deshacer.
    for key in [&uno, &otro] {
        rt.state_mut().acciones.pasar_por(key, true);
        crate::pruebas::cuadros(&mut rt, 2);
        clic(&mut rt, &format!("descartar-{}", crate::barra::clave(key)));
        assert!(!rt.state().sin_mandar(key), "{key:?}");
        assert_eq!(rt.state().activo.as_ref(), Some(&dos), "no abre el hilo");
        clic(&mut rt, "hecho-deshacer");
        crate::pruebas::cuadros(&mut rt, 3);
        assert!(rt.state().sin_mandar(key), "{key:?}");
    }
    assert_eq!(nuevos(&rt), 1);
}

#[test]
fn se_elige_el_proyecto_y_se_crea_con_el_primer_mensaje() {
    let mut rt = con_proyectos(&[("a", "atlas"), ("b", "boreal")]);
    clic(&mut rt, "nuevo");
    assert!(hay(&rt, "elegir-2"), "los dos, y sumar otro");
    for l in "bor".chars() {
        tecla(&mut rt, Key::Text(l.to_string()));
    }
    tecla(&mut rt, Key::Enter);
    assert_eq!(donde(&rt), Some("b"));
    assert!(hay(&rt, "hilo-nuevo") && hay(&rt, ESCRIBIR) && !hay(&rt, "elegir"));
    let d = &rt.state().comp.datos;
    assert_eq!(d.eleccion.as_ref().unwrap().model, "opus");
    assert_eq!(d.permisos, Some(RuntimeMode::FullAccess));
    assert!(lanzados(&rt).is_empty(), "todavía no se creó nada");

    // Lo que se cambia queda en el borrador: no hay hilo al que pedírselo.
    rt.update(|s, _| {
        s.elegir_permisos(RuntimeMode::ApprovalRequired);
        s.alternar_plan();
    });
    let key = rt.state().activo.clone().unwrap();
    let v = Vuelta::Lugar {
        key: key.clone(),
        proyecto: rt.state().borrador().unwrap().proyecto.clone(),
        como: Some((Workspace::Project, ramas())),
    };
    contestar(&mut rt, v);
    clic(&mut rt, "elegir-carpeta");
    clic(&mut rt, "carpeta-copia");
    clic(&mut rt, "elegir-rama");
    tecla(&mut rt, Key::Down);
    tecla(&mut rt, Key::Enter);
    escribir(&mut rt, "hola");
    tecla(&mut rt, Key::Enter);
    tecla(&mut rt, Key::Enter);
    let mut todos = lanzados(&rt);
    assert_eq!(todos.len(), 1);
    let l = todos.remove(0);
    assert_eq!((&*l.nuevo.id, &*l.nuevo.project), (&*key.thread, "b"));
    assert_eq!(l.nuevo.runtime_mode, RuntimeMode::ApprovalRequired);
    assert_eq!(l.nuevo.interaction_mode, InteractionMode::Plan);
    assert!(l.averiguar.is_none());
    let base = "arreglo".to_owned();
    assert!(matches!(l.nuevo.workspace, Workspace::Worktree { base: b, .. } if b == base));

    // No se pudo: vuelve lo escrito, en el mismo borrador.
    let v = Vuelta::Mensaje {
        key: key.clone(),
        id: l.id,
        como: Err(Failure::NotAllowed("no".into())),
    };
    contestar(&mut rt, v);
    assert_eq!((escrito(&rt), donde(&rt)), ("hola", Some("b")));

    // Ahora sí: deja de ser un borrador.
    tecla(&mut rt, Key::Enter);
    let id = lanzados(&rt).remove(0).id;
    let como = listo();
    contestar(&mut rt, Vuelta::Mensaje { key, id, como });
    assert_eq!((escrito(&rt), donde(&rt)), ("", None));
}

#[test]
fn con_un_solo_proyecto_no_se_pregunta() {
    let mut rt = con_proyectos(&[("a", "atlas")]);
    cmd(&mut rt, 'n', false);
    assert_eq!(donde(&rt), Some("a"));
    assert!(!hay(&rt, "elegir"));
}

#[test]
fn lo_escrito_se_puede_mudar_y_cada_proyecto_guarda_lo_suyo() {
    let mut rt = con_proyectos(&[("a", "atlas"), ("b", "boreal"), ("c", "cobre")]);
    let elegir = |rt: &mut Banco, cual: &str| {
        for l in cual.chars() {
            tecla(rt, Key::Text(l.to_string()));
        }
        tecla(rt, Key::Enter);
    };
    cmd(&mut rt, 'n', false);
    elegir(&mut rt, "atlas");
    escribir(&mut rt, "uno");
    // Desde el título se muda.
    clic(&mut rt, "nuevo-proyecto");
    elegir(&mut rt, "boreal");
    assert_eq!((escrito(&rt), donde(&rt)), ("uno", Some("b")));
    // Con ⌘N se empieza otro, y el anterior queda.
    cmd(&mut rt, 'n', false);
    elegir(&mut rt, "cobre");
    assert_eq!((escrito(&rt), donde(&rt)), ("", Some("c")));
    cmd(&mut rt, 'n', false);
    assert!(rt.state().con_borrador("e", "b") && !rt.state().con_borrador("e", "a"));
    elegir(&mut rt, "boreal");
    assert_eq!(escrito(&rt), "uno");
    // El último elegido va primero.
    cmd(&mut rt, 'n', false);
    assert_eq!(rt.state().nuevos.recuerdo.recientes[0].1, "b");
    tecla(&mut rt, Key::Escape);
    assert!(!hay(&rt, "elegir"));
}

#[test]
fn sumar_una_carpeta() {
    let mut rt = con_proyectos(&[]);
    cmd(&mut rt, 'n', false);
    tecla(&mut rt, Key::Enter);
    assert!(matches!(
        rt.state().nuevos.paleta.as_ref().unwrap().hoja,
        Hoja::Carpetas(_)
    ));
    let miradas = |rt: &Banco| -> Vec<String> {
        let todo = pedido(rt).into_iter();
        todo.filter_map(|t| match t {
            Tarea::Mirar { ruta, .. } => Some(ruta),
            _ => None,
        })
        .collect()
    };
    assert_eq!(miradas(&rt), ["~/"]);
    let carpeta = |ruta: &str, de_verdad: &str, todas: &[&str]| Vuelta::Carpeta {
        entorno: "e".into(),
        ruta: ruta.into(),
        como: Ok(Folder {
            path: de_verdad.into(),
            entries: todas
                .iter()
                .map(|n| (n.to_string(), format!("{de_verdad}/{n}")))
                .collect(),
        }),
    };
    contestar(&mut rt, carpeta("~/", "/u/yo", &["codigo", "fotos"]));
    // La primera sube; después vienen las de adentro.
    tecla(&mut rt, Key::Text("c".into()));
    tecla(&mut rt, Key::Tab);
    assert_eq!(miradas(&rt), ["~/codigo/"]);
    contestar(&mut rt, carpeta("~/codigo/", "/u/yo/codigo", &["atlas"]));
    assert!(hay(&rt, ELEGIR) && hay(&rt, "elegir-1"));
    for l in "nuevo".chars() {
        tecla(&mut rt, Key::Text(l.to_string()));
    }
    tecla(&mut rt, Key::Enter);
    tecla(&mut rt, Key::Enter);
    let mut sumadas = pedido(&rt);
    sumadas.retain(|t| matches!(t, Tarea::Sumar { .. }));
    assert!(
        matches!(&sumadas[..], [Tarea::Sumar { ruta, crear: true, .. }] if ruta == "~/codigo/nuevo")
    );
    let v = Vuelta::Sumado("e".into(), Err(Failure::NotAllowed("no se puede".into())));
    contestar(&mut rt, v);
    assert!(hay(&rt, "elegir-falla"));
}

pub mod en_vivo {
    use std::path::{Path, PathBuf};
    use std::time::Duration;

    use t3_actions::Server;
    use t3_state::Link;

    use super::*;
    use crate::almacen::Almacen;
    use crate::borradores::Bandeja;
    use crate::proxy::Proxy;
    use crate::pruebas::con_servidor::{abrir_en, casa, esperar};
    use crate::pruebas::cuadros;

    /// Otra carpeta de datos con el mismo servidor, detrás de una red que se puede cortar.
    pub fn detras_de(proxy: &Proxy, nombre: &str) -> PathBuf {
        let otra = casa().join(nombre);
        let _ = std::fs::remove_dir_all(&otra);
        Almacen::en(otra.clone()).unwrap();
        let mut todos: Value =
            serde_json::from_slice(&std::fs::read(casa().join("servers.json")).unwrap()).unwrap();
        todos[0]["url"] = format!("http://127.0.0.1:{}", proxy.port).into();
        crate::almacen::escribir(&otra.join("servers.json"), &todos).unwrap();
        otra
    }

    pub fn elegir_guion(rt: &mut Banco) {
        esperar(rt, "el agente de guion", |rt| {
            let d = &rt.state().comp.datos;
            d.proveedor.is_some()
        });
        clic(rt, "elegir-modelo");
        // Con favoritos guardados se abre en ellos.
        clic(rt, "agente-guion");
        clic(rt, "modelo-guion-guion");
        tecla(rt, Key::Escape);
        let d = &rt.state().comp.datos;
        assert_eq!(
            d.eleccion.as_ref().unwrap().instance,
            "guion",
            "este servidor no tiene el agente de guion: contestaría uno de verdad"
        );
    }

    fn pegar(rt: &mut Banco, dice: &str) {
        rt.update(|s, _| {
            let guion = format!("guion\ndi {dice}\nfin");
            s.escrito_mut().texto.replace_text(guion);
        });
        rt.update(|_, tx| tx.focus(ESCRIBIR, false));
        cuadros(rt, 2);
    }

    pub fn dicho(rt: &Banco) -> String {
        let p = rt.state().abierto().and_then(|a| a.proyeccion.as_ref());
        let suyos = p.into_iter().flat_map(|p| &p.messages);
        let suyos = suyos.filter(|m| m["role"] == "assistant");
        suyos.filter_map(|m| m["text"].as_str()).collect()
    }

    #[test]
    #[ignore = "necesita un servidor de prueba"]
    fn un_hilo_nuevo_se_crea_una_vez_aunque_se_corte_la_red() {
        let sesion = Almacen::en(casa()).unwrap().servidores().unwrap()[0].sesion();
        assert!(!sesion.base().contains("3773"));
        let proxy = Proxy::start(sesion.base().trim_start_matches("http://")).unwrap();
        let directo = Server::new(Link::open(sesion).unwrap());
        assert!(
            directo
                .config()
                .unwrap()
                .providers
                .iter()
                .any(|p| p.instance == "guion"),
            "este servidor no tiene el agente de guion: contestaría uno de verdad"
        );
        let otra = detras_de(&proxy, "corte");
        let cuantos = |id: &str| {
            let lista = directo.shell().unwrap();
            let todos = lista["threads"].as_array().unwrap();
            let hilos = todos.iter().filter(|t| t["id"] == id).count();
            let p = directo.thread(id).unwrap();
            let suyos = p.messages.iter().filter(|m| m["role"] == "user").count();
            (hilos, suyos)
        };

        // Una carpeta que no existe se crea y queda como proyecto.
        let carpeta = casa().join(format!("sumada-{}", t3_wire::new_id()));
        let mut rt = abrir_en(&otra);
        esperar(&mut rt, "la conexión", |rt| {
            rt.state()
                .servidores
                .iter()
                .all(|(id, _)| rt.state().conectado(id))
        });
        cmd(&mut rt, 'n', false);
        clic(&mut rt, "elegir-buscar");
        // Cada corrida suma un proyecto: en una lista larga el último queda abajo, sin verse.
        rt.update(|s, tx| {
            let sumar = s.renglones().pop().unwrap().1;
            s.elegir_renglon(sumar, tx);
        });
        rt.update(|s, _| {
            let p = s.nuevos.paleta.as_mut().unwrap();
            p.buscar.replace_text(carpeta.to_string_lossy());
            s.escribio_en_paleta();
        });
        esperar(&mut rt, "que se pueda crear", |rt| {
            let p = rt.state().nuevos.paleta.as_ref().unwrap();
            let Hoja::Carpetas(c) = &p.hoja else {
                return false;
            };
            c.hay_que_crearla(&p.buscar.text) == Some(true)
        });
        tecla(&mut rt, Key::Enter);
        esperar(&mut rt, "el borrador", |rt| hay(rt, "hilo-nuevo"));
        assert!(Path::new(&carpeta).is_dir());

        // Lo escrito sigue ahí al volver a abrir.
        elegir_guion(&mut rt);
        pegar(&mut rt, "Uno.");
        rt.update(|s, _| s.comp.guardar());
        // Qué hilo se estaba viendo se anota al rato.
        cuadros(&mut rt, 40);
        let key = rt.state().activo.clone().unwrap();
        drop(rt);
        std::thread::sleep(Duration::from_millis(300));
        let mut rt = abrir_en(&otra);
        esperar(&mut rt, "el borrador otra vez", |rt| hay(rt, "hilo-nuevo"));
        assert_eq!(rt.state().activo.as_ref(), Some(&key));
        assert!(escrito(&rt).contains("di Uno."));
        elegir_guion(&mut rt);
        esperar(&mut rt, "la carpeta", |rt| {
            rt.state().borrador().unwrap().carpeta.is_some()
        });

        // El pedido llega y la respuesta se pierde.
        proxy.mute();
        rt.update(|_, tx| tx.focus(ESCRIBIR, false));
        cuadros(&mut rt, 1);
        tecla(&mut rt, Key::Enter);
        std::thread::sleep(Duration::from_millis(700));
        proxy.cut();
        esperar(&mut rt, "la respuesta", |rt| dicho(rt).contains("Uno."));
        assert_eq!((donde(&rt), escrito(&rt)), (None, ""));
        assert_eq!(cuantos(&key.thread), (1, 1));

        // Lo mismo, y la app se cierra antes de enterarse.
        rt.update(|s, tx| s.hilo_nuevo_aca(tx));
        cuadros(&mut rt, 2);
        assert!(hay(&rt, "hilo-nuevo"));
        elegir_guion(&mut rt);
        esperar(&mut rt, "la carpeta", |rt| {
            rt.state().borrador().unwrap().carpeta.is_some()
        });
        pegar(&mut rt, "Dos.");
        let key = rt.state().activo.clone().unwrap();
        cuadros(&mut rt, 40);
        proxy.mute();
        tecla(&mut rt, Key::Enter);
        let bandeja = Bandeja::en(&Almacen::en(otra.clone()).unwrap());
        esperar(&mut rt, "la copia", |_| bandeja.pendientes().len() == 1);
        std::thread::sleep(Duration::from_millis(700));
        let mut copia = casa();
        copia.push("corte-cerrada");
        let _ = std::fs::remove_dir_all(&copia);
        // Lo que había en el disco en ese momento, como si se hubiera apagado la PC.
        assert!(
            std::process::Command::new("cp")
                .arg("-Rp")
                .args([&otra, &copia])
                .status()
                .unwrap()
                .success()
        );
        drop(rt);
        proxy.cut();
        let mut rt = abrir_en(&copia);
        assert_eq!(rt.state().activo.as_ref(), Some(&key));
        esperar(&mut rt, "la otra respuesta", |rt| {
            dicho(rt).contains("Dos.")
        });
        assert_eq!(cuantos(&key.thread), (1, 1));
        assert!(
            Bandeja::en(&Almacen::en(copia.clone()).unwrap())
                .pendientes()
                .is_empty()
        );
        for k in [&otra, &copia, &carpeta] {
            std::fs::remove_dir_all(k).unwrap();
        }
    }
}
