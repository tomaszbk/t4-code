//! Una barra lateral inventada, para probar el dibujo con casos que un servidor de prueba no da.

use std::sync::Arc;

use t3_state::sidebar::{
    Can, Connection, Environment, Link, Row, Section, Shelf, Sidebar, Status, ThreadKey,
};

const MIN: i64 = 60_000;

fn fila(entorno: &str, n: usize, titulo: &str, seccion: Section, ahora: i64) -> Row {
    Row {
        key: ThreadKey {
            environment: entorno.into(),
            thread: format!("hilo-{n}").into(),
        },
        title: titulo.into(),
        section: seccion,
        status: Status::Ready,
        unread: false,
        woke: false,
        recede: false,
        project_id: "p".into(),
        project: "atlas".into(),
        branch: Some("main".into()),
        worktree: None,
        providers: vec!["claudeAgent".into()],
        model: Some("claude-haiku-4-5".into()),
        at: Some(ahora - n as i64 * 7 * MIN),
        working_since: None,
        snoozed_until: None,
        unsettled_at: None,
        pinned: seccion == Section::Pinned,
        can: Can {
            snooze: true,
            archive: true,
            unread: true,
        },
        group: None,
        group_name: None,
        pull_requests: Vec::new(),
        issues: Vec::new(),
        retitling: false,
        retitled: None,
    }
}

fn enlace(numero: u64, estado: &str, clase: &str) -> Link {
    Link {
        number: numero,
        label: format!("#{numero}"),
        url: format!("https://example.com/atlas/{clase}/{numero}"),
        title: "Un cambio".into(),
        state: estado.into(),
    }
}

/// Un caso de cada cosa que la barra sabe dibujar.
pub fn variada(ahora: i64) -> Sidebar {
    use Section::*;
    let mut n = 0;
    let mut f = |titulo: &str, s: Section, cambiar: &dyn Fn(&mut Row)| {
        n += 1;
        let mut r = fila(
            if n % 4 == 0 { "nube" } else { "local" },
            n,
            titulo,
            s,
            ahora,
        );
        cambiar(&mut r);
        Arc::new(r)
    };
    let fijadas = vec![
        f("Release checklist for the spring version", Pinned, &|r| {
            r.pull_requests = vec![enlace(128, "open", "pull")];
        }),
        f("Notes", Pinned, &|r| r.recede = true),
    ];
    let activas = vec![
        f("Approve the migration", Active, &|r| {
            r.status = Status::Approval
        }),
        f("Which colour should the header use?", Active, &|r| {
            r.status = Status::Input;
            r.project = "Garden Planner".into();
        }),
        f("Sign in to the staging site", Active, &|r| {
            r.status = Status::Action
        }),
        f("A guest asked for a review", Active, &|r| {
            r.status = Status::Request
        }),
        f("Flaky upload test", Active, &|r| {
            r.status = Status::Failed;
            r.project = "relay".into();
            r.issues = vec![enlace(77, "open", "issues")];
        }),
        f(
            "Long research on storage engines and why each of them behaves so differently",
            Active,
            &|r| {
                r.status = Status::Limited;
                r.providers = vec!["codex".into(), "claudeAgent".into()];
            },
        ),
        f("Add dark mode", Active, &|r| {
            r.unread = true;
            r.pull_requests = vec![enlace(131, "merged", "pull"), enlace(132, "draft", "pull")];
        }),
        f("Remind me about the invoice", Active, &|r| r.woke = true),
        f("Sketch the settings page", Active, &|r| {
            r.group = Some("g1".into());
            r.group_name = Some("Settings".into());
            r.providers = vec!["codex".into()];
        }),
        f("Write the settings page", Active, &|r| {
            r.group = Some("g1".into());
            r.group_name = Some("Settings".into());
            r.unread = true;
        }),
        f("Test the settings page", Active, &|r| {
            r.group = Some("g1".into());
            r.group_name = Some("Settings".into());
            r.recede = true;
        }),
        f("Reachable again soon", Active, &|r| {
            r.status = Status::Reconnecting
        }),
        f("On a machine that is off", Active, &|r| {
            r.status = Status::Offline
        }),
        f("Already read", Active, &|r| {
            r.recede = true;
            r.worktree = Some("/tmp/atlas-read".into());
            r.branch = Some("feature/already-read".into());
        }),
    ];
    let trabajando = vec![
        f("Refactor the parser", Working, &|r| {
            r.status = Status::Working;
            r.working_since = Some(ahora - 42_000);
        }),
        f("Prepare the workspace", Working, &|r| {
            r.status = Status::Preparing;
            r.working_since = Some(ahora - 3 * MIN);
        }),
        f("Waiting for the build", Working, &|r| {
            r.status = Status::Waiting
        }),
    ];
    let pausadas = vec![
        f("Check the metrics on Monday", Snoozed, &|r| {
            r.snoozed_until = Some(ahora + 26 * 60 * MIN)
        }),
        f("Some day", Snoozed, &|r| r.snoozed_until = Some(i64::MAX)),
    ];
    let cerradas = (0..12)
        .map(|i| {
            f(&format!("Finished task {}", i + 1), Settled, &|r| {
                if i % 3 == 0 {
                    r.pull_requests = vec![enlace(90 + i, "closed", "pull")];
                }
            })
        })
        .collect();
    armar(
        vec![
            ("local", "Laptop", Connection::Online),
            ("nube", "Cloud box", Connection::Reconnecting),
        ],
        vec![fijadas, activas, trabajando, pausadas, cerradas],
        30,
        Some(ahora + 26 * 60 * MIN),
    )
}

/// `n` hilos repartidos, para medir.
pub fn muchos(n: usize, ahora: i64) -> Sidebar {
    use Section::*;
    let mut secciones = vec![Vec::new(); 5];
    for i in 0..n {
        let s = [Active, Active, Active, Settled, Working][i % 5];
        let mut r = fila(
            "local",
            i + 1,
            &format!("Thread number {i} with a title"),
            s,
            ahora,
        );
        r.project = format!("project {}", i % 23);
        r.unread = i % 7 == 0;
        if s == Working {
            r.status = Status::Working;
            r.working_since = Some(ahora - i as i64 * 1000);
        }
        if i % 11 == 0 {
            r.pull_requests = vec![enlace(i as u64, "open", "pull")];
        }
        secciones[s as usize].push(Arc::new(r));
    }
    armar(
        vec![("local", "Laptop", Connection::Online)],
        secciones,
        0,
        None,
    )
}

fn armar(
    entornos: Vec<(&str, &str, Connection)>,
    secciones: Vec<Vec<Arc<Row>>>,
    mas: usize,
    refresh_at: Option<i64>,
) -> Sidebar {
    use Section::*;
    Sidebar {
        environments: entornos
            .into_iter()
            .map(|(id, name, link)| Environment {
                id: id.into(),
                name: name.into(),
                link,
            })
            .collect(),
        shelves: [Pinned, Active, Working, Snoozed, Settled]
            .into_iter()
            .zip(secciones)
            .map(|(section, rows)| Shelf {
                section,
                rows,
                more: if section == Settled { mas } else { 0 },
            })
            .collect(),
        refresh_at,
    }
}
