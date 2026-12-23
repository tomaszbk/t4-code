//! Los archivos de un mensaje, sin ventana: primero sin red y al final contra un servidor de prueba.

use std::path::PathBuf;

use rune::{ClipboardContent, ClipboardImage, Key};
use serde_json::json;
use t3_actions::{Attachment, Failure};

use session_view::TimelineHost;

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
    assert_eq!((escrito(&rt), nombres(&rt).len()), ("a image.png b", 1));
    let id = llevados(&rt)[0].0.clone();
    clic(&mut rt, &format!("sacar-{id}"));
    assert_eq!(copias(), 0, "la copia era nuestra");
    assert_eq!(escrito(&rt), "a b", "se va también del texto");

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
    assert_eq!((escrito(&rt), nombres(&rt).len()), ("hola image.png ", 1));
    pegar(&mut rt, ClipboardContent::new(" y chau"));
    assert_eq!(escrito(&rt), "hola image.png  y chau");
    // «Copiar imagen» en un navegador deja también su dirección.
    let copiada = ClipboardContent::new("https://example.com/a.png")
        .with_html("<meta charset='utf-8'><img src=\"https://example.com/a.png\"/>");
    pegar(&mut rt, copiada.with_image(imagen()));
    assert_eq!(
        (escrito(&rt), nombres(&rt).len()),
        ("hola image.png  y chau image.png ", 2)
    );
    // Un párrafo con una foto: van los dos.
    let parrafo =
        ClipboardContent::new("!").with_html("<p>!</p><img src=\"https://example.com/a.png\">");
    pegar(&mut rt, parrafo.with_image(imagen()));
    assert_eq!(
        (escrito(&rt), nombres(&rt).len()),
        ("hola image.png  y chau image.png image.png !", 3)
    );
    // Una planilla: solo el texto.
    let planilla = ClipboardContent::new("?").with_html("<table><tr><td>?</td></tr></table>");
    pegar(&mut rt, planilla.with_image(imagen()));
    assert_eq!(
        (escrito(&rt), nombres(&rt).len()),
        ("hola image.png  y chau image.png image.png !?", 3)
    );
    assert_eq!(rt.state().escrito().error, None);
    pegar(&mut rt, ClipboardContent::default());
    assert!(rt.state().escrito().error.is_some());
}

