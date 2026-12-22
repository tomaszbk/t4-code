//! El panel de archivos sin ventana, con una carpeta inventada y con un servidor de verdad.

use std::fs;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use rune::{Key, QuitReason, QuitResponse};

use crate::app::App;
use crate::archivos::Archivo;
use crate::carpeta::{BUSCAR, CODIGO, Que, desde};
use crate::carpeta_ver::clave;
use crate::inventada;
use crate::medir::Banco;
use crate::panel::Contenido;
use crate::pruebas::con_servidor::{abrir, abrir_en, casa, de, esperar, hilo_de_guion, orden};
use crate::pruebas::{clic, cuadros, hay, nueva, tecla};

const CARPETA: &str = "/no/existe";

/// Un hilo abierto que trabaja en [`CARPETA`].
fn en_la_carpeta(s: &mut App) {
    let mut lado = inventada::variada(s.ahora_ms());
    let mut filas = lado.shelves.iter_mut().flat_map(|e| &mut e.rows);
    let fila = filas.find(|r| r.title == "Notes").unwrap();
    let mut nueva = (**fila).clone();
    nueva.worktree = Some(CARPETA.into());
    let key = nueva.key.clone();
    *fila = nueva.into();
    s.congelar(std::sync::Arc::new(lado));
    s.poner_activo(key);
}

fn abierta() -> Banco {
    let mut rt = nueva(en_la_carpeta);
    cuadros(&mut rt, 3);
    rt.update(|s, tx| s.abrir_archivos(tx));
    cuadros(&mut rt, 3);
    llega(
        &mut rt,
        "",
        &[("src", true), ("a.md", false), ("target", true)],
    );
    rt
}

fn llega(rt: &mut Banco, ruta: &str, lista: &[(&str, bool)]) {
    rt.update(|s, _| s.carpeta.de_prueba(ruta, lista));
    cuadros(rt, 3);
}

fn filas(s: &App) -> Vec<(usize, String)> {
    let hojas = s.carpeta.hojas.iter();
    hojas.map(|h| (h.nivel, h.dice.clone())).collect()
}

fn viendo(s: &App) -> &str {
    s.archivo_a_la_vista().map_or("", |a| &a.ruta)
}

fn escribir(rt: &mut Banco, en: &'static str, que: &str) {
    rt.update(|_, tx| tx.focus(en, false));
    cuadros(rt, 1);
    for c in que.chars() {
        tecla(rt, Key::Text(c.to_string()));
    }
}

fn pestanas(s: &App) -> Vec<String> {
    let h = s.del_hilo().unwrap();
    let nombre = |c: &Contenido| match c {
        Contenido::Archivo(id) => s.carpeta.abierto(*id).unwrap().ruta.clone(),
        c => format!("{c:?}"),
    };
    h.pestanas.iter().map(nombre).collect()
}

/// Abre uno que dice `texto`.
fn abre(rt: &mut Banco, ruta: &str, texto: &str) -> u64 {
    rt.update(|s, tx| {
        s.abrir_en_pestana(ruta, false, None, tx);
    });
    let id = rt.state().archivo_a_la_vista().unwrap().id;
    rt.update(|s, _| s.carpeta.texto_de_prueba(id, texto));
    cuadros(rt, 4);
    id
}

#[test]
fn el_arbol_se_abre_de_a_una_carpeta() {
    let mut rt = abierta();
    let raiz = [(0, "src"), (0, "target"), (0, "a.md")].map(|(n, d)| (n, d.to_owned()));
    assert_eq!(filas(rt.state()), raiz);
    assert_eq!(rt.state().a_la_vista(), Some(Contenido::Archivos));

    clic(&mut rt, &clave("src"));
    // Una carpeta que solo tiene otra va en el mismo renglón, y se abre con ella.
    llega(&mut rt, "src", &[("src/red", true)]);
    llega(
        &mut rt,
        "src/red",
        &[("src/red/b.rs", false), ("src/red/a.rs", false)],
    );
    let con_red = [
        (0, "src/red"),
        (1, "a.rs"),
        (1, "b.rs"),
        (0, "target"),
        (0, "a.md"),
    ];
    assert_eq!(filas(rt.state()), con_red.map(|(n, d)| (n, d.to_owned())));

    // Abrir todas no entra en las que git ignora.
    clic(&mut rt, "archivos-plegar");
    let plegado = [(0, "src/red"), (0, "target"), (0, "a.md")];
    assert_eq!(filas(rt.state()), plegado.map(|(n, d)| (n, d.to_owned())));
    clic(&mut rt, "archivos-plegar");
    let hojas = &rt.state().carpeta.hojas;
    let abiertas = hojas.iter().filter(|h| h.abierta).map(|h| &*h.ruta);
    assert_eq!(abiertas.collect::<Vec<_>>(), ["src/red"]);

    // Lo que se borró deja de estar, y lo demás no se cierra.
    llega(&mut rt, "", &[("src", true)]);
    assert_eq!(filas(rt.state()).len(), 3);
}

