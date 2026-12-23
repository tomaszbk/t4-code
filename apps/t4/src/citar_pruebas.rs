//! Citar lo elegido de una respuesta, sin ventana.

use rune::{Key, Mods, PopupEntry, TouchPhase};
use t3_actions::mentions::{Named, named};
use t3_state::Citation;

use crate::citar::COMENTAR;
use crate::compositor::ESCRIBIR;
use crate::fichas::{self, LAPIZ};
use crate::medir::Banco;
use crate::pruebas::{clic, cuadros, hay};
use crate::pruebas_acciones::{charla, mandado};
use crate::pruebas_compositor::{abierta, con, escribir, escrito};

fn con_respuesta(dice: &str) -> Banco {
    let mut p = charla();
    for v in &mut p.visible_turn_items {
        if &*v.source_item_id == "s2" {
            let mut item = (*v.item).clone();
            item["text"] = dice.into();
            v.item = item.into();
        }
    }
    let mut rt = abierta(p);
    cuadros(&mut rt, 3);
    rt
}

/// Dónde está dibujado un texto: el punto donde empieza.
fn donde(rt: &Banco, empieza: &str) -> (f32, f32) {
    let mut todos = rt.runtime().elements().into_iter();
    let suyo = |t: &str| t.starts_with(empieza);
    let e = todos.rfind(|e| e.text.as_deref().is_some_and(suyo));
    let r = e.unwrap_or_else(|| panic!("{empieza}")).rect;
    (r[0], r[1] + 10.0)
}

fn doble_clic(rt: &mut Banco, (x, y): (f32, f32)) {
    for _ in 0..2 {
        rt.runtime_mut().pointer_down(x, y);
        cuadros(rt, 1);
        rt.runtime_mut().pointer_up(x, y);
        cuadros(rt, 1);
    }
    cuadros(rt, 3);
}

fn arrastrar(rt: &mut Banco, desde: (f32, f32), hasta: (f32, f32)) {
    rt.runtime_mut().pointer_move(desde.0, desde.1);
    rt.runtime_mut().pointer_down(desde.0, desde.1);
    for i in 1..=6 {
        let en = |a: f32, b: f32| a + (b - a) * i as f32 / 6.0;
        rt.runtime_mut()
            .pointer_move(en(desde.0, hasta.0), en(desde.1, hasta.1));
        cuadros(rt, 1);
    }
    rt.runtime_mut().pointer_up(hasta.0, hasta.1);
    cuadros(rt, 4);
}

fn elegido(rt: &Banco) -> String {
    let sel = rt.runtime().selection();
    sel.map_or_else(String::new, |s| s.text().to_owned())
}

fn cita(rt: &Banco) -> Citation {
    let todo = fichas::entero(&rt.state().escrito().texto);
    match named(&todo).into_iter().next() {
        Some((_, Named::Quote { citation, .. })) => *citation,
        otra => panic!("{otra:?} en {todo}"),
    }
}

#[test]
fn un_doble_clic_toma_el_codigo_entero_y_un_arrastre_no() {
    let mut rt = con_respuesta("Corré `algo-asi` y mirá src-main hoy.");
    let (x, y) = donde(&rt, "Corré");
    doble_clic(&mut rt, (x + 60.0, y));
    assert_eq!(elegido(&rt), "algo-asi");
    // El tercero sigue tomando el párrafo.
    rt.runtime_mut().pointer_down(x + 60.0, y);
    rt.runtime_mut().pointer_up(x + 60.0, y);
    cuadros(&mut rt, 3);
    assert_eq!(elegido(&rt), "Corré algo-asi y mirá src-main hoy.");

    // Arrastrar toma lo que se marcó y nada más.
    let mut rt = con_respuesta("Corré `algo-asi` y mirá src-main hoy.");
    arrastrar(&mut rt, (x + 47.0, y), (x + 74.0, y));
    let parte = elegido(&rt);
    assert!(!parte.is_empty() && parte != "algo-asi", "{parte}");
}

