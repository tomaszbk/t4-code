//! Cómo se ven los archivos: el árbol con su buscador, y cada archivo con sus migas y sus botones.
//!
//! Medidas de `FileBrowserPanel.tsx`, `FilePreviewPanel.tsx`, `FileBreadcrumbs.tsx` y
//! `OpenInPicker.tsx` de T3 Code (MIT), y de `@pierre/trees`, que dibuja el árbol. El editor es el
//! de Rune, con los colores de T3.

use opencode_code_view::scroll_bar;
use opencode_ui::palette::kit;
use rune::{
    Align, Cursor, El, GrowthSpec, PointerPress, Side as Lado, SurfaceFit, TextStyle, Tx, col, el,
    icon, row, spacer, text, text_input,
};
use rune_kit::CodeEditor;
use rune_kit::code_editor::GutterLineFill;
use rune_kit::syntax::{SyntaxTheme, lang_for_path};

use crate::app::App;
use crate::barra::boton_con;
use crate::barra_acciones_ver::{sombra_de_menu, superficie, tapa};
use crate::cambios_ver::llave;
use crate::carpeta::{Abierto, BUSCAR, CODIGO, Que};
use crate::detalles_ver::dibujo_de;
use crate::iconos as i;
use crate::panel::rollo;
use crate::tema::{Tema, letra, sm, xs};

/// Lo que miden una fila del árbol y un renglón de código.
const FILA: f32 = 24.0;
const RENGLON: f32 = 20.0;
/// Lo que ocupa cada letra del código.
const LETRA: f32 = 7.8;
/// Los anchos del árbol, y lo que se le deja al archivo.
const ARBOL: f32 = 256.0;
const ARBOL_MINIMO: f32 = 160.0;
const ARBOL_MAXIMO: f32 = 560.0;
const ARCHIVO: f32 = 256.0;
/// Entre las migas y lo de abajo.
const ENCABEZADO: f32 = 40.0;
/// Con los bordes, el ancho del texto dibujado (`max-w-4xl`).
const MARKDOWN: f32 = 896.0;

fn mono() -> TextStyle {
    letra(13.0, RENGLON, 400.0).mono()
}

/// La clave de una fila del árbol.
pub fn clave(ruta: &str) -> String {
    format!("archivos-hoja-{ruta}")
}

/// La pestaña del árbol solo.
pub fn arbol(s: &App) -> El {
    col()
        .key("archivos")
        .grow(1.0)
        .shrink()
        .min_h(0.0)
        .w_full()
        .child(explorador(s, s.tema()))
}

/// La pestaña de un archivo.
pub fn archivo(s: &App, id: u64) -> El {
    let t = s.tema();
    let caja = col().key("archivo").grow(1.0).shrink().min_h(0.0).w_full();
    let Some(a) = s.carpeta.abierto(id) else {
        return caja;
    };
    let con_arbol = !s.carpeta.ajustes.sin_arbol;
    let ancho = ancho_del_arbol(s);
    let resto = s.ancho_del_panel() - if con_arbol { ancho } else { 0.0 };
    caja.child(encabezado(s, a, t))
        .children(a.choca.then(|| cambio_en_el_disco(a, t)))
        .children(a.cortado.map(|bytes| {
            let bytes = crate::formato::total(bytes);
            aviso_arriba(
                format!("Preview limited to the first 1 MB of a {bytes} byte file."),
                t,
            )
        }))
        .child(
            row()
                .w_full()
                .grow(1.0)
                .shrink()
                .min_h(0.0)
                .child(
                    col()
                        .grow(1.0)
                        .shrink()
                        .min_w(0.0)
                        .h_full()
                        .child(contenido(s, a, resto, t)),
                )
                .children(con_arbol.then(|| al_costado(s, ancho, t))),
        )
}

