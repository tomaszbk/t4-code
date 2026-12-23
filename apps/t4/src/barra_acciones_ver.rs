//! El menú de una fila, sus botones, el campo del nombre, "Custom snooze" y los avisos de lo que no
//! se pudo hacer.
//!
//! Diseño de T3 Code (MIT): `apps/web/src/contextMenuFallback.ts`,
//! `components/sidebar/{SidebarThreadRow,SidebarThreadUndoNotice}.tsx`,
//! `components/CustomSnoozeDialog.tsx` y `components/ui/{menu,calendar,toast}.tsx`.

use jiff::civil::Date;
use rune::{
    Align, Color, Cursor, Drag, El, Icon, Phase, PointerPress, Shadow, Side, Tx, col, el, icon,
    row, spacer, text, text_input,
};
use t3_actions::snooze::Unit;
use t3_state::sidebar::{Row, Section, ThreadKey};

use crate::app::App;
use crate::barra::{self, Fila, boton};
use crate::barra_acciones::{
    AMedida, Accion, CANTIDAD, Donde, HORA, Hace, Modo, RENOMBRAR, Renglon, hoy, volvio,
};
use crate::borradores_ver;
use crate::devices_ver::{DIALOGO, boton_texto, caja_de_campo, falla, tira};
use crate::iconos as i;
use crate::tema::{Tema, chico, letra, sm};

/// Lo que ancla el menú del botón de posponer.
fn clave_pausar(key: &ThreadKey) -> String {
    format!("pausar-{}", barra::clave(key))
}

/// Lo que las acciones le cambian a una fila mientras se la usa.
pub struct Extra<'a> {
    s: &'a App,
    t: &'static Tema,
    r: &'a Row,
    /// Un resultado de búsqueda: solo tiene el menú.
    hallada: bool,
    /// Una tarjeta escribe "Settle" al lado del ícono.
    tarjeta: bool,
}

impl<'a> Extra<'a> {
    pub fn icono(&self, r: &Row) -> El {
        let (e, id) = (&r.key.environment, &r.project_id);
        self.s.icono_de(e, id, &r.project, 16.0, self.t)
    }

    pub fn de(s: &'a App, f: &Fila, r: &'a Row, t: &'static Tema) -> Self {
        Self {
            s,
            t,
            r,
            hallada: matches!(f, Fila::Hallada(_)),
            tarjeta: matches!(f, Fila::Tarjeta(_)),
        }
    }

    fn puede(&self) -> bool {
        !self.hallada && !self.s.comp.solo_mira(&self.r.key.environment)
    }

    /// El lápiz, si quedó algo escrito.
    pub fn lapiz(&self) -> Option<El> {
        (!self.hallada && self.s.sin_mandar(&self.r.key)).then(|| borradores_ver::lapiz(self.t))
    }

    pub fn con_botones(&self) -> bool {
        self.puede() && self.s.acciones.con_botones(&self.r.key)
    }

