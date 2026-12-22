//! Para las pruebas de esta pieza y las de la app: una computadora con Eco, de mentira, que solo
//! escucha en esta. No busca a nadie en la red ni toca el Eco de quien las corre.

use std::fs;
use std::net::UdpSocket;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use super::{Answer, Ask, Want};
use super::{Eco, is_code};

pub struct Fake {
    pub eco: Eco,
    pub home: PathBuf,
    /// Donde escucha.
    pub port: u16,
    server: Child,
}

impl Drop for Fake {
    fn drop(&mut self) {
        let _ = self.server.kill();
        let _ = self.server.wait();
        let _ = fs::remove_dir_all(&self.home);
    }
}

impl Fake {
    /// `None`: Eco no está instalado, y la prueba no tiene con qué.
    pub fn new(name: &str) -> Option<Self> {
        static TIMES: AtomicU32 = AtomicU32::new(0);
        let n = TIMES.fetch_add(1, Ordering::Relaxed);
        let exe = Eco::find()?.exe().to_owned();
        // Corta: la ruta de un socket tiene un máximo.
        let home = PathBuf::from(format!("/tmp/t4-eco-{}-{n}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&home);
        fs::create_dir(&home).unwrap();
        fs::set_permissions(&home, fs::Permissions::from_mode(0o700)).unwrap();
        let h = home.to_str().unwrap();
        let command = || {
            let mut c = Command::new(&exe);
            c.env("HOME", h).env("ECO_HOME", h);
            c.stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null());
            c
        };
        let (key, clients) = (format!("{h}/server.key"), format!("{h}/clients"));
        assert!(command().args(["keygen", &key]).status().unwrap().success());
        let port = UdpSocket::bind("127.0.0.1:0").and_then(|s| s.local_addr());
        let port = port.unwrap().port();
        let at = format!("127.0.0.1:{port}");
        let server = command()
            .env("ECO_CONTROL_SOCKET", format!("{h}/control"))
            .args(["serve", &at, &key, &clients, h, "run"])
            .spawn()
            .unwrap();
        let eco = Eco::at(exe, home.clone()).with("HOME", h);
        let fake = Self {
            eco,
            home,
            port,
            server,
        };
        until(|| fake.eco.asks());
        Some(fake)
    }

    pub fn ask(&self) -> Ask {
        until(|| self.eco.asks()?.into_iter().next())
    }

    /// `other` usa un código de esta, y se acepta. Le queda con el nombre `studio`.
    pub fn pair(&self, other: &Self) {
        let code = self.eco.invite().unwrap();
        assert!(is_code(&code), "{code}");
        let joins = other.eco.clone().inviting_at(self.port);
        let mut joining = joins.join(&code, "studio").unwrap();
        let ask = self.ask();
        let digits = until(|| joining.digits());
        let same = |w: &Want| matches!(w, Want::Pair { digits: d, both: true } if *d == digits);
        assert!(same(&ask.what), "{ask:?}");
        assert!(joining.done().is_none());
        self.eco.answer(&ask, Answer::Always).unwrap();
        until(|| joining.done()).unwrap();
    }
}

#[track_caller]
pub fn until<T>(mut f: impl FnMut() -> Option<T>) -> T {
    let from = Instant::now();
    loop {
        if let Some(t) = f() {
            return t;
        }
        assert!(from.elapsed() < Duration::from_secs(20), "tardó demasiado");
        std::thread::sleep(Duration::from_millis(20));
    }
}
