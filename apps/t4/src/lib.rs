//! T4: la interfaz de T3 Code como aplicación nativa.
//!
//!   t4 --window                    abre la ventana; T4.app la abre sin pedirlo
//!   t4 pair <url> <código>         empareja un servidor; con `-` el código se lee de la entrada
//!
//! Sin ventana (compilación debug), de Rune: `--snap F.png`, `--tree F.json`, `--size 1280x820`,
//! `--scale 2`, `--at S`; `--theme dark|light` fija el tema y `--demo` usa una lista inventada.
//! Sin ventana y en cualquier compilación: `--shot F.png` espera a la red y guarda un cuadro, y
//! `--bench` mide.

mod acciones;
mod acciones_ver;
mod actualizar;
#[cfg(test)]
mod actualizar_pruebas;
mod actualizar_ver;
mod adjuntos;
mod adjuntos_ver;
mod ajustes;
#[cfg(test)]
mod ajustes_pruebas;
mod ajustes_servidor;
mod ajustes_servidor_ver;
mod ajustes_ver;
mod almacen;
#[cfg(target_os = "macos")]
mod anotar;
#[cfg(target_os = "macos")]
mod anotar_obra;
#[cfg(all(test, target_os = "macos"))]
mod anotar_pruebas;
#[cfg(target_os = "macos")]
mod anotar_ver;
mod app;
mod archivos;
mod avisos;
mod avisos_ver;
mod barra;
mod barra_acciones;
#[cfg(test)]
mod barra_acciones_pruebas;
mod barra_acciones_ver;
mod barra_acciones_visita;
mod borradores;
mod borradores_ver;
mod borrar;
mod buscar;
mod buscar_ver;
mod cambios;
#[cfg(test)]
mod cambios_pruebas;
mod cambios_ver;
#[cfg(test)]
mod capturas_sitio;
mod carpeta;
#[cfg(test)]
mod carpeta_pruebas;
mod carpeta_ver;
mod chat;
mod citar;
mod citar_hoja;
#[cfg(test)]
mod citar_pruebas;
mod citar_ver;
mod cola;
mod color;
mod compositor;
mod compositor_ver;
mod correr;
mod correr_aca;
#[cfg(test)]
mod correr_pruebas;
mod correr_ver;
mod detalles;
mod detalles_ver;
mod devices;
mod devices_juntos;
#[cfg(test)]
mod devices_pruebas;
mod devices_ver;
mod dictado;
#[cfg(test)]
mod dictado_pruebas;
mod dictado_ver;
mod donde;
mod eco;
#[cfg(test)]
mod eco_pruebas;
mod eco_ver;
mod fichas;
mod filtro;
mod filtro_ver;
mod formato;
mod fotos;
mod git;
mod globos;
/// La usa `apps/t4-android`.
pub mod guardia;
mod hilo;
mod historial;
#[cfg(target_os = "macos")]
mod html_macos;
mod html_vista;
mod iconos;
mod iconos_proyecto;
mod inventada;
mod medios;
mod medir;
mod mensajes;
mod navegador;
mod navegador_cuadros;
mod navegador_enlace;
#[cfg(test)]
mod navegador_pruebas;
mod navegador_red;
mod navegador_teclas;
mod navegador_url;
mod navegador_vista;
mod nombrar;
mod nombrar_ver;
mod nombre_modelo;
mod nuevo;
mod nuevo_ver;
mod obrero;
mod panel;
mod panel_guardado;
mod pedidos;
mod pedidos_ver;
mod precarga;
mod proveedores;
#[cfg(test)]
mod proveedores_pruebas;
mod proveedores_ver;
#[cfg(test)]
#[allow(dead_code)]
#[path = "../../../probes/t4-probe/src/proxy.rs"]
mod proxy;
#[cfg(test)]
mod pruebas;
#[cfg(test)]
mod pruebas_acciones;
#[cfg(test)]
mod pruebas_adjuntos;
#[cfg(test)]
mod pruebas_angosta;
#[cfg(test)]
mod pruebas_buscar;
#[cfg(test)]
mod pruebas_compositor;
#[cfg(test)]
mod pruebas_filtro;
#[cfg(test)]
mod pruebas_nombrar;
#[cfg(test)]
mod pruebas_nuevo;
#[cfg(test)]
mod pruebas_pedidos;
#[cfg(test)]
mod pruebas_terminal;
#[cfg(test)]
mod pruebas_trabajo;
mod ramas;
#[cfg(test)]
mod ramas_pruebas;
mod ramas_ver;
mod reunion;
#[cfg(all(test, target_os = "macos"))]
mod reunion_pruebas;
mod reunion_ver;
mod salir;
mod selector;
mod sesiones;
mod tabla;
mod tema;
mod terminales;
mod terminales_anfitrion;
mod terminales_ver;
mod uso;
#[cfg(test)]
mod uso_pruebas;
mod uso_ver;

/// La versión de la app: la del paquete, o la que se le puso al armarla.
pub const VERSION: &str = match option_env!("T4_VERSION") {
    Some(v) => v,
    None => env!("CARGO_PKG_VERSION"),
};

use std::process::ExitCode;

use rune::AppSpec;

use almacen::Almacen;
use app::App;

/// Si vale la pena nombrar los atajos: en un celular no hay con qué hacerlos.
pub(crate) const TECLAS: bool = !cfg!(target_os = "android");