#[test]
fn citar_deja_una_ficha_con_su_comentario() {
    let mut rt = con_respuesta("Primero.\n\nCorré `algo-asi` ya.\n\n- uno\n- dos\n");
    escribir(&mut rt, "mirá");
    let (x, y) = donde(&rt, "Corré");
    doble_clic(&mut rt, (x + 60.0, y));
    assert!(hay(&rt, "citar-barra"));
    clic(&mut rt, "citar");
    assert!(!hay(&rt, "citar-barra") && hay(&rt, "cita"));
    let c = cita(&rt);
    assert_eq!(
        (&*c.text, &*c.message, &*c.thread),
        ("algo-asi", "ms2", "h")
    );
    assert_eq!(
        (&*c.prefix, &*c.suffix),
        ("Primero. Corré ", " ya. uno dos")
    );
    assert_eq!((c.start, c.end), (15, 23));
    assert_eq!(escrito(&rt), format!("mirá algo-asi{LAPIZ} "));

    // El comentario queda en la ficha, que es lo que se lee.
    for letra in ["¿", "q", "u", "é", "?"] {
        con(&mut rt, Key::Text(letra.into()), Mods::default());
    }
    con(&mut rt, Key::Enter, Mods::default());
    cuadros(&mut rt, 2);
    assert!(!hay(&rt, "cita"));
    assert_eq!(escrito(&rt), format!("mirá ¿qué?{LAPIZ} "));
    assert_eq!(cita(&rt).comment.as_deref(), Some("¿qué?"));

    // Se sigue escribiendo, y se manda como lo entiende T3.
    escribir(&mut rt, "eso");
    con(&mut rt, Key::Enter, Mods::default());
    let (va, _) = mandado(&rt);
    let link = c.commented("¿qué?").link();
    assert_eq!(va["text"], format!("mirá {link} eso"));
}

#[test]
fn tocar_afuera_guarda_y_cancelar_saca_la_cita() {
    let mut rt = con_respuesta("Uno dos tres.");
    let (x, y) = donde(&rt, "Uno");
    escribir(&mut rt, "mirá");
    doble_clic(&mut rt, (x + 5.0, y));
    clic(&mut rt, "citar");
    con(&mut rt, Key::Escape, Mods::default());
    cuadros(&mut rt, 2);
    assert!(!hay(&rt, "cita"));
    assert_eq!(escrito(&rt), "mirá");

    // Con algo escrito, pregunta.
    doble_clic(&mut rt, (x + 5.0, y));
    clic(&mut rt, "citar");
    con(&mut rt, Key::Text("a".into()), Mods::default());
    clic(&mut rt, "cita-cancelar");
    assert!(hay(&rt, "cita-tirar") && !hay(&rt, "cita-guardar"));
    con(&mut rt, Key::Enter, Mods::default());
    cuadros(&mut rt, 2);
    assert!(hay(&rt, "cita-guardar"));
    con(&mut rt, Key::Escape, Mods::default());
    cuadros(&mut rt, 2);
    clic(&mut rt, "cita-tirar");
    assert!(!hay(&rt, "cita"));
    assert_eq!(escrito(&rt), "mirá");

    doble_clic(&mut rt, (x + 5.0, y));
    clic(&mut rt, "citar");
    con(&mut rt, Key::Text("b".into()), Mods::default());
    rt.runtime_mut().pointer_down(5.0, 5.0);
    rt.runtime_mut().pointer_up(5.0, 5.0);
    cuadros(&mut rt, 2);
    assert!(!hay(&rt, "cita"));
    assert_eq!(cita(&rt).comment.as_deref(), Some("b"));
}

#[test]
fn solo_se_cita_una_respuesta() {
    let mut rt = con_respuesta("Uno dos tres.");
    let (x, y) = donde(&rt, "pedido 2");
    doble_clic(&mut rt, (x + 5.0, y));
    assert_eq!(elegido(&rt), "pedido");
    assert!(!hay(&rt, "citar-barra"));
    // De una respuesta hasta la otra tampoco.
    let uno = donde(&rt, "respuesta 1");
    let dos = donde(&rt, "Uno");
    arrastrar(&mut rt, uno, (dos.0 + 30.0, dos.1));
    assert!(elegido(&rt).contains("pedido 2"));
    assert!(!hay(&rt, "citar-barra"));
    // Y al soltar lo elegido se va.
    doble_clic(&mut rt, (dos.0 + 5.0, dos.1));
    assert!(hay(&rt, "citar-barra"));
    rt.runtime_mut().pointer_down(dos.0 + 200.0, dos.1);
    rt.runtime_mut().pointer_up(dos.0 + 200.0, dos.1);
    cuadros(&mut rt, 2);
    assert!(!hay(&rt, "citar-barra"));
}

