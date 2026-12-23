//! La pantalla Devices: esta PC, las otras PCs y los celulares, en una sola lista, con lo que cada uno
//! puede hacer en los dos sentidos.
//!
//! T3 guarda dos cosas distintas, y acá se juntan:
//!
//! - **Enlace** (`peerLinks.*`): lo que los agentes de *este* servidor pueden hacer en *otro*. Lo guarda
//!   el que accede; el otro solo ve una sesión de agente, sin el nivel exacto ni de quién es.
//! - **Sesión** (`subscribeAuthAccess`): una app que puede usar este servidor, como la de un celular.
//!
//! Con la app conectada también a la otra PC, los dos sentidos se saben exactos. Si no, el que entra se
//! reconoce por el nombre y su nivel puede ser aproximado ([`Incoming::exact`]).
//!
//! Los códigos no se guardan ni se registran: ni `Debug` ni los errores los muestran.
//!
//! Contratos de T3 Code (MIT): `packages/contracts/src/{peerLink,auth}.ts` y
//! `packages/shared/src/remote.ts`.

use std::time::Duration;

use serde_json::{Value, json};
use t3_state::record::{flag, id, millis, str_of, text};

use crate::failure::Failure;
use crate::feed::{Feed, Source};
use crate::server::Server;

/// Lo que puede hacer el que accede. De menos a más.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Access {
    ReadOnly,
    ApprovalRequired,
    AutoAcceptEdits,
    Auto,
    FullAccess,
}

impl Access {
    pub const ALL: [Access; 5] = [
        Access::ReadOnly,
        Access::ApprovalRequired,
        Access::AutoAcceptEdits,
        Access::Auto,
        Access::FullAccess,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Access::ReadOnly => "read-only",
            Access::ApprovalRequired => "approval-required",
            Access::AutoAcceptEdits => "auto-accept-edits",
            Access::Auto => "auto",
            Access::FullAccess => "full-access",
        }
    }

    pub fn parse(text: &str) -> Option<Access> {
        Self::ALL.into_iter().find(|one| one.as_str() == text)
    }
}

/// Un enlace a otra PC.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PeerLink {
    pub environment: String,
    pub name: String,
    pub urls: Vec<String>,
    pub access: Option<Access>,
    /// `reachable`, `unreachable` o `expired`.
    pub status: String,
    /// El último problema, en inglés. Puede haberlo aunque conteste.
    pub error: Option<String>,
    pub expires_at: i64,
    pub last_seen: Option<i64>,
}

/// Una app o un agente que puede entrar a un servidor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Session {
    pub id: String,
    pub name: String,
    /// `desktop`, `mobile`, `tablet`, `bot` o `unknown`.
    pub device: String,
    /// `macOS`, `iOS`… si se sabe.
    pub os: Option<String>,
    pub browser: Option<String>,
    /// Desde dónde entró, si no fue desde la misma computadora.
    pub address: Option<String>,
    /// Un agente (otra PC vinculada, u otra herramienta), no una persona con una app.
    pub is_agent: bool,
    pub permissions: Vec<String>,
    pub connected: bool,
    /// La de esta app.
    pub current: bool,
    /// La de la app de T3 en la misma computadora que el servidor.
    pub is_local_app: bool,
    pub last_seen: Option<i64>,
    pub expires_at: i64,
}

/// Un código que todavía no se usó.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingCode {
    pub id: String,
    pub name: String,
    pub expires_at: i64,
}

/// Quién puede entrar a un servidor.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AccessList {
    pub sessions: Vec<Session>,
    pub codes: Vec<PendingCode>,
}

/// Siempre al día. Sale de [`Server::watch_access`].
pub type AccessFeed = Feed<AccessList>;

/// Un código de un solo uso para darle a otro. No aparece en `Debug`.
#[derive(Clone)]
pub struct Invite {
    /// Para anularlo con [`Server::cancel_invite`].
    pub id: String,
    pub code: String,
    pub expires_at: i64,
}

/// Lo que se saca de un enlace pegado o un QR. No aparece en `Debug`.
#[derive(Clone, PartialEq, Eq)]
pub struct Invitation {
    pub url: String,
    pub code: String,
}

