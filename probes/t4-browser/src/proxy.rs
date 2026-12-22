//! Un proxy TCP que entrega todo con demora fija en cada sentido, para imitar una red lejana.
//! Puede limitar el ancho de banda de cada conexión. No pierde paquetes.

use std::io::{Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::sync::mpsc::channel;
use std::thread::{sleep, spawn};
use std::time::{Duration, Instant};

/// Escucha en un puerto libre de 127.0.0.1 y lo devuelve.
pub fn start(target: String, delay: Duration, mbps: Option<u64>) -> std::io::Result<u16> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let port = listener.local_addr()?.port();
    spawn(move || {
        for client in listener.incoming().flatten() {
            let Ok(server) = TcpStream::connect(&target) else {
                continue;
            };
            let _ = (client.set_nodelay(true), server.set_nodelay(true));
            if let (Ok(client2), Ok(server2)) = (client.try_clone(), server.try_clone()) {
                pump(client, server, delay, mbps);
                pump(server2, client2, delay, mbps);
            }
        }
    });
    Ok(port)
}

fn pump(mut from: TcpStream, mut to: TcpStream, delay: Duration, mbps: Option<u64>) {
    let (sender, receiver) = channel::<(Instant, Vec<u8>)>();
    spawn(move || {
        let mut buffer = vec![0; 16 << 10];
        while let Ok(n @ 1..) = from.read(&mut buffer) {
            if sender
                .send((Instant::now() + delay, buffer[..n].to_vec()))
                .is_err()
            {
                break;
            }
        }
    });
    spawn(move || {
        let mut free = Instant::now();
        for (due, bytes) in receiver {
            // Con tope, cada bloque ocupa el cable lo que tarda en pasar.
            let busy = mbps.map_or(0, |m| bytes.len() as u64 * 8 / m);
            free = free.max(due) + Duration::from_micros(busy);
            sleep(free.saturating_duration_since(Instant::now()));
            if to.write_all(&bytes).is_err() {
                break;
            }
        }
        let _ = to.shutdown(Shutdown::Both);
    });
}
