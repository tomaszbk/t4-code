//! La página Providers, sin ventana y contra un servidor de prueba.

use rune::{Key, TextEdit};
use serde_json::{Value, json};
use t3_actions::providers::Group;
use t3_actions::{Config, Server};

use crate::ajustes_pruebas::{abierta, clic_abajo, de_fabrica};
use crate::devices_pruebas::guardar_foto;
use crate::medir::Banco;
use crate::proveedores::{NOMBRE, Tipo};
use crate::pruebas::con_servidor::{abrir_en, casa, esperar};
use crate::pruebas::{clic, cuadros, hay, tecla};

fn ajustes() -> Value {
    let mut todos = de_fabrica();
    todos["providerInstances"] = json!({
        "codex": { "driver": "codex", "usageAccess": "allowed",
            "config": { "customModels": ["mi-modelo"] } },
        "codex_work": { "driver": "codex", "displayName": "Codex work" },
        "claudeAgent": { "driver": "claudeAgent", "config": { "enabled": false } },
    });
    todos["favorites"] = json!([{ "provider": "codex", "model": "grande" }]);
    todos["providerModelPreferences"] =
        json!({ "codex": { "hiddenModels": ["viejo"], "modelOrder": [] } });
    todos
}

fn con(ajustes: Value) -> Config {
    let modelo = |slug: &str, name: &str| json!({ "slug": slug, "name": name });
    let modelos: Vec<_> = [
        ("grande", "Grande"),
        ("chico", "Chico"),
        ("medio", "Mediano"),
        ("rapido", "R\u{e1}pido"),
        ("viejo", "Viejo"),
        ("otro", "Otro"),
        ("largo", "Uno con un nombre bastante largo para lo que hay"),
        ("ultimo", "\u{da}ltimo"),
    ]
    .map(|(s, n)| modelo(s, n))
    .into();
    let uno = |id: &str, driver: &str, name: &str, estado: &str| {
        json!({
            "instanceId": id, "driver": driver, "displayName": name, "version": "1.2.3",
            "enabled": true, "installed": true, "status": estado, "models": modelos,
            "checkedAt": "2026-01-01T00:00:00.000Z",
            "auth": { "status": "authenticated", "label": "Pro", "email": "alguien@example.com" },
            "setup": { "canAuthenticate": true },
        })
    };
    Config::read(&json!({
        "providers": [
            uno("codex", "codex", "Codex", "ready"),
            uno("codex_work", "codex", "Codex work", "ready"),
            uno("claudeAgent", "claudeAgent", "Claude", "disabled"),
        ],
        "settings": ajustes,
    }))
}

fn en_providers() -> Banco {
    let mut rt = abierta();
    rt.update(|s, _| {
        let id = s.barra.lado.environments[0].id.clone();
        s.servidores = vec![(id.clone(), "Laptop".into())];
        s.comp.de_prueba(&id, Some(con(ajustes())));
    });
    cuadros(&mut rt, 3);
    clic(&mut rt, "ajustes-Providers");
    rt
}

#[test]
fn se_ven_los_proveedores_y_los_modelos_del_elegido() {
    let mut rt = en_providers();
    for id in ["codex", "codex_work", "claudeAgent"] {
        assert!(hay(&rt, &format!("proveedor-{id}")), "{id}");
        assert!(hay(&rt, &format!("proveedor-prende-{id}")), "{id}");
    }
    assert!(hay(&rt, "proveedor-agregar") && !hay(&rt, "proveedor-borrar"));
    let modelos = |rt: &Banco| {
        let e = rt.state().proveedor_elegido().unwrap();
        rt.state().modelos_del_elegido(&e)
    };
    let todos = modelos(&rt);
    assert_eq!(todos.len(), 9);
    assert_eq!(todos[0].model.slug, "grande");
    assert_eq!(todos.last().unwrap().group, Group::Hidden);
    for m in &todos {
        let clave = format!("proveedor-modelo-ofrece-{}", m.model.slug);
        assert!(hay(&rt, &clave), "{clave}");
    }
    // Otro muestra lo suyo, y se puede sacar.
    clic(&mut rt, "proveedor-codex_work");
    assert_eq!(
        rt.state().proveedor_elegido().unwrap().row.instance,
        "codex_work"
    );
    clic(&mut rt, "proveedor-borrar");
    assert!(hay(&rt, "proveedor-pregunta"));
    clic(&mut rt, "proveedor-pregunta-no");
    assert!(!hay(&rt, "proveedor-pregunta"));
}

#[test]
fn escape_cierra_primero_lo_de_adentro() {
    let mut rt = en_providers();
    clic(&mut rt, "proveedor-agregar");
    for t in Tipo::TODOS {
        clic(&mut rt, &format!("proveedor-tipo-{}", t.driver_y_modo()));
        assert!(rt.state().ajustes.prov.agregar.as_ref().unwrap().tipo == t);
    }
    tecla(&mut rt, Key::Escape);
    assert!(!hay(&rt, "proveedor-nuevo") && hay(&rt, "ajustes-ventana"));
    clic_abajo(&mut rt, "proveedor-modelo-nuevo");
    assert!(rt.state().ajustes.prov.propio.is_some());
    tecla(&mut rt, Key::Escape);
    assert!(rt.state().ajustes.prov.propio.is_none() && hay(&rt, "ajustes-ventana"));
    tecla(&mut rt, Key::Escape);
    assert!(!hay(&rt, "ajustes-ventana"));
}