    /// El nombre recién escrito, hasta que lo confirme el servidor.
    pub fn nombre<'r>(&self, r: &'r Row) -> &'r str
    where
        'a: 'r,
    {
        self.s.acciones.titulo_puesto(&r.key).unwrap_or(&r.title)
    }

    /// El campo para renombrar, en el lugar del título.
    pub fn campo(&self) -> Option<El> {
        if self.hallada {
            return None;
        }
        let texto = self.s.acciones.renombrando(&self.r.key)?;
        Some(campo_de_nombre(texto, self.t))
    }

    /// El pin de una tarjeta fijada: con el puntero encima, la suelta.
    pub fn fijado(&self, r: &Row) -> El {
        let c = &self.t.c;
        let color = c.muted_foreground.alpha(0.65);
        if !self.puede() {
            return icon(&i::FIJADO, 12.0).color(color);
        }
        let key = r.key.clone();
        el().key(format!("soltar-{}", barra::clave(&r.key)))
            .role("button")
            .label("Unpin thread")
            .help("Unpin thread")
            .w(12.0)
            .h(12.0)
            .shrink_by(0.0)
            .cursor(Cursor::Pointer)
            .hover_group_pointer()
            .on_press(move |s: &mut App, _: &mut Tx| s.pedir_con(&key, Accion::Desfijar))
            .child(icon(&i::FIJADO, 12.0).color(color).group_opacity(1.0, 0.0))
            .child(
                icon(&i::SIN_FIJAR, 12.0)
                    .color(c.foreground)
                    .group_opacity(0.0, 1.0)
                    .pin(Some(0.0), Some(0.0), None, None),
            )
    }

    fn boton(&self, clave: String, dice: &'static str, dibujo: &'static Icon, tam: f32) -> El {
        let c = &self.t.c;
        row()
            .key(clave)
            .role("button")
            .label(dice)
            .help(dice)
            .h(20.0)
            .px(6.0)
            .gap(4.0)
            .radius(6.0)
            .center_y()
            .shrink_by(0.0)
            .cursor(Cursor::Pointer)
            .hover_group_pointer()
            .child(
                icon(dibujo, tam)
                    .color(c.muted_foreground)
                    .group_color(c.foreground),
            )
    }

    /// Los botones que toman el lugar del estado mientras el puntero está en la fila.
    pub fn botones(&self, r: &Row) -> Option<El> {
        if !self.con_botones() {
            return None;
        }
        let c = &self.t.c;
        let clave = barra::clave(&r.key);
        let pedir = |a: Accion| {
            let key = r.key.clone();
            move |s: &mut App, _: &mut Tx| s.hacer_con(&key, a.clone())
        };
        let fila = row().h(20.0).center_y().shrink_by(0.0).mr(-4.0);
        let sin_mandar = self.s.sin_mandar(&r.key);
        let fila = fila.children(sin_mandar.then(|| borradores_ver::cruz(&r.key, 14.0, self.t)));
        Some(match r.section {
            Section::Snoozed => fila.child(
                self.boton(
                    format!("despertar-{clave}"),
                    "Wake thread now",
                    &i::SIN_PAUSA,
                    12.0,
                )
                .on_press(pedir(Accion::Despertar)),
            ),
            Section::Settled => fila.child(
                self.boton(
                    format!("reabrir-{clave}"),
                    "Un-settle thread",
                    &i::DESHACER,
                    14.0,
                )
                .on_press(pedir(Accion::Reabrir)),
            ),
            _ => {
                let key = r.key.clone();
                let pausar = r.can.snooze.then(|| {
                    let b = match volvio(r) {
                        true => row()
                            .key(clave_pausar(&key))
                            .role("button")
                            .label("Woke from snooze")
                            .help("Woke from snooze")
                            .h(20.0)
                            .px(6.0)
                            .center_y()
                            .cursor(Cursor::Pointer)
                            .child(
                                el().w(12.0)
                                    .h(12.0)
                                    .child(icon(&i::DESPERTO.forma, 12.0).color(c.info_foreground))
                                    .children(i::DESPERTO.dibujo.as_ref().map(|d| {
                                        icon(d, 12.0).color(self.t.barra).pin(
                                            Some(0.0),
                                            Some(0.0),
                                            None,
                                            None,
                                        )
                                    })),
                            ),
                        false => self.boton(clave_pausar(&key), "Snooze thread", &i::HORA, 12.0),
                    };
                    b.on_press(move |s: &mut App, tx: &mut Tx| s.abrir_menu_de_pausa(&key, tx))
                });
                let cerrar = self
                    .boton(
                        format!("cerrar-{clave}"),
                        "Settle thread",
                        &i::TILDE,
                        if self.tarjeta { 14.0 } else { 12.0 },
                    )
                    .children(self.tarjeta.then(|| {
                        chico("Settle", 400.0)
                            .color(c.muted_foreground)
                            .group_color(c.foreground)
                    }))
                    .on_press(pedir(Accion::Cerrar));
                fila.children(pausar).child(cerrar)
            }
        })
    }
}

/// Ancho de cada botón al deslizar una fila en el celular (`ACTION_ITEM_WIDTH` de T3).
const ANCHO_DESLIZAR: f32 = 58.0;

impl App {
    /// La fila con su menú, atenta a si el puntero está encima, y en el celular deslizable a la
    /// izquierda para posponer o cerrar.
    pub fn con_acciones(&self, fila: El, r: &Row) -> El {
        let (menu, encima) = (r.key.clone(), r.key.clone());
        let fila = fila
            .on_secondary_press(move |s: &mut App, p: PointerPress, tx: &mut Tx| {
                s.acciones.cerrar_deslizado();
                s.abrir_menu_de_hilo(&menu, Some([p.x, p.y]), tx)
            })
            .on_hover_change(move |s: &mut App, dentro, tx: &mut Tx| {
                s.acciones.pasar_por(&encima, dentro);
                s.apuntar_hilo(&encima, dentro, tx);
            });
        if !self.angosta()
            || self.comp.solo_mira(&r.key.environment)
            || !self.barra.buscar.text.trim().is_empty()
        {
            return fila;
        }
        envolver_deslizado(self, fila, r, self.tema())
    }
}