/// `T4_CAPTURAS=carpeta`: elegir, comentar, la ficha y el mensaje mandado.
#[test]
#[ignore = "guarda capturas"]
fn capturas() {
    use crate::devices_pruebas::guardar_foto;
    let larga = "Encontré dos cosas para decidir antes de seguir:\n\n- El valor `algo-asi` se usa en \
                 **tres** lugares y conviene dejarlo en uno solo.\n- La prueba tarda 40 segundos.\n\n\
                 ¿Lo cambio?";
    let mut rt = con_respuesta(larga);
    let (x, y) = donde(&rt, "El valor");
    doble_clic(&mut rt, (x + 75.0, y));
    guardar_foto(&mut rt, "elegido");
    clic(&mut rt, "citar");
    guardar_foto(&mut rt, "vacio");
    for c in "dejalo en uno solo".chars() {
        con(&mut rt, Key::Text(c.to_string()), Mods::default());
    }
    guardar_foto(&mut rt, "comentario");
    con(&mut rt, Key::Escape, Mods::default());
    guardar_foto(&mut rt, "tirar");
    con(&mut rt, Key::Enter, Mods::default());
    con(&mut rt, Key::Enter, Mods::default());
    escribir(&mut rt, "y lo otro no importa");
    guardar_foto(&mut rt, "ficha");
    let todo = fichas::entero(&rt.state().escrito().texto);
    let mut p = charla();
    let suyo = |v: &&mut t3_state::VisibleItem| &*v.source_item_id == "u2";
    let v = p.visible_turn_items.iter_mut().find(suyo).unwrap();
    let mut item = (*v.item).clone();
    item["text"] = todo.into();
    v.item = item.into();
    let mut rt = abierta(p);
    guardar_foto(&mut rt, "mandado");

    let mut rt = con_respuesta(larga);
    rt.resize((390.0, 800.0), 1.0).unwrap();
    rt.update(|s, _| s.barra.oculta = true);
    rt.runtime_mut().set_touch_controls(true);
    cuadros(&mut rt, 4);
    let (x, y) = donde(&rt, "El valor");
    escribir(&mut rt, "ojo");
    apretar(&mut rt, (x + 75.0, y));
    elegir(&mut rt, "suggestion-1");
    guardar_foto(&mut rt, "celular");
    tocar_ficha(&mut rt);
    guardar_foto(&mut rt, "celular-hoja");
}

/// Mantener apretado.
fn apretar(rt: &mut Banco, (x, y): (f32, f32)) {
    rt.runtime_mut().touch(0, TouchPhase::Started, x, y, 1.0);
    cuadros(rt, 40);
    rt.runtime_mut().touch(0, TouchPhase::Ended, x, y, 2.0);
    cuadros(rt, 3);
}

fn menu(rt: &Banco) -> Vec<String> {
    let menu = rt.runtime().popup_menu().expect("un menú");
    let ids = menu.entries.iter().map(|e| match e {
        PopupEntry::Item(i) => i.id.clone(),
        otra => panic!("{otra:?}"),
    });
    ids.collect()
}

fn elegir(rt: &mut Banco, cual: &str) {
    rt.runtime_mut().resolve_popup(Some(cual)).unwrap();
    cuadros(rt, 3);
}

