//! El panel de cambios sin ventana, con un parche inventado y con un servidor de verdad.

use rune::Key;
use rune_kit::diff::Side;

use crate::app::App;
use crate::cambios::{Alcance, Costado, Estado, Menu};
use crate::inventada;
use crate::medir::Banco;
use crate::panel::Contenido;
use crate::pruebas::{clic, cuadros, hay, nueva, tecla};

const PARCHE: &str = "\
diff --git a/src/viejo.rs b/src/movido.rs
similarity index 100%
rename from src/viejo.rs
rename to src/movido.rs
diff --git a/src/uno.rs b/src/uno.rs
index 1111111..2222222 100644
--- a/src/uno.rs
+++ b/src/uno.rs
@@ -4,4 +4,5 @@
 linea 4
-let viejo = 5;
+let nuevo = 5;
+linea nueva
 linea 6
 linea 7
@@ -230,3 +231,3 @@
 linea 230
-linea 231
+linea cambiada
 linea 232
diff --git a/tests/uno.test.ts b/tests/uno.test.ts
new file mode 100644
index 0000000..3333333
--- /dev/null
+++ b/tests/uno.test.ts
@@ -0,0 +1,2 @@
+prueba
+\totra
";

fn abierta() -> Banco {
    let mut rt = nueva(|s| {
        let lado = inventada::variada(s.ahora_ms());
        let mut filas = lado.shelves.iter().flat_map(|e| &e.rows);
        let key = filas.find(|r| r.title == "Notes").unwrap().key.clone();
        s.congelar(std::sync::Arc::new(lado));
        s.poner_activo(key);
        s.hilos[0].carpeta = "/no/existe".into();
    });
    cuadros(&mut rt, 3);
    rt.update(|s, tx| s.alternar_cambios(tx));
    cuadros(&mut rt, 3);
    llega(&mut rt, PARCHE);
    rt
}

fn llega(rt: &mut Banco, parche: &str) {
    rt.update(|s, tx| {
        s.cambios.de_prueba(parche);
        tx.request_poll();
    });
    cuadros(rt, 5);
}

fn texto() -> String {
    let lineas = (1..=240).map(|n| match n {
        5 => "let nuevo = 5;".into(),
        n => format!("linea {n}"),
    });
    lineas.collect::<Vec<_>>().join("\n")
}

fn llega_texto(rt: &mut Banco, texto: &str) {
    rt.update(|s, tx| {
        s.cambios.texto_de_prueba("src/uno.rs", texto);
        tx.request_poll();
    });
    cuadros(rt, 5);
}

fn plegar_todo(rt: &mut Banco, plegado: bool) {
    if rt.state().cambios.todos_plegados() != plegado {
        clic(rt, "cambios-plegar");
        cuadros(rt, 5);
    }
}

fn rutas(s: &App) -> Vec<String> {
    let vistos = s.cambios.a_la_vista();
    vistos.map(|(_, a)| a.stat.path.clone()).collect()
}

#[test]
fn muestra_los_archivos_con_lo_que_cambio() {
    let mut rt = abierta();
    let s = rt.state();
    assert_eq!(s.a_la_vista(), Some(Contenido::Cambios));
    assert_eq!(
        rutas(s),
        ["src/movido.rs", "src/uno.rs", "tests/uno.test.ts"]
    );
    assert_eq!(s.cambios.total(), (5, 2));

    plegar_todo(&mut rt, false);
    for clave in [
        "cambio-1-v5-numero",
        "cambio-1-n5-numero",
        "cambio-1-n6-numero",
        "cambio-2-n2-numero",
    ] {
        assert!(hay(&rt, clave), "falta {clave}");
    }
    let d = &rt.state().cambios.doc.files()[1];
    let lineas = d.hunks[0].lines.iter();
    let palabras: Vec<&str> = lineas
        .flat_map(|l| l.changes.iter().map(|r| &l.text[r.clone()]))
        .collect();
    assert_eq!(palabras, ["viejo", "nuevo"]);

    // Uno solo se pliega y se despliega.
    clic(&mut rt, "cambio-1");
    cuadros(&mut rt, 5);
    assert!(!hay(&rt, "cambio-1-n5-numero") && hay(&rt, "cambio-2-n2-numero"));
    plegar_todo(&mut rt, true);
    assert!(!hay(&rt, "cambio-2-n2-numero"));
}