#[test]
fn mirar_otro_va_en_la_misma_pestana_hasta_que_se_fija() {
    let mut rt = abierta();
    llega(
        &mut rt,
        "",
        &[("a.rs", false), ("b.rs", false), ("c.rs", false)],
    );
    clic(&mut rt, &clave("a.rs"));
    // El primero va en el lugar del árbol solo.
    assert_eq!(pestanas(rt.state()), ["a.rs"]);
    clic(&mut rt, &clave("b.rs"));
    assert_eq!(pestanas(rt.state()), ["b.rs"]);
    // Dos clics seguidos la fijan.
    clic(&mut rt, &clave("b.rs"));
    clic(&mut rt, &clave("c.rs"));
    assert_eq!(pestanas(rt.state()), ["b.rs", "c.rs"]);
    // Volver a uno abierto no abre otra.
    clic(&mut rt, &clave("b.rs"));
    assert_eq!(pestanas(rt.state()), ["b.rs", "c.rs"]);
    assert_eq!(viendo(rt.state()), "b.rs");

    rt.update(|s, tx| s.cerrar_pestana(s.a_la_vista().unwrap(), tx));
    cuadros(&mut rt, 2);
    assert_eq!(viendo(rt.state()), "c.rs");
    assert_eq!(rt.state().carpeta.abiertos.len(), 1);
}

#[test]
fn buscar_muestra_lo_hallado_en_sus_carpetas_y_escape_lo_vacia() {
    let mut rt = abierta();
    escribir(&mut rt, BUSCAR, "ab");
    rt.update(|s, _| {
        s.carpeta
            .hallados_de_prueba(&["src/red/ab.rs", "docs/ab.md"], true);
    });
    cuadros(&mut rt, 3);
    let hallado = [(0, "docs"), (1, "ab.md"), (0, "src/red"), (1, "ab.rs")];
    assert_eq!(filas(rt.state()), hallado.map(|(n, d)| (n, d.to_owned())));
    assert!(hay(&rt, "archivos-mas"));
    rt.update(|s, _| s.carpeta.hallados_de_prueba(&[], false));
    cuadros(&mut rt, 3);
    assert!(hay(&rt, "archivos-ninguno"));
    tecla(&mut rt, Key::Escape);
    assert_eq!(filas(rt.state()).len(), 3);
}

#[test]
fn escribir_lo_deja_por_guardar_y_un_cambio_de_otro_no_se_pierde() {
    let mut rt = abierta();
    let id = abre(&mut rt, "a.rs", "uno\ndos\n");
    let a = |rt: &Banco| {
        rt.state()
            .carpeta
            .abierto(id)
            .unwrap()
            .texto
            .text
            .to_string()
    };
    escribir(&mut rt, CODIGO, "x");
    assert_eq!(a(&rt), "xuno\ndos\n");
    assert!(rt.state().carpeta.abierto(id).unwrap().sucio());
    assert!(rt.state().carpeta.por_guardar(id));

    // Otro lo cambió: no se guarda hasta que se elija.
    rt.update(|s, _| s.carpeta.texto_de_prueba(id, "de otro\n"));
    cuadros(&mut rt, 3);
    assert!(hay(&rt, "archivo-choca") && !rt.state().carpeta.por_guardar(id));
    escribir(&mut rt, CODIGO, "y");
    assert_eq!(a(&rt), "xyuno\ndos\n");
    assert!(!rt.state().carpeta.por_guardar(id));

    clic(&mut rt, "archivo-soltar");
    rt.update(|s, _| s.carpeta.texto_de_prueba(id, "de otro\n"));
    cuadros(&mut rt, 3);
    assert_eq!(a(&rt), "de otro\n");
    assert!(!hay(&rt, "archivo-choca"));

    // Sin nada escrito, lo nuevo aparece solo.
    rt.update(|s, _| s.carpeta.texto_de_prueba(id, "más nuevo\n"));
    assert_eq!(a(&rt), "más nuevo\n");
}

