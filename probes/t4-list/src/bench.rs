//! Cuánto tarda la lista con 1.000 hilos. Los crea en el servidor de prueba si no están.

use std::sync::mpsc;
use std::time::{Duration, Instant};

use serde_json::json;
use t3_state::Shells;
use t3_state::sidebar::{Connection, Sidebar};
use t3_wire::new_id;

use crate::site::Site;
use crate::{Outcome, PORTS, now};

const THREADS: usize = 1_000;

/// Memoria residente de este proceso, en MB.
fn memory() -> Outcome<f64> {
    let pid = std::process::id().to_string();
    let out = std::process::Command::new("ps")
        .args(["-o", "rss=", "-p", &pid])
        .output()?;
    Ok(String::from_utf8(out.stdout)?.trim().parse::<f64>()? / 1024.0)
}

fn rows(sidebar: &Sidebar) -> usize {
    sidebar.shelves.iter().map(|shelf| shelf.rows.len()).sum()
}

fn report(name: &str, mut times: Vec<Duration>) {
    times.sort_unstable();
    let at = |part: f64| times[((times.len() - 1) as f64 * part) as usize];
    println!(
        "{name}: mediana {:.2?}, p95 {:.2?}, máximo {:.2?}",
        at(0.5),
        at(0.95),
        at(1.0)
    );
}

pub fn run() -> Outcome {
    let site = Site::new(0, PORTS[0])?;
    let active = |site: &Site| -> Outcome<Vec<String>> {
        let shell = site.shell()?;
        let list = shell["threads"].as_array().ok_or("sin hilos")?;
        let ids = shell["ids"].as_array().cloned().unwrap_or_default();
        let id = |v: &serde_json::Value| match v.as_u64() {
            Some(at) => ids
                .get(at as usize)
                .and_then(|id| id.as_str())
                .map(String::from),
            None => v.as_str().map(String::from),
        };
        let open = list.iter().filter(|t| t["settledOverride"].is_null());
        Ok(open.filter_map(|t| id(&t["id"])).collect())
    };
    let missing = THREADS.saturating_sub(active(&site)?.len());
    let since = Instant::now();
    std::thread::scope(|scope| {
        let work: Vec<_> = (0..4)
            .map(|part| {
                let site = &site;
                scope.spawn(move || {
                    (part..missing).step_by(4).try_for_each(|n| {
                        let created = site.create(&new_id(), &format!("Hilo de la medición {n}"));
                        created.map_err(|e| e.to_string())
                    })
                })
            })
            .collect();
        work.into_iter().try_for_each(|w| w.join().unwrap())
    })?;
    println!("{missing} hilos creados en {:.1?}", since.elapsed());
    let threads = active(&site)?;

    let cache = std::path::absolute(".local/lista/copia-medicion")?;
    let _ = std::fs::remove_dir_all(&cache);
    let before = memory()?;
    let (wake, woken) = mpsc::channel();
    let since = Instant::now();
    let shells = Shells::open(vec![site.server()?], Some(cache.clone()), move || {
        let _ = wake.send(());
    })?;
    let mut first = None;
    loop {
        let sidebar = shells.sidebar(now());
        if rows(&sidebar) >= THREADS {
            first.get_or_insert(since.elapsed());
        }
        if sidebar.environments[0].link == Connection::Online {
            break;
        }
        woken.recv_timeout(Duration::from_secs(20))?;
    }
    println!(
        "sin copia: primera lista en {:.1?}, al día en {:.1?}",
        first.unwrap_or_default(),
        since.elapsed()
    );

    // Un cambio por vez, como los que llegan durante el día.
    let (mut arrived, mut computed, mut idle) = (Vec::new(), Vec::new(), Vec::new());
    for n in 0..100 {
        std::thread::sleep(Duration::from_millis(20));
        while woken.try_recv().is_ok() {}
        shells.sidebar(now());
        let thread = &threads[(n * 37) % threads.len()];
        let title = format!("Cambio {n}");
        let since = Instant::now();
        site.act(thread, "thread.metadata.update", json!({ "title": title }))?;
        loop {
            woken.recv_timeout(Duration::from_secs(5))?;
            let started = Instant::now();
            let sidebar = shells.sidebar(now());
            let took = started.elapsed();
            let mut all = sidebar.shelves.iter().flat_map(|shelf| &shelf.rows);
            if all.any(|row| row.title == title) {
                computed.push(took);
                arrived.push(since.elapsed());
                break;
            }
        }
        let started = Instant::now();
        shells.sidebar(now());
        idle.push(started.elapsed());
    }
    report("recalcular la lista después de un cambio", computed);
    report("pedirla sin cambios", idle);
    report("desde el comando hasta la lista nueva", arrived);
    println!(
        "memoria: {:.1} MB antes, {:.1} MB con la lista",
        before,
        memory()?
    );
    let since = Instant::now();
    drop(shells);
    println!("cerrar y guardar: {:.1?}", since.elapsed());
    for file in std::fs::read_dir(cache.join("shells"))? {
        println!("copia: {} KB", file?.metadata()?.len() / 1024);
    }

    site.proxy.down(true);
    let mut times = Vec::new();
    for _ in 0..20 {
        let server = site.server()?;
        let since = Instant::now();
        let shells = Shells::open(vec![server], Some(cache.clone()), || {})?;
        let sidebar = shells.sidebar(now());
        times.push(since.elapsed());
        if rows(&sidebar) < THREADS {
            return Err("la copia no trajo todo".into());
        }
    }
    report("abrir desde la copia, sin red", times);
    Ok(())
}
