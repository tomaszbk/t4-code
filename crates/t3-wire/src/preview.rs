//! Navegador integrado: una pestaña del Chromium que corre el servidor, como imágenes y entrada.
//!
//! Los RPC `preview.*` abren y cierran pestañas. La imagen y la entrada van por otro WebSocket,
//! `/api/preview-stream/ws`, que no usa Effect RPC: el servidor manda un JPEG por mensaje binario y
//! avisos en JSON; el cliente confirma cada binario y manda la entrada en JSON.
//!
//! Portado de T3 Code (MIT): `packages/client-runtime/src/preview/serverBrowserStream.ts` y
//! `packages/contracts/src/preview.ts`. El servidor está en `apps/server/src/preview/`.
//!
//! No reconecta, igual que [`Client`]. Al volver a abrir, el servidor manda el estado de nuevo.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use serde::{Deserialize, Serialize};
use serde_json::{json, value::RawValue};
use tokio::sync::mpsc as chan;
use tokio::time::{Instant, sleep_until, timeout};
use tokio_tungstenite::Connector;
use tokio_tungstenite::tungstenite::{self, Message, protocol::WebSocketConfig};

use crate::auth::percent_encode;
use crate::rpc::tls_config;
use crate::{Client, Error, Result, Session, Subscription};

const OPEN_TIMEOUT: Duration = Duration::from_secs(60);
const PING_AFTER: Duration = Duration::from_secs(5);
const SILENCE_LIMIT: Duration = Duration::from_secs(15);

/// Bits de `modifiers` en la entrada.
pub mod modifiers {
    pub const ALT: u8 = 1;
    pub const CTRL: u8 = 2;
    pub const META: u8 = 4;
    pub const SHIFT: u8 = 8;
}

/// Una pestaña, según `PreviewSessionSnapshot`.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Tab {
    pub thread_id: String,
    pub tab_id: String,
    pub nav_status: NavStatus,
    #[serde(default)]
    pub can_go_back: bool,
    #[serde(default)]
    pub can_go_forward: bool,
    #[serde(default)]
    pub viewport: ViewportSetting,
}

impl Tab {
    /// Si la página sigue el tamaño que pide el cliente con [`Input::Resize`]. Si no, alguien le
    /// puso un tamaño fijo.
    pub fn follows_size(&self) -> bool {
        self.viewport.tag == "fill"
    }
}

/// `_tag` es `fill`, `freeform` o `preset`.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct ViewportSetting {
    #[serde(rename = "_tag")]
    pub tag: String,
}

/// `_tag` es `Idle`, `Loading`, `Success` o `LoadFailed`.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct NavStatus {
    #[serde(rename = "_tag")]
    pub tag: String,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub description: String,
}

/// Abre una pestaña en el Chromium del servidor. El hilo es solo una clave: no tiene que existir.
pub fn open(client: &Client, thread: &str, url: Option<&str>) -> Result<Tab> {
    let mut input = json!({ "threadId": thread, "runtime": "server" });
    if let Some(url) = url {
        input["url"] = url.into();
    }
    Ok(serde_json::from_str(
        client.call("preview.open", &input)?.get(),
    )?)
}

pub fn list(client: &Client, thread: &str) -> Result<Vec<Tab>> {
    #[derive(Deserialize)]
    struct List {
        sessions: Vec<Tab>,
    }
    let list = client.call("preview.list", &json!({ "threadId": thread }))?;
    Ok(serde_json::from_str::<List>(list.get())?.sessions)
}

pub fn close(client: &Client, thread: &str, tab: &str) -> Result<()> {
    client
        .call(
            "preview.close",
            &json!({ "threadId": thread, "tabId": tab }),
        )
        .map(drop)
}

/// Un cambio en alguna pestaña, de cualquier hilo. La dirección, el título y el historial llegan
/// por acá y no por el canal de imagen.
#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum TabEvent {
    Opened {
        snapshot: Tab,
    },
    Navigated {
        snapshot: Tab,
    },
    Resized {
        snapshot: Tab,
    },
    #[serde(rename_all = "camelCase")]
    Failed {
        thread_id: String,
        tab_id: String,
        url: String,
        description: String,
    },
    #[serde(rename_all = "camelCase")]
    Closed {
        thread_id: String,
        tab_id: String,
    },
    #[serde(other)]
    Unknown,
}

