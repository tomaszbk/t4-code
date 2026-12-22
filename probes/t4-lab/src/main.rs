//! Prueba 0B: un hilo de T3 dibujado con session-view de OpenCode, sin tocar OpenCode.
//!
//!   t4-lab --hilo ARCHIVO.json            una proyección guardada
//!   t4-lab --vivo ID_DEL_HILO             en vivo (T4_BASE, token en .local/token-<puerto>)
//!
//! Hay que decir cómo mirarlo: `--ventana`, `--snap`/`--tree` o `--medir`.
//!
//! `--medir` (en release) mide apertura, desplazamiento y memoria de `--hilo`; `--medir-vivo` mira
//! `--vivo` durante `--segundos N`. Ninguno abre una ventana.
//!
//! Opciones: `--tipo T` (solo el turno cuyo pedido dice T), `--detalle
//! everything|detailed|compact|quiet|text-only`, `--idioma es`, `--theme dark|light`, `--zoom Z`,
//! `--abrir` (en vivo, abre todas las filas y pide su detalle).
//! Sin ventana (compilación debug), de Rune: `--snap F.png`, `--tree F.json`, `--size 900x700`, `--scale 2`, `--at S`.

mod fuente;
mod host;
mod medir;

use host::{Host, flag};
use rune::{App, AppSpec};

fn main() {
    let spec = AppSpec {
        fonts: rune_theme_opencode::FONTS,
        families: ("Inter", "OpenMono"),
        setup: Some(host::setup),
        poll: Some(host::poll),
        on_key: Some(host::on_key),
        ..AppSpec::new("T4 lab", (980.0, 820.0), Host::desde_argumentos, host::view)
    };
    if flag("--medir") || flag("--medir-vivo") {
        if let Err(e) = medir::correr(spec) {
            eprintln!("t4-lab: {e}");
            std::process::exit(1);
        }
        return;
    }
    // Sin pedirlo a propósito no se abre ninguna ventana. Además, en release Rune no trae las
    // opciones de captura (feature `tooling`) y abriría una sin avisar.
    let captura = ["--snap", "--tree", "--script"].iter().any(|f| flag(f));
    if !flag("--ventana") && !(captura && cfg!(debug_assertions)) {
        eprintln!(
            "t4-lab: usá --snap o --tree (compilación debug), --medir, --medir-vivo, o --ventana"
        );
        std::process::exit(2);
    }
    App::new(spec).gpu_backend(rune::GpuBackend::Metal).run();
}
