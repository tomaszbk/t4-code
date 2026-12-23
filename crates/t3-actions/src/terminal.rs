//! Una terminal de la PC del servidor: lo que escribe el programa llega como avisos, y lo que se
//! teclea va en pedidos sueltos, en orden.
//!
//! El servidor guarda la terminal y lo que escribió: cerrar la app no la termina. Reglas de T3 Code
//! (MIT): `packages/contracts/src/terminal.ts`, `packages/client-runtime/src/state/terminal.ts`,
//! `packages/shared/src/terminalLabels.ts` y `apps/web/src/components/terminal/`.

use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use serde_json::{Value, json};
use t3_state::Link;
use t3_state::record::{flag, str_of, text};
use t3_wire::Canceller;

use crate::failure::Failure;
use crate::feed::{Feed, Source};
use crate::server::Server;

/// Lo que se guarda de historia (`DEFAULT_MAX_TERMINAL_BUFFER_BYTES`).
const HISTORY: usize = 512 * 1024;
/// Lo más largo de un `terminal.write`, en unidades UTF-16.
const WRITE: usize = 65_536;
const PASTE: (&str, &str) = ("\x1b[200~", "\x1b[201~");
/// Cuánto se espera el tamaño de la ventana antes de abrirla con el de siempre.
const SIZE: Duration = Duration::from_millis(400);

/// Lo que va hacia el programa.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Input {
    Keys(Vec<u8>),
    /// Lo que contesta el emulador a una pregunta del programa. Si hay varias ventanas mirando, el
    /// servidor deja pasar las de una sola.
    Reply(Vec<u8>),
    Size(u16, u16),
}

/// Lo que llega del programa.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Output {
    /// Todo lo que hay que mostrar, desde cero.
    Start(String),
    Text(String),
    Cleared(String),
    /// El programa terminó, con este código. La terminal queda, con lo que escribió.
    Exited(Option<i32>),
    /// La cerraron, acá o en otro lado.
    Closed,
    Error(String),
}

/// Dónde se abre.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Place {
    pub thread: String,
    pub terminal: String,
    pub cwd: String,
    /// Solo si el hilo trabaja en una copia aparte.
    pub worktree: Option<String>,
    /// La carpeta del proyecto, que se le dice al programa en `T3CODE_PROJECT_ROOT`.
    pub root: String,
}

/// Una de las terminales que hay en el servidor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Known {
    pub thread: String,
    pub id: String,
    pub label: String,
    pub cwd: String,
    pub running: bool,
    /// Hay un programa corriendo adentro.
    pub busy: bool,
}

/// Todas las que hay.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Terminals {
    /// Cambia si el servidor arrancó de nuevo: las que faltan se perdieron, no las cerró nadie.
    pub manager: String,
    pub all: Vec<Known>,
}

/// "Terminal 2", o su nombre si no lleva número.
pub fn label(id: &str) -> String {
    match number(id) {
        Some(n) => format!("Terminal {n}"),
        None => id.to_owned(),
    }
}

fn number(id: &str) -> Option<&str> {
    let rest = id
        .strip_prefix("term-")
        .or_else(|| id.strip_prefix("terminal-"))?;
    let end = rest
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(rest.len());
    let (n, suffix) = rest.split_at(end);
    // Lo que sigue solo puede ser un UUID.
    let uuid = suffix.len() == 37
        && suffix[1..]
            .bytes()
            .all(|b| b.is_ascii_hexdigit() || b == b'-');
    (!n.is_empty() && (suffix.is_empty() || uuid)).then_some(n)
}

/// El número más bajo que no esté tomado. Los nombres los elige quien la abre.
pub fn next_id<'a>(used: impl IntoIterator<Item = &'a str>) -> String {
    let used: Vec<_> = used.into_iter().filter_map(number).collect();
    let free = (1..).find(|n: &u32| !used.contains(&n.to_string().as_str()));
    format!("term-{}", free.unwrap_or(1))
}

