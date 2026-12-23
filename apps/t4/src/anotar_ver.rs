//! Las tres ventanas que flotan mientras se anota: lo dibujado, el marco y la barra.

use std::sync::Arc;
use std::time::Duration;

use rune::{
    AppHandle, Color, Cursor, Cx, DisplayTarget, Drag, El, Icon, OverlayHandle, OverlayInput,
    OverlayLevel, OverlayOptions, OverlayPlacement, OverlaySpec, Phase, ScreenEdge, Shadow, Shape,
    Tx, WakeKey, canvas_with, col, el, icon, row, spacer, text,
};
use t4_anotar::{Encuadre, Rect, puntero, ventana_en};

use crate::anotar::{Sala, marco_en};
use crate::anotar_obra::Orden;
use crate::app::App;
use crate::compositor_ver::control;
use crate::iconos as i;
use crate::navegador_vista::girando;
use crate::tema::{self, Tema, sm};

/// El mismo que el del aro de las fotos.
fn rojo() -> Color {
    crate::color::hex(0x00f2_2633).pintar()
}
const TRAZO: f32 = 4.0;
/// Se termina de dibujar cuando pasa esto sin otro trazo: ahí se saca la foto.
const LISTO: f64 = 1.5;
const MIRAR: WakeKey = WakeKey::new(0x7434_0023);
const ANCHO: f32 = 536.0;
const ALTO_BARRA: f32 = 44.0;
/// Con lugar arriba para la ayuda de cada botón y los avisos.
const ALTO: f32 = 104.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lapiz {
    Dibujar,
    Flecha,
    Caja,
}

#[derive(Clone, Debug)]
pub struct Trazo {
    pub que: Lapiz,
    pub puntos: Vec<[f32; 2]>,
}

/// Lo dibujado. Es lo único nuestro que sale en las fotos.
pub struct Tinta {
    sala: Option<Arc<Sala>>,
    pub lapiz: Option<Lapiz>,
    pub trazos: Vec<Trazo>,
    haciendo: Option<Trazo>,
    /// Cuándo se terminó el último, si falta la foto.
    termino: Option<f64>,
    /// Los que ya van en una foto pedida: se borran cuando sale.
    pedidos: usize,
    ahora: f64,
}

impl Tinta {
    pub fn nueva(sala: Option<Arc<Sala>>) -> Self {
        Self {
            sala,
            lapiz: None,
            trazos: Vec::new(),
            haciendo: None,
            termino: None,
            pedidos: 0,
            ahora: 0.0,
        }
    }

    /// Salió la foto.
    pub fn limpiar(&mut self) {
        let n = std::mem::take(&mut self.pedidos).min(self.trazos.len());
        self.trazos.drain(..n);
    }

    /// Pide la foto de lo dibujado, si falta.
    fn pedir(&mut self) {
        if let Some(termino) = self.termino.take()
            && let Some(s) = &self.sala
        {
            self.pedidos = self.trazos.len();
            let hace = ((self.ahora - termino).max(0.0) * 1_000.0) as u64;
            let con_tinta = true;
            s.ordenar(Orden::Foto { con_tinta, hace });
        }
    }

    fn deshacer(&mut self) {
        if self.trazos.len() > self.pedidos {
            self.trazos.pop();
        }
        if self.trazos.len() == self.pedidos {
            self.termino = None;
        }
    }

    pub fn arrastrar(&mut self, fase: Phase, aca: [f32; 2]) {
        let Some(que) = self.lapiz else { return };
        match fase {
            Phase::Down => {
                self.termino = None;
                let puntos = vec![aca];
                self.haciendo = Some(Trazo { que, puntos });
            }
            _ => {
                if let Some(t) = &mut self.haciendo {
                    if que != Lapiz::Dibujar {
                        t.puntos.truncate(1);
                    }
                    t.puntos.push(aca);
                }
            }
        }
        if fase == Phase::Up {
            let largo = |t: &Trazo| {
                let [x, y] = t.puntos[0];
                let lejos = |p: &[f32; 2]| (p[0] - x).hypot(p[1] - y);
                t.puntos.iter().map(lejos).fold(0.0, f32::max)
            };
            // Un toque sin querer no es un dibujo.
            let t = self.haciendo.take().filter(|t| largo(t) > 4.0);
            self.trazos.extend(t);
            if self.trazos.len() > self.pedidos {
                self.termino = Some(self.ahora);
            }
        }
    }
}

