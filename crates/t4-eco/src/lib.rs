//! Eco, visto desde T4: qué computadoras hay, qué puede hacer cada una, los pedidos que esperan
//! respuesta, vincular otra, y llegar al T3 de una sin abrirlo a la red.
//!
//! Todo pasa por el programa `eco` instalado y por su puerto de control local, que contestan texto
//! separado por tabuladores (`src/README.md` de Eco, "Owner control endpoint"). Los archivos de Eco
//! no se leen ni se escriben. Lo que no es de todos los días (carpetas, límites, coordinador) sigue
//! en la app de Eco. Sin interfaz.

mod run;
mod tunnel;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;
use std::time::Duration;

pub use read::asks as read_asks;
pub use run::Asking;
pub use tunnel::Tunnel;

const LOCAL: Duration = Duration::from_secs(5);
/// Encontrar a otra que cambió de dirección lleva un par de segundos.
const FAR: Duration = Duration::from_secs(12);
/// Lo que espera Eco a que alguien conteste del otro lado.
const PERSON: Duration = Duration::from_secs(5 * 60 + 10);

/// El permiso entero: archivos, comandos y pantalla, como si estuviera sentado ahí.
const FULL: &str = "--pc";
const WATCH: &str = "--view";

#[derive(Clone, Debug)]
pub struct Eco {
    exe: PathBuf,
    home: PathBuf,
    env: Vec<(String, String)>,
    /// Dónde escucha la que invita, si no es el mismo puerto que acá.
    port: Option<u16>,
}

/// Qué puede hacer una computadora en otra.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Rights {
    pub full: bool,
    pub watch: bool,
    pub folders: Vec<Folder>,
    /// Los agentes que puede usar: `codex`, `claude`, `agy`.
    pub agents: Vec<String>,
    /// Algo de esto se permitió una sola vez: dura hasta que se desconecte.
    pub once: bool,
}

impl Rights {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Folder {
    pub name: String,
    pub write: bool,
    pub run: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Computer {
    pub name: String,
    /// Cómo se la nombra al usarla. `None`: ella puede venir, pero desde acá no se va.
    pub alias: Option<String>,
    pub key: Option<String>,
    /// Dónde contestó la última vez, sin el puerto.
    pub address: Option<String>,
    /// Qué puede hacer en esta. `None`: no puede entrar.
    pub here: Option<Rights>,
}

/// Cómo está Eco en esta computadora.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Look {
    /// Está prendido: las otras pueden llegar a esta.
    pub on: bool,
    pub computers: Vec<Computer>,
}

/// Los pedidos que esperan, y lo que se permitió una sola vez y sigue en uso: la clave y qué.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Now {
    pub asks: Vec<Ask>,
    once: Vec<(String, read::Once)>,
}

/// Cómo está otra.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct There {
    pub address: String,
    pub micros: u64,
    pub rights: Rights,
}

/// Algo que otra pide y espera respuesta. Vence a los cinco minutos.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ask {
    ticket: String,
    pub key: String,
    pub name: String,
    pub what: Want,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Want {
    /// Vincularse. Las dos tienen que mostrar el mismo número. `both`: también en el otro sentido.
    Pair {
        digits: String,
        both: bool,
    },
    Full,
    Watch,
    Folder(Folder),
    /// Los agentes de esta, trabajando en una carpeta de la otra.
    Agents {
        folder: String,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    No,
    Once,
    Always,
}

/// El T3 que corre en otra computadora.
#[derive(Clone, PartialEq, Eq)]
pub struct Remote {
    pub port: u16,
    /// Sirve una vez y vence enseguida.
    pub code: String,
}

impl std::fmt::Debug for Remote {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Remote")
            .field("port", &self.port)
            .finish_non_exhaustive()
    }
}

/// Eco no sabe anular un código solo si sigue siendo ese: entre mirar y anular nadie de acá crea otro.
static INVITING: Mutex<()> = Mutex::new(());

