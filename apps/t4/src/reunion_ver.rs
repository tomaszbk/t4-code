//! La ventana de las reuniones: empezar, leer lo que se va diciendo, y las de antes.

use rune::{Color, Cursor, El, ScrollSpec, Tx, col, el, row, spacer, text};
use t4_reunion::{Acta, Quien, reloj};

use crate::app::App;
use crate::barra::boton;
use crate::barra_acciones_ver::{tapa, velo};
use crate::borrar::confirmacion;
use crate::devices_ver::boton_texto;
use crate::dictado::Fase;
use crate::dictado_ver::{PERMISOS, en_que_consiste};
use crate::iconos as i;
use crate::navegador_vista::girando;
use crate::reunion::{CALLADO, Curso, Falla, Paso};
use crate::tema::{Tema, letra, sm, xs};

const PERMISO_SISTEMA: &str =
    "x-apple.systempreferences:com.apple.preference.security?Privacy_ScreenCapture";

fn gris(que: impl Into<String>, t: &Tema) -> El {
    text(que.into()).font(sm(400.0)).color(t.c.muted_foreground)
}

fn abre(clave: &'static str, donde: &'static str, t: &Tema) -> El {
    boton_texto(
        clave,
        "Open System Settings",
        false,
        t,
        move |_, tx: &mut Tx| {
            let _ = tx.open_url(donde);
        },
    )
    .shrink_by(0.0)
}

/// Un renglón que avisa algo, con lo que se puede hacer.
fn aviso(clave: &'static str, dice: String, color: Color, hace: Option<El>, t: &Tema) -> El {
    row()
        .key(clave)
        .role("alert")
        .w_full()
        .px(12.0)
        .py(8.0)
        .gap(12.0)
        .center_y()
        .radius(8.0)
        .fill(t.c.muted.alpha(t.c.muted.a * 0.6))
        .child(
            text(dice)
                .font(sm(400.0))
                .color(color)
                .wrap()
                .grow(1.0)
                .shrink()
                .min_w(0.0),
        )
        .children(hace)
}

fn encabezado(s: &App, t: &Tema) -> El {
    let c = &t.c;
    let vuelve = s.reunion.mirada.is_some().then(|| {
        boton("reunion-volver", &i::ATRAS, "All meetings", t)
            .on_press(|s: &mut App, _: &mut Tx| s.reunion.mirada = None)
    });
    let titulo = match s.reunion.a_la_vista() {
        Some(a) => a.titulo.clone(),
        None => "Meetings".into(),
    };
    row()
        .w_full()
        .h(49.0)
        .pl(if vuelve.is_some() { 8.0 } else { 21.0 })
        .pr(8.0)
        .gap(8.0)
        .center_y()
        .shrink_by(0.0)
        .border_sides([0.0, 0.0, 1.0, 0.0], c.border)
        .children(vuelve)
        .child(
            text(titulo)
                .role("heading")
                .font(sm(500.0))
                .color(c.foreground)
                .truncate()
                .shrink()
                .min_w(0.0),
        )
        .child(spacer())
        .child(
            boton("reuniones-cerrar", &i::CERRAR, "Close", t)
                .shrink_by(0.0)
                .on_press(|s: &mut App, tx: &mut Tx| s.abrir_reuniones(false, tx)),
        )
}

fn dichos(a: &Acta, t: &Tema) -> Vec<El> {
    let c = &t.c;
    let turno = |(n, d): (usize, t4_reunion::Dicho)| {
        let (quien, color) = match d.quien {
            Quien::Yo => ("You", c.primary),
            Quien::Ellos => ("Them", c.foreground),
        };
        col()
            .key(format!("dicho-{}-{n}", a.id))
            .w_full()
            .gap(2.0)
            .child(
                row()
                    .gap(8.0)
                    .center_y()
                    .child(text(quien).font(xs(600.0)).color(color))
                    .child(text(d.reloj()).font(xs(400.0)).color(c.muted_foreground)),
            )
            .child(
                text(d.texto)
                    .font(letra(14.0, 22.0, 400.0))
                    .color(c.foreground)
                    .wrap()
                    .w_full()
                    .selectable(true),
            )
    };
    a.turnos().into_iter().enumerate().map(turno).collect()
}

