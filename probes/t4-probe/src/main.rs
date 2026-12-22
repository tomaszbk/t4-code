//! Prueba 0A. Cliente de consola del protocolo de T3, contra un servidor de prueba.
//!
//!   t4-probe pair <url> <código>       guarda el token en .local/token-<puerto>
//!   t4-probe shell                     proyectos e hilos
//!   t4-probe project <carpeta>         crea un proyecto
//!   t4-probe launch <proyecto> <texto> crea un hilo y sigue la respuesta
//!   t4-probe follow <hilo>
//!   t4-probe dump <hilo> <archivo>     guarda getThreadProjection
//!   t4-probe call <método> <json>
//!
//! Variables: T4_BASE (http://127.0.0.1:3901), T4_MODEL (claudeAgent/claude-haiku-4-5).

use std::error::Error;
use std::io::Write as _;

use serde_json::{Value, json};
use t3_wire::{Client, Session};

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

/// Un id aleatorio con forma de UUID v4.
fn uuid() -> Outcome<String> {
    use std::io::Read as _;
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

fn follow(client: &Client, thread: &str) -> Outcome {
    let stream = client.subscribe(
        "orchestration.subscribeThread",
        &json!({ "threadId": thread, "acceptTextDeltas": true }),
    );
    while let Some(item) = stream.next() {
        let item: Value = serde_json::from_str(item?.get())?;
        match item["kind"].as_str().unwrap_or("?") {
            "snapshot" => println!(
                "· estado inicial, secuencia {}, {} filas",
                item["snapshotSequence"],
                item["projection"]["visibleTurnItems"]
                    .as_array()
                    .map_or(0, Vec::len)
            ),
            "text-delta" => {
                if item["target"] == "message" {
                    print!("{}", item["chunk"].as_str().unwrap_or(""));
                    std::io::stdout().flush()?;
                }
            }
            "event" => {
                let event = &item["event"];
                if event["type"] == "turn-item.updated" {
                    println!(
                        "· {} {}",
                        event["payload"]["type"], event["payload"]["status"]
                    );
                }
                let done = matches!(
                    event["payload"]["status"].as_str(),
                    Some("completed" | "failed" | "interrupted" | "cancelled")
                );
                if event["type"] == "run.updated" && done {
                    println!("\n· turno {}", event["payload"]["status"]);
                    return Ok(());
                }
            }
            _ => {}
        }
    }
    Ok(())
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
                    "type": "project.create", "commandId": uuid()?, "projectId": uuid()?,
                    "title": root.file_name().and_then(|n| n.to_str()).unwrap_or("prueba"),
                    "workspaceRoot": root,
                }),
            )?;
            println!("{created}");
        }
        ["launch", project, text] => {
            let model =
                std::env::var("T4_MODEL").unwrap_or_else(|_| "claudeAgent/claude-haiku-4-5".into());
            let (instance, model) = model.split_once('/').ok_or("T4_MODEL: proveedor/modelo")?;
            let client = Client::connect(&session()?)?;
            let thread = uuid()?;
            client.call(
                "orchestration.launchThread",
                &json!({
                    "commandId": uuid()?, "threadId": thread, "projectId": project,
                    "title": text.chars().take(40).collect::<String>(),
                    "modelSelection": { "instanceId": instance, "model": model },
                    "runtimeMode": "full-access", "interactionMode": "default",
                    "workspaceStrategy": { "type": "root" },
                    "initialMessage": { "text": text, "attachments": [] },
                }),
            )?;
            println!("hilo {thread}");
            follow(&client, &thread)?;
        }
        ["follow", thread] => follow(&Client::connect(&session()?)?, thread)?,
        ["dump", thread, file] => {
            let client = Client::connect(&session()?)?;
            let got = client.call(
                "orchestration.getThreadProjection",
                &json!({ "threadId": thread }),
            )?;
            serde_json::from_str::<t3_state::Projection>(got.get())?;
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
