//! Prueba 0A. Cliente de consola del protocolo de T3, contra un servidor de prueba.
//!
//!   t4-probe pair <url> <código>       guarda el token en .local/token-<puerto>
//!   t4-probe shell                     proyectos e hilos
//!   t4-probe project <carpeta>         crea un proyecto
//!   t4-probe launch <proyecto> <texto> crea un hilo y sigue la respuesta
//!   t4-probe follow <hilo>             lo sigue en vivo, reconectando si hace falta
//!   t4-probe dump <hilo> <archivo>     guarda el hilo entero, como lo da el servidor
//!   t4-probe suite [hilos…]            corre los hilos de prueba y compara con el servidor
//!   t4-probe record [hilos…]           lo mismo, y guarda lo recibido en fixtures/threads/
//!   t4-probe open <hilo>               mide cuánto tarda en abrirse
//!   t4-probe restart <archivo-pid>     reinicia el servidor de prueba en medio de tres turnos
//!   t4-probe audit <cuántos>          compara los hilos más recientes sin mostrar contenido; solo lee
//!   t4-probe call <método> <json>
//!
//! Variables: T4_BASE (http://127.0.0.1:3901), T4_MODEL (claudeAgent/claude-haiku-4-5).

mod audit;
mod compare;
mod proxy;
mod scenarios;
mod stage;
mod tape;

use std::collections::HashMap;
use std::error::Error;
use std::io::Write as _;
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};
use t3_state::{Command, Effect, Link, LinkState, Live, Options, Phase, Sent, Thread};
use t3_wire::{Client, Session, new_id};

use stage::Stage;
use tape::Sanitizer;

type Outcome<T = ()> = Result<T, Box<dyn Error>>;

fn base() -> String {
    std::env::var("T4_BASE").unwrap_or_else(|_| "http://127.0.0.1:3901".into())
}

fn token_path(base: &str) -> String {
    let port = base.rsplit(':').next().unwrap_or("x").trim_matches('/');
    format!(".local/token-{port}")
}

fn session() -> Outcome<Session> {
    let base = base();
    let token = std::fs::read_to_string(token_path(&base))?;
    Ok(Session::new(&base, token.trim().to_string()))
}

fn first_shell(client: &Client) -> Outcome<Value> {
    let shell = client.subscribe("orchestration.subscribeShell", &json!({}));
    while let Some(item) = shell.next() {
        let item: Value = serde_json::from_str(item?.get())?;
        if item["kind"] == "snapshot" {
            return Ok(item);
        }
    }
    Err("el servidor cerró la lista sin mandarla".into())
}

/// Sigue un hilo en vivo con el motor, aunque se corte la red, hasta que termine el turno.
fn follow(link: &Link, id: &str) -> Outcome {
    let live = Live::open(link.clone(), Thread::new(id, Options::default()), || {})?;
    let mut seen: HashMap<String, (String, String)> = HashMap::new();
    let mut phase = Phase::Offline;
    loop {
        // Se despierta con cada cambio; el límite solo sirve para mostrar el estado de la red.
        let mut out = String::new();
        let done = live.wait(Duration::from_millis(100), |thread| {
            if thread.phase() != phase {
                phase = thread.phase();
                out += &format!("\n· {phase:?}, secuencia {}\n", thread.sequence());
            }
            let p = thread.projection()?;
            for row in &p.visible_turn_items {
                let field = |name| row.item[name].as_str().unwrap_or("").to_string();
                let (kind, status, text) = (field("type"), field("status"), field("text"));
                let old = seen.entry(row.source_item_id.clone()).or_default();
                if old.0 != status {
                    out += &format!("\n· {kind} {status}\n");
                    old.0 = status;
                }
                if kind == "assistant_message" && old.1 != text {
                    out += text.strip_prefix(&old.1).unwrap_or(&text);
                    old.1 = text;
                }
            }
            let over = !p.runs.is_empty() && p.runs.iter().all(|r| stage::is_over(r));
            (phase == Phase::Live && over).then(|| thread.counters())
        });
        print!("{out}");
        std::io::stdout().flush()?;
        if let Some(counters) = done {
            println!("\n· terminó. {counters:?}");
            return Ok(());
        }
        if let LinkState::Blocked(error) = link.state() {
            return Err(error.into());
        }
    }
}

