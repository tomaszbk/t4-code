//! Devices y los avisos con la ventana entera, sin ventana: con datos inventados y, las que dicen
//! `ignore`, contra dos servidores de prueba.
//!
//!     T4_HOME=… T4_OTRA=… cargo test -p t4 -- --ignored en_vivo
//!
//! `T4_HOME` y `T4_OTRA` son dos carpetas de datos, cada una emparejada con un servidor.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use rune::{Key, SecretInput};
use serde_json::json;
use t3_actions::devices::{Access, DeviceKind};
use t3_actions::{Message, RuntimeMode, Selection, Server};
use t3_state::Link;
use t3_state::sidebar::{Connection, ThreadKey};

use crate::almacen::{self, Almacen, Servidor};
use crate::avisos::Clase;
use crate::devices::{Conexion, Equipo, Estado, INVITACION};
use crate::inventada;
use crate::medir::Banco;
use crate::pruebas::con_servidor::{abrir_en, casa, esperar, hilos};
use crate::pruebas::{clic, cuadros, hay, nueva, tecla};

const DIA: i64 = 24 * 60 * 60 * 1000;

fn inventados(ahora: i64) -> Vec<Equipo> {
    let uno = |id: &str, nombre: &str, clase, estado, nivel, sentido| Equipo {
        id: id.into(),
        nombre: nombre.into(),
        clase,
        estado,
        conexiones: vec![Conexion {
            via: if sentido == "Used from this app" || clase == DeviceKind::ThisComputer {
                "T4"
            } else {
                "T3 Code"
            },
            estado,
            nivel: Some(nivel),
            sentido,
        }],
        visto: None,
        vence: None,
        de_la_app: false,
        app_local: false,
        enlazada: false,
        direcciones: vec![],
        eco: None,
    };
    use DeviceKind as C;
    use Estado as E;
    let (ellos, aca) = ("Agents here can use it", "Can use this computer");
    let mut v = vec![
        uno(
            "a",
            "Studio",
            C::ThisComputer,
            E::Conectado,
            "Full access",
            "",
        ),
        uno("b", "Linux box", C::Computer, E::Conectado, "Auto", ellos),
        uno(
            "c",
            "Old laptop",
            C::Computer,
            E::SinConexion,
            "Full access",
            "Used from this app",
        ),
        uno("d", "Office", C::Computer, E::Vencido, "Read only", ellos),
        uno("e", "Phone", C::Phone, E::Conectado, "Can run agents", aca),
    ];
    v[0].de_la_app = true;
    v[1].de_la_app = true;
    v[2].de_la_app = true;
    v[2].visto = Some(ahora - 3 * DIA);
    v[2].vence = Some(ahora + 4 * DIA);
    v
}

fn con_equipos() -> Banco {
    let mut rt = nueva(|s| {
        let ahora = s.ahora_ms();
        s.congelar(Arc::new(inventada::variada(ahora)));
        s.devices.inventados = Some(inventados(ahora));
    });
    clic(&mut rt, "abrir-devices");
    rt
}

