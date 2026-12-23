//! Eco adentro de Devices, con dos computadoras de mentira y el Eco instalado. Sin él, no hacen
//! nada. La que dice `ignore` abre además los hilos de un servidor de T3 de prueba:
//!
//!     T4_HOME=… T4_OTRO_T3=… cargo test -p t4 -- --ignored en_vivo_abre_los_hilos
//!
//! `T4_OTRO_T3` es la carpeta de ese servidor, y `T4_HOME`, una de datos emparejada con él.

use std::path::PathBuf;
use std::sync::Arc;

use rune::{Key, SecretInput};
use t4_eco::{Answer, Ask, Eco, Folder, Look, Rights, There, Want, is_code};

use crate::almacen::Almacen;
use crate::devices::{INVITACION, PorEco};
use crate::devices_pruebas::{conectado, guardar_foto};
use crate::inventada;
use crate::medir::Banco;
use crate::pruebas::con_servidor::{casa, esperar};
use crate::pruebas::{clic, cuadros, hay, nueva, tecla};

#[path = "../../../crates/t4-eco/src/fake.rs"]
mod fake;
use fake::{Fake, until};

/// La app corriendo en la PC `de`, con Devices abierta.
fn app_en(de: &Eco) -> Banco {
    let de = de.clone();
    let mut rt = nueva(move |s| {
        s.congelar(Arc::new(inventada::variada(s.ahora_ms())));
        s.eco.programa = Some(de);
        s.encender_eco();
    });
    clic(&mut rt, "abrir-devices");
    rt
}

fn fila(rt: &Banco) -> Option<String> {
    let equipos = &rt.state().devices.equipos;
    Some(equipos.iter().find(|e| e.eco.is_some())?.id.to_string())
}

fn abrir_fila(rt: &mut Banco) {
    esperar(rt, "la otra PC", |rt| {
        fila(rt).is_some_and(|f| hay(rt, &format!("abrir-{f}")))
    });
    let id = fila(rt).unwrap();
    clic(rt, &format!("abrir-{id}"));
    assert!(hay(rt, "eco-detalle"));
}

fn puede_aca(rt: &Banco) -> Option<Rights> {
    rt.state().eco.mirada.computers.first()?.here.clone()
}

#[test]
fn se_vincula_pegando_el_codigo_y_se_pide_todo_desde_la_fila() {
    let (Some(a), Some(b)) = (Fake::new("a"), Fake::new("b")) else {
        return;
    };
    let mut rt = app_en(&b.eco.clone().inviting_at(a.port));
    let codigo = a.eco.invite().unwrap();
    clic(&mut rt, "devices-sumar");
    rt.update(|s, tx| {
        let d = s.devices.dialogo.as_mut().unwrap();
        d.invitacion = SecretInput::new(codigo).single_line();
        tx.focus(INVITACION, false);
    });
    cuadros(&mut rt, 3);
    // Se reconoce solo: no pide dirección ni para quién es.
    assert!(hay(&rt, "devices-con-eco"));
    assert!(!hay(&rt, "devices-direccion") && !hay(&rt, "devices-para"));
    clic(&mut rt, "devices-seguir");
    esperar(&mut rt, "los números", |rt| hay(rt, "eco-grande"));
    let pedido = a.ask();
    let Some(PorEco::Esperando(Some(n), _)) = &rt.state().devices.dialogo.as_ref().unwrap().eco
    else {
        panic!("sin números");
    };
    assert!(matches!(&pedido.what, Want::Pair { digits, .. } if digits == n));
    a.eco.answer(&pedido, Answer::Always).unwrap();
    esperar(&mut rt, "vinculada", |rt| hay(rt, "devices-listo"));
    tecla(&mut rt, Key::Escape);

    abrir_fila(&mut rt);
    esperar(&mut rt, "qué deja hacer", |rt| hay(rt, "eco-pedir"));
    clic(&mut rt, "eco-pedir");
    a.ask();
    // Se arrepiente, y vuelve a pedir.
    clic(&mut rt, "eco-no-pedir");
    until(|| a.eco.asks()?.is_empty().then_some(()));
    clic(&mut rt, "eco-pedir");
    a.eco.answer(&a.ask(), Answer::Always).unwrap();
    esperar(&mut rt, "acceso completo", |rt| {
        let mut alla = rt.state().eco.alla.values();
        alla.any(|a| a.as_ref().is_ok_and(|a| a.rights.full))
    });

    // De este lado: se permite con un paso más, y se saca.
    clic(&mut rt, "eco-permitir");
    clic(&mut rt, "eco-permitir-si");
    esperar(&mut rt, "permitida", |rt| {
        puede_aca(rt).is_some_and(|r| r.full)
    });
    cuadros(&mut rt, 3);
    clic(&mut rt, "eco-no-permitir");
    esperar(&mut rt, "sin permiso", |rt| {
        puede_aca(rt).is_some_and(|r| r.is_empty())
    });
    let id = fila(&rt).unwrap();
    clic(&mut rt, &format!("sacar-{id}"));
    clic(&mut rt, "sacar-si");
    esperar(&mut rt, "olvidada", |rt| fila(rt).is_none());
    assert_eq!(b.eco.look().unwrap().computers, []);
}

