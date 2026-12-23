//! Effect RPC sobre un WebSocket: `Request`, `Chunk`, `Exit`, `Ack`, `Interrupt`, `Ping`, `Pong`.
//!
//! Un hilo propio maneja el socket. `Client` se clona y se usa desde cualquier hilo.
//! No reconecta: cuando el socket cae, todo lo pendiente termina con [`Error::Disconnected`] y quien
//! lo usa decide qué hacer. Reintentar un comando a ciegas puede ejecutarlo dos veces.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, mpsc};
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use serde::Deserialize;
use serde_json::value::RawValue;
use serde_json::{Value, json};
use tokio::sync::mpsc as chan;
use tokio::time::{Instant, sleep_until, timeout};
use tokio_tungstenite::Connector;
use tokio_tungstenite::tungstenite::{self, Message, protocol::WebSocketConfig};

use crate::{Error, Result, Session};

const OPEN_TIMEOUT: Duration = Duration::from_secs(15);
/// Igual que el cliente oficial: ping tras 5 s de silencio, corte a los 15 s.
const PING_AFTER: Duration = Duration::from_secs(5);
const SILENCE_LIMIT: Duration = Duration::from_secs(15);
/// Lo mismo, cuando hay motivos para dudar de la conexión.
const CHECK_LIMIT: Duration = Duration::from_millis(450);
const PING: &str = r#"{"_tag":"Ping"}"#;

enum Sink {
    Call(mpsc::Sender<Result<Box<RawValue>>>),
    Stream(
        mpsc::Sender<Result<Box<RawValue>>>,
        Arc<dyn Fn() + Send + Sync>,
    ),
}

enum Command {
    Start { id: u64, frame: String, sink: Sink },
    Interrupt(u64),
    Check,
    Close,
}

struct Shared {
    commands: chan::UnboundedSender<Command>,
    next: AtomicU64,
    ended: Arc<Ended>,
}

/// Se marca cuando el hilo del socket terminó.
#[derive(Default)]
struct Ended {
    done: Mutex<bool>,
    changed: Condvar,
}

impl Ended {
    fn lock(&self) -> MutexGuard<'_, bool> {
        self.done.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Marca el final aunque el hilo entre en pánico.
struct EndOnDrop(Arc<Ended>);

impl Drop for EndOnDrop {
    fn drop(&mut self) {
        *self.0.lock() = true;
        self.0.changed.notify_all();
    }
}

impl Drop for Shared {
    fn drop(&mut self) {
        let _ = self.commands.send(Command::Close);
    }
}

#[derive(Clone)]
pub struct Client(Arc<Shared>);

/// Una suscripción abierta. Al soltarla se cancela en el servidor.
pub struct Subscription {
    id: u64,
    commands: chan::UnboundedSender<Command>,
    items: mpsc::Receiver<Result<Box<RawValue>>>,
}

impl Subscription {
    /// Espera el próximo ítem. `None` si el servidor cerró la suscripción sin error.
    pub fn next(&self) -> Option<Result<Box<RawValue>>> {
        self.items.recv().ok()
    }

    /// Como `next`, con límite. `Err(())` si venció.
    #[allow(clippy::result_unit_err, clippy::type_complexity)]
    pub fn next_timeout(
        &self,
        limit: Duration,
    ) -> std::result::Result<Option<Result<Box<RawValue>>>, ()> {
        match self.items.recv_timeout(limit) {
            Ok(item) => Ok(Some(item)),
            Err(mpsc::RecvTimeoutError::Disconnected) => Ok(None),
            Err(mpsc::RecvTimeoutError::Timeout) => Err(()),
        }
    }