fn aviso_arriba(dice: String, t: &Tema) -> El {
    text(dice)
        .key("archivo-aviso")
        .font(letra(11.0, 16.0, 400.0))
        .color(t.c.muted_foreground)
        .wrap()
        .w_full()
        .px(12.0)
        .py(6.0)
        .border_sides([0.0, 0.0, 1.0, 0.0], t.c.border)
}

fn cambio_en_el_disco(a: &Abierto, t: &Tema) -> El {
    let c = &t.c;
    let id = a.id;
    let boton = |clave: &'static str, dice: &'static str| {
        row()
            .key(clave)
            .role("button")
            .label(dice)
            .h(24.0)
            .px(8.0)
            .radius(6.0)
            .center_y()
            .shrink_by(0.0)
            .border(1.0, c.input)
            .cursor(Cursor::Pointer)
            .hover_fill(c.accent)
            .child(text(dice).font(xs(500.0)).color(c.foreground))
    };
    row()
        .key("archivo-choca")
        .role("status")
        .w_full()
        .px(12.0)
        .py(6.0)
        .gap(8.0)
        .center_y()
        .flex_wrap()
        .border_sides([0.0, 0.0, 1.0, 0.0], c.border)
        .child(
            text("The file changed on disk while you were editing. Saving replaces that change.")
                .font(xs(400.0))
                .color(c.muted_foreground)
                .wrap()
                .grow(1.0)
                .shrink()
                .min_w(192.0),
        )
        .child(
            boton("archivo-pisar", "Save")
                .disabled(a.guardando)
                .on_press(move |s: &mut App, _: &mut Tx| s.pisar_archivo(id)),
        )
        .child(
            boton("archivo-soltar", "Load the file and drop my changes")
                .disabled(a.guardando)
                .on_press(move |s: &mut App, tx: &mut Tx| s.soltar_edicion(id, tx)),
        )
}

// --------------------------------------------------------------------------- Las migas y los botones

fn encabezado(s: &App, a: &Abierto, t: &Tema) -> El {
    row()
        .key("archivo-encabezado")
        .w_full()
        .h(28.0)
        .mb(ENCABEZADO - 28.0)
        .pl(14.0)
        .pr(12.0)
        .gap(8.0)
        .center_y()
        .shrink_by(0.0)
        .child(migas(s, a, t))
        .children(programas(s, a, t))
        .children(botones(s, a, t))
}

fn migas(s: &App, a: &Abierto, t: &Tema) -> El {
    let c = &t.c;
    let miga = |dice: &str, ultima: bool| {
        text(dice.to_owned())
            .font(xs(if ultima { 500.0 } else { 400.0 }))
            .color(if ultima {
                c.foreground
            } else {
                c.muted_foreground
            })
            .single_line()
            .shrink_by(0.0)
    };
    let separa = || {
        icon(&i::DERECHA, 14.0)
            .color(c.muted_foreground.alpha(0.6))
            .mx(4.0)
            .shrink_by(0.0)
    };
    let proyecto = s.proyecto_abierto();
    let mut v = vec![miga(&proyecto, false)];
    let partes: Vec<&str> = a.ruta.split('/').collect();
    for (n, parte) in partes.iter().enumerate() {
        v.push(separa());
        if n + 1 == partes.len() {
            v.push(miga(parte, true).key("archivo-miga"));
            break;
        }
        let ruta = partes[..=n].join("/");
        v.push(
            miga(parte, false)
                .key(format!("archivo-miga-{ruta}"))
                .role("button")
                .label(format!("Show {parte} in the file explorer"))
                .cursor(Cursor::Pointer)
                .on_press(move |s: &mut App, tx: &mut Tx| s.mostrar_carpeta(&ruta, tx)),
        );
    }
    // Si no entran, se ven las últimas.
    row()
        .key("archivo-migas")
        .role("navigation")
        .label("File path")
        .help(a.ruta.clone())
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .h_full()
        .justify_end()
        .clip_rounded(0.0)
        .child(row().h_full().center_y().shrink_by(0.0).children(v))
        .child(spacer())
}

