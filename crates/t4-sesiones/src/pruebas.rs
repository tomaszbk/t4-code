//! Con un Chrome inventado: nunca con el de la persona, ni con su Llavero.

use std::path::{Path, PathBuf};
use std::process::Command;

use aes::cipher::{BlockEncryptMut, KeyIvInit, block_padding::Pkcs7};
use serde_json::Value;
use sha2::{Digest, Sha256};

use super::*;

const CLAVE: &[u8] = b"una clave inventada";

struct Casa(PathBuf);

impl Casa {
    fn nueva(nombre: &str) -> Self {
        let c = std::env::temp_dir().join(format!("t4-sesiones-{}-{nombre}", std::process::id()));
        let _ = fs::remove_dir_all(&c);
        fs::create_dir_all(&c).unwrap();
        Self(c)
    }
}

impl Drop for Casa {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn cifrar(sitio: &str, valor: &str) -> String {
    let llave = pbkdf2::pbkdf2_hmac_array::<sha1::Sha1, 16>(CLAVE, b"saltysalt", 1003);
    let mut claro = Sha256::digest(sitio.as_bytes()).to_vec();
    claro.extend(valor.as_bytes());
    let cierra = cbc::Encryptor::<aes::Aes128>::new(&llave.into(), &[b' '; 16].into());
    let mut todo = b"v10".to_vec();
    todo.extend(cierra.encrypt_padded_vec_mut::<Pkcs7>(&claro));
    todo.iter().map(|b| format!("{b:02x}")).collect()
}

fn sql(base: &Path, que: &str) {
    fs::create_dir_all(base.parent().unwrap()).unwrap();
    let r = Command::new("/usr/bin/sqlite3").arg(base).arg(que).output();
    let r = r.unwrap();
    assert!(r.status.success(), "{}", String::from_utf8_lossy(&r.stderr));
}

/// Un perfil con una cookie de cada clase.
fn perfil(carpeta: &Path) {
    let fila = |sitio: &str, nombre: &str, valor: &str, vence: i64, mismo: i32, adentro: &str| {
        format!(
            "insert into cookies values('{sitio}','{nombre}','',X'{}','/',{},1,1,{mismo},'{adentro}');",
            cifrar(sitio, valor),
            match vence {
                0 => 0,
                v => (v + 11_644_473_600) * 1_000_000,
            }
        )
    };
    let lejos = 4_000_000_000;
    let mut q = String::from(
        "create table meta(key text, value text); insert into meta values('version','24');\
         create table cookies(host_key text, name text, value text, encrypted_value blob, path text,\
         expires_utc integer, is_secure integer, is_httponly integer, samesite integer,\
         top_frame_site_key text);",
    );
    q += &fila("ejemplo.test", "sesion", "ñandú 1", lejos, 1, "");
    q += &fila(".ejemplo.test", "todo", "2", 0, 0, "");
    q += &fila("viejo.test", "vencida", "3", 1000, 1, "");
    q += &fila("marco.test", "adentro", "4", lejos, 0, "https://otro.test");
    // Una cambiada de sitio y una de otra clase no se abren.
    q += &format!(
        "insert into cookies values('malo.test','x','',X'{}','/',0,1,1,1,'');",
        cifrar("bueno.test", "5")
    );
    q += "insert into cookies values('malo.test','y','',X'763230616263','/',0,1,1,1,'');";
    q += "insert into cookies values('claro.test','z','6',X'','/',0,0,0,-1,'');";
    sql(&carpeta.join("Network/Cookies"), &q);
}

fn cual<'a>(c: &'a Cookies, nombre: &str) -> &'a Value {
    c.todas.iter().find(|c| c["name"] == nombre).unwrap()
}

#[test]
fn encuentra_los_perfiles_con_su_nombre() {
    let casa = Casa::nueva("perfiles");
    let chrome = casa.0.join("Google/Chrome");
    perfil(&chrome.join("Default"));
    perfil(&chrome.join("Profile 2"));
    // Sin cookies no hay nada que copiar.
    fs::create_dir_all(chrome.join("Profile 3")).unwrap();
    let estado = r#"{"profile":{"info_cache":{"Default":{"name":"Personal"},"Profile 2":{"name":"Trabajo"}}}}"#;
    fs::write(chrome.join("Local State"), estado).unwrap();
    perfil(&casa.0.join("com.operasoftware.Opera"));
    let hay: Vec<(&str, String)> = origenes(&casa.0)
        .into_iter()
        .map(|o| (o.navegador, o.perfil))
        .collect();
    assert_eq!(
        hay,
        [
            ("Chrome", "Personal".into()),
            ("Chrome", "Trabajo".into()),
            ("Opera", "Default".into())
        ]
    );
}

#[test]
fn abre_las_cookies_y_deja_las_que_no_sirven() {
    let casa = Casa::nueva("leer");
    perfil(&casa.0);
    let c = leer(&casa.0, CLAVE).unwrap();
    assert_eq!((c.todas.len(), c.ilegibles), (3, 2));
    let s = cual(&c, "sesion");
    assert_eq!(s["value"], "ñandú 1");
    assert_eq!(s["url"], "https://ejemplo.test/");
    assert!(s["domain"].is_null());
    assert_eq!(
        (&s["sameSite"], &s["httpOnly"]),
        (&"Lax".into(), &true.into())
    );
    assert_eq!(s["expires"], 4_000_000_000_i64);
    // La que dura hasta cerrar el navegador queda con un plazo.
    let t = cual(&c, "todo");
    assert_eq!(t["domain"], ".ejemplo.test");
    assert!(t["expires"].as_i64().unwrap() > 1_700_000_000);
    let z = cual(&c, "z");
    assert_eq!(
        (&z["value"], &z["url"]),
        (&"6".into(), &"http://claro.test/".into())
    );
    assert!(z["sameSite"].is_null());
    // Con otra clave no se abre ninguna de las cifradas.
    let c = leer(&casa.0, b"otra").unwrap();
    assert_eq!((c.todas.len(), c.ilegibles), (1, 4));
}

/// `T4_CHROMIUM` es el `chrome-headless-shell` que baja T3.
#[test]
#[ignore = "necesita el Chromium de T3"]
fn carga_un_perfil_y_lo_vuelve_a_leer() {
    let programa = PathBuf::from(std::env::var_os("T4_CHROMIUM").expect("falta T4_CHROMIUM"));
    let casa = Casa::nueva("llenar");
    perfil(&casa.0.join("de"));
    let destino = casa.0.join("t4");
    let mut c = leer(&casa.0.join("de"), CLAVE).unwrap();
    // Una que Chromium rechaza no arrastra a las demás.
    c.todas
        .push(serde_json::json!({ "name": "mala", "value": "x" }));
    assert_eq!(llenar(&programa, &destino, &c.todas), Ok(3));
    let quedo = las_de_antes(&destino);
    assert_eq!((quedo.todas.len(), quedo.ilegibles), (3, 0));
    assert_eq!(cual(&quedo, "sesion")["value"], "ñandú 1");
    assert_eq!(cual(&quedo, "todo")["domain"], ".ejemplo.test");
    // Lo que ya había se conserva al cargar de nuevo.
    let otra = casa.0.join("t4-otra");
    assert_eq!(llenar(&programa, &otra, &quedo.todas), Ok(3));
    assert_eq!(llenar(&programa, &otra, &[]), Err(Falla::Nada));
    assert_eq!(
        llenar(Path::new("/no/hay"), &otra, &quedo.todas)
            .map_err(|e| matches!(e, Falla::Chromium(_))),
        Err(true)
    );
}