/// Envuelve una fila de la barra en pantallas angostas para que al deslizar a la izquierda muestre
/// Snooze y Settle (o Un-settle), como `ThreadSwipeable` en T3 móvil.
fn envolver_deslizado(s: &App, cuerpo: El, r: &Row, t: &Tema) -> El {
    let c = &t.c;
    let pausa = r.can.snooze || r.section == Section::Snoozed;
    let max_ancho = if pausa {
        ANCHO_DESLIZAR * 2.0
    } else {
        ANCHO_DESLIZAR
    };
    let (accion_cerrar, dice_cerrar, dibujo_cerrar) = match r.section {
        Section::Settled => (Accion::Reabrir, "Un-settle", &i::DESHACER),
        _ => (Accion::Cerrar, "Settle", &i::TILDE),
    };
    let corrido = s.acciones.deslizado_de(&r.key);
    let key_drag = r.key.clone();
    let accion_total = accion_cerrar.clone();
    let cuerpo = el()
        .pin(Some(-corrido), Some(0.0), Some(corrido), Some(0.0))
        .fill(t.barra)
        .touch_drag_axis(true)
        .on_drag(
            move |s: &mut App, d: &mut Drag, tx: &mut Tx| match d.phase {
                Phase::Down => {
                    let propio = s.acciones.deslizado_de(&key_drag);
                    if propio == 0.0 {
                        s.acciones.cerrar_deslizado();
                    }
                    d.data = propio;
                }
                Phase::Move => {
                    tx.instant();
                    s.deslizar_fila(&key_drag, d.data - d.dx, max_ancho);
                }
                Phase::Up => {
                    s.soltar_deslizado(&key_drag, max_ancho, Some(accion_total.clone()));
                }
            },
        )
        .child(cuerpo);
    let mut botones = Vec::new();
    if corrido > 0.5 {
        if pausa {
            let key_pausa = r.key.clone();
            let (dice_pausa, dibujo_pausa, despierta) = match r.section {
                Section::Snoozed => ("Wake", &i::SIN_PAUSA, true),
                _ => ("Snooze", &i::HORA, false),
            };
            botones.push(
                boton_deslizado(
                    format!("deslizar-pausa-{}", barra::clave(&r.key)),
                    dice_pausa,
                    dibujo_pausa,
                    c.accent,
                    c.foreground,
                    t,
                )
                .on_press(move |s: &mut App, tx: &mut Tx| {
                    s.acciones.cerrar_deslizado();
                    if despierta {
                        s.pedir_con(&key_pausa, Accion::Despertar);
                    } else {
                        s.abrir_menu_de_pausa(&key_pausa, tx);
                    }
                }),
            );
        }
        let key_cerrar = r.key.clone();
        botones.push(
            boton_deslizado(
                format!("deslizar-cerrar-{}", barra::clave(&r.key)),
                dice_cerrar,
                dibujo_cerrar,
                c.primary,
                Color::WHITE,
                t,
            )
            .on_press(move |s: &mut App, _: &mut Tx| {
                s.acciones.cerrar_deslizado();
                s.pedir_con(&key_cerrar, accion_cerrar.clone());
            }),
        );
    }
    let atras = (!botones.is_empty()).then(|| {
        row()
            .pin(None, Some(0.0), Some(0.0), Some(0.0))
            .h_full()
            .center_y()
            .children(botones)
    });
    el().w_full()
        .h_full()
        .clip_x()
        .children(atras)
        .child(cuerpo)
}

fn boton_deslizado(
    clave: String,
    dice: &'static str,
    dibujo: &'static Icon,
    fondo: Color,
    tinta: Color,
    t: &Tema,
) -> El {
    col()
        .key(clave)
        .role("button")
        .label(dice)
        .w(ANCHO_DESLIZAR)
        .h_full()
        .center()
        .gap(2.0)
        .cursor(Cursor::Pointer)
        .child(
            el().size(34.0, 34.0)
                .radius(999.0)
                .fill(fondo)
                .center()
                .child(icon(dibujo, 15.0).color(tinta)),
        )
        .child(
            text(dice)
                .font(letra(11.0, 13.0, 500.0))
                .color(t.c.muted_foreground),
        )
}