/// Lo que necesita la app de T3 de allá: dónde escucha, y un código para entrar.
///
/// El comando `t3` queda apuntando a una app que se movió o se cambió por otra hasta que se la abre de
/// nuevo: si no anda, se usa la que está corriendo.
const T3: &str = r#"h=${T3CODE_HOME:-$HOME/.t3}
f="$h/userdata/server-runtime.json"
[ -f "$f" ] || { echo "T3 Code is not open there." >&2; exit 3; }
cat "$f"; echo
[ "$1" = code ] || exit 0
set -- auth pairing create --base-dir "$h" --ttl 5m --label T4 --json
PATH="$h/bin:$HOME/.local/bin:/opt/homebrew/bin:/usr/local/bin:$PATH"
command -v t3 >/dev/null && t3 "$@" 2>/dev/null && exit 0
p=$(sed -n 's/.*"pid": *\([0-9][0-9]*\).*/\1/p' "$f")
e=$(readlink "/proc/$p/exe" 2>/dev/null || ps -o comm= -p "$p" 2>/dev/null)
d=$(dirname "$e")
for r in "$d/../Resources" "$d/resources"; do
  [ -f "$r/app.asar" ] || continue
  ELECTRON_RUN_AS_NODE=1 T3CODE_HOME="$h" exec "$e" "$r/app.asar/apps/server/dist/bin.mjs" "$@"
done
echo "T3 Code there could not let this computer in. Open it there and try again." >&2; exit 3"#;

impl Eco {
    /// El que está instalado. `None`: no hay.
    pub fn find() -> Option<Self> {
        let user = PathBuf::from(std::env::var_os("HOME")?);
        let home = std::env::var_os("ECO_HOME").map_or_else(|| user.join(".eco"), PathBuf::from);
        let mut places = vec![
            PathBuf::from("/Applications/Eco.app/Contents/MacOS/eco"),
            user.join("Applications/Eco.app/Contents/MacOS/eco"),
            user.join(".local/bin/eco"),
        ];
        let path = std::env::var_os("PATH").unwrap_or_default();
        places.extend(std::env::split_paths(&path).map(|p| p.join("eco")));
        let exe = places.into_iter().find(|p| p.is_file())?;
        Some(Self::at(exe, home))
    }

    pub fn at(exe: PathBuf, home: PathBuf) -> Self {
        Self {
            exe,
            home,
            env: Vec::new(),
            port: None,
        }
    }

    pub fn exe(&self) -> &Path {
        &self.exe
    }

    /// Una variable más para el programa.
    pub fn with(mut self, name: &str, value: &str) -> Self {
        self.env.push((name.into(), value.into()));
        self
    }

    pub fn inviting_at(mut self, port: u16) -> Self {
        self.port = Some(port);
        self
    }

    /// Para abrir la app de Eco. `None`: se instaló suelto.
    pub fn app(&self) -> Option<&Path> {
        let real = self
            .exe
            .ancestors()
            .find(|p| p.extension().is_some_and(|e| e == "app"));
        real.or_else(|| {
            let known = Path::new("/Applications/Eco.app");
            known.is_dir().then_some(known)
        })
    }

    /// Las computadoras y qué puede hacer cada una acá. No usa la red.
    pub fn look(&self) -> Result<Look, String> {
        let clients = self.home.join("clients");
        let hosts = self.run(&["host", "list"], LOCAL)?;
        let access = self.run(&["access", "list"], LOCAL)?;
        let known = match clients.exists() {
            true => self.run(&["trust", "list", &clients.to_string_lossy()], LOCAL)?,
            false => String::new(),
        };
        let mut keys = HashMap::new();
        for alias in rows(&hosts).filter_map(|r| r.first().copied()) {
            // Una que se agregó a mano puede no tener clave todavía.
            let status = self
                .run(&["--host", alias, "status"], LOCAL)
                .unwrap_or_default();
            if let Some(key) = field(&status, "peer") {
                keys.insert(alias.to_owned(), key);
            }
        }
        let now = self.now();
        let once = now.as_ref().map_or(&[][..], |n| &n.once);
        Ok(Look {
            on: now.is_some(),
            computers: read::computers(&hosts, &keys, &access, &known, once),
        })
    }

    /// Lo que cambia solo. `None`: Eco no está prendido. Es barato: no arranca ningún programa.
    pub fn now(&self) -> Option<Now> {
        let text = run::control(&self.home.join("control"), "status").ok()?;
        Some(Now {
            asks: read::asks(&text),
            once: read::once(&text),
        })
    }

    /// Los pedidos que esperan.
    pub fn asks(&self) -> Option<Vec<Ask>> {
        Some(self.now()?.asks)
    }

