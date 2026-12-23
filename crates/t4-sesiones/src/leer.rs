//! Leer las cookies de un perfil de Chromium.

use std::fs::{self, DirBuilder};
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use aes::cipher::{BlockDecryptMut, KeyIvInit, block_padding::Pkcs7};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};

use crate::{Falla, base};

/// Las cookies de un perfil, como las pide `Storage.setCookies`. No se imprimen: son sesiones.
#[derive(Default)]
pub struct Cookies {
    pub todas: Vec<Value>,
    /// Las que no se pudieron abrir.
    pub ilegibles: usize,
}

/// Chrome cuenta microsegundos desde 1601.
const DESDE_1601: i64 = 11_644_473_600;
/// Una cookie que dura hasta cerrar el navegador no sobreviviría a la copia: se le pone un plazo.
const PLAZO: i64 = 30 * 24 * 3600;

const CONSULTA: &str = "select host_key, name, value, hex(encrypted_value) as cifrada, path, \
     expires_utc / 1000000 as vence, is_secure, is_httponly, samesite, \
     cast((select value from meta where key = 'version') as integer) as version from cookies";

/// Una carpeta que solo puede abrir esta persona, y que se borra sola.
struct Temporal(PathBuf);

impl Temporal {
    fn nueva() -> io::Result<Self> {
        static CUAL: AtomicU32 = AtomicU32::new(0);
        let n = CUAL.fetch_add(1, Ordering::Relaxed);
        let ahora = SystemTime::now().duration_since(UNIX_EPOCH);
        let ahora = ahora.unwrap_or_default().as_nanos();
        let c = std::env::temp_dir().join(format!("t4-{}-{n}-{ahora}", std::process::id()));
        let mut b = DirBuilder::new();
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut b, 0o700);
        b.create(&c)?;
        Ok(Self(c))
    }
}

impl Drop for Temporal {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Lee las cookies del perfil. Se copia el archivo, así el navegador puede seguir abierto.
pub fn leer(perfil: &Path, clave: &[u8]) -> Result<Cookies, Falla> {
    let base = base(perfil).ok_or_else(|| Falla::Lectura("no cookies file".into()))?;
    let mut falla = String::new();
    // El navegador puede estar escribiendo justo mientras se copia.
    for intento in 0..4 {
        if intento > 0 {
            std::thread::sleep(Duration::from_millis(400));
        }
        match filas(&base) {
            Ok(f) => return Ok(abrir_todas(&f, clave)),
            Err(e) => falla = e,
        }
    }
    Err(Falla::Lectura(falla))
}

fn filas(base: &Path) -> Result<Vec<Value>, String> {
    let dir = Temporal::nueva().map_err(|e| e.to_string())?;
    let copia = dir.0.join("Cookies");
    // Lo que quedó a medio escribir está en el archivo de al lado: SQLite lo deshace con él.
    for al_lado in ["-journal", "-wal"] {
        let mut de = base.as_os_str().to_owned();
        de.push(al_lado);
        match fs::copy(PathBuf::from(de), dir.0.join(format!("Cookies{al_lado}"))) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e.to_string()),
            _ => {}
        }
    }
    fs::copy(base, &copia).map_err(|e| e.to_string())?;
    let correr = |que: &str| {
        let r = Command::new("/usr/bin/sqlite3")
            .args(["-batch", "-init", "/dev/null", "-json"])
            .arg(&copia)
            .arg(que)
            .output()
            .map_err(|e| e.to_string())?;
        match r.status.success() {
            true => Ok(r.stdout),
            false => Err(String::from_utf8_lossy(&r.stderr).trim().to_owned()),
        }
    };
    // Las que valen solo adentro de otro sitio no se pueden pasar como si valieran siempre.
    let sueltas = format!("{CONSULTA} where top_frame_site_key = ''");
    let salida = correr(&sueltas).or_else(|e| match e.contains("no such column") {
        true => correr(CONSULTA),
        false => Err(e),
    })?;
    if salida.trim_ascii().is_empty() {
        return Ok(Vec::new());
    }
    serde_json::from_slice(&salida).map_err(|e| e.to_string())
}

fn abrir_todas(filas: &[Value], clave: &[u8]) -> Cookies {
    let llave = pbkdf2::pbkdf2_hmac_array::<sha1::Sha1, 16>(clave, b"saltysalt", 1003);
    let ahora = SystemTime::now().duration_since(UNIX_EPOCH);
    let ahora = ahora.unwrap_or_default().as_secs() as i64;
    let mut c = Cookies::default();
    for f in filas {
        let vence = f["vence"].as_i64().unwrap_or(0);
        let vence = match vence {
            0 => ahora + PLAZO,
            v => v - DESDE_1601,
        };
        if vence <= ahora {
            continue;
        }
        match valor(f, &llave) {
            Some(v) => c.todas.push(cookie(f, v, vence)),
            None => c.ilegibles += 1,
        }
    }
    c
}

fn valor(f: &Value, llave: &[u8; 16]) -> Option<String> {
    let cifrada = f["cifrada"].as_str().unwrap_or_default();
    if cifrada.is_empty() {
        return Some(f["value"].as_str().unwrap_or_default().to_owned());
    }
    let bytes: Option<Vec<u8>> = (0..cifrada.len() / 2)
        .map(|n| u8::from_str_radix(cifrada.get(2 * n..2 * n + 2)?, 16).ok())
        .collect();
    let bytes = bytes?;
    let cuerpo = bytes.strip_prefix(b"v10")?;
    let abre = cbc::Decryptor::<aes::Aes128>::new(llave.into(), &[b' '; 16].into());
    let mut claro = abre.decrypt_padded_vec_mut::<Pkcs7>(cuerpo).ok()?;
    // Desde la versión 24 adelante va el sitio, para que nadie las cambie de lugar.
    if f["version"].as_i64().unwrap_or(0) >= 24 {
        let sitio = Sha256::digest(f["host_key"].as_str()?.as_bytes());
        claro = claro.strip_prefix(&sitio[..])?.to_vec();
    }
    String::from_utf8(claro).ok()
}

fn cookie(f: &Value, valor: String, vence: i64) -> Value {
    let texto = |c: &str| f[c].as_str().unwrap_or_default().to_owned();
    let si = |c: &str| f[c].as_i64() == Some(1);
    let (sitio, camino) = (texto("host_key"), texto("path"));
    let segura = si("is_secure");
    let mut c = Map::new();
    c.insert("name".into(), texto("name").into());
    c.insert("value".into(), valor.into());
    c.insert("path".into(), camino.into());
    c.insert("secure".into(), segura.into());
    c.insert("httpOnly".into(), si("is_httponly").into());
    c.insert("expires".into(), vence.into());
    let protocolo = if segura { "https" } else { "http" };
    let pelado = sitio.trim_start_matches('.');
    c.insert("url".into(), json!(format!("{protocolo}://{pelado}/")));
    // Sin punto adelante es solo de ese sitio, y decir el dominio la abriría a los de abajo.
    if sitio.starts_with('.') {
        c.insert("domain".into(), sitio.into());
    }
    let mismo = match f["samesite"].as_i64() {
        Some(0) => Some("None"),
        Some(1) => Some("Lax"),
        Some(2) => Some("Strict"),
        _ => None,
    };
    if let Some(m) = mismo {
        c.insert("sameSite".into(), m.into());
    }
    c.into()
}