#[test]
fn se_crea_un_codigo_y_el_pedido_se_contesta_desde_cualquier_pantalla() {
    let (Some(a), Some(b)) = (Fake::new("a"), Fake::new("b")) else {
        return;
    };
    let mut rt = app_en(&a.eco);
    let codigo = |rt: &Banco| {
        let d = rt.state().devices.dialogo.as_ref()?;
        match d.eco.as_ref()? {
            PorEco::Codigo(i) => Some(i.codigo.clone()),
            PorEco::Esperando(..) => None,
        }
    };
    let crear = |rt: &mut Banco| {
        clic(rt, "devices-sumar");
        clic(rt, "modo-crear");
        clic(rt, "para-eco");
        clic(rt, "devices-seguir");
        esperar(rt, "el código", |rt| hay(rt, "eco-grande"));
        codigo(rt).unwrap()
    };
    // Cerrar el diálogo lo cancela.
    let primero = crear(&mut rt);
    tecla(&mut rt, Key::Escape);
    let usa = b.eco.clone().inviting_at(a.port);
    std::thread::sleep(std::time::Duration::from_millis(200));
    assert!(usa.join(&primero, "studio").unwrap().wait().is_err());

    let segundo = crear(&mut rt);
    let mut uniendo = usa.join(&segundo, "studio").unwrap();
    esperar(&mut rt, "el pedido", |rt| hay(rt, "eco-pedido-0"));
    assert!(!hay(&rt, "devices-dialogo"));
    clic(&mut rt, "eco-siempre-0");
    until(|| uniendo.done()).unwrap();
    esperar(&mut rt, "la fila", |rt| fila(rt).is_some());

    // Con Devices cerrada también se ve.
    clic(&mut rt, "abrir-devices");
    let mut pide = b.eco.ask_full("studio").unwrap();
    esperar(&mut rt, "el pedido", |rt| hay(rt, "eco-pedido-0"));
    clic(&mut rt, "eco-no-0");
    assert!(until(|| pide.done()).is_err());
    assert!(!hay(&rt, "eco-pedido-0"));
    let mut pide = b.eco.ask_full("studio").unwrap();
    esperar(&mut rt, "el pedido", |rt| hay(rt, "eco-pedido-0"));
    clic(&mut rt, "eco-siempre-0");
    until(|| pide.done()).unwrap();
    esperar(&mut rt, "permitida", |rt| {
        puede_aca(rt).is_some_and(|r| r.full)
    });
    assert_eq!(rt.state().acciones.carteles.len(), 0);
}

