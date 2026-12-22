//! Compara hilos que ya existen con su copia local, sin tocar nada: solo lee.
//!
//! Pensado para un servidor con hilos de verdad. Por eso no muestra ni guarda contenido: solo tipos
//! de ítem, nombres de campo, cantidades y tiempos. La sesión debe tener solo `orchestration:read`.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use serde_json::Value;
use t3_state::{Link, Live, Options, Phase, Thread, order};
use t3_wire::Session;

use crate::Outcome;
use crate::compare::{as_value, compare};

/// La ruta sin ids ni valores: `.turnItems[x].status`.
fn shape(diff: &str) -> String {
    let (path, rest) = diff.split_once(": ").unwrap_or((diff, ""));
    let mut out = String::new();
    let mut inside = false;
    for c in path.chars() {
        match c {
            '[' => {
                inside = true;
                out.push('[');
            }
            ']' => {
                inside = false;
                out.push(']');
            }
            _ if inside => {}
            _ => out.push(c),
        }
    }
    let kind = [
        "falta acá",
        "falta",
        "sobra acá",
        "sobra",
        "mismo contenido",
    ]
    .into_iter()
    .find(|k| rest.starts_with(k))
    .unwrap_or("distinto");
    format!("{out}: {kind}")
}

struct One {
    items: usize,
    opened: Duration,
    whole: Duration,
    diffs: Vec<String>,
}

fn one(
    session: &Session,
    link: &Link,
    id: &str,
    types: &mut BTreeMap<String, usize>,
) -> Outcome<One> {
    let started = Instant::now();
    let live = Live::open(link.clone(), Thread::new(id, Options::default()), || {})?;
    let limit = Duration::from_secs(4);
    live.wait(limit, |t| t.projection().map(|_| ()))
        .ok_or_else(|| {
            live.read(|t| {
                let error = t.error().unwrap_or("sin error").replace(id, "ID");
                format!("no abrió: {:?}, {error}", t.phase())
            })
        })?;
    let opened = started.elapsed();
    live.wait(limit, |t| (t.phase() == Phase::Live).then_some(()))
        .ok_or("no quedó al día")?;
    while live.load_older()? {}
    let path = t3_wire::auth::thread_path(id);
    for _ in 0..4 {
        let started = Instant::now();
        let server: Value = t3_wire::json::parse(session.get(&path)?.get())?;
        let whole = started.elapsed();
        let sequence = server["snapshotSequence"].as_u64().unwrap_or(0);
        let local = live.wait(Duration::from_secs(2), |t| {
            (t.sequence() >= sequence).then(|| (t.sequence(), t.projection().cloned()))
        });
        let Some((at, Some(mut local))) = local else {
            continue;
        };
        if at != sequence {
            continue; // Sigue trabajando: volver a pedir.
        }
        order::like_server(&mut local);
        let (server, local) = (&server["projection"], as_value(&local));
        let items = server["turnItems"].as_array().map_or(&[][..], |l| l);
        for item in items {
            *types
                .entry(item["type"].as_str().unwrap_or("?").to_string())
                .or_default() += 1;
        }
        let mut diffs: Vec<String> = compare(server, &local).iter().map(|d| shape(d)).collect();
        // De los mensajes que faltan, qué son: si ninguna fila los usa, no se notan.
        let list = |v: &Value| v.as_array().cloned().unwrap_or_default();
        let ours = list(&local["messages"]);
        for m in list(&server["messages"]) {
            if !ours.iter().any(|o| o["id"] == m["id"]) {
                diffs.push(format!(
                    "  mensaje: rol {}, autor {}, con fila {}, con turno {}",
                    m["role"],
                    m["createdBy"],
                    items.iter().any(|i| i["messageId"] == m["id"]),
                    !m["runId"].is_null(),
                ));
            }
        }
        return Ok(One {
            items: items.len(),
            opened,
            whole,
            diffs,
        });
    }
    Err("cambia más rápido de lo que se puede comparar".into())
}

pub fn run(session: &Session, threads: &[String]) -> Outcome {
    let link = Link::open(session.clone())?;
    link.client().ok_or("sin conexión")?;
    let (mut types, mut shapes) = (BTreeMap::new(), BTreeMap::<String, (usize, usize)>::new());
    let (mut opened, mut whole, mut sizes) = (Vec::new(), Vec::new(), Vec::new());
    let (mut equal, mut failed) = (0, BTreeMap::<String, usize>::new());
    for id in threads {
        match one(session, &link, id, &mut types) {
            Ok(r) => {
                equal += usize::from(r.diffs.is_empty());
                let mut here = BTreeMap::<String, usize>::new();
                for d in r.diffs {
                    *here.entry(d).or_default() += 1;
                }
                for (d, n) in here {
                    let total = shapes.entry(d).or_default();
                    total.0 += 1;
                    total.1 += n;
                }
                opened.push(r.opened);
                whole.push(r.whole);
                sizes.push(r.items);
            }
            Err(e) => {
                let text = e.to_string();
                *failed.entry(text.chars().take(260).collect()).or_default() += 1;
            }
        }
    }
    opened.sort();
    whole.sort();
    sizes.sort();
    println!("{} hilos, {equal} sin ninguna diferencia", threads.len());
    if let (Some(slow), Some(big)) = (opened.last(), sizes.last()) {
        let mid = opened.len() / 2;
        println!("abrir: mediana {:.0?}, peor {slow:.0?}", opened[mid]);
        println!(
            "entero: mediana {:.0?}, peor {:.0?}",
            whole[mid],
            whole[whole.len() - 1]
        );
        println!("ítems por hilo: mediana {}, máximo {big}", sizes[mid]);
    }
    println!("tipos: {types:?}");
    for (d, (threads, times)) in shapes {
        println!("diferencia {d} · {threads} hilos, {times} veces");
    }
    for (e, n) in failed {
        println!("falló {n}: {e}");
    }
    link.close();
    Ok(())
}