/// Escucha los cambios de las pestañas.
pub fn watch(client: &Client) -> Subscription {
    client.subscribe("subscribePreviewEvents", &json!({}))
}

/// Lee un ítem de [`watch`]. Lo que no se entiende es `Unknown`.
pub fn tab_event(item: &RawValue) -> TabEvent {
    serde_json::from_str(item.get()).unwrap_or(TabEvent::Unknown)
}

/// Lo que se elige al conectarse a la imagen de una pestaña.
#[derive(Debug, Clone)]
pub struct Options {
    /// Tope del cuadro en píxeles reales. El servidor dibuja siempre al doble del tamaño de la página.
    pub max_width: u32,
    pub max_height: u32,
    /// Calidad JPEG, de 1 a 100. Sin valor, el servidor usa 70, que es lo que usan web y móvil.
    pub quality: Option<u8>,
    /// En falso solo mira: no toma el control.
    pub interactive: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Controller {
    Agent,
    You,
    AnotherViewer,
    Unclaimed,
    #[serde(other)]
    Unknown,
}

/// Un `alert`, `confirm`, `prompt`, `beforeunload` o pedido de usuario y clave (`auth`).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Dialog {
    #[serde(default)]
    pub dialog_id: Option<String>,
    #[serde(rename = "type")]
    pub kind: String,
    pub message: String,
    #[serde(default)]
    pub default_value: String,
    #[serde(default)]
    pub auth_challenge_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Control {
    pub can_operate: bool,
    pub controller: Controller,
    #[serde(default)]
    pub dialog: Option<Dialog>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct SelectOption {
    pub label: String,
    #[serde(default)]
    pub disabled: bool,
}

/// Un `<select>` que se apretó. El servidor no lo dibuja: lo muestra el cliente y contesta con
/// [`Input::SelectMenu`]. La caja está en px CSS de la página.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SelectMenu {
    pub id: String,
    pub options: Vec<SelectOption>,
    pub selected_index: i64,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

/// Aviso JSON del servidor.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Notice {
    /// Tamaño de la página en px CSS. Las coordenadas de la entrada van en esta escala.
    Viewport {
        width: f32,
        height: f32,
    },
    Control(Control),
    SelectMenu(SelectMenu),
    SelectMenuClosed {
        id: String,
    },
    /// La página copió esto por un atajo de copiar o cortar que mandó el cliente.
    Clipboard {
        text: String,
    },
    /// Se baja de `/api/preview-stream/download`.
    #[serde(rename_all = "camelCase")]
    Download {
        id: String,
        file_name: String,
        size_bytes: u64,
    },
    /// Se contesta subiendo los archivos a `/api/preview-stream/upload`.
    FileChooser {
        id: String,
        multiple: bool,
        accept: String,
    },
    FileChooserClosed {
        id: String,
    },
    /// La página abrió otra pestaña.
    #[serde(rename_all = "camelCase")]
    Popup {
        tab_id: String,
    },
    /// Dónde está el puntero del agente.
    Pointer {
        phase: String,
        x: f32,
        y: f32,
    },
    /// Respuesta a [`Input::Probe`]: si en ese punto se puede escribir.
    Probe {
        x: f32,
        y: f32,
        editable: bool,
    },
    /// El servidor acepta [`Preview::set_frame_cap`] sin reconectar.
    FrameCapSupported,
    /// El equipo necesita un paso a mano antes de poder correr Chromium.
    HostSetup {
        need: String,
        command: String,
    },
    /// Chromium no está instalado, se está bajando o no existe para esa plataforma.
    Unavailable {
        message: String,
    },
    #[serde(other)]
    Unknown,
}

/// Por qué terminó la conexión.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum End {
    /// La pestaña ya no existe (código 4404). No reintentar.
    Gone,
    /// Hace falta un paso a mano (4503) o Chromium no está listo (4500). El motivo llegó antes
    /// como [`Notice::HostSetup`] o [`Notice::Unavailable`].
    Unavailable,
    /// Cualquier otro corte. Se puede volver a abrir.
    Disconnected,
}

