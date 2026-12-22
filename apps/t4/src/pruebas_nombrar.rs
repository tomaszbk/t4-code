//! Los menús de `/`, `@` y `$` sin ventana.

use rune::Key;
use serde_json::{Value, json};
use t3_actions::Config;
use t3_actions::mentions::Entry;

use crate::compositor::{ESCRIBIR, Menu};
use crate::fichas::entero;
use crate::medir::Banco;
use crate::nombrar::{NOMBRE, VALOR};
use crate::obrero::{Tarea, Vuelta};
use crate::pruebas::{clic, cuadros, hay, nueva, tecla};
use crate::pruebas_compositor::{contestar, escribir, escrito, hilo, pedido, poner};

/// Un agente con comandos y skills, y un hilo que trabaja en `/w`.
fn con_agente() -> Banco {
    let config = Config::read(&json!({
        "environment": { "environmentId": "e", "label": "Prueba", "serverVersion": "0.1.17" },
        "pastedSecretFiles": true,
        "settings": { "providerInstances": { "codex": { "driver": "codex", "enabled": true } } },
        "providers": [{ "instanceId": "codex", "driver": "codex", "displayName": "Codex", "enabled": true,
            "installed": true, "status": "ready", "auth": { "status": "authenticated" },
            "models": [{ "slug": "gpt-5.6-sol", "name": "GPT-5.6 Sol", "isDefault": true }],
            "slashCommands": [{ "name": "review", "description": "Review changes" }],
            "skills": [{ "name": "pdf", "displayName": "PDF", "description": "Read documents",
                "path": "/s", "scope": "user", "enabled": true }] }],
    }));
    let mut rt = nueva(|s| s.comp.de_prueba("e", Some(config)));
    let mut p = hilo(&[]);
    let mut suyo: Value = (*p.thread).clone();
    suyo["worktreePath"] = "/w".into();
    suyo["modelSelection"] = json!({ "instanceId": "codex", "model": "gpt-5.6-sol" });
    p.thread = suyo.into();
    poner(&mut rt, p);
    pedido(&rt);
    rt
}

fn opciones(rt: &Banco) -> Vec<String> {
    let n = &rt.state().comp.nombra;
    n.opciones.iter().map(|o| o.id()).collect()
}

fn marcada(rt: &Banco) -> String {
    opciones(rt)[rt.state().comp.nombra.cual()].clone()
}

/// Lo que está saliendo, como lo lee el agente.
fn mandado(rt: &Banco) -> &str {
    &rt.state().escrito().envios[0].texto
}

#[test]
fn con_la_barra_se_eligen_comandos_y_skills() {
    let mut rt = con_agente();
    escribir(&mut rt, "/");
    assert!(hay(&rt, "menciones"));
    assert_eq!(opciones(&rt), ["/model", "/secret", "/review", "skill-pdf"]);
    // Las flechas dan la vuelta y no mueven el cursor.
    tecla(&mut rt, Key::Up);
    assert_eq!(marcada(&rt), "skill-pdf");
    tecla(&mut rt, Key::Down);
    assert_eq!(marcada(&rt), "/model");
    escribir(&mut rt, "rev");
    assert_eq!(marcada(&rt), "/review");
    tecla(&mut rt, Key::Tab);
    assert_eq!(escrito(&rt), "/review ");
    assert!(!hay(&rt, "menciones"));

    // Escape lo cierra y no vuelve al seguir escribiendo lo mismo. Con otro sí.
    escribir(&mut rt, "$p");
    assert_eq!(opciones(&rt), ["skill-pdf"]);
    tecla(&mut rt, Key::Escape);
    escribir(&mut rt, "d");
    assert!(!hay(&rt, "menciones"));
    escribir(&mut rt, " $pd");
    clic(&mut rt, "mencion-skill-pdf");
    // Se ve el nombre y se manda lo que entiende el agente. Intro manda aunque haya fichas.
    assert_eq!(escrito(&rt), "/review $pd PDF ");
    tecla(&mut rt, Key::Enter);
    assert_eq!(mandado(&rt), "/review $pd $pdf");
    assert_eq!(escrito(&rt), "");

    escribir(&mut rt, "/mod");
    tecla(&mut rt, Key::Enter);
    assert_eq!(rt.state().comp.menu, Some(Menu::Modelo));
    assert_eq!(escrito(&rt), "");
}

