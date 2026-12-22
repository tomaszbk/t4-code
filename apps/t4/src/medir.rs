//! Capturas y mediciones sin ventana: el mismo dibujo y la misma GPU que la aplicación, hacia una
//! textura. No cubre lo que agrega la pantalla: presentar el cuadro y la sincronización.

use std::sync::Arc;
use std::time::{Duration, Instant};

use rune::AppSpec;
use rune::tooling::{HeadlessStepper, HeadlessStepperConfig, PassTimings};
use t3_state::sidebar::ThreadKey;

use crate::app::{App, arg};
use crate::barra::Fila;
use crate::hilo::Abierto;
use crate::inventada;

type Falla = Box<dyn std::error::Error>;
pub type Banco = HeadlessStepper<App>;

pub fn banco(spec: AppSpec<App>, escala: f32, fps: f64) -> Result<Banco, Falla> {
    let config = HeadlessStepperConfig {
        scale: escala,
        fps,
        ..Default::default()
    };
    Ok(HeadlessStepper::new(crate::preparar(spec), config)?)
}

fn numero(nombre: &str, si_no: f64) -> f64 {
    arg(nombre).and_then(|v| v.parse().ok()).unwrap_or(si_no)
}

fn medidas(si_no: (f32, f32)) -> (f32, f32) {
    arg("--size")
        .and_then(|s| {
            let (a, b) = s.split_once('x')?;
            Some((a.parse().ok()?, b.parse().ok()?))
        })
        .unwrap_or(si_no)
}

/// Cuadros a la velocidad del reloj, para que la red tenga tiempo de contestar.
fn esperar(b: &mut Banco, segundos: f64) -> Result<(), Falla> {
    let inicio = Instant::now();
    while inicio.elapsed().as_secs_f64() < segundos {
        b.step_frame()?;
        std::thread::sleep(Duration::from_millis(15));
    }
    Ok(())
}

/// `--shot F.png`: guarda un cuadro después de `--wait` segundos de verdad. Antes puede hacer clic
/// en `--click x,y;x,y`, soltar archivos con `--drop RUTA;RUTA` (con `--drag`, solo los arrastra),
/// escribir en el mensaje con `--type TEXTO` y rodar con `--wheel x,y,puntos` (negativo baja).
pub fn foto(mut spec: AppSpec<App>) -> Result<(), Falla> {
    let ruta = arg("--shot").ok_or("--shot needs a file")?;
    spec.size = medidas(spec.size);
    let ancho = spec.size.0;
    let mut b = banco(spec, numero("--scale", 2.0) as f32, 60.0)?;
    let espera = numero("--wait", 3.0);
    b.step_frame()?;
    if let Some(id) = arg("--thread") {
        abrir_por_id(&mut b, &id, espera)?;
    }
    if let Some(f) = arg("--items") {
        // Una proyección guardada, para mirar ítems que ningún agente de prueba produce.
        let p: t3_state::Projection = serde_json::from_str(&std::fs::read_to_string(f)?)?;
        let key = ThreadKey {
            environment: "local".into(),
            thread: "items".into(),
        };
        b.update(|s, _| {
            s.hilos.insert(0, Abierto::quieto(key.clone(), p));
            s.poner_activo(key);
        });
    }
    esperar(&mut b, espera)?;
    let numeros = |s: &str| -> Vec<f32> { s.split(',').filter_map(|n| n.parse().ok()).collect() };
    for punto in arg("--click").iter().flat_map(|c| c.split(';')) {
        if let [x, y] = numeros(punto)[..] {
            b.runtime_mut().pointer_move(x, y);
            b.runtime_mut().pointer_down(x, y);
            b.runtime_mut().pointer_up(x, y);
            esperar(&mut b, 0.8)?;
        }
    }
    let en_el_medio = Some((ancho / 2.0, 200.0));
    for (que, soltar) in [("--drop", true), ("--drag", false)] {
        if let Some(rutas) = arg(que) {
            let rutas = rutas.split(';').map(Into::into).collect();
            match soltar {
                true => b.runtime_mut().drop_files(rutas, en_el_medio),
                false => b.runtime_mut().drag_files(rutas, en_el_medio),
            }
            esperar(&mut b, 1.5)?;
        }
    }
    if let Some(texto) = arg("--type") {
        b.update(|_, tx| tx.focus(crate::compositor::ESCRIBIR, false));
        esperar(&mut b, 0.2)?;
        for c in texto.chars() {
            // Un tabulador elige lo marcado en el menú abierto, que puede estar buscando.
            let key = match c {
                '\t' => {
                    esperar(&mut b, 1.0)?;
                    rune::Key::Tab
                }
                c => rune::Key::Text(c.to_string()),
            };
            b.runtime_mut().key(rune::KeyEvent {
                key,
                mods: rune::Mods::default(),
            });
            b.step_frame()?;
        }
        esperar(&mut b, 1.5)?;
    }
    if let Some([x, y, dy]) = arg("--wheel").map(|w| numeros(&w)).as_deref() {
        b.runtime_mut().pointer_move(*x, *y);
        for _ in 0..20 {
            b.runtime_mut().wheel(*x, *y, dy / 20.0);
            b.step_frame()?;
        }
        esperar(&mut b, 1.0)?;
    }
    guardar(&mut b, &ruta)
}

