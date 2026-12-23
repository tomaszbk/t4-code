//! Una versión nueva de T4: enterarse, bajarla, comprobarla y ponerla en el lugar de la que está.
//!
//! Las versiones se publican en una carpeta, de esta computadora o servida por HTTP, con un
//! `latest.json` firmado que dice cuál es la última y la suma del archivo. Quien no tiene la llave no
//! puede hacer pasar otra cosa por una actualización, aunque controle el servidor o la red. Sin
//! interfaz: la app decide cuándo.
//!
//! En Android termina al bajarla: la instala el sistema, que además exige la misma firma.

use std::ffi::OsStr;
use std::fmt;
use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::str::FromStr;
use std::time::Duration;

use ring::digest;
use ring::rand::SystemRandom;
use ring::signature::{ED25519, Ed25519KeyPair, KeyPair, UnparsedPublicKey};
use serde::{Deserialize, Serialize};

/// El nombre del paquete, adentro del archivo y en el disco.
pub const APP: &str = "T4.app";
/// El archivo de cada sistema, siempre con el mismo nombre: el sitio enlaza al de la última versión.
const MAC: &str = "T4-mac.zip";
const ANDROID: &str = "T4-android.apk";
const LATEST: &str = "latest.json";
const MANIFEST_MAX: u64 = 256 * 1024;
const PACKAGE_MAX: u64 = 1024 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Version([u32; 3]);

impl FromStr for Version {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, String> {
        let parts: Option<Vec<u32>> = s.split('.').map(|p| p.parse().ok()).collect();
        match parts.as_deref() {
            Some(&[a, b, c]) => Ok(Self([a, b, c])),
            _ => Err(format!("\"{s}\" is not a version")),
        }
    }
}

impl TryFrom<String> for Version {
    type Error = String;
    fn try_from(s: String) -> Result<Self, String> {
        s.parse()
    }
}