#[test]
fn con_arroba_se_nombran_archivos() {
    let mut rt = con_agente();
    escribir(&mut rt, "mirá @ap");
    cuadros(&mut rt, 20);
    // Una sola búsqueda, después de la pausa.
    let busco: Vec<_> = pedido(&rt)
        .into_iter()
        .filter_map(|t| match t {
            Tarea::Archivos { carpeta, busca } => Some((carpeta, busca)),
            _ => None,
        })
        .collect();
    assert_eq!(busco, [("/w".to_owned(), "ap".to_owned())]);
    let archivos = |busca: &str| {
        let uno = |path: &str, is_folder| Entry {
            path: path.into(),
            is_folder,
        };
        Vuelta::Archivos {
            carpeta: "/w".into(),
            busca: busca.into(),
            como: Ok(vec![uno("src/app.rs", false), uno("apps", true)]),
        }
    };
    // Lo de una búsqueda vieja no se muestra.
    contestar(&mut rt, archivos("a"));
    assert!(opciones(&rt).is_empty() && hay(&rt, "mencion-nada"));
    contestar(&mut rt, archivos("ap"));
    assert_eq!(opciones(&rt), ["archivo-src/app.rs", "archivo-apps"]);
    // Al escribir más quedan a la vista, pero no se pueden elegir hasta que lleguen los nuevos.
    escribir(&mut rt, "p");
    tecla(&mut rt, Key::Enter);
    assert_eq!(escrito(&rt), "mirá @app");
    contestar(&mut rt, archivos("app"));
    tecla(&mut rt, Key::Enter);
    assert_eq!(escrito(&rt), "mirá app.rs ");
    let texto = |rt: &Banco| entero(&rt.state().escrito().texto);
    assert_eq!(texto(&rt), "mirá [app.rs](src/app.rs) ");
    // Un correo no abre nada, y borrar se lleva la ficha entera.
    escribir(&mut rt, "a@b");
    assert!(!hay(&rt, "menciones"));
    for _ in 0..5 {
        tecla(&mut rt, Key::Backspace);
    }
    assert_eq!(texto(&rt), "mirá ");
}

#[test]
fn una_clave_no_pasa_por_el_mensaje() {
    let mut rt = con_agente();
    escribir(&mut rt, "usá /sec");
    tecla(&mut rt, Key::Enter);
    cuadros(&mut rt, 2);
    assert!(hay(&rt, "clave") && hay(&rt, VALOR) && hay(&rt, NOMBRE));
    rt.update(|s, _| {
        let c = s.comp.nombra.clave.as_mut().unwrap();
        c.valor.insert("MI_CLAVE=inventada");
        s.cambio_clave();
    });
    cuadros(&mut rt, 1);
    clic(&mut rt, "clave-sumar");
    let guardar = pedido(&rt).into_iter().find_map(|t| match t {
        Tarea::GuardarClave { key, nombre, valor } => {
            assert!(valor.expose_secret(|v| v == "inventada"));
            Some((key, nombre))
        }
        _ => None,
    });
    let (key, nombre) = guardar.unwrap();
    assert_eq!(nombre, "MI_CLAVE");
    let como = Ok("/x/pasted-secret-1".into());
    contestar(&mut rt, Vuelta::ClaveGuardada { key, nombre, como });
    assert!(!hay(&rt, "clave") && hay(&rt, ESCRIBIR));
    assert_eq!(escrito(&rt), "usá MI_CLAVE ");
    let texto = entero(&rt.state().escrito().texto);
    assert!(texto.contains("/x/pasted-secret-1") && !texto.contains("inventada"));
}

