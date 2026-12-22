//! Mediciones sin ventana: mismo dibujo y misma GPU que la aplicación, hacia una textura.
//!
//! No cubre lo que agrega la pantalla: presentar el cuadro, la sincronización y la sensación.

use std::time::{Duration, Instant};

use rune::tooling::{HeadlessStepper, HeadlessStepperConfig, PassTimings};
use rune::{App, AppSpec};
use t3_state::Projection;

use crate::fuente::{self, Falla};
use crate::host::{self, Host, arg};

type Banco = HeadlessStepper<Host>;

fn banco(spec: AppSpec<Host>, fps: f64) -> Result<Banco, Falla> {
    let config = HeadlessStepperConfig {
        scale: 2.0,
        fps,
        ..Default::default()
    };
    Ok(HeadlessStepper::new(
        App::new(spec).gpu_backend(rune::GpuBackend::Metal),
        config,
    )?)
}

/// Apertura, desplazamiento y memoria de `--hilo ARCHIVO`.
pub fn largo(spec: AppSpec<Host>) -> Result<(), Falla> {
    let ruta = arg("--hilo").ok_or("falta --hilo")?;
    let spec = AppSpec {
        init: || Host::nuevo(None),
        size: (1280.0, 820.0),
        ..spec
    };
    opencode_i18n::set_locale("es");
    let mut b = banco(spec, 120.0)?;
    b.step_frames(5)?;
    let vacio = memoria();
    println!("aplicación abierta, sin hilo: {vacio:.0} MB");

    for vuelta in 1..=5 {
        let t = Instant::now();
        let bytes = std::fs::read(&ruta)?;
        let leer = ms(t);
        let p = fuente::de_bytes(&bytes)?;
        let interpretar = ms(t) - leer;
        let filas = p.visible_turn_items.len();
        let peso = bytes.len() as f64 / 1e6;
        drop(bytes);
        let armar = abrir(&mut b, Some(p));
        let c = b.step_frame()?;
        let total = ms(t);
        println!(
            "apertura {vuelta}: {total:.1} ms  (leer {leer:.1}, interpretar {interpretar:.1}, transcript {armar:.1}, \
             primer cuadro {:.1} + {:.1} de envío, GPU {:.1})",
            c.update_ms,
            c.encode_ms,
            c.gpu_ms.unwrap_or(0.0),
        );
        if vuelta == 5 {
            let mensajes = b
                .state()
                .hilo
                .as_ref()
                .map_or(0, |h| h.transcript().messages.len());
            println!("hilo: {filas} filas, {mensajes} mensajes de OpenCode, {peso:.1} MB de JSON");
        } else {
            abrir(&mut b, None);
            b.step_frame()?;
        }
    }
    b.step_frames(120)?;
    println!(
        "memoria con el hilo abierto: {:.0} MB (+{:.0})",
        memoria(),
        memoria() - vacio
    );

    b.runtime_mut().pointer_move(640.0, 410.0);
    recorrer(&mut b, "despacio, 20 puntos por cuadro", 20.0, 1200)?;
    recorrer(&mut b, "rápido, 200 puntos por cuadro", 200.0, 1200)?;
    recorrer(&mut b, "de vuelta por lo ya visto, 200", -200.0, 1200)?;
    recorrer(&mut b, "a lo bruto, 2.000 puntos por cuadro", 2000.0, 600)?;
    foto(&mut b)?;
    println!(
        "memoria después de recorrer: {:.0} MB (+{:.0})",
        memoria(),
        memoria() - vacio
    );
    Ok(())
}

fn abrir(b: &mut Banco, p: Option<Projection>) -> f64 {
    let t = Instant::now();
    b.update(|s, _| {
        s.hilo = None;
        s.cambios.clear();
        s.version_cambios = 0;
        s.proyeccion = p;
        s.al_dia();
    });
    ms(t)
}

fn recorrer(b: &mut Banco, nombre: &str, paso: f32, cuadros: usize) -> Result<(), Falla> {
    let antes = posicion(b);
    let mut tiempos = Vec::with_capacity(cuadros);
    for _ in 0..cuadros {
        let previa = posicion(b).0;
        let t = Instant::now();
        b.runtime_mut().wheel(640.0, 410.0, paso);
        let entrada = ms(t);
        let c = b.step_frame()?;
        // En la punta ya no hay nada que mover: esos cuadros no cuentan.
        if posicion(b).0 == previa {
            break;
        }
        tiempos.push((entrada, c));
    }
    let (y, max) = posicion(b);
    println!(
        "{nombre}: {} cuadros, de {:.0} a {y:.0} (alto {max:.0})",
        tiempos.len(),
        antes.0
    );
    if tiempos.is_empty() {
        return Ok(());
    }
    resumen(&tiempos);
    b.step_frames(120)?;
    Ok(())
}

fn resumen(tiempos: &[(f64, PassTimings)]) {
    let fila = |nombre: &str, f: &dyn Fn(&(f64, PassTimings)) -> f64| {
        let mut v: Vec<f64> = tiempos.iter().map(f).collect();
        v.sort_by(f64::total_cmp);
        let p = |q: f64| v[((v.len() - 1) as f64 * q) as usize];
        println!(
            "    {nombre:<18} p50 {:6.2}   p95 {:6.2}   p99 {:6.2}   máx {:6.2}   sobre 8,33: {}   sobre 16,7: {}",
            p(0.5),
            p(0.95),
            p(0.99),
            p(1.0),
            v.iter().filter(|t| **t > 8.33).count(),
            v.iter().filter(|t| **t > 16.67).count(),
        );
    };
    fila("procesador (ms)", &|(e, c)| e + c.total_cpu_ms());
    fila("GPU (ms)", &|(_, c)| c.gpu_ms.unwrap_or(0.0));
}