    /// Lo que ya llegó, sin esperar. Para leer desde el bucle de la interfaz.
    pub fn try_next(&self) -> std::result::Result<Result<Box<RawValue>>, mpsc::TryRecvError> {
        self.items.try_recv()
    }
}

/// Corta una suscripción desde otro hilo: quien esté esperando en `next` recibe `None`.
#[derive(Clone)]
pub struct Canceller {
    id: u64,
    commands: chan::UnboundedSender<Command>,
}

impl Canceller {
    pub fn cancel(&self) {
        let _ = self.commands.send(Command::Interrupt(self.id));
    }
}

impl Subscription {
    pub fn canceller(&self) -> Canceller {
        Canceller {
            id: self.id,
            commands: self.commands.clone(),
        }
    }
}

impl Drop for Subscription {
    fn drop(&mut self) {
        let _ = self.commands.send(Command::Interrupt(self.id));
    }
}

impl Client {
    /// Pide un ticket, abre el socket y espera a que quede listo. Bloquea.
    pub fn connect(session: &Session) -> Result<Client> {
        let url = session.socket_url()?;
        let (commands, receiver) = chan::unbounded_channel();
        let (ready, opened) = mpsc::channel();
        let ended = Arc::new(Ended::default());
        let end = EndOnDrop(ended.clone());
        std::thread::Builder::new()
            .name("t3-socket".into())
            .spawn(move || {
                let _end = end;
                let runtime = match tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                {
                    Ok(runtime) => runtime,
                    Err(e) => {
                        let _ = ready.send(Err(Error::Transport(e.to_string())));
                        return;
                    }
                };
                runtime.block_on(run(url, receiver, ready));
            })
            .map_err(|e| Error::Transport(e.to_string()))?;
        opened.recv().map_err(|_| Error::Disconnected)??;
        Ok(Client(Arc::new(Shared {
            commands,
            next: AtomicU64::new(1),
            ended,
        })))
    }

    fn start(&self, method: &str, payload: &Value, sink: Sink) -> u64 {
        let id = self.0.next.fetch_add(1, Ordering::Relaxed);
        let frame = json!({
            "_tag": "Request", "id": id.to_string(), "tag": method, "payload": payload, "headers": [],
        })
        .to_string();
        // Si el hilo ya terminó, `sink` se suelta acá y el receptor lo ve como desconexión.
        let _ = self.0.commands.send(Command::Start { id, frame, sink });
        id
    }

    /// Llama y espera la respuesta completa. Bloquea.
    pub fn call(&self, method: &str, payload: &Value) -> Result<Box<RawValue>> {
        self.call_later(method, payload)
            .recv()
            .unwrap_or(Err(Error::Disconnected))
    }

    /// Llama sin esperar. El receptor recibe un único resultado.
    pub fn call_later(
        &self,
        method: &str,
        payload: &Value,
    ) -> mpsc::Receiver<Result<Box<RawValue>>> {
        let (tx, rx) = mpsc::channel();
        self.start(method, payload, Sink::Call(tx));
        rx
    }

    pub fn subscribe(&self, method: &str, payload: &Value) -> Subscription {
        self.subscribe_with(method, payload, || {})
    }