/// Lo que hace ⌘Q. El banco no lo conecta: eso se mira en `la_ventana_pregunta_antes_de_cerrarse`.
fn salir(rt: &mut Banco) -> QuitResponse {
    let mut dijo = QuitResponse::Quit;
    rt.update(|s, tx| dijo = s.pedir_salir(tx));
    cuadros(rt, 2);
    dijo
}

/// Sin servidor no hay dónde guardar: no se cierra sin preguntar.
#[test]
fn cerrar_con_algo_sin_guardar_pregunta_antes() {
    let mut rt = abierta();
    let a = abre(&mut rt, "a.rs", "uno");
    escribir(&mut rt, CODIGO, "x");
    // Aunque la pestaña ya no esté.
    abre(&mut rt, "b.rs", "dos");
    rt.update(|s, _| {
        let hilo = s.activo.clone().unwrap();
        let h = s.panel.hilos.get_mut(&hilo).unwrap();
        h.quitar(Contenido::Archivo(a), None);
        s.cerrar_archivo(a);
    });
    assert_eq!(salir(&mut rt), QuitResponse::Defer);
    assert!(hay(&rt, "salir-dialogo"));
    clic(&mut rt, "salir-no");
    assert!(!hay(&rt, "salir-dialogo"));
    assert_eq!(rt.state().archivo_a_la_vista().unwrap().ruta, "a.rs");

    assert_eq!(salir(&mut rt), QuitResponse::Defer);
    clic(&mut rt, "salir-si");
    assert!(!hay(&rt, "salir-dialogo"));

    let mut rt = abierta();
    abre(&mut rt, "a.rs", "uno");
    assert_eq!(salir(&mut rt), QuitResponse::Quit);
}

#[test]
fn la_ventana_pregunta_antes_de_cerrarse() {
    let tam = (1280.0, 820.0);
    let mut rt = crate::preparar(crate::spec()).headless_runtime(tam, rune::Env::default());
    rt.frame(0.0);
    rt.update(|s, tx| {
        en_la_carpeta(s);
        let id = s.abrir_en_pestana("a.rs", false, None, tx).unwrap();
        s.carpeta.texto_de_prueba(id, "uno");
        s.carpeta.abierto_mut(id).unwrap().texto.replace_text("dos");
    });
    assert_eq!(rt.request_quit(QuitReason::User), QuitResponse::Defer);
    assert!(!rt.quitted());
    rt.update(|s, tx| s.responder_salir(true, tx));
    assert_eq!(rt.shell_request, Some(rune::Shell::Quit));
}

#[test]
fn releer_no_mueve_el_cursor() {
    let mut rt = abierta();
    let id = abre(&mut rt, "a.rs", "uno\ndos\ntres\n");
    rt.update(|s, _| {
        let a = s.carpeta.abierto_mut(id).unwrap();
        a.texto.set_caret("uno\ndo".len());
        s.carpeta
            .texto_de_prueba(id, "cero, más largo\ndos\ntres\n");
    });
    let a = rt.state().carpeta.abierto(id).unwrap();
    assert_eq!(a.texto.focus, "cero, más largo\ndo".len());
}

#[test]
fn un_archivo_del_chat_se_abre_en_su_linea() {
    let mut rt = abierta();
    let texto: String = (1..=300).map(|n| format!("linea {n}\n")).collect();
    rt.update(|s, tx| s.abrir_enlace("t4-file:src/largo.rs:200", tx));
    assert_eq!(viendo(rt.state()), "src/largo.rs");
    let id = rt.state().archivo_a_la_vista().unwrap().id;
    rt.update(|s, _| s.carpeta.texto_de_prueba(id, &texto));
    for _ in 0..12 {
        rt.update(|_, tx| tx.request_poll());
        cuadros(&mut rt, 2);
    }
    let a = rt.state().carpeta.abierto(id).unwrap();
    assert!(a.texto.text[a.texto.focus..].starts_with("linea 200\n"));
    let y = a.plano.scroll_offset()[1];
    assert!((3400.0..3990.0).contains(&y), "la vista quedó en {y}");

    // Con la carpeta entera también, y uno de afuera no se abre acá.
    rt.update(|s, tx| {
        let ver = |s: &mut App, r: String, tx: &mut rune::Tx| s.ver_archivo(&Archivo::nuevo(r), tx);
        assert!(ver(s, format!("{CARPETA}/otro.rs"), tx));
        assert_eq!(viendo(s), "otro.rs");
        assert!(!ver(s, "/etc/hosts".into(), tx));
        assert!(!ver(s, "../afuera.rs".into(), tx));
    });
}