pub(crate) fn spec() -> AppSpec<App> {
    AppSpec {
        // La letra del sistema, como T3: `font-sans` y `font-mono` de su index.css. Chromium no
        // conoce `ui-monospace` y T3 termina en Menlo.
        fonts: &[],
        families: ("-apple-system, system-ui", "Menlo, ui-monospace"),
        min_size: Some((720.0, 480.0)),
        setup: Some(app::setup),
        poll: Some(app::poll),
        on_key: Some(app::on_key),
        ..AppSpec::new("T4", (1280.0, 820.0), App::vacia, app::ver)
    }
}

/// Abrir la cámara para leer un QR. La pone `apps/t4-android`; en la Mac no hay.
pub static ESCANEAR: std::sync::OnceLock<fn()> = std::sync::OnceLock::new();

/// Darle al sistema el instalador de una versión nueva. También es de `apps/t4-android`.
pub static INSTALAR: std::sync::OnceLock<fn(&std::path::Path)> = std::sync::OnceLock::new();

/// Abrir una vista previa HTML adentro de la app (WebView en Android, WKWebView en macOS).
pub static ABRIR_HTML: std::sync::OnceLock<fn(&str, &str)> = std::sync::OnceLock::new();

/// Función que captura una URL HTML a PNG de forma asíncrona (`seq, url, ancho_pt, alto_pt, escala`).
pub type CapturarHtmlFn = fn(u64, &str, u32, u32, f32);

/// Capturar una URL HTML a PNG de forma asíncrona (`seq, url, ancho_pt, alto_pt, escala`).
/// Cuando termina, el motor nativo llama a [`html_capturado`].
pub static CAPTURAR_HTML: std::sync::OnceLock<CapturarHtmlFn> = std::sync::OnceLock::new();

/// Entrega el PNG capturado de un `html_render` (la llama `apps/t4-android` por JNI o `html_macos`).
pub fn html_capturado(seq: u64, png: Option<Vec<u8>>) {
    html_vista::entregar_captura(seq, png);
}

/// La app lista para correr, con o sin ventana.
pub fn preparar(spec: AppSpec<App>) -> rune::App<App> {
    let app = rune::App::new(spec);
    #[cfg(target_os = "macos")]
    let app = {
        let mango = app.handle();
        app.handle()
            .update(move |s: &mut App, _| s.anotar.mango = Some(mango));
        app.gpu_backend(rune::GpuBackend::Metal)
    };
    // `-webkit-font-smoothing: antialiased`, que T3 pone en todo el texto.
    app.font_smoothing(rune::FontSmoothing::Off)
        .lazy_pua_fonts(&[include_bytes!("../fuentes/lapiz.ttf")])
        .on_ime(terminales::componer)
        .on_open_url(|s, url, tx| s.abrir_invitacion(url, tx))
        .on_quit_request(App::pedir_salir)
        .on_quit(|s: &mut App, _| s.antes_de_salir())
}

fn emparejar(url: &str, codigo: &str) -> Result<(), String> {
    let codigo = match codigo {
        "-" => {
            let mut l = String::new();
            std::io::stdin()
                .read_line(&mut l)
                .map_err(|e| e.to_string())?;
            l
        }
        c => c.to_owned(),
    };
    let a = Almacen::abrir().map_err(|e| e.to_string())?;
    let s = almacen::emparejar(&a, url, codigo.trim()).map_err(|e| e.to_string())?;
    println!("Paired with {} ({})", s.nombre, s.url);
    Ok(())
}

/// Se abrió `T4.app` desde el Finder o el Dock, que no pasan opciones.
fn es_la_app(args: &[String]) -> bool {
    args.is_empty()
        && std::env::current_exe().is_ok_and(|e| {
            e.parent()
                .is_some_and(|d| d.ends_with("T4.app/Contents/MacOS"))
        })
}

/// La de escritorio, con sus opciones de la línea de comandos.
pub fn escritorio() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let hay = |f: &str| args.iter().any(|a| a == f);
    let resultado = match args.first().map(String::as_str) {
        Some("pair") => match &args[1..] {
            [url, codigo] => emparejar(url, codigo),
            _ => Err("usage: t4 pair <url> <code>   (use - to read the code from stdin)".into()),
        },
        Some("--shot") => medir::foto(spec()).map_err(|e| e.to_string()),
        Some("--bench") => medir::correr(spec()).map_err(|e| e.to_string()),
        _ => {
            // Nunca se abre una ventana sin pedirlo. En release Rune no trae las opciones de
            // captura: las ignora y abriría una, así que ahí no se arranca.
            let captura = ["--snap", "--tree", "--script"].iter().any(|f| hay(f));
            if captura && !cfg!(debug_assertions) {
                Err("--snap, --tree and --script need a debug build".into())
            } else if captura == (hay("--window") || es_la_app(&args)) {
                Err(
                    "usage: t4 --window | t4 pair <url> <code> | t4 --snap FILE.png (debug build)"
                        .into(),
                )
            } else {
                abrir();
                Ok(())
            }
        }
    };
    match resultado {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("t4: {e}");
            ExitCode::FAILURE
        }
    }
}

/// La de Android: la abre `apps/t4-android`.
#[cfg(target_os = "android")]
pub fn celular() {
    preparar(spec()).run();
}

fn abrir() {
    let chrome = rune::Chrome {
        full_size_content: true,
        // Miden 14: así quedan en el medio de los 52 del encabezado, como en T3.
        traffic_lights: Some((16.0, 19.0)),
        drag_regions: true,
    };
    preparar(spec()).chrome(chrome).run();
}
