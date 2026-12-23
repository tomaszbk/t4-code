//! El dibujo de los archivos de un mensaje. Medidas y textos de
//! `apps/web/src/components/chat/{ComposerAttachmentStrip,TimelineOverlays}.tsx` de T3 Code (MIT).

use std::path::PathBuf;

use rune::{Color, Cursor, El, Icon, SurfaceFit, Tx, col, el, icon, row, text};

use crate::adjuntos::{Adjunto, LADO, Subida, tamano};
use crate::app::App;
use crate::compositor_ver::{DEDO, control};
use crate::iconos as i;
use crate::tema::{Tema, chico, letra, sm};

/// El clip, al pie de la caja.
pub fn clip(s: &App, t: &Tema) -> El {
    let b = control("adjuntar", "Attach files", t);
    let b = match s.angosta() {
        true => b
            .w(DEDO)
            .h(DEDO)
            .px(0.0)
            .center()
            .child(icon(&i::MAS, 17.5).color(t.c.foreground)),
        false => b
            .w(28.0)
            .px(6.0)
            .child(icon(&i::ADJUNTAR, 16.0).color(t.c.muted_foreground)),
    };
    match s.puede_adjuntar() {
        true => b
            .on_press(|s: &mut App, tx: &mut Tx| s.elegir_adjuntos(tx))
            .on_secondary_press(|_: &mut App, _, tx: &mut Tx| {
                tx.read_clipboard(|s: &mut App, que, tx| s.pegar_suelto(que, tx));
            }),
        false => b.disabled(true).opacity(0.5),
    }
}

fn sacar(a: &Adjunto, tinta: Color) -> El {
    let id = a.id.clone();
    boton(
        format!("sacar-{}", a.id),
        format!("Remove {}", a.nombre),
        None,
        &i::CERRAR,
        tinta,
    )
    .on_press(move |s: &mut App, _: &mut Tx| s.sacar_adjunto(&id))
}

fn probar(a: &Adjunto, por: &str, tinta: Color) -> El {
    let id = a.id.clone();
    boton(
        format!("probar-{}", a.id),
        format!("Retry upload for {}", a.nombre),
        Some(por),
        &i::REINTENTAR,
        tinta,
    )
    .on_press(move |s: &mut App, _: &mut Tx| s.reintentar_adjunto(&id))
}

fn boton(
    clave: String,
    dice: String,
    ayuda: Option<&str>,
    dibujo: &'static Icon,
    tinta: Color,
) -> El {
    el().key(clave)
        .role("button")
        .help(ayuda.unwrap_or(&dice).to_owned())
        .help_above()
        .label(dice)
        .size(24.0, 24.0)
        .radius(6.0)
        .center()
        .cursor(Cursor::Pointer)
        .preserve_focus_on_press(true)
        .child(icon(dibujo, 14.0).color(tinta))
}

fn avance(a: &Adjunto) -> Option<String> {
    match &a.paso {
        Subida::Subiendo(va, _) => Some(format!("{}%", (va * 100.0) as u32)),
        _ => None,
    }
}

fn miniatura(s: &App, a: &Adjunto, t: &Tema) -> El {
    let c = &t.c;
    let sobre = |b: El| b.fill(Color::BLACK.alpha(0.65));
    let cuadro = el()
        .key(format!("adjunto-{}", a.id))
        .role("img")
        .label(a.nombre.clone())
        .size(LADO, LADO)
        .radius(8.0)
        .border(1.0, c.border)
        .clip_rounded(8.0)
        .fill(c.background);
    let lista = a
        .mini
        .as_ref()
        .filter(|m| m.is_ready() && m.error().is_none());
    let cuadro = match lista {
        Some(m) => cuadro.child(
            el().size(LADO, LADO)
                .absolute(0.0, 0.0)
                .pixels_fit(m.pixels(), SurfaceFit::Fill),
        ),
        None => cuadro
            .center()
            .child(icon(&i::IMAGEN, 16.0).color(c.muted_foreground)),
    };
    s.abrible(a, cuadro)
        .children(avance(a).map(|va| {
            el().pin(Some(0.0), None, Some(0.0), Some(0.0))
                .h(14.0)
                .center()
                .fill(c.background.alpha(0.85))
                .child(text(va).font(letra(10.0, 14.0, 400.0)).color(c.foreground))
        }))
        .children(match &a.paso {
            Subida::Fallo(por) => {
                Some(sobre(probar(a, por, Color::WHITE)).pin(Some(4.0), None, None, Some(4.0)))
            }
            _ => None,
        })
        .child(sobre(sacar(a, Color::WHITE)).pin(None, Some(4.0), Some(4.0), None))
}

