//! Prueba 0E, lado servidor y red.
//!
//!   t4-bench seed <proyecto> <turnos>       crea un hilo con el agente de repetición de T3 (sin costo)
//!   t4-bench open <hilo> [ida_ms Mbit]      mide abrirlo, opcionalmente detrás de una red simulada
//!
//! Variables: T4_BASE, y T4_TOKEN_FILE con el token de la sesión. No guarda contenido, solo tiempos y tamaños.

use std::error::Error;
use std::io::{Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use t3_wire::{Client, Session};

type Outcome<T = ()> = Result<T, Box<dyn Error>>;

const ROUNDS: usize = 7;
/// Lo que pide el cliente oficial (boundedThreadSnapshotHttp.ts).
const COMPACT: &str = "compactTurnItems=1&dedupeBodies=1&compactIds=1&compactItemBodies=1&pruneOffWindowMessages=1&deferWork=1&deferTurns=1&historyGap=1";

fn uuid() -> Outcome<String> {
    let mut b = [0u8; 16];
    std::fs::File::open("/dev/urandom")?.read_exact(&mut b)?;
    b[6] = (b[6] & 0x0f) | 0x40;
    b[8] = (b[8] & 0x3f) | 0x80;
    let h: String = b.iter().map(|x| format!("{x:02x}")).collect();
    Ok(format!(
        "{}-{}-{}-{}-{}",
        &h[..8],
        &h[8..12],
        &h[12..16],
        &h[16..20],
        &h[20..]
    ))
}

/// Copia en un sentido con demora fija y ancho de banda limitado, sin frenar la lectura.
fn shape(mut from: TcpStream, mut to: TcpStream, delay: Duration, bits_per_ms: f64) {
    let (tx, rx) = mpsc::channel::<(Instant, Vec<u8>)>();
    std::thread::spawn(move || {
        let mut free = Instant::now();
        for (due, data) in rx {
            free = free.max(due)
                + Duration::from_secs_f64(data.len() as f64 * 8.0 / bits_per_ms / 1e3);
            std::thread::sleep(free.saturating_duration_since(Instant::now()));
            if to.write_all(&data).is_err() {
                break;
            }
        }
        let _ = to.shutdown(Shutdown::Write);
    });
    let mut buffer = [0u8; 4096];
    while let Ok(n) = from.read(&mut buffer) {
        if n == 0
            || tx
                .send((Instant::now() + delay, buffer[..n].to_vec()))
                .is_err()
        {
            break;
        }
    }
}

/// Una red simulada delante del servidor. Devuelve la dirección nueva.
fn network(base: &str, delay: Duration, mbit: f64) -> Outcome<String> {
    let target = base.trim_start_matches("http://").to_string();
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let address = format!("http://{}", listener.local_addr()?);
    std::thread::spawn(move || {
        for client in listener.incoming().flatten() {
            // El saludo TCP cuesta una ida y vuelta.
            std::thread::sleep(delay * 2);
            let Ok(server) = TcpStream::connect(&target) else {
                continue;
            };
            let _ = (client.set_nodelay(true), server.set_nodelay(true));
            let (Ok(c), Ok(s)) = (client.try_clone(), server.try_clone()) else {
                continue;
            };
            std::thread::spawn(move || shape(client, server, delay, mbit * 1e3));
            std::thread::spawn(move || shape(s, c, delay, mbit * 1e3));
        }
    });
    Ok(address)
}

fn wait_run(client: &Client, thread: &str, turns: usize) -> Outcome {
    let stream = client.subscribe(
        "orchestration.subscribeThread",
        &json!({ "threadId": thread }),
    );
    let mut done = std::collections::HashSet::new();
    let mut note = |run: &Value| {
        if matches!(
            run["status"].as_str(),
            Some("completed" | "failed" | "interrupted")
        ) {
            done.insert(run["id"].to_string());
        }
        done.len() >= turns
    };
    while let Some(item) = stream.next() {
        let item: Value = serde_json::from_str(item?.get())?;
        for run in item["projection"]["runs"].as_array().into_iter().flatten() {
            if note(run) {
                return Ok(());
            }
        }
        if item["event"]["type"] == "run.updated" && note(&item["event"]["payload"]) {
            return Ok(());
        }
    }
    Err("se cortó antes de terminar".into())
}

fn seed(session: &Session, project: &str, turns: usize) -> Outcome {
    let client = Client::connect(session)?;
    let thread = uuid()?;
    client.call(
        "orchestration.launchThread",
        &json!({
            "commandId": uuid()?, "threadId": thread, "projectId": project,
            "title": format!("Hilo de {turns} turnos"),
            "modelSelection": { "instanceId": "devReplay", "model": "bench-heavy" },
            "runtimeMode": "full-access", "interactionMode": "default",
            "workspaceStrategy": { "type": "root" },
            "initialMessage": { "text": "Turno 1", "attachments": [] },
        }),
    )?;
    wait_run(&client, &thread, 1)?;
    for turn in 2..=turns {
        client.call(
            "orchestration.dispatchCommand",
            &json!({
                "type": "message.dispatch", "commandId": uuid()?, "threadId": thread,
                "messageId": uuid()?, "text": format!("Turno {turn}"), "attachments": [],
                "createdBy": "user", "creationSource": "web",
                "dispatchMode": { "type": "start_immediately" },
            }),
        )?;
        wait_run(&client, &thread, turn)?;
    }
    println!("{thread}");
    Ok(())
}

fn median(mut samples: Vec<f64>) -> f64 {
    samples.sort_by(f64::total_cmp);
    samples[samples.len() / 2]
}

/// Mide una operación varias veces: hasta tener el texto, interpretarlo, y bytes.
fn measure(name: &str, mut fetch: impl FnMut() -> Outcome<String>) -> Outcome {
    let (mut wire, mut parse, mut bytes) = (Vec::new(), Vec::new(), 0);
    for _ in 0..ROUNDS {
        let start = Instant::now();
        let text = fetch()?;
        wire.push(start.elapsed().as_secs_f64() * 1e3);
        let start = Instant::now();
        let value: Value = serde_json::from_str(&text)?;
        parse.push(start.elapsed().as_secs_f64() * 1e3);
        drop(value);
        bytes = text.len();
    }
    println!(
        "{name:34} {:8.1} ms   interpretar {:6.2} ms   {:9.1} KB sin comprimir",
        median(wire),
        median(parse),
        bytes as f64 / 1024.0
    );
    Ok(())
}

fn open(session: &Session, thread: &str) -> Outcome {
    measure("conectar (ticket + WebSocket)", || {
        Client::connect(session)?;
        Ok("null".into())
    })?;
    measure("lista de hilos, HTTP", || {
        Ok(session.get("/api/orchestration/shell")?.get().to_string())
    })?;
    let bounded = format!("{}/bounded", t3_wire::auth::thread_path(thread));
    measure("hilo, ventana del cliente oficial", || {
        Ok(session
            .get(&format!("{bounded}?{COMPACT}"))?
            .get()
            .to_string())
    })?;
    measure("hilo, ventana sin compactar", || {
        Ok(session.get(&bounded)?.get().to_string())
    })?;
    let client = Client::connect(session)?;
    measure("hilo, ventana por WebSocket", || {
        let stream = client.subscribe(
            "orchestration.subscribeThread",
            &json!({ "threadId": thread, "acceptBoundedSnapshot": true }),
        );
        let first = stream.next().ok_or("vacío")??;
        Ok(first.get().to_string())
    })?;
    measure("getThreadProjection (ventana chica)", || {
        let whole = client.call(
            "orchestration.getThreadProjection",
            &json!({ "threadId": thread }),
        )?;
        Ok(whole.get().to_string())
    })?;
    Ok(())
}

fn main() -> Outcome {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let base = std::env::var("T4_BASE")?;
    let token = std::fs::read_to_string(std::env::var("T4_TOKEN_FILE")?)?
        .trim()
        .to_string();
    match args.as_slice() {
        ["seed", project, turns] => seed(&Session::new(&base, token), project, turns.parse()?),
        ["open", thread] => open(&Session::new(&base, token), thread),
        ["open", thread, delay, mbit] => {
            let delay = Duration::from_secs_f64(delay.parse::<f64>()? / 1e3);
            open(
                &Session::new(&network(&base, delay, mbit.parse()?)?, token),
                thread,
            )
        }
        _ => Err("ver la ayuda al principio de probes/t4-bench/src/main.rs".into()),
    }
}