#[test]
fn un_markdown_se_ve_dibujado_y_sus_enlaces_salen_de_su_carpeta() {
    let mut rt = abierta();
    abre(
        &mut rt,
        "docs/uno.md",
        "---\na: 1\n---\n# Hola\n\n[otro](../src/b.rs)\n",
    );
    assert!(hay(&rt, CODIGO) && !hay(&rt, "archivo-dibujado"));
    clic(&mut rt, "archivo-dibujar");
    assert!(hay(&rt, "archivo-dibujado") && !hay(&rt, CODIGO));
    let s = rt.state();
    let a = |url: &str| s.enlace_de_un_archivo(url).map(|a| a.ruta);
    assert_eq!(a("../src/b.rs#L3").as_deref(), Some("src/b.rs"));
    assert_eq!(a("dos.md").as_deref(), Some("docs/dos.md"));
    assert_eq!(
        (a("https://a.b"), a("#titulo"), a("mailto:a@b")),
        (None, None, None)
    );
}

#[test]
fn lo_que_no_se_puede_leer_dice_por_que() {
    let mut rt = abierta();
    rt.update(|s, tx| {
        s.abrir_en_pestana("a.bin", true, None, tx);
    });
    let id = rt.state().archivo_a_la_vista().unwrap().id;
    cuadros(&mut rt, 2);
    assert!(hay(&rt, "archivo-cargando"));
    rt.update(|s, _| s.carpeta.falla_de_prueba(id, "no se puede"));
    cuadros(&mut rt, 2);
    let a = rt.state().archivo_a_la_vista().unwrap();
    assert!(matches!(&a.que, Que::Falla(por) if por == "no se puede"));
    assert!(hay(&rt, "archivo-falla") && !hay(&rt, "archivo-copiar"));
}

#[test]
fn el_menu_de_una_fila_la_nombra_en_el_chat() {
    let mut rt = abierta();
    let (x, y) = rt.runtime().find(&clave("a.md")).unwrap();
    rt.runtime_mut().secondary_down(x, y);
    rt.runtime_mut().secondary_up(x, y);
    cuadros(&mut rt, 3);
    assert!(hay(&rt, "archivos-menu") && hay(&rt, "archivos-otra"));
    tecla(&mut rt, Key::Escape);
    assert!(!hay(&rt, "archivos-menu"));

    rt.runtime_mut().secondary_down(x, y);
    rt.runtime_mut().secondary_up(x, y);
    cuadros(&mut rt, 3);
    clic(&mut rt, "archivos-al-chat");
    assert!(!hay(&rt, "archivos-menu"));
    let texto = crate::fichas::entero(&rt.state().escrito().texto);
    assert!(texto.contains("a.md"), "{texto:?}");
}

#[test]
fn una_ruta_se_cuenta_desde_la_carpeta() {
    let en = |r| desde("/casa/proyecto/", r);
    assert_eq!(en("/casa/proyecto/src/a.rs").as_deref(), Some("src/a.rs"));
    assert_eq!(en("./src/../b.rs").as_deref(), Some("b.rs"));
    for afuera in [
        "/casa/proyecto-2/a.rs",
        "/casa/proyecto",
        "../a",
        "~/a.rs",
        "",
    ] {
        assert_eq!(en(afuera), None, "{afuera}");
    }
}