/// El campo para cambiarle el nombre a un hilo.
pub fn campo_de_nombre(texto: &rune::TextEdit, t: &Tema) -> El {
    let c = &t.c;
    row()
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .h(20.0)
        .px(4.0)
        .center_y()
        .radius(4.0)
        .fill(c.card)
        .border(1.0, c.foreground)
        .on_escape(|s: &mut App, tx: &mut Tx| s.dejar_nombre(tx))
        // Un clic acá mueve el cursor, no abre el hilo.
        .on_press(|_: &mut App, tx: &mut Tx| tx.focus(RENOMBRAR, false))
        .child(
            text_input(texto, sm(500.0))
                .key(RENOMBRAR)
                .label("Thread title")
                .color(c.foreground)
                .caret(c.foreground, c.primary.alpha(0.35))
                .no_focus_ring()
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .on_edit_opt(|s: &mut App| s.acciones.nombre.as_mut().map(|n| &mut n.texto))
                .on_submit(|s: &mut App, _: &mut Tx| s.confirmar_nombre())
                .on_focus_change(|s: &mut App, tiene, _: &mut Tx| {
                    if !tiene {
                        s.confirmar_nombre();
                    }
                }),
        )
}

/// Lo que tapa la ventana detrás de un diálogo (`DialogBackdrop`); va con desenfoque de 4.
pub fn velo(t: &Tema) -> Color {
    t.c.background.alpha(if t.oscuro { 0.64 } else { 0.6 })
}

/// Lo que ocupa la ventana detrás de un menú, para cerrarlo tocando afuera. Aparece sin fundido:
/// mientras dura, Rune lo dibuja aparte y el vidrio del menú no tiene qué desenfocar.
pub fn tapa(clave: &'static str) -> El {
    el().key(clave)
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .transition(rune::Transition::none())
}

/// La superficie de un menú (`dropdown-glass`): `p-1`, borde y vidrio apenas transparente.
pub fn superficie(clave: &'static str, dice: &'static str, t: &Tema) -> El {
    col()
        .key(clave)
        .role("menu")
        .label(dice)
        // 4 y el borde, que en CSS ocupa lugar.
        .padding(5.0)
        .radius(8.0)
        .fill(t.c.card.alpha(0.84))
        .backdrop_blur(12.0)
        .border(1.0, t.c.border)
}

/// La sombra de los que cuelgan de un botón; los menús de un hilo no tienen.
pub fn sombra_de_menu(t: &Tema) -> Shadow {
    Shadow {
        x: 0.0,
        y: if t.oscuro { 18.0 } else { 16.0 },
        blur: if t.oscuro { 44.0 } else { 40.0 },
        spread: -18.0,
        color: Color::BLACK.alpha(if t.oscuro { 0.8 } else { 0.55 }),
        inset: false,
    }
}

fn renglones(
    de: &[Renglon],
    mirado: Option<usize>,
    costado: bool,
    angosta: bool,
    t: &Tema,
) -> Vec<El> {
    let c = &t.c;
    let mut todos = Vec::new();
    for (n, r) in de.iter().enumerate() {
        if r.raya {
            todos.push(el().h(1.0).mx(8.0).my(4.0).fill(c.border).role("separator"));
        }
        let con_mas = r.hace.abre();
        let (color, gris) = match r.borra {
            true => (c.error_foreground, c.error_foreground),
            false => (c.foreground, c.muted_foreground),
        };
        let (alto, px, gap, radio, tam_icono, fuente) = if angosta {
            (44.0, 14.0, 12.0, 8.0, 18.0, letra(15.0, 20.0, 400.0))
        } else {
            (28.0, 8.0, 8.0, 4.0, 16.0, sm(400.0))
        };
        let fila = row()
            .key(clave_renglon(n, costado))
            .role("menuitem")
            .label(r.dice.clone())
            .h(alto)
            .px(px)
            .gap(gap)
            .radius(radio)
            .center_y()
            .children(r.dibujo.map(|d| icon(d, tam_icono).color(gris)))
            .child(text(r.dice.clone()).font(fuente).color(color))
            .child(spacer())
            .children(
                (crate::TECLAS && !angosta && !r.detalle.is_empty()).then(|| {
                    chico(r.detalle.clone(), 400.0)
                        .color(c.muted_foreground)
                        .pl(16.0)
                        .font_features([(*b"tnum", 1)])
                }),
            )
            .children(con_mas.then(|| {
                icon(&i::DERECHA, tam_icono)
                    .color(c.muted_foreground)
                    .dim(0.8)
            }))
            .on_hover_change(move |s: &mut App, dentro, tx: &mut Tx| {
                if dentro && !s.angosta() {
                    s.mirar_renglon(n, costado, tx);
                }
            });
        todos.push(if r.apagado {
            fila.disabled(true).dim(0.64)
        } else {
            let fila = fila
                .cursor(Cursor::Pointer)
                .on_press(move |s: &mut App, tx: &mut Tx| s.elegir_accion(n, costado, tx));
            if mirado == Some(n) {
                fila.fill(c.accent)
            } else {
                fila
            }
        });
    }
    todos
}

