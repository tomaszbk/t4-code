//! Copiar una tabla de una respuesta, como `components/chat/MarkdownTable.tsx` de T3: un botón
//! debajo, a la derecha, y un menú con el formato.
//!
//! Rune no deja agregarle nada a una tabla, así que el botón es un bloque propio que
//! `archivos::enlazar` escribe después de ella con la tabla original adentro.

use std::hash::{DefaultHasher, Hash, Hasher};

use rune::{Align, ClipboardContent, Cursor, El, Side, Tx, col, icon, row, text};
use rune_markdown::{Event, Options, Parser, Tag, TagEnd};
use session_view::palette::Pal;

use crate::app::App;
use crate::compositor::Menu;
use crate::compositor_ver::flotante;
use crate::iconos as i;
use crate::tema::{Tema, sm};

/// Una tabla no puede tener esta línea.
pub const ABRE: &str = "~~~~~~~~t4-host";

/// El bloque que se escribe después de una tabla.
pub fn bloque(tabla: &str) -> String {
    let salto = if tabla.ends_with('\n') { "" } else { "\n" };
    format!("{salto}{ABRE}\n{tabla}{salto}~~~~~~~~\n")
}

/// Dónde están esos bloques en un texto que ya los tiene.
pub fn bloques(texto: &str) -> Vec<std::ops::Range<usize>> {
    let abren = texto.match_indices(ABRE).map(|(i, _)| i);
    abren
        .map(|i| {
            let fin = texto[i + ABRE.len()..].find("\n~~~~~~~~\n");
            i..fin.map_or(texto.len(), |n| i + ABRE.len() + n)
        })
        .collect()
}

/// La tabla que se está por copiar.
#[derive(Clone)]
pub struct Tabla {
    clave: String,
    texto: String,
}

fn clave(tabla: &str) -> String {
    let mut h = DefaultHasher::new();
    tabla.trim_end().hash(&mut h);
    format!("copiar-tabla-{:x}", h.finish())
}

pub fn boton(p: &Pal, tabla: &str) -> El {
    let suya = Tabla {
        clave: clave(tabla),
        texto: tabla.trim_end().to_owned(),
    };
    let b = row()
        .key(suya.clave.clone())
        .role("button")
        .label("Copy table")
        .help("Copy table")
        .size(24.0, 24.0)
        .center()
        .radius(6.0)
        .cursor(Cursor::Pointer)
        .hover_fill(p.hover)
        .on_press(move |s: &mut App, tx: &mut Tx| {
            s.comp.tabla = Some(suya.clone());
            s.abrir_menu(Menu::Tabla, tx);
        })
        .child(icon(&i::COPIAR, 12.0).color(p.muted));
    // Más cerca de la tabla que un párrafo. El margen de la caja de afuera lo pone Rune.
    let cerca = row().w_full().h(24.0).mt(-8.0).justify_end().child(b);
    col().w_full().h(16.0).child(cerca)
}

pub fn menu(s: &App, t: &Tema) -> Option<El> {
    let tabla = s.comp.tabla.as_ref()?;
    let c = &t.c;
    let opcion = |clave: &'static str, dice: &'static str, copiar: fn(&str) -> ClipboardContent| {
        row()
            .key(clave)
            .role("menuitem")
            .label(dice)
            .w_full()
            .h(28.0)
            .px(8.0)
            .radius(6.0)
            .center_y()
            .cursor(Cursor::Pointer)
            .hover_fill(c.accent)
            .child(text(dice).font(sm(400.0)).color(c.foreground))
            .on_press(move |s: &mut App, tx: &mut Tx| {
                if let Some(t) = s.comp.tabla.take() {
                    tx.copy_rich(copiar(&t.texto));
                }
                s.cerrar_menu(tx);
            })
    };
    let menu = flotante("menu-tabla", tabla.clave.clone(), t)
        .anchored(tabla.clave.clone(), Side::Bottom, Align::End, 4.0)
        .role("menu")
        .label("Copy table")
        .w(168.0)
        .px(4.0)
        .py(4.0)
        .child(opcion("tabla-markdown", "Copy as Markdown", |t| {
            ClipboardContent::new(t)
        }))
        .child(opcion("tabla-csv", "Copy as CSV", |t| {
            ClipboardContent::new(csv(t))
        }))
        .child(opcion("tabla-html", "Copy as HTML", |t| {
            let html = html(t);
            ClipboardContent::new(html.clone()).with_html(html)
        }));
    Some(menu)
}

