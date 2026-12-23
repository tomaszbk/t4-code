//! La actualización entera, con una app de mentira y sin ventana.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::Duration;

use rune::QuitResponse;
use t4_update::{Feed, public_key, publish, signing_key, version_of};

use crate::actualizar::Paso;
use crate::inventada;
use crate::medir::Banco;
use crate::pruebas::{clic, cuadros, hay, nueva};

struct Casa(PathBuf);

impl Drop for Casa {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

impl Casa {
    fn nueva() -> Self {
        let raiz = std::env::temp_dir().join(format!("t4-actualizar-{}", t3_wire::new_id()));
        std::fs::create_dir_all(&raiz).unwrap();
        Self(raiz)
    }

    fn app(&self, en: &str, version: &str) -> PathBuf {
        let app = self.0.join(en).join("T4.app");
        std::fs::create_dir_all(app.join("Contents/MacOS")).unwrap();
        std::fs::copy("/usr/bin/true", app.join("Contents/MacOS/t4")).unwrap();
        let datos = format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict><key>CFBundleIdentifier</key><string>local.t4</string>
<key>CFBundleExecutable</key><string>t4</string>
<key>CFBundleShortVersionString</key><string>{version}</string></dict></plist>"#
        );
        std::fs::write(app.join("Contents/Info.plist"), datos).unwrap();
        let firma = Command::new("codesign")
            .args(["--force", "--sign", "-"])
            .arg(&app)
            .output()
            .unwrap();
        assert!(firma.status.success(), "{firma:?}");
        app
    }

    fn publicar(&self, version: &str) -> Feed {
        let app = self.app(&format!("armada-{version}"), version);
        let llave = signing_key(&self.0.join("llave")).unwrap();
        let notas = vec!["Una cosa nueva".to_owned()];
        let apk = self.0.join("T4.apk");
        std::fs::write(&apk, "un instalador").unwrap();
        publish(&app, Some(&apk), &self.0.join("versiones"), &llave, notas).unwrap();
        self.fuente()
    }

    fn fuente(&self) -> Feed {
        let llave = signing_key(&self.0.join("llave")).unwrap();
        Feed::new(
            self.0.join("versiones").to_str().unwrap(),
            &public_key(&llave),
        )
        .unwrap()
    }
}

/// La app corriendo desde su paquete, con las versiones de `casa`.
fn corriendo(casa: &Casa, fuente: Feed) -> Banco {
    let app = casa.app("instalada", crate::VERSION);
    let carpeta = casa.0.join("datos");
    nueva(move |s| {
        s.congelar(Arc::new(inventada::variada(s.ahora_ms())));
        s.actualizar.fuente = Some(fuente.clone());
        s.actualizar.paquete = Some(app.clone());
        s.actualizar.carpeta = Some(carpeta.clone());
    })
}