/// Con qué abrirlo: el programa elegido, y la flecha para elegir otro.
fn programas(s: &App, a: &Abierto, t: &Tema) -> Option<El> {
    let c = &t.c;
    let (programa, nombre) = s.programa_preferido()?;
    let ruta = a.ruta.clone();
    let mitad = |clave: &'static str, dice: String| {
        el().key(clave)
            .role("button")
            .label(dice.clone())
            .help(dice)
            .h(22.0)
            .center()
            .cursor(Cursor::Pointer)
            .hover_fill(c.accent)
    };
    Some(
        row()
            .key("archivo-programas")
            .role("group")
            .label("Open in editor")
            .w(50.0)
            .h(24.0)
            .radius(8.0)
            .clip_rounded(8.0)
            .border(1.0, c.input)
            .padding(1.0)
            .shrink_by(0.0)
            .child(
                mitad("archivo-abrir", format!("Open in {nombre}"))
                    .w(24.0)
                    .on_press(move |s: &mut App, tx: &mut Tx| {
                        s.abrir_afuera_con(&ruta, programa, tx)
                    })
                    .child(dibujo_de(programa, t)),
            )
            .child(el().w(1.0).h_full().fill(c.input))
            .child(
                mitad("archivo-elegir", "Choose editor".into())
                    .grow(1.0)
                    .expanded(s.carpeta.programas)
                    .on_press(|s: &mut App, _: &mut Tx| s.carpeta.programas ^= true)
                    .child(icon(&i::ABAJO, 16.0).color(c.muted_foreground)),
            ),
    )
}

fn botones(s: &App, a: &Abierto, t: &Tema) -> Vec<El> {
    let aj = &s.carpeta.ajustes;
    let mut v = Vec::new();
    if matches!(a.que, Que::Texto) {
        let ajusta = !aj.sin_ajuste;
        let dice = if ajusta { "Disable" } else { "Enable" };
        v.push(
            llave(
                "archivo-ajuste",
                &i::AJUSTAR,
                format!("{dice} word wrap"),
                ajusta,
                t,
            )
            .on_press(|s: &mut App, tx: &mut Tx| {
                s.carpeta.ajustes.sin_ajuste ^= true;
                s.anotar(tx);
            }),
        );
        if a.dibujable() {
            let dice = match aj.dibujado {
                true => "Show markdown source",
                false => "Show rendered markdown",
            };
            v.push(
                llave("archivo-dibujar", &i::OJO, dice.into(), aj.dibujado, t).on_press(
                    |s: &mut App, tx: &mut Tx| {
                        s.carpeta.ajustes.dibujado ^= true;
                        s.anotar(tx);
                    },
                ),
            );
        }
        let id = a.id;
        let clave = format!("archivo-copia-{id}");
        let copiado = session_view::copied::is_copied(s, &clave);
        let (dibujo, dice) = match copiado {
            true => (&i::TILDE, "Copied"),
            false => (&i::COPIAR, "Copy contents"),
        };
        v.push(
            boton_con(
                "archivo-copiar",
                icon(dibujo, 14.0).color(t.c.muted_foreground),
                dice,
                t,
            )
            .on_press(move |s: &mut App, tx: &mut Tx| {
                let Some(a) = s.carpeta.abierto(id) else {
                    return;
                };
                tx.copy(a.texto.text.to_string());
                session_view::copied::mark_copied(s, clave.clone(), tx);
            }),
        );
    }
    let abierto = !aj.sin_arbol;
    let dice = if abierto { "Hide" } else { "Show" };
    v.push(
        llave(
            "archivo-arbol",
            &i::ARBOL,
            format!("{dice} file explorer"),
            abierto,
            t,
        )
        .on_press(|s: &mut App, tx: &mut Tx| {
            s.carpeta.ajustes.sin_arbol ^= true;
            s.anotar(tx);
        }),
    );
    v
}