impl From<Version> for String {
    fn from(v: Version) -> Self {
        v.to_string()
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let [a, b, c] = self.0;
        write!(f, "{a}.{b}.{c}")
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Package {
    /// El nombre del archivo, al lado de `latest.json`.
    file: String,
    sha256: String,
    size: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Release {
    pub version: Version,
    #[serde(flatten)]
    mac: Package,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    android: Option<Package>,
    /// Qué cambió, de lo más nuevo a lo más viejo.
    #[serde(default)]
    pub notes: Vec<String>,
}

/// Lo que se firma es el texto tal cual, así que viaja como texto.
#[derive(Serialize, Deserialize)]
struct Signed {
    release: String,
    signature: String,
}

/// De dónde salen las versiones, y con qué llave se comprueban.
#[derive(Clone, Debug)]
pub struct Feed {
    base: String,
    key: Vec<u8>,
    android: bool,
}

impl Feed {
    /// `base`: una carpeta, o una dirección `http(s)://`. `key`: la llave pública, en hexadecimal.
    pub fn new(base: &str, key: &str) -> Result<Self, String> {
        let key = unhex(key).filter(|k| k.len() == 32);
        Ok(Self {
            base: base.trim_end_matches('/').to_owned(),
            key: key.ok_or("The update key is damaged.")?,
            android: cfg!(target_os = "android"),
        })
    }

    /// Como si se corriera en Android.
    pub fn for_android(self) -> Self {
        let android = true;
        Self { android, ..self }
    }

    fn package<'a>(&self, release: &'a Release) -> Result<&'a Package, String> {
        match self.android {
            true => release.android.as_ref(),
            false => Some(&release.mac),
        }
        .ok_or_else(|| format!("{} is not out for Android yet.", release.version))
    }

    pub fn latest(&self) -> Result<Release, String> {
        let mut raw = Vec::new();
        self.open(LATEST)?
            .take(MANIFEST_MAX)
            .read_to_end(&mut raw)
            .map_err(|e| format!("Could not read the list of versions: {e}"))?;
        let damaged = || "The list of versions is damaged.".to_owned();
        let signed: Signed = serde_json::from_slice(&raw).map_err(|_| damaged())?;
        let signature = unhex(&signed.signature).ok_or_else(damaged)?;
        UnparsedPublicKey::new(&ED25519, &self.key)
            .verify(signed.release.as_bytes(), &signature)
            .map_err(|_| "The list of versions is not signed by whoever built this app.")?;
        let release: Release = serde_json::from_str(&signed.release).map_err(|_| damaged())?;
        let package = self.package(&release)?;
        let plain = Path::new(&package.file).file_name() == Some(OsStr::new(&package.file));
        match plain && package.size <= PACKAGE_MAX {
            true => Ok(release),
            false => Err(damaged()),
        }
    }

    /// La baja a `into`, que se vacía antes, y devuelve la app ya comprobada: en Android, el
    /// instalador. `progress` va de 0 a 1.
    pub fn fetch(
        &self,
        release: &Release,
        into: &Path,
        progress: &dyn Fn(f32),
    ) -> Result<PathBuf, String> {
        let disk = |e: io::Error| format!("Could not save the update: {e}");
        remove(into).map_err(disk)?;
        fs::create_dir_all(into).map_err(disk)?;
        let package = self.package(release)?;
        let packed = into.join(&package.file);
        let mut from = self.open(&package.file)?.take(package.size + 1);
        let mut to = fs::File::create(&packed).map_err(disk)?;
        let mut sum = digest::Context::new(&digest::SHA256);
        let (mut done, mut block) = (0u64, vec![0; 256 * 1024]);
        loop {
            let n = from
                .read(&mut block)
                .map_err(|e| format!("The download was cut: {e}"))?;
            if n == 0 {
                break;
            }
            sum.update(&block[..n]);
            to.write_all(&block[..n]).map_err(disk)?;
            done += n as u64;
            progress(done as f32 / package.size.max(1) as f32);
        }
        drop(to);
        if done != package.size || hex(sum.finish().as_ref()) != package.sha256 {
            return Err("The download is incomplete or was changed.".into());
        }
        if self.android {
            return Ok(packed);
        }
        run("ditto", &["-x".as_ref(), "-k".as_ref(), &packed, into])?;
        remove(&packed).map_err(disk)?;
        let app = into.join(APP);
        check(&app)?;
        match version_of(&app)? == release.version {
            true => Ok(app),
            false => Err("The update is not the version it says.".into()),
        }
    }

    fn open(&self, name: &str) -> Result<Box<dyn Read>, String> {
        if !self.base.starts_with("http://") && !self.base.starts_with("https://") {
            let path = Path::new(&self.base).join(name);
            let file = fs::File::open(&path)
                .map_err(|e| format!("Could not open {}: {e}", path.display()))?;
            return Ok(Box::new(file));
        }
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .timeout_connect(Some(Duration::from_secs(10)))
            .timeout_recv_response(Some(Duration::from_secs(20)))
            .timeout_global(Some(Duration::from_secs(15 * 60)))
            .build()
            .into();
        let reply = agent
            .get(format!("{}/{name}", self.base))
            .call()
            .map_err(|e| format!("Could not reach the updates: {e}"))?;
        Ok(Box::new(reply.into_body().into_reader()))
    }
}

/// Entera, sin tocar desde que se firmó, y es T4.
fn check(app: &Path) -> Result<(), String> {
    run("codesign", &["--verify".as_ref(), "--strict".as_ref(), app])
        .map_err(|_| "The app inside the update is damaged.".to_owned())?;
    match plist(app, "CFBundleIdentifier")?.as_str() {
        "local.t4" => Ok(()),
        _ => Err("The update is not T4.".into()),
    }
}

pub fn version_of(app: &Path) -> Result<Version, String> {
    plist(app, "CFBundleShortVersionString")?.parse()
}

fn plist(app: &Path, key: &str) -> Result<String, String> {
    let file = app.join("Contents/Info.plist");
    let args = ["-extract", key, "raw", "-o", "-"].map(Path::new);
    run("plutil", &[&args[..], &[&file]].concat())
}

/// El paquete desde el que corre `exe`, si está en uno.
pub fn bundle_of(exe: &Path) -> Option<PathBuf> {
    let app = exe.parent()?.parent()?.parent()?;
    (app.extension() == Some(OsStr::new("app")) && exe.parent()?.ends_with("Contents/MacOS"))
        .then(|| app.to_owned())
}

/// Si la que se bajó sigue entera.
pub fn is_whole(app: &Path) -> bool {
    check(app).is_ok()
}

/// Pone `new` en el lugar de `app` y deja la que estaba en `kept`. `new` puede ser la misma `kept`:
/// así se vuelve atrás. Si algo falla, las dos quedan como estaban. Aunque se corte la luz en el
/// medio, siempre hay una app entera en `app`: el cambio es un solo paso para el disco.
pub fn swap(app: &Path, new: &Path, kept: &Path) -> Result<(), String> {
    let fail = |e: io::Error| format!("Could not replace {}: {e}", app.display());
    // Si se llega por un enlace, lo que se cambia es la app.
    let app = &app.canonicalize().map_err(fail)?;
    let _lock = lock(kept)?;
    settle(app, kept);
    check(new)?;
    let (incoming, keeping) = beside(app, kept)?;
    let clean = || [&incoming, &keeping].map(|left| remove(left));
    for left in clean() {
        left.map_err(fail)?;
    }
    let result = (|| {
        copy(new, &incoming)?;
        // Otra T4 puede haber empezado a bajar encima mientras se copiaba.
        check(&incoming)?;
        copy(app, &keeping)?;
        // Poner la misma otra vez no borra la anterior.
        let another = version_of(app).ok() != version_of(&incoming).ok();
        let had = kept.exists();
        if another {
            place(&keeping, kept).map_err(fail)?;
        }
        if let Err(e) = exchange(&incoming, app) {
            match (another, had) {
                (true, true) => exchange(&keeping, kept).map_err(fail)?,
                (true, false) => remove(kept).map_err(fail)?,
                _ => {}
            }
            return Err(fail(e));
        }
        Ok(())
    })();
    let _ = clean();
    result
}

/// Si la vez anterior se cortó justo después de guardar la que estaba y antes de poner la nueva, la
/// guardada quedó igual a la app: vuelve la que había. Se llama al abrir.
pub fn recover(app: &Path, kept: &Path) {
    if kept.with_extension("new").exists()
        && let Ok(_lock) = lock(kept)
    {
        settle(app, kept);
    }
}

fn settle(app: &Path, kept: &Path) {
    let keeping = kept.with_extension("new");
    let version = |app: &Path| version_of(app).ok();
    if version(kept).is_some()
        && version(kept) == version(app)
        && version(&keeping) != version(app)
        && check(&keeping).is_ok()
    {
        let _ = exchange(&keeping, kept);
    }
}

/// Dos T4 abiertas no la cambian a la vez. Se suelta solo al terminar.
fn lock(kept: &Path) -> Result<fs::File, String> {
    let fail = |e: io::Error| format!("Could not save the previous app: {e}");
    let data = kept
        .parent()
        .ok_or("The previous app is not in a folder.")?;
    fs::create_dir_all(data).map_err(fail)?;
    let lock = fs::File::create(data.with_extension("lock")).map_err(fail)?;
    match lock.try_lock() {
        Ok(()) => Ok(lock),
        Err(_) => Err("Another T4 is already being updated.".into()),
    }
}

/// Donde se arman las copias, al lado de donde van: cambiar un nombre es de un solo paso dentro del
/// mismo disco. Lo que haya quedado de una vez que se cortó se borra.
fn beside(app: &Path, kept: &Path) -> Result<(PathBuf, PathBuf), String> {
    let folder = app.parent().ok_or("The app is not in a folder.")?;
    Ok((folder.join(".T4-new.app"), kept.with_extension("new")))
}

/// `a` pasa a estar donde estaba `b`, y al revés, sin un momento en el que falte alguna.
fn exchange(a: &Path, b: &Path) -> io::Result<()> {
    use rustix::fs::{CWD, RenameFlags, renameat_with};
    Ok(renameat_with(CWD, a, CWD, b, RenameFlags::EXCHANGE)?)
}

fn place(from: &Path, to: &Path) -> io::Result<()> {
    match to.exists() {
        true => exchange(from, to),
        false => fs::rename(from, to),
    }
}

fn copy(from: &Path, to: &Path) -> Result<(), String> {
    run("ditto", &["--clone".as_ref(), from, to])?;
    // Sin lugar en el disco, `ditto` copia lo que entra y dice que salió bien.
    match same(from, to) {
        Ok(true) => Ok(()),
        Ok(false) => Err("Could not copy the app. The disk may be full.".into()),
        Err(e) => Err(format!("Could not copy the app: {e}")),
    }
}

fn same(a: &Path, b: &Path) -> io::Result<bool> {
    let (of_a, of_b) = (fs::symlink_metadata(a)?, fs::symlink_metadata(b));
    let of_b = match of_b {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(false),
        other => other?,
    };
    if of_a.file_type() != of_b.file_type() || of_a.permissions() != of_b.permissions() {
        return Ok(false);
    }
    if of_a.is_symlink() {
        return Ok(fs::read_link(a)? == fs::read_link(b)?);
    }
    if of_a.is_file() {
        return Ok(of_a.len() == of_b.len() && fs::read(a)? == fs::read(b)?);
    }
    if fs::read_dir(a)?.count() != fs::read_dir(b)?.count() {
        return Ok(false);
    }
    for entry in fs::read_dir(a)? {
        let name = entry?.file_name();
        if !same(&a.join(&name), &b.join(&name))? {
            return Ok(false);
        }
    }
    Ok(true)
}

/// Abre `app` cuando termine el proceso `pid`. No espera.
pub fn open_after(pid: u32, app: &Path, env: &[(&str, String)]) -> io::Result<()> {
    use std::os::unix::process::CommandExt;
    let mut open = Command::new("/bin/sh");
    open.arg("-c")
        .arg(r#"p=$1; shift; while kill -0 "$p" 2>/dev/null; do sleep 0.1; done; exec /usr/bin/open -n "$@""#)
        .arg("t4-update")
        .arg(pid.to_string())
        .arg(app);
    for (name, value) in env {
        open.arg("--env").arg(format!("{name}={value}"));
    }
    open.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()
        .map(drop)
}

fn remove(path: &Path) -> io::Result<()> {
    let result = match fs::symlink_metadata(path) {
        Ok(m) if m.is_dir() => fs::remove_dir_all(path),
        Ok(_) => fs::remove_file(path),
        Err(e) => Err(e),
    };
    match result {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        other => other,
    }
}

fn run(program: &str, args: &[&Path]) -> Result<String, String> {
    let out = Command::new(Path::new("/usr/bin").join(program))
        .args(args)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("Could not run {program}: {e}"))?;
    match out.status.success() {
        true => Ok(String::from_utf8_lossy(&out.stdout).trim().to_owned()),
        false => Err(format!(
            "{program} failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        )),
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn unhex(s: &str) -> Option<Vec<u8>> {
    let s = s.as_bytes();
    let digit = |b: u8| (b as char).to_digit(16);
    s.len().is_multiple_of(2).then_some(())?;
    s.chunks(2)
        .map(|c| Some((digit(c[0])? * 16 + digit(c[1])?) as u8))
        .collect()
}

/// La llave con la que se firma. Si no existe, se crea; solo la puede leer quien la creó.
pub fn signing_key(path: &Path) -> Result<Ed25519KeyPair, String> {
    use std::os::unix::fs::OpenOptionsExt;
    if !path.exists() {
        let new = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new())
            .map_err(|_| "Could not make a key.")?;
        fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(path)
            .and_then(|mut f| f.write_all(new.as_ref()))
            .map_err(|e| format!("Could not save the key: {e}"))?;
    }
    let raw = fs::read(path).map_err(|e| format!("Could not read the key: {e}"))?;
    Ed25519KeyPair::from_pkcs8(&raw).map_err(|_| "The key is damaged.".into())
}

pub fn public_key(key: &Ed25519KeyPair) -> String {
    hex(key.public_key().as_ref())
}

/// Deja `app` en la carpeta de versiones, con la de Android si la hay, y la anuncia. Lo último que
/// cambia es el anuncio: quien llegue en el medio ve que la suma no da y no la pone.
pub fn publish(
    app: &Path,
    android: Option<&Path>,
    folder: &Path,
    key: &Ed25519KeyPair,
    notes: Vec<String>,
) -> Result<Release, String> {
    let disk = |e: io::Error| format!("Could not publish: {e}");
    check(app)?;
    let version = version_of(app)?;
    fs::create_dir_all(folder).map_err(disk)?;
    let partial = folder.join(format!(".{MAC}.new"));
    remove(&partial).map_err(disk)?;
    let args = ["-c", "-k", "--keepParent"].map(Path::new);
    run("ditto", &[&args[..], &[app, &partial]].concat())?;
    // Lo mismo que al copiar: un archivo cortado no se anuncia.
    run("unzip", &["-tqq".as_ref(), &partial])?;
    let place = |from: &Path, file: &str| {
        let bytes = fs::read(from)?;
        fs::rename(from, folder.join(file))?;
        Ok(Package {
            file: file.into(),
            sha256: hex(digest::digest(&digest::SHA256, &bytes).as_ref()),
            size: bytes.len() as u64,
        })
    };
    let mac = place(&partial, MAC).map_err(disk)?;
    let android = android.map(|apk| {
        let partial = folder.join(format!(".{ANDROID}.new"));
        fs::copy(apk, &partial)?;
        place(&partial, ANDROID)
    });
    let release = Release {
        version,
        mac,
        android: android.transpose().map_err(disk)?,
        notes,
    };
    let text = serde_json::to_string(&release).map_err(|e| e.to_string())?;
    let signed = Signed {
        signature: hex(key.sign(text.as_bytes()).as_ref()),
        release: text,
    };
    let latest = folder.join(format!(".{LATEST}.new"));
    let text = serde_json::to_vec_pretty(&signed).map_err(|e| e.to_string())?;
    fs::write(&latest, text).map_err(disk)?;
    fs::rename(&latest, folder.join(LATEST)).map_err(disk)?;
    Ok(release)
}

#[cfg(test)]
mod tests;