fn archivo(a: &Adjunto, t: &Tema) -> El {
    let c = &t.c;
    let liso = |b: El| b.hover_fill(c.accent);
    let fallo = match &a.paso {
        Subida::Fallo(por) => Some(por),
        _ => None,
    };
    row()
        .key(format!("adjunto-{}", a.id))
        .role("listitem")
        .label(a.nombre.clone())
        .w_full()
        .gap(8.0)
        .py(2.0)
        .center_y()
        .child(icon(&i::ARCHIVO, 16.0).color(c.muted_foreground))
        .child(
            text(a.nombre.clone())
                .font(sm(400.0))
                .color(c.foreground)
                .truncate()
                .grow(1.0)
                .shrink()
                .min_w(0.0),
        )
        .child(
            chico(
                match fallo {
                    Some(_) => "Not uploaded".into(),
                    None => avance(a).unwrap_or_else(|| tamano(a.tam)),
                },
                400.0,
            )
            .color(match fallo {
                Some(_) => c.error_foreground,
                None => c.muted_foreground,
            }),
        )
        .children(fallo.map(|por| liso(probar(a, por, c.muted_foreground))))
        .child(liso(sacar(a, c.muted_foreground)))
}

/// Lo que lleva el mensaje, arriba de donde se escribe.
pub fn ver(s: &App, t: &Tema) -> Option<El> {
    let e = s.escrito();
    if e.adjuntos.is_empty() || e.edicion.is_some() {
        return None;
    }
    let (fotos, otros): (Vec<_>, Vec<_>) = e.adjuntos.iter().partition(|a| a.imagen);
    let fotos = (!fotos.is_empty()).then(|| {
        row()
            .key("adjuntos-fotos")
            .w_full()
            .gap(8.0)
            .flex_wrap()
            .children(fotos.into_iter().map(|a| miniatura(s, a, t)))
    });
    let otros = (!otros.is_empty()).then(|| {
        col()
            .key("adjuntos-otros")
            .w_full()
            .children(otros.into_iter().map(|a| archivo(a, t)))
    });
    Some(
        col()
            .key("adjuntos")
            .role("list")
            .label("Attachments")
            .w_full()
            .px(7.0)
            .pb(12.0)
            .gap(12.0)
            .max_h(220.0)
            .scroll(rune::ScrollSpec::default())
            .children(fotos)
            .children(otros),
    )
}

/// Los archivos que se sueltan en cualquier parte de la ventana van al mensaje.
pub fn recibir(raiz: El) -> El {
    raiz.on_drop_files(|s: &mut App, rutas: &[PathBuf], tx: &mut Tx| {
        s.comp.soltando = false;
        s.adjuntar(rutas);
        tx.focus(crate::compositor::ESCRIBIR, false);
    })
    .accepts_drag(|s: &App, _| s.puede_adjuntar())
    .on_drop_hover(|s: &mut App, encima, _: &mut Tx| s.comp.soltando = encima)
}

/// "Drop files to attach", mientras se los arrastra.
pub fn soltar(s: &App) -> Option<El> {
    if !s.comp.soltando {
        return None;
    }
    let t = s.tema();
    let c = &t.c;
    let cartel = row()
        .role("status")
        .gap(8.0)
        .px(16.0)
        .py(10.0)
        .center_y()
        .radius(20.0)
        .border(1.0, c.primary.alpha(0.25))
        .fill(c.background.alpha(0.95))
        .shadow(4.0, 16.0, Color::BLACK.alpha(0.2))
        .child(icon(&i::ADJUNTAR, 16.0).color(c.primary))
        .child(
            text("Drop files to attach")
                .font(sm(500.0))
                .color(c.foreground),
        );
    Some(
        el().key("soltar")
            .pin(Some(8.0), Some(8.0), Some(8.0), Some(8.0))
            .center()
            .radius(16.0)
            .border(2.0, c.primary.alpha(0.6))
            .border_dash(6.0, 4.0)
            .fill(c.primary.alpha(0.035))
            .child(cartel),
    )
}