// ------------------------------------------------------------------------------------- El archivo

fn contenido(s: &App, a: &Abierto, ancho: f32, t: &Tema) -> El {
    let medio = |clave: &'static str, dice: String, color| {
        col().key(clave).grow(1.0).w_full().px(24.0).center().child(
            text(dice)
                .font(xs(400.0))
                .color(color)
                .align(Align::Center)
                .wrap(),
        )
    };
    match &a.que {
        Que::Cargando => medio(
            "archivo-cargando",
            "Loading file…".into(),
            t.c.muted_foreground,
        )
        .role("status"),
        Que::Falla(por) => medio("archivo-falla", por.clone(), t.c.error),
        Que::Imagen(m) if m.error().is_some() => {
            medio("archivo-falla", "Unable to load image.".into(), t.c.error)
        }
        Que::Imagen(m) => {
            let caja = col().key("archivo-imagen").grow(1.0).w_full().center();
            let Some([an, al]) = m.intrinsic_size().filter(|_| m.is_ready()) else {
                return caja;
            };
            let alto = s.alto.get() - 52.0 - ENCABEZADO - 32.0;
            let entra = ((ancho - 32.0) / an.max(1.0))
                .min(alto / al.max(1.0))
                .clamp(0.0, 1.0);
            caja.child(
                el().role("img")
                    .label(a.nombre().to_owned())
                    .size((an * entra).max(1.0), (al * entra).max(1.0))
                    .pixels_fit(m.pixels(), SurfaceFit::Fit),
            )
        }
        Que::Texto if s.carpeta.ajustes.dibujado && a.dibujable() => rollo("archivo-dibujado")
            .child(
                row().w_full().justify_center().child(
                    col()
                        .grow(1.0)
                        .shrink()
                        .min_w(0.0)
                        .max_w(MARKDOWN)
                        .px(24.0)
                        .py(20.0)
                        .child(session_view::timeline::markdown_view::<App>(
                            &t.pal,
                            sin_encabezado(&a.texto.text),
                            1.0,
                            false,
                        )),
                ),
            ),
        Que::Texto => codigo(s, a, t),
    }
}

/// Lo que va entre `---` al principio son datos, no texto.
fn sin_encabezado(texto: &str) -> &str {
    let Some(resto) = texto.strip_prefix("---\n") else {
        return texto;
    };
    match resto.split_once("\n---\n") {
        Some((_, cuerpo)) => cuerpo,
        None => texto,
    }
}

fn codigo(s: &App, a: &Abierto, t: &Tema) -> El {
    let id = a.id;
    let mut k = (*kit(&t.pal)).clone();
    let sintaxis = t.pal.syntax.syntax(
        SyntaxTheme::from_kit(&k),
        t.c.success_foreground,
        t.c.error_foreground,
    );
    k.c.layer_01 = t.codigo.fondo.alpha(0.0);
    k.c.border_muted = t.codigo.fondo.alpha(0.0);
    k.c.text_faint = t.cambios.numero;
    k.c.hover = t.codigo.renglon;
    let lineas = a.texto.text.bytes().filter(|b| *b == b'\n').count() + 1;
    let hasta = a.texto.focus.min(a.texto.text.len());
    let renglon = a.texto.text.as_bytes()[..hasta].iter();
    let renglon = renglon.filter(|b| **b == b'\n').count();
    let cifras = lineas.ilog10() + 1;
    let margen = ((cifras + 3) as f32 * LETRA).round();
    let fijo = a.fijo() || s.comp.solo_mira(a.entorno());
    let editor = CodeEditor::new(&a.texto)
        .key(CODIGO)
        .label(a.ruta.clone())
        .plain()
        .language_opt(lang_for_path(&a.ruta).map(str::to_owned))
        .syntax_theme(sintaxis)
        .style(mono())
        .gutter_width(margen)
        .gutter_line_fill(GutterLineFill::line(renglon).number_color(t.codigo.numero))
        .padding(10.0, 8.0)
        .wrap_anywhere(!s.carpeta.ajustes.sin_ajuste)
        .highlight_matching_brackets(false)
        .auto_close_pairs(false)
        .caret_color(t.codigo.cursor)
        .selection_color(t.c.primary.alpha(0.35))
        .scroll_bar_styled(scroll_bar(&t.pal))
        .layout_handle(&a.plano)
        .read_only(fijo)
        .on_edit_opt(move |s: &mut App| s.carpeta.abierto_mut(id).map(|a| &mut a.texto))
        .on_change(move |s: &mut App, tx: &mut Tx| s.edito_archivo(id, tx));
    let mut editor = editor.build(&k).h_full();
    // Rune les deja diez puntos de cada lado.
    a_la_derecha(&mut editor, margen - 20.0);
    let renglones = a.plano.snapshot().map_or(lineas, |p| p.visual_row_count());
    let alto = renglones as f32 * RENGLON + 16.0;
    el().key("archivo-texto")
        .w_full()
        .grow(1.0)
        .shrink()
        .min_h(0.0)
        .child(
            // Debajo de la última línea se ve el fondo del panel.
            el().key("archivo-fondo")
                .pin(Some(0.0), Some(0.0), Some(0.0), None)
                .h(alto)
                .inert()
                .fill(t.codigo.fondo),
        )
        .child(editor)
}