/// Tres computadoras y un teléfono, que entran por diez lados.
fn casa_entera() -> Banco {
    use DeviceKind as C;
    let mut rt = nueva(|s| {
        let ahora = s.ahora_ms();
        s.congelar(Arc::new(inventada::variada(ahora)));
        let una = |id: &str, nombre: &str, clase, via, estado, nivel, sentido| Equipo {
            id: id.into(),
            nombre: nombre.into(),
            clase,
            estado,
            conexiones: vec![Conexion {
                via,
                estado,
                nivel: Some(nivel),
                sentido,
            }],
            visto: (estado == Estado::SinConexion).then_some(ahora - DIA),
            vence: None,
            de_la_app: via == "T4" && clase != C::App,
            app_local: id == "s1",
            enlazada: false,
            direcciones: vec![],
            eco: None,
        };
        let (si, no) = (Estado::Conectado, Estado::SinConexion);
        let (todo, app, entra) = ("Full access", "Used from this app", "Can use this computer");
        let mut v = vec![
            una("mac", "MacBook Pro", C::ThisComputer, "T4", si, todo, app),
            una("air", "Ana MacBook Air", C::Computer, "T4", no, todo, app),
            una("asus", "ana-asus", C::Computer, "T4", si, todo, app),
            una("s1", "T3 Code Desktop", C::App, "T3 Code", si, todo, entra),
            una(
                "s2",
                "T3 Code Desktop · via Ana MacBook Air",
                C::App,
                "T3 Code",
                no,
                todo,
                entra,
            ),
            una("tel", "Phone", C::Phone, "App", si, "Can run agents", entra),
            una("s3", "T4 phone", C::App, "T4", no, todo, entra),
            una(
                "eco:1",
                "macbookair",
                C::Computer,
                "Eco",
                Estado::Vinculado,
                todo,
                "Both ways",
            ),
            una(
                "eco:2",
                "linux-box",
                C::Computer,
                "Eco",
                Estado::Vinculado,
                "Some access",
                "Both ways",
            ),
            una(
                "s4",
                "Read only test",
                C::App,
                "App",
                no,
                "Read only",
                entra,
            ),
        ];
        v[2].conexiones.push(Conexion {
            via: "T3 Code",
            estado: si,
            nivel: Some("Auto"),
            sentido: "Agents here can use it",
        });
        s.devices.inventados = Some(v);
    });
    clic(&mut rt, "abrir-devices");
    rt
}

fn aparatos(rt: &Banco) -> Vec<(String, usize)> {
    let todos = rt.state().devices.aparatos.iter();
    todos.map(|a| (a.id.to_string(), a.partes.len())).collect()
}

#[test]
fn una_fila_por_aparato_y_lo_que_no_se_sabe_se_dice_una_vez() {
    let mut rt = casa_entera();
    let ve = |rt: &Banco| -> Vec<String> {
        aparatos(rt)
            .into_iter()
            .map(|a| format!("{}{}", a.0, a.1))
            .collect()
    };
    assert_eq!(
        ve(&rt),
        ["mac2", "air3", "asus1", "tel1", "eco:21", "s31", "s41"]
    );
    assert!(hay(&rt, "devices-otros"));
    clic(&mut rt, "abrir-asus");
    // Las dos formas de usarla, cada una con su permiso.
    assert!(hay(&rt, "conexion-asus-0") && hay(&rt, "conexion-asus-1"));
    clic(&mut rt, "aparato-igual");
    assert!(!hay(&rt, "igual-a-s3"), "con una suelta no se la iguala");
    clic(&mut rt, "igual-a-eco:2");
    assert!(hay(&rt, "conexion-eco:2-0"), "queda abierta, con las dos");
    clic(&mut rt, "abrir-s3");
    clic(&mut rt, "aparato-igual");
    clic(&mut rt, "igual-a-tel");
    assert_eq!(ve(&rt), ["mac2", "air3", "asus2", "tel2", "s41"]);
    // Y se puede volver atrás.
    clic(&mut rt, "separar-s3");
    assert_eq!(ve(&rt), ["mac2", "air3", "asus2", "tel1", "s31", "s41"]);
}

fn pegar(rt: &mut Banco, texto: &str) {
    rt.update(|s, tx| {
        let d = s.devices.dialogo.as_mut().unwrap();
        d.invitacion = SecretInput::new(texto.to_owned()).single_line();
        tx.focus(INVITACION, false);
    });
    cuadros(rt, 3);
}

#[test]
fn devices_ocupa_el_lugar_del_chat_y_se_cierra() {
    let mut rt = con_equipos();
    assert!(hay(&rt, "devices") && !hay(&rt, "chat"));
    for id in ["a", "b", "c", "d", "e"] {
        assert!(hay(&rt, &format!("equipo-{id}")));
    }
    // Solo se saca lo que la app tiene guardado, y esta PC no.
    for (id, se_saca) in [("a", false), ("e", false), ("c", true)] {
        clic(&mut rt, &format!("abrir-{id}"));
        assert_eq!(hay(&rt, &format!("sacar-{id}")), se_saca, "{id}");
    }
    clic(&mut rt, "sacar-c");
    assert!(hay(&rt, "sacar-si"));
    // Escape va de a un paso.
    clic(&mut rt, "devices-sumar");
    assert!(hay(&rt, "devices-dialogo") && !hay(&rt, "sacar-si"));
    tecla(&mut rt, Key::Escape);
    assert!(!hay(&rt, "devices-dialogo") && hay(&rt, "devices"));
    tecla(&mut rt, Key::Escape);
    assert!(!hay(&rt, "devices") && hay(&rt, "chat"));
    // Elegir un hilo también vuelve al chat.
    clic(&mut rt, "abrir-devices");
    let k = hilos(&rt)[0].clone();
    rt.update(|s, tx| s.abrir(&k, tx));
    cuadros(&mut rt, 3);
    assert!(hay(&rt, "chat"));
}