fn poll_tinta(s: &mut Tinta, ahora: f64, tx: &mut Tx) -> bool {
    s.ahora = ahora;
    if let Some(termino) = s.termino
        && s.haciendo.is_none()
        && s.pedidos == 0
    {
        match LISTO - (ahora - termino) {
            falta if falta > 0.0 => {
                tx.wake_after_key(MIRAR, Duration::from_secs_f64(falta + 0.01));
            }
            _ => s.pedir(),
        }
    } else if s.termino.is_some() {
        tx.wake_after_key(MIRAR, Duration::from_millis(200));
    }
    false
}

/// Con un borde blanco, para que se vea sobre cualquier fondo.
fn dibujo(trazos: &[Trazo]) -> Shape {
    let mut s = Shape::new();
    for (mas, color) in [(3.0, Color::WHITE.alpha(0.85)), (0.0, rojo())] {
        for t in trazos {
            let (Some(a), Some(b)) = (t.puntos.first(), t.puntos.last()) else {
                continue;
            };
            let ancho = TRAZO + mas;
            s = match t.que {
                Lapiz::Dibujar => s.stroke(t.puntos.clone(), ancho, color),
                Lapiz::Caja => {
                    let esquinas = vec![*a, [b[0], a[1]], *b, [a[0], b[1]]];
                    s.stroke_with(esquinas, true, ancho, rune::LineCap::Round, color)
                }
                Lapiz::Flecha => {
                    let (x, y) = (b[0] - a[0], b[1] - a[1]);
                    let largo = x.hypot(y).max(1.0);
                    let punta = (largo * 0.35).clamp(10.0, 22.0);
                    let ala = |lado: f32| {
                        let (u, v) = (x / largo, y / largo);
                        let (p, q) = (-u * 0.85 - v * 0.55 * lado, -v * 0.85 + u * 0.55 * lado);
                        [b[0] + p * punta, b[1] + q * punta]
                    };
                    s.stroke(vec![*a, *b], ancho, color).stroke(
                        vec![ala(1.0), *b, ala(-1.0)],
                        ancho,
                        color,
                    )
                }
            };
        }
    }
    s
}