/// Rune solo alinea a la derecha un texto que puede partirse, y los números no pueden.
fn a_la_derecha(e: &mut El, ancho: f32) {
    for h in &mut e.children {
        let clave = h.key.as_deref().unwrap_or_default();
        if clave == "gutter-numbers" || clave.starts_with("gutter-line-") {
            *h = std::mem::replace(h, el()).w(ancho).wrap();
        } else {
            a_la_derecha(h, ancho);
        }
    }
}

// --------------------------------------------------------------------------------------- El árbol

fn ancho_del_arbol(s: &App) -> f32 {
    let pedido = s.carpeta.ajustes.ancho_arbol.unwrap_or(ARBOL);
    ajustado(pedido, s.ancho_del_panel())
}

fn ajustado(ancho: f32, panel: f32) -> f32 {
    let tope = ARBOL_MAXIMO.min(panel - ARCHIVO).max(ARBOL_MINIMO);
    ancho.clamp(ARBOL_MINIMO, tope).round()
}

/// El árbol a la derecha de un archivo.
fn al_costado(s: &App, ancho: f32, t: &Tema) -> El {
    let panel = s.ancho_del_panel();
    let tirador = el()
        .key("archivos-ancho")
        .role("separator")
        .label("Resize file explorer")
        .pin(Some(-4.0), Some(0.0), None, Some(0.0))
        .w(8.0)
        .paint_order(2)
        .cursor(Cursor::ResizeColumn)
        .on_drag(move |s: &mut App, d: &mut rune::Drag, tx: &mut Tx| {
            if d.phase == rune::Phase::Down {
                d.data = ancho;
            }
            tx.instant();
            s.carpeta.ajustes.ancho_arbol = Some(ajustado(d.data - d.dx, panel));
            s.anotar(tx);
        });
    el().key("archivos-costado")
        .role("complementary")
        .label("File explorer")
        .w(ancho)
        .h_full()
        .shrink_by(0.0)
        .border_sides([0.0, 0.0, 0.0, 1.0], t.c.border)
        .child(col().w_full().h_full().pl(1.0).child(explorador(s, t)))
        .child(tirador)
}