#[test]
fn con_el_dedo_se_mantiene_apretado() {
    let mut rt = con_respuesta("Corré `algo-asi` y mirá.");
    rt.resize((390.0, 800.0), 1.0).unwrap();
    rt.state_mut().barra.oculta = true;
    rt.runtime_mut().set_touch_controls(true);
    cuadros(&mut rt, 4);
    let (x, y) = donde(&rt, "Corré");
    let copiado = rune::clipboard::memory();
    rt.runtime_mut().use_clipboard(&copiado);
    escribir(&mut rt, "ojo");
    apretar(&mut rt, (x + 60.0, y));
    assert_eq!(elegido(&rt), "algo-asi");
    // El menú es el flotante de Android, y las manijas son de lo elegido y no del mensaje.
    assert_eq!(menu(&rt), ["suggestion-0", "suggestion-1"]);
    assert!(!hay(&rt, "citar-barra") && !rt.state().escrito().texto.focused);
    elegir(&mut rt, "suggestion-0");
    assert_eq!(
        copiado.text().as_deref().map(String::as_str),
        Some("algo-asi")
    );
    assert!(elegido(&rt).is_empty());

    // Citar no abre nada: se sigue escribiendo.
    apretar(&mut rt, (x + 60.0, y));
    elegir(&mut rt, "suggestion-1");
    assert!(!hay(&rt, "cita") && rt.state().escrito().texto.focused);
    assert_eq!(cita(&rt).text, "algo-asi");
    assert_eq!(escrito(&rt), format!("ojo algo-asi{LAPIZ} "));

    // Tocar la ficha abre su hoja, y cerrarla guarda el comentario.
    tocar_ficha(&mut rt);
    assert!(hay(&rt, "cita-ir") && !rt.state().escrito().texto.focused);
    // Sin teclado hasta tocar el campo.
    assert!(!comentando(&rt));
    con(&mut rt, Key::Text("x".into()), Mods::default());
    assert_eq!(escrito(&rt), format!("ojo algo-asi{LAPIZ} "));
    clic(&mut rt, COMENTAR);
    assert!(comentando(&rt));
    con(&mut rt, Key::Text("ya".into()), Mods::default());
    clic(&mut rt, "cita-copiar");
    clic(&mut rt, "cita-cerrar");
    cuadros(&mut rt, 40);
    assert!(!hay(&rt, "cita"));
    assert_eq!(cita(&rt).comment.as_deref(), Some("ya"));

    // Va a la respuesta, y la cita sigue en el mensaje.
    tocar_ficha(&mut rt);
    clic(&mut rt, "cita-ir");
    assert!(!hay(&rt, "cita") && rt.state().va_a.is_none());
    assert_eq!(escrito(&rt), format!("ojo ya{LAPIZ} "));
    cuadros(&mut rt, 40);

    tocar_ficha(&mut rt);
    clic(&mut rt, "cita-sacar");
    assert_eq!(escrito(&rt), "ojo ");
}

fn comentando(rt: &Banco) -> bool {
    let c = rt.state().citar.comentario.as_ref();
    c.is_some_and(|c| c.texto.focused)
}

/// Toca la ficha de la cita, que va después de «ojo ».
fn tocar_ficha(rt: &mut Banco) {
    let campo = rect(rt, ESCRIBIR);
    let en = (campo[0] + 60.0, campo[1] + campo[3] / 2.0);
    rt.runtime_mut()
        .touch(0, TouchPhase::Started, en.0, en.1, 1.0);
    cuadros(rt, 2);
    rt.runtime_mut()
        .touch(0, TouchPhase::Ended, en.0, en.1, 1.05);
    cuadros(rt, 40);
}

#[test]
fn citada_dos_veces_se_cambia_la_que_se_toca() {
    let mut rt = con_respuesta("Uno dos tres.");
    let (x, y) = donde(&rt, "Uno");
    for _ in 0..2 {
        doble_clic(&mut rt, (x + 5.0, y));
        clic(&mut rt, "citar");
        con(&mut rt, Key::Enter, Mods::default());
        cuadros(&mut rt, 60);
    }
    let dos = format!("Uno{LAPIZ} Uno{LAPIZ} ");
    assert_eq!(escrito(&rt), dos);
    // Cancelar una nueva saca esa, y no la primera.
    escribir(&mut rt, "y");
    doble_clic(&mut rt, (x + 5.0, y));
    clic(&mut rt, "citar");
    con(&mut rt, Key::Escape, Mods::default());
    cuadros(&mut rt, 60);
    assert_eq!(escrito(&rt), format!("{dos}y"));
    // La segunda empieza a unos 60 puntos.
    let campo = rect(&rt, ESCRIBIR);
    let en = (campo[0] + 85.0, campo[1] + 12.0);
    rt.runtime_mut().pointer_down(en.0, en.1);
    rt.runtime_mut().pointer_up(en.0, en.1);
    cuadros(&mut rt, 3);
    assert!(hay(&rt, "cita"));
    con(&mut rt, Key::Text("b".into()), Mods::default());
    con(&mut rt, Key::Enter, Mods::default());
    cuadros(&mut rt, 3);
    assert_eq!(escrito(&rt), format!("Uno{LAPIZ} b{LAPIZ} y"));
}

#[test]
fn con_clic_derecho_tambien() {
    let mut rt = con_respuesta("Corré `algo-asi` y mirá.");
    let derecho = |rt: &mut Banco, (x, y): (f32, f32)| {
        rt.runtime_mut().secondary_down(x, y);
        rt.runtime_mut().secondary_up(x, y);
        cuadros(rt, 3);
    };
    let (x, y) = donde(&rt, "Corré");
    doble_clic(&mut rt, (x + 60.0, y));
    derecho(&mut rt, (x + 60.0, y));
    assert_eq!(menu(&rt), ["copiar", "citar"]);
    elegir(&mut rt, "citar");
    assert_eq!(cita(&rt).text, "algo-asi");
}