#[test]
fn el_dialogo_pide_lo_que_falta_y_no_guarda_el_codigo() {
    let mut rt = con_equipos();
    clic(&mut rt, "devices-sumar");
    assert!(!hay(&rt, "devices-direccion") && !hay(&rt, "nivel-auto"));
    pegar(&mut rt, "SUELTO");
    assert!(hay(&rt, "devices-direccion"));
    pegar(&mut rt, "http://pc:1/pair#token=ENTERO");
    assert!(hay(&rt, "devices-destino") && !hay(&rt, "devices-direccion"));
    clic(&mut rt, "para-agentes");
    assert!(hay(&rt, "nivel-auto"));
    clic(&mut rt, "nivel-full-access");
    let nivel = |rt: &Banco| rt.state().devices.dialogo.as_ref().unwrap().nivel;
    assert_eq!(nivel(&rt), Access::FullAccess);
    // Cambiar de lado empieza de cero, y conserva lo elegido.
    clic(&mut rt, "modo-crear");
    clic(&mut rt, "modo-pegar");
    let d = rt.state().devices.dialogo.as_ref().unwrap();
    assert!(d.invitacion.is_empty());
    assert_eq!(d.nivel, Access::FullAccess);
}

pub fn guardar_foto(rt: &mut Banco, nombre: &str) {
    let Some(carpeta) = std::env::var_os("T4_CAPTURAS").map(PathBuf::from) else {
        return;
    };
    for (tema, oscuro) in [("claro", false), ("oscuro", true)] {
        rt.update(|s, _| s.forzado = Some(oscuro));
        cuadros(rt, 20);
        let f = rt.read_rgba_buffer().unwrap();
        let png = rune::image::encode_png_rgba8(f.width, f.height, &f.bytes).unwrap();
        std::fs::write(carpeta.join(format!("{nombre}-{tema}.png")), png).unwrap();
    }
}

fn aviso_inventado(key: ThreadKey, titulo: &str, pide: bool) -> t3_state::shell::alert::Alerts {
    use t3_state::shell::alert::{Alert, Alerts};
    use t3_state::sidebar::Status;
    Alerts {
        environment: key.environment,
        live: true,
        threads: vec![Alert {
            thread: key.thread,
            title: titulo.into(),
            status: if pide {
                Status::Approval
            } else {
                Status::Working
            },
            attention: pide.then(|| "Approval:p".into()),
            has_request: pide,
            completed: None,
            wake: false,
            quiet: false,
            snoozed: false,
            visited: None,
        }],
    }
}