fn explorador(s: &App, t: &Tema) -> El {
    let c = &s.carpeta;
    let nota = |clave: &'static str, dice: &'static str, aire: f32| {
        text(dice)
            .key(clave)
            .role("status")
            .font(xs(400.0))
            .color(t.c.muted_foreground)
            .wrap()
            .px(12.0)
            .py(aire)
    };
    let falla = c.falla().map(|por| {
        text(format!("{por} Click to retry."))
            .font(letra(12.0, 19.5, 400.0))
            .color(t.c.error)
            .wrap()
            .key("archivos-falla")
            .role("button")
            .w_full()
            .padding(16.0)
            .cursor(Cursor::Pointer)
            .on_press(|s: &mut App, tx: &mut Tx| s.releer_archivos(tx))
    });
    let busqueda = c.busqueda.as_ref().filter(|_| c.filtrando());
    let mas = busqueda.is_some_and(|b| b.mas) && !c.cargando();
    let nada = c.hojas.is_empty() && !c.cargando() && falla.is_none();
    col()
        .key("archivos-explorador")
        .grow(1.0)
        .shrink()
        .min_h(0.0)
        .w_full()
        .child(buscador(s, t))
        .children(falla)
        .children(mas.then(|| {
            nota(
                "archivos-mas",
                "More matches available. Refine your search.",
                4.0,
            )
        }))
        .children(
            (c.cargando() && c.hojas.is_empty())
                .then(|| nota("archivos-cargando", "Loading files…", 4.0)),
        )
        .children(
            (nada && busqueda.is_some())
                .then(|| nota("archivos-ninguno", "No matching files.", 16.0)),
        )
        .child(
            rollo("archivos-rollo").child(
                col()
                    .key("archivos-filas")
                    .role("tree")
                    .label("Files")
                    .w_full()
                    .pb(8.0)
                    .growth(GrowthSpec::default())
                    .virtual_rows(
                        c.hojas.len(),
                        FILA,
                        |s: &App, n| match s.carpeta.hojas.get(n) {
                            Some(h) => clave(&h.ruta).into(),
                            None => "".into(),
                        },
                        hoja,
                    ),
            ),
        )
}

fn buscador(s: &App, t: &Tema) -> El {
    let c = &s.carpeta;
    let k = &t.c;
    let chico = |clave: &'static str, dibujo: El, dice: &'static str| {
        boton_con(clave, dibujo, dice, t)
            .size(24.0, 24.0)
            .radius(6.0)
    };
    let releer = match c.leyendo() && !c.cargando() {
        true => icon(&i::RECARGAR_TODO, 14.0)
            .color(k.muted_foreground)
            .looping(rune::LoopSpec::rotation(1.0).essential(true)),
        false => icon(&i::RECARGAR_TODO, 14.0).color(k.muted_foreground),
    };
    let dice = if c.leyendo() {
        "Refreshing…"
    } else {
        "Refresh files"
    };
    let campo = text_input(&c.busca, sm(400.0))
        .key(BUSCAR)
        .label(format!("Search {} files", s.proyecto_abierto()))
        .placeholder("Search files", k.muted_foreground)
        .color(k.foreground)
        .caret(k.foreground, k.primary.alpha(0.35))
        .spellcheck(false)
        .no_focus_ring()
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .on_edit(|s: &mut App| &mut s.carpeta.busca)
        .on_input_change(|s: &mut App, tx: &mut Tx| s.escribio_al_buscar(tx))
        .on_input_key(|s: &mut App, ev, tx| crate::carpeta::tecla(s, ev, tx));
    let foco = c.busca.focused;
    let campo = row()
        .key("archivos-campo")
        .h(28.0)
        .px(9.0)
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .radius(8.0)
        .center_y()
        .border(
            1.0,
            if foco {
                k.primary
            } else {
                k.primary.alpha(0.0)
            },
        )
        .child(campo);
    let plegar = (c.hay_carpetas() && !c.filtrando()).then(|| {
        let (dibujo, dice) = match c.todas_abiertas() {
            true => (&i::JUNTAR, "Collapse all folders"),
            false => (&i::EXPANDIR, "Expand all folders"),
        };
        chico(
            "archivos-plegar",
            icon(dibujo, 14.0).color(k.muted_foreground),
            dice,
        )
        .on_press(|s: &mut App, tx: &mut Tx| s.plegar_arbol(tx))
    });
    row()
        .w_full()
        .h(36.0)
        .mb(4.0)
        .px(8.0)
        .gap(4.0)
        .center_y()
        .shrink_by(0.0)
        .child(
            chico("archivos-releer", releer, dice)
                .label("Refresh workspace files")
                .on_press(|s: &mut App, tx: &mut Tx| s.releer_archivos(tx)),
        )
        .child(campo)
        .children(plegar)
}