fn read(event: &Value) -> Vec<Output> {
    let exited = |s: &Value| {
        let code = s["exitCode"].as_i64().and_then(|c| i32::try_from(c).ok());
        Output::Exited(code)
    };
    let start = |s: &Value| {
        let mut all = vec![Output::Start(str_of(s, "history").to_owned())];
        all.extend(text(s, "error").map(|e| Output::Error(e.to_string())));
        match str_of(s, "status") {
            "exited" => all.push(exited(s)),
            "error" if all.len() == 1 => all.push(exited(s)),
            _ => {}
        }
        all
    };
    match str_of(event, "type") {
        "snapshot" | "restarted" => start(&event["snapshot"]),
        "output" => vec![Output::Text(str_of(event, "data").to_owned())],
        "cleared" => vec![Output::Cleared(
            str_of(event, "pendingControlSequence").to_owned(),
        )],
        "exited" => vec![exited(event)],
        "closed" => vec![Output::Closed],
        "error" => vec![Output::Error(str_of(event, "message").to_owned())],
        _ => Vec::new(),
    }
}

/// Un texto en pedidos que entren, sin partir un carácter.
fn chunks(data: &str) -> Vec<&str> {
    if data.len() <= WRITE {
        return vec![data];
    }
    let (mut all, mut from, mut size) = (Vec::new(), 0, 0);
    for (at, c) in data.char_indices() {
        if size + c.len_utf16() > WRITE {
            all.push(&data[from..at]);
            (from, size) = (at, 0);
        }
        size += c.len_utf16();
    }
    all.push(&data[from..]);
    all
}

/// Los pedidos para mandar unas teclas. Si son varios, el servidor no deja que otra ventana escriba
/// en el medio.
fn writes(place: &Place, keys: &[u8]) -> Vec<Value> {
    let base = json!({ "threadId": place.thread, "terminalId": place.terminal });
    let with = |field: &str, value: Value, data: &str| {
        let mut one = base.clone();
        one["data"] = data.into();
        if !field.is_empty() {
            one[field] = value;
        }
        one
    };
    let Ok(data) = std::str::from_utf8(keys) else {
        // El mouse en su forma vieja manda bytes sueltos: van uno por unidad.
        let bytes: String = keys.iter().map(|b| char::from(*b)).collect();
        return vec![with("binary", true.into(), &bytes)];
    };
    let parts = chunks(data);
    let paste = data.starts_with(PASTE.0) && data.ends_with(PASTE.1);
    let field = if paste {
        "bracketedPaste"
    } else {
        "plainWrite"
    };
    let last = parts.len() - 1;
    let phase = |i| match i {
        0 => "start",
        i if i == last => "end",
        _ => "continue",
    };
    let one = |(i, part): (usize, &&str)| match last {
        0 => with("", Value::Null, part),
        _ => with(field, phase(i).into(), part),
    };
    parts.iter().enumerate().map(one).collect()
}

struct Shared {
    /// Con qué cortar lo que se está escuchando. `None` adentro: ya no se escucha más.
    current: Mutex<Option<Option<Canceller>>>,
    /// El último tamaño, para volver a abrirla igual después de un corte.
    size: Mutex<Option<(u16, u16)>>,
}

impl Shared {
    fn size(&self) -> MutexGuard<'_, Option<(u16, u16)>> {
        self.size.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn set(&self, canceller: Option<Canceller>) -> bool {
        let mut current = self.current.lock().unwrap_or_else(PoisonError::into_inner);
        match &mut *current {
            Some(slot) => {
                *slot = canceller;
                true
            }
            None => {
                if let Some(c) = canceller {
                    c.cancel();
                }
                false
            }
        }
    }
}

/// Una terminal abierta. Soltarla deja de mirarla, sin terminarla.
pub struct Terminal {
    shared: Arc<Shared>,
}