/// Con "Expanded" en Settings, lo que se recuerda es lo que se plegó a mano.
#[test]
fn de_entrada_pueden_ir_abiertos() {
    let mut rt = abierta();
    let abrir = |rt: &mut Banco, plegados| {
        rt.update(|s, tx| s.preferir(|p| p.diff_files_collapsed = plegados, tx));
        cuadros(rt, 5);
    };
    assert!(!hay(&rt, "cambio-1-n5-numero"));
    abrir(&mut rt, false);
    assert!(hay(&rt, "cambio-1-n5-numero") && hay(&rt, "cambio-2-n2-numero"));
    clic(&mut rt, "cambio-1");
    cuadros(&mut rt, 5);
    assert!(!hay(&rt, "cambio-1-n5-numero") && hay(&rt, "cambio-2-n2-numero"));
    clic(&mut rt, "cambio-1");
    cuadros(&mut rt, 5);
    assert!(hay(&rt, "cambio-1-n5-numero"));
    abrir(&mut rt, true);
    assert!(!hay(&rt, "cambio-2-n2-numero"));
}

#[test]
fn los_dos_lados_muestran_la_linea_de_antes_y_la_de_ahora() {
    let mut rt = abierta();
    plegar_todo(&mut rt, false);
    clic(&mut rt, "cambios-dos");
    cuadros(&mut rt, 5);
    assert!(rt.state().cambios.ajustes.partido);
    // La de contexto está en los dos lados, y un archivo nuevo ocupa todo el ancho.
    for clave in [
        "cambio-1-v4-numero",
        "cambio-1-n4-numero",
        "cambio-1-v5-numero",
        "cambio-1-n5-numero",
    ] {
        assert!(hay(&rt, clave), "falta {clave}");
    }
    let medio = |rt: &Banco, clave: &str| rt.runtime().find(clave).unwrap();
    let (antes, ahora) = (
        medio(&rt, "cambio-1-v5-numero"),
        medio(&rt, "cambio-1-n5-numero"),
    );
    assert_eq!(antes.1, ahora.1);
    let entero = medio(&rt, "cambio-2-n1-numero").0;
    assert!((entero - antes.0).abs() < 20.0 && ahora.0 - antes.0 > 100.0);

    // Se copia el lado que está bajo el puntero.
    assert_eq!(rt.state().cambios.lado, Side::New);
    rt.runtime_mut().pointer_move(antes.0, antes.1);
    cuadros(&mut rt, 2);
    assert_eq!(rt.state().cambios.lado, Side::Old);

    // Sin ajustar, y de vuelta a uno solo.
    clic(&mut rt, "cambios-ajuste");
    cuadros(&mut rt, 5);
    assert!(rt.state().cambios.ajustes.sin_ajuste);
    clic(&mut rt, "cambios-una");
    cuadros(&mut rt, 5);
    assert!(hay(&rt, "cambio-1-n5-numero"));
}

#[test]
fn las_lineas_salteadas_se_abren_con_el_texto_del_archivo() {
    let mut rt = abierta();
    plegar_todo(&mut rt, false);
    let ocultas = |rt: &Banco, hueco| rt.state().cambios.doc.hidden(1, hueco);
    assert_eq!((ocultas(&rt, 0), ocultas(&rt, 1)), (Some(3), Some(222)));
    llega_texto(&mut rt, &texto());
    rt.update(|s, tx| s.abrir_salteadas(1, 0, rune_kit::diff::Expand::Up, tx));
    cuadros(&mut rt, 5);
    assert_eq!(ocultas(&rt, 0).unwrap_or(0), 0);
    assert!(hay(&rt, "cambio-1-n1-numero"));
    // De un hueco grande se abren cien por vez.
    rt.update(|s, tx| s.abrir_salteadas(1, 1, rune_kit::diff::Expand::Down, tx));
    cuadros(&mut rt, 5);
    assert_eq!(ocultas(&rt, 1), Some(122));
}