pub fn clave_renglon(n: usize, costado: bool) -> String {
    let de = if costado { "tiempo" } else { "accion" };
    format!("menu-{de}-{n}")
}

/// La superficie opaca de un menú en celular, como `MenuPopup` en T3 Android.
fn superficie_movil(clave: &'static str, dice: &'static str, t: &Tema) -> El {
    col()
        .key(clave)
        .role("menu")
        .label(dice)
        .padding(6.0)
        .radius(12.0)
        .fill(t.c.card)
        .border(1.0, t.c.border)
        .box_shadow(sombra_de_menu(t))
}

/// El menú abierto, sobre un fondo que lo cierra.
fn menu(s: &App, t: &Tema) -> Option<El> {
    let m = s.acciones.menu.as_ref()?;
    let angosta = s.angosta();
    let clave = barra::clave(&m.key);
    let dice = match m.donde {
        Donde::Boton => "Snooze thread",
        _ => "Thread actions",
    };
    let base = if angosta {
        superficie_movil("menu-hilo", dice, t)
    } else {
        superficie("menu-hilo", dice, t)
    };
    let ancho_min = if angosta { 220.0 } else { 176.0 };
    let hoja = match &m.donde {
        Donde::Punto([x, y]) => {
            base.min_w(ancho_min)
                .anchored_rect([*x, *y, 0.0, 0.0], Side::Bottom, Align::Start, 0.0)
        }
        Donde::Titulo => {
            base.min_w(ancho_min)
                .anchored("titulo-hilo", Side::Bottom, Align::Start, 4.0)
        }
        Donde::Fila => base
            .min_w(ancho_min)
            .anchored(clave, Side::Bottom, Align::Start, 0.0),
        Donde::Boton if angosta => {
            base.min_w(ancho_min)
                .anchored(clave, Side::Bottom, Align::End, 4.0)
        }
        Donde::Boton => {
            base.min_w(160.0)
                .anchored(clave_pausar(&m.key), Side::Bottom, Align::End, 4.0)
        }
    };
    let (hoja, costado) = if angosta && let Some((de, mirado)) = &m.costado {
        let titulo = m.renglones[m.abierto_de].dice.clone();
        let volver = row()
            .key("menu-volver")
            .role("button")
            .label(format!("Back from {titulo}"))
            .h(44.0)
            .px(14.0)
            .gap(12.0)
            .radius(8.0)
            .center_y()
            .cursor(Cursor::Pointer)
            .child(icon(&i::ATRAS, 18.0).color(t.c.muted_foreground))
            .child(
                text(titulo)
                    .font(letra(15.0, 20.0, 500.0))
                    .color(t.c.foreground),
            )
            .on_press(|s: &mut App, _: &mut Tx| s.volver_del_submenu());
        let hoja = hoja
            .child(volver)
            .child(
                el().h(1.0)
                    .mx(8.0)
                    .my(4.0)
                    .fill(t.c.border)
                    .role("separator"),
            )
            .children(renglones(de, *mirado, true, true, t));
        (hoja, None)
    } else {
        let hoja = hoja.children(renglones(&m.renglones, m.mirado, false, angosta, t));
        let costado = m.costado.as_ref().map(|(de, mirado)| {
            let (clave, dice, ancho) = match m.renglones[m.abierto_de].hace {
                Hace::Copias => ("menu-copias", "Copy other", 128.0),
                _ => ("menu-tiempos", "Snooze", 176.0),
            };
            superficie(clave, dice, t)
                .min_w(ancho)
                .anchored(
                    clave_renglon(m.abierto_de, false),
                    s.al_lado(),
                    Align::Start,
                    4.0,
                )
                .children(renglones(de, *mirado, true, false, t))
        });
        (hoja, costado)
    };
    let fondo = tapa("menu-hilo-fondo");
    let fondo = if angosta {
        fondo.fill(Color::BLACK.alpha(if t.oscuro { 0.4 } else { 0.22 }))
    } else {
        fondo
    };
    Some(
        fondo
            .on_press(|s: &mut App, tx: &mut Tx| s.tocar_afuera(tx))
            .on_secondary_press(|s: &mut App, _, tx: &mut Tx| s.cerrar_menu_de_hilo(tx))
            .child(hoja)
            .children(costado)
            .on_escape(|s: &mut App, tx: &mut Tx| s.escape_del_menu(tx))
            .modal_trap(),
    )
}

