//! Los archivos de un mensaje, sin ventana: primero sin red y al final contra un servidor de prueba.

use std::path::PathBuf;

use rune::{ClipboardContent, ClipboardImage, Key};
use serde_json::json;
use t3_actions::{Attachment, Failure};

use crate::medir::Banco;
use crate::obrero::{Tarea, Vuelta};
use crate::pruebas::{clic, cuadros, hay, tecla};
use crate::pruebas_compositor::{abierta, contestar, escribir, escrito, hilo, pedido};

struct Carpeta(PathBuf);

impl Carpeta {
    fn nueva() -> Carpeta {
        let c = std::env::temp_dir().join(format!("t4-adjuntos-{}", t3_wire::new_id()));
        std::fs::create_dir_all(&c).unwrap();
        Carpeta(c)
    }

    fn con(&self, nombre: &str, que: &[u8]) -> PathBuf {
        let r = self.0.join(nombre);
        std::fs::write(&r, que).unwrap();
        r
    }
}

impl Drop for Carpeta {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn foto() -> Vec<u8> {
    let puntos: Vec<u8> = (0..32 * 32u32)
        .flat_map(|n| [(n % 256) as u8, 120, 200, 255])
        .collect();
    rune::image::encode_png_rgba8(32, 32, &puntos).unwrap()
}

fn soltar(rt: &mut Banco, rutas: Vec<PathBuf>) {
    rt.runtime_mut().drop_files(rutas, Some((700.0, 300.0)));
    cuadros(rt, 3);
}

/// Los `(id, nombre)` de lo que se está escribiendo.
fn llevados(rt: &Banco) -> Vec<(String, String)> {
    let todos = rt.state().escrito().adjuntos.iter();
    todos.map(|a| (a.id.clone(), a.nombre.clone())).collect()
}

fn nombres(rt: &Banco) -> Vec<String> {
    llevados(rt).into_iter().map(|(_, n)| n).collect()
}

fn subio(rt: &mut Banco, id: &str, en: &str) {
    let a =
        json!({ "type": "file", "id": en, "name": en, "mimeType": "text/plain", "sizeBytes": 4 });
    let como = Ok(Attachment::read(&a).unwrap());
    let id = id.to_owned();
    contestar(rt, Vuelta::Subido { id, como });
}

fn subidas(todo: &[Tarea]) -> usize {
    todo.iter().filter(|t| matches!(t, Tarea::Subir(_))).count()
}

#[test]
fn se_sueltan_y_el_mensaje_espera_a_que_suban() {
    let c = Carpeta::nueva();
    let mut rt = abierta(hilo(&[]));
    let (a, b) = (c.con("a.png", &foto()), c.con("b.txt", b"hola"));
    soltar(&mut rt, vec![a.clone(), b, c.0.clone()]);
    assert_eq!(nombres(&rt), ["a.png", "b.txt"]);
    let error = rt.state().escrito().error.clone().unwrap();
    assert!(error.contains("is a folder"), "{error}");
    soltar(&mut rt, vec![a]);
    assert_eq!(nombres(&rt).len(), 2, "el mismo no entra dos veces");
    assert_eq!(subidas(&pedido(&rt)), 2);
    let ids: Vec<String> = llevados(&rt).into_iter().map(|(id, _)| id).collect();
    assert!(hay(&rt, &format!("adjunto-{}", ids[0])));

    escribir(&mut rt, "miren");
    tecla(&mut rt, Key::Enter);
    assert_eq!((escrito(&rt), nombres(&rt).len()), ("", 0));
    subio(&mut rt, &ids[1], "dos");
    assert!(pedido(&rt).is_empty(), "falta uno");
    subio(&mut rt, &ids[0], "uno");
    let mut todo = pedido(&rt);
    let Some(Tarea::Mensaje { pending, .. }) = todo.pop() else {
        panic!("no salió");
    };
    let dicho = pending.outgoing().unwrap();
    let van: Vec<&str> = dicho.attachments.iter().map(|a| &*a.id).collect();
    assert_eq!((dicho.text, van), ("miren", vec!["uno", "dos"]));
}

#[test]
fn si_una_subida_falla_vuelve_todo_y_mandar_prueba_de_nuevo() {
    let c = Carpeta::nueva();
    let mut rt = abierta(hilo(&[]));
    soltar(&mut rt, vec![c.con("a.txt", b"hola")]);
    // Solo un archivo ya es un mensaje.
    tecla(&mut rt, Key::Escape);
    clic(&mut rt, "enviar");
    let id = rt.state().escrito().envios[0].adjuntos[0].id.clone();
    escribir(&mut rt, "otra cosa");
    let como = Err(Failure::NotAllowed("se cortó".into()));
    contestar(&mut rt, Vuelta::Subido { id, como });
    assert_eq!(
        (escrito(&rt), nombres(&rt)),
        ("otra cosa", vec!["a.txt".into()])
    );
    assert!(
        rt.state()
            .escrito()
            .error
            .as_ref()
            .unwrap()
            .contains("a.txt")
    );
    pedido(&rt);
    let id = llevados(&rt)[0].0.clone();
    let como = Err(Failure::NotAllowed("otra vez".into()));
    contestar(
        &mut rt,
        Vuelta::Subido {
            id: id.clone(),
            como,
        },
    );
    clic(&mut rt, &format!("probar-{id}"));
    assert_eq!(subidas(&pedido(&rt)), 1);

    // Sacarlo mientras sube la corta; después de subido, se borra allá.
    clic(&mut rt, &format!("sacar-{id}"));
    assert!(nombres(&rt).is_empty());
    soltar(&mut rt, vec![c.con("b.txt", b"hola")]);
    let id = llevados(&rt)[0].0.clone();
    subio(&mut rt, &id, "allá");
    pedido(&rt);
    clic(&mut rt, &format!("sacar-{id}"));
    assert!(matches!(&pedido(&rt)[..], [Tarea::Descartar(x)] if x == "allá"));
}

#[test]
fn pegar_y_elegir() {
    let c = Carpeta::nueva();
    let mut rt = abierta(hilo(&[]));
    rt.state_mut().comp.carpeta = Some(c.0.join("attachments"));
    escribir(&mut rt, "a");
    let imagen = || ClipboardImage::from_png(foto()).unwrap();
    let pegar = |rt: &mut Banco, que| {
        rt.runtime_mut().paste_content(que);
        cuadros(rt, 3);
    };
    pegar(&mut rt, ClipboardContent::new("").with_image(imagen()));
    assert_eq!(nombres(&rt), ["image.png"]);
    let copias = || std::fs::read_dir(c.0.join("attachments")).unwrap().count();
    assert_eq!(copias(), 1);
    // Con texto, vale el texto.
    pegar(&mut rt, ClipboardContent::new("b").with_image(imagen()));
    assert_eq!((escrito(&rt), nombres(&rt).len()), ("ab", 1));
    let id = llevados(&rt)[0].0.clone();
    clic(&mut rt, &format!("sacar-{id}"));
    assert_eq!(copias(), 0, "la copia era nuestra");

    clic(&mut rt, "adjuntar");
    let elegido = c.con("notas.md", b"# hola");
    rt.runtime_mut()
        .resolve_file_dialog_files(Some(vec![elegido.clone()]))
        .unwrap();
    cuadros(&mut rt, 3);
    assert_eq!(nombres(&rt), ["notas.md"]);
    assert!(elegido.exists());
}

#[test]
fn pegar_sin_el_cursor_en_el_cuadro_va_al_mensaje() {
    let c = Carpeta::nueva();
    let mut rt = abierta(hilo(&[]));
    rt.state_mut().comp.carpeta = Some(c.0.join("attachments"));
    escribir(&mut rt, "hola");
    let imagen = || ClipboardImage::from_png(foto()).unwrap();
    let cmd = rune::Mods {
        cmd: true,
        logo: true,
        ..Default::default()
    };
    let tablero = rune::clipboard::memory();
    rt.runtime_mut().use_clipboard(&tablero);
    let pegar = |rt: &mut Banco, que: ClipboardContent| {
        rt.update(|_, tx| tx.focus(crate::barra::LISTA, false));
        cuadros(rt, 2);
        tablero.set_content(que);
        crate::pruebas_compositor::con(rt, Key::Command('v'), cmd);
        cuadros(rt, 3);
    };
    pegar(&mut rt, ClipboardContent::new("").with_image(imagen()));
    assert_eq!((escrito(&rt), nombres(&rt).len()), ("hola", 1));
    pegar(&mut rt, ClipboardContent::new(" y chau"));
    assert_eq!(escrito(&rt), "hola y chau");
    // «Copiar imagen» en un navegador deja también su dirección.
    let copiada = ClipboardContent::new("https://example.com/a.png")
        .with_html("<meta charset='utf-8'><img src=\"https://example.com/a.png\"/>");
    pegar(&mut rt, copiada.with_image(imagen()));
    assert_eq!((escrito(&rt), nombres(&rt).len()), ("hola y chau", 2));
    // Un párrafo con una foto: van los dos.
    let parrafo =
        ClipboardContent::new("!").with_html("<p>!</p><img src=\"https://example.com/a.png\">");
    pegar(&mut rt, parrafo.with_image(imagen()));
    assert_eq!((escrito(&rt), nombres(&rt).len()), ("hola y chau!", 3));
    // Una planilla: solo el texto.
    let planilla = ClipboardContent::new("?").with_html("<table><tr><td>?</td></tr></table>");
    pegar(&mut rt, planilla.with_image(imagen()));
    assert_eq!((escrito(&rt), nombres(&rt).len()), ("hola y chau!?", 3));
    assert_eq!(rt.state().escrito().error, None);
    pegar(&mut rt, ClipboardContent::default());
    assert!(rt.state().escrito().error.is_some());
}

mod en_vivo {
    use std::time::Duration;

