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

use std::io::{self, Write};
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError, mpsc};
use std::task::{Context, Poll};
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json, value::RawValue};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::net::TcpStream;
use tokio::sync::mpsc as chan;
use tokio::time::{Instant, sleep_until, timeout};
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::{self, Message, protocol::WebSocketConfig};
use tokio_tungstenite::{Connector, MaybeTlsStream, WebSocketStream};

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
    /// `server` es el Chromium del servidor. `desktop` vive dentro de la app de T3 y no se puede ver.
    #[serde(default)]
    pub runtime: String,
    /// El perfil con el que se abrió. Sin nombre es el de T3 o, si la abrió un agente, uno aparte.
    #[serde(default)]
    pub profile_id: Option<String>,
    /// El agente que la abrió, si no la abrió una persona.
    #[serde(default)]
    pub automation_owner: Option<Value>,
    /// Si pide que el panel la muestre al abrirse.
    #[serde(default)]
    pub reveal: Option<bool>,
    /// Un pedido posterior de mostrarla. Cada `id` se atiende una vez.
    #[serde(default)]
    pub reveal_request: Option<RevealRequest>,
    /// La pestaña que abrió a esta, si es un popup.
    #[serde(default)]
    pub opener_tab_id: Option<String>,
    #[serde(default)]
    pub zoom_factor: Option<f32>,
    /// `system`, `light` o `dark`.
    #[serde(default)]
    pub color_scheme: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct RevealRequest {
    pub id: String,
    #[serde(default)]
    pub force: bool,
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
    /// El archivo que se bajó en vez de mostrarse.
    #[serde(default)]
    pub download: Option<Offered>,
}

/// Un archivo listo para bajar con [`download`].
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Offered {
    pub id: String,
    pub file_name: String,
}

/// El perfil del navegador donde quedan las sesiones de T4, en cualquier aparato. Los agentes no lo
/// ven en su lista, y vaciarlo no toca el de T3.
pub const PROFILE: &str = "t4";

/// Cierra lo que esté usando ese perfil y borra su carpeta.
pub fn clear_profile(client: &Client, profile: &str) -> Result<()> {
    let input = json!({ "profileId": profile });
    client.call("preview.clearProfile", &input).map(drop)
}

/// Abre una pestaña en el Chromium del servidor. El hilo es solo una clave: no tiene que existir.
pub fn open(client: &Client, thread: &str, url: Option<&str>) -> Result<Tab> {
    let mut input = json!({ "threadId": thread, "runtime": "server", "profileId": PROFILE });
    if let Some(url) = url {
        input["url"] = url.into();
    }
    Ok(serde_json::from_str(
        client.call("preview.open", &input)?.get(),
    )?)
}

/// Las pestañas de un hilo. `server_epoch` cambia cuando el servidor arranca de nuevo; `revision`
/// crece con cada cambio, y cada evento trae la suya.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct List {
    /// Las que no se entienden se saltean.
    #[serde(deserialize_with = "known_tabs")]
    pub sessions: Vec<Tab>,
    #[serde(default)]
    pub server_epoch: String,
    #[serde(default)]
    pub revision: u64,
}

fn known_tabs<'de, D: serde::Deserializer<'de>>(
    from: D,
) -> std::result::Result<Vec<Tab>, D::Error> {
    let all = Vec::<Value>::deserialize(from)?;
    Ok(all
        .into_iter()
        .filter_map(|tab| serde_json::from_value(tab).ok())
        .collect())
}

pub fn list(client: &Client, thread: &str) -> Result<List> {
    let list = client.call("preview.list", &json!({ "threadId": thread }))?;
    crate::json::parse(list.get())
}

/// Lo que se puede cambiar sin tener el control. Lo que queda en `None` no se toca.
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Adjust {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color_scheme: Option<&'static str>,
    /// Uno de [`ZOOM`].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub zoom_factor: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hard_reload: Option<bool>,
    /// `cookies` o `cache`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub clear: Option<&'static str>,
}

pub const ZOOM: [f32; 17] = [
    0.25, 0.33, 0.5, 0.67, 0.75, 0.8, 0.9, 1.0, 1.1, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0, 4.0, 5.0,
];

/// Pasa por el texto: directo a `Value`, 1.1 quedaría 1.10000002 y el servidor lo rechaza.
fn adjustment(change: &Adjust) -> Result<Value> {
    Ok(serde_json::from_str(&serde_json::to_string(change)?)?)
}