#[test]
fn el_aviso_va_a_donde_hace_falta_y_su_clic_abre_el_hilo() {
    let mut rt = nueva(|s| s.congelar(Arc::new(inventada::variada(s.ahora_ms()))));
    let k = hilos(&rt)[0].clone();
    let pasa = |rt: &mut Banco, pide| {
        rt.update(|s, tx| {
            s.mirar_avisos(vec![aviso_inventado(k.clone(), "Uno", pide)]);
            tx.request_poll();
        });
        cuadros(rt, 3);
    };
    // Al frente, mirando otra cosa: un cartel.
    rt.update(|s, _| s.avisos.al_frente = true);
    pasa(&mut rt, false);
    pasa(&mut rt, true);
    assert_eq!(rt.state().avisos.carteles.len(), 1);
    let id = rt.state().avisos.carteles[0].id;
    clic(&mut rt, &format!("cartel-abrir-{id}"));
    assert_eq!(rt.state().activo.as_ref(), Some(&k));
    assert!(rt.state().avisos.carteles.is_empty());
    // Al frente y mirándolo: nada.
    pasa(&mut rt, false);
    pasa(&mut rt, true);
    assert!(rt.state().avisos.carteles.is_empty() && rt.state().avisos.mandados.is_empty());
    // Con Devices encima no se lo está mirando.
    clic(&mut rt, "abrir-devices");
    pasa(&mut rt, false);
    pasa(&mut rt, true);
    assert_eq!(rt.state().avisos.carteles.len(), 1);
    // La app atrás: al sistema, aunque sea el hilo abierto.
    rt.update(|s, tx| {
        s.avisos.al_frente = false;
        s.abrir(&k, tx);
    });
    pasa(&mut rt, false);
    pasa(&mut rt, true);
    let s = &rt.state().avisos;
    assert_eq!(
        (s.mandados.len(), s.mandados[0].titulo),
        (1, "Approval needed")
    );
    assert!(s.sonidos.is_empty());
    // Con sonido y nada más: suena, y no aparece nada.
    use crate::ajustes::Avisar;
    rt.update(|s, tx| s.preferir(|p| p.notification_mode = Avisar::Sound, tx));
    pasa(&mut rt, false);
    pasa(&mut rt, true);
    let s = &rt.state().avisos;
    assert_eq!((s.mandados.len(), &s.sonidos[..]), (1, &[Clase::Pide][..]));
    // Apagados: nada.
    rt.update(|s, tx| s.preferir(|p| p.notification_mode = Avisar::Off, tx));
    pasa(&mut rt, false);
    pasa(&mut rt, true);
    let s = &rt.state().avisos;
    assert_eq!((s.mandados.len(), s.sonidos.len()), (1, 1));
}

#[test]
fn el_codigo_se_puede_leer_con_la_camara_hasta_que_vence() {
    let mut rt = con_equipos();
    clic(&mut rt, "devices-sumar");
    clic(&mut rt, "modo-crear");
    for (falta, se_ve) in [(60_000, true), (-1, false)] {
        rt.update(|s, _| s.devices.codigo_inventado(s.ahora_ms() + falta));
        cuadros(&mut rt, 3);
        assert_eq!(hay(&rt, "codigo-qr"), se_ve);
    }
}

#[test]
fn lo_que_lee_la_camara_queda_escrito_y_no_entra_solo() {
    let mut rt = con_equipos();
    rt.update(|s, tx| s.abrir_invitacion("https://example.com", tx));
    cuadros(&mut rt, 3);
    assert!(rt.state().devices.dialogo.is_none());
    let enlace = "http://192.168.1.20:3773/pair#token=INVENTADO";
    rt.update(|s, tx| s.abrir_invitacion(enlace, tx));
    cuadros(&mut rt, 3);
    let d = rt.state().devices.dialogo.as_ref().unwrap();
    assert_eq!(d.destino().as_deref(), Some("http://192.168.1.20:3773"));
    assert!(!d.ocupado && hay(&rt, "devices-destino"));
}

#[test]
#[ignore = "saca las capturas"]
fn capturas_de_devices() {
    let mut rt = casa_entera();
    guardar_foto(&mut rt, "aparatos");
    clic(&mut rt, "abrir-air");
    guardar_foto(&mut rt, "aparatos-abierto");
    rt.resize((400.0, 860.0), 2.0).unwrap();
    cuadros(&mut rt, 4);
    rt.update(|s, tx| s.abrir_devices(true, tx));
    cuadros(&mut rt, 4);
    clic(&mut rt, "abrir-air");
    guardar_foto(&mut rt, "aparatos-celular");
    clic(&mut rt, "aparato-igual");
    guardar_foto(&mut rt, "aparatos-igual");
    let mut rt = con_equipos();
    guardar_foto(&mut rt, "2E-devices");
    clic(&mut rt, "devices-sumar");
    pegar(&mut rt, "http://192.168.1.20:3773/pair#token=INVENTADO");
    clic(&mut rt, "para-agentes");
    guardar_foto(&mut rt, "2E-usar-codigo");
    clic(&mut rt, "modo-crear");
    rt.update(|s, _| {
        let vence = s.ahora_ms() + 5 * 60_000 - 1;
        s.devices.codigo_inventado(vence);
    });
    cuadros(&mut rt, 3);
    guardar_foto(&mut rt, "2E-crear-codigo");
    let mut rt = nueva(|s| {
        s.congelar(Arc::new(inventada::variada(s.ahora_ms())));
        s.avisos.al_frente = true;
    });
    let todos = hilos(&rt);
    rt.update(|s, tx| s.abrir(&todos[1], tx));
    for pide in [false, true] {
        let a = aviso_inventado(todos[0].clone(), "Fix the login form", pide);
        rt.update(|s, tx| {
            s.mirar_avisos(vec![a]);
            tx.request_poll();
        });
        cuadros(&mut rt, 2);
    }
    guardar_foto(&mut rt, "2E-aviso");
}