/// Lo que se puede hacer con lo anotado, terminado o no.
fn acciones(s: &App, a: &Acta, termino: bool, t: &Tema) -> Vec<El> {
    if a.dichos.is_empty() {
        return Vec::new();
    }
    let lleva = s.puede_adjuntar();
    let al_hilo = boton_texto(
        "reunion-al-hilo",
        "Add to thread",
        lleva && termino,
        t,
        |s, tx| s.adjuntar_reunion(tx),
    );
    let al_hilo = match lleva {
        true => al_hilo.help("Attaches the text to what you are writing in the open thread"),
        false => al_hilo
            .disabled(true)
            .opacity(0.5)
            .help("Open a thread first"),
    };
    vec![
        boton_texto("reunion-copiar", "Copy", false, t, |s, tx| {
            if let Some(a) = s.reunion.a_la_vista() {
                tx.copy(a.markdown());
            }
        }),
        al_hilo,
    ]
}

fn pie(que: Vec<El>, t: &Tema) -> El {
    row()
        .w_full()
        .h(53.0)
        .px(20.0)
        .gap(8.0)
        .center_y()
        .shrink_by(0.0)
        .border_sides([1.0, 0.0, 0.0, 0.0], t.c.border)
        .children(que)
}

fn rollo(clave: String, como: ScrollSpec, adentro: Vec<El>) -> El {
    col()
        .key(clave)
        .w_full()
        .grow(1.0)
        .shrink()
        .min_h(0.0)
        .scroll(como)
        .child(col().w_full().px(20.0).py(20.0).gap(16.0).children(adentro))
}

fn terminada(s: &App, a: &Acta, t: &Tema) -> Vec<El> {
    let id = a.id.clone();
    let mut abajo = vec![
        gris(a.duracion(), t),
        spacer(),
        boton_texto("reunion-borrar", "Delete", false, t, move |s, _| {
            s.reunion.borrando = Some(id.clone());
        }),
    ];
    abajo.extend(acciones(s, a, true, t));
    vec![
        rollo(
            format!("reunion-{}", a.id),
            ScrollSpec::default(),
            dichos(a, t),
        ),
        pie(abajo, t),
    ]
}

fn en_curso(s: &App, curso: &Curso, t: &Tema) -> Vec<El> {
    let c = &t.c;
    let van = (s.reloj - curso.desde).max(0.0);
    let mut arriba: Vec<El> = Vec::new();
    if let Some(por) = &curso.sordo {
        let dice = format!("Only your microphone is being recorded. {por}");
        let hace = abre("reunion-permiso", PERMISO_SISTEMA, t);
        arriba.push(aviso("reunion-sordo", dice, c.foreground, Some(hace), t));
    } else if curso.paso == Paso::Grabando && !curso.suenan && van > CALLADO {
        let dice = "This Mac has not played any sound yet. If the others are already talking, \
                    check that T4 is allowed to record system audio.";
        let hace = abre("reunion-permiso", PERMISO_SISTEMA, t);
        arriba.push(aviso(
            "reunion-callada",
            dice.into(),
            c.muted_foreground,
            Some(hace),
            t,
        ));
    }
    if curso.atrasado {
        let dice = "The server is not answering. Nothing is lost: it is tried again.";
        arriba.push(aviso(
            "reunion-atrasada",
            dice.into(),
            c.muted_foreground,
            None,
            t,
        ));
    }
    let mut adentro = arriba;
    if curso.acta.dichos.is_empty() {
        adentro.push(gris(
            match curso.paso {
                Paso::Empezando => {
                    "If macOS asks, allow T4 to use the microphone and to record \
                                    system audio."
                }
                _ => "What is said shows up here a few seconds later.",
            },
            t,
        ));
    }
    adentro.extend(dichos(&curso.acta, t));
    let punto = || el().size(8.0, 8.0).radius(4.0).shrink_by(0.0).fill(c.error);
    let mut abajo = match curso.paso {
        Paso::Empezando => vec![girando(14.0, c.muted_foreground), gris("Starting…", t)],
        Paso::Grabando => {
            let va = reloj((van * 1000.0) as u64);
            vec![
                punto(),
                text(va)
                    .font(sm(500.0).features("\"tnum\""))
                    .color(c.foreground),
            ]
        }
        Paso::Terminando => vec![
            girando(14.0, c.muted_foreground),
            gris("Writing down the last part…", t),
        ],
    };
    abajo.push(spacer());
    abajo.extend(acciones(s, &curso.acta, false, t));
    if curso.paso != Paso::Terminando {
        abajo.push(boton_texto("reunion-terminar", "Stop", true, t, |s, _| {
            s.terminar_reunion()
        }));
    }
    vec![
        rollo(
            format!("reunion-{}", curso.acta.id),
            ScrollSpec::stick_bottom(),
            adentro,
        ),
        pie(abajo, t),
    ]
}

