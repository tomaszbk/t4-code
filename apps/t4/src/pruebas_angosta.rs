//! La vista de un celular: una pantalla por vez, y nada se sale por los costados.

use std::sync::Arc;

use rune::Key;
use serde_json::json;

use crate::compositor::ESCRIBIR;
use crate::hilo::Abierto;
use crate::medir::{Banco, banco};
use crate::pruebas::{clic, cuadros, hay, proyeccion, tecla};
use crate::{barra, inventada, spec};

const ANCHO: f32 = 360.0;

fn celular() -> Banco {
    de(ANCHO, 780.0)
}

fn de(ancho: f32, alto: f32) -> Banco {
    let mut sp = spec();
    sp.setup = Some(|s, avisar| s.vista.setup(avisar, true));
    (sp.size, sp.min_size) = ((ancho, alto), None);
    let mut rt = banco(sp, 1.0, 60.0).unwrap();
    let s = rt.state_mut();
    s.congelar(Arc::new(inventada::variada(s.ahora_ms())));
    cuadros(&mut rt, 4);
    rt
}

fn con_hilo() -> Banco {
    let mut rt = celular();
    abrir_el_primero(&mut rt);
    rt
}

fn abrir_el_primero(rt: &mut Banco) {
    let filas = rt.state().barra.lado.shelves.iter().flat_map(|s| &s.rows);
    let fila = filas.map(|r| barra::clave(&r.key)).next().unwrap();
    clic(rt, &fila);
}

fn lugar(rt: &Banco, clave: &str) -> [f32; 4] {
    let mut todos = rt.runtime().elements().into_iter();
    let e = todos.rfind(|e| e.key.as_deref() == Some(clave));
    e.unwrap_or_else(|| panic!("no está {clave}")).rect
}

fn entra(rt: &Banco, clave: &str) {
    let [x, _, ancho, _] = lugar(rt, clave);
    // La vista está agrandada: la ventana mide menos puntos.
    let tope = ANCHO / rt.state().lupa.get() + 0.5;
    assert!(
        x >= -0.5 && x + ancho <= tope,
        "{clave} va de {x} a {}",
        x + ancho
    );
}

#[test]
fn se_ve_la_lista_o_el_chat_y_atras_vuelve() {
    let mut rt = celular();
    assert!(!hay(&rt, "compositor"), "al abrir está la lista");
    let filas = rt.state().barra.lado.shelves.iter().flat_map(|s| &s.rows);
    let fila = filas.map(|r| barra::clave(&r.key)).next().unwrap();
    entra(&rt, &fila);
    clic(&mut rt, &fila);
    assert!(hay(&rt, "compositor") && !hay(&rt, &fila));
    for clave in ["compositor", "titulo-hilo", "ver-archivos", "ver-cambios"] {
        entra(&rt, clave);
    }
    assert!(!hay(&rt, "terminal"));
    // El botón Atrás de Android llega como Escape.
    tecla(&mut rt, Key::Escape);
    assert!(hay(&rt, &fila) && !hay(&rt, "compositor"));
}

#[test]
fn abrir_un_hilo_no_levanta_el_teclado() {
    let rt = con_hilo();
    assert!(!rt.state().escrito().texto.focused);
}

#[test]
fn entrar_a_un_subagente_no_levanta_el_teclado() {
    let mut rt = con_hilo();
    // Se había quedado escribiendo.
    clic(&mut rt, ESCRIBIR);
    assert!(rt.state().escrito().texto.focused);
    rt.update(|s, tx| s.abrir_subagente("hijo", tx));
    cuadros(&mut rt, 2);
    let key = rt.state().activo.clone().unwrap();
    assert_eq!(&*key.thread, "hijo");
    let p = proyeccion(
        "hijo",
        json!([{"type": "user_message", "status": "completed", "text": "hola"}]),
    );
    rt.update(|s, tx| {
        s.hilos.insert(0, Abierto::quieto(key, p));
        tx.request_poll();
    });
    cuadros(&mut rt, 5);
    assert!(hay(&rt, ESCRIBIR) && !rt.state().escrito().texto.focused);
}

