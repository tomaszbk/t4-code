//! Cargar las cookies en la carpeta de un perfil, con el Chromium que después la va a usar.

use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::Falla;

const ESPERA: Duration = Duration::from_secs(30);
const TANDA: usize = 200;

/// Chromium habla por los descriptores 3 y 4, sin abrir ningún puerto: se los pone `sh`. Los demás
/// argumentos son los de Playwright que deciden dónde y con qué clave se guardan las cookies.
const ARRANQUE: &str = r#"exec 3<&0 4>&1 </dev/null >/dev/null 2>&1; exec "$@""#;

struct Chromium {
    proceso: Child,
    pide: Option<ChildStdin>,
    contesta: Receiver<Value>,
    numero: u64,
}

impl Drop for Chromium {
    fn drop(&mut self) {
        let _ = self.proceso.kill();
        let _ = self.proceso.wait();
    }
}

fn falla(e: impl ToString) -> Falla {
    Falla::Chromium(e.to_string())
}

impl Chromium {
    fn abrir(programa: &Path, perfil: &Path) -> Result<Self, Falla> {
        let mut carpeta = std::ffi::OsString::from("--user-data-dir=");
        carpeta.push(perfil);
        let mut proceso = Command::new("/bin/sh")
            .args(["-c", ARRANQUE, "sh"])
            .arg(programa)
            .args([
                "--headless",
                "--remote-debugging-pipe",
                "--password-store=basic",
                "--use-mock-keychain",
                "--disable-gpu",
                "--no-first-run",
                "--no-startup-window",
            ])
            .arg(carpeta)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .map_err(falla)?;
        let (tx, contesta) = channel();
        let pide = proceso.stdin.take();
        if let Some(sale) = proceso.stdout.take() {
            std::thread::spawn(move || {
                for m in BufReader::new(sale).split(0).map_while(Result::ok) {
                    let Ok(v) = serde_json::from_slice(&m) else {
                        continue;
                    };
                    if tx.send(v).is_err() {
                        return;
                    }
                }
            });
        }
        Ok(Self {
            proceso,
            pide,
            contesta,
            numero: 0,
        })
    }

    /// `Ok(false)` si Chromium entendió pero no quiso.
    fn pedir(&mut self, metodo: &str, con: Value) -> Result<bool, Falla> {
        self.numero += 1;
        let mut m = json!({ "id": self.numero, "method": metodo, "params": con }).to_string();
        m.push('\0');
        let pide = self.pide.as_mut().ok_or_else(|| falla("it closed"))?;
        pide.write_all(m.as_bytes()).map_err(falla)?;
        let hasta = Instant::now() + ESPERA;
        loop {
            let queda = hasta.saturating_duration_since(Instant::now());
            let r = self.contesta.recv_timeout(queda);
            let r = r.map_err(|_| falla("it did not answer"))?;
            if r["id"] == self.numero {
                return Ok(r["error"].is_null());
            }
        }
    }

    /// Cierra bien, que es cuando termina de guardar.
    fn cerrar(mut self) -> Result<(), Falla> {
        self.pedir("Browser.close", json!({}))?;
        self.pide = None;
        let hasta = Instant::now() + ESPERA;
        while Instant::now() < hasta {
            if self.proceso.try_wait().map_err(falla)?.is_some() {
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        Err(falla("it did not close"))
    }
}

/// Pone las cookies en el perfil y dice cuántas entraron. Nadie más puede tenerlo abierto.
pub fn llenar(programa: &Path, perfil: &Path, cookies: &[Value]) -> Result<usize, Falla> {
    fs::create_dir_all(perfil).map_err(falla)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(perfil, fs::Permissions::from_mode(0o700)).map_err(falla)?;
    }
    let mut c = Chromium::abrir(programa, perfil)?;
    let mut entraron = 0;
    for tanda in cookies.chunks(TANDA) {
        if c.pedir("Storage.setCookies", json!({ "cookies": tanda }))? {
            entraron += tanda.len();
            continue;
        }
        // Una mala voltea la tanda entera: de a una, se pierde solo esa.
        for una in tanda {
            entraron += usize::from(c.pedir("Storage.setCookies", json!({ "cookies": [una] }))?);
        }
    }
    c.cerrar()?;
    match entraron {
        0 => Err(Falla::Nada),
        n => Ok(n),
    }
}