/// Lo que falta para poder empezar, si falta algo.
fn traba(s: &App, t: &Tema) -> Option<El> {
    let c = &t.c;
    let caja = || {
        col()
            .key("reunion-modelo")
            .w_full()
            .padding(14.0)
            .gap(6.0)
            .radius(10.0)
            .border(1.0, c.border)
    };
    match &s.dictado.fase {
        Fase::Ofrece(o) => {
            return Some(
                caja()
                    .child(
                        text("Meetings need a voice model")
                            .font(sm(500.0))
                            .color(c.foreground),
                    )
                    .child(gris(en_que_consiste(s, o), t).wrap().w_full())
                    .child(row().w_full().pt(6.0).justify_end().child(boton_texto(
                        "reunion-bajar",
                        "Download",
                        true,
                        t,
                        |s, _| s.bajar_modelo_de_voz(),
                    ))),
            );
        }
        Fase::Bajando(o, va) => {
            let va = (va.clamp(0.0, 1.0) * 100.0) as u32;
            return Some(
                caja().child(
                    row()
                        .w_full()
                        .gap(8.0)
                        .center_y()
                        .child(gris(format!("Downloading {} · {va}%", o.nombre), t))
                        .child(spacer())
                        .child(boton_texto(
                            "reunion-no-bajar",
                            "Cancel",
                            false,
                            t,
                            |s, _| s.cancelar_modelo_de_voz(),
                        )),
                ),
            );
        }
        Fase::Falla {
            dice, audio: None, ..
        } => {
            return Some(aviso(
                "reunion-falla",
                dice.clone(),
                c.error_foreground,
                None,
                t,
            ));
        }
        _ => {}
    }
    let (dice, hace) = match s.reunion.falla.as_ref()? {
        Falla::Dice(d) => (d.clone(), None),
        Falla::SinMicrofono => (
            "T4 can't use the microphone.".into(),
            Some(abre("reunion-microfono", PERMISOS, t)),
        ),
    };
    Some(aviso("reunion-falla", dice, c.error_foreground, hace, t))
}

