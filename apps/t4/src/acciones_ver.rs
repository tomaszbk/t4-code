//! El dibujo de lo que hace `acciones.rs`. Medidas y textos de `apps/web/src/components/chat/{
//! ComposerBanner,TimelineUserMessageRow,TimelineAssistantRows,ChatOverlayHosts}.tsx` de T3 Code (MIT).

use rune::{Color, Cursor, El, Icon, Tx, col, el, icon, row, spacer, text};
use session_view::copied;
use session_view::palette::Pal;
use session_view::timeline::user_action_button;

use crate::acciones::clave_de_enlace;
use crate::app::App;
use crate::devices_ver::boton_texto;
use crate::iconos as i;
use crate::tema::{Tema, letra, sm, xs};

/// Cuánto asoma un aviso por arriba de la caja.
const ASOMA: f32 = 34.0;
const DIBUJO: f32 = 12.0;

/// Un aviso pegado a la caja: asoma por atrás.
fn aviso(
    clave: &'static str,
    dibujo: &'static Icon,
    dice: &'static str,
    sigue: String,
    sacar: (&'static str, fn(&mut App)),
    t: &Tema,
) -> El {
    let c = &t.c;
    let (dejar, hacer) = sacar;
    let renglon = row()
        .w_full()
        .h(24.0)
        .gap(4.0)
        .center_y()
        .child(
            el().w(24.0)
                .h(24.0)
                .center()
                .child(icon(dibujo, DIBUJO).color(c.muted_foreground)),
        )
        .child(text(dice).font(xs(500.0)).color(c.foreground))
        .child(
            text(sigue)
                .font(xs(400.0))
                .color(c.muted_foreground)
                .truncate()
                .grow(1.0)
                .shrink()
                .min_w(0.0),
        )
        .child(
            el().key(format!("{clave}-sacar"))
                .role("button")
                .label(dejar)
                .help(dejar)
                .help_above()
                .w(24.0)
                .h(24.0)
                .radius(6.0)
                .center()
                .cursor(Cursor::Pointer)
                .hover_fill(c.accent)
                .preserve_focus_on_press(true)
                .on_press(move |s: &mut App, _: &mut Tx| hacer(s))
                .child(icon(&i::CERRAR, 14.0).color(c.muted_foreground)),
        );
    el().key(clave)
        .role("status")
        .w_full()
        .px(22.0)
        .h(ASOMA)
        .clip_rounded(0.0)
        .child(
            col()
                .w_full()
                .h(ASOMA + 17.0)
                .px(4.0)
                .pt(5.0)
                .radius(16.0)
                .fill(t.compositor)
                .border(1.0, c.border)
                .child(renglon),
        )
}

/// A qué se contesta, y si el próximo mensaje empieza de cero.
pub fn avisos(s: &App, t: &Tema) -> Vec<El> {
    let e = s.escrito();
    if e.edicion.is_some() {
        return Vec::new();
    }
    let de_cero = e.de_cero && s.aprobacion_abierta().is_none();
    let de_cero = de_cero.then(|| {
        aviso(
            "de-cero",
            &i::BORRADOR,
            "Your next message starts a fresh session",
            "The agent won't see earlier messages in this thread.".into(),
            ("Keep the current session", |s| s.poner_de_cero(false)),
            t,
        )
    });
    let responde = e.responde.as_ref().map(|r| {
        aviso(
            "responde",
            &i::RESPONDER,
            "Replying to",
            r.preview(),
            ("Cancel reply", App::dejar_de_responder),
            t,
        )
    });
    de_cero.into_iter().chain(responde).collect()
}

/// Volver a un pedido para editarlo, debajo de él y antes de copiarlo.
pub fn editar(s: &App, p: &Pal, sesion: &str, id: &str) -> Option<El> {
    let puede = s.se_edita(sesion, id)?;
    let b = user_action_button(p, format!("editar-{id}"), "Edit from here")
        .child(icon(&i::LAPIZ, DIBUJO).color(p.icon_muted));
    let id = id.to_owned();
    Some(match puede {
        true => b.on_press(move |s: &mut App, tx: &mut Tx| s.editar_desde(&id, tx)),
        false => b.disabled(true).opacity(0.5),
    })
}

/// Copiar el enlace de un pedido.
pub fn de_un_pedido(s: &App, p: &Pal, sesion: &str, id: &str) -> Option<El> {
    let enlace = s.enlace_de(sesion, id)?;
    let clave = clave_de_enlace(id);
    let dibujo = copied::glyph_of(s, &clave, DIBUJO, p.icon_muted, &i::ENLACE);
    let b = user_action_button(p, clave.clone(), "Copy prompt link");
    let b = b.on_press(move |s: &mut App, tx: &mut Tx| {
        tx.copy(enlace.clone());
        copied::mark_copied(s, clave.clone(), tx);
    });
    Some(b.child(dibujo))
}

/// La respuesta que contesta un pedido, arriba de lo que dice.
pub fn cita(s: &App, sesion: &str, id: &str) -> Option<El> {
    let dice = s.citada(sesion, id)?;
    let t = s.tema();
    let e = col()
        .key("cita")
        .role("note")
        .label(format!("Replying to: {dice}"))
        .w_full()
        .px(10.0)
        .py(6.0)
        .mb(10.0)
        .radius(8.0)
        .fill(Color::BLACK.alpha(if t.oscuro { 0.35 } else { 0.10 }))
        .child(
            text(dice)
                .font(sm(400.0))
                .color(t.c.muted_foreground)
                .wrap()
                .max_lines(2),
        );
    if s.a_cual_contesta(sesion, id).is_none() {
        return Some(e);
    }
    let (de, cual) = (sesion.to_owned(), id.to_owned());
    Some(
        e.cursor(Cursor::Pointer)
            .on_press(move |s: &mut App, tx: &mut Tx| s.ir_a_la_citada(&de, &cual, tx)),
    )
}

/// `FreshSessionRow`: desde ese pedido el agente no ve lo anterior.
pub fn sesion_nueva(s: &App, sesion: &str, id: &str) -> Option<El> {
    if !s.empezo_de_cero(sesion, id) {
        return None;
    }
    let c = &s.tema().c;
    Some(
        row()
            .key("sesion-nueva")
            .role("status")
            .label("New session")
            .h(28.0)
            .gap(10.0)
            .center_y()
            .child(icon(&i::BORRADOR, 16.0).color(c.muted_foreground))
            .child(
                text("New session")
                    .font(sm(400.0))
                    .color(c.muted_foreground),
            ),
    )
}

/// Bifurcar y contestar, debajo de una respuesta y después de copiarla.
pub fn de_una_respuesta(s: &App, p: &Pal, sesion: &str, id: &str) -> Vec<El> {
    if s.respuesta(sesion, id).is_none() {
        return Vec::new();
    }
    let bifurcar = s.se_bifurca(sesion, id).map(|(de, puede)| {
        let b = user_action_button(p, format!("bifurcar-{id}"), "Fork from this response")
            .child(icon(&i::BIFURCAR, DIBUJO).color(p.icon_muted));
        match puede {
            true => b.on_press(move |s: &mut App, _: &mut Tx| s.bifurcar(de.clone())),
            false => b.disabled(true).opacity(0.5),
        }
    });
    let quien = id.to_owned();
    let responder = user_action_button(p, format!("responder-{id}"), "Reply to this response")
        .child(icon(&i::RESPONDER, DIBUJO).color(p.icon_muted))
        .on_press(move |s: &mut App, tx: &mut Tx| s.responder(&quien, tx));
    let todos = bifurcar.into_iter().chain([responder]);
    todos.map(|b| b.ml(8.0)).collect()
}

/// "Edit from here?".
pub fn volver(s: &App) -> Option<El> {
    let v = s.comp.por_volver.as_ref()?;
    let t = s.tema();
    let c = &t.c;
    let alto = |b: El| b.h(32.0).px(12.0);
    let archivos = v.a.files.then(|| {
        row()
            .key("volver-archivos")
            .role("button")
            .label("Revert files too")
            .h(32.0)
            .px(12.0)
            .radius(8.0)
            .center()
            .border(1.0, c.input)
            .child(
                text("Revert files too")
                    .font(sm(500.0))
                    .color(c.error_foreground),
            )
            .cursor(Cursor::Pointer)
            .hover_fill(c.error.alpha(0.08))
            .on_press(|s: &mut App, tx: &mut Tx| s.volver(true, tx))
    });
    let (explica, acepta) = match v.a.files {
        true => (
            "Rewind chat to before this message. Your prompt and attachments return to the \
             composer. “Revert files too” also undoes your own edits.",
            "Revert and keep changes",
        ),
        false => (
            "Rewind chat to before this message. It and the later messages leave the chat. Your \
             prompt and attachments return to the composer.",
            "Edit from here",
        ),
    };
    let dice = col()
        .w_full()
        .padding(24.0)
        .gap(7.0)
        .child(
            text("Edit from here?")
                .role("heading")
                .font(letra(20.0, 28.0, 600.0))
                .color(c.foreground),
        )
        .child(
            text(explica)
                .font(sm(400.0))
                .color(c.muted_foreground)
                .wrap()
                .w_full(),
        );
    let no = boton_texto("volver-no", "Cancel", false, t, |s, tx| s.cerrar_volver(tx));
    let si = boton_texto("volver-si", acepta, true, t, |s, tx| s.volver(false, tx));
    let pie = row()
        .w_full()
        .px(24.0)
        .py(16.0)
        .gap(8.0)
        .fill(c.foreground.alpha(0.03))
        .child(spacer())
        .child(alto(no))
        .children(archivos)
        .child(alto(si));
    let hoja = col()
        .key("volver")
        .role("alertdialog")
        .label("Edit from here?")
        .w(s.cabe(512.0))
        .radius(16.0)
        .clip_rounded(16.0)
        .fill(c.background)
        .border(1.0, c.border)
        .shadow(
            16.0,
            48.0,
            Color::BLACK.alpha(if t.oscuro { 0.6 } else { 0.18 }),
        )
        .child(dice)
        .child(el().w_full().h(1.0).fill(c.border))
        .child(pie)
        .modal_tx(true, |s: &mut App, tx: &mut Tx| s.cerrar_volver(tx));
    Some(
        s.a_salvo(el().key("volver-velo"))
            .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
            .center()
            .fill(Color::BLACK.alpha(if t.oscuro { 0.5 } else { 0.32 }))
            .child(hoja),
    )
}
