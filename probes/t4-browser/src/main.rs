//! Prueba 0D: una pestaña del Chromium que corre el servidor de T3, dibujada con Rune.
//!
//! Necesita `T4_TOKEN_FILE` (un archivo con el token de sesión). `T4_BASE` es el servidor y
//! `T4_URL`, la página.

mod keys;
mod measure;
mod page;
mod proxy;
mod script;
mod view;

use std::path::Path;
use std::sync::mpsc::channel;
use std::time::Duration;

use rune::{App, NativeSurface};
use t3_wire::Session;
use t3_wire::preview::Options;

use measure::Link;
use page::{Msg, Painter, SharedWaker};
use view::Browser;

const HELP: &str = "\
t4-browser ventana                  abre la ventana
t4-browser guion <carpeta>          usa la página sin ventana, revisa y deja capturas
t4-browser medir <qué> [opciones]   qué: tecla, rueda, quieta
    --dibujar        además dibuja con Rune, sin ventana, y mide hasta que la GPU termina
    --demora <ms>    demora en cada sentido, con un proxy propio
    --mbps <n>       tope de ancho de banda del proxy
    --calidad <n>    calidad JPEG (el servidor usa 70)
";

const SIZE: (f32, f32) = (1280.0, 840.0);
const THREAD: &str = "prueba-0d";

fn options(quality: Option<u8>) -> Options {
    Options {
        max_width: 2560,
        max_height: 1600,
        quality,
        interactive: true,
    }
}

fn session(delay: u64, mbps: Option<u64>) -> Session {
    let mut base = std::env::var("T4_BASE").unwrap_or_else(|_| "http://127.0.0.1:3903".to_owned());
    if delay > 0 || mbps.is_some() {
        let target = base.trim_start_matches("http://").to_owned();
        let port = proxy::start(target, Duration::from_millis(delay), mbps).expect("proxy");
        base = format!("http://127.0.0.1:{port}");
    }
    let file = std::env::var("T4_TOKEN_FILE").expect("falta T4_TOKEN_FILE");
    let token = std::fs::read_to_string(file).expect("no se pudo leer T4_TOKEN_FILE");
    Session::new(&base, token.trim().to_owned())
}

fn url() -> String {
    std::env::var("T4_URL").unwrap_or_else(|_| "http://127.0.0.1:3913/".to_owned())
}

/// La ventana conectada a una pestaña nueva.
fn browser() -> App<Browser> {
    let surface = NativeSurface::new();
    let waker = SharedWaker::default();
    let messages = page::open(
        session(0, None),
        THREAD.to_owned(),
        url(),
        options(None),
        Painter::new(Some(surface.clone()), None),
        waker.clone(),
    );
    view::app(SIZE, move || Browser::new(&url(), surface, messages, waker))
}

fn measure(what: String, draw: bool, delay: u64, mbps: Option<u64>, quality: Option<u8>) {
    let link = Link::default();
    let waker = SharedWaker::default();
    let (observer, seen) = measure::frames();
    let surface = draw.then(NativeSurface::new);
    let messages = page::open(
        session(delay, mbps),
        THREAD.to_owned(),
        url(),
        options(quality),
        Painter::new(surface.clone(), Some(Box::new(observer))),
        waker.clone(),
    );
    println!(
        "— {what}, demora {delay} ms por sentido, tope {mbps:?} Mbit/s, dibuja: {draw}, calidad: {quality:?}"
    );
    let Some(surface) = surface else {
        measure::tap(messages, link.clone(), None);
        return measure::run(&what, &link, &seen, None);
    };

    let (done, drawn) = channel();
    surface.set_observer(std::sync::Arc::new(move |timing| {
        if let Some(at) = timing.completed_at {
            let _ = done.send((timing.frame_id, at));
        }
    }));
    let (forward, to_window) = channel::<Msg>();
    let forward_waker = waker.clone();
    measure::tap(
        messages,
        link.clone(),
        Some(Box::new(move |message| {
            let _ = forward.send(message);
            let waker = forward_waker.lock().unwrap().clone();
            if let Some(waker) = waker {
                waker();
            }
        })),
    );
    std::thread::spawn(move || {
        measure::run(&what, &link, &seen, Some(&drawn));
        std::process::exit(0);
    });
    let app = view::app(SIZE, move || {
        Browser::new(&url(), surface, to_window, waker)
    });
    script::draw_forever(app, SIZE);
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let value = |name: &str| {
        let at = args.iter().position(|a| a == name)?;
        args.get(at + 1)?.parse::<u64>().ok()
    };
    match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["ventana"] => browser().run(),
        ["guion", out] => {
            let failed = script::Script::new(browser(), SIZE, Path::new(out)).play();
            std::process::exit(i32::from(failed > 0));
        }
        ["medir", what @ ("tecla" | "rueda" | "quieta"), ..] => measure(
            what.to_owned(),
            args.iter().any(|a| a == "--dibujar"),
            value("--demora").unwrap_or(0),
            value("--mbps"),
            value("--calidad").map(|q| q as u8),
        ),
        _ => print!("{HELP}"),
    }
}
