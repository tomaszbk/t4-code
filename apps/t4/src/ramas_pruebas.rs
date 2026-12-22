//! La pestaña de ramas sin ventana, con un repositorio inventado.

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use t3_state::sidebar::{Link, Row};

use crate::app::App;
use crate::git::tests::Inventado;
use crate::inventada;
use crate::medir::Banco;
use crate::panel::Contenido;
use crate::pruebas::{clic, cuadros, hay, nueva};
use crate::ramas::Fila;

fn de<'a>(s: &'a App, titulo: &str) -> &'a Row {
    let mut todas = s.barra.lado.shelves.iter().flat_map(|e| &e.rows);
    todas.find(|r| r.title == titulo).unwrap()
}

/// La app con el hilo «Notes» abierto en `carpeta`, y otros hilos en estas ramas.
fn abierta(carpeta: &Path, ramas: &[(&str, &str, Option<&str>)]) -> Banco {
    let mut rt = nueva(|s| {
        let mut lado = inventada::variada(s.ahora_ms());
        let notas = |r: &Row| r.title == "Notes";
        let filas = || lado.shelves.iter().flat_map(|e| &e.rows);
        let base = filas().find(|r| notas(r)).unwrap().clone();
        for r in lado.shelves.iter_mut().flat_map(|e| &mut e.rows) {
            if let Some((_, rama, pr)) = ramas.iter().find(|x| x.0 == r.title) {
                let r = Arc::make_mut(r);
                r.key.environment = base.key.environment.clone();
                r.project_id = base.project_id.clone();
                r.branch = Some((*rama).into());
                r.pull_requests = Vec::from_iter(pr.map(|estado| Link {
                    number: 7,
                    label: "#7".into(),
                    url: "https://example.com/7".into(),
                    title: "Un cambio".into(),
                    state: estado.into(),
                }));
            }
        }
        s.congelar(Arc::new(lado));
        s.poner_activo(base.key.clone());
        s.hilos[0].carpeta = carpeta.to_str().unwrap().into();
    });
    cuadros(&mut rt, 3);
    rt
}

fn hasta(rt: &mut Banco, que: &str, listo: impl Fn(&App) -> bool) {
    let inicio = Instant::now();
    while !listo(rt.state()) {
        assert!(
            inicio.elapsed() < Duration::from_secs(10),
            "no llegó: {que}"
        );
        rt.update(|_, tx| tx.request_poll());
        cuadros(rt, 1);
        std::thread::sleep(Duration::from_millis(5));
    }
    cuadros(rt, 3);
}

fn leidas(rt: &mut Banco) {
    hasta(rt, "las ramas", |s| !s.ramas.filas.is_empty());
}

fn sin_unir(rt: &Banco) -> Vec<(String, Option<String>)> {
    let filas = rt.state().ramas.filas.iter();
    filas
        .filter_map(|f| match f {
            Fila::Rama(r, h, _) => Some((r.nombre.clone(), h.as_ref().map(|h| h.title.clone()))),
            _ => None,
        })
        .collect()
}

fn titulo(rt: &Banco) -> String {
    match &rt.state().ramas.filas[0] {
        Fila::Titulo(t) => t.clone(),
        _ => panic!("falta el título"),
    }
}

#[test]
fn se_abre_del_menu_y_muestra_lo_que_falta_unir() {
    let r = Inventado::con_ramas();
    let mut rt = abierta(&r.0, &[("Already read", "abierta", Some("open"))]);
    rt.update(|s, tx| s.abrir_panel(true, tx));
    cuadros(&mut rt, 3);
    clic(&mut rt, "abrir-ramas");
    leidas(&mut rt);
    assert_eq!(titulo(&rt), "Not merged into main · 1");
    assert_eq!(
        sin_unir(&rt),
        [("abierta".into(), Some("Already read".into()))]
    );
    assert!(hay(&rt, "rama-abierta") && hay(&rt, "rama-pr-abierta"));

    // Una rama nueva aparece sola.
    r.git(&["checkout", "-q", "-b", "nueva"]);
    r.commit(9, "nueva 1");
    rt.update(|s, _| s.ramas.proximo = 0.0);
    hasta(&mut rt, "la rama nueva", |s| {
        s.ramas
            .repo
            .as_ref()
            .unwrap()
            .ramas
            .iter()
            .any(|r| r.nombre == "nueva")
    });
    assert_eq!(titulo(&rt), "Not merged into main · 2");

    clic(&mut rt, "rama-hilo-abierta");
    let activo = rt.state().activo.clone();
    assert_eq!(activo.as_ref(), Some(&de(rt.state(), "Already read").key));
    assert_eq!(
        rt.state().a_la_vista(),
        Some(Contenido::Ramas),
        "sigue a la vista"
    );
}