/// Los días de un mes, de domingo a sábado, con los que completan las semanas.
fn dias(mes: Date) -> Vec<Date> {
    let primero = mes.first_of_month();
    let antes = i64::from(primero.weekday().to_sunday_zero_offset());
    let total = antes + i64::from(mes.days_in_month());
    let semanas = total.div_euclid(7) + i64::from(total % 7 != 0);
    (0..semanas * 7)
        .filter_map(|n| primero.checked_add(jiff::Span::new().days(n - antes)).ok())
        .collect()
}

fn calendario(m: &AMedida, mes: Date, hoy: Date, t: &Tema) -> El {
    let c = &t.c;
    let pasar = |clave: &'static str, dice: &'static str, dibujo, meses: i64| {
        boton(clave, dibujo, dice, t).on_press(move |s: &mut App, _: &mut Tx| {
            if let Some(m) = &mut s.acciones.medida
                && let Some(mes) = m.mes
            {
                m.mes = mes.checked_add(jiff::Span::new().months(meses)).ok();
            }
        })
    };
    let semana = |de: Vec<El>| row().children(de);
    let celda = || el().w(32.0).h(32.0).center().radius(8.0);
    let nombres = ["Su", "Mo", "Tu", "We", "Th", "Fr", "Sa"]
        .map(|d| celda().child(chico(d, 400.0).color(c.muted_foreground)));
    let todos = dias(mes);
    let filas = todos.chunks(7).map(|siete| {
        semana(
            siete
                .iter()
                .map(|d| {
                    let d = *d;
                    let (elegido, paso) = (d == m.fecha, d < hoy);
                    let color = match (elegido, d.month() == mes.month()) {
                        (true, _) => Color::WHITE,
                        (_, true) => c.foreground,
                        (_, false) => c.muted_foreground,
                    };
                    let numero = text(d.day().to_string())
                        .font(sm(if d == hoy { 600.0 } else { 400.0 }))
                        .color(color);
                    let celda = celda()
                        .key(format!("dia-{d}"))
                        .role("button")
                        .label(d.strftime("%A, %B %-d, %Y").to_string())
                        .a11y_selected(elegido)
                        .child(numero);
                    if paso {
                        return celda.disabled(true).dim(0.4);
                    }
                    let celda =
                        celda
                            .cursor(Cursor::Pointer)
                            .on_press(move |s: &mut App, _: &mut Tx| {
                                if let Some(m) = &mut s.acciones.medida {
                                    m.fecha = d;
                                    m.mes = None;
                                    m.falla = None;
                                }
                            });
                    match elegido {
                        true => celda.fill(c.primary),
                        false => celda.hover_fill(c.accent),
                    }
                })
                .collect(),
        )
    });
    superficie("pausa-calendario", "Choose snooze date", t)
        .role("dialog")
        .padding(8.0)
        .child(
            row()
                .w_full()
                .center_y()
                .child(pasar("mes-antes", "Previous month", &i::IZQUIERDA, -1))
                .child(spacer())
                .child(
                    text(mes.strftime("%B %Y").to_string())
                        .font(sm(500.0))
                        .color(c.foreground),
                )
                .child(spacer())
                .child(pasar("mes-despues", "Next month", &i::DERECHA, 1)),
        )
        .child(semana(nombres.into()))
        .children(filas)
        .anchored("pausa-fecha", Side::Bottom, Align::Start, 4.0)
}

/// Un campo con su rótulo, a media hoja.
fn mitad(dice: &'static str, campo: El, t: &Tema) -> El {
    col()
        .grow(1.0)
        .shrink()
        .flex_basis(0.0)
        .min_w(0.0)
        .gap(8.0)
        .child(
            text(dice)
                .font(letra(14.0, 16.0, 500.0))
                .color(t.c.foreground),
        )
        .child(campo)
}

fn cambiar(f: fn(&mut AMedida)) -> impl Fn(&mut App, &mut Tx) {
    move |s, _| {
        if let Some(m) = &mut s.acciones.medida {
            f(m);
            m.falla = None;
        }
    }
}