impl std::fmt::Debug for Invite {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Invite({}, vence {})", self.id, self.expires_at)
    }
}

impl std::fmt::Debug for Invitation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Invitation({})", self.url)
    }
}

impl Invite {
    /// El enlace para mostrar o poner en un QR. `base` es una dirección a la que el otro pueda llegar.
    pub fn url(&self, base: &str) -> String {
        format!("{}/pair#token={}", base.trim_end_matches('/'), self.code)
    }
}

/// Cómo terminó cortar un enlace.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unlinked {
    /// En las dos PCs.
    BothSides,
    /// Acá sí; la otra no contestó y conserva una sesión que hay que revocar allá.
    OnlyHere,
    /// Ya no estaba.
    NotLinked,
}

fn is_loopback(host: &str) -> bool {
    let ip = host.parse::<std::net::IpAddr>();
    host == "localhost" || ip.is_ok_and(|ip| ip.is_loopback())
}

/// El nombre o la dirección que hay en una URL, sin el puerto.
fn host(url: &str) -> Option<String> {
    let url = url.parse::<ureq::http::Uri>().ok()?;
    let host = url.host()?.trim_matches(['[', ']']);
    (!is_loopback(host)).then(|| host.to_owned())
}

fn list(value: &Value) -> impl Iterator<Item = &Value> {
    value.as_array().into_iter().flatten()
}

fn when(value: &Value, field: &str) -> Option<i64> {
    text(value, field).map(|_| millis(value, field))
}

impl PeerLink {
    fn read(value: &Value) -> PeerLink {
        PeerLink {
            environment: str_of(value, "environmentId").into(),
            name: str_of(value, "label").into(),
            urls: list(&value["urls"])
                .filter_map(|url| url.as_str().map(str::to_string))
                .collect(),
            access: text(value, "access").and_then(Access::parse),
            // Recién vinculado viene sin estado: acaba de contestar.
            status: text(value, "status").unwrap_or("reachable").into(),
            error: text(value, "lastError").map(str::to_string),
            expires_at: millis(value, "expiresAt"),
            last_seen: when(value, "lastReachedAt"),
        }
    }
}

impl Session {
    fn read(value: &Value) -> Session {
        let client = &value["client"];
        let some = |field: &str| text(client, field).map(str::to_string);
        let granted = match &value["permissions"] {
            Value::Array(all) => all,
            _ => value["scopes"]
                .as_array()
                .map_or(const { &Vec::new() }, |all| all),
        };
        Session {
            id: str_of(value, "sessionId").into(),
            name: some("label").unwrap_or_default(),
            device: some("deviceType").unwrap_or_else(|| "unknown".into()),
            os: some("os"),
            browser: some("browser"),
            address: some("ipAddress").filter(|ip| !is_loopback(ip)),
            is_agent: str_of(value, "subject") == "mcp-client",
            permissions: granted
                .iter()
                .filter_map(|one| one.as_str().map(str::to_string))
                .collect(),
            connected: flag(value, "connected"),
            current: flag(value, "current"),
            is_local_app: str_of(value, "subject") == "desktop-bootstrap",
            last_seen: when(value, "lastConnectedAt"),
            expires_at: millis(value, "expiresAt"),
        }
    }

    pub fn can(&self, permission: &str) -> bool {
        self.permissions.iter().any(|one| one == permission)
    }

    /// El nivel de un agente, según sus permisos. Los tres del medio tienen los mismos: `false` dice que
    /// es "alguno de esos". `mcpClientScopes`.
    fn access(&self) -> (Access, bool) {
        if self.can("settings:write") {
            (Access::FullAccess, true)
        } else if self.can("orchestration:operate") {
            (Access::Auto, false)
        } else {
            (Access::ReadOnly, true)
        }
    }
}

impl AccessList {
    fn read(raw: &Value) -> AccessList {
        AccessList {
            sessions: list(&raw["clientSessions"]).map(Session::read).collect(),
            codes: list(&raw["pairingLinks"])
                .map(|one| PendingCode {
                    id: id(one).into(),
                    name: str_of(one, "label").into(),
                    expires_at: millis(one, "expiresAt"),
                })
                .collect(),
        }
    }
}