#[test]
fn el_arbol_lleva_a_cada_archivo_y_las_pruebas_se_esconden() {
    let mut rt = abierta();
    clic(&mut rt, "cambios-arbol");
    cuadros(&mut rt, 5);
    assert!(hay(&rt, "hoja-carpeta-src") && hay(&rt, "hoja-src/uno.rs"));
    rt.update(|s, _| s.plegar_carpeta("src"));
    cuadros(&mut rt, 5);
    assert!(!hay(&rt, "hoja-src/uno.rs"));
    rt.update(|s, _| s.plegar_carpeta("src"));
    cuadros(&mut rt, 5);
    let n = rt.state().cambios.archivos.iter();
    let n = n.clone().position(|a| a.stat.path == "tests/uno.test.ts");
    rt.update(|s, tx| s.ir_a_cambio(n.unwrap(), tx));
    cuadros(&mut rt, 5);
    assert!(hay(&rt, "cambio-2-n1-numero"), "ir a uno plegado lo abre");

    clic(&mut rt, "cambios-pruebas");
    cuadros(&mut rt, 5);
    assert_eq!(rutas(rt.state()), ["src/movido.rs", "src/uno.rs"]);
    assert!(!hay(&rt, "hoja-tests/uno.test.ts"));
    clic(&mut rt, "cambios-pruebas");
    cuadros(&mut rt, 5);
    assert_eq!(rutas(rt.state()).len(), 3);
}

/// Lo que ya estaba abierto o plegado sigue igual cuando llega una lectura nueva.
#[test]
fn una_lectura_nueva_no_pierde_lo_abierto() {
    let mut rt = abierta();
    plegar_todo(&mut rt, true);
    clic(&mut rt, "cambio-1");
    cuadros(&mut rt, 5);
    assert!(hay(&rt, "cambio-1-n6-numero"));
    llega(&mut rt, &PARCHE.replace("linea nueva", "otra linea"));
    assert!(hay(&rt, "cambio-1-n6-numero"));
    assert!(!hay(&rt, "cambio-2-n1-numero"));
    let doc = &rt.state().cambios.doc;
    let en = rune_kit::diff::LineRef::new(Side::New, 6);
    assert_eq!(doc.line_text(1, en), Some("otra linea"));
}

/// Lo salteado que se abrió, y la línea que se está mirando, tampoco se mueven.
#[test]
fn una_lectura_nueva_no_mueve_la_vista() {
    use rune_kit::diff::{Expand, LineRef};
    let mut rt = abierta();
    plegar_todo(&mut rt, false);
    llega_texto(&mut rt, &texto());
    rt.update(|s, tx| s.abrir_salteadas(1, 1, Expand::Down, tx));
    cuadros(&mut rt, 5);
    rt.update(|s, tx| {
        let en = LineRef::new(Side::New, 75);
        s.cambios.doc.state.scroll_to_line(1, en, tx);
    });
    cuadros(&mut rt, 5);
    let igual = |rt: &Banco, f: usize| {
        let c = &rt.state().cambios;
        assert_eq!(c.doc.hidden(f, 1), Some(122));
        rt.runtime()
            .find(&format!("cambio-{f}-n75-numero"))
            .unwrap()
            .1
    };
    let alto = igual(&rt, 1);

    // Aparece otro archivo antes, y después se esconde.
    let otro = "\
diff --git a/a.test.ts b/a.test.ts
new file mode 100644
index 0000000..3333333
--- /dev/null
+++ b/a.test.ts
@@ -0,0 +1,2 @@
+una
+dos
";
    let con_otro = format!("{otro}{PARCHE}");
    rt.update(|s, tx| {
        s.cambios.de_a_partes(&con_otro);
        tx.request_poll();
    });
    cuadros(&mut rt, 5);
    assert_eq!(rutas(rt.state())[2], "src/uno.rs");
    assert_eq!(igual(&rt, 2), alto);
    clic(&mut rt, "cambios-pruebas");
    cuadros(&mut rt, 5);
    assert_eq!(igual(&rt, 1), alto);
    clic(&mut rt, "cambios-pruebas");
    cuadros(&mut rt, 5);
    assert_eq!(igual(&rt, 2), alto);

    // El texto que se vuelve a pedir no abre de más, y si cambió se ve el nuevo.
    llega_texto(&mut rt, &texto());
    igual(&rt, 2);
    llega_texto(&mut rt, &texto().replace("linea 80", "otra 80"));
    assert_eq!(igual(&rt, 2), alto);
    let en = LineRef::new(Side::New, 80);
    let doc = &rt.state().cambios.doc;
    assert_eq!(doc.line_text(2, en), Some("otra 80"));
    llega(&mut rt, PARCHE);
    assert_eq!(igual(&rt, 1), alto);
}