/// El texto de cada celda. La primera fila son los títulos.
fn celdas(tabla: &str) -> Vec<Vec<String>> {
    let opciones = Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH;
    let (mut filas, mut adentro) = (Vec::<Vec<String>>::new(), false);
    for e in Parser::new_ext(tabla, opciones) {
        match e {
            Event::Start(Tag::TableHead | Tag::TableRow) => filas.push(Vec::new()),
            Event::Start(Tag::TableCell) => {
                adentro = true;
                filas
                    .last_mut()
                    .map(|f| f.push(String::new()))
                    .unwrap_or_default();
            }
            Event::End(TagEnd::TableCell) => adentro = false,
            Event::Text(t) | Event::Code(t) if adentro => {
                if let Some(celda) = filas.last_mut().and_then(|f| f.last_mut()) {
                    celda.push_str(&t);
                }
            }
            Event::InlineHtml(t) if adentro && t.starts_with("<br") => {
                if let Some(celda) = filas.last_mut().and_then(|f| f.last_mut()) {
                    celda.push(' ');
                }
            }
            _ => {}
        }
    }
    filas
}

fn csv(tabla: &str) -> String {
    let celda = |c: &String| match c.contains(['"', ',', '\n']) || c.trim() != c {
        true => format!("\"{}\"", c.replace('"', "\"\"")),
        false => c.clone(),
    };
    let fila = |f: &Vec<String>| f.iter().map(celda).collect::<Vec<_>>().join(",");
    celdas(tabla)
        .iter()
        .map(fila)
        .collect::<Vec<_>>()
        .join("\n")
}

fn html(tabla: &str) -> String {
    let limpio = |c: &str| {
        let c = c.replace('&', "&amp;").replace('<', "&lt;");
        c.replace('>', "&gt;").replace('"', "&quot;")
    };
    let fila = |f: &Vec<String>, tag: &str| {
        let borde = "border: 1px solid #d0d7de; padding: 6px 13px;";
        let una = |c: &String| format!("<{tag} style=\"{borde}\">{}</{tag}>", limpio(c));
        format!("<tr>{}</tr>\n", f.iter().map(una).collect::<String>())
    };
    let todas = celdas(tabla);
    let Some((titulos, filas)) = todas.split_first() else {
        return String::new();
    };
    let cuerpo: String = filas.iter().map(|f| fila(f, "td")).collect();
    format!(
        "<table style=\"border-collapse: collapse;\">\n<thead>\n{}</thead>\n<tbody>\n{cuerpo}</tbody>\n</table>",
        fila(titulos, "th")
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const T: &str =
        "| Paso | Con, coma |\n| --- | --- |\n| **Leer** `a` | dice \"1 < 2\" y<br>más |";

    #[test]
    fn se_copia_como_csv_y_html() {
        assert_eq!(
            csv(T),
            "Paso,\"Con, coma\"\nLeer a,\"dice \"\"1 < 2\"\" y más\""
        );
        let h = html(T);
        assert!(
            h.contains(">Paso</th>") && h.contains(">dice &quot;1 &lt; 2&quot; y más</td>"),
            "{h}"
        );
    }

    #[test]
    fn el_boton_abre_el_menu_y_copia() {
        use crate::pruebas::{clic, cuadros, hay, proyeccion};
        let dice = format!("Va:\n\n{T}\n\nListo.");
        let mut p = proyeccion(
            "h",
            serde_json::json!([
                { "type": "user_message", "status": "completed", "text": "hola" },
                { "type": "assistant_message", "status": "completed", "text": dice },
            ]),
        );
        p.thread = crate::pruebas_compositor::hilo(&[]).thread;
        let mut rt = crate::pruebas_compositor::abierta(p);
        cuadros(&mut rt, 10);
        let boton = clave(T);
        assert!(hay(&rt, &boton));
        clic(&mut rt, &boton);
        assert!(hay(&rt, "menu-tabla"));
        clic(&mut rt, "tabla-csv");
        cuadros(&mut rt, 3);
        assert!(!hay(&rt, "menu-tabla"));
        rt.update(|_, tx| tx.focus(crate::compositor::ESCRIBIR, false));
        let cmd = rune::Mods {
            cmd: true,
            logo: true,
            ..rune::Mods::default()
        };
        crate::pruebas_compositor::con(&mut rt, rune::Key::Command('v'), cmd);
        cuadros(&mut rt, 10);
        assert_eq!(crate::pruebas_compositor::escrito(&rt), csv(T));
    }
}
