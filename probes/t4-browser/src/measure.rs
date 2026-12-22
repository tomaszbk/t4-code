//! Mediciones. La página cambia el color de un cuadrado con cada tecla; acá se busca ese color en
//! el cuadro ya decodificado y, si se dibuja, se espera a que la GPU termine.

use std::process::Command;
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use t3_wire::preview::{Input, KeyAction, MouseAction, MouseButton, Notice, Preview};

use crate::page::{Decoded, Msg};

/// Un cuadro visto por la medición.
pub struct Seen {
    pub id: u64,
    pub received: Instant,
    pub decoded: Instant,
    pub bytes: usize,
    pub width: usize,
    /// Canal que manda en el cuadrado: 0 azul, 1 verde, 2 rojo. Nada si está negro.
    pub color: Option<usize>,
}

impl Seen {
    pub fn new(frame: &Decoded) -> Seen {
        // El cuadrado mide 48 puntos y está arriba a la izquierda. A escala 1 o 2, el píxel
        // (20, 20) cae adentro.
        let at = (20 * frame.width + 20) * 4;
        let pixel = &frame.bgra[at..at + 3];
        Seen {
            id: frame.id,
            received: frame.received,
            decoded: frame.decoded,
            bytes: frame.jpeg_bytes,
            width: frame.width,
            color: (0..3).find(|&c| pixel[c] > 150),
        }
    }
}

pub type Link = Arc<Mutex<Option<Arc<Preview>>>>;

/// Guarda la conexión cuando se abre, y pasa cada mensaje a `next` si lo hay.
pub fn tap(messages: Receiver<Msg>, link: Link, next: Option<Box<dyn Fn(Msg) + Send>>) {
    std::thread::spawn(move || {
        for message in messages {
            match &message {
                Msg::Connected(preview) => *link.lock().unwrap() = Some(preview.clone()),
                // Si no se dibuja, nadie más pide el tamaño.
                Msg::Notice(Notice::Control(_)) if next.is_none() => {
                    if let Some(preview) = &*link.lock().unwrap() {
                        preview.send(&Input::Resize {
                            width: 1280,
                            height: 800,
                        });
                    }
                }
                Msg::Failed(reason) => eprintln!("falló: {reason}"),
                _ => {}
            }
            if let Some(next) = &next {
                next(message);
            }
        }
    });
}

fn click(preview: &Preview, x: f32, y: f32) {
    for action in [MouseAction::Move, MouseAction::Down, MouseAction::Up] {
        let down = action != MouseAction::Move;
        preview.send(&Input::Mouse {
            action,
            x,
            y,
            button: if down {
                MouseButton::Left
            } else {
                MouseButton::None
            },
            buttons: u8::from(action == MouseAction::Down),
            click_count: u32::from(down),
            modifiers: 0,
        });
    }
}