fn guardar(b: &mut Banco, ruta: &str) -> Result<(), Falla> {
    // Un secreto a la vista no se guarda en una captura.
    b.update(|s, _| s.ped.tapar());
    b.step_frame()?;
    let f = b.read_rgba_buffer()?;
    std::fs::write(
        ruta,
        rune::image::encode_png_rgba8(f.width, f.height, &f.bytes)?,
    )?;
    Ok(())
}

/// Espera a que aparezca en la barra y lo abre.
fn abrir_por_id(b: &mut Banco, id: &str, tope: f64) -> Result<(), Falla> {
    let inicio = Instant::now();
    loop {
        let key = b
            .state()
            .barra
            .lado
            .shelves
            .iter()
            .flat_map(|s| &s.rows)
            .find(|r| *r.key.thread == *id)
            .map(|r| r.key.clone());
        if let Some(k) = key {
            b.update(|s, tx| s.abrir(&k, tx));
            return Ok(());
        }
        if inicio.elapsed().as_secs_f64() > tope + 5.0 {
            return Err(format!("thread {id} is not in the sidebar").into());
        }
        esperar(b, 0.05)?;
    }
}

/// `--bench`: arranque, cambio de hilo, desplazamiento de la barra y memoria.
pub fn correr(spec: AppSpec<App>) -> Result<(), Falla> {
    let inicio = Instant::now();
    let mut b = banco(spec, 2.0, 120.0)?;
    let armado = ms(inicio);
    b.step_frame()?;
    println!(
        "arranque: {armado:.1} ms hasta tener la GPU, {:.1} hasta el primer cuadro",
        ms(inicio)
    );
    let mut hubo = (None, None);
    while (hubo.0.is_none() || hubo.1.is_none()) && inicio.elapsed() < Duration::from_secs(8) {
        b.step_frame()?;
        let s = b.state();
        if hubo.0.is_none() && s.barra.filas.iter().any(|f| f.hilo().is_some()) {
            hubo.0 = Some(ms(inicio));
        }
        if hubo.1.is_none() && s.abierto().is_none_or(|a| a.hilo.is_some()) {
            hubo.1 = Some(ms(inicio));
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    println!(
        "    con hilos en la barra {:?} ms, con el hilo a la vista {:?} ms",
        hubo.0, hubo.1
    );
    println!("memoria al arrancar: {:.0} MB", memoria());

    let hilos: Vec<ThreadKey> = b
        .state()
        .barra
        .lado
        .shelves
        .iter()
        .flat_map(|s| &s.rows)
        .map(|r| r.key.clone())
        .take(12)
        .collect();
    let vivos: Vec<_> = hilos
        .iter()
        .rev()
        .take(2)
        .cycle()
        .take(12)
        .cloned()
        .collect();
    // Tres vueltas: sin copia o con ella, después con copia seguro, y después los que siguen vivos.
    for (vuelta, lista) in [
        ("primera vuelta", &hilos[..]),
        ("segunda (con copia)", &hilos[..]),
        ("entre dos vivos", &vivos[..]),
    ] {
        let (mut clic, mut listo, mut peor) = (Vec::new(), Vec::new(), 0.0f64);
        for k in lista {
            let t = Instant::now();
            b.update(|s, tx| s.abrir(k, tx));
            b.step_frame()?;
            clic.push(ms(t));
            while b
                .state()
                .abierto()
                .is_some_and(|a| a.hilo.is_none() && a.error.is_none())
                && t.elapsed() < Duration::from_secs(4)
            {
                std::thread::sleep(Duration::from_micros(500));
                let c = Instant::now();
                b.step_frame()?;
                peor = peor.max(ms(c));
            }
            listo.push(ms(t));
            // Que llegue lo del servidor y se guarde la copia.
            esperar(
                &mut b,
                if vuelta.starts_with("primera") {
                    0.6
                } else {
                    0.15
                },
            )?;
        }
        println!("cambiar de hilo, {vuelta} ({}):", lista.len());
        fila("clic a cuadro", clic);
        fila("clic a contenido", listo);
        println!("    el cuadro más caro mientras llegaba: {peor:.1} ms");
    }
    println!(
        "memoria con {} hilos abiertos: {:.0} MB",
        b.state().hilos.len(),
        memoria()
    );

    let n = numero("--rows", 1000.0) as usize;
    b.update(|s, _| {
        // Todas abiertas: que se dibujen las mil.
        s.barra.plegadas.clear();
        s.congelar(Arc::new(inventada::muchos(n, s.ahora_ms())));
    });
    let t = Instant::now();
    let c = b.step_frame()?;
    println!(
        "barra con {n} hilos: primer cuadro {:.1} ms (procesador {:.1})",
        ms(t),
        c.total_cpu_ms()
    );
    b.runtime_mut().pointer_move(120.0, 400.0);
    for (nombre, paso) in [
        ("despacio, 20 puntos por cuadro", -20.0),
        ("rápido, 200", -200.0),
        ("de vuelta, 200", 200.0),
    ] {
        let (mut cpu, mut gpu) = (Vec::new(), Vec::new());
        for _ in 0..400 {
            let antes = lugar(&b);
            let t = Instant::now();
            b.runtime_mut().wheel(120.0, 400.0, paso);
            let entrada = ms(t);
            let c: PassTimings = b.step_frame()?;
            if lugar(&b) == antes {
                break;
            }
            cpu.push(entrada + c.total_cpu_ms());
            gpu.push(c.gpu_ms.unwrap_or(0.0));
        }
        println!(
            "desplazar la barra {nombre}: {} cuadros, hasta {:.0} puntos",
            cpu.len(),
            lugar(&b)
        );
        fila("procesador", cpu);
        fila("GPU", gpu);
    }
    let visibles = b
        .state()
        .barra
        .filas
        .iter()
        .filter(|f| !matches!(f, Fila::Hueco(_)))
        .count();
    println!(
        "memoria con la barra de {visibles} filas: {:.0} MB",
        memoria()
    );
    if let Some(ruta) = arg("--photo") {
        guardar(&mut b, &ruta)?;
    }
    Ok(())
}

fn lugar(b: &Banco) -> f64 {
    b.runtime()
        .scroll_offset_f64("barra-rollo")
        .map_or(0.0, |p| p.1)
}

fn fila(nombre: &str, mut v: Vec<f64>) {
    if v.is_empty() {
        return;
    }
    v.sort_by(f64::total_cmp);
    let p = |q: f64| v[((v.len() - 1) as f64 * q).round() as usize];
    println!(
        "    {nombre:<17} p50 {:6.2}   p95 {:6.2}   máx {:6.2} ms   sobre 8,33: {}",
        p(0.5),
        p(0.95),
        p(1.0),
        v.iter().filter(|t| **t > 8.33).count(),
    );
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
