//! PROVISORIO, hasta que esté `t3_state::cache` (mitad 1A): la última copia de cada hilo, en disco.
//!
//! Tiene las mismas firmas, así que la unión es cambiar el `use`.

use std::fs;
use std::io::{self, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

use t3_state::sidebar::ThreadKey;
use t3_state::{Snapshot, Thread};

fn ruta(dir: &Path, key: &ThreadKey) -> PathBuf {
    // Hay ids con `:` y `%`, y vienen del servidor: codificados no salen de la carpeta ni chocan.
    let nombre = |s: &str| t3_wire::auth::percent_encode(s).replace('.', "%2E");
    dir.join(nombre(&key.environment))
        .join(nombre(&key.thread) + ".json")
}

pub fn load_thread(dir: &Path, key: &ThreadKey) -> Option<Snapshot> {
    serde_json::from_slice(&fs::read(ruta(dir, key)).ok()?).ok()
}

pub fn save_thread(dir: &Path, key: &ThreadKey, thread: &Thread) -> io::Result<()> {
    let Some(copia) = thread.save() else {
        return Ok(());
    };
    let ruta = ruta(dir, key);
    if let Some(carpeta) = ruta.parent() {
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(carpeta)?;
    }
    let nueva = ruta.with_extension(format!("{}.new", std::process::id()));
    let _ = fs::remove_file(&nueva);
    let mut f = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&nueva)?;
    f.write_all(&serde_json::to_vec(&copia)?)?;
    fs::rename(nueva, ruta)
}
