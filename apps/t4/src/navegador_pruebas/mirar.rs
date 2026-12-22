//! Para mirar y medir, no para aprobar: las capturas de `docs/fase2/capturas` y los tiempos de
//! `docs/fase2/2C.md`.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use rune::{Key, Mods, WheelEvent};
use t3_wire::Session;

use super::con_servidor::{Prueba, otro};
use super::sitio::{Cable, servir};
use crate::inventada;

fn foto(p: &mut Prueba, nombre: &str) {
    let carpeta = PathBuf::from(std::env::var_os("T4_CAPTURAS").expect("falta T4_CAPTURAS"));
    for (tema, oscuro) in [("claro", false), ("oscuro", true)] {
        p.rt.update(|s, _| s.forzado = Some(oscuro));
        p.correr(0.4);
        let f = p.rt.read_rgba_buffer().unwrap();
        let png = rune::image::encode_png_rgba8(f.width, f.height, &f.bytes).unwrap();
        std::fs::write(carpeta.join(format!("navegador-{nombre}-{tema}.png")), png).unwrap();
    }
}

#[test]
#[ignore = "saca las capturas"]
fn saca_capturas() {
    let mut p = Prueba::nueva();
    let base = servir();
    p.rt.update(|s, _| {
        let ahora = s.ahora_ms();
        s.barra.poner(Arc::new(inventada::variada(ahora)));
    });
    p.rt.update(|s, tx| s.abrir_panel(true, tx));
    p.correr(0.5);
    p.rt.update(|s, _| s.nav.con_chromium.clear());
    p.rt.update(|s, tx| s.nueva_del_navegador(tx));
    p.escribir("localhost:5173");
    p.tecla(Key::Enter, Mods::NONE);
    p.correr(0.5);
    foto(&mut p, "permiso");
    p.cmd('w', false);
    let e = p.hilo.environment.to_string();
    p.rt.update(|s, _| {
        s.nav.con_chromium.insert(e);
    });
    p.abrir(&format!("{base}/archivos"));
    p.en_pagina(60.0, 235.0);
    p.hasta("el prompt", |p| p.dialogo().is_some());
    foto(&mut p, "dialogo");
    p.clic("dialogo-si");
    p.rt.update(|s, tx| s.nueva_del_navegador(tx));
    p.escribir("127.0.0.1:9");
    p.tecla(Key::Enter, Mods::NONE);
    p.hasta("la falla", |p| {
        p.tab().is_some_and(|t| t.nav_status.tag == "LoadFailed")
    });
    foto(&mut p, "error");
    p.abrir(&base);
    p.en_pagina(200.0, 126.0);
    p.escribir("Hola");
    foto(&mut p, "pagina");
    let ajeno = otro(&p);
    p.clic("navegador-control");
    p.hasta("lo soltó", |p| !p.en_control());
    ajeno.send(&t3_wire::preview::Input::TakeControl);
    p.correr(0.5);
    foto(&mut p, "control-ajeno");
}

/// Con el chat a la vista, a 1700×900 y 2x.
fn medir(que: &str, p: &mut Prueba) {
    p.rt.update(|s, _| s.panel.ancho = 1000.0);
    p.abrir(&servir());
    p.en_pagina(200.0, 112.0);
    p.correr(1.0);
    // La página cambia el color del cuadrado de arriba a la izquierda con cada tecla.
    let visto = Arc::new(Mutex::new([0u8; 3]));
    let v = visto.clone();
    let pintor = p.pestana().unwrap().pintor.clone().unwrap();
    pintor.mirar(Some(Box::new(move |d| {
        let n = (20 * d.ancho + 20) * 4;
        *v.lock().unwrap() = [d.bgra[n], d.bgra[n + 1], d.bgra[n + 2]];
    })));
    p.escribir("a");
    p.correr(0.5);
    let distinto = |a: [u8; 3], b: [u8; 3]| a.iter().zip(b).any(|(x, y)| x.abs_diff(y) > 60);
    let mut teclas = Vec::new();
    for _ in 0..30 {
        let antes = *visto.lock().unwrap();
        let inicio = Instant::now();
        p.escribir("a");
        while !distinto(antes, *visto.lock().unwrap()) && inicio.elapsed() < Duration::from_secs(2)
        {
            p.rt.step_frame().unwrap();
            std::thread::sleep(Duration::from_millis(1));
        }
        p.rt.step_frame().unwrap();
        teclas.push(inicio.elapsed().as_secs_f64() * 1000.0);
        p.correr(0.25);
    }
    teclas.sort_by(f64::total_cmp);
    // Desplazamiento parejo durante cinco segundos.
    let (x, y) = p.punto(30.0, 600.0);
    let (n, inicio) = (pintor.cuadros(), Instant::now());
    let mut dibujos = Vec::new();
    while inicio.elapsed() < Duration::from_secs(5) {
        let sentido = if inicio.elapsed().as_secs() % 2 == 0 {
            -8.0
        } else {
            8.0
        };
        p.rt.runtime_mut()
            .wheel_event(WheelEvent::new(0.0, sentido).at(x, y).precise(true));
        let t = Instant::now();
        p.rt.step_frame().unwrap();
        dibujos.push(t.elapsed().as_secs_f64() * 1000.0);
        std::thread::sleep(Duration::from_millis(8));
    }
    let porsegundo = (pintor.cuadros() - n) as f64 / inicio.elapsed().as_secs_f64();
    dibujos.sort_by(f64::total_cmp);
    // Quieta.
    p.correr(1.5);
    let n = pintor.cuadros();
    p.correr(3.0);
    let nivel =
        p.rt.state()
            .nav
            .enlace(&p.hilo.environment)
            .unwrap()
            .nivel();
    println!(
        "{que}: tecla a cuadro {:.0} ms de mediana y {:.0} el 90 %; {porsegundo:.0} cuadros por \
         segundo al desplazarse; dibujar la app {:.1} ms de mediana y {:.1} el 95 %; {} cuadros en \
         3 s quieta; calidad {nivel}",
        teclas[15],
        teclas[27],
        dibujos[dibujos.len() / 2],
        dibujos[dibujos.len() * 95 / 100],
        pintor.cuadros() - n,
    );
}

#[test]
#[ignore = "mide"]
fn mide_en_la_misma_mac() {
    medir("misma Mac", &mut Prueba::nueva());
}

#[test]
#[ignore = "mide"]
fn mide_con_una_linea_lenta() {
    let mut cable = None;
    let mut p = Prueba::por(|s| {
        let destino = s.base().trim_start_matches("http://").to_owned();
        let (c, base) = Cable::tender(destino, Duration::from_millis(10));
        c.velocidad(20);
        cable = Some(c);
        Session::new(&base, s.token().to_owned())
    });
    medir("20 ms y 20 Mbit/s", &mut p);
}
