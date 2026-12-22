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
    server: Option<Child>,
}

impl Drop for Fake {
    fn drop(&mut self) {
        self.stop();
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
        let port = UdpSocket::bind("127.0.0.1:0").and_then(|s| s.local_addr());
        let mut fake = Self {
            eco: Eco::at(exe, home.clone()).with("HOME", h),
            port: port.unwrap().port(),
            home,
            server: None,
        };
        let key = fake.file("server.key");
        assert!(fake.command(&["keygen", &key]).status().unwrap().success());
        fake.start();
        Some(fake)
    }

    fn file(&self, name: &str) -> String {
        self.home.join(name).to_str().unwrap().into()
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut c = Command::new(self.eco.exe());
        c.env("HOME", &self.home).env("ECO_HOME", &self.home);
        c.env("ECO_CONTROL_SOCKET", self.file("control")).args(args);
        c.stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        c
    }

    pub fn start(&mut self) {
        let at = format!("127.0.0.1:{}", self.port);
        let (key, clients) = (self.file("server.key"), self.file("clients"));
        let args = [
            "serve",
            &at,
            &key,
            &clients,
            self.home.to_str().unwrap(),
            "run",
        ];
        self.server = Some(self.command(&args).spawn().unwrap());
        until(|| self.eco.asks());
    }

    pub fn stop(&mut self) {
        if let Some(mut server) = self.server.take() {
            let _ = server.kill();
            let _ = server.wait();
        }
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