impl Terminal {
    /// `keys`: lo que hay que mandar, y el tamaño cada vez que cambia. `on` corre en otro hilo.
    pub fn open(
        link: Link,
        place: Place,
        keys: Receiver<Input>,
        on: impl Fn(Output) + Send + Sync + 'static,
    ) -> std::io::Result<Terminal> {
        let shared = Arc::new(Shared {
            current: Mutex::new(Some(None)),
            size: Mutex::new(None),
        });
        let (size_to, size) = channel();
        let (writer, listener) = (link.clone(), shared.clone());
        let sized = shared.clone();
        let to = place.clone();
        let on = Arc::new(on);
        let failed = on.clone();
        std::thread::Builder::new()
            .name("t3-term-write".into())
            .spawn(move || send(&writer, &to, &keys, &sized, &size_to, &*failed))?;
        std::thread::Builder::new()
            .name("t3-term-read".into())
            .spawn(move || follow(&link, &place, &size, &listener, &*on))?;
        Ok(Terminal { shared })
    }
}

impl Drop for Terminal {
    fn drop(&mut self) {
        let mut current = self
            .shared
            .current
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if let Some(Some(canceller)) = current.take() {
            canceller.cancel();
        }
    }
}

fn send(
    link: &Link,
    place: &Place,
    keys: &Receiver<Input>,
    shared: &Shared,
    first: &Sender<(u16, u16)>,
    failed: &dyn Fn(Output),
) {
    let server = Server::new(link.clone());
    let mut told = false;
    while let Ok(mut input) = keys.recv() {
        // Mientras se arrastra el borde llegan muchos tamaños: vale el último.
        let mut next = None;
        while let Input::Size(..) = input {
            match keys.recv_timeout(Duration::from_millis(30)) {
                Ok(size @ Input::Size(..)) => input = size,
                Ok(other) => {
                    next = Some(other);
                    break;
                }
                Err(_) => break,
            }
        }
        for input in std::iter::once(input).chain(next) {
            if let Input::Size(cols, rows) = input {
                *shared.size() = Some((cols, rows));
            }
            let sent = match input {
                Input::Size(cols, rows) if !told => {
                    told = true;
                    // El primero va al abrirla.
                    let _ = first.send((cols, rows));
                    Ok(())
                }
                Input::Size(cols, rows) => {
                    let mut size =
                        json!({ "threadId": place.thread, "terminalId": place.terminal });
                    (size["cols"], size["rows"]) = (cols.into(), rows.into());
                    // Una terminal que terminó no cambia de tamaño, y no importa.
                    let _ = server.once("terminal.resize", &size);
                    Ok(())
                }
                Input::Keys(data) => write(&server, writes(place, &data)),
                Input::Reply(data) => {
                    let mut all = writes(place, &data);
                    all.iter_mut().for_each(|w| w["reply"] = true.into());
                    write(&server, all)
                }
            };
            if let Err(why) = sent {
                failed(Output::Error(why.to_string()));
            }
        }
    }
}

/// Lo que entra en un pedido sale sin esperar la respuesta del anterior, para que teclear no dependa
/// de la ida y vuelta: van por la misma conexión, en orden.
fn write(server: &Server, all: Vec<Value>) -> Result<(), Failure> {
    if let [one] = &*all {
        let client = server.link().client_within(Duration::from_secs(5));
        let client = client.ok_or(Failure::Offline)?;
        drop(client.call_later("terminal.write", one));
        return Ok(());
    }
    for one in &all {
        server.once("terminal.write", one)?;
    }
    Ok(())
}