    /// Como `subscribe`, y además llama a `wake` cada vez que llega algo (para despertar a la interfaz).
    pub fn subscribe_with(
        &self,
        method: &str,
        payload: &Value,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> Subscription {
        let (tx, items) = mpsc::channel();
        let id = self.start(method, payload, Sink::Stream(tx, Arc::new(wake)));
        Subscription {
            id,
            commands: self.0.commands.clone(),
            items,
        }
    }

    /// Pregunta ya si el servidor sigue ahí, y si no contesta enseguida corta. Para cuando el equipo
    /// despertó o cambió de red: sin esto se tarda [`SILENCE_LIMIT`] en notarlo.
    pub fn check(&self) {
        let _ = self.0.commands.send(Command::Check);
    }

    /// Cierra el socket. Lo pendiente termina con `Disconnected`.
    pub fn close(&self) {
        let _ = self.0.commands.send(Command::Close);
    }

    pub fn is_closed(&self) -> bool {
        self.0.commands.is_closed()
    }

    /// Bloquea hasta que el socket se cierre, por lo que sea.
    pub fn wait_closed(&self) {
        let mut done = self.0.ended.lock();
        while !*done {
            done = self
                .0
                .ended
                .changed
                .wait(done)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }
}

#[derive(Deserialize)]
struct Frame<'a> {
    #[serde(rename = "_tag")]
    tag: &'a str,
    #[serde(rename = "requestId", default)]
    request_id: Option<Value>,
    #[serde(borrow, default)]
    values: Option<Vec<&'a RawValue>>,
    #[serde(borrow, default)]
    exit: Option<Exit<'a>>,
}

#[derive(Deserialize)]
struct Exit<'a> {
    #[serde(rename = "_tag")]
    tag: &'a str,
    #[serde(borrow, default)]
    value: Option<&'a RawValue>,
    #[serde(default)]
    cause: Option<Value>,
}

/// Saca el error propio del método si lo hay; si no, la causa entera.
fn failure(cause: Option<Value>) -> Error {
    let cause = cause.unwrap_or(Value::Null);
    let declared = cause
        .as_array()
        .and_then(|parts| parts.iter().find(|p| p["_tag"] == "Fail"))
        .and_then(|p| p.get("error"))
        .cloned();
    Error::Remote(declared.unwrap_or(cause))
}

fn null() -> Box<RawValue> {
    RawValue::NULL.to_owned()
}

/// Reparte una trama. Devuelve la respuesta que hay que mandar, si corresponde.
fn receive(text: &str, pending: &mut HashMap<u64, Sink>) -> Result<Option<String>> {
    // Una trama puede traer un mensaje o una lista.
    if text.trim_start().starts_with('[') {
        let mut replies = Vec::new();
        for part in serde_json::from_str::<Vec<&RawValue>>(text)? {
            replies.extend(receive(part.get(), pending)?);
        }
        return Ok((!replies.is_empty()).then(|| {
            if replies.len() == 1 {
                replies.remove(0)
            } else {
                format!("[{}]", replies.join(","))
            }
        }));
    }
    let frame: Frame<'_> = serde_json::from_str(text)?;
    let id = match &frame.request_id {
        Some(Value::String(s)) => s.parse().ok(),
        Some(Value::Number(n)) => n.as_u64(),
        _ => None,
    };
    match (frame.tag, id) {
        ("Chunk", Some(id)) => {
            if let Some(Sink::Stream(tx, wake)) = pending.get(&id) {
                for value in frame.values.unwrap_or_default() {
                    let _ = tx.send(Ok(value.to_owned()));
                }
                wake();
            }
            Ok(Some(format!(r#"{{"_tag":"Ack","requestId":"{id}"}}"#)))
        }
        ("Exit", Some(id)) => {
            let Some(sink) = pending.remove(&id) else {
                return Ok(None);
            };
            let exit = frame
                .exit
                .ok_or_else(|| Error::Decode("Exit sin contenido".into()))?;
            let result = if exit.tag == "Success" {
                Ok(exit.value.map_or_else(null, ToOwned::to_owned))
            } else {
                Err(failure(exit.cause))
            };
            match sink {
                Sink::Call(tx) => drop(tx.send(result)),
                Sink::Stream(tx, wake) => {
                    if let Err(e) = result {
                        let _ = tx.send(Err(e));
                    }
                    drop(tx);
                    wake();
                }
            }
            Ok(None)
        }
        ("Pong", _) => Ok(None),
        ("Defect", _) | ("ClientProtocolError", _) => Err(Error::Transport(format!(
            "el servidor rechazó la conexión: {}",
            frame.tag
        ))),
        _ => Ok(None),
    }
}

pub(crate) fn tls_config() -> Arc<rustls::ClientConfig> {
    let roots = rustls::RootCertStore {
        roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
    };
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let builder = rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .expect("ring admite TLS 1.2 y 1.3");
    Arc::new(builder.with_root_certificates(roots).with_no_client_auth())
}

async fn run(
    url: String,
    mut commands: chan::UnboundedReceiver<Command>,
    ready: mpsc::Sender<Result<()>>,
) {
    // Un hilo largo llega en una sola trama de varios MB.
    let config = WebSocketConfig::default()
        .max_message_size(Some(512 << 20))
        .max_frame_size(Some(512 << 20));
    let connecting = tokio_tungstenite::connect_async_tls_with_config(
        url,
        Some(config),
        true,
        Some(Connector::Rustls(tls_config())),
    );
    let socket = match timeout(OPEN_TIMEOUT, connecting).await {
        Ok(Ok((socket, _))) => socket,
        Ok(Err(tungstenite::Error::Http(r))) if r.status().as_u16() == 426 => {
            let _ = ready.send(Err(Error::ProtocolMismatch));
            return;
        }
        Ok(Err(tungstenite::Error::Http(r))) => {
            let status = r.status().as_u16();
            let _ = ready.send(Err(Error::Http {
                status,
                body: String::new(),
            }));
            return;
        }
        // El error puede citar la URL, que lleva el ticket.
        Ok(Err(_)) => {
            let _ = ready.send(Err(Error::Transport(
                "no se pudo abrir el WebSocket".into(),
            )));
            return;
        }
        Err(_) => {
            let _ = ready.send(Err(Error::Transport(
                "el servidor no contestó a tiempo".into(),
            )));
            return;
        }
    };
    let (mut writer, mut reader) = socket.split();
    let mut pending: HashMap<u64, Sink> = HashMap::new();
    let mut last_inbound = Instant::now();
    let mut last_ping: Option<Instant> = None;
    let mut give_up: Option<Instant> = None;
    let _ = ready.send(Ok(()));

    let reason = loop {
        let deadline = match last_ping {
            None => last_inbound + PING_AFTER,
            Some(at) => (at + PING_AFTER).min(last_inbound + SILENCE_LIMIT),
        };
        let deadline = give_up.map_or(deadline, |at| at.min(deadline));
        let outgoing = tokio::select! {
            message = reader.next() => {
                last_inbound = Instant::now();
                last_ping = None;
                give_up = None;
                match message {
                    Some(Ok(Message::Text(text))) => match receive(&text, &mut pending) {
                        Ok(reply) => reply,
                        Err(e) => break e,
                    },
                    Some(Ok(Message::Close(_))) | None => break Error::Disconnected,
                    Some(Ok(_)) => None,
                    Some(Err(_)) => break Error::Disconnected,
                }
            }
            command = commands.recv() => match command {
                Some(Command::Start { id, frame, sink }) => {
                    pending.insert(id, sink);
                    Some(frame)
                }
                Some(Command::Interrupt(id)) => pending
                    .remove(&id)
                    .map(|_| format!(r#"{{"_tag":"Interrupt","requestId":"{id}"}}"#)),
                Some(Command::Check) => {
                    let now = Instant::now();
                    last_ping = Some(now);
                    give_up = give_up.or(Some(now + CHECK_LIMIT));
                    Some(PING.to_string())
                }
                Some(Command::Close) | None => {
                    let _ = writer.send(Message::Close(None)).await;
                    break Error::Disconnected;
                }
            },
            () = sleep_until(deadline) => {
                let now = Instant::now();
                if now >= last_inbound + SILENCE_LIMIT || give_up.is_some_and(|at| now >= at) {
                    break Error::Disconnected;
                }
                last_ping = Some(now);
                Some(PING.to_string())
            }
        };
        if let Some(text) = outgoing
            && !matches!(
                timeout(SILENCE_LIMIT, writer.send(Message::text(text))).await,
                Ok(Ok(()))
            )
        {
            break Error::Disconnected;
        }
    };
    commands.close();
    let fail = |sink: Sink| match sink {
        Sink::Call(tx) => drop(tx.send(Err(reason.clone()))),
        Sink::Stream(tx, wake) => {
            let _ = tx.send(Err(reason.clone()));
            drop(tx);
            wake();
        }
    };
    pending.into_values().for_each(&fail);
    while let Ok(command) = commands.try_recv() {
        if let Command::Start { sink, .. } = command {
            fail(sink);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::io::{Read, Write};

    /// Un servidor que acepta la conexión y no dice nada más. Sin `answers`, tampoco contesta.
    fn quiet_server(answers: bool) -> Session {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            let (mut http, _) = listener.accept().unwrap();
            let _ = http.read(&mut [0; 4096]);
            let ticket = r#"{"ticket":"x"}"#;
            let head = "HTTP/1.1 200 OK\r\nconnection: close\r\ncontent-length:";
            write!(http, "{head} {}\r\n\r\n{ticket}", ticket.len()).unwrap();
            let mut socket = tungstenite::accept(listener.accept().unwrap().0).unwrap();
            while let Ok(message) = socket.read() {
                if answers && message.is_text() {
                    let _ = socket.send(Message::text(r#"{"_tag":"Pong"}"#));
                }
            }
        });
        Session::new(&base, "t".into())
    }

    #[test]
    fn check_corta_enseguida_lo_que_no_contesta() {
        let dead = Client::connect(&quiet_server(false)).unwrap();
        let alive = Client::connect(&quiet_server(true)).unwrap();
        dead.check();
        alive.check();
        let start = Instant::now();
        dead.wait_closed();
        assert!(start.elapsed() < CHECK_LIMIT + Duration::from_secs(1));
        assert!(!alive.is_closed());
    }

    fn stream(pending: &mut HashMap<u64, Sink>, id: u64) -> mpsc::Receiver<Result<Box<RawValue>>> {
        let (tx, rx) = mpsc::channel();
        pending.insert(id, Sink::Stream(tx, Arc::new(|| {})));
        rx
    }

    #[test]
    fn chunk_reparte_y_confirma() {
        let mut pending = HashMap::new();
        let rx = stream(&mut pending, 7);
        let reply = receive(
            r#"{"_tag":"Chunk","requestId":"7","values":[{"a":1},2]}"#,
            &mut pending,
        );
        assert_eq!(reply.unwrap().unwrap(), r#"{"_tag":"Ack","requestId":"7"}"#);
        assert_eq!(rx.recv().unwrap().unwrap().get(), r#"{"a":1}"#);
        assert_eq!(rx.recv().unwrap().unwrap().get(), "2");
    }

    #[test]
    fn exit_con_error_del_metodo() {
        let mut pending = HashMap::new();
        let (tx, rx) = mpsc::channel();
        pending.insert(1, Sink::Call(tx));
        let text = r#"{"_tag":"Exit","requestId":"1","exit":{"_tag":"Failure","cause":[{"_tag":"Fail","error":{"_tag":"X"}}]}}"#;
        assert!(receive(text, &mut pending).unwrap().is_none());
        assert!(matches!(rx.recv().unwrap(), Err(Error::Remote(v)) if v["_tag"] == "X"));
        assert!(pending.is_empty());
    }

    #[test]
    fn exit_de_suscripcion_cierra_el_canal() {
        let mut pending = HashMap::new();
        let rx = stream(&mut pending, 3);
        receive(
            r#"{"_tag":"Exit","requestId":"3","exit":{"_tag":"Success"}}"#,
            &mut pending,
        )
        .unwrap();
        assert!(rx.recv().is_err());
    }

    #[test]
    fn lista_de_tramas() {
        let mut pending = HashMap::new();
        let _rx = stream(&mut pending, 1);
        let text = r#"[{"_tag":"Pong"},{"_tag":"Chunk","requestId":"1","values":[1]}]"#;
        assert!(
            receive(text, &mut pending)
                .unwrap()
                .unwrap()
                .contains("Ack")
        );
    }
}
