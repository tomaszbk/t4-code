//! Correr `eco`, y hablar con su puerto de control.

use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use super::{Eco, PERSON, read};

const LAST_WORDS: Duration = Duration::from_millis(300);

impl Eco {
    pub(crate) fn command(&self) -> Command {
        let mut c = Command::new(&self.exe);
        // Lo que haya elegido una terminal no cambia a dónde va T4.
        for name in [
            "HOST",
            "SHARE",
            "ADDR",
            "KEY",
            "SOCKET",
            "PEER",
            "CAPABILITY",
        ] {
            c.env_remove(format!("ECO_{name}"));
        }
        c.env("ECO_HOME", &self.home);
        c.envs(self.env.iter().map(|(n, v)| (n, v)));
        c
    }

    /// Lo corre y devuelve lo que dijo. Si tarda más de `patience`, lo corta.
    pub(crate) fn run(&self, args: &[&str], patience: Duration) -> Result<String, String> {
        let once = || self.start(args, None)?.wait_for(patience);
        match once() {
            // El primer intento después de un cambio de permisos se corta sin haber hecho nada.
            Err(why) if why == read::CHANGED => once(),
            done => done,
        }
    }

    pub(crate) fn start(&self, args: &[&str], input: Option<String>) -> Result<Asking, String> {
        let mut c = self.command();
        c.args(args);
        launch(c, input)
    }
}

pub(crate) fn launch(mut c: Command, input: Option<String>) -> Result<Asking, String> {
    let mut child = c
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|_| "Eco could not start.".to_owned())?;
    if let (Some(mut to), Some(text)) = (child.stdin.take(), input) {
        let _ = to.write_all(text.as_bytes());
    }
    let said = Said::default();
    let mut readers = Vec::new();
    if let Some(from) = child.stdout.take() {
        let said = said.clone();
        readers.push(thread::spawn(move || said.follow(from, true)));
    }
    if let Some(from) = child.stderr.take() {
        let said = said.clone();
        readers.push(thread::spawn(move || said.follow(from, false)));
    }
    Ok(Asking {
        child,
        said,
        readers,
    })
}

/// Lo que va diciendo: por un lado lo que contesta, por el otro los avisos.
#[derive(Clone, Default)]
struct Said(Arc<Mutex<(String, String)>>);

impl Said {
    fn follow(&self, from: impl Read, answer: bool) {
        let mut from = BufReader::new(from);
        let mut line = Vec::new();
        while matches!(from.read_until(b'\n', &mut line), Ok(1..)) {
            let mut said = self.0.lock().unwrap_or_else(PoisonError::into_inner);
            let to = if answer { &mut said.0 } else { &mut said.1 };
            to.push_str(&String::from_utf8_lossy(&line));
            line.clear();
        }
    }

    fn read<T>(&self, f: impl FnOnce(&str, &str) -> T) -> T {
        let said = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        f(&said.0, &said.1)
    }
}

/// Algo que se le pidió a otra computadora y espera a una persona. Soltarlo lo retira.
pub struct Asking {
    child: Child,
    said: Said,
    readers: Vec<JoinHandle<()>>,
}

impl Asking {
    /// Los números que tienen que ser los mismos en las dos, cuando se sepan.
    pub fn digits(&self) -> Option<String> {
        self.said.read(|a, b| {
            let after = [a, b]
                .into_iter()
                .find_map(|t| t.split_once("verification code "))?;
            let digits = after.1.split_whitespace().next()?;
            Some(digits.to_owned())
        })
    }

    /// Si terminó, cómo. No espera.
    pub fn done(&mut self) -> Option<Result<String, String>> {
        let status = match self.child.try_wait() {
            Ok(None) => return None,
            Ok(Some(status)) => status,
            Err(_) => return Some(Err("Eco could not do it.".into())),
        };
        // Lo que dijo ya está en camino. Pero Eco deja andando un programa que a veces se queda con
        // estas salidas, y esperar a que se cierren sería esperarlo a él.
        let from = Instant::now();
        while from.elapsed() < LAST_WORDS && !self.readers.iter().all(JoinHandle::is_finished) {
            thread::sleep(Duration::from_millis(1));
        }
        Some(self.said.read(|answer, notes| match status.success() {
            true => Ok(answer.to_owned()),
            false => Err(read::plain(if notes.is_empty() { answer } else { notes })),
        }))
    }

    pub fn wait(self) -> Result<String, String> {
        self.wait_for(PERSON)
    }

    pub(crate) fn wait_for(mut self, patience: Duration) -> Result<String, String> {
        let from = Instant::now();
        let mut nap = Duration::from_millis(1);
        loop {
            if let Some(done) = self.done() {
                return done;
            }
            if from.elapsed() > patience {
                return Err("That computer did not answer.".into());
            }
            thread::sleep(nap);
            nap = (nap * 2).min(Duration::from_millis(50));
        }
    }
}

impl Drop for Asking {
    fn drop(&mut self) {
        if matches!(self.child.try_wait(), Ok(None)) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

/// Un pedido por conexión: dos bytes de largo, el 23 y el texto. La respuesta, el largo y el texto.
pub(crate) fn control(path: &Path, command: &str) -> Result<String, String> {
    let off = |_| "Eco is not running on this computer.".to_owned();
    let mut to = UnixStream::connect(path).map_err(off)?;
    let limit = Some(Duration::from_secs(2));
    to.set_read_timeout(limit).map_err(off)?;
    to.set_write_timeout(limit).map_err(off)?;
    let length = u16::try_from(command.len() + 1).map_err(|_| "Too long.".to_owned())?;
    let frame = [&length.to_le_bytes()[..], &[23], command.as_bytes()].concat();
    to.write_all(&frame).map_err(off)?;
    let mut size = [0; 2];
    to.read_exact(&mut size).map_err(off)?;
    let mut text = vec![0; usize::from(u16::from_le_bytes(size))];
    to.read_exact(&mut text).map_err(off)?;
    Ok(String::from_utf8_lossy(&text).into_owned())
}
