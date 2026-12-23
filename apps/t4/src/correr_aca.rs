//! Un comando en esta PC, en una terminal propia que abre `script`: así escribe con colores y a
//! medida que avanza, como en cualquier terminal. Por ahora, solo en macOS.

use std::io::Read;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use crate::correr::Llega;

/// Soltarlo lo termina.
pub struct Aca {
    hijo: Arc<Mutex<Child>>,
}

impl Aca {
    pub const SE_PUEDE: bool = cfg!(target_os = "macos");

    pub fn abrir(
        comando: &str,
        carpeta: &str,
        (columnas, filas): (u16, u16),
        avisa: impl Fn(Llega) + Send + 'static,
    ) -> std::io::Result<Aca> {
        let shell = std::env::var("SHELL").ok().filter(|s| !s.is_empty());
        let mut hijo = Command::new("/usr/bin/script")
            .args(["-q", "/dev/null"])
            .arg(shell.as_deref().unwrap_or("/bin/zsh"))
            // Como en una terminal: con lo que la persona tenga puesto en su shell.
            .args(["-l", "-i", "-c"])
            .arg(format!(
                "stty cols {columnas} rows {filas}; printf '\\033[2J'; {comando}"
            ))
            .current_dir(carpeta)
            .env("TERM", "xterm-256color")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let mut sale = hijo.stdout.take().expect("se pidió");
        let hijo = Arc::new(Mutex::new(hijo));
        let suyo = hijo.clone();
        std::thread::Builder::new()
            .name("t4-correr".into())
            .spawn(move || {
                let mut parte = [0; 16 * 1024];
                while let Ok(n @ 1..) = sale.read(&mut parte) {
                    avisa(Llega::Texto(parte[..n].to_vec()));
                }
                // Sin quedarse con él: mientras tanto se lo puede frenar.
                let codigo = loop {
                    let mut hijo = suyo.lock().unwrap_or_else(PoisonError::into_inner);
                    match hijo.try_wait() {
                        Ok(Some(e)) => break e.code(),
                        Ok(None) => drop(hijo),
                        Err(_) => break None,
                    }
                    std::thread::sleep(Duration::from_millis(10));
                };
                avisa(Llega::Termino(codigo));
            })?;
        Ok(Aca { hijo })
    }
}

impl Drop for Aca {
    fn drop(&mut self) {
        let mut hijo = self.hijo.lock().unwrap_or_else(PoisonError::into_inner);
        // Se queda sin terminal, y el sistema le avisa a lo que corre adentro que se cerró.
        if matches!(hijo.try_wait(), Ok(None)) {
            let adentro = descendientes(hijo.id());
            let _ = hijo.kill();
            let _ = hijo.wait();
            terminar(&adentro);
        }
    }
}

/// Todo lo que arrancó, directa o indirectamente.
fn descendientes(raiz: u32) -> Vec<String> {
    let sale = Command::new("/bin/ps")
        .args(["-axo", "pid=,ppid="])
        .output();
    let sale = sale.map(|s| String::from_utf8_lossy(&s.stdout).into_owned());
    let sale = sale.unwrap_or_default();
    let todos: Vec<(&str, &str)> = (sale.lines())
        .filter_map(|l| l.trim().split_once(char::is_whitespace))
        .map(|(pid, padre)| (pid, padre.trim()))
        .collect();
    let mut suyos = vec![raiz.to_string()];
    let mut n = 0;
    while let Some(padre) = suyos.get(n).cloned() {
        let hijos = todos.iter().filter(|(_, p)| *p == padre);
        suyos.extend(hijos.map(|(pid, _)| (*pid).to_owned()));
        n += 1;
    }
    suyos.remove(0);
    suyos
}

/// Les pide que terminen, y al que no hace caso lo corta un momento después. Lo hace otro programa,
/// para que también pase si la app se está cerrando.
fn terminar(cuales: &[String]) {
    if cuales.is_empty() {
        return;
    }
    let guion = r#"kill -TERM "$@"; sleep 1; kill -KILL "$@""#;
    let hijo = Command::new("/bin/sh")
        .args(["-c", guion, "sh"])
        .args(cuales)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
    if let Ok(mut hijo) = hijo {
        std::thread::spawn(move || hijo.wait());
    }
}