fn wait_link(link: &Link) -> Arc<Preview> {
    let start = Instant::now();
    loop {
        if let Some(preview) = &*link.lock().unwrap()
            && preview.in_control()
        {
            return preview.clone();
        }
        assert!(start.elapsed() < Duration::from_secs(20), "no se conectó");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

/// Mediana, percentil 95 y máximo.
fn summary(name: &str, mut values: Vec<f64>) {
    values.sort_by(f64::total_cmp);
    let at = |q: f64| values[((values.len() - 1) as f64 * q).round() as usize];
    if values.is_empty() {
        println!("  {name}: sin datos");
        return;
    }
    println!(
        "  {name}: mediana {:.1} · p95 {:.1} · máximo {:.1} ms (n={})",
        at(0.5),
        at(0.95),
        at(1.0),
        values.len()
    );
}

/// De mandar la tecla a tener el cuadro que muestra su efecto.
///
/// `drawn` trae (cuadro, cuándo terminó la GPU) si además se dibuja.
pub fn keys(link: &Link, seen: &Receiver<Seen>, drawn: Option<&Receiver<(u64, Instant)>>) {
    let preview = wait_link(link);
    std::thread::sleep(Duration::from_secs(2));
    click(&preview, 200.0, 190.0);
    std::thread::sleep(Duration::from_millis(500));
    let (mut received, mut decoded, mut on_screen) = (vec![], vec![], vec![]);
    let mut color = seen.try_iter().last().and_then(|s| s.color);
    let mut lost = 0;
    for i in 0..40u64 {
        while seen.try_recv().is_ok() {}
        if let Some(drawn) = drawn {
            while drawn.try_recv().is_ok() {}
        }
        let start = Instant::now();
        for action in [KeyAction::Down, KeyAction::Up] {
            preview.send(&Input::Key {
                action,
                key: "a".into(),
                code: "KeyA".into(),
                key_code: 65,
                text: (action == KeyAction::Down).then(|| "a".into()),
                modifiers: 0,
            });
        }
        let hit = loop {
            match seen.recv_timeout(Duration::from_secs(2)) {
                Ok(frame) if frame.color.is_some() && frame.color != color => break Some(frame),
                Ok(_) => {}
                Err(_) => break None,
            }
        };
        let Some(frame) = hit else {
            lost += 1;
            continue;
        };
        color = frame.color;
        received.push(ms(frame.received - start));
        decoded.push(ms(frame.decoded - start));
        if let Some(drawn) = drawn {
            while let Ok((id, at)) = drawn.recv_timeout(Duration::from_millis(500)) {
                if id >= frame.id {
                    on_screen.push(ms(at - start));
                    break;
                }
            }
        }
        // Un ritmo de tipeo, sin caer siempre en el mismo punto del reloj de 33 ms del servidor.
        std::thread::sleep(Duration::from_millis(180 + i * 37 % 150));
    }
    println!("tecla a cuadro ({lost} sin respuesta)");
    summary("recibido", received);
    summary("decodificado", decoded);
    if drawn.is_some() {
        summary("dibujado por la GPU", on_screen);
    }
}

/// Rueda a 60 eventos por segundo durante 6 segundos, sobre una página larga.
pub fn scroll(link: &Link, seen: &Receiver<Seen>, drawn: Option<&Receiver<(u64, Instant)>>) {
    const SECONDS: u64 = 6;
    let preview = wait_link(link);
    std::thread::sleep(Duration::from_secs(2));
    while seen.try_recv().is_ok() {}
    if let Some(drawn) = drawn {
        while drawn.try_recv().is_ok() {}
    }
    let cpu = Cpu::sample();
    let start = Instant::now();
    for tick in 0..SECONDS * 60 {
        std::thread::sleep(
            (start + Duration::from_micros(tick * 16_667))
                .saturating_duration_since(Instant::now()),
        );
        preview.send(&Input::Wheel {
            x: 30.0,
            y: 600.0,
            delta_x: 0.0,
            delta_y: 30.0,
            modifiers: 0,
        });
    }
    let took = start.elapsed();
    let used = cpu.until_now();
    let frames: Vec<Seen> = seen.try_iter().collect();
    let gaps = frames
        .windows(2)
        .map(|w| ms(w[1].decoded - w[0].decoded))
        .collect();
    let seconds = took.as_secs_f64();
    let bytes: usize = frames.iter().map(|f| f.bytes).sum();
    let half = frames.iter().filter(|f| f.width <= 1280).count();
    println!(
        "desplazamiento: {:.1} cuadros/s decodificados, {} de {} a media resolución",
        frames.len() as f64 / seconds,
        half,
        frames.len()
    );
    summary("entre cuadros", gaps);
    if let Some(drawn) = drawn {
        // El mismo cuadro se dibuja más de una vez: se cuentan los distintos.
        let mut ids: Vec<u64> = drawn.try_iter().map(|(id, _)| id).collect();
        ids.dedup();
        println!(
            "  dibujados por la GPU: {:.1} distintos por segundo",
            ids.len() as f64 / seconds
        );
    }
    println!(
        "  ancho de banda: {:.1} Mbit/s, {:.0} kB por cuadro",
        bytes as f64 * 8.0 / seconds / 1e6,
        bytes as f64 / 1000.0 / frames.len().max(1) as f64
    );
    println!("  CPU (100% = un núcleo): {}", used);
    // Al frenar tiene que llegar uno nítido.
    let stopped = Instant::now();
    while let Ok(frame) = seen.recv_timeout(Duration::from_secs(1)) {
        if frame.width > 1280 {
            println!(
                "  cuadro nítido {:.0} ms después de frenar ({} kB)",
                ms(frame.decoded - stopped),
                frame.bytes / 1000
            );
            break;
        }
    }
}

/// CPU con la página quieta, y con una animación chica andando.
pub fn idle(link: &Link, seen: &Receiver<Seen>, name: &str) {
    wait_link(link);
    std::thread::sleep(Duration::from_secs(3));
    while seen.try_recv().is_ok() {}
    let cpu = Cpu::sample();
    std::thread::sleep(Duration::from_secs(6));
    let used = cpu.until_now();
    let frames: Vec<Seen> = seen.try_iter().collect();
    let bytes: usize = frames.iter().map(|f| f.bytes).sum();
    println!(
        "{name}: {:.1} cuadros/s, {:.1} Mbit/s, CPU: {used}",
        frames.len() as f64 / 6.0,
        bytes as f64 * 8.0 / 6.0 / 1e6
    );
}

/// Segundos de CPU gastados por este proceso, el servidor (`T4_SERVER_PID`) y sus hijos, que son
/// el Chromium.
struct Cpu {
    at: Instant,
    used: [f64; 3],
}

impl Cpu {
    fn sample() -> Cpu {
        let me = std::process::id();
        let server: u32 = std::env::var("T4_SERVER_PID")
            .ok()
            .and_then(|s| s.trim().parse().ok())
            .unwrap_or(0);
        let output = Command::new("ps")
            .args(["-axo", "pid=,ppid=,time="])
            .output()
            .expect("ps");
        let rows: Vec<(u32, u32, f64)> = String::from_utf8_lossy(&output.stdout)
            .lines()
            .filter_map(|line| {
                let mut parts = line.split_whitespace();
                let pid = parts.next()?.parse().ok()?;
                let parent = parts.next()?.parse().ok()?;
                let time = parts.next()?.split(':').try_fold(0.0, |total, part| {
                    Some(total * 60.0 + part.parse::<f64>().ok()?)
                })?;
                Some((pid, parent, time))
            })
            .collect();
        let mut family = vec![server];
        let mut next = 0;
        while server != 0 && next < family.len() {
            let parent = family[next];
            family.extend(rows.iter().filter(|r| r.1 == parent).map(|r| r.0));
            next += 1;
        }
        let total = |pids: &[u32]| {
            rows.iter()
                .filter(|r| pids.contains(&r.0))
                .map(|r| r.2)
                .sum()
        };
        Cpu {
            at: Instant::now(),
            used: [total(&[me]), total(&family[..1]), total(&family[1..])],
        }
    }

    fn until_now(&self) -> String {
        let now = Cpu::sample();
        let seconds = (now.at - self.at).as_secs_f64();
        let percent = |i: usize| (now.used[i] - self.used[i]) / seconds * 100.0;
        format!(
            "cliente {:.0}%, servidor {:.0}%, Chromium {:.0}%",
            percent(0),
            percent(1),
            percent(2)
        )
    }
}

pub type Frames = Receiver<Seen>;

/// El observador para [`crate::page::Painter`] y por dónde salen los cuadros.
pub fn frames() -> (impl FnMut(&Decoded) + Send, Frames) {
    let (sender, receiver) = channel();
    (
        move |frame: &Decoded| {
            let _ = sender.send(Seen::new(frame));
        },
        receiver,
    )
}

pub fn run(what: &str, link: &Link, seen: &Frames, drawn: Option<&Receiver<(u64, Instant)>>) {
    match what {
        "tecla" => keys(link, seen, drawn),
        "rueda" => scroll(link, seen, drawn),
        _ => idle(link, seen, "quieta"),
    }
}