#[test]
fn la_caja_es_un_renglon_hasta_que_lo_escrito_no_entra() {
    let mut rt = con_hilo();
    let alto = |rt: &Banco| lugar(rt, "compositor")[3];
    let cerrada = alto(&rt);
    let poner = |rt: &mut Banco, que: &str| {
        rt.update(|s, _| s.escrito_mut().texto = rune::TextEdit::new(que));
        cuadros(rt, 20);
    };
    clic(&mut rt, crate::compositor::ESCRIBIR);
    cuadros(&mut rt, 20);
    assert!(rt.state().escrito().texto.focused);
    assert_eq!(alto(&rt), cerrada, "tocarla no la cambia");
    poner(&mut rt, "corto");
    assert_eq!(alto(&rt), cerrada);
    poner(
        &mut rt,
        "un texto que en el renglón de los botones no entra",
    );
    let abierta = alto(&rt);
    assert!(abierta > cerrada + 20.0, "{cerrada} y {abierta}");
    for clave in ["adjuntar", "elegir-modelo", "enviar"] {
        entra(&rt, clave);
    }
    // Los permisos están en el menú del modelo.
    assert!(!hay(&rt, "elegir-permisos"));
    clic(&mut rt, "elegir-modelo");
    assert!(hay(&rt, "permisos-del-pie"));
    clic(&mut rt, "elegir-modelo");
    poner(&mut rt, "corto");
    assert_eq!(alto(&rt), cerrada);
    poner(&mut rt, "uno\ndos");
    assert!(alto(&rt) > cerrada + 20.0);
}

#[test]
fn el_panel_y_devices_ocupan_todo_y_atras_los_cierra() {
    let mut rt = con_hilo();
    clic(&mut rt, "ver-archivos");
    assert!(!hay(&rt, "compositor"));
    tecla(&mut rt, Key::Escape);
    assert!(hay(&rt, "compositor"));
    tecla(&mut rt, Key::Escape);
    rt.update(|s, tx| s.abrir_devices(true, tx));
    cuadros(&mut rt, 4);
    assert!(rt.state().devices.abierta);
    tecla(&mut rt, Key::Escape);
    assert!(!rt.state().devices.abierta && !hay(&rt, "compositor"));
}

fn trabajando(rt: &mut Banco) {
    rt.state_mut().comp.datos.turno.can_interrupt = true;
}

/// Atrás esconde el teclado o vuelve: nunca frena al agente.
#[test]
fn atras_con_el_campo_elegido_vuelve_sin_frenar() {
    let mut rt = con_hilo();
    rt.state_mut().barra.buscar = rune::TextEdit::new("a");
    clic(&mut rt, crate::compositor::ESCRIBIR);
    trabajando(&mut rt);
    tecla(&mut rt, Key::Escape);
    assert!(!rt.state().comp.datos.turno.stopping);
    cuadros(&mut rt, 2);
    assert!(
        !rt.state().escrito().texto.focused,
        "ni lo reclama al volver"
    );
    assert!(rt.state().barra_a_la_vista(), "vuelve a la lista de una");
    rt.update(|s, _| s.dejar_la_barra());
    cuadros(&mut rt, 2);
    tecla(&mut rt, Key::Escape);
    assert!(rt.state().barra_a_la_vista(), "y sin un campo elegido");
    assert_eq!(rt.state().barra.buscar.text, "a");
}

/// Un celular acostado: es ancho, pero va igual que parado y entra lo que se escribe.
#[test]
fn acostado_entra_lo_que_se_escribe() {
    let mut rt = de(900.0, 390.0);
    assert!(rt.state().angosta() && !rt.state().barra.oculta);
    abrir_el_primero(&mut rt);
    assert!(hay(&rt, "encabezado"));
    let largo = "Una línea\n".repeat(30);
    rt.update(|s, _| s.escrito_mut().texto = rune::TextEdit::new(&largo));
    cuadros(&mut rt, 4);
    let [_, y, _, alto] = lugar(&rt, "compositor");
    let ventana = rt.state().alto.get();
    assert!(y >= 0.0 && y + alto <= ventana, "{y} + {alto} en {ventana}");
}

/// Tocar el aviso del último hilo que se miró, con la lista a la vista.
#[test]
fn tocar_un_aviso_abre_el_hilo_aunque_sea_el_ultimo() {
    let mut rt = con_hilo();
    tecla(&mut rt, Key::Escape);
    assert!(rt.state().barra_a_la_vista());
    rt.update(|s, tx| {
        let key = s.activo.clone().unwrap();
        s.avisos.tocar(key);
        tx.request_poll();
    });
    cuadros(&mut rt, 4);
    assert!(hay(&rt, "compositor"));
}