pub fn adjust(client: &Client, thread: &str, tab: &str, change: &Adjust) -> Result<()> {
    let mut input = adjustment(change)?;
    input["threadId"] = thread.into();
    input["tabId"] = tab.into();
    client.call("preview.adjust", &input).map(drop)
}

/// Un servidor web que corre en la misma máquina que el de T3.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalServer {
    pub host: String,
    pub port: u16,
    pub url: String,
    #[serde(default)]
    pub process_name: Option<String>,
}

/// Escucha los servidores web de esa máquina. El servidor los busca solo mientras alguien escucha.
pub fn watch_local_servers(client: &Client) -> Subscription {
    client.subscribe("subscribeDiscoveredLocalServers", &json!({}))
}

/// Lee un ítem de [`watch_local_servers`].
pub fn local_servers(item: &RawValue) -> Vec<LocalServer> {
    #[derive(Deserialize)]
    struct Found {
        servers: Vec<LocalServer>,
    }
    serde_json::from_str::<Found>(item.get()).map_or_else(|_| Vec::new(), |f| f.servers)
}

fn file_path(kind: &str, tab: &Tab) -> String {
    format!(
        "/api/preview-stream/{kind}?threadId={}&tabId={}",
        percent_encode(&tab.thread_id),
        percent_encode(&tab.tab_id)
    )
}

/// Baja un archivo que ofreció la página y lo escribe en `to`. Devuelve cuántos bytes.
pub fn download(session: &Session, tab: &Tab, id: &str, to: &mut impl Write) -> Result<u64> {
    let path = format!("{}&id={}", file_path("download", tab), percent_encode(id));
    session.download(&path, to)
}

/// Lo más que acepta el servidor en una subida: cantidad de archivos y bytes en total.
pub const UPLOAD_LIMIT: (usize, u64) = (20, 100_000_000);

/// Contesta un [`Notice::FileChooser`]. Sin archivos, lo cancela. Falso si la página ya no espera.
pub fn upload(
    session: &Session,
    tab: &Tab,
    chooser: &str,
    files: &[(String, Vec<u8>)],
) -> Result<bool> {
    let boundary = format!("t4-{}", crate::new_id());
    let mut body = Vec::new();
    for (name, bytes) in files {
        // El nombre va entre comillas, con el mismo escape que usan los navegadores.
        let name = name
            .replace('"', "%22")
            .replace('\r', "%0D")
            .replace('\n', "%0A");
        body.extend_from_slice(
            format!(
                "--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{name}\"\r\nContent-Type: application/octet-stream\r\n\r\n"
            )
            .as_bytes(),
        );
        body.extend_from_slice(bytes);
        body.extend_from_slice(b"\r\n");
    }
    body.extend_from_slice(format!("--{boundary}--\r\n").as_bytes());
    let path = format!(
        "{}&chooser={}",
        file_path("upload", tab),
        percent_encode(chooser)
    );
    match session.upload(
        &path,
        &format!("multipart/form-data; boundary={boundary}"),
        &body,
    ) {
        Ok(()) => Ok(true),
        Err(Error::Http { status: 409, .. }) => Ok(false),
        Err(e) => Err(e),
    }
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
        snapshot: Box<Tab>,
    },
    Navigated {
        snapshot: Box<Tab>,
    },
    Resized {
        snapshot: Box<Tab>,
    },
    #[serde(rename_all = "camelCase")]
    Failed {
        thread_id: String,
        tab_id: String,
        url: String,
        #[serde(default)]
        title: String,
        #[serde(default)]
        description: String,
        #[serde(default)]
        download: Option<Offered>,
        #[serde(default)]
        can_go_back: Option<bool>,
        #[serde(default)]
        can_go_forward: Option<bool>,
    },
    #[serde(rename_all = "camelCase")]
    Closed {
        thread_id: String,
        tab_id: String,
    },
    #[serde(other)]
    Unknown,
}