/// Un hilo en una carpeta de verdad, mirando `src/red/a.txt`, que dice "uno".
fn con_un_archivo(nombre: &str) -> (Banco, PathBuf, t3_actions::Server, String) {
    // Una nueva cada vez: el servidor recuerda lo que había al buscar.
    let carpeta = casa().join(format!("{nombre}-{}", t3_wire::new_id()));
    fs::create_dir_all(carpeta.join("src/red")).unwrap();
    // Con su propio repositorio: el de más arriba la ignora.
    let git = std::process::Command::new("git")
        .args(["init", "-q"])
        .current_dir(&carpeta)
        .status();
    assert!(git.unwrap().success());
    let ruta = carpeta.join("src/red/a.txt");
    fs::write(&ruta, "uno\n").unwrap();
    fs::write(carpeta.join("binario.dat"), [0, 1, 2, 0]).unwrap();
    let (servidor, hilo) = hilo_de_guion(&carpeta);

    let mut rt = abrir_en(&casa());
    esperar(&mut rt, "el hilo en la barra", |rt| {
        de(rt, &hilo.id).is_some()
    });
    let key = de(&rt, &hilo.id).unwrap();
    abrir(&mut rt, &key);
    rt.update(|s, tx| s.abrir_archivos(tx));
    esperar(&mut rt, "la carpeta", |rt| {
        rt.state().carpeta.hojas.len() == 2
    });
    // Las carpetas que solo tienen otra se abren juntas.
    clic(&mut rt, &clave("src"));
    esperar(&mut rt, "lo de adentro", |rt| {
        hay(rt, &clave("src/red/a.txt"))
    });
    clic(&mut rt, &clave("src/red/a.txt"));
    esperar(&mut rt, "el texto", |rt| a(rt) == "uno\n");
    (rt, ruta, servidor, hilo.id)
}

fn a(rt: &Banco) -> String {
    let a = rt.state().archivo_a_la_vista().unwrap();
    a.texto.text.to_string()
}

fn limpio(rt: &Banco) -> bool {
    let a = rt.state().archivo_a_la_vista().unwrap();
    !a.sucio() && !a.guardando
}

/// Mirar, editar y guardar un archivo de verdad, sin pisar lo que escribió otro.
#[test]
#[ignore = "necesita un servidor de prueba con el agente de guion"]
fn editar_un_archivo_lo_guarda_en_el_disco() {
    let (mut rt, ruta, servidor, hilo) = con_un_archivo("repo-de-archivos");
    let mia = |que: &str| fs::write(&ruta, que).unwrap();
    let dice = || fs::read_to_string(&ruta).unwrap();

    escribir(&mut rt, CODIGO, "hola ");
    esperar(&mut rt, "lo guardado", |_| dice() == "hola uno\n");
    esperar(&mut rt, "que se entere", limpio);

    // Lo cambia otro mientras se escribe: no se pisa.
    mia("de otro\n");
    escribir(&mut rt, CODIGO, "y ");
    esperar(&mut rt, "la pregunta", |rt| hay(rt, "archivo-choca"));
    assert_eq!(dice(), "de otro\n");
    clic(&mut rt, "archivo-pisar");
    esperar(&mut rt, "lo mío", |_| dice().starts_with("hola y "));
    esperar(&mut rt, "que se entere", limpio);
    assert!(!hay(&rt, "archivo-choca"));

    mia("otra vez\n");
    rt.update(|s, tx| s.releer_archivos(tx));
    esperar(&mut rt, "lo de otro", |rt| a(rt) == "otra vez\n");

    // Cerrar la pestaña guarda lo último.
    escribir(&mut rt, CODIGO, "z");
    rt.update(|s, tx| s.cerrar_pestana(s.a_la_vista().unwrap(), tx));
    esperar(&mut rt, "lo último", |_| dice().contains('z'));
    esperar(&mut rt, "que se olvide", |rt| {
        rt.state().carpeta.abiertos.is_empty()
    });

    rt.update(|s, tx| s.abrir_archivos(tx));
    escribir(&mut rt, BUSCAR, "binar");
    esperar(&mut rt, "lo buscado", |rt| hay(rt, &clave("binario.dat")));
    clic(&mut rt, &clave("binario.dat"));
    esperar(&mut rt, "por qué no", |rt| hay(rt, "archivo-falla"));
    servidor.archive(&hilo).ok();
    fs::remove_dir_all(ruta.ancestors().nth(3).unwrap()).unwrap();
}