fn hoja(s: &App, n: usize) -> El {
    let t = s.tema();
    let c = &s.carpeta;
    let Some(h) = c.hojas.get(n) else {
        return el();
    };
    let abierto = s.archivo_a_la_vista().map(|a| &*a.ruta);
    let elegida = abierto == Some(&*h.ruta);
    let nombre = h.ruta.rsplit('/').next().unwrap_or_default();
    let color = match h.ignorada {
        true => t.c.muted_foreground,
        false => t.c.foreground,
    };
    let dibujo = match (h.carpeta, h.abierta) {
        (true, si) => {
            icon(if si { &i::ABAJO } else { &i::DERECHA }, 16.0).color(t.c.muted_foreground)
        }
        _ => icon(rune_theme_opencode::file_icons::file(nombre), 16.0),
    };
    let (ruta, carpeta) = (h.ruta.clone(), h.carpeta);
    let (de_menu, tocada) = (h.ruta.clone(), h.ruta.clone());
    let fila = row()
        .key("hoja")
        .role("treeitem")
        .label(h.dice.clone())
        .a11y_selected(elegida)
        .w_full()
        .h(FILA)
        .pl(6.0 + h.nivel as f32 * 19.0)
        .pr(8.0)
        .gap(5.0)
        .radius(6.0)
        .center_y()
        .cursor(Cursor::Pointer)
        .hover_fill(t.c.foreground.alpha(0.07))
        .on_press(move |s: &mut App, tx: &mut Tx| s.tocar_hoja(&tocada, carpeta, tx))
        .on_secondary_press(move |s: &mut App, p: PointerPress, _: &mut Tx| {
            s.carpeta.menu = Some(crate::carpeta::Menu {
                ruta: de_menu.clone(),
                carpeta,
                donde: [p.x, p.y],
            });
        })
        .child(dibujo.shrink_by(0.0))
        .child(
            text(h.dice.clone())
                .font(letra(12.0, 20.0, 400.0))
                .color(color)
                .truncate()
                .shrink()
                .min_w(0.0)
                .help(h.dice.clone()),
        );
    let fila = if h.carpeta {
        fila.expanded(h.abierta)
    } else {
        fila
    };
    let con_menu = c.menu.as_ref().is_some_and(|m| m.ruta == ruta);
    let fila = match elegida || con_menu {
        true => fila.fill(t.c.foreground.alpha(0.12)),
        false => fila,
    };
    // Una raya une a los de la carpeta del archivo abierto.
    let raya = abierto.and_then(|a| {
        let (en, _) = a.rsplit_once('/')?;
        let mia = h.ruta.strip_prefix(en)?.starts_with('/');
        let nivel = c.hojas.iter().find(|h| h.ruta == a)?.nivel;
        (mia && nivel > 0).then(|| {
            el().pin(
                Some(16.0 + 6.0 + (nivel - 1) as f32 * 19.0 + 7.0),
                Some(0.0),
                None,
                Some(0.0),
            )
            .w(1.0)
            .inert()
            .fill(t.c.foreground.alpha(0.15))
        })
    });
    el().w_full().h(FILA).px(16.0).child(fila).children(raya)
}

// -------------------------------------------------------------------------------------- Los menús