/// La `revision` y el `serverEpoch` que trae cada evento. Lo que no los trae da cero y vacío.
pub fn revision(item: &RawValue) -> (u64, String) {
    #[derive(Default, Deserialize)]
    #[serde(default, rename_all = "camelCase")]
    struct Meta {
        revision: u64,
        server_epoch: String,
    }
    let meta: Meta = serde_json::from_str(item.get()).unwrap_or_default();
    (meta.revision, meta.server_epoch)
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
    /// Cuánto tardó en entrar el cuadro que sigue, desde su primer pedazo. Mide el ancho de banda y
    /// no la demora: lo que se espera antes de que empiece a llegar no cuenta. `bytes` es lo que
    /// entró en ese tiempo.
    Transfer {
        bytes: u64,
        elapsed: Duration,
    },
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

/// Cuándo entraron los bytes del mensaje que se está leyendo.
#[derive(Default)]
struct Meter(Mutex<Option<(Instant, Instant, u64)>>);

impl Meter {
    fn add(&self, bytes: u64) {
        let now = Instant::now();
        let mut open = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        match open.as_mut() {
            // El primer pedazo no se cuenta: no se sabe cuándo salió.
            None => *open = Some((now, now, 0)),
            Some((_, last, total)) => {
                *last = now;
                *total += bytes;
            }
        }
    }

    /// Lo que entró desde la última vez, y empieza de nuevo.
    fn take(&self) -> (u64, Duration) {
        let mut open = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        open.take()
            .map_or((0, Duration::ZERO), |(from, to, bytes)| (bytes, to - from))
    }
}

/// El socket, contando lo que entra. Va debajo de TLS.
struct Metered {
    tcp: TcpStream,
    meter: Arc<Meter>,
}

impl AsyncRead for Metered {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let before = buf.filled().len();
        let ready = Pin::new(&mut self.tcp).poll_read(cx, buf);
        let read = buf.filled().len() - before;
        if read > 0 {
            self.meter.add(read as u64);
        }
        ready
    }
}

impl AsyncWrite for Metered {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.tcp).poll_write(cx, buf)
    }
    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.tcp).poll_flush(cx)
    }
    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.tcp).poll_shutdown(cx)
    }
}

async fn connect(
    url: String,
    config: WebSocketConfig,
    meter: Arc<Meter>,
) -> std::result::Result<WebSocketStream<MaybeTlsStream<Metered>>, tungstenite::Error> {
    let request = url.into_client_request()?;
    let uri = request.uri();
    let host = uri.host().unwrap_or_default();
    let host = host.trim_start_matches('[').trim_end_matches(']');
    let secure = uri.scheme_str() == Some("wss");
    let port = uri.port_u16().unwrap_or(if secure { 443 } else { 80 });
    let tcp = TcpStream::connect((host, port)).await?;
    tcp.set_nodelay(true)?;
    let (socket, _) = tokio_tungstenite::client_async_tls_with_config(
        request,
        Metered { tcp, meter },
        Some(config),
        Some(Connector::Rustls(tls_config())),
    )
    .await?;
    Ok(socket)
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
    let meter = Arc::new(Meter::default());
    let connecting = connect(url, config, meter.clone());
    // La primera pestaña espera a que arranque Chromium, y la primera de todas, a que se baje.
    let socket = match timeout(OPEN_TIMEOUT, connecting).await {
        Ok(Ok(socket)) => socket,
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
                            let (bytes, elapsed) = meter.take();
                            sink(Event::Transfer { bytes, elapsed });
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
    fn eventos_y_lista() {
        let raw = |s: &str| RawValue::from_string(s.into()).unwrap();
        let tab = r#"{"threadId":"h","tabId":"t","navStatus":{"_tag":"Loading","url":"http://a","title":""},"automationOwner":{"agent":"x"},"reveal":true,"revealRequest":{"id":"r1"},"runtime":"server"}"#;
        let item = raw(&format!(
            r#"{{"type":"opened","snapshot":{tab},"serverEpoch":"e","revision":4}}"#
        ));
        let TabEvent::Opened { snapshot } = tab_event(&item) else {
            panic!("no se leyó");
        };
        assert!(snapshot.automation_owner.is_some() && snapshot.reveal == Some(true));
        assert_eq!(revision(&item), (4, "e".into()));
        assert!(matches!(
            tab_event(&raw(r#"{"type":"algo-nuevo"}"#)),
            TabEvent::Unknown
        ));
        let list: List = serde_json::from_str(&format!(
            r#"{{"sessions":[{{"rara":1}},{tab}],"serverEpoch":"e","revision":7}}"#
        ))
        .unwrap();
        assert_eq!((list.sessions.len(), list.revision), (1, 7));
    }

    #[test]
    fn el_zoom_va_exacto() {
        for z in ZOOM {
            let a = Adjust {
                zoom_factor: Some(z),
                ..Default::default()
            };
            assert_eq!(adjustment(&a).unwrap()["zoomFactor"].to_string(), {
                let n: f64 = z.to_string().parse().unwrap();
                json!(n).to_string()
            });
        }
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
