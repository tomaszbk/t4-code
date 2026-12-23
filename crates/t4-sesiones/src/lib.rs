//! Copia las sesiones iniciadas de un navegador de esta Mac al Chromium que usa T4.
//!
//! Ese Chromium es el del servidor de T3, que no tiene cómo recibir cookies: se carga la carpeta de
//! un perfil que es solo de T4 mientras nadie la usa, con el mismo programa que después la abre.
//!
//! Los navegadores, sus carpetas y el formato salen de `apps/desktop/src/preview/BrowserImport` de T3
//! Code (MIT). Es una copia de ese momento: lo que cambie después en el otro navegador no llega.

mod leer;
mod llenar;

use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

use serde_json::Value;

pub use leer::{Cookies, leer};
pub use llenar::llenar;

/// La clave que usa Chromium con `--use-mock-keychain`, como lo abre T3.
pub const CLAVE_DE_T3: &str = "mock_password";

/// Un perfil de un navegador del que se puede copiar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Origen {
    pub navegador: &'static str,
    /// Cómo le puso la persona al perfil.
    pub perfil: String,
    /// La carpeta del perfil.
    pub carpeta: PathBuf,
    llavero: (&'static str, &'static str),
}

/// Nombre, carpeta en `Application Support`, y servicio y cuenta en el Llavero.
const NAVEGADORES: [(&str, &str, &str, &str); 8] = [
    ("Chrome", "Google/Chrome", "Chrome Safe Storage", "Chrome"),
    ("Arc", "Arc/User Data", "Arc Safe Storage", "Arc"),
    (
        "Brave",
        "BraveSoftware/Brave-Browser",
        "Brave Safe Storage",
        "Brave",
    ),
    (
        "Microsoft Edge",
        "Microsoft Edge",
        "Microsoft Edge Safe Storage",
        "Microsoft Edge",
    ),
    ("Vivaldi", "Vivaldi", "Vivaldi Safe Storage", "Vivaldi"),
    (
        "Opera",
        "com.operasoftware.Opera",
        "Opera Safe Storage",
        "Opera",
    ),
    ("Helium", "net.imput.helium", "Helium Storage Key", "Helium"),
    ("Chromium", "Chromium", "Chromium Safe Storage", "Chromium"),
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Falla {
    /// La persona no dejó usar el Llavero.
    SinPermiso,
    /// El navegador nunca guardó su clave en el Llavero.
    SinClave,
    /// Las cookies no se pudieron leer.
    Lectura(String),
    /// Ninguna cookie sirvió.
    Nada,
    /// El Chromium de T3 no está o no arrancó.
    Chromium(String),
}

impl fmt::Display for Falla {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Falla::SinPermiso => f.write_str("macOS did not give access to the browser's key"),
            Falla::SinClave => f.write_str("The browser's key is not in the Keychain"),
            Falla::Lectura(e) => write!(f, "Could not read the browser's cookies: {e}"),
            Falla::Nada => f.write_str("That browser has no sign-ins to copy"),
            Falla::Chromium(e) => write!(f, "T3's browser could not take the sign-ins: {e}"),
        }
    }
}

/// Dónde guarda las cookies un perfil. Chromium las mudó a `Network` y dejó atrás el archivo viejo.
fn base(perfil: &Path) -> Option<PathBuf> {
    ["Network/Cookies", "Cookies"]
        .into_iter()
        .map(|c| perfil.join(c))
        .find(|c| c.is_file())
}

/// Los perfiles que hay en esta Mac. `soporte` es `~/Library/Application Support`.
pub fn origenes(soporte: &Path) -> Vec<Origen> {
    let mut todos = Vec::new();
    for (navegador, carpeta, servicio, cuenta) in NAVEGADORES {
        let raiz = soporte.join(carpeta);
        let estado: Value = fs::read(raiz.join("Local State"))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        let nombres = &estado["profile"]["info_cache"];
        let mut perfiles: Vec<(String, PathBuf)> = fs::read_dir(&raiz)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| (e.file_name().to_string_lossy().into_owned(), e.path()))
            .filter(|(n, _)| n == "Default" || n.starts_with("Profile ") || nombres[n].is_object())
            .collect();
        // Opera usa la carpeta de arriba como si fuera el perfil.
        perfiles.push(("Default".into(), raiz.clone()));
        perfiles.retain(|(_, c)| base(c).is_some());
        perfiles.sort();
        for (n, carpeta) in perfiles {
            let nombre = nombres[&n]["name"].as_str().filter(|x| !x.is_empty());
            todos.push(Origen {
                navegador,
                perfil: nombre.unwrap_or(&n).to_owned(),
                carpeta,
                llavero: (servicio, cuenta),
            });
        }
    }
    todos
}

/// Le pide al Llavero la clave con la que ese navegador guarda sus cookies. macOS le pregunta a la
/// persona, así que puede tardar.
#[cfg(target_os = "macos")]
pub fn clave(o: &Origen) -> Result<Vec<u8>, Falla> {
    use security_framework::passwords::get_generic_password;
    const NO_ESTA: i32 = -25300;
    get_generic_password(o.llavero.0, o.llavero.1).map_err(|e| match e.code() {
        NO_ESTA => Falla::SinClave,
        _ => Falla::SinPermiso,
    })
}

#[cfg(not(target_os = "macos"))]
pub fn clave(_: &Origen) -> Result<Vec<u8>, Falla> {
    Err(Falla::SinClave)
}

/// El Chromium más nuevo que bajó T3. `casa` es la carpeta de T3, que suele ser `~/.t3`.
pub fn chromium(casa: &Path) -> Option<PathBuf> {
    let version = |p: &Path| -> Vec<u32> {
        let n = p.file_name().unwrap_or_default().to_string_lossy();
        n.split('.').map(|x| x.parse().unwrap_or(0)).collect()
    };
    let hijos = |p: PathBuf| fs::read_dir(p).into_iter().flatten().flatten();
    hijos(casa.join("tools/chrome-headless-shell"))
        .flat_map(|plataforma| hijos(plataforma.path()))
        .map(|v| v.path())
        .filter(|v| v.join("chrome-headless-shell").is_file())
        .max_by_key(|v| version(v))
        .map(|v| v.join("chrome-headless-shell"))
}

/// Las cookies que ya tenía el perfil de T4, para no perder dónde se entró a mano.
pub fn las_de_antes(perfil: &Path) -> Cookies {
    leer(&perfil.join("Default"), CLAVE_DE_T3.as_bytes()).unwrap_or_default()
}

#[cfg(test)]
mod pruebas;