/// Con lo que se sabe de cada uno, queda una fila por aparato y nada suelto.
#[test]
#[ignore = "saca las capturas"]
fn capturas_de_los_aparatos_juntos() {
    let mut rt = casa_entera();
    rt.update(|s, tx| {
        let v = s.devices.inventados.as_mut().unwrap();
        v.retain(|e| *e.id != *"s4");
        for e in v.iter_mut() {
            let d = match &*e.id {
                "asus" | "eco:2" => "192.168.1.40",
                "tel" | "s3" => "100.0.0.9",
                _ => continue,
            };
            e.direcciones = vec![d.into()];
            e.enlazada = &*e.id == "asus";
            e.de_la_app = false;
        }
        let por = "This app could not reach that computer.";
        s.devices.sin_hilos.insert("asus".into(), por.into());
        tx.request_poll();
    });
    cuadros(&mut rt, 3);
    let filas: Vec<_> = aparatos(&rt).into_iter().map(|a| a.0).collect();
    assert_eq!(filas, ["mac", "air", "asus", "tel"]);
    assert!(!hay(&rt, "devices-otros"));
    guardar_foto(&mut rt, "2E-juntos");
    clic(&mut rt, "abrir-asus");
    assert!(hay(&rt, "hilos-otra-vez"));
    guardar_foto(&mut rt, "2E-juntos-abierta");
}

pub fn de(carpeta: &Path) -> Servidor {
    let s = Almacen::en(carpeta.into()).unwrap().servidores().unwrap();
    assert!(!s[0].url.contains("3773"));
    s[0].clone()
}

fn otra() -> Servidor {
    de(&PathBuf::from(
        std::env::var_os("T4_OTRA").expect("falta T4_OTRA"),
    ))
}

/// Una carpeta de datos nueva, emparejada solo con `s`.
pub fn carpeta_con(s: &Servidor) -> PathBuf {
    let raiz = casa().join(format!("prueba-{}", t3_wire::new_id()));
    let a = Almacen::en(raiz.clone()).unwrap();
    a.guardar_servidor(s.clone()).unwrap();
    raiz
}

pub fn accion(s: &Servidor) -> Server {
    Server::new(Link::open(s.sesion()).unwrap())
}

/// Un hilo del agente de guion que hace `pasos`.
pub fn hilo_de_guion(server: &Server, pasos: &str, permisos: RuntimeMode) -> String {
    let carpeta = casa().join("proyecto-de-prueba");
    std::fs::create_dir_all(&carpeta).unwrap();
    let p = server
        .add_project(&carpeta.to_string_lossy(), true)
        .unwrap();
    let mut nuevo = server
        .new_thread(
            &server.config().unwrap(),
            &json!({ "id": p.id, "workspaceRoot": carpeta }),
            Some(&Selection::new("guion", "guion")),
            0,
        )
        .unwrap();
    assert_eq!(
        nuevo.selection.instance, "guion",
        "este servidor no tiene el agente de guion: contestaría uno de verdad"
    );
    nuevo.runtime_mode = permisos;
    let m = Message::new(format!("guion\n{pasos}\nfin"));
    server.launch(&nuevo, Some(&m)).unwrap();
    nuevo.id
}

fn hecho(rt: &Banco) -> bool {
    let d = rt.state().devices.dialogo.as_ref().unwrap();
    assert_eq!(d.falla, None);
    d.hecho.is_some()
}

pub fn conectado(rt: &Banco, id: &str) -> bool {
    let e = &rt.state().barra.lado.environments;
    e.iter()
        .any(|e| *e.id == *id && e.link == Connection::Online)
}