/// En el celular, deslizar una fila a la izquierda muestra Snooze y Settle, y pasar de largo cierra.
#[test]
fn deslizar_en_celular_muestra_pausa_y_cerrar() {
    let mut rt = de(390.0, 844.0);
    rt.state_mut().acciones.a_mano = true;
    let key = rt
        .state()
        .barra
        .filas
        .iter()
        .find_map(|f| f.hilo().filter(|r| r.can.snooze).map(|r| r.key.clone()))
        .unwrap();
    let clave = crate::barra::clave(&key);
    let pausa = format!("deslizar-pausa-{clave}");
    let cerrar = format!("deslizar-cerrar-{clave}");
    assert!(!hay(&rt, &pausa) && !hay(&rt, &cerrar));

    rt.update(|s, _| {
        s.deslizar_fila(&key, 90.0, 116.0);
        s.soltar_deslizado(&key, 116.0, Some(crate::barra_acciones::Accion::Cerrar));
    });
    cuadros(&mut rt, 3);
    assert!(hay(&rt, &pausa) && hay(&rt, &cerrar));

    // Tocar el botón de pausa abre el menú de tiempos y cierra el deslizamiento.
    clic(&mut rt, &pausa);
    cuadros(&mut rt, 3);
    assert!(hay(&rt, "menu-hilo"));
    assert!(rt.state().acciones.deslizado.is_none());
    tecla(&mut rt, Key::Escape);
    cuadros(&mut rt, 2);

    // Deslizar de largo dispara Settle directo.
    rt.update(|s, _| {
        s.deslizar_fila(&key, 150.0, 116.0);
        s.soltar_deslizado(&key, 116.0, Some(crate::barra_acciones::Accion::Cerrar));
    });
    cuadros(&mut rt, 2);
    assert!(rt.state().acciones.deslizado.is_none());
    assert_eq!(
        rt.state().acciones.pedidas(),
        vec![crate::barra_acciones::Accion::Cerrar]
    );
}

/// En el celular, el menú de hilo es compacto (como T3 móvil) y sus submenús entran en el mismo cartel.
#[test]
fn menu_de_hilo_en_celular_vuelve_del_submenu() {
    let mut rt = de(390.0, 844.0);
    let key = rt
        .state()
        .barra
        .filas
        .iter()
        .find_map(|f| f.hilo().filter(|r| r.can.snooze).map(|r| r.key.clone()))
        .unwrap();
    rt.update(|s, tx| s.abrir_menu_de_hilo(&key, Some([120.0, 160.0]), tx));
    cuadros(&mut rt, 3);
    assert!(hay(&rt, "menu-hilo") && !hay(&rt, "menu-volver"));
    let nombres: Vec<String> = rt
        .state()
        .acciones
        .menu
        .as_ref()
        .unwrap()
        .renglones
        .iter()
        .map(|r| r.dice.clone())
        .collect();
    assert_eq!(
        nombres,
        ["Settle", "Snooze", "Unpin", "Rename…", "More", "Delete…"]
    );

    // Entrar a More reemplaza el contenido del mismo menú y agrega "menu-volver".
    let idx = nombres.iter().position(|n| n == "More").unwrap();
    clic(
        &mut rt,
        &crate::barra_acciones_ver::clave_renglon(idx, false),
    );
    cuadros(&mut rt, 3);
    assert!(hay(&rt, "menu-volver") && !hay(&rt, "menu-tiempos"));

    clic(&mut rt, "menu-volver");
    cuadros(&mut rt, 2);
    assert!(hay(&rt, "menu-hilo") && !hay(&rt, "menu-volver"));
}