fn follow(
    link: &Link,
    place: &Place,
    size: &Receiver<(u16, u16)>,
    shared: &Shared,
    on: &dyn Fn(Output),
) {
    let mut input = json!({
        "threadId": place.thread, "terminalId": place.terminal, "cwd": place.cwd,
        "env": { "T3CODE_PROJECT_ROOT": place.root }, "maxHistoryBytes": HISTORY,
    });
    if let Some(copy) = &place.worktree {
        input["worktreePath"] = (&**copy).into();
        input["env"]["T3CODE_WORKTREE_PATH"] = (&**copy).into();
    }
    // Sin tamaño también se abre, con el que elija el servidor.
    let _ = size.recv_timeout(SIZE);
    let mut retries = 0;
    loop {
        let client = link.client_within(Duration::from_secs(5));
        if !shared.set(None) || matches!(link.state(), t3_state::LinkState::Closed) {
            return;
        }
        let Some(client) = client else { continue };
        if let Some((cols, rows)) = *shared.size() {
            (input["cols"], input["rows"]) = (cols.into(), rows.into());
        }
        let subscription = client.subscribe("terminal.attach", &input);
        if !shared.set(Some(subscription.canceller())) {
            return;
        }
        while let Some(item) = subscription.next() {
            let item = match item {
                Ok(item) => item,
                Err(t3_wire::Error::Disconnected | t3_wire::Error::Transport(_)) => break,
                Err(error) => {
                    on(Output::Error(Failure::from_error(error).to_string()));
                    return;
                }
            };
            let Ok(event) = t3_wire::json::parse::<Value>(item.get()) else {
                continue;
            };
            retries = 0;
            // De acá en más, volver a conectarse no tiene que revivir una que cerraron.
            input["resume"] = true.into();
            let mut closed = false;
            for output in read(&event) {
                closed |= output == Output::Closed;
                on(output);
            }
            if closed {
                return;
            }
        }
        if !shared.set(None) {
            return;
        }
        if !client.is_closed() {
            std::thread::sleep(t3_state::backoff::resubscribe_delay(retries));
            retries += 1;
        }
    }
}

fn apply(all: &mut Value, event: &Value) -> bool {
    let same =
        |a: &Value, b: &Value| a["threadId"] == b["threadId"] && a["terminalId"] == b["terminalId"];
    if str_of(event, "type") == "snapshot" {
        // Sin nombre no se sabe si es el de antes: cuenta como otro.
        let manager = match event["managerId"].as_str() {
            Some(id) => id.to_owned(),
            None => format!("{}+", str_of(all, "manager")),
        };
        *all = json!({ "manager": manager, "terminals": event["terminals"] });
        return true;
    }
    let Some(list) = all["terminals"].as_array_mut() else {
        return false;
    };
    match str_of(event, "type") {
        "upsert" => {
            let new = &event["terminal"];
            match list.iter_mut().find(|t| same(t, new)) {
                Some(old) => *old = new.clone(),
                None => list.push(new.clone()),
            }
            true
        }
        "remove" => {
            let before = list.len();
            list.retain(|t| !same(t, event));
            before != list.len()
        }
        _ => false,
    }
}

fn known(all: &Value) -> Terminals {
    let list = all["terminals"].as_array().into_iter().flatten();
    let one = |t: &Value| Known {
        thread: str_of(t, "threadId").to_owned(),
        id: str_of(t, "terminalId").to_owned(),
        label: str_of(t, "label").to_owned(),
        cwd: str_of(t, "cwd").to_owned(),
        running: matches!(str_of(t, "status"), "starting" | "running"),
        busy: flag(t, "hasRunningSubprocess"),
    };
    Terminals {
        manager: str_of(all, "manager").to_owned(),
        all: list.map(one).collect(),
    }
}