/// "Custom snooze", con su velo.
fn a_medida(s: &App, m: &AMedida, t: &Tema) -> El {
    let c = &t.c;
    let ancho = s.cabe(DIALOGO) - 48.0;
    let modo = |m: Modo| -> fn(&mut App, &mut Tx) {
        match m {
            Modo::Fecha => |s, tx| {
                cambiar(|m| m.modo = Modo::Fecha)(s, tx);
                tx.focus_when_shown(HORA, false);
            },
            Modo::Duracion => |s, tx| {
                cambiar(|m| (m.modo, m.mes) = (Modo::Duracion, None))(s, tx);
                tx.focus_when_shown(CANTIDAD, false);
            },
        }
    };
    let campo = |texto, clave: &'static str, dice: &'static str| {
        text_input(texto, sm(400.0))
            .key(clave)
            .label(dice)
            .on_input_change(cambiar(|_| {}))
            .on_submit(|s: &mut App, tx: &mut Tx| s.aceptar_medida(tx))
    };
    let campos = match m.modo {
        Modo::Fecha => {
            let fecha = row()
                .key("pausa-fecha")
                .role("button")
                .label("Date")
                .expanded(m.mes.is_some())
                .w_full()
                .h(32.0)
                .px(12.0)
                .center_y()
                .radius(8.0)
                .border(1.0, c.input)
                .cursor(Cursor::Pointer)
                .hover_fill(c.accent)
                .on_press(cambiar(|m| {
                    m.mes = match m.mes {
                        None => Some(m.fecha.first_of_month()),
                        Some(_) => None,
                    }
                }))
                .child(
                    text(m.fecha.strftime("%b %-d, %Y").to_string())
                        .font(sm(500.0))
                        .color(c.foreground),
                )
                .child(spacer())
                .child(icon(&i::CALENDARIO, 16.0).color(c.muted_foreground));
            let hora = campo(&m.hora, HORA, "Time")
                .placeholder(
                    if s.doce() { "9:30 AM" } else { "09:30" },
                    c.muted_foreground,
                )
                .on_edit_opt(|s: &mut App| s.acciones.medida.as_mut().map(|m| &mut m.hora));
            row()
                .key("pausa-por-fecha")
                .w_full()
                .gap(12.0)
                .child(mitad("Date", fecha, t))
                .child(mitad("Time", caja_de_campo(hora, t).px(12.0), t))
        }
        Modo::Duracion => {
            let cuanto = campo(&m.cantidad, CANTIDAD, "Snooze for")
                .on_edit_opt(|s: &mut App| s.acciones.medida.as_mut().map(|m| &mut m.cantidad));
            let unidad = |u: Unit| m.unidad == u;
            let unidades = tira(
                [
                    (
                        "unidad-minutos",
                        "Minutes",
                        unidad(Unit::Minutes),
                        |s, tx| cambiar(|m| m.unidad = Unit::Minutes)(s, tx),
                    ),
                    ("unidad-horas", "Hours", unidad(Unit::Hours), |s, tx| {
                        cambiar(|m| m.unidad = Unit::Hours)(s, tx)
                    }),
                    ("unidad-dias", "Days", unidad(Unit::Days), |s, tx| {
                        cambiar(|m| m.unidad = Unit::Days)(s, tx)
                    }),
                ],
                (ancho - 12.0) / 2.0,
                t,
            );
            row()
                .key("pausa-por-duracion")
                .w_full()
                .gap(12.0)
                .child(mitad("Snooze for", caja_de_campo(cuanto, t).px(12.0), t))
                // La tira mide 28; el campo de al lado, 32.
                .child(mitad(
                    "Unit",
                    row().w_full().h(32.0).center_y().child(unidades),
                    t,
                ))
        }
    };
    let titulo = col()
        .w_full()
        .gap(8.0)
        .child(
            text("Custom snooze")
                .role("heading")
                .font(letra(20.0, 27.5, 600.0))
                .color(c.foreground),
        )
        .child(
            text("Choose when snoozed threads return to your inbox.")
                .font(sm(400.0))
                .color(c.muted_foreground),
        );
    let modos = tira(
        [
            (
                "pausa-fecha-y-hora",
                "Date and time",
                m.modo == Modo::Fecha,
                modo(Modo::Fecha),
            ),
            (
                "pausa-duracion",
                "Duration",
                m.modo == Modo::Duracion,
                modo(Modo::Duracion),
            ),
        ],
        ancho,
        t,
    );
    let boton_de_pie = |clave, dice, lleno, f: fn(&mut App, &mut Tx)| {
        boton_texto(clave, dice, lleno, t, f).h(32.0).px(12.0)
    };
    let pie = row()
        .w_full()
        .px(24.0)
        .py(16.0)
        .gap(8.0)
        .center_y()
        .corners([0.0, 0.0, 15.0, 15.0])
        .fill(c.muted.alpha(c.muted.a * 0.72))
        .child(spacer())
        .child(boton_de_pie("pausa-no", "Cancel", false, |s, tx| {
            s.cerrar_medida(tx)
        }))
        .child(boton_de_pie("pausa-si", "Snooze", true, |s, tx| {
            s.aceptar_medida(tx)
        }));
    let hoja = col()
        .key("pausa-dialogo")
        .role("dialog")
        .label("Custom snooze")
        .w(s.cabe(DIALOGO))
        .radius(16.0)
        .fill(c.background)
        .border(1.0, c.border)
        .shadow(
            16.0,
            48.0,
            Color::BLACK.alpha(if t.oscuro { 0.6 } else { 0.18 }),
        )
        .child(
            col()
                .w_full()
                .padding(24.0)
                .gap(16.0)
                .child(titulo)
                .child(modos)
                .child(campos)
                .children(m.falla.map(|f| falla(f, t))),
        )
        .child(el().w_full().h(1.0).fill(c.border))
        .child(pie)
        .child(
            boton("pausa-cruz", &i::CERRAR, "Close dialog", t)
                .pin(None, Some(9.0), Some(9.0), None)
                .on_press(|s: &mut App, tx: &mut Tx| s.cerrar_medida(tx)),
        );
    s.a_salvo(el().key("pausa-velo"))
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .center()
        .fill(velo(t))
        .backdrop_blur(4.0)
        .child(hoja)
        .children(m.mes.map(|mes| calendario(m, mes, hoy(s.ahora_ms()), t)))
        .on_escape(|s: &mut App, tx: &mut Tx| s.escape_de_medida(tx))
        .modal_trap()
}