#[test]
fn un_pr_unido_no_cuenta_como_abierta() {
    let r = Inventado::con_ramas();
    let mut rt = abierta(&r.0, &[("Already read", "abierta", Some("merged"))]);
    rt.update(|s, tx| s.abrir_ramas(tx));
    leidas(&mut rt);
    assert_eq!(titulo(&rt), "Everything is merged into main");
    assert_eq!(sin_unir(&rt).len(), 1, "pero se sigue viendo");
}

#[test]
fn tocar_una_rama_muestra_su_commit() {
    let r = Inventado::con_ramas();
    for n in 10..60 {
        r.commit(n, "relleno");
    }
    let mut rt = abierta(&r.0, &[]);
    rt.update(|s, tx| s.abrir_ramas(tx));
    leidas(&mut rt);
    let punta = rt.state().ramas.repo.as_ref().unwrap();
    let punta = punta.ramas.iter().find(|r| r.nombre == "abierta").unwrap();
    let fila = format!("commit-{}", punta.punta);
    let lejos = rt.runtime().find(&fila).is_none_or(|p| p.1 > 820.0);
    assert!(lejos, "empieza abajo, fuera de la vista");
    clic(&mut rt, "rama-abierta");
    hasta(&mut rt, "los archivos", |s| s.ramas.cambios.is_some());
    cuadros(&mut rt, 60);
    let (_, y) = rt.runtime().find(&fila).expect("el commit está dibujado");
    assert!((52.0..820.0).contains(&y), "y a la vista: {y}");
    assert!(hay(&rt, "commit-elegido"));
    clic(&mut rt, "cerrar-commit");
    assert!(!hay(&rt, "commit-elegido"));
}

#[test]
fn sin_repositorio_lo_dice() {
    let r = Inventado::nuevo();
    std::fs::remove_dir_all(r.0.join(".git")).unwrap();
    let mut rt = abierta(&r.0, &[]);
    rt.update(|s, tx| s.abrir_ramas(tx));
    hasta(&mut rt, "la falla", |s| s.ramas.falla.is_some());
    assert!(hay(&rt, "ramas-aviso"));
}

/// `T4_CAPTURAS=carpeta T4_REPO=carpeta`: un repositorio de verdad, en claro y en oscuro.
#[test]
#[ignore = "guarda capturas"]
fn capturas_de_ramas() {
    use crate::devices_pruebas::guardar_foto;
    let repo = std::env::var("T4_REPO").expect("falta T4_REPO");
    let hilos: Vec<_> = std::env::var("T4_RAMAS")
        .unwrap_or_default()
        .split(',')
        .map(String::from)
        .collect();
    let dato = |n: usize| hilos.get(n).map_or("-", |s| s);
    let mut rt = abierta(
        Path::new(&repo),
        &[
            ("Add dark mode", dato(0), Some("open")),
            ("Flaky upload test", dato(1), None),
            ("Already read", dato(2), Some("merged")),
        ],
    );
    rt.update(|s, tx| s.abrir_ramas(tx));
    leidas(&mut rt);
    guardar_foto(&mut rt, "ramas");
    let commit = |f: &Fila| match f {
        Fila::Commit(n, id) if *n == 4 => Some(id.clone()),
        _ => None,
    };
    let id = rt.state().ramas.filas.iter().find_map(commit).unwrap();
    rt.update(|s, _| s.elegir_commit(&id));
    hasta(&mut rt, "los archivos", |s| s.ramas.cambios.is_some());
    guardar_foto(&mut rt, "ramas-commit");
}

/// `T4_REPO=carpeta`: cuánto se tarda en leer y en repasar un repositorio de verdad.
#[test]
#[ignore = "mide"]
fn cuanto_tarda() {
    use crate::git::{TANDA, leer};
    let repo = std::env::var("T4_REPO").expect("falta T4_REPO");
    let medir = |antes: Option<&_>, n: usize| {
        let inicio = Instant::now();
        let r = leer(Path::new(&repo), n, antes).unwrap();
        (r, inicio.elapsed())
    };
    let (r, primera) = medir(None, TANDA);
    let r = r.unwrap();
    let (_, repaso) = medir(Some(&r), TANDA);
    let (todo, larga) = medir(None, 5_000);
    let todo = todo.unwrap();
    eprintln!(
        "{} ramas, primera {primera:?}, repaso {repaso:?}, {} commits en {larga:?}, {} líneas",
        r.ramas.len(),
        todo.commits.len(),
        todo.columnas
    );
}