#[derive(Debug, Clone)]
pub enum Event {
    /// Un JPEG completo. Ya está confirmado; si llega otro antes de dibujarlo, este sobra.
    Frame(Vec<u8>),
    Notice(Notice),
    End(End),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum MouseAction {
    Move,
    Down,
    Up,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum MouseButton {
    None,
    Left,
    Middle,
    Right,
}

impl MouseButton {
    /// Su bit en `buttons`, como en el DOM.
    pub fn bit(self) -> u8 {
        match self {
            MouseButton::None => 0,
            MouseButton::Left => 1,
            MouseButton::Right => 2,
            MouseButton::Middle => 4,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum KeyAction {
    Down,
    Up,
}

/// Lo que manda el cliente. Las coordenadas son px CSS de la página.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum Input {
    TakeControl,
    ReleaseControl,
    Mouse {
        action: MouseAction,
        x: f32,
        y: f32,
        button: MouseButton,
        buttons: u8,
        click_count: u32,
        modifiers: u8,
    },
    /// Signos del DOM: positivo baja y va a la derecha.
    Wheel {
        x: f32,
        y: f32,
        delta_x: f32,
        delta_y: f32,
        modifiers: u8,
    },
    /// `key` y `code` como en el DOM; `key_code` es el `keyCode` de Windows. `text` solo cuando la
    /// tecla escribe algo y no hay Ctrl ni Cmd; Enter lleva `"\r"`.
    Key {
        action: KeyAction,
        key: String,
        code: String,
        key_code: u32,
        #[serde(skip_serializing_if = "Option::is_none")]
        text: Option<String>,
        modifiers: u8,
    },
    /// Inserta texto ya armado: lo que compone el método de entrada, o lo pegado.
    Text {
        text: String,
    },
    /// Tamaño de la página en px CSS. El servidor ignora menos de 100 y corta en 3840×2160.
    Resize {
        width: u32,
        height: u32,
    },
    Navigate {
        url: String,
    },
    /// -1 atrás, 1 adelante.
    History {
        delta: i8,
    },
    Reload {
        ignore_cache: bool,
    },
    StopLoading,
    Probe {
        x: f32,
        y: f32,
    },
    SelectMenu {
        id: String,
        index: usize,
    },
    Dialog {
        accept: bool,
        #[serde(skip_serializing_if = "Option::is_none")]
        prompt_text: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        auth_challenge_id: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        username: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        password: Option<String>,
    },
}

enum Command {
    Send(String),
    Close,
}

/// La conexión abierta con una pestaña. Al soltarla se cierra y se suelta el control.
pub struct Preview {
    commands: chan::UnboundedSender<Command>,
    in_control: Arc<AtomicBool>,
}

impl Drop for Preview {
    fn drop(&mut self) {
        let _ = self.commands.send(Command::Close);
    }
}

fn stream_url(session: &Session, tab: &Tab, options: &Options) -> Result<String> {
    // Un ticket con uso `media` no sirve para abrir el RPC, y uno de RPC no sirve acá.
    let ticket = session.post("/api/auth/websocket-ticket/media", &json!({}))?;
    let ticket = ticket["ticket"]
        .as_str()
        .ok_or_else(|| Error::Decode("falta el ticket".into()))?;
    let base = session.base();
    let base = match base.strip_prefix("http") {
        Some(rest) => format!("ws{rest}"),
        None => {
            return Err(Error::Transport("la dirección no es http ni https".into()));
        }
    };
    let mut url = format!(
        "{base}/api/preview-stream/ws?threadId={}&tabId={}&maxWidth={}&maxHeight={}",
        percent_encode(&tab.thread_id),
        percent_encode(&tab.tab_id),
        options.max_width.max(1),
        options.max_height.max(1),
    );
    if let Some(quality) = options.quality {
        url.push_str(&format!("&quality={quality}"));
    }
    if !options.interactive {
        url.push_str("&interactive=false");
    }
    url.push_str(&format!("&wsTicket={}", percent_encode(ticket)));
    Ok(url)
}

impl Preview {
    /// Abre el canal de una pestaña y espera a que quede listo. Bloquea.
    ///
    /// `sink` corre en el hilo del socket, así que tiene que volver enseguida: decodificar va en
    /// otro hilo. Después de [`Event::End`] no se llama más.
    pub fn connect(
        session: &Session,
        tab: &Tab,
        options: &Options,
        sink: impl FnMut(Event) + Send + 'static,
    ) -> Result<Preview> {
        let url = stream_url(session, tab, options)?;
        let (commands, receiver) = chan::unbounded_channel();
        let (ready, opened) = mpsc::channel();
        let in_control = Arc::new(AtomicBool::new(false));
        let control = in_control.clone();
        std::thread::Builder::new()
            .name("t3-preview".into())
            .spawn(move || {
                match tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                {
                    Ok(runtime) => runtime.block_on(run(url, receiver, ready, control, sink)),
                    Err(e) => drop(ready.send(Err(Error::Transport(e.to_string())))),
                }
            })
            .map_err(|e| Error::Transport(e.to_string()))?;
        opened.recv().map_err(|_| Error::Disconnected)??;
        Ok(Preview {
            commands,
            in_control,
        })
    }

    fn push(&self, value: &impl Serialize) -> bool {
        serde_json::to_string(value)
            .is_ok_and(|text| self.commands.send(Command::Send(text)).is_ok())
    }

    /// Manda entrada. Falso si otro tiene el control (el servidor la tiraría) o si se cortó.
    pub fn send(&self, input: &Input) -> bool {
        (self.in_control() || *input == Input::TakeControl) && self.push(input)
    }

    pub fn in_control(&self) -> bool {
        self.in_control.load(Ordering::Acquire)
    }

    /// Cambia el tope del cuadro sin reconectar. Reinicia la captura: no llamarlo en cada paso
    /// mientras se arrastra el borde.
    pub fn set_frame_cap(&self, max_width: u32, max_height: u32) -> bool {
        self.push(&json!({
            "type": "frameCap", "maxWidth": max_width.max(1), "maxHeight": max_height.max(1),
        }))
    }

    /// Deja de recibir cuadros sin soltar el control, para cuando la pestaña no se ve.
    pub fn set_paused(&self, paused: bool) -> bool {
        self.push(&json!({ "type": if paused { "pause" } else { "resume" } }))
    }
}

async fn run(
    url: String,
    mut commands: chan::UnboundedReceiver<Command>,
    ready: mpsc::Sender<Result<()>>,
    in_control: Arc<AtomicBool>,
    mut sink: impl FnMut(Event),
) {
    let config = WebSocketConfig::default()
        .max_message_size(Some(64 << 20))
        .max_frame_size(Some(64 << 20));
    let connecting = tokio_tungstenite::connect_async_tls_with_config(
        url,
        Some(config),
        true,
        Some(Connector::Rustls(tls_config())),
    );
    // La primera pestaña espera a que arranque Chromium, y la primera de todas, a que se baje.
    let socket = match timeout(OPEN_TIMEOUT, connecting).await {
        Ok(Ok((socket, _))) => socket,
        // El error puede citar la URL, que lleva el ticket.
        Ok(Err(e)) => {
            let _ = ready.send(Err(match e {
                tungstenite::Error::Http(r) => Error::Http {
                    status: r.status().as_u16(),
                    body: String::new(),
                },
                _ => Error::Transport("no se pudo abrir la imagen de la pestaña".into()),
            }));
            return;
        }
        Err(_) => {
            let _ = ready.send(Err(Error::Transport(
                "el navegador del servidor no contestó a tiempo".into(),
            )));
            return;
        }
    };
    let (mut writer, mut reader) = socket.split();
    let mut last_inbound = Instant::now();
    let mut last_ping: Option<Instant> = None;
    let _ = ready.send(Ok(()));

    let end = loop {
        let deadline = match last_ping {
            None => last_inbound + PING_AFTER,
            Some(at) => (at + PING_AFTER).min(last_inbound + SILENCE_LIMIT),
        };
        let outgoing = tokio::select! {
            message = reader.next() => {
                last_inbound = Instant::now();
                last_ping = None;
                match message {
                    Some(Ok(Message::Binary(data))) => {
                        // Un mensaje vacío es el servidor midiendo la demora: se confirma igual.
                        if !data.is_empty() {
                            sink(Event::Frame(data.into()));
                        }
                        Message::text(r#"{"type":"ack"}"#)
                    }
                    Some(Ok(Message::Text(text))) => {
                        let notice = serde_json::from_str(&text).unwrap_or(Notice::Unknown);
                        if let Notice::Control(control) = &notice {
                            let mine = control.can_operate && control.controller == Controller::You;
                            in_control.store(mine, Ordering::Release);
                        }
                        sink(Event::Notice(notice));
                        continue;
                    }
                    Some(Ok(Message::Close(frame))) => break match frame.map(|f| f.code.into()) {
                        Some(4404u16) => End::Gone,
                        Some(4500 | 4503) => End::Unavailable,
                        _ => End::Disconnected,
                    },
                    Some(Ok(_)) => continue,
                    None | Some(Err(_)) => break End::Disconnected,
                }
            }
            command = commands.recv() => match command {
                Some(Command::Send(text)) => Message::text(text),
                Some(Command::Close) | None => {
                    let _ = writer.send(Message::Close(None)).await;
                    break End::Disconnected;
                }
            },
            () = sleep_until(deadline) => {
                let now = Instant::now();
                if now >= last_inbound + SILENCE_LIMIT {
                    break End::Disconnected;
                }
                last_ping = Some(now);
                Message::Ping(Default::default())
            }
        };
        if !matches!(
            timeout(SILENCE_LIMIT, writer.send(outgoing)).await,
            Ok(Ok(()))
        ) {
            break End::Disconnected;
        }
    };
    in_control.store(false, Ordering::Release);
    sink(Event::End(end));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn avisos() {
        let parse = |s| serde_json::from_str::<Notice>(s).unwrap();
        assert_eq!(
            parse(r#"{"type":"viewport","width":800,"height":600}"#),
            Notice::Viewport {
                width: 800.0,
                height: 600.0
            }
        );
        let control = parse(
            r#"{"type":"control","canOperate":true,"controller":"you","generation":1,"dialog":{"dialogId":"a","type":"confirm","message":"¿Sí?","defaultValue":""}}"#,
        );
        assert!(
            matches!(control, Notice::Control(c) if c.controller == Controller::You && c.dialog.as_ref().unwrap().kind == "confirm")
        );
        assert!(matches!(
            parse(r#"{"type":"download","id":"1","fileName":"a.txt","sizeBytes":3}"#),
            Notice::Download { size_bytes: 3, .. }
        ));
        assert_eq!(parse(r#"{"type":"algo-nuevo","x":1}"#), Notice::Unknown);
    }

    #[test]
    fn entrada_con_los_nombres_del_contrato() {
        let text = |i: &Input| serde_json::to_string(i).unwrap();
        assert_eq!(text(&Input::TakeControl), r#"{"type":"takeControl"}"#);
        assert_eq!(
            text(&Input::Wheel {
                x: 1.0,
                y: 2.0,
                delta_x: 0.0,
                delta_y: 3.5,
                modifiers: 0
            }),
            r#"{"type":"wheel","x":1.0,"y":2.0,"deltaX":0.0,"deltaY":3.5,"modifiers":0}"#
        );
        assert_eq!(
            text(&Input::Key {
                action: KeyAction::Down,
                key: "ñ".into(),
                code: "Semicolon".into(),
                key_code: 192,
                text: Some("ñ".into()),
                modifiers: 0
            }),
            r#"{"type":"key","action":"down","key":"ñ","code":"Semicolon","keyCode":192,"text":"ñ","modifiers":0}"#
        );
    }
}
