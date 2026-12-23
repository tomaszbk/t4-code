//! Un puerto de esta computadora que llega al T3 de otra, por adentro de Eco.

use std::hash::{BuildHasher, RandomState};
use std::net::TcpListener;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use super::Eco;

/// Si T4 se cae, el túnel no queda abierto: la entrada se cierra con quien la tenía.
const LEASH: &str = r#"exec 3<&0; "$@" 3<&- </dev/null & p=$!
(cat <&3 >/dev/null; kill "$p" 2>/dev/null) & c=$!
exec 3<&-; wait "$p"; kill "$c" 2>/dev/null"#;

const TICK: Duration = Duration::from_millis(200);
/// Cuánto se aguanta sin respuesta antes de armarlo de nuevo: T3 pudo cambiar de puerto.
const STUCK: Duration = Duration::from_secs(8);

/// Fuera de los que el sistema reparte solo (desde 49152): así nadie se queda con él mientras el
/// túnel se rearma, que tiene que volver en el mismo.
fn free_port() -> Option<u16> {
    let some = || 20_000 + (RandomState::new().hash_one(()) % 25_000) as u16;
    let free = |p: &u16| TcpListener::bind(("127.0.0.1", *p)).is_ok();
    std::iter::repeat_with(some).take(50).find(free)
}

/// Se mantiene solo mientras exista. Soltarlo lo cierra.
pub struct Tunnel {
    port: u16,
    state: Arc<State>,
}

#[derive(Default)]
struct State {
    now: Mutex<Now>,
    wake: Condvar,
}

#[derive(Default)]
struct Now {
    child: Option<Child>,
    over: bool,
    /// Desde cuándo no se llega.
    silent: Option<Instant>,
}

impl Tunnel {
    /// `key`: la de la otra computadora. Cada vez que se abre se busca de nuevo dónde escucha su T3.
    pub fn open(eco: &Eco, key: &str) -> Result<Self, String> {
        let port = free_port().ok_or("No free port.")?;
        let state = Arc::new(State::default());
        let (eco, key, own) = (eco.clone(), key.to_owned(), state.clone());
        thread::spawn(move || own.keep(&eco, &key, port));
        Ok(Self { port, state })
    }

    /// La dirección para llegar al otro T3.
    pub fn url(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }

    /// Si del otro lado contestan. Sin esto, un túnel abierto hacia un puerto viejo parece sano.
    pub fn answers(&self, yes: bool) {
        let mut now = self.state.lock();
        match yes {
            true => now.silent = None,
            false => _ = now.silent.get_or_insert_with(Instant::now),
        }
    }
}

#[cfg(test)]
impl Tunnel {
    pub fn give_up_waiting(&self) {
        self.state.lock().silent = Instant::now().checked_sub(STUCK * 2);
    }
}

impl Drop for Tunnel {
    fn drop(&mut self) {
        let mut now = self.state.lock();
        now.over = true;
        now.cut();
        self.state.wake.notify_all();
    }
}

impl Now {
    /// Soltar la entrada del programa lo termina.
    fn cut(&mut self) {
        if let Some(child) = &mut self.child {
            child.stdin.take();
        }
    }
}

impl State {
    fn lock(&self) -> MutexGuard<'_, Now> {
        self.now.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Espera, salvo que haya que terminar. `false`: hay que terminar.
    fn rest(&self, long: Duration) -> bool {
        let wait = self.wake.wait_timeout_while(self.lock(), long, |n| !n.over);
        !wait.unwrap_or_else(PoisonError::into_inner).0.over
    }

    fn keep(&self, eco: &Eco, key: &str, local: u16) {
        let first = Duration::from_secs(1);
        let mut pause = first;
        while !self.lock().over {
            let from = Instant::now();
            let there = eco
                .alias_of(key)
                .and_then(|a| Some((eco.t3_port(&a).ok()?, a)));
            if let Some((remote, alias)) = there {
                self.hold(eco, &alias, local, remote);
            }
            if from.elapsed() > Duration::from_secs(60) {
                pause = first;
            }
            if !self.rest(pause) {
                return;
            }
            pause = (pause * 2).min(Duration::from_secs(20));
        }
    }

    /// Lo abre y se queda hasta que se caiga.
    fn hold(&self, eco: &Eco, alias: &str, local: u16, remote: u16) {
        let base = eco.command();
        let mut c = Command::new("/bin/sh");
        for (name, value) in base.get_envs() {
            match value {
                Some(value) => c.env(name, value),
                None => c.env_remove(name),
            };
        }
        c.args(["-c", LEASH, "t4-eco"]).arg(base.get_program());
        c.args(["--host", alias, "--pc", "forward"]);
        c.arg(format!("127.0.0.1:{local}"));
        c.arg(format!("127.0.0.1:{remote}"));
        c.stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        {
            let mut now = self.lock();
            if now.over {
                return;
            }
            now.child = c.spawn().ok();
            now.silent = now.silent.map(|_| Instant::now());
        }
        loop {
            {
                let mut now = self.lock();
                if now.silent.is_some_and(|s| s.elapsed() > STUCK) {
                    now.cut();
                }
                let Some(child) = &mut now.child else { return };
                if !matches!(child.try_wait(), Ok(None)) {
                    now.child = None;
                    return;
                }
            }
            thread::sleep(TICK);
        }
    }
}