/// Mira un hilo en vivo a 60 cuadros por segundo reales y anota cuánto texto hay y dónde está la vista.
pub fn vivo(spec: AppSpec<Host>) -> Result<(), Falla> {
    let segundos: f64 = arg("--segundos")
        .and_then(|s| s.parse().ok())
        .unwrap_or(20.0);
    let mut b = banco(
        AppSpec {
            init: Host::desde_argumentos,
            ..spec
        },
        60.0,
    )?;
    let inicio = Instant::now();
    let (mut previo, mut tiempos) = (Muestra::default(), Vec::new());
    let (mut crecio, mut retrocesos, mut despegues, mut mayor, mut lejos) = (0, 0, 0, 0, 0.0f64);
    let (mut avance, mut proxima) = (0.0f64, 0.0);
    while inicio.elapsed().as_secs_f64() < segundos {
        let t = Instant::now();
        let c = b.step_frame()?;
        let ahora = Muestra::de(&b);
        if previo.letras > 0 {
            let mas = ahora.letras.saturating_sub(previo.letras);
            crecio += usize::from(mas > 0);
            mayor = mayor.max(mas);
            // La vista solo baja mientras sigue el final; si sube, el texto pegó un salto.
            retrocesos += usize::from(ahora.y + 0.5 < previo.y);
            avance = avance.max(ahora.y - previo.y);
            despegues += usize::from(!ahora.pegada);
            lejos = lejos.max(ahora.alto - ahora.y);
        }
        if inicio.elapsed().as_secs_f64() >= proxima {
            println!(
                "{proxima:5.1} s  letras {:6}  novedades {:5}  vista {:8.1} de {:8.1}  pegada al final: {}",
                ahora.letras,
                b.state().novedades,
                ahora.y,
                ahora.alto,
                if ahora.pegada { "sí" } else { "no" },
            );
            proxima += segundos / 10.0;
        }
        previo = ahora;
        tiempos.push((0.0, c));
        std::thread::sleep(Duration::from_micros(16_667).saturating_sub(t.elapsed()));
    }
    println!(
        "cuadros {}; en {crecio} creció el texto; lo más que creció en uno: {mayor} letras",
        tiempos.len()
    );
    println!(
        "la vista retrocedió en {retrocesos}; avanzó como mucho {avance:.1} puntos en un cuadro; \
         se despegó del final en {despegues}; quedó como mucho a {lejos:.1} puntos",
    );
    let costo = |c: &PassTimings| c.total_cpu_ms();
    if let Some((i, (_, c))) = tiempos
        .iter()
        .enumerate()
        .max_by(|a, b| costo(&a.1.1).total_cmp(&costo(&b.1.1)))
    {
        println!("el cuadro más caro fue el {i}: {:.1} ms", costo(c));
    }
    resumen(&tiempos);
    foto(&mut b)
}

/// Guarda el último cuadro en `--foto ARCHIVO.png`, para ver que se dibujó de verdad.
fn foto(b: &mut Banco) -> Result<(), Falla> {
    if let Some(ruta) = arg("--foto") {
        b.step_frame()?;
        let f = b.read_rgba_buffer()?;
        std::fs::write(
            ruta,
            rune::image::encode_png_rgba8(f.width, f.height, &f.bytes)?,
        )?;
    }
    Ok(())
}

#[derive(Default)]
struct Muestra {
    letras: usize,
    y: f64,
    alto: f64,
    pegada: bool,
}

impl Muestra {
    fn de(b: &Banco) -> Self {
        let letras = b
            .state()
            .proyeccion
            .iter()
            .flat_map(|p| &p.visible_turn_items)
            .filter(|v| v.item["type"] == "assistant_message")
            .filter_map(|v| v.item["text"].as_str())
            .map(|t| t.chars().count())
            .sum();
        let (y, alto) = posicion(b);
        Self {
            letras,
            y,
            alto,
            pegada: b.runtime().scroll_pinned("timeline").unwrap_or_default(),
        }
    }
}

fn posicion(b: &Banco) -> (f64, f64) {
    let rt = b.runtime();
    let y = |p: Option<(f64, f64)>| p.map_or(0.0, |p| p.1);
    (
        y(rt.scroll_offset_f64("timeline")),
        y(rt.scroll_max_f64("timeline")),
    )
}

fn ms(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1000.0
}

/// Memoria residente del proceso, en MB, según `ps`.
fn memoria() -> f64 {
    std::process::Command::new("ps")
        .args(["-o", "rss=", "-p", &std::process::id().to_string()])
        .output()
        .ok()
        .and_then(|s| String::from_utf8(s.stdout).ok()?.trim().parse::<f64>().ok())
        .map_or(0.0, |kb| kb / 1024.0)
}

pub fn correr(spec: AppSpec<Host>) -> Result<(), Falla> {
    if host::flag("--medir-vivo") {
        vivo(spec)
    } else {
        largo(spec)
    }
}