/// Como en T3: `hola 🖼 image.png`, y el agente sabe cuál es cada una.
#[test]
fn una_foto_pegada_queda_en_el_texto_y_se_abre() {
    let c = Carpeta::nueva();
    let mut rt = abierta(hilo(&[]));
    rt.state_mut().comp.carpeta = Some(c.0.join("attachments"));
    let imagen = || ClipboardContent::new("").with_image(ClipboardImage::from_png(foto()).unwrap());
    rt.update(|_, tx| tx.focus(crate::compositor::ESCRIBIR, false));
    cuadros(&mut rt, 2);
    rt.runtime_mut().paste_content(imagen());
    cuadros(&mut rt, 3);
    assert_eq!(escrito(&rt), "", "sin nada escrito va solo arriba");
    escribir(&mut rt, "hola");
    rt.runtime_mut().paste_content(imagen());
    cuadros(&mut rt, 3);
    assert_eq!(escrito(&rt), "hola image.png ");
    let entero = |rt: &Banco| crate::fichas::entero(&rt.state().escrito().texto);
    let crudo = entero(&rt);
    let ids: Vec<String> = llevados(&rt).into_iter().map(|(id, _)| id).collect();

    // Tocar la miniatura la abre; Escape la cierra y se sigue escribiendo.
    let a_la_vista = |rt: &Banco| rt.state().media_store().viewing.is_some();
    let esperar = |rt: &mut Banco, que: bool| {
        for _ in 0..200 {
            cuadros(rt, 1);
            if a_la_vista(rt) == que {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        panic!("a la vista: {}", !que);
    };
    clic(&mut rt, &format!("adjunto-{}", ids[1]));
    esperar(&mut rt, true);
    cuadros(&mut rt, 30);
    crate::devices_pruebas::guardar_foto(&mut rt, "foto-abierta");
    tecla(&mut rt, Key::Escape);
    esperar(&mut rt, false);
    cuadros(&mut rt, 30);
    crate::devices_pruebas::guardar_foto(&mut rt, "foto-en-el-texto");
    for c in "chau".chars() {
        tecla(&mut rt, Key::Text(c.to_string()));
    }
    assert_eq!(escrito(&rt), "hola image.png chau");

    // Cortar el texto y pegarlo en otro hilo se lleva la foto.
    let otro = t3_state::sidebar::ThreadKey {
        environment: rt.state().activo.clone().unwrap().environment,
        thread: "otro".into(),
    };
    let este = rt.state().activo.clone().unwrap();
    rt.state_mut().comp.hilos.entry(otro.clone()).or_default();
    rt.state_mut().activo = Some(otro.clone());
    rt.state_mut().pegar(&ClipboardContent::new(crudo.clone()));
    let pegado = (entero(&rt), rt.state().escrito().adjuntos.len());
    rt.state_mut().activo = Some(este);
    assert_eq!(pegado, (crudo.clone(), 1));

    // Sale con el registro que dice cuál es.
    pedido(&rt);
    tecla(&mut rt, Key::Enter);
    for (n, id) in ids.iter().enumerate() {
        let a = json!({ "type": "image", "id": format!("allá-{n}"), "name": "image.png",
            "mimeType": "image/png", "sizeBytes": 4 });
        let como = Ok(Attachment::read(&a).unwrap());
        contestar(
            &mut rt,
            Vuelta::Subido {
                id: id.clone(),
                como,
            },
        );
    }
    let mut todo = pedido(&rt);
    let Some(Tarea::Mensaje { pending, .. }) = todo.pop() else {
        panic!("no salió");
    };
    let va = pending.saved().unwrap();
    assert_eq!(va["text"], format!("{crudo}chau"));
    let records = va["context"]["records"].as_array().unwrap();
    assert_eq!(records.len(), 1);
    assert_eq!(records[0]["attachmentId"], "allá-1");
    assert!(crudo.contains(records[0]["contextId"].as_str().unwrap()));
}

/// La que se nombra en un mensaje ya mandado se ve con su dibujo, y tocarla la abre.
#[test]
fn la_foto_nombrada_en_un_mensaje_se_abre() {
    let foto_de = |id: &str| {
        json!({ "type": "image", "id": id, "name": "image.png",
        "mimeType": "image/png", "sizeBytes": 4 })
    };
    let texto = "hola ![image.png](t3-context://v1/image/image_x) chau";
    let mut p = crate::pruebas::proyeccion(
        "h",
        json!([{ "messageId": "m1", "type": "user_message",
            "status": "completed", "ordinal": 0, "inputIntent": "turn_start", "text": texto,
            "attachments": [foto_de("a"), foto_de("b")], "createdAt": "2026-01-01T00:00:00Z",
            "updatedAt": "2026-01-01T00:00:00Z" }]),
    );
    let mut item = (*p.visible_turn_items[0].item).clone();
    item["id"] = "con-foto".into();
    p.visible_turn_items[0].item = item.into();
    p.messages.push(
        json!({ "id": "m1", "threadId": "h", "role": "user", "text": texto,
        "attachments": [foto_de("a"), foto_de("b")],
        "context": { "version": 1, "records": [{ "version": 1, "kind": "image",
            "contextId": "image_x", "attachmentId": "b" }] },
        "createdAt": "2026-01-01T00:00:00Z", "updatedAt": "2026-01-01T00:00:00Z" })
        .into(),
    );
    let mut rt = abierta(p);
    let mut suyas = opencode_kit::model::user_files("con-foto").to_vec();
    assert_eq!(suyas.len(), 2);
    for a in &mut suyas {
        a.media = None;
        a.bytes = foto().into();
    }
    opencode_kit::model::set_user_files("con-foto", suyas);
    cuadros(&mut rt, 5);
    crate::devices_pruebas::guardar_foto(&mut rt, "foto-mandada");
    rt.update(|s, tx| s.abrir_enlace("t3-context://v1/image/image_x", tx));
    for _ in 0..200 {
        cuadros(&mut rt, 1);
        if rt.state().media_store().viewing.is_some() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let abierta = rt
        .state()
        .media_store()
        .viewing
        .as_ref()
        .expect("no se abrió");
    assert_eq!(abierta.id(), "user-attachments:con-foto:1");
}

/// Un `html_render` seguido de una respuesta de texto y trabajo previo queda visible fuera de
/// "Worked for" incluso cuando "Worked for" está plegado.
#[test]
fn html_render_queda_visible_fuera_de_worked_for() {
    let p = crate::pruebas::proyeccion(
        "h-html",
        json!([
            {
                "id": "u1", "messageId": "m1", "type": "user_message", "runId": "r1",
                "status": "completed", "ordinal": 0, "inputIntent": "turn_start",
                "text": "mostrame un grafico",
                "createdAt": "2026-01-01T00:00:00Z", "updatedAt": "2026-01-01T00:00:00Z"
            },
            {
                "id": "c1", "type": "command_execution", "runId": "r1",
                "status": "completed", "ordinal": 1, "input": "echo ok", "exitCode": 0,
                "createdAt": "2026-01-01T00:00:01Z", "updatedAt": "2026-01-01T00:00:02Z"
            },
            {
                "id": "h1", "type": "dynamic_tool", "runId": "r1",
                "status": "completed", "ordinal": 2,
                "toolName": "mcp__t3-code__html_render",
                "output": {
                    "content": [{
                        "type": "text",
                        "text": "{\"htmlRender\":{\"attachmentId\":\"att-chart\",\"title\":\"Ventas Q4\",\"height\":320}}"
                    }]
                },
                "createdAt": "2026-01-01T00:00:03Z", "updatedAt": "2026-01-01T00:00:04Z"
            },
            {
                "id": "a1", "messageId": "m2", "type": "assistant_message", "runId": "r1",
                "status": "completed", "ordinal": 3, "streaming": false,
                "text": "Listo, ahí tenés el gráfico.",
                "createdAt": "2026-01-01T00:00:05Z", "updatedAt": "2026-01-01T00:00:06Z"
            }
        ]),
    );
    let mut rt = abierta(p);
    assert!(
        hay(&rt, "html-render-att-chart"),
        "la tarjeta de html_render quedó escondida dentro de Worked for"
    );
    let alto_tarjeta = rt
        .runtime()
        .elements()
        .into_iter()
        .rfind(|e| e.key.as_deref() == Some("html-render-att-chart"))
        .unwrap()
        .rect[3];
    assert!(alto_tarjeta < 80.0, "tarjeta inicial {alto_tarjeta}");

    // Cuando llega la captura PNG del WebView/WKWebView, la fila se redibuja inline al tamaño real.
    let w = 640u32;
    let h = 360u32;
    let mut px = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let barra = y > 80
                && y < 300
                && (x % 80) > 16
                && (x % 80) < 64
                && y > 300 - ((x / 80 + 1) * 28);
            if barra {
                px.extend_from_slice(&[56, 189, 248, 255]);
            } else {
                px.extend_from_slice(&[24, 26, 32, 255]);
            }
        }
    }
    let png = rune::image::encode_png_rgba8(w, h, &px).unwrap();
    let ancho_chat = rt.state().content_width();
    let escala = rt.state().escala.get().max(1.0);
    crate::html_vista::inyectar_png_prueba("att-chart", true, ancho_chat, escala, png);
    cuadros(&mut rt, 4);
    let alto_inline = rt
        .runtime()
        .elements()
        .into_iter()
        .rfind(|e| e.key.as_deref() == Some("html-render-att-chart"))
        .unwrap()
        .rect[3];
    assert!(
        alto_inline > alto_tarjeta + 100.0,
        "debió crecer al tamaño inline: tarjeta={alto_tarjeta}, inline={alto_inline}"
    );
    crate::devices_pruebas::guardar_foto(&mut rt, "html-render-inline");
}

/// Fotos por referencia (`media:`), imágenes Markdown y adjuntos de respuesta despiertan el
/// redibujo automáticamente vía `session_view::poll` -> `media_store().poll()`.
#[test]
fn fotos_por_ref_y_markdown_se_descargan_y_decodifican() {
    let png = foto();
    let p = crate::pruebas::proyeccion(
        "h-img",
        json!([
            {
                "id": "u-img", "messageId": "m1", "type": "user_message", "runId": "r1",
                "status": "completed", "ordinal": 0, "inputIntent": "turn_start",
                "text": "mira esto",
                "attachments": [{
                    "type": "image", "id": "att-u1", "name": "foto.png",
                    "mimeType": "image/png", "sizeBytes": 1234
                }],
                "createdAt": "2026-01-01T00:00:00Z", "updatedAt": "2026-01-01T00:00:00Z"
            },
            {
                "id": "a-img", "messageId": "m2", "type": "assistant_message", "runId": "r1",
                "status": "completed", "ordinal": 1, "streaming": false,
                "text": "Acá tenés:\n\n![captura](/tmp/captura.png)",
                "attachments": [{
                    "type": "image", "id": "att-a1", "name": "salida.png",
                    "mimeType": "image/png", "sizeBytes": 1234
                }],
                "createdAt": "2026-01-01T00:00:01Z", "updatedAt": "2026-01-01T00:00:02Z"
            }
        ]),
    );
    let mut rt = abierta(p);
    let png_ref = png.clone();
    let png_md = png.clone();
    rt.update(|s, _| {
        s.vista
            .media
            .set_fetch(std::sync::Arc::new(move |_| Ok(png_ref.clone())));
        s.vista.media.markdown.set_fetch(
            std::sync::Arc::new(move |_, _| Ok(png_md.clone())),
            std::sync::Arc::new(|_| Err("no web".into())),
        );
    });
    // Deja correr poll y decodificación hasta que ambas fotos estén listas.
    let mut listas = false;
    for _ in 0..80 {
        cuadros(&mut rt, 1);
        let u = opencode_kit::model::user_files("item-0");
        let user_ok = !u.is_empty()
            && rt
                .state()
                .media_store()
                .image(&u[0])
                .is_some_and(|img| img.is_ready() && img.error().is_none());
        let md_ok = rt
            .state()
            .media_store()
            .markdown
            .image(None, "/tmp/captura.png")
            .is_some_and(|img| img.is_ready() && img.error().is_none());
        let att_ok = rt
            .state()
            .media_store()
            .markdown
            .image(None, "/__t3_att__/h-img/att-a1/salida.png")
            .is_some_and(|img| img.is_ready() && img.error().is_none());
        if user_ok && md_ok && att_ok {
            listas = true;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(15));
    }
    assert!(
        listas,
        "no terminaron de decodificarse las imágenes de usuario, markdown y respuesta"
    );
    cuadros(&mut rt, 5);
    crate::devices_pruebas::guardar_foto(&mut rt, "chat-fotos");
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
        let vista = |rt: &Banco| {
            let p = directo.thread(&id).unwrap();
            let mut suyos = p.visible_turn_items.iter().rev().map(|v| &v.item);
            let mio = suyos.find(|i| i["type"] == "user_message")?;
            let fotos = opencode_kit::model::user_files(mio["id"].as_str()?);
            let store = rt.state().media_store();
            Some(
                fotos
                    .iter()
                    .map(|f| store.bytes(f).map_or(0, |b| b.len()))
                    .collect::<Vec<_>>(),
            )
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
        rt.update(|s, tx| {
            let texto = &mut s.escrito_mut().texto;
            texto.replace_text("guion\ndi La vi.\nfin\n");
            tx.focus(ESCRIBIR, false);
        });
        cuadros(&mut rt, 2);
        let imagen = ClipboardImage::from_png(foto()).unwrap();
        rt.runtime_mut()
            .paste_content(ClipboardContent::new("").with_image(imagen));
        cuadros(&mut rt, 3);
        assert_eq!(nombres(&rt), ["image.png"]);
        crate::devices_pruebas::guardar_foto(&mut rt, "foto-antes");
        tecla(&mut rt, Key::Enter);
        cuadros(&mut rt, 3);
        crate::devices_pruebas::guardar_foto(&mut rt, "foto-saliendo");
        esperar(&mut rt, "la respuesta", |rt| dicho(rt).contains("La vi."));
        esperar(&mut rt, "la foto", |rt| {
            vista(rt) == Some(vec![foto().len()])
        });
        // El servidor guarda dónde va en el texto, como las que manda T3.
        let p = directo.thread(&id).unwrap();
        let mio = p.messages.iter().rev().find(|m| m["role"] == "user");
        let mio = mio.unwrap();
        let registro = &mio["context"]["records"][0];
        assert_eq!(registro["kind"], "image", "{mio}");
        let enlace = format!(
            "t3-context://v1/image/{}",
            registro["contextId"].as_str().unwrap()
        );
        assert!(mio["text"].as_str().unwrap().contains(&enlace), "{mio}");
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