#[test]
#[ignore = "guarda imágenes"]
fn capturas_de_proveedores() {
    let mut rt = en_providers();
    guardar_foto(&mut rt, "proveedores");
    clic_abajo(&mut rt, "proveedor-modelo-ofrece-viejo");
    guardar_foto(&mut rt, "proveedores-modelos");
    clic(&mut rt, "proveedor-agregar");
    guardar_foto(&mut rt, "proveedores-agregar");
    tecla(&mut rt, Key::Escape);
    rt.resize((400.0, 1600.0), 2.0).unwrap();
    cuadros(&mut rt, 4);
    guardar_foto(&mut rt, "proveedores-celular");
}

/// Todo lo que se puede hacer sin entrar a la cuenta de nadie, y como lo ve el servidor.
#[test]
#[ignore = "necesita un servidor de prueba"]
fn proveedores_en_vivo() {
    let mut rt = abrir_en(&casa());
    rt.update(|s, tx| s.abrir_ajustes(true, tx));
    let con_modelos = |rt: &Banco| {
        let s = rt.state();
        let config = s.comp.config(&s.servidores.first()?.0)?;
        let mut todos = config.providers.iter();
        todos
            .find(|p| p.models.len() > 1)
            .map(|p| p.instance.clone())
    };
    esperar(&mut rt, "los proveedores", |rt| con_modelos(rt).is_some());
    clic(&mut rt, "ajustes-Providers");
    let sesion = crate::almacen::Almacen::en(casa())
        .unwrap()
        .servidores()
        .unwrap()[0]
        .sesion();
    assert!(!sesion.base().contains("3773"));
    let servidor = Server::new(t3_state::Link::open(sesion).unwrap());
    let queda = |rt: &mut Banco, que: &str, listo: &dyn Fn(&Config) -> bool| {
        esperar(rt, que, |rt| {
            let falla = &rt.state().ajustes.prov.falla;
            assert!(falla.is_none(), "{que}: {falla:?}");
            listo(&servidor.config().unwrap())
        });
    };
    let row = |c: &Config, id: &str| c.provider_rows().into_iter().find(|r| r.instance == id);
    let cual = con_modelos(&rt).unwrap();
    clic(&mut rt, &format!("proveedor-{cual}"));
    let elegido = rt.state().proveedor_elegido().unwrap();
    let suyos = rt.state().modelos_del_elegido(&elegido);
    let (id, modelo) = (elegido.row.instance, suyos[0].model.slug.clone());
    let escondido = |c: &Config| {
        let r = row(c, &id).unwrap();
        let todos = c.model_rows(&r, &Default::default());
        todos.iter().any(|m| m.model.slug == modelo && m.hidden)
    };
    guardar_foto(&mut rt, "proveedores-vivo");
    // Un modelo, apagado y prendido.
    assert!(!escondido(&servidor.config().unwrap()));
    clic_abajo(&mut rt, &format!("proveedor-modelo-ofrece-{modelo}"));
    queda(&mut rt, "esconder", &escondido);
    clic_abajo(&mut rt, &format!("proveedor-modelo-ofrece-{modelo}"));
    queda(&mut rt, "mostrar", &|c| !escondido(c));
    // Uno nuevo, con su nombre.
    let antes = servidor.config().unwrap().provider_rows().len();
    rt.update(|s, tx| {
        s.abrir_agregar(true, tx);
        s.elegir_tipo(Tipo::Codex);
        s.ajustes.prov.agregar.as_mut().unwrap().nombre = TextEdit::new("De prueba");
        s.agregar_proveedor(None);
    });
    queda(&mut rt, "agregar", &|c| {
        c.provider_rows().len() == antes + 1
    });
    esperar(&mut rt, "que quede elegido", |rt| {
        let e = rt.state().proveedor_elegido();
        e.is_some_and(|e| e.row.name() == "De prueba")
    });
    let nuevo = rt.state().proveedor_elegido().unwrap().row.instance;
    assert_ne!(nuevo, id);
    // Otro nombre, un modelo propio, y dos cambios seguidos sin esperar.
    rt.update(|s, _| {
        let mut campos = s.ajustes.prov.campos.todos.iter_mut();
        campos.find(|c| c.clave == NOMBRE).unwrap().texto = TextEdit::new("Con otro nombre");
        s.guardar_campo(NOMBRE);
        s.ajustes.prov.propio = Some(TextEdit::new("modelo-propio"));
        s.agregar_modelo();
        s.prender_proveedor(&nuevo, false);
    });
    queda(&mut rt, "los tres cambios", &|c| {
        row(c, &nuevo).is_some_and(|r| {
            r.name() == "Con otro nombre"
                && !r.enabled
                && r.config("customModels") == &json!(["modelo-propio"])
        })
    });
    cuadros(&mut rt, 4);
    guardar_foto(&mut rt, "proveedores-vivo-nuevo");
    clic(&mut rt, "proveedor-borrar");
    clic(&mut rt, "proveedor-pregunta-si");
    queda(&mut rt, "borrar", &|c| c.provider_rows().len() == antes);
    // El registro contesta.
    rt.update(|s, tx| {
        s.abrir_agregar(true, tx);
        s.elegir_tipo(Tipo::Agente);
    });
    esperar(&mut rt, "el registro", |rt| {
        let a = rt.state().ajustes.prov.agregar.as_ref().unwrap();
        a.agentes.is_some()
    });
    cuadros(&mut rt, 4);
    guardar_foto(&mut rt, "proveedores-vivo-registro");
    let a = rt.state().ajustes.prov.agregar.as_ref().unwrap();
    assert!(!a.agentes.as_ref().unwrap().as_ref().unwrap().is_empty());
}