    use t3_actions::Server;
    use t3_state::Link;

    use super::*;
    use crate::adjuntos::Subida;
    use crate::almacen::Almacen;
    use crate::compositor::ESCRIBIR;
    use crate::proxy::Proxy;
    use crate::pruebas::con_servidor::{abrir_en, casa, esperar};
    use crate::pruebas_nuevo::cmd;
    use crate::pruebas_nuevo::en_vivo::{detras_de, dicho, elegir_guion};

    #[test]
    #[ignore = "necesita un servidor de prueba"]
    fn suben_se_reintentan_y_llegan_con_el_primer_mensaje() {
        let sesion = Almacen::en(casa()).unwrap().servidores().unwrap()[0].sesion();
        assert!(!sesion.base().contains("3773"));
        let proxy = Proxy::start(sesion.base().trim_start_matches("http://")).unwrap();
        let directo = Server::new(Link::open(sesion).unwrap());
        let carpeta = casa().join("proyecto-de-prueba");
        directo
            .add_project(&carpeta.to_string_lossy(), true)
            .unwrap();
        let otra = detras_de(&proxy, "adjuntos");
        let c = Carpeta::nueva();
        let mut rt = abrir_en(&otra);
        esperar(&mut rt, "la conexión", |rt| {
            let s = rt.state();
            s.servidores.iter().all(|(id, _)| s.conectado(id))
        });
        cmd(&mut rt, 'n', false);
        let buscado = carpeta.to_string_lossy().into_owned();
        let cual = |rt: &Banco| {
            use crate::nuevo::{Renglon, campo};
            rt.state().renglones().iter().position(|(_, r)| {
                matches!(r, Renglon::Proyecto(_, p) if campo(p, "workspaceRoot") == buscado)
            })
        };
        esperar(&mut rt, "el proyecto", |rt| cual(rt).is_some());
        let n = cual(&rt).unwrap();
        rt.update(|s, tx| {
            let r = s.renglones().remove(n).1;
            s.elegir_renglon(r, tx);
        });
        elegir_guion(&mut rt);

        // Una grande que se corta en el camino, y una foto que hay que convertir.
        let grande = c.con("grande.bin", &vec![7; 40 * 1024 * 1024]);
        let png = c.con("foto.png", &foto());
        let heic = c.0.join("foto.heic");
        let hecha = std::process::Command::new("/usr/bin/sips")
            .args(["-s", "format", "heic"])
            .arg(&png)
            .arg("--out")
            .arg(&heic)
            .output()
            .unwrap();
        assert!(hecha.status.success());
        soltar(&mut rt, vec![grande]);
        let paso = |rt: &Banco, n: usize| rt.state().escrito().adjuntos[n].paso.clone();
        esperar(
            &mut rt,
            "que suba",
            |rt| matches!(paso(rt, 0), Subida::Subiendo(va, _) if va > 0.0),
        );
        proxy.down(true);
        esperar(&mut rt, "que falle", |rt| {
            matches!(paso(rt, 0), Subida::Fallo(_))
        });
        proxy.down(false);
        soltar(&mut rt, vec![png, heic]);
        esperar(&mut rt, "la conexión de vuelta", |rt| {
            let k = rt.state().activo.as_ref().unwrap();
            rt.state().comp.traba(k).is_none()
        });
        rt.update(|s, _| {
            s.escrito_mut().texto.replace_text("guion\ndi Los vi.\nfin");
        });
        rt.update(|_, tx| tx.focus(ESCRIBIR, false));
        cuadros(&mut rt, 1);
        let id = rt.state().activo.clone().unwrap().thread;
        // Mandar vuelve a probar la que falló, y el mensaje la espera.
        tecla(&mut rt, Key::Enter);
        esperar(&mut rt, "la respuesta", |rt| dicho(rt).contains("Los vi."));
        let p = directo.thread(&id).unwrap();
        let mio = p.messages.iter().find(|m| m["role"] == "user").unwrap();
        let llegaron = Attachment::all(&mio["attachments"]);
        let vistos: Vec<_> = llegaron.iter().map(|a| (&*a.name, &*a.mime)).collect();
        assert_eq!(
            vistos,
            [
                ("grande.bin", "application/octet-stream"),
                ("foto.png", "image/png"),
                ("foto.jpg", "image/jpeg"),
            ]
        );
        assert_eq!(llegaron[0].size, 40 * 1024 * 1024);
        // Lo convertido no queda en el disco.
        esperar(&mut rt, "la limpieza", |_| {
            std::fs::read_dir(otra.join("attachments")).unwrap().count() == 0
        });
        drop(rt);
        std::thread::sleep(Duration::from_millis(50));
        std::fs::remove_dir_all(&otra).unwrap();
    }