/// Lo que flota sobre la ventana.
pub fn flotantes(s: &App) -> Vec<El> {
    let t = s.tema();
    let medida = s.acciones.medida.as_ref().map(|m| a_medida(s, m, t));
    let preguntas = crate::borrar::dialogo(s, t)
        .into_iter()
        .chain(crate::borrar::al_desfijar(s, t))
        .chain(crate::borrar::al_archivar(s, t));
    menu(s, t)
        .into_iter()
        .chain(medida)
        .chain(preguntas)
        .collect()
}

/// "Settled, Undo", al lado de Devices (`SidebarThreadUndoNotice`).
pub fn deshacer(s: &App, t: &Tema) -> Option<El> {
    let c = &t.c;
    let hecho = s.acciones.se_puede_deshacer();
    let que = match &s.tirado {
        Some(_) => Some(("Discarded", "draft")),
        None => hecho.map(|h| (h.dice(), "thread")),
    };
    que.map(|(dice, cual)| {
        row()
            .key("hecho")
            .role("status")
            .label(format!("{dice} 1 {cual}"))
            .grow(1.0)
            .gap(4.0)
            .pl(8.0)
            .center_y()
            .child(chico(format!("{dice},"), 400.0).color(c.sidebar_muted))
            .child(
                el().key("hecho-deshacer")
                    .role("button")
                    .label("Undo")
                    .cursor(Cursor::Pointer)
                    .hover_group_pointer()
                    .on_press(|s: &mut App, tx: &mut Tx| s.deshacer(tx))
                    .child(
                        chico("Undo", 500.0)
                            .color(c.sidebar_foreground)
                            .group_color(c.primary),
                    ),
            )
    })
}

/// Lo que no se pudo hacer, el más nuevo arriba.
pub fn carteles(s: &App, t: &Tema) -> Vec<El> {
    let c = &t.c;
    let todos = s.acciones.carteles.iter().rev();
    todos
        .map(|x| {
            let id = x.id;
            let (dibujo, color) = match x.informa {
                true => (&i::INFORMA, c.info_foreground),
                false => (&i::ALERTA, c.error_foreground),
            };
            row()
                .key(format!("fallo-{id}"))
                .role(if x.informa { "status" } else { "alert" })
                .label(format!("{}. {}", x.titulo, x.detalle))
                .w(s.cabe(356.0))
                .pl(14.0)
                .pr(8.0)
                .py(12.0)
                .gap(10.0)
                .radius(10.0)
                .fill(c.background)
                .border(1.0, c.border)
                .shadow(
                    8.0,
                    24.0,
                    Color::BLACK.alpha(if t.oscuro { 0.5 } else { 0.12 }),
                )
                .child(icon(dibujo, 16.0).color(color).mt(2.0).shrink_by(0.0))
                .child(
                    col()
                        .grow(1.0)
                        .shrink()
                        .min_w(0.0)
                        .gap(2.0)
                        .child(text(x.titulo).font(sm(500.0)).color(c.foreground))
                        .children((!x.detalle.is_empty()).then(|| {
                            chico(x.detalle.clone(), 400.0)
                                .color(c.muted_foreground)
                                .wrap()
                                .w_full()
                        })),
                )
                .child(
                    boton(format!("fallo-cerrar-{id}"), &i::CERRAR, "Dismiss", t)
                        .w(24.0)
                        .h(24.0)
                        .on_press(move |s: &mut App, _: &mut Tx| {
                            s.acciones.carteles.retain(|c| c.id != id)
                        }),
                )
        })
        .collect()
}
