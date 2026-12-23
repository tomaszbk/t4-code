//! La carpeta de datos: qué servidores hay, sus tokens y cómo quedó la ventana.

use std::fs;
use std::io::{self, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use serde::{Deserialize, Serialize};
use t3_wire::Session;

/// Un servidor emparejado. El token no aparece en `Debug`.
#[derive(Clone, Serialize, Deserialize)]
pub struct Servidor {
    /// `environmentId`: no cambia aunque cambie la dirección.
    pub id: String,
    pub nombre: String,
    pub url: String,
    token: String,
    /// Se llega por Eco a la PC con esta clave: la dirección es la del túnel, y cambia.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub eco: Option<String>,
}

impl std::fmt::Debug for Servidor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Servidor")
            .field("id", &self.id)
            .field("url", &self.url)
            .finish_non_exhaustive()
    }
}

impl Servidor {
    pub fn sesion(&self) -> Session {
        self.sesion_en(&self.url)
    }

    pub fn sesion_en(&self, url: &str) -> Session {
        Session::new(url, self.token.clone())
    }
}

pub const INTERFAZ: &str = "interface.json";

/// Lo que se recuerda entre una vez y otra.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Interfaz {
    pub ancho_barra: Option<f32>,
    /// Sin elegir todavía: como T3, solo se ven los fijados y los activos.
    pub plegadas: Option<Vec<String>>,
    /// El último hilo abierto: servidor e id.
    pub hilo: Option<(String, String)>,
    /// Los hilos con el panel de detalles cerrado, como `servidor/hilo`.
    pub detalles_cerrados: Vec<String>,
    /// Con qué se abre una carpeta.
    pub programa: Option<String>,
    /// Los proyectos a los que se limita la lista. Ninguno: todos.
    pub proyectos_a_la_vista: Vec<String>,
    /// El alto del cajón de las terminales, y los hilos que lo tienen abierto, como `servidor/hilo`.
    pub alto_terminal: Option<f32>,
    pub con_terminal: Vec<String>,
    /// Cómo se dejó Usage.
    pub uso: crate::uso::Guardado,
    /// Lo que se eligió en Settings.
    pub ajustes: crate::ajustes::Preferencias,
    /// Qué filas de Devices son del mismo aparato.
    pub aparatos: crate::devices_juntos::Dichos,
    /// Se volvió atrás desde esa versión.
    pub version_omitida: Option<String>,
    /// Ya se le hizo olvidar a macOS el permiso de la pantalla que tenía la firma anterior.
    pub pantalla_repedida: bool,
}

#[derive(Clone)]
pub struct Almacen(PathBuf);

impl Almacen {
    /// `T4_HOME`, o la carpeta de soporte de la aplicación.
    pub fn abrir() -> io::Result<Self> {
        if let Some(v) = std::env::var_os("T4_HOME").filter(|v| !v.is_empty()) {
            return Self::en(PathBuf::from(v));
        }
        #[cfg(target_os = "android")]
        let raiz = rune::android::files_dir().map(|d| d.join("T4"));
        #[cfg(not(target_os = "android"))]
        let raiz = std::env::home_dir().map(|d| d.join("Library/Application Support/T4"));
        Self::en(raiz.ok_or_else(|| io::Error::other("no home folder"))?)
    }

    pub fn en(raiz: PathBuf) -> io::Result<Self> {
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&raiz)?;
        Ok(Self(raiz))
    }

    /// Donde se guardan las copias de la lista y de los hilos.
    pub fn copias(&self) -> PathBuf {
        self.0.join("cache")
    }

    pub fn raiz(&self) -> &Path {
        &self.0
    }

    pub fn servidores(&self) -> io::Result<Vec<Servidor>> {
        leer(&self.0.join("servers.json"))
    }

    /// Lo suma, o reemplaza al que tenga el mismo id.
    pub fn guardar_servidor(&self, nuevo: Servidor) -> io::Result<()> {
        let mut todos = self.servidores()?;
        match todos.iter_mut().find(|s| s.id == nuevo.id) {
            Some(s) => *s = nuevo,
            None => todos.push(nuevo),
        }
        escribir(&self.0.join("servers.json"), &todos)
    }

    pub fn quitar_servidor(&self, id: &str) -> io::Result<()> {
        let mut todos = self.servidores()?;
        todos.retain(|s| s.id != id);
        escribir(&self.0.join("servers.json"), &todos)
    }

    pub fn interfaz(&self) -> Interfaz {
        leer(&self.0.join(INTERFAZ)).unwrap_or_default()
    }
}

