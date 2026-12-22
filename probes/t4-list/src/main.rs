//! Prueba 1A: la barra lateral contra servidores de prueba, y cuánto tarda.
//!
//!   t4-list live     recorre los estados con dos servidores y cortes de red; deja .local/cinta.json,
//!                    que `tools/oracle` compara con el cliente oficial
//!   t4-list restart  apaga uno de los dos, mira que el otro siga, lo levanta y compara
//!   t4-list copy     arranca de la copia guardada, sin red
//!   t4-list settings cambia los ajustes del servidor que mueven la lista
//!   t4-list bench    mide con 1.000 hilos inventados
//!
//! Los servidores son los de los puertos 3905 y 3906, con el token en `.local/token-<puerto>`.

mod bench;
#[allow(dead_code)]
#[path = "../../t4-probe/src/proxy.rs"]
mod proxy;
#[path = "../../../tools/oracle/shown.rs"]
mod shown;
mod site;

use std::error::Error;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};
use t3_state::Shells;
use t3_state::shell::settled::Cut;
use t3_state::shell::{record::Strings, time};
use t3_state::sidebar::{Connection, Row, Section, Sidebar, Status};
use t3_wire::new_id;

use shown::shown;
use site::{Site, Tape};

type Outcome<T = ()> = Result<T, Box<dyn Error>>;
const PORTS: [u16; 2] = [3905, 3906];

pub fn now() -> i64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.map_or(0, |since| since.as_millis() as i64)
}

/// Dibuja como lo haría la app: cuando la despiertan y cuando la lista dice que hay que volver a mirar.
struct Screen {
    shells: Arc<Shells>,
    done: Arc<AtomicBool>,
    drawer: Option<std::thread::JoinHandle<()>>,
}

impl Screen {
    fn open(sites: &[Site], through_proxy: bool, cache: Option<PathBuf>) -> Outcome<Screen> {
        let servers = sites
            .iter()
            .map(|site| {
                if through_proxy {
                    site.server()
                } else {
                    site.direct()
                }
            })
            .collect::<Outcome<Vec<_>>>()?;
        let (wake, woken) = mpsc::channel();
        let shells = Arc::new(Shells::open(servers, cache, move || {
            let _ = wake.send(());
        })?);
        let done = Arc::new(AtomicBool::new(false));
        let drawer = std::thread::spawn({
            let (shells, done) = (shells.clone(), done.clone());
            move || {
                while !done.load(Ordering::SeqCst) {
                    let due = shells
                        .sidebar(now())
                        .refresh_at
                        .map_or(200, |at| at - now());
                    let _ = woken.recv_timeout(Duration::from_millis(due.clamp(0, 200) as u64));
                    while woken.try_recv().is_ok() {}
                }
            }
        });
        Ok(Screen {
            shells,
            done,
            drawer: Some(drawer),
        })
    }

    fn sidebar(&self) -> Arc<Sidebar> {
        self.shells.sidebar(now())
    }

    fn row(&self, thread: &str) -> Option<Arc<Row>> {
        let sidebar = self.sidebar();
        let mut rows = sidebar.shelves.iter().flat_map(|shelf| &shelf.rows);
        rows.find(|row| &*row.key.thread == thread).cloned()
    }