    pub fn answer(&self, ask: &Ask, how: Answer) -> Result<(), String> {
        let ticket = &ask.ticket;
        let command = match (&ask.what, how) {
            (Want::Pair { digits, .. }, Answer::No) => format!("deny\t{digits}@{ticket}"),
            (Want::Pair { digits, both }, _) => {
                let role = if *both { "both" } else { "guest" };
                format!("approve\t{digits}@{ticket}\t{role}")
            }
            (Want::Agents { .. }, Answer::No) => format!("reject-agents\t{ticket}"),
            (Want::Agents { .. }, how) => {
                let long = if how == Answer::Once {
                    "once"
                } else {
                    "always"
                };
                format!("allow-agents\t{ticket}\t{long}\tcodex,claude,agy\tusage")
            }
            (_, Answer::No) => format!("reject-share\t{ticket}"),
            (_, Answer::Once) => format!("allow-share\t{ticket}\tonce"),
            (_, Answer::Always) => format!("allow-share\t{ticket}\talways"),
        };
        self.tell(&command).map(drop)
    }

    fn tell(&self, command: &str) -> Result<String, String> {
        let text = run::control(&self.home.join("control"), command)?;
        match text.strip_prefix("error\t") {
            None => Ok(text),
            Some(why) => Err(read::plain(why)),
        }
    }

    /// Le da el permiso entero a otra en esta, o se lo saca todo, también lo que se le permitió una
    /// sola vez y los agentes.
    pub fn allow(&self, computer: &Computer, full: bool) -> Result<(), String> {
        let key = computer.key.as_deref().ok_or("Pair this computer again.")?;
        let role = if full { "trusted" } else { "guest" };
        // Cambiar el papel borra también las carpetas.
        self.run(&["access", "set", key, role], LOCAL)?;
        if full {
            return Ok(());
        }
        self.run(&["access", "view", key, "revoke"], LOCAL)?;
        if let Some(alias) = &computer.alias {
            self.run(&["--host", alias, "agents", "revoke"], LOCAL)?;
        }
        // Con Eco cerrado no hay nadie conectado.
        for end in ["end-once", "end-agents"] {
            let _ = self.tell(&format!("{end}\t{key}"));
        }
        // Eco no saca los agentes de una que ya no se puede nombrar. Decir que sí sería mentir.
        let access = self.run(&["access", "list"], LOCAL)?;
        match rows(&access).any(|r| r[0] == "agents" && r.get(1) == Some(&key)) {
            true => {
                Err("It can still use your agents. Remove this computer to cut that too.".into())
            }
            false => Ok(()),
        }
    }

    /// La olvida en los dos sentidos, de este lado: no puede entrar más, y desde acá no se va.
    pub fn forget(&self, computer: &Computer) -> Result<(), String> {
        if computer.here.is_some() {
            // Dejar de reconocerla corta todo, también lo que no se haya podido sacar.
            let _ = self.allow(computer, false);
            let clients = self.home.join("clients");
            let key = computer.key.as_deref().unwrap_or_default();
            self.run(&["trust", "revoke", &clients.to_string_lossy(), key], LOCAL)?;
        }
        if let Some(alias) = &computer.alias {
            self.run(&["host", "remove", alias], LOCAL)?;
        }
        Ok(())
    }

    /// Si se llega a otra, y qué deja hacer.
    pub fn reach(&self, alias: &str) -> Result<There, String> {
        let route = self.run(&["--host", alias, "--pc", "route"], FAR)?;
        let rights = self.run(&["--host", alias, "--pc", "permissions"], FAR)?;
        let row = rows(&route).next().unwrap_or_default();
        let micros = row.get(2).and_then(|t| t.split(' ').next()?.parse().ok());
        Ok(There {
            address: row.get(1).copied().unwrap_or_default().into(),
            micros: micros.unwrap_or_default(),
            rights: read::there(&rights),
        })
    }

    /// Le pide a otra el permiso entero. Espera hasta que alguien conteste allá; soltarlo lo retira.
    pub fn ask_full(&self, alias: &str) -> Result<Asking, String> {
        self.start(&["--host", alias, "request", FULL], None)
    }

    /// Un código para que otra se vincule con esta, en la misma red. Vence en cinco minutos.
    /// Reemplaza al anterior.
    pub fn invite(&self) -> Result<String, String> {
        let _alone = INVITING.lock();
        self.tell("invite\tcancel")?;
        self.tell("invite\tlan")?;
        let status = self.tell("status")?;
        field(&status, "invite").ok_or_else(|| "Eco did not create a code.".into())
    }

    /// Ese código deja de servir, si nadie creó otro después. A quien ya lo usó y espera respuesta,
    /// lo rechaza.
    pub fn cancel_invite(&self, code: &str) {
        let _alone = INVITING.lock();
        let live = self.tell("status").ok().and_then(|s| field(&s, "invite"));
        if live.as_deref() == Some(code) {
            let _ = self.tell("invite\tcancel");
        }
    }

