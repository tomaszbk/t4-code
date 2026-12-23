use rune::tooling::{HeadlessStepper, HeadlessStepperConfig};
use rune::{AppSpec, Cx, El, Phase};
use serde_json::json;
use t4_anotar::{Encuadre, Rect};

use crate::anotar_obra::Hecha;
use crate::anotar_ver::{Barra, Elige, Lapiz, Marco, Tinta, ver_barra, ver_marco, ver_tinta};
use crate::pruebas::proyeccion;
use crate::pruebas_compositor::{abierta, escribir};

fn sola<T: 'static>(
    medida: (f32, f32),
    nueva: fn() -> T,
    ver: fn(&T, &mut Cx<T>) -> El,
) -> HeadlessStepper<T> {
    let spec = AppSpec {
        families: ("-apple-system, system-ui", "Menlo, ui-monospace"),
        ..AppSpec::new("anotar", medida, nueva, ver)
    };
    let como = HeadlessStepperConfig {
        scale: 2.0,
        ..Default::default()
    };
    let mut h = HeadlessStepper::new(rune::App::new(spec), como).unwrap();
    h.step_frames(3).unwrap();
    h
}

fn trazar(t: &mut Tinta, que: Lapiz, puntos: &[[f32; 2]]) {
    t.lapiz = Some(que);
    let (primero, ultimo) = (puntos[0], puntos[puntos.len() - 1]);
    t.arrastrar(Phase::Down, primero);
    for p in puntos {
        t.arrastrar(Phase::Move, *p);
    }
    t.arrastrar(Phase::Up, ultimo);
}

#[test]
fn un_toque_no_es_un_dibujo_y_la_foto_borra_solo_lo_suyo() {
    let mut t = Tinta::nueva(None);
    trazar(&mut t, Lapiz::Caja, &[[10.0, 10.0], [11.0, 11.0]]);
    assert!(t.trazos.is_empty());
    trazar(
        &mut t,
        Lapiz::Caja,
        &[[10.0, 10.0], [30.0, 40.0], [90.0, 80.0]],
    );
    // De una caja importan las puntas, no el recorrido.
    assert_eq!(t.trazos[0].puntos, [[10.0, 10.0], [90.0, 80.0]]);
    // Sin una foto pedida no se borra nada.
    t.limpiar();
    assert_eq!(t.trazos.len(), 1);
}

#[test]
fn lo_anotado_queda_en_el_borrador_con_sus_fotos() {
    let mut rt = abierta(proyeccion("h", json!([])));
    let casa = std::env::temp_dir().join(format!("t4-anotar-{}", std::process::id()));
    let a = crate::almacen::Almacen::en(casa.clone()).unwrap();
    rt.update(move |s, _| s.comp.conectar(&a, std::sync::Arc::new(|| {})));
    escribir(&mut rt, "Mirá:");
    rt.update(|s, _| {
        let key = s.activo.clone().unwrap();
        let h = Hecha {
            texto: "acá [mark-1] va Guardar\n[mark-2]".into(),
            fotos: vec![vec![0xff, 0xd8, 0xff, 1], vec![0xff, 0xd8, 0xff, 2]],
            perdido: true,
        };
        s.poner_anotacion(&key, h);
    });
    let e = rt.state().escrito();
    assert_eq!(e.texto.text, "Mirá: acá mark-1 va Guardar\nmark-2");
    let puestas = t3_actions::mentions::named(&crate::fichas::entero(&e.texto));
    let suyas: Vec<_> = puestas.iter().map(|(_, q)| q.text()).collect();
    assert!(suyas.len() == 2 && suyas[1].contains(e.adjuntos[1].ficha()));
    let nombres: Vec<_> = e.adjuntos.iter().map(|a| &*a.nombre).collect();
    assert_eq!(nombres, ["mark-1.jpg", "mark-2.jpg"]);
    rt.update(|s, tx| {
        s.abrir_ajustes(true, tx);
        s.abrir_devices(true, tx);
        s.mostrar_el_chat(tx);
    });
    assert!(!rt.state().ajustes.abierto && !rt.state().devices.abierta);
    let e = rt.state().escrito();
    // Nada se manda solo.
    assert!(e.envios.is_empty() && e.error.is_some());
    // El borrador se guarda en otro hilo, que puede estar escribiendo todavía.
    drop(rt);
    let _ = std::fs::remove_dir_all(casa);
}