#[test]
fn un_doble_clic_donde_no_hay_letras_no_elige_nada() {
    let mut rt = con_respuesta("Otro párrafo.\n\n- uno\n\n```\na = 1\n\nb = 2\n```\n\nFin.");
    let otro = donde(&rt, "Otro");
    // El espacio entre dos palabras.
    let tomado = (24..44).map(|x| {
        cuadros(&mut rt, 60);
        doble_clic(&mut rt, (otro.0 + x as f32, otro.1));
        elegido(&rt)
    });
    let mut tomado: Vec<_> = tomado.collect();
    tomado.dedup();
    assert_eq!(tomado, ["Otro", "", "párrafo"]);
    let (uno, codigo) = (donde(&rt, "uno"), donde(&rt, "a = 1"));
    let vacios = [
        (otro.0 + 400.0, otro.1),
        (uno.0 + 300.0, uno.1),
        (codigo.0 + 300.0, codigo.1),
        (codigo.0 + 3.0, codigo.1 + 20.0),
        (otro.0 + 30.0, otro.1 + 16.0),
    ];
    for en in vacios {
        cuadros(&mut rt, 60);
        doble_clic(&mut rt, en);
        assert_eq!(elegido(&rt), "", "{en:?}");
        assert!(!hay(&rt, "citar-barra"));
    }
    // La primera letra, sí.
    cuadros(&mut rt, 60);
    doble_clic(&mut rt, (otro.0 + 3.0, otro.1));
    assert_eq!(elegido(&rt), "Otro");
    assert!(hay(&rt, "citar-barra"));
}

fn rect(rt: &Banco, key: &str) -> [f32; 4] {
    let mut todos = rt.runtime().elements().into_iter();
    let e = todos.find(|e| e.key.as_deref() == Some(key));
    e.unwrap_or_else(|| panic!("{key}")).rect
}

#[test]
fn save_queda_bajo_el_puntero() {
    let mut rt = con_respuesta("Uno dos tres cuatro cinco seis siete ocho nueve diez.\n\nOtro.");
    let (x, y) = donde(&rt, "Uno");
    arrastrar(&mut rt, (x + 200.0, y), (x + 330.0, y));
    let citar = rect(&rt, "citar");
    let en = (citar[0] + 20.0, citar[1] + 14.0);
    rt.runtime_mut().pointer_down(en.0, en.1);
    rt.runtime_mut().pointer_up(en.0, en.1);
    cuadros(&mut rt, 20);
    let (caja, save) = (rect(&rt, "cita"), rect(&rt, "cita-guardar"));
    // `w-80`, y el alto que tiene en T3.
    assert_eq!((caja[2], caja[3]), (320.0, 114.0));
    assert!(
        (save[0] + save[2] / 2.0 - en.0).abs() < 1.0,
        "{save:?} {en:?}"
    );
    assert!(
        (save[1] + save[3] / 2.0 - en.1).abs() < 1.0,
        "{save:?} {en:?}"
    );
}

#[test]
fn la_barrita_va_con_cada_palabra() {
    let dice = "Uno dos tres cuatro cinco seis siete ocho nueve diez.\n\nOtro renglón más abajo.";
    let mut rt = con_respuesta(dice);
    let (uno, otro) = (donde(&rt, "Uno"), donde(&rt, "Otro"));
    // Seguidos, sin soltar lo anterior: en el mismo renglón, en otro, y de vuelta.
    for (x, y) in [
        (uno.0 + 45.0, uno.1),
        (uno.0 + 300.0, uno.1),
        (otro.0 + 120.0, otro.1),
        (uno.0 + 180.0, uno.1),
    ] {
        doble_clic(&mut rt, (x, y));
        cuadros(&mut rt, 20);
        assert!(!elegido(&rt).is_empty());
        let barra = rect(&rt, "citar-barra");
        let medio = barra[0] + barra[2] / 2.0;
        assert!((medio - x).abs() < 30.0, "{x}: {barra:?}");
        let abajo = barra[1] + barra[3];
        assert!(abajo < y && y - abajo < 25.0, "{y}: {barra:?}");
    }
}