pub fn leer<T: Default + for<'a> Deserialize<'a>>(ruta: &Path) -> io::Result<T> {
    match fs::read(ruta) {
        // Sin el detalle de serde: podría citar un pedazo del archivo, que tiene tokens.
        Ok(b) => serde_json::from_slice(&b)
            .map_err(|_| io::Error::other(format!("{} is damaged", ruta.display()))),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(T::default()),
        Err(e) => Err(e),
    }
}

/// Entero o nada, y solo para quien lo escribió.
pub fn escribir(ruta: &Path, valor: &impl Serialize) -> io::Result<()> {
    // Dos guardados a la vez no pueden compartir el archivo intermedio.
    static VEZ: AtomicU32 = AtomicU32::new(0);
    let vez = VEZ.fetch_add(1, Ordering::Relaxed);
    let nuevo = ruta.with_extension(format!("{}.{vez}.new", std::process::id()));
    let _ = fs::remove_file(&nuevo);
    let mut f = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&nuevo)?;
    f.write_all(&serde_json::to_vec_pretty(valor)?)?;
    f.sync_all()?;
    fs::rename(&nuevo, ruta)
}

/// Canjea un código de emparejamiento y guarda la sesión.
pub fn emparejar(a: &Almacen, url: &str, codigo: &str) -> Result<Servidor, t3_wire::Error> {
    emparejar_por(a, url, codigo, None)
}

/// `eco`: la clave de la otra PC, si `url` es un túnel hasta ella.
pub fn emparejar_por(
    a: &Almacen,
    url: &str,
    codigo: &str,
    eco: Option<&str>,
) -> Result<Servidor, t3_wire::Error> {
    let url = url.trim_end_matches('/');
    let entorno = t3_wire::auth::discover(url)?;
    let sesion = Session::pair(url, codigo, "T4")?;
    let servidor = Servidor {
        id: entorno.environment_id,
        nombre: entorno.label,
        url: url.to_owned(),
        token: sesion.token().to_owned(),
        eco: eco.map(str::to_owned),
    };
    a.guardar_servidor(servidor.clone())
        .map_err(|e| t3_wire::Error::Transport(format!("could not save the server: {e}")))?;
    Ok(servidor)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn el_token_queda_privado() {
        let raiz = std::env::temp_dir().join(format!("t4-almacen-{}", t3_wire::new_id()));
        let a = Almacen::en(raiz.clone()).unwrap();
        assert!(a.servidores().unwrap().is_empty());
        let s = Servidor {
            id: "e1".into(),
            nombre: "Uno".into(),
            url: "http://127.0.0.1:1".into(),
            token: "secreto".into(),
            eco: None,
        };
        assert!(!format!("{s:?}").contains("secreto"));
        a.guardar_servidor(s.clone()).unwrap();
        a.guardar_servidor(Servidor {
            nombre: "Otro".into(),
            ..s
        })
        .unwrap();
        let todos = a.servidores().unwrap();
        assert_eq!((todos.len(), todos[0].nombre.as_str()), (1, "Otro"));
        a.quitar_servidor("otro").unwrap();
        assert_eq!(a.servidores().unwrap().len(), 1);
        let modo = |p: PathBuf| fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!(modo(raiz.join("servers.json")), 0o600);
        assert_eq!(modo(raiz.clone()), 0o700);
        fs::write(raiz.join("servers.json"), "{\"token\": \"secreto\"").unwrap();
        let error = a.servidores().unwrap_err().to_string();
        assert!(error.contains("damaged") && !error.contains("secreto"));
        fs::remove_dir_all(raiz).unwrap();
    }
}