    /// Pegar una foto, mandarla y verla en el chat, también al volver a abrir el hilo.
    #[test]
    #[ignore = "necesita un servidor de prueba"]
    fn la_foto_pegada_se_ve_en_el_chat() {
        let sesion = Almacen::en(casa()).unwrap().servidores().unwrap()[0].sesion();
        assert!(!sesion.base().contains("3773"));
        let directo = Server::new(Link::open(sesion).unwrap());
        let id = crate::devices_pruebas::hilo_de_guion(
            &directo,
            "di Listo.",
            t3_actions::RuntimeMode::FullAccess,
        );
        // Los bytes de cada foto del último mensaje propio, por el id con el que la guarda el chat.
        let vista = || {
            let p = directo.thread(&id).unwrap();
            let mut suyos = p.visible_turn_items.iter().rev().map(|v| &v.item);
            let mio = suyos.find(|i| i["type"] == "user_message")?;
            let fotos = opencode_kit::model::user_files(mio["id"].as_str()?);
            Some(fotos.iter().map(|f| f.bytes.len()).collect::<Vec<_>>())
        };
        let abrir = || {
            let mut rt = abrir_en(&casa());
            esperar(&mut rt, "el hilo", |rt| {
                let mut f = rt.state().barra.lado.shelves.iter().flat_map(|s| &s.rows);
                f.any(|r| *r.key.thread == *id)
            });
            rt.update(|s, tx| {
                let r = s.barra.lado.shelves.iter().flat_map(|s| &s.rows);
                let key = r
                    .map(|r| &r.key)
                    .find(|k| *k.thread == *id)
                    .unwrap()
                    .clone();
                s.tocar_fila(&key, tx);
            });
            esperar(&mut rt, "lo dicho", |rt| dicho(rt).contains("Listo."));
            rt
        };
        let mut rt = abrir();
        rt.update(|_, tx| tx.focus(ESCRIBIR, false));
        cuadros(&mut rt, 2);
        let imagen = ClipboardImage::from_png(foto()).unwrap();
        rt.runtime_mut()
            .paste_content(ClipboardContent::new("").with_image(imagen));
        cuadros(&mut rt, 3);
        assert_eq!(nombres(&rt), ["image.png"]);
        rt.update(|s, _| {
            s.escrito_mut().texto.replace_text("guion\ndi La vi.\nfin");
        });
        crate::devices_pruebas::guardar_foto(&mut rt, "foto-antes");
        rt.update(|_, tx| tx.focus(ESCRIBIR, false));
        cuadros(&mut rt, 1);
        tecla(&mut rt, Key::Enter);
        cuadros(&mut rt, 3);
        crate::devices_pruebas::guardar_foto(&mut rt, "foto-saliendo");
        esperar(&mut rt, "la respuesta", |rt| dicho(rt).contains("La vi."));
        esperar(&mut rt, "la foto", |_| vista() == Some(vec![foto().len()]));
        cuadros(&mut rt, 30);
        crate::devices_pruebas::guardar_foto(&mut rt, "foto-chat");
        drop(rt);
        let mut rt = abrir();
        cuadros(&mut rt, 60);
        std::thread::sleep(Duration::from_secs(2));
        cuadros(&mut rt, 60);
        crate::devices_pruebas::guardar_foto(&mut rt, "foto-de-vuelta");
    }
}