/// `T4_CAPTURAS=carpeta`: la barra, el marco y los trazos.
#[test]
#[ignore = "guarda capturas"]
fn capturas_de_anotar() {
    let carpeta = std::path::PathBuf::from(std::env::var_os("T4_CAPTURAS").unwrap());
    let guardar = |nombre: &str, ancho: u32, alto: u32, bytes: &[u8]| {
        // Sobre un gris, como si hubiera algo abajo.
        let mezcla = |p: &[u8; 4]| {
            let a = f32::from(p[3]) / 255.0;
            let c = |v: u8| (f32::from(v) + 150.0 * (1.0 - a)).min(255.0) as u8;
            [c(p[0]), c(p[1]), c(p[2]), 255]
        };
        let todo: Vec<u8> = bytes.as_chunks().0.iter().flat_map(mezcla).collect();
        let png = rune::image::encode_png_rgba8(ancho, alto, &todo).unwrap();
        std::fs::write(carpeta.join(format!("{nombre}.png")), png).unwrap();
    };
    let mut b = sola((536.0, 104.0), || Barra::nueva(None, true), ver_barra);
    b.update(|b, _| {
        b.voz = Some(Ok(()));
        (b.ahora, b.fotos, b.lapiz) = (83.0, 2, Some(Lapiz::Flecha));
    });
    b.step_frames(20).unwrap();
    let f = b.read_rgba_buffer().unwrap();
    guardar("barra-oscura", f.width, f.height, &f.bytes);
    b.update(|b, _| {
        (b.oscuro, b.lapiz, b.elige) = (false, None, Elige::Area);
        b.voz = Some(Err("T4 can't use the microphone.".into()));
    });
    b.step_frames(20).unwrap();
    let f = b.read_rgba_buffer().unwrap();
    guardar("barra-clara", f.width, f.height, &f.bytes);
    let mut m = sola((800.0, 500.0), || Marco::nuevo(None), ver_marco);
    let r = Rect {
        x: 120.0,
        y: 80.0,
        w: 420.0,
        h: 260.0,
    };
    m.update(move |m, _| (m.elige, m.nuevo) = (Elige::Area, Some(r)));
    m.step_frames(20).unwrap();
    let f = m.read_rgba_buffer().unwrap();
    guardar("marco-elige", f.width, f.height, &f.bytes);
    m.update(move |m, _| {
        (m.elige, m.que, m.rect) = (Elige::Nada, Encuadre::Area(r), Some(r));
    });
    m.step_frames(20).unwrap();
    let f = m.read_rgba_buffer().unwrap();
    guardar("marco", f.width, f.height, &f.bytes);
    let mut t = sola((800.0, 500.0), || Tinta::nueva(None), ver_tinta);
    t.update(|t, _| {
        trazar(t, Lapiz::Flecha, &[[100.0, 400.0], [300.0, 220.0]]);
        trazar(t, Lapiz::Caja, &[[320.0, 120.0], [560.0, 230.0]]);
        let onda = |n: usize| [100.0 + n as f32 * 6.0, 80.0 + (n as f32 * 0.4).sin() * 25.0];
        let onda: Vec<_> = (0..60).map(onda).collect();
        trazar(t, Lapiz::Dibujar, &onda);
    });
    t.step_frames(20).unwrap();
    let f = t.read_rgba_buffer().unwrap();
    guardar("tinta", f.width, f.height, &f.bytes);
}

/// Contra un T3 de verdad con su modelo ya bajado: `T4_HOME`, y `T4_SENAS`, una carpeta con
/// `a.wav` («el botón de acá…»), `b.wav` («y esta caja…») y `c.wav`, que no señala nada.
#[test]
#[ignore = "necesita un servidor de prueba con modelo de voz"]
fn cada_aca_queda_con_lo_que_se_senalaba() {
    use std::sync::Arc;
    use std::sync::mpsc::channel;
    use std::time::{Duration, Instant};

    use crate::anotar_obra::{Orden, Sentidos, Voz, trabajar};

    let casa = |c: &str| std::path::PathBuf::from(std::env::var_os(c).expect("faltan carpetas"));
    let s = crate::almacen::Almacen::en(casa("T4_HOME")).unwrap();
    let sesion = s.servidores().unwrap()[0].sesion();
    let estado = crate::dictado::listo(&sesion)
        .ok()
        .expect("falta el modelo");
    let mut cinta = vec![0.0; 8_000];
    let mut empieza = Vec::new();
    for n in ["a", "b", "c"] {
        empieza.push(cinta.len() as u64 / 16);
        cinta.extend(crate::dictado_pruebas::wav(
            &casa("T4_SENAS").join(format!("{n}.wav")),
        ));
        cinta.resize(cinta.len() + 19_200, 0.0);
    }
    let dura = cinta.len() as u64 / 16;
    let (da, voz) = channel();
    let (manda, ordenes) = channel();
    let desde = Instant::now();
    let van = move || desde.elapsed().as_millis() as u64;
    let mut leido = 0;
    let mic = move |sale: &mut Vec<f32>| {
        let hasta = (van() as usize * 16).min(cinta.len());
        sale.extend(&cinta[leido..hasta]);
        leido = hasta;
    };
    let oir = move |pcm: &[i16]| crate::reunion::transcribir(&sesion, &estado, pcm, 3, &|_| {});
    let voz_ = Voz {
        mic: Box::new(mic),
        oir: Arc::new(oir),
    };
    da.send(Ok(voz_)).unwrap();
    let (b, c) = (empieza[1], empieza[2]);
    let s = Sentidos {
        // Se va del botón apenas lo nombró, y de la caja también.
        puntero: Box::new(move || match van() {
            t if t < empieza[0] + 1_500 => [100.0, 100.0],
            t if t < b - 400 => [500.0, 100.0],
            t if t < b + 1_700 => [100.0, 500.0],
            t if t < c => [900.0, 500.0],
            _ => [900.0, 900.0],
        }),
        sacar: Box::new(|_, p| Ok(format!("{:?}", p.unwrap()).into_bytes())),
        voz,
        van: Box::new(van),
        paso: Duration::from_millis(50),
    };
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(dura));
        manda.send(Orden::Terminar).unwrap();
        // Si se suelta antes, se tira.
        std::thread::sleep(Duration::from_secs(5));
    });
    let h = trabajar(s, &ordenes, &|_| {}).unwrap();
    let tarda = van() - dura;
    let fotos: Vec<_> = h.fotos.iter().map(|f| String::from_utf8_lossy(f)).collect();
    println!("{}\n{fotos:?}\nterminar: {tarda} ms", h.texto);
    assert_eq!(fotos, ["[100.0, 100.0]", "[100.0, 500.0]"]);
    assert!(!h.perdido);
}
