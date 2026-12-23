//! Un proxy TCP para romper la red a propósito: cortar los sockets, o congelarlos sin cerrarlos.

use std::io::{Read as _, Write as _};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

struct Pipe {
    client: TcpStream,
    server: TcpStream,
    frozen: Arc<AtomicBool>,
    /// Solo del servidor hacia el cliente.
    muted: Arc<AtomicBool>,
}

struct Shared {
    target: String,
    pipes: Mutex<Vec<Pipe>>,
    /// Rechazar conexiones nuevas.
    down: AtomicBool,
    /// Lo que tarda cada tramo en llegar al otro lado, en milisegundos.
    delay: Arc<AtomicU64>,
}

#[derive(Clone)]
pub struct Proxy {
    shared: Arc<Shared>,
    pub port: u16,
}

impl Proxy {
    pub fn start(target: &str) -> std::io::Result<Proxy> {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let port = listener.local_addr()?.port();
        let shared = Arc::new(Shared {
            target: target.to_string(),
            pipes: Mutex::default(),
            down: AtomicBool::new(false),
            delay: Arc::default(),
        });
        let accepting = shared.clone();
        std::thread::spawn(move || {
            for client in listener.incoming().flatten() {
                if accepting.down.load(Ordering::SeqCst) {
                    let _ = client.shutdown(Shutdown::Both);
                    continue;
                }
                let _ = accepting.join(client);
            }
        });
        Ok(Proxy { shared, port })
    }

    /// Cierra todas las conexiones, como cuando se cae el wifi y el sistema lo sabe.
    pub fn cut(&self) -> usize {
        let pipes = std::mem::take(&mut *self.shared.pipes.lock().unwrap());
        for pipe in &pipes {
            let _ = pipe.client.shutdown(Shutdown::Both);
            let _ = pipe.server.shutdown(Shutdown::Both);
        }
        pipes.len()
    }

    /// Las conexiones actuales dejan de pasar datos para siempre, sin cerrarse. Las nuevas andan: es
    /// lo que pasa al cambiar de red o al volver de suspender el equipo.
    pub fn freeze(&self) -> usize {
        let pipes = self.shared.pipes.lock().unwrap();
        for pipe in pipes.iter() {
            pipe.frozen.store(true, Ordering::SeqCst);
        }
        pipes.len()
    }

    /// Lo que manda el cliente llega, y las respuestas se pierden.
    pub fn mute(&self) {
        for pipe in self.shared.pipes.lock().unwrap().iter() {
            pipe.muted.store(true, Ordering::SeqCst);
        }
    }

    /// Como si el servidor estuviera lejos.
    #[allow(dead_code)]
    pub fn slow(&self, delay: Duration) {
        let delay = delay.as_millis() as u64;
        self.shared.delay.store(delay, Ordering::SeqCst);
    }

    /// Mientras está caído, cierra también lo que intente conectarse.
    pub fn down(&self, down: bool) {
        self.shared.down.store(down, Ordering::SeqCst);
        if down {
            self.cut();
        }
    }
}

impl Shared {
    fn join(&self, client: TcpStream) -> std::io::Result<()> {
        let server = TcpStream::connect(&self.target)?;
        client.set_nodelay(true)?;
        server.set_nodelay(true)?;
        let frozen = Arc::new(AtomicBool::new(false));
        let muted = Arc::new(AtomicBool::new(false));
        copy(
            client.try_clone()?,
            server.try_clone()?,
            frozen.clone(),
            None,
            self.delay.clone(),
        );
        copy(
            server.try_clone()?,
            client.try_clone()?,
            frozen.clone(),
            Some(muted.clone()),
            self.delay.clone(),
        );
        self.pipes.lock().unwrap().push(Pipe {
            client,
            server,
            frozen,
            muted,
        });
        Ok(())
    }
}

fn copy(
    mut from: TcpStream,
    mut to: TcpStream,
    frozen: Arc<AtomicBool>,
    muted: Option<Arc<AtomicBool>>,
    delay: Arc<AtomicU64>,
) {
    std::thread::spawn(move || {
        let mut buffer = [0u8; 16 * 1024];
        loop {
            let read = from.read(&mut buffer);
            while frozen.load(Ordering::SeqCst) {
                // Lo que se leyó se pierde y no se avisa a nadie. El hilo termina con el proceso.
                std::thread::sleep(Duration::from_secs(60));
            }
            if muted.as_ref().is_some_and(|m| m.load(Ordering::SeqCst)) && read.is_ok() {
                if matches!(read, Ok(0)) {
                    break;
                }
                continue;
            }
            std::thread::sleep(Duration::from_millis(delay.load(Ordering::SeqCst)));
            match read {
                Ok(0) | Err(_) => break,
                Ok(n) if to.write_all(&buffer[..n]).is_err() => break,
                Ok(_) => {}
            }
        }
        let _ = to.shutdown(Shutdown::Both);
        let _ = from.shutdown(Shutdown::Both);
    });
}