/// Cuánto tarda en verse un hilo, según cómo se abra. La mediana de nueve.
fn open(id: &str) -> Outcome {
    let session = session()?;
    let whole = Options {
        window: false,
        dedupe: false,
        text_deltas: true,
    };
    let link = Link::open(session.clone())?;
    link.client().ok_or("sin conexión")?;
    let seen = |thread: Thread, phase: Option<Phase>| -> Outcome<(Duration, Thread)> {
        let started = Instant::now();
        let live = Live::open(link.clone(), thread, || {})?;
        let found = live.wait(Duration::from_secs(20), |t| {
            (t.projection().is_some() && phase.is_none_or(|p| t.phase() == p)).then(|| t.clone())
        });
        Ok((started.elapsed(), found.ok_or("no abrió")?))
    };
    let saved = |options| -> Outcome<String> {
        let (_, thread) = seen(Thread::new(id, options), Some(Phase::Live))?;
        Ok(serde_json::to_string(&thread.save().ok_or("sin copia")?)?)
    };
    let copy = saved(Options::default())?;
    println!(
        "copia guardada de la ventana: {} KB; del hilo entero: {} KB",
        copy.len() / 1024,
        saved(whole)?.len() / 1024
    );
    let from_copy = || -> Outcome<Thread> {
        Ok(Thread::from_saved(
            id,
            Options::default(),
            serde_json::from_str(&copy)?,
        ))
    };
    type Start<'a> = Box<dyn Fn() -> Outcome<Thread> + 'a>;
    let ways: [(&str, Start<'_>, Option<Phase>); 6] = [
        (
            "hilo entero, se ve",
            Box::new(|| Ok(Thread::new(id, whole))),
            None,
        ),
        (
            "hilo entero, al día",
            Box::new(|| Ok(Thread::new(id, whole))),
            Some(Phase::Live),
        ),
        (
            "ventana, se ve",
            Box::new(|| Ok(Thread::new(id, Options::default()))),
            None,
        ),
        (
            "ventana, al día",
            Box::new(|| Ok(Thread::new(id, Options::default()))),
            Some(Phase::Live),
        ),
        ("copia guardada, se ve", Box::new(from_copy), None),
        (
            "copia guardada, al día",
            Box::new(from_copy),
            Some(Phase::Live),
        ),
    ];
    for (name, start, phase) in ways {
        let mut times = Vec::new();
        for _ in 0..9 {
            let from = Instant::now();
            // Leer la copia cuenta.
            let thread = start()?;
            let read = from.elapsed();
            times.push(read + seen(thread, phase)?.0);
        }
        times.sort();
        println!("{name}: {:.1?}", times[4]);
    }
    link.close();
    Ok(())
}

/// Reinicia el servidor de prueba en medio de tres turnos y compara lo que quedó.
/// `pid_file` es del servidor que se lanzó con tools/test-server/t3-test.sh.
fn restart(pid_file: &str) -> Outcome {
    let session = session()?;
    let stamp = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs();
    let root = std::path::absolute(format!(".local/suite/{stamp}-reinicio"))?;
    let long: String = (1..=60)
        .map(|i| format!("Párrafo {i}: ñandú 🐦. \\n\\n"))
        .collect();
    let dictate = scenarios::guion(&format!("dicta 90 6 {long}"));
    let mut stages = Vec::new();
    for (name, model, text) in [
        ("reinicio-texto", "guion/guion", dictate.as_str()),
        (
            "reinicio-herramientas",
            "devReplay/bench-stream",
            "transmití",
        ),
        ("reinicio-pregunta", "devReplay/question", "preguntame"),
    ] {
        let mut stage = Stage::new(name, &session, &root)?;
        stage.launch(model, text, json!({}))?;
        stages.push(stage);
    }
    stages[0].streaming(3)?;
    stages[1].moving(6)?;
    stages[2].request()?;
    let before: Vec<_> = stages
        .iter()
        .map(|s| s.window().read(Thread::counters))
        .collect();

    let pid = std::fs::read_to_string(pid_file)?;
    let kill = |signal: &str| {
        let done = std::process::Command::new("kill")
            .args([signal, pid.trim()])
            .status();
        done.is_ok_and(|s| s.success())
    };
    let down = Instant::now();
    kill("-TERM");
    while kill("-0") && down.elapsed() < Duration::from_secs(15) {
        std::thread::sleep(Duration::from_millis(100));
    }
    if kill("-0") {
        return Err("el servidor no se apagó".into());
    }
    println!("servidor apagado en {:.1?}", down.elapsed());
    let log = std::fs::File::options()
        .append(true)
        .create(true)
        .open(".local/server.log")?;
    let child = std::process::Command::new("tools/test-server/t3-test.sh")
        .arg("serve")
        .stdin(std::process::Stdio::null())
        .stdout(log.try_clone()?)
        .stderr(log)
        .spawn()?;
    std::fs::write(pid_file, child.id().to_string())?;
    let mut good = true;
    for (mut stage, before) in stages.into_iter().zip(before) {
        let back = stage.window().wait(Duration::from_secs(40), |t| {
            (t.phase() == Phase::Live && t.counters().subscriptions > before.subscriptions)
                .then_some(())
        });
        if back.is_none() {
            return Err("no volvió a conectar".into());
        }
        println!("{}: al día a los {:.1?}", stage.name, down.elapsed());
        // El cliente directo murió con el servidor: hace falta otro para mandar comandos.
        stage.client = Client::connect(&session)?;
        let statuses = stage.whole().read(|t| {
            let p = t.projection().expect("hay estado");
            p.runs
                .iter()
                .map(|r| r["status"].to_string())
                .collect::<Vec<_>>()
        });
        println!("  turnos tras el reinicio: {}", statuses.join(", "));
        // T3 continúa solo el turno que cortó el reinicio. Los que no terminan nunca se interrumpen.
        if stage.name == "reinicio-herramientas" {
            let run = stage.running()?;
            stage.command(json!({ "type": "run.interrupt", "runId": run }))?;
        }
        stage.say(
            &scenarios::guion("di Después del reinicio ✅."),
            json!({ "type": "start_immediately" }),
            json!({ "modelSelection": stage::selection("guion/guion") }),
        )?;
        stage.wait("la respuesta nueva", |p| {
            let said = |m: &std::sync::Arc<Value>| {
                m["role"] == "assistant"
                    && m["text"]
                        .as_str()
                        .is_some_and(|t| t.contains("reinicio ✅"))
            };
            (p.messages.iter().any(said) && p.runs.iter().all(|r| stage::is_over(r))).then_some(())
        })?;
        let report = stage.finish()?;
        good &= report.diffs.is_empty();
        println!(
            "  {}: {}",
            if report.diffs.is_empty() {
                "igual"
            } else {
                "DISTINTO"
            },
            report.line
        );
        report.diffs.iter().take(10).for_each(|d| println!("  {d}"));
    }
    if good {
        Ok(())
    } else {
        Err("hubo diferencias".into())
    }
}

/// Corre los hilos de prueba, de a seis, y compara cada uno con el servidor.
fn suite(names: &[&str], save: bool) -> Outcome {
    let session = session()?;
    let stamp = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs();
    let root = std::path::absolute(format!(".local/suite/{stamp}"))?;
    let chosen: Vec<_> = scenarios::ALL
        .iter()
        .filter(|(name, _)| names.is_empty() || names.contains(name))
        .collect();
    let queue = Mutex::new(chosen.iter());
    let reports = Mutex::new(Vec::new());
    let started = Instant::now();
    std::thread::scope(|scope| {
        for _ in 0..6 {
            scope.spawn(|| {
                loop {
                    let Some((name, run)) = queue.lock().unwrap().next() else {
                        return;
                    };
                    let at = Instant::now();
                    let result = Stage::new(name, &session, &root).and_then(|mut stage| {
                        run(&mut stage).map_err(|e| format!("hilo {}: {e}", stage.thread))?;
                        stage.finish()
                    });
                    match &result {
                        Ok(r) if r.diffs.is_empty() => {
                            println!("igual      {name}: {} ({:.0?})", r.line, at.elapsed())
                        }
                        Ok(r) => {
                            println!("DISTINTO   {name} {}: {}", r.thread, r.line);
                            r.diffs
                                .iter()
                                .take(12)
                                .for_each(|d| println!("             {d}"));
                            println!("             ({} diferencias)", r.diffs.len());
                        }
                        Err(e) => println!("NO CORRIÓ  {name}: {e}"),
                    }
                    if let Ok(r) = &result {
                        r.notes.iter().for_each(|n| println!("             {n}"));
                    }
                    reports
                        .lock()
                        .unwrap()
                        .push(result.map_err(|e| e.to_string()));
                }
            });
        }
    });
    let reports = reports.into_inner().unwrap();
    let equal = |r: &&Result<stage::Report, String>| matches!(r, Ok(r) if r.diffs.is_empty());
    let good = reports.iter().filter(equal).count();
    println!(
        "{good} de {} iguales, en {:.0?}",
        chosen.len(),
        started.elapsed()
    );
    if save {
        let cleaner = Sanitizer::new([session.token().to_string()]);
        let folder = std::path::Path::new("fixtures/threads");
        std::fs::create_dir_all(folder)?;
        for report in reports.iter().flatten().filter(|r| r.diffs.is_empty()) {
            let tape = cleaner.clean(&report.tape);
            let last = cleaner.clean(&serde_json::to_string(&report.server)?);
            let leaks = [cleaner.leaks(&tape), cleaner.leaks(&last)].concat();
            if !leaks.is_empty() {
                return Err(format!("{}: queda {leaks:?}", report.name).into());
            }
            std::fs::write(folder.join(format!("{}.jsonl", report.name)), tape)?;
            std::fs::write(
                folder.join(format!("{}.final.json", report.name)),
                last + "\n",
            )?;
        }
    }
    if good == chosen.len() {
        Ok(())
    } else {
        Err("hubo diferencias".into())
    }
}

fn main() -> Outcome {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match args.as_slice() {
        ["pair", url, code] => {
            let session = Session::pair(url, code, "t4-probe")?;
            let path = token_path(url);
            std::fs::write(&path, session.token())?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt as _;
                std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;
            }
            println!("emparejado; token en {path}");
        }
        ["shell"] => {
            let shell = first_shell(&Client::connect(&session()?)?)?;
            let shell = shell.get("snapshot").unwrap_or(&shell);
            for p in shell["projects"].as_array().into_iter().flatten() {
                println!("proyecto {} {}", p["id"], p["title"]);
            }
            for t in shell["threads"].as_array().into_iter().flatten() {
                println!("hilo {} {} {}", t["id"], t["title"], t["status"]);
            }
        }
        ["project", folder] => {
            let root = std::fs::canonicalize(folder)?;
            let created = session()?.post(
                "/api/projects/mutate",
                &json!({
                    "type": "project.create", "commandId": new_id(), "projectId": new_id(),
                    "title": root.file_name().and_then(|n| n.to_str()).unwrap_or("prueba"),
                    "workspaceRoot": root,
                }),
            )?;
            println!("{created}");
        }
        ["launch", project, text] => {
            let model =
                std::env::var("T4_MODEL").unwrap_or_else(|_| "claudeAgent/claude-haiku-4-5".into());
            let link = Link::open(session()?)?;
            let thread = new_id();
            let command = Command::new(
                "orchestration.launchThread",
                json!({
                    "threadId": thread, "projectId": project,
                    "title": text.chars().take(40).collect::<String>(),
                    "modelSelection": stage::selection(&model),
                    "runtimeMode": "full-access", "interactionMode": "default",
                    "workspaceStrategy": { "type": "root" },
                    "initialMessage": { "text": text, "attachments": [] },
                }),
                Effect::Thread {
                    thread: thread.clone(),
                },
            );
            let sent = command.send(&link.client().ok_or("sin conexión")?);
            // Si se cortó, no se manda de nuevo solo: se pregunta.
            match sent {
                Sent::Accepted(_) => println!("hilo {thread}"),
                Sent::Rejected(error) => return Err(error.into()),
                Sent::Uncertain => println!("se cortó: {:?}", command.check(&session()?)?),
            }
            follow(&link, &thread)?;
        }
        ["follow", thread] => follow(&Link::open(session()?)?, thread)?,
        ["suite", names @ ..] => suite(names, false)?,
        ["open", thread] => open(thread)?,
        ["audit", count] => {
            let session = session()?;
            let shell = first_shell(&Client::connect(&session)?)?;
            let mut threads: Vec<(&str, &str)> = shell["snapshot"]["threads"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|t| Some((t["updatedAt"].as_str()?, t["id"].as_str()?)))
                .collect();
            threads.sort_by(|a, b| b.cmp(a));
            let ids: Vec<String> = threads
                .into_iter()
                .take(count.parse()?)
                .map(|(_, id)| id.to_string())
                .collect();
            audit::run(&session, &ids)?;
        }
        ["restart", pid_file] => restart(pid_file)?,
        ["record", names @ ..] => suite(names, true)?,
        ["dump", thread, file] => {
            let got = session()?.get(&t3_wire::auth::thread_path(thread))?;
            std::fs::write(file, got.get())?;
            println!("{} bytes", got.get().len());
        }
        ["call", method, payload] => {
            let client = Client::connect(&session()?)?;
            println!("{}", client.call(method, &serde_json::from_str(payload)?)?);
        }
        _ => return Err("ver la ayuda al principio de probes/t4-probe/src/main.rs".into()),
    }
    Ok(())
}