pub fn ver_tinta(s: &Tinta, _: &mut Cx<Tinta>) -> El {
    let trazos: Vec<Trazo> = s.trazos.iter().chain(&s.haciendo).cloned().collect();
    let todo = el().key("tinta").w_full().h_full();
    let todo = match trazos.is_empty() {
        true => todo,
        false => todo.child(
            canvas_with(move |_, _| dibujo(&trazos))
                .w_full()
                .h_full()
                .pin(Some(0.0), Some(0.0), None, None),
        ),
    };
    match s.lapiz {
        None => todo,
        Some(_) => todo.hit().cursor(Cursor::Crosshair).on_drag(
            |s: &mut Tinta, d: &mut Drag, tx: &mut Tx| {
                tx.instant();
                s.arrastrar(d.phase, [d.x, d.y]);
                tx.request_poll();
            },
        ),
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Elige {
    #[default]
    Nada,
    Area,
    Ventana,
}

pub struct Marco {
    sala: Option<Arc<Sala>>,
    pub elige: Elige,
    pub que: Encuadre,
    /// Lo que se está marcando, o la ventana de abajo del puntero. Contado desde esta pantalla.
    pub nuevo: Option<Rect>,
    /// Dónde está lo elegido.
    pub rect: Option<Rect>,
}

impl Marco {
    pub fn nuevo(sala: Option<Arc<Sala>>) -> Self {
        Self {
            sala,
            elige: Elige::default(),
            que: Encuadre::default(),
            nuevo: None,
            rect: None,
        }
    }

    fn poner(&mut self, que: Encuadre) {
        self.que = que;
        self.nuevo = None;
        self.elige = Elige::Nada;
        let Some(s) = &self.sala else { return };
        self.rect = marco_en(que, s.pantalla);
        s.atrapar(false, false);
        s.ordenar(Orden::Encuadre(que));
        s.en_barra(move |b, _| (b.que, b.elige) = (que, Elige::Nada));
    }

    fn mirar_ventana(&mut self) {
        if let Some(s) = &self.sala {
            let v = ventana_en(puntero());
            self.nuevo = v.and_then(|v| marco_en(Encuadre::Area(v.rect), s.pantalla));
        }
    }

    fn arrastrar(&mut self, d: &Drag) {
        let Some(s) = self.sala.clone() else { return };
        if self.elige == Elige::Ventana {
            if d.phase == Phase::Up
                && let Some(v) = ventana_en(puntero())
            {
                self.poner(Encuadre::Ventana(v.id));
            }
            return;
        }
        let r = Rect {
            x: f64::from(d.x.min(d.start_x)),
            y: f64::from(d.y.min(d.start_y)),
            w: f64::from((d.x - d.start_x).abs()),
            h: f64::from((d.y - d.start_y).abs()),
        };
        self.nuevo = Some(r);
        if d.phase != Phase::Up {
            return;
        }
        match r.w >= 16.0 && r.h >= 16.0 {
            true => self.poner(Encuadre::Area(Rect {
                x: r.x + s.pantalla.x,
                y: r.y + s.pantalla.y,
                ..r
            })),
            false => self.nuevo = None,
        }
    }
}

/// Una ventana elegida se puede mover o cerrar.
fn poll_marco(s: &mut Marco, _: f64, tx: &mut Tx) -> bool {
    let (Encuadre::Ventana(_), Some(sala)) = (s.que, &s.sala) else {
        return false;
    };
    tx.wake_after_key(MIRAR, Duration::from_millis(150));
    let rect = marco_en(s.que, sala.pantalla);
    std::mem::replace(&mut s.rect, rect) != rect
}

fn borde(clave: &'static str, r: Rect, fuera: f32, color: Color) -> El {
    el().key(clave)
        .size(r.w as f32 + 2.0 * fuera, r.h as f32 + 2.0 * fuera)
        .radius(6.0)
        .border(2.0, color)
        .pin(
            Some(r.x as f32 - fuera),
            Some(r.y as f32 - fuera),
            None,
            None,
        )
}

pub fn ver_marco(s: &Marco, _: &mut Cx<Marco>) -> El {
    let azul = tema::tema(true).c.primary;
    let todo = el().key("marco").w_full().h_full();
    if s.elige == Elige::Nada {
        return todo.children(s.rect.map(|r| borde("encuadre", r, 2.0, azul.alpha(0.9))));
    }
    let nuevo = s.nuevo.map(|r| {
        // Lo de adentro, un poco más claro que lo demás.
        borde("encuadre-nuevo", r, 0.0, azul).fill(azul.alpha(0.18))
    });
    todo.hit()
        .fill(Color::BLACK.alpha(0.25))
        .cursor(match s.elige {
            Elige::Ventana => Cursor::Pointer,
            _ => Cursor::Crosshair,
        })
        .children(nuevo)
        .on_pointer_move_local(|s: &mut Marco, _, tx: &mut Tx| {
            if s.elige == Elige::Ventana {
                tx.instant();
                s.mirar_ventana();
            }
        })
        .on_drag(|s: &mut Marco, d: &mut Drag, tx: &mut Tx| {
            tx.instant();
            s.arrastrar(d);
            tx.request_poll();
        })
}

pub struct Barra {
    sala: Option<Arc<Sala>>,
    pub oscuro: bool,
    pub lapiz: Option<Lapiz>,
    pub elige: Elige,
    pub que: Encuadre,
    /// `None`: todavía no se sabe si hay voz.
    pub voz: Option<Result<(), String>>,
    pub fotos: usize,
    pub falla: Option<String>,
    pub pausa: bool,
    pub termina: bool,
    pub ahora: f64,
    /// De dónde se la agarró para moverla.
    agarre: Option<[f64; 2]>,
}

impl Barra {
    pub fn nueva(sala: Option<Arc<Sala>>, oscuro: bool) -> Self {
        Self {
            sala,
            oscuro,
            lapiz: None,
            elige: Elige::default(),
            que: Encuadre::default(),
            voz: None,
            fotos: 0,
            falla: None,
            pausa: false,
            termina: false,
            ahora: 0.0,
            agarre: None,
        }
    }

    fn con_sala(&self, f: impl FnOnce(&Arc<Sala>)) {
        if let Some(s) = &self.sala {
            f(s);
        }
    }

    /// Dejar de dibujar saca la foto de lo que haya.
    fn usar(&mut self, lapiz: Option<Lapiz>) {
        self.lapiz = lapiz;
        self.elige = Elige::Nada;
        self.con_sala(|s| {
            s.en_tinta(move |t, _| {
                t.lapiz = lapiz;
                if lapiz.is_none() {
                    t.pedir();
                }
            });
            s.en_marco(|m, _| (m.elige, m.nuevo) = (Elige::Nada, None));
            s.atrapar(lapiz.is_some(), false);
        });
    }

    fn encuadrar(&mut self, elige: Elige) {
        self.usar(None);
        self.elige = elige;
        self.con_sala(|s| {
            s.en_marco(move |m, _| match elige {
                Elige::Nada => m.poner(Encuadre::Pantalla),
                _ => (m.elige, m.nuevo) = (elige, None),
            });
            s.atrapar(false, elige != Elige::Nada);
        });
    }

    fn sacar(&mut self) {
        self.con_sala(|s| {
            s.en_tinta(|t, _| match t.termino {
                Some(_) => t.pedir(),
                None => {
                    if let Some(s) = &t.sala {
                        let con_tinta = false;
                        s.ordenar(Orden::Foto { con_tinta, hace: 0 });
                    }
                }
            });
        });
    }

    fn pausar(&mut self) {
        self.pausa = !self.pausa;
        let pausa = self.pausa;
        self.con_sala(|s| s.ordenar(Orden::Pausar(pausa)));
    }

    fn terminar(&mut self) {
        self.termina = true;
        self.usar(None);
        // Por el mismo camino que la última foto, para que llegue después.
        self.con_sala(|s| {
            s.en_tinta(|t, _| {
                if let Some(s) = &t.sala {
                    s.ordenar(Orden::Terminar);
                }
            });
        });
    }

    fn mover(&mut self, d: &Drag) {
        let [x, y] = puntero();
        match d.phase {
            Phase::Down => {
                let adentro = [
                    f64::from(d.start_x + MARGEN),
                    f64::from(d.start_y + ALTO - ALTO_BARRA + MARGEN),
                ];
                self.agarre = Some(adentro);
            }
            Phase::Up => self.agarre = None,
            Phase::Move => {
                let (Some([dx, dy]), Some(s)) = (self.agarre, &self.sala) else {
                    return;
                };
                let p = s.pantalla;
                let lugar = |v: f64, max: f64| v.clamp(0.0, max.max(0.0)) as f32;
                let donde = OverlayPlacement::Rect {
                    x: lugar(x - dx - p.x, p.w - f64::from(ANCHO)),
                    y: lugar(y - dy - p.y, p.h - f64::from(ALTO)),
                    width: ANCHO,
                    height: ALTO,
                };
                if let Some(b) = s.barra.get() {
                    b.set_placement(Some(donde));
                }
            }
        }
    }
}

fn poll_barra(s: &mut Barra, ahora: f64, tx: &mut Tx) -> bool {
    tx.wake_after_key(MIRAR, Duration::from_millis(500));
    std::mem::replace(&mut s.ahora, ahora) as u64 != ahora as u64
}

const MARGEN: f32 = 7.0;

fn boton(
    clave: &'static str,
    dibujo: &'static Icon,
    dice: &'static str,
    puesto: bool,
    t: &Tema,
    f: impl Fn(&mut Barra) + 'static,
) -> El {
    let c = &t.c;
    let color = if puesto { Color::WHITE } else { c.foreground };
    let b = el()
        .key(clave)
        .role("button")
        .label(dice)
        .help(dice)
        .help_above()
        .size(30.0, 30.0)
        .radius(8.0)
        .center()
        .shrink_by(0.0)
        .cursor(Cursor::Pointer)
        .child(icon(dibujo, 16.0).color(color))
        .on_press(move |s: &mut Barra, _: &mut Tx| f(s));
    match puesto {
        true => b.fill(c.primary),
        false => b.hover_fill(c.accent),
    }
}

pub fn ver_barra(s: &Barra, _: &mut Cx<Barra>) -> El {
    let t = tema::tema(s.oscuro);
    let c = &t.c;
    let raya = || el().size(1.0, 20.0).shrink_by(0.0).fill(c.border);
    let voz = match &s.voz {
        None => girando(14.0, c.muted_foreground),
        Some(Ok(())) if s.pausa => icon(&i::MICROFONO, 15.0).color(c.muted_foreground),
        Some(Ok(())) => icon(&i::MICROFONO, 15.0).color(rojo()),
        Some(Err(_)) => icon(&i::SIN_MICROFONO, 15.0).color(c.muted_foreground),
    };
    let segundos = s.ahora as u64;
    let reloj = format!("{}:{:02}", segundos / 60, segundos % 60);
    let lapiz = |clave, dibujo, dice, que: Lapiz| {
        let puesto = s.lapiz == Some(que);
        boton(clave, dibujo, dice, puesto, t, move |s| {
            s.usar((s.lapiz != Some(que)).then_some(que));
        })
    };
    let (area, ventana) = match (s.elige, s.que) {
        (Elige::Area, _) | (Elige::Nada, Encuadre::Area(_)) => (true, false),
        (Elige::Ventana, _) | (Elige::Nada, Encuadre::Ventana(_)) => (false, true),
        _ => (false, false),
    };
    let fotos = row()
        .key("anotar-sacar")
        .role("button")
        .label("Take a picture")
        .help("Take a picture")
        .help_above()
        .h(30.0)
        .px(7.0)
        .gap(5.0)
        .center_y()
        .radius(8.0)
        .shrink_by(0.0)
        .cursor(Cursor::Pointer)
        .hover_fill(c.accent)
        .child(icon(&i::CAMARA, 16.0).color(c.foreground))
        .child(
            text(s.fotos.to_string())
                .font(sm(500.0).features("\"tnum\""))
                .color(c.muted_foreground),
        )
        .on_press(|s: &mut Barra, _: &mut Tx| s.sacar());
    let listo = row()
        .key("anotar-listo")
        .role("button")
        .label("Done")
        .h(30.0)
        .px(12.0)
        .center()
        .radius(8.0)
        .shrink_by(0.0)
        .fill(c.primary)
        .hover_fill(c.primary.alpha(0.9))
        .cursor(Cursor::Pointer);
    let listo = match s.termina {
        true => listo.child(girando(14.0, Color::WHITE)),
        false => listo
            .child(text("Done").font(sm(500.0)).color(Color::WHITE))
            .on_press(|s: &mut Barra, _: &mut Tx| s.terminar()),
    };
    let agarre = el()
        .key("anotar-mover")
        .role("button")
        .label("Move")
        .size(18.0, 30.0)
        .center()
        .shrink_by(0.0)
        .cursor(Cursor::Grab)
        .child(icon(&i::AGARRE, 16.0).color(c.muted_foreground))
        .on_drag(|s: &mut Barra, d: &mut Drag, _: &mut Tx| s.mover(d));
    let barra = row()
        .key("anotar-barra")
        .hit()
        .w_full()
        .h(ALTO_BARRA)
        .px(MARGEN)
        .gap(4.0)
        .center_y()
        .radius(14.0)
        .fill(c.card)
        .border(1.0, c.border)
        .box_shadow(Shadow {
            x: 0.0,
            y: 4.0,
            blur: 14.0,
            spread: -4.0,
            color: Color::BLACK.alpha(0.5),
            inset: false,
        })
        .child(agarre)
        .child(
            row()
                .w(62.0)
                .gap(6.0)
                .center_y()
                .shrink_by(0.0)
                .child(voz)
                .child(
                    text(reloj)
                        .font(sm(500.0).features("\"tnum\""))
                        .color(c.foreground),
                ),
        )
        .child(raya())
        .child(lapiz("anotar-dibujar", &i::LAPIZ, "Draw", Lapiz::Dibujar))
        .child(lapiz("anotar-flecha", &i::SENALAR, "Arrow", Lapiz::Flecha))
        .child(lapiz("anotar-caja", &i::CUADRADO, "Box", Lapiz::Caja))
        .child(boton(
            "anotar-deshacer",
            &i::DESHACER,
            "Undo",
            false,
            t,
            |s| {
                s.con_sala(|s| s.en_tinta(|t, _| t.deshacer()));
            },
        ))
        .child(raya())
        .child(fotos)
        .child(raya())
        .child(boton(
            "anotar-pantalla",
            &i::PANTALLA,
            "Whole screen",
            !area && !ventana,
            t,
            |s| s.encuadrar(Elige::Nada),
        ))
        .child(boton(
            "anotar-ventana",
            &i::VENTANA,
            "Pick a window",
            ventana,
            t,
            |s| s.encuadrar(Elige::Ventana),
        ))
        .child(boton(
            "anotar-area",
            &i::RECORTE,
            "Pick an area",
            area,
            t,
            |s| s.encuadrar(Elige::Area),
        ))
        .child(spacer())
        .child(match s.pausa {
            true => boton(
                "anotar-seguir",
                &i::CORRER,
                "Resume",
                true,
                t,
                Barra::pausar,
            ),
            false => boton(
                "anotar-pausar",
                &i::PAUSAR,
                "Pause",
                false,
                t,
                Barra::pausar,
            ),
        })
        .child(listo)
        .child(boton(
            "anotar-tirar",
            &i::CERRAR,
            "Discard",
            false,
            t,
            |s| {
                s.con_sala(|s| s.ordenar(Orden::Tirar));
            },
        ));
    let sin_voz = s.voz.as_ref().and_then(|v| v.as_ref().err());
    let dice = match s.elige {
        Elige::Area => Some("Drag over the area to show".to_owned()),
        Elige::Ventana => Some("Click the window to show".to_owned()),
        Elige::Nada => s.falla.clone().or_else(|| sin_voz.cloned()),
    };
    let aviso = dice.map(|d| {
        el().key("anotar-aviso")
            .max_w(ANCHO)
            .px(12.0)
            .py(6.0)
            .radius(10.0)
            .fill(c.card)
            .border(1.0, c.border)
            .child(text(d).font(sm(400.0)).color(c.foreground).truncate())
    });
    col()
        .w_full()
        .h_full()
        .gap(8.0)
        .child(spacer())
        .children(aviso.map(|a| row().w_full().justify_center().child(a)))
        .child(barra)
}

fn opciones(level: OverlayLevel, input: OverlayInput, fuera: bool) -> OverlayOptions {
    OverlayOptions {
        display: DisplayTarget::UnderPointer,
        level,
        input,
        exclude_from_capture: fuera,
        ..Default::default()
    }
}

pub fn abrir_tinta(app: &AppHandle<App>, sala: &Arc<Sala>) -> OverlayHandle<Tinta> {
    let sala = sala.clone();
    let h = app.overlay(move || {
        let como = OverlayOptions {
            placement: Some(OverlayPlacement::FullScreen),
            ..opciones(OverlayLevel::Status, OverlayInput::None, false)
        };
        let spec = OverlaySpec::new("T4 ink", (800.0, 600.0), ver_tinta);
        (
            spec.options(como).poll(poll_tinta),
            Tinta::nueva(Some(sala)),
        )
    });
    h.show();
    h
}

pub fn abrir_marco(app: &AppHandle<App>, sala: &Arc<Sala>) -> OverlayHandle<Marco> {
    let sala = sala.clone();
    let h = app.overlay(move || {
        let como = OverlayOptions {
            placement: Some(OverlayPlacement::FullScreen),
            ..opciones(OverlayLevel::AboveStatus, OverlayInput::None, true)
        };
        let spec = OverlaySpec::new("T4 frame", (800.0, 600.0), ver_marco);
        (
            spec.options(como).poll(poll_marco),
            Marco::nuevo(Some(sala)),
        )
    });
    h.show();
    h
}

pub fn abrir_barra(app: &AppHandle<App>, sala: &Arc<Sala>, oscuro: bool) -> OverlayHandle<Barra> {
    let sala = sala.clone();
    let h = app.overlay(move || {
        let como = opciones(OverlayLevel::AboveOverlays, OverlayInput::Regions, true);
        let spec = OverlaySpec::new("T4 annotate", (ANCHO, ALTO), ver_barra)
            .edge(ScreenEdge::Bottom)
            .margin(28.0)
            .options(como)
            .poll(poll_barra);
        (spec, Barra::nueva(Some(sala), oscuro))
    });
    h.show();
    h
}

/// El del compositor, al lado del micrófono.
pub fn en_el_compositor(s: &App, t: &Tema) -> El {
    let (dice, color) = match s.anotar.en_curso() {
        true => ("Discard the annotation", t.c.error),
        false => (
            "Show and tell: draw on the screen and talk",
            t.c.muted_foreground,
        ),
    };
    control("anotar", dice, t)
        .w(28.0)
        .h(28.0)
        .px(0.0)
        .center()
        .help(dice)
        .help_above()
        .child(icon(&i::EDITA, 16.0).color(color))
        .on_press(|s: &mut App, tx: &mut Tx| s.anotar_pantalla(tx))
}