impl Server {
    /// Las terminales de todos los hilos, siempre al día.
    pub fn watch_terminals(
        &self,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> std::io::Result<Feed<Terminals>> {
        let source = Source {
            method: "subscribeTerminalMetadata",
            input: json!({}),
            apply,
            read: known,
        };
        Feed::open(self.link().clone(), source, wake)
    }

    /// La termina y borra lo que escribió.
    pub fn close_terminal(&self, thread: &str, terminal: &str) -> Result<(), Failure> {
        let input = json!({ "threadId": thread, "terminalId": terminal, "deleteHistory": true });
        self.once("terminal.close", &input).map(drop)
    }

    pub fn clear_terminal(&self, thread: &str, terminal: &str) -> Result<(), Failure> {
        let input = json!({ "threadId": thread, "terminalId": terminal });
        self.once("terminal.clear", &input).map(drop)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use t3_state::js::utf16_len;

    #[test]
    fn nombres() {
        assert_eq!(label("term-2"), "Terminal 2");
        assert_eq!(
            label("term-3-0f8fad5b-d9cb-469f-a165-70867728950e"),
            "Terminal 3"
        );
        assert_eq!(label("term-3-otra"), "term-3-otra");
        assert_eq!(label("setup"), "setup");
        assert_eq!(next_id([]), "term-1");
        assert_eq!(
            next_id(["term-1", "terminal-2", "setup", "term-4"]),
            "term-3"
        );
    }

    #[test]
    fn lo_que_se_teclea_va_en_pedidos_que_entran() {
        let place = Place {
            thread: "h".into(),
            terminal: "term-1".into(),
            ..Place::default()
        };
        assert_eq!(
            writes(&place, b"ls\r"),
            [json!({ "threadId": "h", "terminalId": "term-1", "data": "ls\r" })]
        );
        // Un byte suelto, que no es texto.
        let raw = writes(&place, &[0x1b, b'[', b'M', 0xe0]);
        assert_eq!(
            (&raw[0]["binary"], &raw[0]["data"]),
            (&true.into(), &"\x1b[M\u{e0}".into())
        );

        // Pegar algo largo: en partes, sin cortar un carácter y sin que nadie se meta en el medio.
        let long = format!("{}{}{}", PASTE.0, "😀".repeat(70_000), PASTE.1);
        let all = writes(&place, long.as_bytes());
        let phases: Vec<_> = all.iter().map(|w| str_of(w, "bracketedPaste")).collect();
        assert_eq!(phases, ["start", "continue", "end"]);
        assert!(all.iter().all(|w| utf16_len(str_of(w, "data")) <= WRITE));
        let whole: String = all.iter().map(|w| str_of(w, "data")).collect();
        assert_eq!(whole, long);
        assert_eq!(
            writes(&place, "a".repeat(WRITE + 1).as_bytes())[1]["plainWrite"],
            "end"
        );
    }

    #[test]
    fn lo_que_llega() {
        let of = |event: Value| read(&event);
        assert_eq!(
            of(json!({ "type": "snapshot", "snapshot": { "history": "$ ", "status": "running" } })),
            [Output::Start("$ ".into())]
        );
        assert_eq!(
            of(
                json!({ "type": "snapshot", "snapshot": { "history": "", "status": "error", "error": "no" } })
            ),
            [Output::Start("".into()), Output::Error("no".into())]
        );
        assert_eq!(
            of(json!({ "type": "output", "data": "x" })),
            [Output::Text("x".into())]
        );
        assert_eq!(of(json!({ "type": "activity", "label": "vim" })), []);
    }

    #[test]
    fn la_lista_se_mantiene() {
        let mut all = Value::Null;
        let one = |id: &str, label: &str| json!({ "threadId": "h", "terminalId": id, "label": label, "status": "running" });
        assert!(!apply(
            &mut all,
            &json!({ "type": "remove", "threadId": "h", "terminalId": "a" })
        ));
        assert!(apply(
            &mut all,
            &json!({ "type": "snapshot", "terminals": [one("a", "zsh")] })
        ));
        assert!(apply(
            &mut all,
            &json!({ "type": "upsert", "terminal": one("b", "zsh") })
        ));
        assert!(apply(
            &mut all,
            &json!({ "type": "upsert", "terminal": one("a", "vim") })
        ));
        let labels: Vec<_> = known(&all).all.into_iter().map(|t| t.label).collect();
        assert_eq!(labels, ["vim", "zsh"]);
        assert!(apply(
            &mut all,
            &json!({ "type": "remove", "threadId": "h", "terminalId": "a" })
        ));
        assert_eq!(known(&all).all.len(), 1);
        // Otro arranque del servidor se distingue de una lista nueva del mismo.
        let mut manager = |id: Value| {
            apply(
                &mut all,
                &json!({ "type": "snapshot", "managerId": id, "terminals": [] }),
            );
            known(&all).manager
        };
        let first = manager("x".into());
        assert_eq!(manager("x".into()), first);
        assert_ne!(manager("y".into()), first);
        assert_ne!(manager(Value::Null), manager(Value::Null));
    }
}