#[test]
fn el_menu_elige_que_comparar_y_escape_lo_cierra() {
    let mut rt = abierta();
    clic(&mut rt, "cambios-alcance");
    cuadros(&mut rt, 5);
    assert_eq!(rt.state().cambios.menu, Some(Menu::Alcance(None)));
    clic(&mut rt, "alcance-commits");
    cuadros(&mut rt, 5);
    let menu = Menu::Alcance(Some(Costado::Commits));
    assert_eq!(rt.state().cambios.menu, Some(menu));
    assert!(hay(&rt, "menu-commits"));
    tecla(&mut rt, Key::Escape);
    cuadros(&mut rt, 5);
    assert!(rt.state().cambios.menu.is_none() && !hay(&rt, "menu-alcance"));

    clic(&mut rt, "cambios-alcance");
    cuadros(&mut rt, 5);
    clic(&mut rt, "alcance-sin-guardar");
    cuadros(&mut rt, 5);
    assert_eq!(rt.state().alcance(), Alcance::SinGuardar);
    assert!(rt.state().cambios.menu.is_none());
    // Lo que se pidió antes de cambiar ya no cuenta.
    assert!(rutas(rt.state()).is_empty());
    rt.update(|s, tx| s.alternar_cambios(tx));
    cuadros(&mut rt, 5);
    assert_ne!(rt.state().a_la_vista(), Some(Contenido::Cambios));
}

/// Contra un servidor de prueba: lo que aparece, cambia y se va de la carpeta del hilo.
#[test]
#[ignore = "necesita un servidor de prueba"]
fn los_cambios_de_la_carpeta_del_hilo() {
    use crate::pruebas::con_servidor::{abrir, abrir_en, casa, esperar, hilos};
    let mut rt = abrir_en(&casa());
    esperar(&mut rt, "los hilos", |rt| !hilos(rt).is_empty());
    // Uno que trabaje en la raíz de un repositorio: lo de más adentro puede estar ignorado.
    let carpeta = hilos(&rt).into_iter().find_map(|key| {
        abrir(&mut rt, &key);
        let carpeta = std::path::PathBuf::from(rt.state().trabaja_en().carpeta);
        carpeta.join(".git").exists().then_some(carpeta)
    });
    let carpeta = carpeta.expect("ningún hilo en un repositorio");
    struct Suyo(std::path::PathBuf);
    impl Drop for Suyo {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }
    let nombre = format!("cambio-de-prueba-{}.txt", std::process::id());
    let suyo = Suyo(carpeta.join(&nombre));
    std::fs::write(&suyo.0, "uno\ndos\n").unwrap();

    rt.update(|s, tx| s.abrir_cambios(tx));
    rt.update(|s, tx| s.elegir_alcance(Alcance::SinGuardar, tx));
    let agrega = |rt: &Banco| {
        let archivos = &rt.state().cambios.archivos;
        let suyo = archivos.iter().find(|a| a.stat.path == nombre);
        suyo.map(|a| a.stat.added)
    };
    esperar(&mut rt, "el archivo nuevo", |rt| agrega(rt) == Some(2));
    rt.update(|s, tx| {
        let n = s.cambios.archivos.iter();
        let n = n.clone().position(|a| a.stat.path == nombre).unwrap();
        s.ir_a_cambio(n, tx);
    });
    let dice = |rt: &Banco, n, texto: &str| {
        let doc = &rt.state().cambios.doc;
        let f = doc.files().iter().position(|d| d.path() == nombre);
        let en = rune_kit::diff::LineRef::new(Side::New, n);
        f.is_some_and(|f| doc.line_text(f, en) == Some(texto))
    };
    esperar(&mut rt, "sus líneas", |rt| dice(rt, 2, "dos"));
    std::fs::write(&suyo.0, "uno\ndos\ntres\n").unwrap();
    // De lo que se cambia por afuera T3 no avisa: para eso está el botón.
    rt.update(|s, tx| s.releer_cambios(tx));
    esperar(&mut rt, "la línea nueva", |rt| dice(rt, 3, "tres"));

    // Contra la rama también está, y hay algún commit o el aviso de que no hay.
    rt.update(|s, tx| s.elegir_alcance(Alcance::Rama, tx));
    esperar(&mut rt, "lo mismo contra la rama", |rt| {
        agrega(rt) == Some(3)
    });
    rt.update(|s, tx| {
        s.alternar_menu_de_cambios(Menu::Alcance(None), tx);
        s.costado_de_alcance(Some(Costado::Commits), tx);
    });
    esperar(&mut rt, "los commits", |rt| {
        rt.state().commits_de_cambios().is_some_and(|r| r.is_ok())
    });
    rt.update(|s, tx| s.cerrar_menu_de_cambios(tx));
    drop(suyo);
    rt.update(|s, tx| s.releer_cambios(tx));
    esperar(&mut rt, "que se vaya", |rt| agrega(rt).is_none());
}