/// Ningún archivo de la carpeta contiene `secreto`.
fn no_quedo_en(carpeta: &Path, secreto: &str) {
    for e in std::fs::read_dir(carpeta).unwrap() {
        let ruta = e.unwrap().path();
        if ruta.is_dir() {
            no_quedo_en(&ruta, secreto);
        } else {
            let b = String::from_utf8_lossy(&std::fs::read(&ruta).unwrap()).into_owned();
            assert!(!b.contains(secreto), "{}", ruta.display());
        }
    }
}

#[test]
#[ignore = "necesita dos servidores de prueba"]
fn en_vivo_sumar_sacar_y_crear_codigos() {
    let (aca, alla) = (de(&casa()), otra());
    let (server_aca, server_alla) = (accion(&aca), accion(&alla));
    let hilo = hilo_de_guion(&server_alla, "di Hola.", RuntimeMode::FullAccess);
    let raiz = carpeta_con(&aca);
    let mut rt = abrir_en(&raiz);
    esperar(&mut rt, "la primera", |rt| conectado(rt, &aca.id));
    clic(&mut rt, "abrir-devices");
    esperar(&mut rt, "esta PC con su nivel", |rt| {
        let e = &rt.state().devices.equipos;
        e.first().is_some_and(|e| {
            e.clase == DeviceKind::ThisComputer
                && e.conexiones[0].nivel.is_some()
                && e.estado == Estado::Conectado
        })
    });

    // Sumar la otra con una invitación: su hilo aparece en la barra sin reiniciar.
    let suma = |rt: &mut Banco| {
        let i = server_alla.invite_app("T4", None).unwrap();
        clic(rt, "devices-sumar");
        pegar(rt, &i.url(&alla.url));
        clic(rt, "devices-seguir");
        esperar(rt, "que se sume", hecho);
        clic(rt, "devices-salir");
        i.code
    };
    let codigo = suma(&mut rt);
    esperar(&mut rt, "su hilo en la barra", |rt| {
        conectado(rt, &alla.id) && hilos(rt).iter().any(|k| *k.thread == *hilo)
    });
    assert!(conectado(&rt, &aca.id));
    no_quedo_en(&raiz, &codigo);
    // De nuevo, ya estando: se actualiza sin error y no se repite.
    suma(&mut rt);
    esperar(&mut rt, "que vuelva", |rt| conectado(rt, &alla.id));
    assert_eq!(rt.state().servidores.len(), 2);

    // Un código gastado se explica, y no se suma nada.
    clic(&mut rt, "devices-sumar");
    pegar(&mut rt, &format!("{}/pair#token={codigo}", alla.url));
    clic(&mut rt, "devices-seguir");
    esperar(&mut rt, "la explicación", |rt| {
        rt.state().devices.dialogo.as_ref().unwrap().falla.is_some()
    });
    tecla(&mut rt, Key::Escape);

    // Sacarla: se va de la barra y del disco. Lo que quedaba no se pierde.
    clic(&mut rt, &format!("abrir-{}", alla.id));
    clic(&mut rt, &format!("sacar-{}", alla.id));
    clic(&mut rt, "sacar-si");
    esperar(&mut rt, "que se vaya", |rt| {
        rt.state().barra.lado.environments.len() == 1 && conectado(rt, &aca.id)
    });
    assert!(!hilos(&rt).iter().any(|k| *k.thread == *hilo));
    assert_eq!(
        Almacen::en(raiz.clone())
            .unwrap()
            .servidores()
            .unwrap()
            .len(),
        1
    );

    // Crear un código para una app, y usarlo desde otra carpeta.
    let crear = |rt: &mut Banco, para: &str| {
        clic(rt, "devices-sumar");
        clic(rt, "modo-crear");
        clic(rt, para);
        clic(rt, "devices-seguir");
        esperar(rt, "el código", |rt| {
            let d = rt.state().devices.dialogo.as_ref().unwrap();
            assert_eq!(d.falla, None);
            d.codigo.is_some()
        });
        let d = rt.state().devices.dialogo.as_ref().unwrap();
        assert!(!d.a_la_vista);
        d.codigo.as_ref().unwrap().invitacion.code.clone()
    };
    let codigo = crear(&mut rt, "para-app");
    let celular = raiz.join("celular");
    let celular = Almacen::en(celular).unwrap();
    almacen::emparejar(&celular, &aca.url, &codigo).unwrap();
    esperar(&mut rt, "que se note que se usó", hecho);
    clic(&mut rt, "devices-salir");

    // Y uno para los agentes de la otra PC, que lo usa con el mismo nivel.
    let codigo = crear(&mut rt, "para-agentes");
    let urls = [aca.url.clone()];
    server_alla.link_to(&urls, &codigo, Access::Auto).unwrap();
    esperar(&mut rt, "que se note que se usó", hecho);
    clic(&mut rt, "devices-salir");
    server_alla.unlink(&aca.id).unwrap();

    // Al revés: los agentes de esta usan la otra.
    let i = server_alla.invite_computer(Access::Auto).unwrap();
    clic(&mut rt, "devices-sumar");
    pegar(&mut rt, &i.url(&alla.url));
    clic(&mut rt, "para-agentes");
    clic(&mut rt, "devices-seguir");
    esperar(&mut rt, "que se unan", hecho);
    clic(&mut rt, "devices-salir");
    esperar(&mut rt, "su fila con el nivel", |rt| {
        let e = &rt.state().devices.equipos;
        e.iter()
            .any(|e| *e.id == *alla.id && e.conexiones.iter().any(|c| c.nivel == Some("Auto")))
    });
    server_aca.unlink(&alla.id).unwrap();
    no_quedo_en(&raiz, &codigo);
    drop(rt);
    std::fs::remove_dir_all(raiz).unwrap();
}