/// Con pocos hilos arriba y las secciones cerradas, `Settled` toca el pie sin espacio negro
/// vacío, y abrir `Working` se desliza en varios cuadros en vez de saltar de golpe.
#[test]
fn settled_toca_el_pie_sin_espacio_negro_y_desliza_al_abrir() {
    let mut rt = de(390.0, 844.0);
    // Dejamos solo 2 hilos arriba y cerramos Working, Snoozed y Settled, como en la foto del celular.
    rt.update(|s, _| {
        let mut lado = (*s.barra.lado).clone();
        for estante in &mut lado.shelves {
            if matches!(
                estante.section,
                t3_state::sidebar::Section::Pinned | t3_state::sidebar::Section::Active
            ) {
                estante.rows.truncate(1);
            }
        }
        s.barra.plegadas = crate::barra::plegadas_de_fabrica().into_iter().collect();
        s.barra.poner(Arc::new(lado));
    });
    cuadros(&mut rt, 6);
    let [_, sy, _, sh] = lugar(&rt, "seccion:settled");
    let [_, py, _, _] = lugar(&rt, "pie");
    let hueco_abajo = (py - (sy + sh)).abs();
    assert!(
        hueco_abajo <= 1.0,
        "Settled termina en {} y pie empieza en {py} (hueco {hueco_abajo})",
        sy + sh
    );
    crate::devices_pruebas::guardar_foto(&mut rt, "movil-lista-cerrada");

    // Al abrir Working, el desplazamiento ocurre en varios cuadros (fold_glide), no en 1.
    let y_working_antes = lugar(&rt, "seccion:working")[1];
    clic(&mut rt, "seccion:working");
    let y_working_en_marcha = lugar(&rt, "seccion:working")[1];
    cuadros(&mut rt, 25);
    let y_working_despues = lugar(&rt, "seccion:working")[1];
    assert!(
        y_working_despues < y_working_antes - 40.0,
        "Working subió de {y_working_antes} a {y_working_despues}"
    );
    assert!(
        y_working_en_marcha > y_working_despues + 5.0,
        "abrir Working fue instantáneo: antes={y_working_antes}, tras 1er cuadro={y_working_en_marcha}, final={y_working_despues}"
    );
    let [_, sy2, _, sh2] = lugar(&rt, "seccion:settled");
    let [_, py2, _, _] = lugar(&rt, "pie");
    assert!(
        (py2 - (sy2 + sh2)).abs() <= 1.0,
        "tras abrir Working, Settled={} vs pie={py2}",
        sy2 + sh2
    );
    crate::devices_pruebas::guardar_foto(&mut rt, "movil-lista-abierta");
}

/// Al final de un chat largo en el celular, el último mensaje queda pegado al compositor
/// (sin un espacio negro vacío gigante en el medio).
#[test]
fn fin_del_chat_sin_espacio_negro_antes_del_compositor() {
    let mut rt = de(390.0, 844.0);
    abrir_el_primero(&mut rt);
    let key = rt.state().activo.clone().unwrap();
    let mut items = Vec::new();
    for i in 0..10 {
        items.push(json!({
            "messageId": format!("u{i}"), "type": "user_message", "runId": format!("r{i}"),
            "status": "completed", "inputIntent": "turn_start",
            "text": format!("Pregunta número {i} con algo de texto para ocupar lugar.")
        }));
        items.push(json!({
            "messageId": format!("a{i}"), "type": "assistant_message", "runId": format!("r{i}"),
            "status": "completed", "streaming": false,
            "text": format!("Respuesta número {i} que explica el detalle pedido en dos renglones.")
        }));
    }
    let p = proyeccion(&key.thread, serde_json::Value::Array(items));
    rt.update(|s, tx| {
        s.hilos.insert(0, Abierto::quieto(key, p));
        tx.request_poll();
    });
    cuadros(&mut rt, 15);
    let [_, comp_y, _, _] = lugar(&rt, "compositor");
    let fin_mensajes = rt
        .runtime()
        .elements()
        .into_iter()
        .filter(|e| e.rect[1] + e.rect[3] < comp_y && e.rect[1] > 80.0 && e.rect[3] > 10.0)
        .filter(|e| {
            e.key.as_deref().is_some_and(|k| {
                k.starts_with("row:") || k.starts_with("text-") || k.contains("item-19")
            })
        })
        .map(|e| e.rect[1] + e.rect[3])
        .fold(0.0f32, f32::max);
    let hueco = comp_y - fin_mensajes;
    assert!(
        fin_mensajes > 0.0 && hueco <= 48.0,
        "hueco entre fin del chat ({fin_mensajes}) y compositor ({comp_y}) = {hueco}"
    );
    crate::devices_pruebas::guardar_foto(&mut rt, "movil-chat-fin");
}
