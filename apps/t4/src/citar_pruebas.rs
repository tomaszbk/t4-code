//! Citar lo elegido de una respuesta, sin ventana.

use rune::{Key, Mods, PopupEntry, TouchPhase};
use t3_actions::mentions::{Named, named};
use t3_state::Citation;

use crate::fichas;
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
    assert_eq!(escrito(&rt), "mirá algo-asi ");

    // El comentario queda en la ficha, que es lo que se lee.
    for letra in ["¿", "q", "u", "é", "?"] {
        con(&mut rt, Key::Text(letra.into()), Mods::default());
    }
    con(&mut rt, Key::Enter, Mods::default());
    cuadros(&mut rt, 2);
    assert!(!hay(&rt, "cita"));
    assert_eq!(escrito(&rt), "mirá ¿qué? ");
    assert_eq!(cita(&rt).comment.as_deref(), Some("¿qué?"));

    // Se sigue escribiendo, y se manda como lo entiende T3.
    escribir(&mut rt, "eso");
    con(&mut rt, Key::Enter, Mods::default());
    let (va, _) = mandado(&rt);
    let link = c.commented("¿qué?").link();
    assert_eq!(va["text"], format!("mirá {link} eso"));
}

#[test]
fn tocar_afuera_guarda_y_escape_no() {
    let mut rt = con_respuesta("Uno dos tres.");
    let (x, y) = donde(&rt, "Uno");
    doble_clic(&mut rt, (x + 5.0, y));
    clic(&mut rt, "citar");
    con(&mut rt, Key::Text("a".into()), Mods::default());
    con(&mut rt, Key::Escape, Mods::default());
    cuadros(&mut rt, 2);
    assert!(!hay(&rt, "cita"));
    assert_eq!(cita(&rt).comment, None);

    doble_clic(&mut rt, (x + 5.0, y));
    clic(&mut rt, "citar");
    con(&mut rt, Key::Text("b".into()), Mods::default());
    rt.runtime_mut().pointer_down(5.0, 5.0);
    rt.runtime_mut().pointer_up(5.0, 5.0);
    cuadros(&mut rt, 2);
    assert!(!hay(&rt, "cita"));
    // Las dos quedan, cada una con lo suyo.
    let todo = fichas::entero(&rt.state().escrito().texto);
    let citas: Vec<_> = named(&todo).into_iter().map(|(_, n)| n).collect();
    let dice: Vec<_> = citas.iter().map(Named::label).collect();
    assert_eq!(dice.len(), 2);
    assert!(dice.contains(&"Uno"));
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
    for c in "dejalo en uno solo".chars() {
        con(&mut rt, Key::Text(c.to_string()), Mods::default());
    }
    guardar_foto(&mut rt, "comentario");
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
    // El del sistema no sabe citar, y las manijas son de lo elegido y no del mensaje.
    assert!(rt.runtime().popup_menu().is_none());
    assert!(!rt.state().escrito().texto.focused);
    clic(&mut rt, "copiar");
    assert_eq!(
        copiado.text().as_deref().map(String::as_str),
        Some("algo-asi")
    );
    assert!(!hay(&rt, "citar-barra") && elegido(&rt).is_empty());

    apretar(&mut rt, (x + 60.0, y));
    clic(&mut rt, "citar");
    assert!(hay(&rt, "cita"));
    assert_eq!(cita(&rt).text, "algo-asi");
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