fn hasta(rt: &mut Banco, que: &str, listo: impl Fn(&Paso) -> bool) {
    for _ in 0..300 {
        cuadros(rt, 1);
        if listo(&rt.state().actualizar.paso) {
            return cuadros(rt, 2);
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    panic!("no llegó a {que}: {:?}", rt.state().actualizar.falla);
}

fn cerrar(rt: &mut Banco) -> QuitResponse {
    let mut dijo = QuitResponse::Quit;
    rt.update(|s, tx| dijo = s.pedir_salir(tx));
    cuadros(rt, 2);
    dijo
}

fn version(app: &Path) -> String {
    version_of(app).unwrap().to_string()
}

#[test]
fn se_entera_la_baja_la_pone_y_vuelve_atras() {
    let casa = Casa::nueva();
    let mut rt = corriendo(&casa, casa.publicar("9.0.0"));
    hasta(&mut rt, "enterarse", |p| matches!(p, Paso::Hay(_)));
    clic(&mut rt, "version-nueva");
    hasta(&mut rt, "bajarla", |p| matches!(p, Paso::Lista(..)));
    // Cerrar sin haberlo pedido no la cambia.
    let app = casa.0.join("instalada/T4.app");
    assert_eq!(cerrar(&mut rt), QuitResponse::Quit);
    assert_eq!(version(&app), crate::VERSION);

    clic(&mut rt, "version-nueva");
    assert_eq!(cerrar(&mut rt), QuitResponse::Quit);
    assert_eq!(version(&app), "9.0.0");
    assert_eq!(rt.state().actualizar.abre.as_ref(), Some(&app));
    assert!(!casa.0.join("datos/next").exists());

    // Como si ahora corriera la nueva: ofrece volver, y al volver no insiste con la que se dejó.
    rt.update(|s, _| s.mirar_anterior());
    clic(&mut rt, "ajustes");
    clic(&mut rt, "ajustes-About");
    assert!(hay(&rt, "ajuste-version-anterior"));
    clic(&mut rt, "ajuste-version-anterior");
    assert_eq!(cerrar(&mut rt), QuitResponse::Quit);
    assert_eq!(version(&app), crate::VERSION);
    let omitida = rt.state().actualizar.omitida.clone();
    assert_eq!(omitida.as_deref(), Some(crate::VERSION));
}

#[test]
fn la_que_se_dejo_atras_no_se_ofrece_sola_pero_se_puede_poner() {
    let casa = Casa::nueva();
    let mut rt = corriendo(&casa, casa.publicar("9.0.0"));
    rt.update(|s, _| s.actualizar.omitida = Some("9.0.0".into()));
    hasta(&mut rt, "enterarse", |p| matches!(p, Paso::Hay(_)));
    assert!(!hay(&rt, "version-nueva"));
    clic(&mut rt, "ajustes");
    clic(&mut rt, "ajustes-About");
    clic(&mut rt, "ajuste-version");
    hasta(&mut rt, "bajarla", |p| matches!(p, Paso::Lista(..)));
    assert!(hay(&rt, "version-nueva"));
}

#[test]
fn si_algo_falla_lo_dice_y_la_app_queda_abierta_y_como_estaba() {
    let casa = Casa::nueva();
    let fuente = casa.publicar("9.0.0");
    let zip = casa.0.join("versiones/T4-mac.zip");
    let bueno = std::fs::read(&zip).unwrap();
    std::fs::write(&zip, "nada").unwrap();
    let mut rt = corriendo(&casa, fuente);
    hasta(&mut rt, "enterarse", |p| matches!(p, Paso::Hay(_)));
    clic(&mut rt, "version-nueva");
    hasta(&mut rt, "fallar", |p| matches!(p, Paso::Hay(_)));
    let dice = |rt: &Banco| rt.state().actualizar.dice();
    assert_eq!(dice(&rt), "Download failed for 9.0.0. Click to retry.");

    std::fs::write(&zip, bueno).unwrap();
    clic(&mut rt, "version-nueva");
    hasta(&mut rt, "bajarla", |p| matches!(p, Paso::Lista(..)));
    // La bajada se dañó antes de ponerla.
    let bajada = casa.0.join("datos/next/T4.app/Contents/MacOS/t4");
    std::fs::write(bajada, "otra cosa").unwrap();
    clic(&mut rt, "version-nueva");
    assert_eq!(cerrar(&mut rt), QuitResponse::Defer);
    let app = casa.0.join("instalada/T4.app");
    assert_eq!(version(&app), crate::VERSION);
    assert!(rt.state().actualizar.abre.is_none());
    // Esa no sirve más: el botón la baja de nuevo, y la segunda vez entra.
    assert_eq!(dice(&rt), "Download failed for 9.0.0. Click to retry.");
    clic(&mut rt, "version-nueva");
    hasta(&mut rt, "bajarla otra vez", |p| {
        matches!(p, Paso::Lista(..))
    });

    // Si el problema es dónde está la app, la bajada se guarda para el próximo intento.
    let dejar = |modo: u32| {
        use std::os::unix::fs::PermissionsExt;
        let permisos = std::fs::Permissions::from_mode(modo);
        std::fs::set_permissions(casa.0.join("instalada"), permisos).unwrap();
    };
    dejar(0o555);
    clic(&mut rt, "version-nueva");
    let dijo = cerrar(&mut rt);
    dejar(0o755);
    assert_eq!(dijo, QuitResponse::Defer);
    assert_eq!(dice(&rt), "Install failed for 9.0.0. Click to retry.");
    clic(&mut rt, "version-nueva");
    assert_eq!(cerrar(&mut rt), QuitResponse::Quit);
    assert_eq!(version(&app), "9.0.0");
}

#[test]
fn sin_nada_nuevo_o_sin_paquete_no_molesta() {
    let casa = Casa::nueva();
    let mut rt = corriendo(&casa, casa.publicar(crate::VERSION));
    hasta(&mut rt, "mirar", |p| *p == Paso::AlDia);
    assert!(!hay(&rt, "version-nueva"));

    // No se llega a la carpeta: se dice solo en Settings.
    std::fs::remove_dir_all(casa.0.join("versiones")).unwrap();
    clic(&mut rt, "ajustes");
    clic(&mut rt, "ajustes-About");
    clic(&mut rt, "ajuste-version");
    hasta(&mut rt, "fallar", |p| *p == Paso::Nada);
    assert!(rt.state().actualizar.falla.is_some() && !hay(&rt, "version-nueva"));

    let mut rt = nueva(|s| s.congelar(Arc::new(inventada::variada(s.ahora_ms()))));
    clic(&mut rt, "ajustes");
    clic(&mut rt, "ajustes-About");
    clic(&mut rt, "ajuste-version");
    assert_eq!(rt.state().actualizar.paso, Paso::Nada);
}

/// En el celular no se cierra ni se cambia sola: la pone el sistema, cada vez que se toca.
#[test]
fn en_el_celular_la_instala_el_sistema() {
    use std::sync::Mutex;
    static PEDIDAS: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());
    let casa = Casa::nueva();
    let mut rt = corriendo(&casa, casa.publicar("9.0.0").for_android());
    rt.update(|s, _| {
        s.actualizar.paquete = None;
        s.actualizar.instala = Some(|p| PEDIDAS.lock().unwrap().push(p.into()));
    });
    hasta(&mut rt, "enterarse", |p| matches!(p, Paso::Hay(_)));
    clic(&mut rt, "version-nueva");
    hasta(&mut rt, "bajarla", |p| matches!(p, Paso::Lista(..)));
    let dice = rt.state().actualizar.dice();
    assert_eq!(dice, "Update 9.0.0 downloaded. Tap to install.");
    clic(&mut rt, "version-nueva");
    clic(&mut rt, "version-nueva");
    let pedidas = PEDIDAS.lock().unwrap().clone();
    assert_eq!(pedidas.len(), 2);
    assert_eq!(std::fs::read(&pedidas[0]).unwrap(), b"un instalador");
    assert!(rt.state().actualizar.cambio.is_none());
}

/// `T4_CAPTURAS=carpeta`: el botón de la barra y la fila de Settings, en cada paso.
#[test]
#[ignore = "guarda capturas"]
fn capturas_de_actualizar() {
    use crate::devices_pruebas::guardar_foto;
    let casa = Casa::nueva();
    let fuente = casa.publicar("9.0.0");
    let r = fuente.latest().unwrap();
    let pasos = [
        ("hay", Paso::Hay(r.clone())),
        ("bajando", Paso::Bajando(r.clone(), 0.4)),
        ("lista", Paso::Lista(r, casa.0.clone())),
    ];
    for (nombre, paso) in pasos {
        let mut rt = corriendo(&casa, fuente.clone());
        hasta(&mut rt, "enterarse", |p| matches!(p, Paso::Hay(_)));
        rt.update(|s, _| {
            s.actualizar.anterior = Some("0.1.140".parse().unwrap());
            s.actualizar.paso = paso;
        });
        guardar_foto(&mut rt, &format!("actualizar-{nombre}"));
        clic(&mut rt, "ajustes");
        clic(&mut rt, "ajustes-About");
        guardar_foto(&mut rt, &format!("actualizar-{nombre}-ajustes"));
    }
}

/// `T4_VERSIONES`: la carpeta que arma `tools/publicar.sh`, con la llave al lado. `T4_APP`: una app
/// de verdad, más vieja; se prueba sobre una copia.
#[test]
#[ignore = "necesita una versión publicada"]
fn la_publicada_de_verdad_se_instala_y_se_deshace() {
    let de = |v: &str| PathBuf::from(std::env::var_os(v).unwrap_or_else(|| panic!("falta {v}")));
    let versiones = de("T4_VERSIONES");
    let llave = signing_key(&versiones.with_file_name("llave-de-versiones")).unwrap();
    let fuente = Feed::new(versiones.to_str().unwrap(), &public_key(&llave)).unwrap();
    let casa = Casa::nueva();
    let mut rt = corriendo(&casa, fuente);
    let app = casa.0.join("instalada/T4.app");
    std::fs::remove_dir_all(&app).unwrap();
    let copia = Command::new("ditto").arg(de("T4_APP")).arg(&app).status();
    assert!(copia.unwrap().success());
    let vieja = version(&app);
    hasta(&mut rt, "enterarse", |p| matches!(p, Paso::Hay(_)));
    clic(&mut rt, "version-nueva");
    hasta(&mut rt, "bajarla", |p| matches!(p, Paso::Lista(..)));
    clic(&mut rt, "version-nueva");
    assert_eq!(cerrar(&mut rt), QuitResponse::Quit);
    let nueva = version(&app);
    println!("{vieja} -> {nueva}");
    assert_ne!(nueva, vieja);
    rt.update(|s, tx| s.cambiar_version(crate::actualizar::Cambio::Anterior, tx));
    assert_eq!(cerrar(&mut rt), QuitResponse::Quit);
    assert_eq!(version(&app), vieja);
}