#[test]
#[ignore = "necesita dos servidores de prueba"]
fn en_vivo_avisa_una_vez_y_nada_de_lo_viejo() {
    let (aca, alla) = (de(&casa()), otra());
    let servers = [accion(&aca), accion(&alla)];
    // Terminó antes de abrir.
    let viejo = hilo_de_guion(&servers[0], "di Viejo.", RuntimeMode::FullAccess);
    let termino = |id: &str| {
        let p = servers[0].thread(id).unwrap();
        p.runs.iter().any(|r| r["status"] == "completed")
    };
    let limite = Instant::now() + Duration::from_secs(8);
    while !termino(&viejo) {
        assert!(Instant::now() < limite, "el viejo no terminó");
        std::thread::sleep(Duration::from_millis(50));
    }
    let raiz = carpeta_con(&aca);
    let a = Almacen::en(raiz.clone()).unwrap();
    a.guardar_servidor(alla.clone()).unwrap();
    let mut rt = abrir_en(&raiz);
    esperar(&mut rt, "las dos y el viejo", |rt| {
        conectado(rt, &aca.id)
            && conectado(rt, &alla.id)
            && hilos(rt).iter().any(|k| *k.thread == *viejo)
    });
    let secreto = json!({ "label": "Clave", "reason": "probar" });
    let casos = [
        ("di Listo.".to_owned(), "Thread completed"),
        ("permiso ls".to_owned(), "Approval needed"),
        ("error se rompió".to_owned(), "Thread failed"),
        (format!("mcp request_secret {secreto}"), "Input needed"),
    ];
    // Uno en cada servidor.
    let mut nuevos = Vec::new();
    for (n, (pasos, titulo)) in casos.iter().enumerate() {
        let pasos = format!("espera 1500\n{pasos}");
        let id = hilo_de_guion(&servers[n % 2], &pasos, RuntimeMode::ApprovalRequired);
        nuevos.push((id, *titulo));
    }
    let de_hilo = |rt: &Banco, id: &str| -> Vec<&'static str> {
        let m = rt.state().avisos.mandados.iter();
        m.filter(|a| *a.key.thread == *id)
            .map(|a| a.titulo)
            .collect()
    };
    esperar(&mut rt, "los cuatro avisos", |rt| {
        nuevos.iter().all(|(id, _)| !de_hilo(rt, id).is_empty())
    });
    // Un rato más, y con la lista reabierta: ninguno se repite.
    rt.update(|s, tx| {
        s.abrir_lista().unwrap();
        tx.request_poll();
    });
    let hasta = Instant::now() + Duration::from_secs(3);
    esperar(&mut rt, "un rato", |_| Instant::now() > hasta);
    for (id, titulo) in &nuevos {
        assert_eq!(de_hilo(&rt, id), [*titulo]);
    }
    assert!(de_hilo(&rt, &viejo).is_empty());
    let terminados = rt.state().avisos.mandados.iter();
    let terminados =
        terminados.filter(|a| a.clase == Clase::Termino && nuevos[0].0 == *a.key.thread);
    assert_eq!(terminados.count(), 1);
    // El clic en el aviso del sistema abre el hilo.
    let k = ThreadKey {
        environment: aca.id.as_str().into(),
        thread: nuevos[0].0.as_str().into(),
    };
    rt.update(|s, tx| {
        s.avisos.tocar(k.clone());
        tx.request_poll();
    });
    cuadros(&mut rt, 3);
    assert_eq!(rt.state().activo.as_ref(), Some(&k));
    drop(rt);
    // Al abrir de nuevo, nada de esto se avisa.
    let mut rt = abrir_en(&raiz);
    esperar(&mut rt, "las dos de nuevo", |rt| {
        conectado(rt, &aca.id) && conectado(rt, &alla.id)
    });
    cuadros(&mut rt, 60);
    assert!(rt.state().avisos.mandados.is_empty());
    drop(rt);
    std::fs::remove_dir_all(raiz).unwrap();
}

