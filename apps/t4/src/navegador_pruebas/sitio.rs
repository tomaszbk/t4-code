//! Un servidor web mínimo para las pruebas y las mediciones, y un cable lento para meter en el medio.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::sync::mpsc::channel;
use std::thread::{sleep, spawn};
use std::time::{Duration, Instant};

const PRUEBA: &str = include_str!("pagina.html");
const PAGINAS: &str = include_str!("paginas.html");

/// Sirve las páginas de prueba en un puerto libre y devuelve su dirección.
pub fn servir() -> String {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://127.0.0.1:{}", l.local_addr().unwrap().port());
    spawn(move || {
        for c in l.incoming().flatten() {
            spawn(move || contestar(c));
        }
    });
    base
}

fn contestar(c: TcpStream) -> Option<()> {
    let mut lector = BufReader::new(c.try_clone().ok()?);
    let mut linea = String::new();
    lector.read_line(&mut linea).ok()?;
    let mut clave = String::new();
    let mut cookies = String::from("nadie");
    loop {
        let mut l = String::new();
        lector.read_line(&mut l).ok()?;
        if l.trim().is_empty() {
            break;
        }
        if let Some(v) = l.to_ascii_lowercase().strip_prefix("authorization: ") {
            clave = l[l.len() - v.len()..].trim().to_owned();
        }
        if let Some(v) = l.to_ascii_lowercase().strip_prefix("cookie: ") {
            cookies = l[l.len() - v.len()..].trim().to_owned();
        }
    }
    let ruta = linea.split(' ').nth(1)?.split('?').next()?;
    let html = "Content-Type: text/html; charset=utf-8";
    let (estado, cabeza, cuerpo) = match ruta {
        "/" => ("200 OK", html, PRUEBA.to_owned()),
        "/archivos" => ("200 OK", html, PAGINAS.to_owned()),
        "/bajar" => (
            "200 OK",
            "Content-Type: application/octet-stream\r\nContent-Disposition: attachment; filename=\"datos.txt\"",
            "hola desde la página".to_owned(),
        ),
        "/quien" => ("200 OK", html, format!("<title>{cookies}</title>")),
        // ana:secreta
        "/clave" if clave == "Basic YW5hOnNlY3JldGE=" => {
            ("200 OK", html, "<title>entró</title>".to_owned())
        }
        "/clave" => (
            "401 Unauthorized",
            "WWW-Authenticate: Basic realm=\"prueba\"",
            String::new(),
        ),
        "/lenta" => {
            sleep(Duration::from_secs(4));
            ("200 OK", html, "<title>lenta</title>".to_owned())
        }
        _ => ("404 Not Found", html, String::new()),
    };
    let mut c = c;
    write!(
        c,
        "HTTP/1.1 {estado}\r\n{cabeza}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{cuerpo}",
        cuerpo.len()
    )
    .ok()
}

/// Un cable hacia `destino` que se puede hacer lento o cortar. Es el proxy de la prueba 0D.
#[derive(Clone, Default)]
pub struct Cable(
    std::sync::Arc<(
        std::sync::atomic::AtomicU64,
        std::sync::Mutex<Vec<TcpStream>>,
    )>,
);

impl Cable {
    /// Megabits por segundo de cada conexión. Cero es sin límite.
    pub fn velocidad(&self, mbps: u64) {
        self.0.0.store(mbps, std::sync::atomic::Ordering::Relaxed);
    }

    /// Corta todo lo que está pasando. Lo nuevo entra igual.
    pub fn cortar(&self) {
        for c in self.0.1.lock().unwrap().drain(..) {
            let _ = c.shutdown(Shutdown::Both);
        }
    }

    pub fn tender(destino: String, demora: Duration) -> (Self, String) {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://127.0.0.1:{}", l.local_addr().unwrap().port());
        let cable = Self::default();
        let este = cable.clone();
        spawn(move || {
            for cliente in l.incoming().flatten() {
                let Ok(servidor) = TcpStream::connect(&destino) else {
                    continue;
                };
                let _ = (cliente.set_nodelay(true), servidor.set_nodelay(true));
                if let (Ok(c2), Ok(s2), Ok(c3)) = (
                    cliente.try_clone(),
                    servidor.try_clone(),
                    cliente.try_clone(),
                ) {
                    este.0.1.lock().unwrap().push(c3);
                    este.pasar(cliente, servidor, demora);
                    este.pasar(s2, c2, demora);
                }
            }
        });
        (cable, base)
    }

    fn pasar(&self, mut de: TcpStream, mut a: TcpStream, demora: Duration) {
        let (manda, recibe) = channel::<(Instant, Vec<u8>)>();
        spawn(move || {
            let mut b = vec![0; 16 << 10];
            while let Ok(n @ 1..) = de.read(&mut b) {
                if manda
                    .send((Instant::now() + demora, b[..n].to_vec()))
                    .is_err()
                {
                    break;
                }
            }
        });
        let cable = self.clone();
        spawn(move || {
            let mut libre = Instant::now();
            for (cuando, bytes) in recibe {
                // Con tope, cada bloque ocupa el cable lo que tarda en pasar.
                let mbps = cable.0.0.load(std::sync::atomic::Ordering::Relaxed);
                let ocupa = (bytes.len() as u64 * 8).checked_div(mbps).unwrap_or(0);
                libre = libre.max(cuando) + Duration::from_micros(ocupa);
                sleep(libre.saturating_duration_since(Instant::now()));
                if a.write_all(&bytes).is_err() {
                    break;
                }
            }
            let _ = a.shutdown(Shutdown::Both);
        });
    }
}