fn todas(s: &App, t: &Tema) -> Vec<El> {
    let c = &t.c;
    let falta = matches!(s.dictado.fase, Fase::Ofrece(_) | Fase::Bajando(..));
    let empezar = boton_texto("reunion-empezar", "Record a meeting", true, t, |s, tx| {
        s.empezar_reunion(tx)
    })
    .shrink_by(0.0);
    let empezar = match falta {
        true => empezar.disabled(true).opacity(0.5),
        false => empezar,
    };
    let donde = s.nombre_de_quien_transcribe();
    let donde = donde.map_or(" on your computers".into(), |n| format!(" on {n}"));
    let explica = format!(
        "Works with any call: Meet, Zoom, whatever sounds on this Mac. T4 listens to that and to \
         your microphone and writes down what is said. It is transcribed{donde}, and only the \
         text is kept, not the sound."
    );
    let cuidado = "Nobody else is told, so ask before you record. Muting yourself in the call does \
                   not mute T4.";
    let mut adentro = vec![
        col()
            .w_full()
            .gap(8.0)
            .child(gris(explica, t).wrap().w_full())
            .child(gris(cuidado, t).wrap().w_full())
            .child(row().pt(8.0).child(empezar)),
    ];
    adentro.extend(traba(s, t));
    if !s.reunion.actas.is_empty() {
        let filas = s.reunion.actas.iter().map(|a| {
            let id = a.id.clone();
            let empieza = a.dichos.first().map_or("", |d| &*d.texto);
            row()
                .key(format!("acta-{}", a.id))
                .role("button")
                .label(a.titulo.clone())
                .w_full()
                .px(12.0)
                .py(8.0)
                .gap(12.0)
                .center_y()
                .radius(8.0)
                .cursor(Cursor::Pointer)
                .hover_fill(c.accent)
                .on_press(move |s: &mut App, _: &mut Tx| s.reunion.mirada = Some(id.clone()))
                .child(
                    col()
                        .grow(1.0)
                        .shrink()
                        .min_w(0.0)
                        .gap(2.0)
                        .child(
                            text(s.cuando_fue(a.empezo as i64))
                                .font(sm(500.0))
                                .color(c.foreground),
                        )
                        .child(
                            text(empieza.to_owned())
                                .font(xs(400.0))
                                .color(c.muted_foreground)
                                .truncate(),
                        ),
                )
                .child(gris(a.duracion(), t).shrink_by(0.0))
        });
        // Alineadas con lo de arriba, y el fondo por fuera.
        adentro.push(col().w_full().gap(2.0).children(filas));
    }
    vec![rollo(
        "reuniones-rollo".into(),
        ScrollSpec::default(),
        adentro,
    )]
}

pub fn flotante(s: &App) -> Vec<El> {
    if !s.reunion.abierta {
        return Vec::new();
    }
    let t = s.tema();
    let c = &t.c;
    let (ancho, alto) = (s.ancho.get(), s.alto.get());
    let contenido = match (&s.reunion.mirada, &s.reunion.curso, s.reunion.a_la_vista()) {
        (Some(_), _, Some(a)) => terminada(s, a, t),
        (None, Some(curso), _) => en_curso(s, curso, t),
        _ => todas(s, t),
    };
    // Lo que falla con la reunión andando, o al borrar una.
    let suelta = s.reunion.curso.is_some() || s.reunion.mirada.is_some();
    let falla = suelta.then(|| traba(s, t)).flatten();
    let hoja = col()
        .key("reuniones-ventana")
        .role("dialog")
        .label("Meetings")
        .size((ancho - 48.0).min(680.0), (alto - 48.0).min(640.0))
        .radius(16.0)
        .clip_rounded(16.0)
        .fill(c.background)
        .border(1.0, c.border)
        // Un clic en la ventana no es un clic afuera.
        .on_press(|_: &mut App, _: &mut Tx| {})
        .child(encabezado(s, t))
        .children(falla.map(|f| el().w_full().px(20.0).pt(12.0).shrink_by(0.0).child(f)))
        .children(contenido);
    let fondo = tapa("reuniones-fondo")
        .center()
        .fill(velo(t))
        .backdrop_blur(4.0)
        .on_press(|s: &mut App, tx: &mut Tx| s.abrir_reuniones(false, tx))
        .child(
            el().radius(16.0)
                .shadow(25.0, 50.0, Color::BLACK.alpha(0.4))
                .child(hoja),
        )
        .on_escape(|s: &mut App, tx: &mut Tx| s.escape_en_reuniones(tx))
        .modal_trap();
    let mut todo = vec![fondo];
    todo.extend(s.reunion.borrando.as_ref().map(|_| {
        confirmacion(
            [
                "reunion-borrar-velo",
                "reunion-borrar-hoja",
                "reunion-borrar-no",
                "reunion-borrar-si",
            ],
            "Delete this meeting?".into(),
            "Its text is deleted from this computer. This can't be undone.".into(),
            |s, si, tx| s.responder_borrar_reunion(si, tx),
            t,
        )
    }));
    todo
}