/// Aplica un aviso de `subscribeAuthAccess`.
fn apply(raw: &mut Value, event: &Value) -> bool {
    let payload = &event["payload"];
    let (field, key) = match str_of(event, "type") {
        "snapshot" => {
            *raw = payload.clone();
            return true;
        }
        "pairingLinkUpserted" | "pairingLinkRemoved" => ("pairingLinks", "id"),
        "clientUpserted" | "clientRemoved" => ("clientSessions", "sessionId"),
        _ => return false,
    };
    let Some(all) = raw[field].as_array_mut() else {
        return false;
    };
    let at = all.iter().position(|one| one[key] == payload[key]);
    match (str_of(event, "type").ends_with("Upserted"), at) {
        (true, Some(at)) => all[at] = payload.clone(),
        (true, None) => all.push(payload.clone()),
        (false, Some(at)) => {
            all.remove(at);
        }
        (false, None) => return false,
    }
    true
}

/// Lee un enlace de emparejamiento de T3 en cualquiera de sus formas: directo (`…/pair#token=…`),
/// hospedado (`?host=…`) o de la app (`t3code://pair?pairingUrl=…`). Con solo una dirección, `None`.
pub fn read_invitation(link: &str) -> Option<Invitation> {
    let link = link.trim();
    if link.starts_with("t3code") {
        let inner = param(link, "pairingUrl")?;
        return (!inner.starts_with("t3code"))
            .then(|| read_invitation(&inner))
            .flatten();
    }
    Some(Invitation {
        code: param(link, "token").filter(|code| !code.is_empty())?,
        url: base_url(&param(link, "host").unwrap_or_else(|| link.into()))?,
    })
}

/// La dirección de un servidor escrita por una persona: sin esquema es `https`, y sin ruta.
pub fn base_url(typed: &str) -> Option<String> {
    let typed = typed.trim().trim_start_matches('/');
    let (scheme, rest) = typed.split_once("://").unwrap_or(("https", typed));
    let scheme = match scheme.to_ascii_lowercase().as_str() {
        "http" | "ws" => "http",
        "https" | "wss" => "https",
        _ => return None,
    };
    let host = rest.split(['/', '?', '#']).next()?;
    let url = format!("{scheme}://{host}");
    // Un usuario adelante disfraza a dónde va: `https://banco.com@otro.com`.
    let fine = !host.contains('@')
        && url
            .parse::<ureq::http::Uri>()
            .is_ok_and(|u| u.host().is_some());
    fine.then_some(url)
}

/// Un parámetro de la consulta o del fragmento.
fn param(link: &str, name: &str) -> Option<String> {
    let (_, tail) = link.split_once(['?', '#'])?;
    tail.split(['?', '#', '&'])
        .filter_map(|pair| pair.split_once('='))
        .find_map(|(key, value)| (key == name).then(|| decode(value)))
}

fn decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        let escaped = (bytes[at] == b'%')
            .then(|| text.get(at + 1..at + 3))
            .flatten()
            .and_then(|hex| u8::from_str_radix(hex, 16).ok());
        out.push(escaped.unwrap_or(bytes[at]));
        at += if escaped.is_some() { 3 } else { 1 };
    }
    String::from_utf8_lossy(&out).into_owned()
}

impl Server {
    /// Las PCs vinculadas a este servidor. El servidor las prueba una por una, así que puede tardar;
    /// no avisa cuando cambian: volver a pedirla al abrir la pantalla.
    pub fn peer_links(&self) -> Result<Vec<PeerLink>, Failure> {
        let found = self.read("peerLinks.list", &json!({}))?;
        Ok(list(&found["links"]).map(PeerLink::read).collect())
    }