    fn wait(&self, what: &str, mut f: impl FnMut(&Sidebar) -> bool) -> Outcome<Duration> {
        let since = Instant::now();
        while !f(&self.sidebar()) {
            if since.elapsed() > Duration::from_secs(40) {
                return Err(format!("no pasó a tiempo: {what}").into());
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        Ok(since.elapsed())
    }

    fn wait_row(&self, thread: &str, what: &str, f: impl Fn(&Row) -> bool) -> Outcome<Duration> {
        self.wait(what, |_| self.row(thread).is_some_and(|row| f(&row)))
    }

    fn online(&self) -> Outcome<Duration> {
        self.wait("todos conectados", |sidebar| {
            let mut all = sidebar.environments.iter();
            !sidebar.environments.is_empty() && all.all(|e| e.link == Connection::Online)
        })
    }
}

impl Drop for Screen {
    fn drop(&mut self) {
        self.done.store(true, Ordering::SeqCst);
        if let Some(drawer) = self.drawer.take() {
            let _ = drawer.join();
        }
    }
}

struct Run {
    sites: Vec<Site>,
    ids: Vec<Arc<str>>,
    cuts: Vec<Option<Cut>>,
    screen: Screen,
    tape: Arc<Mutex<Tape>>,
}

impl Run {
    /// Espera a que no llegue nada y anota qué se ve. El cliente oficial tiene que ver lo mismo.
    fn check(&self, name: &str) -> Outcome {
        self.screen.online()?;
        let quiet = Duration::from_millis(2_300);
        let since = Instant::now();
        loop {
            let last = self.tape.lock().unwrap().last;
            if last.is_none_or(|last| last.elapsed() > quiet) && since.elapsed() > quiet {
                break;
            }
            if since.elapsed() > Duration::from_secs(20) {
                return Err(format!("no se quedó quieto: {name}").into());
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        let mut ops = Vec::new();
        for (site, cut) in self.sites.iter().zip(&self.cuts) {
            if let Some(cut) = cut {
                ops.push(site.counts(cut)?);
            }
        }
        let mut tape = self.tape.lock().unwrap();
        tape.push(ops);
        let step = tape.steps.last_mut().ok_or("cinta vacía")?;
        let sidebar = self.screen.shells.sidebar(step["at"].as_i64().unwrap_or(0));
        step["name"] = name.into();
        step["live"] = json!({
            "shelves": shown(&sidebar, &self.ids),
            "more": sidebar.shelves[Section::Settled as usize].more,
        });
        let rows: Vec<_> = sidebar
            .shelves
            .iter()
            .map(|shelf| shelf.rows.len())
            .collect();
        println!("· {name}: {rows:?}, faltan {}", sidebar.shelves[4].more);
        Ok(())
    }
}

/// Hilos quietos y muchos ya guardados, con fechas viejas y algunas iguales.
fn furnish(site: &Site) -> Outcome<Vec<String>> {
    let mut threads = Vec::new();
    let start = now();
    for n in 0..70 {
        let id = if n % 3 == 0 {
            format!("thread:delegated-task:command%3Amcp%3A{}", new_id())
        } else {
            new_id()
        };
        site.create(&id, &format!("Hilo {n}"))?;
        if n >= 6 {
            let at = time::iso(start - i64::from(n / 2) * 3_600_000);
            site.act(&id, "thread.settle", json!({ "settledAt": at }))?;
        }
        threads.push(id);
    }
    Ok(threads)
}

fn live() -> Outcome {
    let mut sites = PORTS
        .iter()
        .enumerate()
        .map(|(at, port)| Site::new(at, *port))
        .collect::<Outcome<Vec<_>>>()?;
    let made: Vec<Vec<String>> = std::thread::scope(|scope| {
        let work: Vec<_> = sites
            .iter()
            .map(|site| scope.spawn(|| furnish(site).map_err(|e| e.to_string())))
            .collect();
        let done = work.into_iter().map(|w| w.join().unwrap());
        done.collect::<Result<_, String>>()
    })?;
    let tape = Arc::new(Mutex::new(Tape::default()));
    let mut cuts = Vec::new();
    for site in &mut sites {
        let body = site.shell()?;
        cuts.push(Cut::read(
            &body["olderSettled"],
            &Strings::read(body.get("ids")),
        ));
        site.record(&tape)?;
    }
    let cache = std::path::absolute(".local/lista/copia")?;
    let _ = std::fs::remove_dir_all(&cache);
    let mut run = Run {
        ids: sites.iter().map(|site| site.id.clone()).collect(),
        screen: Screen::open(&sites, true, Some(cache))?,
        sites,
        cuts,
        tape,
    };
    println!("conectados en {:.0?}", run.screen.online()?);
    run.check("quietos")?;

    let (a, b) = (&run.sites[0], &run.sites[1]);
    let screen = &run.screen;
    let works = a.launch(
        "Trabaja",
        "di empiezo\nespera 9000\ndi listo",
        "full-access",
    )?;
    let fails = a.launch("Falla", "error se rompió", "full-access")?;
    let asks = b.launch(
        "Pide permiso",
        "permiso rm viejo.txt\ndi gracias",
        "approval-required",
    )?;
    let quick = b.launch("Corto", "di hola", "full-access")?;
    screen.wait_row(&works, "trabaja", |row| row.section == Section::Working)?;
    screen.wait_row(&asks, "pide permiso", |row| row.status == Status::Approval)?;
    screen.wait_row(&fails, "falló", |row| row.status == Status::Failed)?;
    screen.wait_row(&quick, "terminó", |row| {
        row.section == Section::Active && row.status == Status::Ready
    })?;
    run.check("uno trabaja, uno falla y uno pide permiso")?;
    screen.wait_row(&works, "terminó", |row| row.section == Section::Active)?;
    run.check("terminó el que trabajaba")?;

    let (ours, theirs) = (&made[0], &made[1]);
    let group = json!({ "group": { "id": "lanzamiento", "name": "Lanzamiento" } });
    a.act(&ours[0], "thread.pin", json!({ "orderKey": "a1" }))?;
    a.act(&ours[1], "thread.pin", json!({ "orderKey": "a0" }))?;
    b.act(&theirs[0], "thread.pin", json!({}))?;
    a.act(&ours[2], "thread.group.set", group.clone())?;
    a.act(&fails, "thread.group.set", group)?;
    a.act(&ours[3], "thread.settle", json!({}))?;
    b.act(
        &theirs[1],
        "thread.active.reorder",
        json!({ "orderKey": "0a" }),
    )?;
    b.act(
        &theirs[2],
        "thread.snooze",
        json!({ "snoozedUntil": time::iso(now() + 3_600_000) }),
    )?;
    a.act(
        &ours[4],
        "thread.snooze",
        json!({ "snoozedUntil": time::iso(now() + 6_000) }),
    )?;
    b.act(
        &quick,
        "thread.visit",
        json!({ "visitedAt": time::iso(now()) }),
    )?;
    b.act(&theirs[3], "thread.issue.link", json!({
        "tracker": "github", "host": "github.com", "scope": "acme/web", "key": "7", "projectId": b.project,
        "url": "https://github.com/acme/web/issues/7", "displayKey": "#7", "title": "Problema", "source": "manual",
    }))?;
    screen.wait_row(&ours[4], "en pausa", |row| row.section == Section::Snoozed)?;
    run.check("fijados, grupo, pausa y orden")?;
    let woke = screen.wait_row(&ours[4], "volvió solo", |row| {
        row.section == Section::Active
    })?;
    let late = now()
        - screen
            .row(&ours[4])
            .and_then(|r| r.snoozed_until)
            .unwrap_or(0);
    println!("  volvió solo de la pausa después de {woke:.1?}, {late} ms tarde");
    run.check("volvió de la pausa")?;

    // La red: cortar, y cambiar cosas mientras la app no puede verlas.
    a.proxy.down(true);
    screen.wait("sin conexión", |s| {
        s.environments[0].link == Connection::Reconnecting
    })?;
    a.act(&ours[1], "thread.unpin", json!({}))?;
    a.act(&ours[5], "thread.archive", json!({}))?;
    let hidden = a.launch("Con la red cortada", "di hola", "full-access")?;
    b.act(&theirs[4], "thread.pin", json!({}))?;
    let other = screen.wait_row(&theirs[4], "el otro sigue", |r| {
        r.section == Section::Pinned
    })?;
    let held = screen
        .sidebar()
        .shelves
        .iter()
        .map(|shelf| shelf.rows.len())
        .sum::<usize>();
    println!(
        "  con un servidor cortado, el otro se actualiza en {other:.0?}; {held} filas a la vista"
    );
    if screen.row(&hidden).is_some() || screen.row(&ours[1]).is_none() {
        return Err("con la red cortada se vio algo que no debía, o faltan filas".into());
    }
    a.proxy.down(false);
    println!("  volvió en {:.1?}", screen.online()?);
    run.check("después de un corte")?;

    b.proxy.freeze();
    b.act(&theirs[0], "thread.unpin", json!({}))?;
    b.act(&theirs[5], "thread.delete", json!({}))?;
    let back = screen.wait_row(&theirs[0], "la red congelada", |r| {
        r.section == Section::Active
    })?;
    println!("  red congelada: al día en {back:.1?}");
    run.check("después de congelarse la red")?;

    // Settled, de a páginas. Se muestran 10 y hay 25 cargadas por servidor.
    let mut shown = 10;
    for turn in 1..=3 {
        run.screen.shells.more_settled();
        shown += 25;
        let mut ops = vec![json!({ "do": "more" })];
        while run.screen.shells.sidebar(now()).shelves[4].rows.len() < shown {
            let mut any = false;
            for site in &mut run.sites {
                if let Some((op, _)) = site.page()? {
                    ops.push(op);
                    any = true;
                }
            }
            if !any {
                break;
            }
            let _ = run.screen.wait("la página", |s| {
                s.shelves[4].rows.len() >= shown || s.shelves[4].more == 0
            });
        }
        run.tape.lock().unwrap().push(ops);
        run.check(&format!("más Settled, {turn}"))?;
    }
    run.sites[0].act(&made[0][20], "thread.unsettle", json!({ "reason": "user" }))?;
    run.sites[1].act(&made[1][69], "thread.delete", json!({}))?;
    run.check("vuelve uno guardado y se borra otro")?;

    let steps = std::mem::take(&mut run.tape.lock().unwrap().steps);
    let count = steps.len();
    let tape = json!({
        "name": "en vivo", "servers": run.ids, "working": true, "steps": steps,
    });
    std::fs::write(".local/cinta.json", site::clean(&tape.to_string())?)?;
    println!("{count} pasos en .local/cinta.json");
    Ok(())
}

/// Lo que ve una app recién abierta, sin copia.
fn fresh(sites: &[Site]) -> Outcome<Value> {
    let screen = Screen::open(sites, false, None)?;
    screen.online()?;
    std::thread::sleep(Duration::from_millis(2_500));
    let ids: Vec<_> = sites.iter().map(|site| site.id.clone()).collect();
    Ok(json!(shown(&screen.sidebar(), &ids)))
}

fn restart() -> Outcome {
    let mut sites = PORTS
        .iter()
        .enumerate()
        .map(|(at, port)| Site::new(at, *port))
        .collect::<Outcome<Vec<_>>>()?;
    let ids: Vec<_> = sites.iter().map(|site| site.id.clone()).collect();
    let screen = Screen::open(&sites, true, None)?;
    screen.online()?;
    let long = sites[1].launch(
        "Reinicio",
        "di empiezo\nespera 30000\ndi listo",
        "full-access",
    )?;
    screen.wait_row(&long, "trabaja", |row| row.section == Section::Working)?;
    let rows = |s: &Sidebar| {
        s.shelves
            .iter()
            .map(|shelf| shelf.rows.len())
            .sum::<usize>()
    };
    let before = rows(&screen.sidebar());

    sites[1].stop()?;
    screen.wait("caído", |s| {
        s.environments[1].link == Connection::Reconnecting
    })?;
    screen.wait_row(&long, "sin conexión", |row| {
        row.status == Status::Reconnecting
    })?;
    println!(
        "caído: {} filas de {before} siguen a la vista",
        rows(&screen.sidebar())
    );
    let thread = sites[0].launch("Con el otro caído", "di hola", "full-access")?;
    let seen = screen.wait("el otro sigue", |s| {
        s.environments[0].link == Connection::Online && screen.row(&thread).is_some()
    })?;
    println!("el otro servidor muestra un hilo nuevo en {seen:.0?}");

    sites[1].start()?;
    println!("de vuelta al día en {:.1?}", screen.online()?);
    sites[1] = Site::new(1, PORTS[1])?;
    std::thread::sleep(Duration::from_secs(3));
    let ours = json!(shown(&screen.sidebar(), &ids));
    let theirs = fresh(&sites)?;
    let row = screen.row(&long).ok_or("falta el hilo")?;
    println!(
        "el hilo cortado quedó en {:?}, {:?}",
        row.section, row.status
    );
    if ours != theirs {
        std::fs::write(".local/reinicio.json", json!([ours, theirs]).to_string())?;
        return Err("después del reinicio no es igual a una app recién abierta".into());
    }
    println!("igual a una app recién abierta");
    Ok(())
}

fn copy() -> Outcome {
    let sites = PORTS
        .iter()
        .enumerate()
        .map(|(at, port)| Site::new(at, *port))
        .collect::<Outcome<Vec<_>>>()?;
    let ids: Vec<_> = sites.iter().map(|site| site.id.clone()).collect();
    let cache = std::path::absolute(".local/lista/copia-2")?;
    let _ = std::fs::remove_dir_all(&cache);
    let screen = Screen::open(&sites, true, Some(cache.clone()))?;
    screen.online()?;
    std::thread::sleep(Duration::from_millis(2_500));
    let before = json!(shown(&screen.sidebar(), &ids));
    drop(screen);
    for file in std::fs::read_dir(cache.join("shells"))? {
        let path = file?.path();
        let mode = std::os::unix::fs::PermissionsExt::mode(&path.metadata()?.permissions());
        let text = std::fs::read_to_string(&path)?;
        let leaks = sites.iter().any(|site| text.contains(site.session.token()));
        println!(
            "copia de {} KB, permisos {:o}, con token: {leaks}",
            text.len() / 1024,
            mode & 0o777
        );
        if leaks || mode & 0o777 != 0o600 {
            return Err("la copia no es segura".into());
        }
    }
    sites.iter().for_each(|site| site.proxy.down(true));
    let since = Instant::now();
    let screen = Screen::open(&sites, true, Some(cache.clone()))?;
    let sidebar = screen.sidebar();
    println!(
        "sin red, primera lista en {:.1?}: {:?}",
        since.elapsed(),
        sidebar.environments[0].link
    );
    if json!(shown(&sidebar, &ids)) != before {
        return Err("la copia no muestra lo mismo".into());
    }
    sites.iter().for_each(|site| site.proxy.down(false));
    println!("con red, al día en {:.1?}", screen.online()?);
    std::thread::sleep(Duration::from_millis(500));
    if json!(shown(&screen.sidebar(), &ids)) != before {
        return Err("al reconectar cambió algo".into());
    }
    Ok(())
}

fn settings() -> Outcome {
    let sites = vec![Site::new(0, PORTS[0])?];
    let screen = Screen::open(&sites, true, None)?;
    screen.online()?;
    let set = |patch: Value| -> Outcome {
        let input = json!({ "patch": patch });
        sites[0].client.call("server.updateSettings", &input)?;
        Ok(())
    };
    let thread = new_id();
    sites[0].create(&thread, "Con grupo y etiqueta")?;
    let group = json!({ "group": { "id": "ajustes", "name": "Ajustes" } });
    sites[0].act(&thread, "thread.group.set", group)?;
    sites[0].act(
        &thread,
        "thread.tag.set",
        json!({ "tag": "oculto", "tagged": true }),
    )?;
    screen.wait_row(&thread, "con grupo", |row| row.group.is_some())?;
    set(json!({ "threadGroupsEnabled": false }))?;
    let off = screen.wait_row(&thread, "sin grupos", |row| row.group.is_none())?;
    set(json!({ "hideTaggedThreads": true, "hiddenThreadTags": ["oculto"] }))?;
    let hidden = screen.wait("escondido", |_| screen.row(&thread).is_none())?;
    set(json!({ "hideTaggedThreads": false, "threadGroupsEnabled": true }))?;
    let back = screen.wait_row(&thread, "de vuelta", |row| row.group.is_some())?;
    println!(
        "grupos apagados en {off:.0?}, etiqueta escondida en {hidden:.0?}, de vuelta en {back:.0?}"
    );
    sites[0].act(&thread, "thread.delete", json!({}))
}

fn main() -> Outcome {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["live"] => live(),
        ["restart"] => restart(),
        ["copy"] => copy(),
        ["settings"] => settings(),
        ["bench"] => bench::run(),
        _ => Err("ver la ayuda al principio de probes/t4-list/src/main.rs".into()),
    }
}