#[test]
#[ignore = "necesita un servidor de T3 de prueba"]
fn en_vivo_abre_los_hilos_de_otra_pc() {
    let t3 = PathBuf::from(std::env::var_os("T4_OTRO_T3").expect("falta T4_OTRO_T3"));
    let id = Almacen::en(casa()).unwrap().servidores().unwrap()[0]
        .id
        .clone();
    let (a, b) = (Fake::new("a").unwrap(), Fake::new("b").unwrap());
    a.pair(&b);
    let otra = a.eco.look().unwrap().computers.remove(0);
    a.eco.allow(&otra, true).unwrap();
    let bin = a.home.join(".t3/bin");
    std::fs::create_dir_all(&bin).unwrap();
    std::os::unix::fs::symlink(t3.join("userdata"), a.home.join(".t3/userdata")).unwrap();
    // Como queda el comando cuando la app se movió: se usa la que está corriendo.
    let roto = "#!/bin/sh\necho 'T3 Code has moved or been removed.' >&2\nexit 127\n";
    std::fs::write(bin.join("t3"), roto).unwrap();
    let mut chmod = std::process::Command::new("chmod");
    assert!(
        chmod
            .arg("+x")
            .arg(bin.join("t3"))
            .status()
            .unwrap()
            .success()
    );

    let datos = b.home.join("t4");
    let abrir = || {
        let programa = b.eco.clone();
        let datos = datos.clone();
        let mut rt = nueva(move |s| {
            s.eco.programa = Some(programa);
            s.conectar(Almacen::en(datos).unwrap(), Arc::new(|| {}))
                .unwrap();
        });
        clic(&mut rt, "abrir-devices");
        rt
    };
    // Sin tocar nada: con acceso completo, sus hilos se ven.
    let mut rt = abrir();
    let ya = std::time::Instant::now();
    esperar(&mut rt, "conectada", |rt| conectado(rt, &id));
    println!("conectada en {:?}", ya.elapsed());
    // Una sola fila, sus hilos en la barra, y no se la confunde con esta PC.
    esperar(&mut rt, "una fila", |rt| {
        rt.state()
            .devices
            .equipos
            .iter()
            .filter(|e| e.eco.is_some())
            .count()
            == 1
            && rt
                .state()
                .devices
                .equipos
                .iter()
                .any(|e| *e.id == *id && e.eco.is_some())
    });
    assert!(!rt.state().es_esta_pc(&id.as_str().into()));
    assert!(!rt.state().barra.filas.is_empty());
    drop(rt);
    // Al abrir de nuevo se conecta solo.
    let mut rt = abrir();
    let ya = std::time::Instant::now();
    esperar(&mut rt, "conectada otra vez", |rt| conectado(rt, &id));
    println!("al volver, en {:?}", ya.elapsed());
    let fila = format!("abrir-{id}");
    esperar(&mut rt, "la fila", |rt| hay(rt, &fila));
    clic(&mut rt, &fila);
    clic(&mut rt, &format!("sacar-{id}"));
    clic(&mut rt, "sacar-si");
    esperar(&mut rt, "sacada", |rt| {
        rt.state().devices.equipos.is_empty()
    });
    assert!(
        Almacen::en(datos.clone())
            .unwrap()
            .servidores()
            .unwrap()
            .is_empty()
    );
}

#[test]
#[ignore = "saca las capturas"]
fn capturas_de_eco() {
    let mut rt = nueva(|s| {
        s.congelar(Arc::new(inventada::variada(s.ahora_ms())));
        s.eco.programa = Some(Eco::at("/nada".into(), "/nada".into()));
        let uno = |name: &str, alias: Option<&str>, here| t4_eco::Computer {
            name: name.into(),
            alias: alias.map(str::to_owned),
            key: Some(name.into()),
            address: None,
            here: Some(here),
        };
        let todo = Rights {
            full: true,
            watch: true,
            ..Rights::default()
        };
        let algo = Rights {
            folders: vec![Folder {
                name: "website".into(),
                write: true,
                run: false,
            }],
            ..Rights::default()
        };
        s.eco.mirada = Look {
            on: true,
            computers: vec![
                uno("Linux box", Some("linux"), algo),
                uno("Studio", Some("studio"), todo.clone()),
                uno("Old laptop", None, Rights::default()),
            ],
        };
        let alla = |rights| There {
            address: String::new(),
            micros: 80,
            rights,
        };
        s.eco.alla.insert("linux".into(), Ok(alla(todo)));
        let no = Err("That computer did not answer.".into());
        s.eco.alla.insert("studio".into(), no);
    });
    clic(&mut rt, "abrir-devices");
    clic(&mut rt, "abrir-eco:Linux box");
    rt.update(|s, _| s.eco.pedidos = pedidos_inventados());
    cuadros(&mut rt, 3);
    guardar_foto(&mut rt, "3-eco");
    rt.update(|s, _| s.eco.pedidos.clear());
    clic(&mut rt, "devices-sumar");
    clic(&mut rt, "modo-crear");
    clic(&mut rt, "para-eco");
    guardar_foto(&mut rt, "3-eco-crear");
    rt.update(|s, _| {
        let vence = s.ahora_ms() + 5 * 60_000 - 1;
        s.devices.codigo_de_eco_inventado(vence);
    });
    cuadros(&mut rt, 3);
    guardar_foto(&mut rt, "3-eco-codigo");
}

fn pedidos_inventados() -> Vec<Ask> {
    t4_eco::read_asks(
        "pending\t7389-7930\tK\tboth:8443:Office\t\tT1\nrequest\tT2\tK\tLinux box\t--pc\trwxtg\t0\t\n",
    )
}
