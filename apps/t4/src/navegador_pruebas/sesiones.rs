//! Traer las sesiones de un Chrome inventado al Chromium del servidor de prueba. El navegador y el
//! Llavero de la persona no se tocan.
//!
//!     T4_HOME=… cargo test -p t4 -- --ignored trae_las_sesiones

use std::path::{Path, PathBuf};
use std::process::Command;

use t4_sesiones::Falla;

use super::con_servidor::Prueba;
use super::sitio::servir;

struct Casa(PathBuf);

impl Drop for Casa {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Un perfil con una sola cookie, para la página de prueba.
fn perfil(chrome: &Path, carpeta: &str, nombre: &str, valor: &str) {
    let red = chrome.join(carpeta).join("Network");
    std::fs::create_dir_all(&red).unwrap();
    let que = format!(
        "create table meta(key text, value text); insert into meta values('version','24');
         create table cookies(host_key text, name text, value text, encrypted_value blob, path text,
         expires_utc integer, is_secure integer, is_httponly integer, samesite integer,
         top_frame_site_key text);
         insert into cookies values('127.0.0.1','{nombre}','{valor}',X'','/',0,0,1,1,'');"
    );
    let r = Command::new("/usr/bin/sqlite3")
        .arg(red.join("Cookies"))
        .arg(que)
        .status();
    assert!(r.unwrap().success());
}

fn foto(p: &mut Prueba, nombre: &str) {
    let Some(carpeta) = std::env::var_os("T4_CAPTURAS").map(PathBuf::from) else {
        return;
    };
    for (tema, oscuro) in [("claro", false), ("oscuro", true)] {
        p.rt.update(|s, _| s.forzado = Some(oscuro));
        p.correr(0.4);
        let f = p.rt.read_rgba_buffer().unwrap();
        let png = rune::image::encode_png_rgba8(f.width, f.height, &f.bytes).unwrap();
        std::fs::write(carpeta.join(format!("sesiones-{nombre}-{tema}.png")), png).unwrap();
    }
}

fn t4_datos(link: &t3_wire::Client) -> PathBuf {
    crate::sesiones::carpeta_de_t3(link).unwrap()
}

fn traer(p: &mut Prueba, cual: &str) {
    p.clic("traer-sesiones");
    p.hasta_app("los navegadores", |rt| {
        rt.state().nav.sesiones.hay.is_some()
    });
    p.correr(0.2);
    p.clic(cual);
}

#[test]
#[ignore = "necesita el servidor de prueba"]
fn trae_las_sesiones_de_otro_navegador() {
    let casa = Casa(std::env::temp_dir().join(format!("t4-soporte-{}", t3_wire::new_id())));
    let chrome = casa.0.join("Google/Chrome");
    perfil(&chrome, "Default", "a", "ana");
    perfil(&chrome, "Profile 1", "b", "beto");
    std::fs::write(
        chrome.join("Local State"),
        r#"{"profile":{"info_cache":{"Default":{"name":"Personal"},"Profile 1":{"name":"Work"}}}}"#,
    )
    .unwrap();
    let mut p = Prueba::nueva();
    let link = p.link();
    t3_wire::preview::clear_profile(&link, t3_wire::preview::PROFILE).unwrap();
    let soporte = casa.0.clone();
    p.rt.update(|s, tx| {
        s.nav.sesiones.soporte = soporte;
        s.abrir_panel(true, tx);
    });
    // Sin una página a la vista no hay botón.
    p.correr(0.2);
    assert!(!p.hay("traer-sesiones"));
    let base = servir();
    // Una copia que quedó por la mitad se borra con la siguiente.
    let datos = t4_datos(&link);
    let resto = datos.join("server-browser/t4-a-medias-x");
    std::fs::create_dir_all(&resto).unwrap();
    p.abrir(&format!("{base}/quien"));
    p.dice("nadie");

    // Si macOS no da la clave no se toca nada.
    let antes = p.tab().tab_id;
    traer(&mut p, "sesiones-de-0");
    p.hasta_app("el aviso", |rt| !rt.state().nav.carteles.is_empty());
    assert_eq!(p.avisos(), [Falla::SinPermiso.to_string()]);
    assert_eq!(p.tab().tab_id, antes);

    p.rt.update(|s, _| {
        s.nav.carteles.clear();
        s.nav.sesiones.clave = |_| Ok(b"inventada".to_vec());
    });
    p.clic("traer-sesiones");
    p.correr(0.6);
    foto(&mut p, "menu");
    p.clic("sesiones-de-0");
    p.dice("a=ana");
    p.hasta_app("el aviso", |rt| !rt.state().nav.carteles.is_empty());
    assert_eq!(p.avisos(), ["Sign-ins copied from Chrome"]);
    assert_ne!(p.tab().tab_id, antes);
    foto(&mut p, "despues");

    // Las de otro perfil se suman a las que ya estaban.
    traer(&mut p, "sesiones-de-1");
    p.hasta("las dos", |p| {
        p.tab()
            .is_some_and(|t| t.nav_status.title.contains("b=beto"))
    });
    assert!(p.titulo().contains("a=ana"), "{}", p.titulo());

    // Una pestaña nueva también entra.
    p.abrir(&format!("{base}/quien"));
    p.hasta("la nueva", |p| {
        p.tab()
            .is_some_and(|t| t.nav_status.title.contains("b=beto"))
    });
    let armados = std::fs::read_dir(datos.join("server-browser")).unwrap();
    let nombres = armados.flatten().map(|e| e.file_name());
    assert!(
        !nombres
            .into_iter()
            .any(|n| n.to_string_lossy().starts_with("t4-"))
    );
    let quedan = std::fs::read_dir(std::env::temp_dir()).unwrap().flatten();
    let marca = format!("t4-{}-", std::process::id());
    let quedan = quedan.filter(|e| e.file_name().to_string_lossy().starts_with(&marca));
    assert_eq!(quedan.count(), 0, "quedó una copia de las cookies");
}