/// Con el agente de guion, en un servidor de prueba.
mod en_vivo {
    use t3_actions::Server;
    use t3_state::Link;

    use super::*;
    use crate::almacen::Almacen;
    use crate::nuevo::{Renglon, campo};
    use crate::pruebas::con_servidor::{abrir_en, casa, esperar};
    use crate::pruebas_nuevo::cmd;
    use crate::pruebas_nuevo::en_vivo::{dicho, elegir_guion};

    #[test]
    #[ignore = "necesita un servidor de prueba"]
    fn un_archivo_y_un_hilo_llegan_al_agente() {
        let sesion = Almacen::en(casa()).unwrap().servidores().unwrap()[0].sesion();
        assert!(!sesion.base().contains("3773"));
        let directo = Server::new(Link::open(sesion).unwrap());
        let carpeta = casa().join("proyecto-de-prueba");
        directo
            .add_project(&carpeta.to_string_lossy(), true)
            .unwrap();
        std::fs::write(carpeta.join("nombrado-en-prueba.txt"), "hola").unwrap();
        let mut rt = abrir_en(&casa());
        esperar(&mut rt, "la conexión", |rt| {
            let s = rt.state();
            s.servidores.iter().all(|(id, _)| s.conectado(id))
        });
        cmd(&mut rt, 'n', false);
        let buscado = carpeta.to_string_lossy().into_owned();
        let cual = |rt: &Banco| {
            rt.state().renglones().iter().position(|(_, r)| {
                matches!(r, Renglon::Proyecto(_, p) if campo(p, "workspaceRoot") == buscado)
            })
        };
        esperar(&mut rt, "el proyecto", |rt| cual(rt).is_some());
        let n = cual(&rt).unwrap();
        rt.update(|s, tx| {
            let r = s.renglones().remove(n).1;
            s.elegir_renglon(r, tx);
        });
        elegir_guion(&mut rt);
        rt.update(|s, _| {
            s.escrito_mut()
                .texto
                .replace_text("guion\ndi Los encontré.\nfin\n");
        });
        escribir(&mut rt, "@nombrado");
        let archivo = "archivo-nombrado-en-prueba.txt";
        esperar(&mut rt, "el archivo", |rt| {
            opciones(rt).iter().any(|o| o == archivo)
        });
        clic(&mut rt, &format!("mencion-{archivo}"));
        // El título de cualquier otro hilo del servidor.
        let id = rt.state().activo.clone().unwrap();
        let otro = {
            let todos = rt.state().lista.as_ref().unwrap();
            let todos = todos.titles(&id.environment);
            let otro = todos.into_iter().find(|(o, t, _)| {
                *o != id.thread && t.split(' ').next().is_some_and(|p| p.len() > 4)
            });
            otro.expect("el servidor de prueba no tiene otros hilos")
        };
        let palabra = otro.1.split(' ').next().unwrap().to_lowercase();
        escribir(&mut rt, &format!("@{palabra}"));
        let es_hilo = |o: &String| o.starts_with("hilo-");
        esperar(&mut rt, "el hilo", |rt| opciones(rt).iter().any(es_hilo));
        let elegido = opciones(&rt).into_iter().find(es_hilo).unwrap();
        clic(&mut rt, &format!("mencion-{elegido}"));
        tecla(&mut rt, Key::Enter);
        esperar(&mut rt, "la respuesta", |rt| {
            dicho(rt).contains("Los encontré.")
        });
        let p = directo.thread(&id.thread).unwrap();
        let mio = p.messages.iter().find(|m| m["role"] == "user").unwrap();
        let texto = mio["text"].as_str().unwrap();
        assert!(texto.contains("[nombrado-en-prueba.txt](nombrado-en-prueba.txt)"));
        let hilo = elegido.trim_start_matches("hilo-");
        assert!(texto.contains(hilo), "{texto}");
        assert!(
            mio["context"].to_string().contains(hilo),
            "{}",
            mio["context"]
        );
    }
}