/// Lo que edita el agente aparece mientras sigue trabajando, sin esperar a que termine el turno.
#[test]
#[ignore = "necesita un servidor de prueba con el agente de guion"]
fn lo_que_edita_el_agente_aparece_mientras_trabaja() {
    use crate::pruebas::con_servidor::{abrir, abrir_en, casa, esperar, hilo_de_guion, hilos};
    use t3_actions::{Message, Pending};

    let carpeta = casa().join("repo-de-cambios");
    std::fs::create_dir_all(&carpeta).unwrap();
    let _ = std::fs::remove_file(carpeta.join("editado.txt"));
    let git = |args: &[&str]| {
        let mut g = std::process::Command::new("git");
        g.args(["-c", "user.name=T4", "-c", "user.email=t4@example.com"]);
        assert!(
            g.args(args)
                .current_dir(&carpeta)
                .status()
                .unwrap()
                .success()
        );
    };
    if !carpeta.join(".git").exists() {
        git(&["init", "-q"]);
        git(&["commit", "-q", "--allow-empty", "-m", "inicio"]);
    }
    let (servidor, hilo) = hilo_de_guion(&carpeta);

    let mut rt = abrir_en(&casa());
    let esta = |rt: &Banco| hilos(rt).into_iter().find(|k| *k.thread == *hilo.id);
    esperar(&mut rt, "el hilo en la barra", |rt| esta(rt).is_some());
    let key = esta(&rt).unwrap();
    abrir(&mut rt, &key);
    rt.update(|s, tx| s.abrir_cambios(tx));
    rt.update(|s, tx| s.elegir_alcance(Alcance::SinGuardar, tx));
    esperar(&mut rt, "la carpeta sin cambios", |rt| {
        let c = &rt.state().cambios;
        matches!(c.estado, Estado::Nada(_)) && c.fuente.is_some()
    });

    let pasos = "guion\nespera 1500\nedita editado.txt |  | uno\nespera 5000\nfin";
    let m = Message::new(pasos);
    let p = Pending::message(&hilo.id, &m).unwrap();
    servidor.deliver(p).unwrap();
    esperar(&mut rt, "lo editado", |rt| {
        rutas(rt.state()) == ["editado.txt"]
    });
    let turno = &rt.state().comp.datos.turno;
    assert!(turno.active.is_some(), "el turno ya había terminado");
    esperar(&mut rt, "que termine", |rt| {
        rt.state().comp.datos.turno.active.is_none()
    });
    servidor.archive(&hilo.id).ok();
}