/// Con `T4_HOME` y `T4_OTRA` como arriba. Deja a las dos sin vincular.
#[test]
#[ignore = "necesita dos servidores de prueba"]
fn en_vivo_los_hilos_de_una_vinculada_aparecen_solos() {
    use t3_actions::devices::Access;
    let (aca, alla) = (de(&casa()), otra());
    let (server_aca, server_alla) = (accion(&aca), accion(&alla));
    let hilo = hilo_de_guion(&server_alla, "di Hola.", RuntimeMode::FullAccess);
    let vincular = |nivel| {
        server_aca
            .link_with(&server_alla, std::slice::from_ref(&alla.url), nivel)
            .unwrap()
    };
    let sus_hilos =
        |rt: &Banco| conectado(rt, &alla.id) && hilos(rt).iter().any(|k| *k.thread == *hilo);
    // Con menos que acceso completo no alcanza, y no se inventa un error.
    vincular(Access::Auto);
    let raiz = carpeta_con(&aca);
    let mut rt = abrir_en(&raiz);
    esperar(&mut rt, "la primera", |rt| conectado(rt, &aca.id));
    esperar(&mut rt, "mirar", |rt| !rt.state().devices.trayendo);
    assert_eq!(rt.state().servidores.len(), 1);
    assert!(rt.state().devices.sin_hilos.is_empty());
    drop(rt);

    vincular(Access::FullAccess);
    let ya = std::time::Instant::now();
    let mut rt = abrir_en(&raiz);
    esperar(&mut rt, "sus hilos, sin tocar nada", sus_hilos);
    println!("en {:?}", ya.elapsed());
    clic(&mut rt, "abrir-devices");
    let fila = format!("abrir-{}", alla.id);
    esperar(&mut rt, "la fila", |rt| hay(rt, &fila));
    clic(&mut rt, &fila);
    esperar(&mut rt, "el enlace", |rt| {
        let mut e = rt.state().devices.equipos.iter();
        e.any(|e| *e.id == *alla.id && e.enlazada && e.de_la_app)
    });
    // Mientras estén vinculadas no se la saca de la barra.
    cuadros(&mut rt, 3);
    assert!(!hay(&rt, &format!("sacar-{}", alla.id)) && !hay(&rt, "sus-hilos"));
    drop(rt);
    // Al volver ya está, y no se entra de nuevo.
    let entradas = || server_alla.access().unwrap().sessions.len();
    let antes = entradas();
    let mut rt = abrir_en(&raiz);
    esperar(&mut rt, "de nuevo", sus_hilos);
    esperar(&mut rt, "mirar", |rt| !rt.state().devices.trayendo);
    assert_eq!((entradas(), rt.state().servidores.len()), (antes, 2));
    drop(rt);
    server_aca.unlink(&alla.id).unwrap();
    std::fs::remove_dir_all(raiz).unwrap();
}