    /// Usa el código de otra. Espera a que allá acepten: los números a comparar salen en
    /// [`Asking::digits`]. `name` vacío: el que diga ella.
    pub fn join(&self, code: &str, name: &str) -> Result<Asking, String> {
        let port = self.port.map(|p| p.to_string());
        // El puerto va después del nombre: sin uno, el que le habría puesto Eco.
        let name = if name.is_empty() && port.is_some() {
            "pc-1"
        } else {
            name
        };
        let mut args = vec!["join"];
        args.extend(Some(name).filter(|n| !n.is_empty()));
        args.extend(port.as_deref());
        self.start(&args, Some(format!("{code}\n")))
    }

    /// Dónde escucha el T3 de otra, y un código para entrar. Pide el permiso entero.
    pub fn t3(&self, alias: &str) -> Result<Remote, String> {
        let args = [
            "--host",
            alias,
            "--pc",
            "run",
            "--no-stdin",
            "--sh",
            "--",
            T3,
            "code",
        ];
        entry(&self.run(&args, FAR + FAR)?)
    }

    /// Cómo se nombra acá a la que tiene esta clave. Se le puede cambiar el nombre en Eco.
    fn alias_of(&self, key: &str) -> Option<String> {
        let hosts = self.run(&["host", "list"], LOCAL).ok()?;
        let its = |alias: &str| {
            let status = self.run(&["--host", alias, "status"], LOCAL).ok()?;
            Some(field(&status, "peer")? == key)
        };
        let all = read::hosts(&hosts);
        let mut all = all.iter().map(|r| r[0]);
        all.find(|a| its(a) == Some(true)).map(str::to_owned)
    }

    /// Dónde escucha el T3 de otra, o por qué no se puede usar. No crea nada allá.
    pub fn t3_port(&self, alias: &str) -> Result<u16, String> {
        // Si el Eco de allá se abrió de nuevo, preguntar el camino es lo que rehace la conexión:
        // sin esto, lo que sigue se queda esperando en la vieja.
        self.run(&["--host", alias, "--pc", "route"], FAR)?;
        let args = [
            "--host",
            alias,
            "--pc",
            "run",
            "--no-stdin",
            "--sh",
            "--",
            T3,
        ];
        let odd = "T3 Code there answered something unexpected.";
        read::port(self.run(&args, FAR)?.trim()).ok_or_else(|| odd.into())
    }
}

/// Lo mismo, del T3 de esta computadora. Para esto no hace falta Eco. `home`: la de la persona, si es
/// otra.
pub fn t3_here(home: Option<&Path>) -> Result<Remote, String> {
    let mut sh = Command::new("/bin/sh");
    sh.args(["-c", T3, "sh", "code"]);
    if let Some(home) = home {
        sh.env("HOME", home).env_remove("T3CODE_HOME");
    }
    let found = run::launch(sh, None).and_then(|a| a.wait_for(FAR + FAR));
    found
        .and_then(|text| entry(&text))
        .map_err(|why| why.replace(" there", " on this computer"))
}

/// Lo que contesta [`T3`] cuando se le pide un código.
fn entry(text: &str) -> Result<Remote, String> {
    let odd = || "T3 Code there answered something unexpected.".to_owned();
    let (first, rest) = text.trim_start().split_once('\n').ok_or_else(odd)?;
    let code: serde_json::Value = serde_json::from_str(rest).map_err(|_| odd())?;
    Ok(Remote {
        port: read::port(first).ok_or_else(odd)?,
        code: code["credential"].as_str().ok_or_else(odd)?.to_owned(),
    })
}

/// Un código de Eco, por si se pegó uno donde también va el de T3.
pub fn is_code(text: &str) -> bool {
    let text = text.trim().as_bytes();
    let all = |t: &[u8]| t.iter().all(u8::is_ascii_alphanumeric);
    let kind = text.first().is_some_and(|c| b"LWlw".contains(c));
    let whole = match text.len() {
        8 => all(text),
        9 => text[4] == b'-' && all(&text[..4]) && all(&text[5..]),
        _ => false,
    };
    kind && whole
}

fn rows(text: &str) -> impl Iterator<Item = Vec<&str>> {
    text.lines()
        .filter(|l| !l.is_empty())
        .map(|l| l.split('\t').collect())
}

fn field(text: &str, name: &str) -> Option<String> {
    let row = rows(text).find(|r| r[0] == name)?;
    row.get(1)
        .filter(|v| !v.is_empty())
        .map(|v| (*v).to_owned())
}

#[cfg(test)]
mod fake;
mod read;
#[cfg(test)]
mod tests;