fn renglon(clave: String, dibujo: Option<El>, dice: String, t: &Tema) -> El {
    row()
        .key(clave)
        .role("menuitem")
        .label(dice.clone())
        .h(28.0)
        .px(8.0)
        .gap(8.0)
        .radius(4.0)
        .center_y()
        .cursor(Cursor::Pointer)
        .hover_fill(t.c.accent)
        .children(dibujo)
        .child(text(dice).font(sm(400.0)).color(t.c.foreground))
        .child(spacer())
}

fn menu_de_hoja(s: &App, t: &Tema) -> Option<El> {
    let m = s.carpeta.menu.as_ref()?;
    let [x, y] = m.donde;
    type Hace = fn(&mut App, &str, &mut Tx);
    let una = |clave: &'static str, dice: &str, hace: Hace| {
        let ruta = m.ruta.clone();
        renglon(clave.into(), None, dice.into(), t)
            .on_press(move |s: &mut App, tx: &mut Tx| hace(s, &ruta, tx))
    };
    let mut v = Vec::new();
    if !m.carpeta {
        v.push(una("archivos-otra", "Open in new tab", |s, r, tx| {
            s.carpeta.menu = None;
            s.abrir_en_pestana(r, false, None, tx);
        }));
    }
    for (id, nombre) in s.programas().unwrap_or_default() {
        let ruta = m.ruta.clone();
        v.push(
            renglon(
                format!("archivos-con-{id}"),
                None,
                match id {
                    t3_actions::folder::FILE_MANAGER => "Reveal in Finder".into(),
                    _ => format!("Open in {nombre}"),
                },
                t,
            )
            .on_press(move |s: &mut App, tx: &mut Tx| {
                s.carpeta.menu = None;
                let archivo = crate::archivos::Archivo::nuevo(ruta.clone());
                s.abrir_con(&archivo, Some(id), tx);
            }),
        );
    }
    v.extend([
        una("archivos-ruta", "Copy path", App::copiar_ruta),
        una("archivos-mencion", "Copy mention", App::copiar_mencion),
        una("archivos-al-chat", "Add to chat", App::sumar_al_chat),
    ]);
    Some(
        superficie("archivos-menu", "File actions", t)
            .min_w(176.0)
            .box_shadow(sombra_de_menu(t))
            .anchored_rect([x, y, 0.0, 0.0], Lado::Bottom, Align::Start, 0.0)
            .children(v),
    )
}

fn menu_de_programas(s: &App, t: &Tema) -> Option<El> {
    let a = s.archivo_a_la_vista().filter(|_| s.carpeta.programas)?;
    let filas = s.programas()?.into_iter().map(|(id, nombre)| {
        let ruta = a.ruta.clone();
        renglon(
            format!("archivo-con-{id}"),
            Some(dibujo_de(id, t)),
            nombre.into(),
            t,
        )
        .on_press(move |s: &mut App, tx: &mut Tx| s.abrir_afuera_con(&ruta, id, tx))
    });
    Some(
        superficie("archivo-menu-programas", "Choose editor", t)
            .min_w(176.0)
            .box_shadow(sombra_de_menu(t))
            .anchored("archivo-programas", Lado::Bottom, Align::End, 4.0)
            .children(filas),
    )
}

/// El menú abierto, sobre un fondo que lo cierra.
pub fn flotantes(s: &App) -> Vec<El> {
    let t = s.tema();
    if !s.se_ven_archivos() {
        return Vec::new();
    }
    let hojas: Vec<El> = [menu_de_hoja(s, t), menu_de_programas(s, t)]
        .into_iter()
        .flatten()
        .collect();
    if hojas.is_empty() {
        return hojas;
    }
    let cerrar = |s: &mut App| (s.carpeta.menu, s.carpeta.programas) = (None, false);
    vec![
        tapa("archivos-menu-fondo")
            .on_press(move |s: &mut App, _: &mut Tx| cerrar(s))
            .on_secondary_press(move |s: &mut App, _: PointerPress, _: &mut Tx| cerrar(s))
            .children(hojas),
    ]
}