/// Al cerrar la app: guarda lo último aunque haya otro guardado en camino, y si no puede, pregunta.
#[test]
#[ignore = "necesita un servidor de prueba"]
fn cerrar_la_app_no_pierde_lo_escrito() {
    use std::os::unix::fs::PermissionsExt;
    let (mut rt, ruta, servidor, hilo) = con_un_archivo("repo-al-salir");
    let dice = || fs::read_to_string(&ruta).unwrap();
    let permisos = |modo| fs::set_permissions(&ruta, fs::Permissions::from_mode(modo)).unwrap();

    // Otro lo cambió, y no se llegó a saber.
    escribir(&mut rt, CODIGO, "mio ");
    fs::write(&ruta, "ajeno\n").unwrap();
    assert_eq!(salir(&mut rt), QuitResponse::Defer);
    assert!(hay(&rt, "salir-dialogo") && dice() == "ajeno\n");
    clic(&mut rt, "salir-no");
    esperar(&mut rt, "la pregunta", |rt| hay(rt, "archivo-choca"));
    assert_eq!(a(&rt), "mio uno\n");
    let id = rt.state().archivo_a_la_vista().unwrap().id;
    rt.update(|s, _| s.pisar_archivo(id));
    esperar(&mut rt, "que se guarde", limpio);

    // No se puede escribir.
    permisos(0o444);
    escribir(&mut rt, CODIGO, "y ");
    assert_eq!(salir(&mut rt), QuitResponse::Defer);
    assert!(hay(&rt, "salir-dialogo") && dice() == "mio uno\n");
    let por = rt.state().archivo_a_la_vista().unwrap().por.clone();
    assert!(por.is_some());
    clic(&mut rt, "salir-no");
    permisos(0o644);

    // Uno en camino, y se siguió escribiendo.
    escribir(&mut rt, CODIGO, "a ");
    rt.update(|s, _| s.cerrar_archivo(id));
    assert!(rt.state().archivo_a_la_vista().unwrap().guardando);
    escribir(&mut rt, CODIGO, "b ");
    let queda = a(&rt);
    assert_eq!(salir(&mut rt), QuitResponse::Quit);
    assert_eq!(dice(), queda);
    assert!(queda.contains("a ") && queda.contains("b ") && queda.contains("y "));
    servidor.archive(&hilo).ok();
    fs::remove_dir_all(ruta.ancestors().nth(3).unwrap()).unwrap();
}

/// Lo que se escribe con el servidor caído se guarda cuando vuelve.
#[test]
#[ignore = "corta un servidor de prueba"]
fn lo_escrito_en_un_corte_se_guarda_al_volver() {
    let (mut rt, ruta, servidor, hilo) = con_un_archivo("repo-del-corte");
    orden("T4_CORTAR");
    escribir(&mut rt, CODIGO, "mientras ");
    let inicio = Instant::now();
    while inicio.elapsed().as_secs() < 5 {
        cuadros(&mut rt, 1);
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(fs::read_to_string(&ruta).unwrap(), "uno\n");
    assert!(!limpio(&rt));
    orden("T4_LEVANTAR");
    let inicio = Instant::now();
    while !limpio(&rt) {
        assert!(inicio.elapsed().as_secs() < 40, "no se guardó");
        cuadros(&mut rt, 1);
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(fs::read_to_string(&ruta).unwrap(), "mientras uno\n");
    servidor.archive(&hilo).ok();
    fs::remove_dir_all(ruta.ancestors().nth(3).unwrap()).unwrap();
}

/// Cuánto tarda un cuadro al escribir en un archivo de un mega. `--release` para que valga.
#[test]
#[ignore = "mide"]
fn escribir_en_un_archivo_grande() {
    for ajuste in [false, true] {
        for lineas in [2_000, 22_000] {
            let mut rt = abierta();
            rt.update(|s, _| s.carpeta.ajustes.sin_ajuste = !ajuste);
            let linea = |n: usize| format!("    let valor_{n} = calcular({n}, \"un texto\");\n");
            let texto: String = (0..lineas).map(linea).collect();
            abre(&mut rt, "grande.rs", &texto);
            rt.update(|_, tx| tx.focus(CODIGO, false));
            cuadros(&mut rt, 20);
            let inicio = Instant::now();
            for _ in 0..20 {
                rt.runtime_mut().key(rune::KeyEvent {
                    key: Key::Text("x".into()),
                    mods: rune::Mods::default(),
                });
                cuadros(&mut rt, 1);
            }
            let ms = inicio.elapsed().as_secs_f64() * 50.0;
            println!("{lineas} líneas, ajuste {ajuste}: {ms:.1} ms por letra");
        }
    }
}
