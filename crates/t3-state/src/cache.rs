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
pub const MAX_THREADS: usize = 80;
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

/// Cuándo se guardó la copia de un hilo, si hay.
pub fn saved_at(dir: &Path, key: &ThreadKey) -> Option<SystemTime> {
    let copy = path(dir, &key.environment, &key.thread);
    fs::metadata(copy).and_then(|meta| meta.modified()).ok()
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::thread::Options;

    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Folder {
            let id = std::process::id();
            let folder = std::env::temp_dir().join(format!("t4-cache-{name}-{id}"));
            let _ = fs::remove_dir_all(&folder);
            Folder(folder)
        }

        fn files(&self, kind: &str) -> Vec<PathBuf> {
            let files = fs::read_dir(self.0.join(kind)).unwrap();
            files.map(|file| file.unwrap().path()).collect()
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn thread() -> Thread {
        let mut thread = Thread::new("t", Options::default());
        thread.begin();
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/threads");
        let tape = fs::read_to_string(folder.join("pregunta.jsonl")).unwrap();
        let entries = tape
            .lines()
            .map(|line| t3_wire::json::parse::<serde_json::Value>(line).unwrap());
        let mut bodies = entries.filter_map(|entry| Some(entry.get("snapshot")?.to_string()));
        thread.snapshot(&bodies.next().unwrap());
        thread
    }

    fn key(thread: &str) -> ThreadKey {
        ThreadKey {
            environment: "servidor".into(),
            thread: thread.into(),
        }
    }

    #[test]
    fn guarda_y_vuelve_a_leer() {
        let folder = Folder::new("ida");
        // Como los que crean los agentes, y de los más largos.
        let long = key(&format!(
            "thread:delegated-task:command%3A{}",
            "mcp%3A".repeat(20)
        ));
        assert!(load_thread(&folder.0, &long).is_none());
        let thread = thread();
        save_thread(&folder.0, &long, &thread).unwrap();
        save_thread(&folder.0, &long, &thread).unwrap();
        let copy = load_thread(&folder.0, &long).unwrap();
        assert_eq!(copy.snapshot_sequence, thread.sequence());
        assert!(load_thread(&folder.0, &key("otro")).is_none());
        let files = folder.files("threads");
        assert_eq!(files.len(), 1, "{files:?}");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = |path: &Path| path.metadata().unwrap().permissions().mode() & 0o777;
            assert_eq!(mode(&files[0]), 0o600);
            assert_eq!(mode(&folder.0.join("threads")), 0o700);
        }
    }

    #[test]
    fn una_copia_rota_o_vieja_no_se_usa() {
        let folder = Folder::new("rota");
        let key = key("t");
        save_thread(&folder.0, &key, &thread()).unwrap();
        let file = folder.files("threads").remove(0);
        let good = fs::read_to_string(&file).unwrap();
        for bad in [
            String::new(),
            good[..good.len() / 2].to_string(),
            good.replacen("\"version\":1", "\"version\":0", 1),
            // Otro hilo con el mismo resumen.
            good.replacen("\"thread\":\"t\"", "\"thread\":\"u\"", 1),
        ] {
            assert_ne!(bad, good);
            fs::write(&file, bad).unwrap();
            assert!(load_thread(&folder.0, &key).is_none());
        }
        fs::write(&file, &good).unwrap();
        assert!(load_thread(&folder.0, &key).is_some());
    }

    #[test]
    fn no_guarda_hilos_sin_limite() {
        let folder = Folder::new("limite");
        let thread = thread();
        for n in 0..MAX_THREADS + 5 {
            save_thread(&folder.0, &key(&n.to_string()), &thread).unwrap();
            // La fecha del archivo decide cuál es el más viejo.
            std::thread::sleep(Duration::from_millis(2));
        }
        assert_eq!(folder.files("threads").len(), MAX_THREADS);
        assert!(load_thread(&folder.0, &key("4")).is_none());
        assert!(load_thread(&folder.0, &key("5")).is_some());
    }

    #[test]
    fn la_lista_de_un_servidor() {
        let folder = Folder::new("lista");
        save_shell(&folder.0, "a:b%", &State::default(), &Config::default()).unwrap();
        assert!(load_shell(&folder.0, "a:b%").is_some());
        assert!(load_shell(&folder.0, "otro").is_none());
    }
}
