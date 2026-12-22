//! La copia guardada en disco, para mostrar algo al instante mientras se conecta.
//!
//! Un archivo por servidor (la lista) y uno por hilo abierto. Es una copia: si falta, está rota o la
//! escribió otra versión, se ignora y se pide todo de nuevo. Nunca lleva tokens.
//!
//! El nombre del archivo es un resumen del id, no el id: los que crean los agentes llevan `:` y `%`, y
//! pasan de cien caracteres. El id entero va adentro y se comprueba al leer.

use std::fs::{self, File, OpenOptions};
use std::io::{self, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, SystemTime};

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::shell::state::{Config, State};
use crate::sidebar::ThreadKey;
use crate::thread::{Snapshot, Thread};

/// Sube cuando cambia el formato. Las copias de otra versión no se leen.
const VERSION: u32 = 1;
/// Cuántos hilos se guardan. Al pasarse se borran los que hace más que no se guardan.
pub const MAX_THREADS: usize = 40;
/// Un archivo a medio escribir de hace tanto quedó de un cierre brusco.
const ABANDONED: Duration = Duration::from_secs(60 * 60);

#[derive(Serialize, Deserialize)]
struct Copy<T> {
    version: u32,
    environment: String,
    thread: String,
    data: T,
}

/// FNV-1a: `DefaultHasher` puede cambiar entre versiones de Rust.
fn hash(parts: [&str; 2]) -> u64 {
    let bytes = parts.iter().flat_map(|part| part.bytes().chain([0]));
    bytes.fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

fn path(dir: &Path, environment: &str, thread: &str) -> PathBuf {
    let kind = if thread.is_empty() {
        "shells"
    } else {
        "threads"
    };
    let name = format!("{:016x}.json", hash([environment, thread]));
    dir.join(kind).join(name)
}

fn load<T: DeserializeOwned>(dir: &Path, environment: &str, thread: &str) -> Option<T> {
    let bytes = fs::read(path(dir, environment, thread)).ok()?;
    let copy: Copy<T> = serde_json::from_slice(&bytes).ok()?;
    let ours = copy.version == VERSION && copy.environment == environment && copy.thread == thread;
    ours.then_some(copy.data)
}

/// Escribe al lado y renombra: quien lea ve la copia anterior o la nueva, nunca una a medias.
fn save<T: Serialize>(dir: &Path, environment: &str, thread: &str, data: &T) -> io::Result<()> {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let path = path(dir, environment, thread);
    let folder = path.parent().unwrap_or(dir);
    create_private(folder)?;
    let turn = NEXT.fetch_add(1, Ordering::Relaxed);
    let draft = path.with_extension(format!("{}-{turn}.tmp", std::process::id()));
    let copy = Copy {
        version: VERSION,
        environment: environment.to_string(),
        thread: thread.to_string(),
        data,
    };
    let written = open_private(&draft).and_then(|file| {
        let mut file = BufWriter::new(file);
        serde_json::to_writer(&mut file, &copy)?;
        file.flush()
    });
    let done = written.and_then(|()| fs::rename(&draft, &path));
    if done.is_err() {
        let _ = fs::remove_file(&draft);
    }
    done
}

fn create_private(folder: &Path) -> io::Result<()> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(folder)
}

fn open_private(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(path)
}

/// El hilo como quedó la última vez, para [`Thread::from_saved`].
pub fn load_thread(dir: &Path, key: &ThreadKey) -> Option<Snapshot> {
    load(dir, &key.environment, &key.thread)
}

/// Escribe en el disco: llamarla desde un hilo de fondo, no desde el que dibuja.
pub fn save_thread(dir: &Path, key: &ThreadKey, thread: &Thread) -> io::Result<()> {
    let Some(snapshot) = thread.save() else {
        return Ok(());
    };
    save(dir, &key.environment, &key.thread, &snapshot)?;
    prune(&dir.join("threads"))
}

fn prune(folder: &Path) -> io::Result<()> {
    let mut copies = Vec::new();
    for entry in fs::read_dir(folder)? {
        let path = entry?.path();
        // Otro proceso pudo borrarlo recién.
        let Ok(saved) = fs::metadata(&path).and_then(|meta| meta.modified()) else {
            continue;
        };
        match path.extension().and_then(|extension| extension.to_str()) {
            Some("json") => copies.push((saved, path)),
            Some("tmp") => {
                let age = SystemTime::now().duration_since(saved).unwrap_or_default();
                if age > ABANDONED {
                    let _ = fs::remove_file(path);
                }
            }
            _ => {}
        }
    }
    copies.sort_unstable();
    let extra = copies.len().saturating_sub(MAX_THREADS);
    for (_, path) in copies.into_iter().take(extra) {
        let _ = fs::remove_file(path);
    }
    Ok(())
}

#[derive(Deserialize)]
struct Shell {
    state: State,
    config: Config,
}

pub(crate) fn load_shell(dir: &Path, environment: &str) -> Option<(State, Config)> {
    let copy: Shell = load(dir, environment, "")?;
    Some((copy.state.restored(), copy.config))
}

pub(crate) fn save_shell(
    dir: &Path,
    environment: &str,
    state: &State,
    config: &Config,
) -> io::Result<()> {
    #[derive(Serialize)]
    struct Shell<'a> {
        state: &'a State,
        config: &'a Config,
    }
    save(dir, environment, "", &Shell { state, config })
}