    /// Sigue quién puede entrar a este servidor. `wake` se llama desde otro hilo cuando cambia algo.
    pub fn watch_access(
        &self,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> std::io::Result<AccessFeed> {
        let source = Source {
            method: "subscribeAuthAccess",
            input: json!({}),
            apply,
            read: AccessList::read,
        };
        Feed::open(self.link().clone(), source, wake)
    }

    /// Lo mismo, leído una vez.
    pub fn access(&self) -> Result<AccessList, Failure> {
        self.wait_online()?;
        self.watch_access(|| {})
            .ok()
            .and_then(|feed| feed.wait(Duration::from_secs(10), |_| true))
            .map(|found| (*found).clone())
            // Le falta el permiso `access:read`, o se cortó.
            .ok_or_else(|| Failure::not_allowed("This app cannot see who has access."))
    }

    fn mint(&self, body: Value) -> Result<Invite, Failure> {
        let made = self
            .post("/api/auth/pairing-token", &body)
            .map_err(Failure::sealed)?;
        Ok(Invite {
            id: id(&made).into(),
            code: str_of(&made, "credential").into(),
            expires_at: millis(&made, "expiresAt"),
        })
    }

    /// Un código para que otra app (la de un celular) use este servidor, con los mismos permisos que
    /// esta o con los que se elijan. Nunca más de los que tiene esta.
    pub fn invite_app(&self, name: &str, scopes: Option<&[&str]>) -> Result<Invite, Failure> {
        let mut body = json!({ "label": name });
        if let Some(scopes) = scopes {
            body["scopes"] = json!(scopes);
        }
        self.mint(body)
    }

    /// Un código para que otra PC se vincule a este servidor. Sirve **solo** para ese nivel: ni más ni
    /// menos. El servidor no lo muestra en [`AccessList::codes`]: para anularlo, guardar su `id`.
    pub fn invite_computer(&self, access: Access) -> Result<Invite, Failure> {
        self.mint(json!({ "label": "T4 link", "purpose": "peer-link", "access": access.as_str() }))
    }

    /// Anula un código sin usar.
    pub fn cancel_invite(&self, invite: &str) -> Result<(), Failure> {
        self.post("/api/auth/pairing-links/revoke", &json!({ "id": invite }))
            .map(|_| ())
    }

    /// Le quita el acceso a una app o a un agente. La sesión de esta app no se puede.
    pub fn revoke(&self, session: &str) -> Result<(), Failure> {
        self.post("/api/auth/clients/revoke", &json!({ "sessionId": session }))
            .map(|_| ())
    }

    /// Vincula este servidor a otra PC con un código de allá. Sobre una ya vinculada **cambia el nivel
    /// sin cortar**: la sesión vieja se reemplaza por la nueva. Si falla, queda como estaba.
    ///
    /// `urls`, la preferida primero. Tras un [`Failure::Cut`], volver a leer [`Server::peer_links`].
    pub fn link_to(
        &self,
        urls: &[String],
        code: &str,
        access: Access,
    ) -> Result<PeerLink, Failure> {
        let Some((first, others)) = urls.split_first() else {
            return Err(Failure::not_allowed("Enter the other computer's address."));
        };
        let mut payload =
            json!({ "url": first, "pairingCode": code.trim(), "access": access.as_str() });
        if !others.is_empty() {
            payload["alternateUrls"] = json!(others);
        }
        let made = self
            .once("peerLinks.link", &payload)
            .map_err(Failure::sealed)?;
        Ok(PeerLink::read(&made))
    }

    /// Vincula este servidor a otro al que la app también está conectada, sin códigos a la vista.
    /// `urls` son direcciones de `other` a las que este servidor pueda llegar.
    pub fn link_with(
        &self,
        other: &Server,
        urls: &[String],
        access: Access,
    ) -> Result<PeerLink, Failure> {
        let invite = other.invite_computer(access)?;
        self.link_to(urls, &invite.code, access)
            .inspect_err(|_| drop(other.cancel_invite(&invite.id)))
    }

    /// Cambia lo que este servidor puede hacer en una PC vinculada, sin cortar.
    ///
    /// Sin código solo se puede si el enlace ya tiene acceso total, y entonces es para bajarlo. Para lo
    /// demás hace falta permiso de allá: [`Server::link_with`] si la app está conectada a la otra PC, o
    /// un código con [`Server::link_to`].
    pub fn change_access(&self, link: &PeerLink, access: Access) -> Result<PeerLink, Failure> {
        let asked = json!({ "environmentId": link.environment, "access": access.as_str() });
        let made = self
            .once("peerLinks.pairLink", &asked)
            .map_err(Failure::sealed)?;
        if str_of(&made, "type") != "credential" {
            return Err(Failure::NotAllowed(match str_of(&made, "reason") {
                "link_access" => "Changing this needs a code from the other computer.".into(),
                "unreachable" => "The other computer is not reachable.".into(),
                "version" => "The other computer needs a newer T3 Code.".into(),
                _ => "The other computer refused.".to_string(),
            }));
        }
        self.link_to(&link.urls, str_of(&made, "credential"), access)
    }

    /// Un código para que **esta app** se conecte a una PC vinculada, pedido a través del enlace. Solo
    /// con acceso total. Se canjea con [`t3_wire::Session::pair`] contra alguna de las direcciones.
    pub fn code_for_app(&self, environment: &str) -> Result<(Vec<String>, String), Failure> {
        let made = self
            .once(
                "peerLinks.pairClient",
                &json!({ "environmentId": environment }),
            )
            .map_err(Failure::sealed)?;
        if str_of(&made, "type") != "credential" {
            return Err(Failure::not_allowed(match str_of(&made, "reason") {
                "link_access" => "It needs full access to that computer.",
                "unreachable" => "That computer did not answer.",
                "version" => "That computer needs a newer T3 Code.",
                _ => "That computer did not let this app in.",
            }));
        }
        let link = PeerLink::read(&made);
        Ok((link.urls, str_of(&made, "credential").into()))
    }

    /// Corta el enlace. No toca el del otro sentido, si hay.
    pub fn unlink(&self, environment: &str) -> Result<Unlinked, Failure> {
        let done = self.once("peerLinks.unlink", &json!({ "environmentId": environment }))?;
        Ok(match (flag(&done, "removed"), flag(&done, "endedThere")) {
            (false, _) => Unlinked::NotLinked,
            (true, true) => Unlinked::BothSides,
            (true, false) => Unlinked::OnlyHere,
        })
    }
}

/// Lo que se sabe de un servidor al que la app está conectada.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Known {
    pub environment: String,
    pub name: String,
    pub online: bool,
    /// [`Server::peer_links`].
    pub links: Vec<PeerLink>,
    /// [`Server::access`].
    pub access: AccessList,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeviceKind {
    ThisComputer,
    Computer,
    Phone,
    Tablet,
    /// Una app o un navegador en otra computadora.
    App,
    /// Otra herramienta que usa los agentes de esta PC, y que no es una PC vinculada.
    Agent,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeviceStatus {
    Online,
    Offline,
    /// Contesta, pero algo falla: [`PeerLink::error`].
    Failing,
    /// Hay que vincular de nuevo: venció, o allá le quitaron el acceso.
    Expired,
}

/// Lo que ese equipo puede hacer en esta PC.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Incoming {
    /// Para [`Server::revoke`]. `None`: no se encontró la sesión.
    pub session: Option<String>,
    pub access: Access,
    /// `false`: se sabe que puede trabajar, pero no con cuánta libertad.
    pub exact: bool,
}

/// Una fila de la pantalla.
#[derive(Debug, Clone, PartialEq)]
pub struct Device {
    /// El servidor, o la sesión si es una app.
    pub id: String,
    pub name: String,
    pub kind: DeviceKind,
    pub status: DeviceStatus,
    /// Lo que esta PC puede hacer allá.
    pub outgoing: Option<PeerLink>,
    /// Lo que ese equipo puede hacer acá.
    pub incoming: Option<Incoming>,
    pub last_seen: Option<i64>,
    /// Cuándo vence lo primero que vence.
    pub expires_at: Option<i64>,
    /// La app está conectada también a ese servidor: se puede vincular y cambiar permisos sin códigos.
    pub reachable_by_app: bool,
    /// Es la app de T3 de esta misma computadora.
    pub is_local_app: bool,
    /// Dónde se la conoce. Dos filas con una en común son el mismo aparato.
    pub addresses: Vec<String>,
}

/// Con qué nombre se presenta una PC vinculada (`LINK_CLIENT_NAME_PREFIX`).
const LINK_PREFIX: &str = "T3 Code · ";

fn no_links_there(there: &Known) -> bool {
    let all = &there.access.sessions;
    // Con acceso a la lista, al menos está la propia.
    there.online && !all.is_empty() && !all.iter().any(|one| one.name.starts_with(LINK_PREFIX))
}

/// Junta todo en una lista: esta PC primero, después las otras, después las apps. `others` son los
/// demás servidores a los que está conectada la app.
pub fn devices(here: &Known, others: &[Known]) -> Vec<Device> {
    let mut rows = vec![Device {
        id: here.environment.clone(),
        name: here.name.clone(),
        kind: DeviceKind::ThisComputer,
        status: if here.online {
            DeviceStatus::Online
        } else {
            DeviceStatus::Offline
        },
        outgoing: None,
        incoming: None,
        last_seen: None,
        expires_at: None,
        reachable_by_app: true,
        is_local_app: false,
        addresses: Vec::new(),
    }];
    // Las que ya se le asignaron a una PC no se repiten abajo.
    let mut used: Vec<&str> = Vec::new();
    let mut names: Vec<(&str, &str)> = Vec::new();
    for (environment, name) in here
        .links
        .iter()
        .map(|link| (&link.environment, &link.name))
        .chain(others.iter().map(|one| (&one.environment, &one.name)))
    {
        if environment != &here.environment && !names.iter().any(|(known, _)| known == environment)
        {
            names.push((environment, name));
        }
    }
    for (environment, name) in names {
        let known = others.iter().find(|one| one.environment == environment);
        let outgoing = here.links.iter().find(|one| one.environment == environment);
        // Cómo se llama a sí misma, que es como se presenta.
        let own_name = known.map_or(name, |one| &one.name);
        let session = here.access.sessions.iter().find(|one| {
            one.is_agent
                && !used.contains(&one.id.as_str())
                && one.name.strip_prefix(LINK_PREFIX) == Some(own_name)
        });
        used.extend(session.map(|one| one.id.as_str()));
        let back = known.and_then(|one| {
            one.links
                .iter()
                .find(|link| link.environment == here.environment)
        });
        let incoming = match (back.and_then(|link| link.access), session, known) {
            (Some(access), session, _) => Some(Incoming {
                session: session.map(|one| one.id.clone()),
                access,
                exact: true,
            }),
            (None, Some(session), _) => {
                let (access, exact) = session.access();
                Some(Incoming {
                    session: Some(session.id.clone()),
                    access,
                    exact,
                })
            }
            (None, None, _) => None,
        };
        let status = match outgoing {
            Some(link) if link.status == "expired" => DeviceStatus::Expired,
            // Allá ya no hay ninguna PC vinculada: le quitaron el acceso a esta. Nuestro servidor solo
            // prueba si la otra contesta, así que no se entera hasta que lo usa.
            Some(_) if known.is_some_and(no_links_there) => DeviceStatus::Expired,
            Some(link) if link.status == "reachable" && link.error.is_some() => {
                DeviceStatus::Failing
            }
            Some(link) if link.status == "reachable" => DeviceStatus::Online,
            _ if known.is_some_and(|one| one.online) => DeviceStatus::Online,
            _ if session.is_some_and(|one| one.connected) => DeviceStatus::Online,
            _ => DeviceStatus::Offline,
        };
        rows.push(Device {
            id: environment.into(),
            name: name.into(),
            kind: DeviceKind::Computer,
            status,
            last_seen: [
                outgoing.and_then(|link| link.last_seen),
                session.and_then(|one| one.last_seen),
            ]
            .into_iter()
            .flatten()
            .max(),
            expires_at: [
                outgoing.map(|link| link.expires_at),
                session.map(|one| one.expires_at),
            ]
            .into_iter()
            .flatten()
            .min(),
            addresses: (outgoing.iter().flat_map(|link| &link.urls))
                .filter_map(|url| host(url))
                .chain(session.and_then(|one| one.address.clone()))
                .collect(),
            outgoing: outgoing.cloned(),
            incoming,
            reachable_by_app: known.is_some_and(|one| one.online),
            is_local_app: false,
        });
    }
    for session in &here.access.sessions {
        if session.current || used.contains(&session.id.as_str()) {
            continue;
        }
        let linked = session.name.strip_prefix(LINK_PREFIX);
        let (access, exact) = session.access();
        rows.push(Device {
            id: session.id.clone(),
            name: linked.unwrap_or(&session.name).into(),
            kind: match session.device.as_str() {
                // Una PC que se vinculó a esta, sin que esta se haya vinculado a ella.
                _ if session.is_agent && linked.is_some() => DeviceKind::Computer,
                _ if session.is_agent => DeviceKind::Agent,
                "mobile" => DeviceKind::Phone,
                "tablet" => DeviceKind::Tablet,
                _ => DeviceKind::App,
            },
            status: match session.connected {
                true => DeviceStatus::Online,
                false => DeviceStatus::Offline,
            },
            outgoing: None,
            incoming: Some(Incoming {
                session: Some(session.id.clone()),
                access,
                // Una app con permiso de usar los agentes puede elegir cualquier modo.
                exact: exact || !session.is_agent,
            }),
            last_seen: session.last_seen,
            expires_at: Some(session.expires_at),
            reachable_by_app: false,
            is_local_app: session.is_local_app,
            addresses: session.address.iter().cloned().collect(),
        });
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enlaces_pegados() {
        let of = |link: &str| read_invitation(link).map(|found| (found.url, found.code));
        let both = |url: &str, code: &str| Some((url.to_string(), code.to_string()));
        assert_eq!(
            of(" http://pc:3773/pair#token=AB%2DCD "),
            both("http://pc:3773", "AB-CD")
        );
        assert_eq!(of("https://x.y/pair?token=T"), both("https://x.y", "T"));
        assert_eq!(
            of("https://app.t3.codes/pair?host=wss%3A%2F%2Fpc.ts.net%2F&label=x#token=T"),
            both("https://pc.ts.net", "T")
        );
        assert_eq!(
            of("t3code://pair?pairingUrl=http%3A%2F%2Fpc%3A1%2Fpair%23token%3DT"),
            both("http://pc:1", "T")
        );
        for bad in [
            "",
            "pc:3773",
            "https://x/pair",
            "https://x/pair#token=",
            "ftp://x/#token=T",
        ] {
            assert_eq!(of(bad), None, "{bad}");
        }
        assert_eq!(of("https://banco.com@otro.com/pair#token=T"), None);
        assert_eq!(
            base_url("100.64.0.1:3773/x"),
            Some("https://100.64.0.1:3773".into())
        );
    }

    #[test]
    fn los_codigos_no_se_muestran() {
        let invite = Invite {
            id: "i".into(),
            code: "SECRETO".into(),
            expires_at: 1,
        };
        assert!(!format!("{invite:?}").contains("SECRETO"));
        assert_eq!(invite.url("http://pc/"), "http://pc/pair#token=SECRETO");
        let found = read_invitation(&invite.url("http://pc")).unwrap();
        assert!(!format!("{found:?}").contains("SECRETO"));
    }

    #[test]
    fn avisos_de_acceso() {
        let mut raw = Value::Null;
        let session = |id: &str, on: bool| json!({ "sessionId": id, "connected": on });
        let event = |kind: &str, payload: Value| json!({ "type": kind, "payload": payload });
        assert!(!apply(
            &mut raw,
            &event("clientUpserted", session("a", true))
        ));
        assert!(apply(
            &mut raw,
            &event(
                "snapshot",
                json!({ "pairingLinks": [], "clientSessions": [session("a", false)] })
            )
        ));
        assert!(apply(
            &mut raw,
            &event("clientUpserted", session("a", true))
        ));
        assert!(apply(
            &mut raw,
            &event("clientUpserted", session("b", false))
        ));
        assert!(apply(
            &mut raw,
            &event("pairingLinkUpserted", json!({ "id": "p", "label": "L" }))
        ));
        let found = AccessList::read(&raw);
        assert_eq!(
            found
                .sessions
                .iter()
                .map(|s| s.connected)
                .collect::<Vec<_>>(),
            [true, false]
        );
        assert_eq!(found.codes[0].name, "L");
        assert!(apply(
            &mut raw,
            &event("clientRemoved", json!({ "sessionId": "a" }))
        ));
        assert!(!apply(
            &mut raw,
            &event("clientRemoved", json!({ "sessionId": "a" }))
        ));
        assert!(!apply(&mut raw, &event("futuro", json!({}))));
        assert_eq!(AccessList::read(&raw).sessions.len(), 1);
    }

    fn session(id: &str, name: &str, device: &str, scopes: &[&str]) -> Session {
        Session::read(&json!({
            "sessionId": id, "subject": if device == "bot" { "mcp-client" } else { "one-time-token" },
            "client": { "label": name, "deviceType": device }, "scopes": scopes,
            "expiresAt": "2026-01-01T00:00:00Z",
        }))
    }

    fn link(environment: &str, name: &str, access: Access, status: &str) -> PeerLink {
        PeerLink::read(
            &json!({ "environmentId": environment, "label": name, "urls": [],
            "access": access.as_str(), "status": status, "expiresAt": "2026-02-01T00:00:00Z" }),
        )
    }

    #[test]
    fn una_sola_lista_con_los_dos_sentidos() {
        let work = ["orchestration:read", "orchestration:operate"];
        let here = Known {
            environment: "aca".into(),
            name: "Mac".into(),
            online: true,
            links: vec![
                link("b", "Linux", Access::FullAccess, "reachable"),
                link("c", "Vieja", Access::ReadOnly, "expired"),
            ],
            access: AccessList {
                sessions: vec![
                    session("s1", "T3 Code · Linux", "bot", &work),
                    session("s2", "Celu", "mobile", &work),
                    session("s3", "Otra herramienta", "bot", &["orchestration:read"]),
                    session("s4", "T3 Code · Desconocida", "bot", &work),
                    Session {
                        current: true,
                        ..session("s5", "T4", "desktop", &work)
                    },
                ],
                codes: vec![],
            },
        };
        let rows = devices(&here, &[]);
        let short: Vec<_> = rows
            .iter()
            .map(|r| (r.name.as_str(), r.kind, r.status))
            .collect();
        use DeviceKind as K;
        use DeviceStatus as S;
        assert_eq!(
            short,
            [
                ("Mac", K::ThisComputer, S::Online),
                ("Linux", K::Computer, S::Online),
                ("Vieja", K::Computer, S::Expired),
                ("Celu", K::Phone, S::Offline),
                ("Otra herramienta", K::Agent, S::Offline),
                ("Desconocida", K::Computer, S::Offline),
            ]
        );
        // Sin conexión a la otra PC, el nivel de entrada es aproximado.
        let linux = rows[1].incoming.clone().unwrap();
        assert_eq!((linux.session.as_deref(), linux.exact), (Some("s1"), false));
        assert_eq!(
            rows[1].expires_at,
            Some(millis(&json!({ "t": "2026-01-01T00:00:00Z" }), "t"))
        );

        // Con conexión, exacto; y aparece una tercera sin vincular.
        let there = Known {
            environment: "b".into(),
            name: "Linux".into(),
            online: true,
            links: vec![link("aca", "Mac", Access::AutoAcceptEdits, "reachable")],
            ..Known::default()
        };
        let free = Known {
            environment: "d".into(),
            name: "Nueva".into(),
            online: true,
            ..Known::default()
        };
        let rows = devices(&here, &[there, free]);
        let linux = rows[1].incoming.clone().unwrap();
        assert_eq!((linux.access, linux.exact), (Access::AutoAcceptEdits, true));
        assert_eq!(rows[1].status, S::Online);
        let new = rows.iter().find(|row| row.id == "d").unwrap();
        assert!(new.outgoing.is_none() && new.incoming.is_none() && new.reachable_by_app);

        // Allá le quitaron el acceso a esta.
        let mut there = Known {
            environment: "b".into(),
            online: true,
            ..Known::default()
        };
        there.access.sessions = vec![session("x", "T4", "desktop", &work)];
        assert_eq!(devices(&here, &[there.clone()])[1].status, S::Expired);
        there
            .access
            .sessions
            .push(session("y", "T3 Code · Mac", "bot", &work));
        assert_eq!(devices(&here, &[there])[1].status, S::Online);
    }
}
