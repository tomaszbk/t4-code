//! La ventana de Settings, con las medidas de `apps/web/src/components/settings/{settingsLayout,
//! SettingsGroup,SettingsSidebarNav,ThemeWireframe}.tsx` y `components/ui/{switch,select}.tsx` de
//! T3 Code (MIT).

use rune::{
    Align, Color, Cursor, El, Icon, ScrollSpec, Shadow, Side, Tx, col, el, icon, row, spacer, text,
};

use crate::ajustes::{
    Avisar, Buscador, Colores, Elegible, Envio, Hora, LETRAS_DE_TERMINAL, Lista, Pagina,
    Preferencias, Seguir, atajos,
};
use crate::ajustes_servidor_ver as del_servidor;
use crate::app::App;
use crate::barra::boton;
use crate::barra_acciones_ver::{sombra_de_menu, superficie, tapa, velo};
use crate::borrar::confirmacion;
use crate::color::hex;
use crate::iconos as i;
use crate::tema::{Tema, letra, sm};

/// Lo que se lee no pasa de este ancho.
const COLUMNA: f32 = 848.0;

fn xs(peso: f32) -> rune::TextStyle {
    letra(12.0, 16.0, peso)
}

/// Se llega con Tab, y se aprieta con espacio o Enter.
pub fn con_teclado(e: El, t: &Tema) -> El {
    e.focusable(true)
        .press_on_return()
        .focus_ring(2.0, 1.0, t.c.primary)
}

#[derive(Clone, Copy)]
pub struct Medidas {
    hoja: [f32; 2],
    margen: f32,
    /// `md`: las secciones dicen su nombre.
    con_nombres: bool,
    /// Lo que mide una parte, si no es la columna entera.
    parte: Option<f32>,
}

impl Medidas {
    fn de(s: &App) -> Self {
        let (ancho, alto) = (s.ancho.get(), s.alto.get());
        let margen = match ancho {
            1024.0.. => 40.0,
            640.0.. => 24.0,
            _ => 0.0,
        };
        Self {
            hoja: [
                (ancho - 2.0 * margen).min(1280.0),
                (alto - 2.0 * margen).min(960.0),
            ],
            margen,
            con_nombres: ancho >= 768.0,
            parte: None,
        }
    }

    fn costado(&self) -> f32 {
        if self.con_nombres { 240.0 } else { 56.0 }
    }

    /// El ancho de los grupos.
    pub fn columna(&self) -> f32 {
        (self.hoja[0] - self.costado() - 2.0 - 2.0 * self.aire()).min(COLUMNA)
    }

    fn aire(&self) -> f32 {
        if self.margen > 0.0 { 24.0 } else { 12.0 }
    }

    /// `@min-[32rem]/settings-row`: el control va al lado del texto.
    pub fn al_lado(&self) -> bool {
        self.parte.unwrap_or(self.columna()) - 2.0 >= 512.0
    }

    /// Las de una parte de la columna, de este ancho.
    pub fn adentro(&self, ancho: f32) -> Self {
        Self {
            parte: Some(ancho),
            ..*self
        }
    }
}

fn dibujo(p: Pagina) -> &'static Icon {
    match p {
        Pagina::General => &i::PERILLAS,
        Pagina::Appearance => &i::PALETA,
        Pagina::Chat => &i::CHARLA,
        Pagina::Diffs => &i::CAMBIOS,
        Pagina::Providers => &i::AGENTE,
        Pagina::Threads => &i::HILOS,
        Pagina::Browser => &i::MUNDO,
        Pagina::SourceControl => &i::RAMA,
        Pagina::Worktrees => &i::ARBOL,
        Pagina::Maintenance => &i::LLAVE_INGLESA,
        Pagina::Keybindings => &i::TECLADO,
        Pagina::About => &i::DATOS,
    }
}

fn paginas(s: &App, m: &Medidas, t: &Tema) -> El {
    let c = &t.c;
    // La barra de la app es negra; la de Settings, del color de las tarjetas.
    let [fondo, pasar, activa] = match t.oscuro {
        true => [c.card, c.accent, c.accent],
        false => [c.sidebar, c.row_hover, c.row_active],
    };
    let una = |p: Pagina| {
        let si = s.ajustes.pagina == p;
        let tinta = if si {
            c.sidebar_foreground
        } else {
            c.sidebar_muted
        };
        let mut b = row()
            .key(format!("ajustes-{}", p.dice()))
            .role("button")
            .label(p.dice())
            .a11y_selected(si)
            .w_full()
            .h(32.0)
            .px(10.0)
            .gap(8.0)
            .radius(8.0)
            .center_y()
            .cursor(Cursor::Pointer)
            .on_press(move |s: &mut App, tx: &mut Tx| s.ver_ajustes(p, tx))
            .child(
                icon(dibujo(p), 16.0)
                    .color(if si { tinta } else { c.sidebar_icon })
                    .shrink_by(0.0),
            );
        b = match m.con_nombres {
            true => b.child(text(p.dice()).font(sm(400.0)).color(tinta)),
            false => b.help(p.dice()).center(),
        };
        let b = con_teclado(b, t);
        match si {
            true => b.fill(activa),
            false => b.hover_fill(pasar),
        }
    };
    // Los atajos no son para un celular.
    let paginas = Pagina::TODAS.into_iter();
    let paginas = paginas.filter(|p| crate::TECLAS || *p != Pagina::Keybindings);
    col()
        .key("ajustes-paginas")
        .role("navigation")
        .label("Settings")
        .w(m.costado())
        .h_full()
        .shrink_by(0.0)
        .pl(8.0)
        .pr(9.0)
        .py(8.0)
        .gap(4.0)
        .fill(fondo)
        .border_sides([0.0, 1.0, 0.0, 0.0], c.border)
        // En una ventana baja no entran todas.
        .scroll(ScrollSpec::default())
        .children(paginas.map(una))
}

fn encabezado(s: &App, t: &Tema) -> El {
    let c = &t.c;
    let restaurar = (!s.ajustes_cambiados().is_empty()).then(|| {
        con_teclado(row(), t)
            .key("ajustes-restaurar")
            .role("button")
            .label("Restore device defaults")
            .h(24.0)
            .px(7.0)
            .gap(4.0)
            .radius(6.0)
            .center_y()
            .shrink_by(0.0)
            .cursor(Cursor::Pointer)
            .hover_fill(c.accent)
            .on_press(|s: &mut App, _: &mut Tx| s.ajustes.restaurando = true)
            .child(icon(&i::RESTAURAR, 14.0).color(c.muted_foreground))
            .child(
                text("Restore device defaults")
                    .font(xs(500.0))
                    .color(c.foreground),
            )
    });
    row()
        .key("ajustes-encabezado")
        .w_full()
        .min_h(48.0)
        .pl(20.0)
        .pr(8.0)
        .gap(12.0)
        .center_y()
        .shrink_by(0.0)
        .border_sides([0.0, 0.0, 1.0, 0.0], c.border)
        .child(text("Settings").font(sm(500.0)).color(c.muted_foreground))
        .child(
            text("/")
                .font(sm(400.0))
                .color(c.muted_foreground.alpha(0.8)),
        )
        .child(
            text(s.ajustes.pagina.dice())
                .role("heading")
                .font(sm(500.0))
                .color(c.foreground),
        )
        .child(spacer())
        .children(restaurar)
        .child(
            con_teclado(boton("ajustes-cerrar", &i::CERRAR, "Close", t), t)
                .shrink_by(0.0)
                .on_press(|s: &mut App, tx: &mut Tx| s.abrir_ajustes(false, tx)),
        )
}

/// `SettingsSection`: el título y su grupo de renglones.
pub fn seccion(dice: &'static str, filas: Vec<El>, t: &Tema) -> El {
    let c = &t.c;
    let raya = c.border.alpha(c.border.a * 0.5);
    let una = |(n, fila): (usize, El)| match n {
        0 => fila,
        // La raya ocupa su lugar, como en CSS.
        _ => fila.pt(13.0).border_sides([1.0, 0.0, 0.0, 0.0], raya),
    };
    col()
        .w_full()
        .gap(10.0)
        .child(
            row().h(28.0).px(16.0).center_y().child(
                text(dice)
                    .role("heading")
                    .font(letra(16.0, 24.0, 600.0))
                    .color(c.foreground),
            ),
        )
        .child(
            col()
                .role("group")
                .label(dice)
                .w_full()
                .padding(1.0)
                .radius(12.0)
                .fill(c.card.alpha(0.4))
                .border(1.0, c.border.alpha(c.border.a * 0.6))
                .children(filas.into_iter().enumerate().map(una)),
        )
}

/// `SettingsRow`.
pub fn fila(titulo: &str, detalle: &str, control: Option<El>, m: &Medidas, t: &Tema) -> El {
    let c = &t.c;
    let detalle = (!detalle.is_empty()).then(|| {
        text(detalle.to_owned())
            .font(letra(12.0, 18.0, 400.0))
            .color(c.muted_foreground)
            .wrap()
            .w_full()
            .max_w(672.0)
    });
    let letras = col()
        .gap(4.0)
        .min_w(0.0)
        .child(text(titulo.to_owned()).font(sm(500.0)).color(c.foreground))
        .children(detalle);
    match m.al_lado() {
        true => row()
            .w_full()
            .px(16.0)
            .py(12.0)
            .gap(32.0)
            .center_y()
            .child(letras.grow(1.0).shrink().flex_basis(0.0))
            .children(control.map(|e| e.shrink_by(0.0))),
        false => col()
            .w_full()
            .px(12.0)
            .py(12.0)
            .gap(12.0)
            .child(letras.w_full())
            .children(control),
    }
}

/// La de algo que se guarda con las preferencias.
fn perilla(
    clave: &'static str,
    dice: &'static str,
    si: bool,
    apagado: bool,
    cual: fn(&mut Preferencias) -> &mut bool,
    t: &Tema,
) -> El {
    let cambiar = move |s: &mut App, tx: &mut Tx| {
        s.preferir(
            |p| {
                let valor = cual(p);
                *valor = !*valor;
            },
            tx,
        );
    };
    llave(clave, dice, si, apagado, cambiar, t)
}

/// `Switch`: 30 por 18.
pub fn llave(
    clave: impl Into<String>,
    dice: impl Into<String>,
    si: bool,
    apagado: bool,
    cambiar: impl Fn(&mut App, &mut Tx) + 'static,
    t: &Tema,
) -> El {
    let c = &t.c;
    let punta = match (si, t.oscuro) {
        (false, true) => c.muted_foreground,
        _ => c.background,
    };
    let b = el()
        .key(clave.into())
        .role("switch")
        .label(dice.into())
        .checked(si)
        .size(30.0, 18.0)
        .radius(9.0)
        .fill(if si { c.primary } else { c.input })
        .child(
            el().key("punta")
                .size(14.0, 14.0)
                .radius(7.0)
                .fill(punta)
                .shadow(1.0, 2.0, Color::BLACK.alpha(0.05))
                .pin(Some(if si { 14.0 } else { 2.0 }), Some(2.0), None, None),
        );
    match apagado {
        true => b.disabled(true).opacity(0.64),
        false => con_teclado(b, t)
            .cursor(Cursor::Pointer)
            .on_press(move |s: &mut App, tx: &mut Tx| cambiar(s, tx)),
    }
}

/// `SelectTrigger size="sm"`.
pub fn desplegable(
    clave: &'static str,
    dice: &str,
    elegido: &str,
    lista: Lista,
    ancho: f32,
    s: &App,
    t: &Tema,
) -> El {
    let c = &t.c;
    elegible(row(), clave, dice, elegido, lista, s, t)
        .w(ancho)
        .h(28.0)
        .px(10.0)
        .child(
            text(elegido.to_owned())
                .font(sm(400.0))
                .color(c.foreground)
                .truncate()
                .grow(1.0)
                .shrink()
                .min_w(0.0),
        )
        .child(
            icon(&i::ABAJO, 14.0)
                .color(c.muted_foreground.alpha(0.7))
                .mr(-4.0),
        )
}

/// La caja que abre una lista, sin nada adentro.
pub fn elegible(
    caja: El,
    clave: &'static str,
    dice: &str,
    elegido: &str,
    lista: Lista,
    s: &App,
    t: &Tema,
) -> El {
    let c = &t.c;
    let abierto = s.ajustes.lista == Some(lista);
    con_teclado(caja, t)
        .key(clave)
        .role("combobox")
        .label(format!("{dice}: {elegido}"))
        .expanded(abierto)
        .gap(6.0)
        .radius(8.0)
        .center_y()
        .fill(match t.oscuro {
            true => c.input.alpha(c.input.a * 0.32),
            false => c.background,
        })
        .border(1.0, c.input)
        .cursor(Cursor::Pointer)
        .on_press(move |s: &mut App, _: &mut Tx| {
            s.ajustes.lista = (s.ajustes.lista != Some(lista)).then_some(lista);
        })
}

type Elegir = Box<dyn Fn(&mut App, &mut Tx)>;

/// Una de las que se pueden elegir: qué dice, si es la elegida y qué hace.
pub struct Opcion {
    pub dice: String,
    pub elegida: bool,
    pub elegir: Elegir,
}

fn opciones<T: Elegible>(actual: T, poner: fn(&mut Preferencias, T)) -> Vec<Opcion> {
    let una = |o: &T| {
        let o = *o;
        Opcion {
            dice: o.dice().into(),
            elegida: o == actual,
            elegir: Box::new(move |s, tx| s.preferir(|p| poner(p, o), tx)),
        }
    };
    T::TODAS.iter().map(una).collect()
}

/// Dos opciones que son sí o no.
fn dos(dicen: [&str; 2], actual: bool, poner: fn(&mut App, bool, &mut Tx)) -> Vec<Opcion> {
    let una = |(dice, vale): (&str, bool)| Opcion {
        dice: dice.into(),
        elegida: actual == vale,
        elegir: Box::new(move |s, tx| {
            s.ajustes.lista = None;
            poner(s, vale, tx);
        }),
    };
    dicen.into_iter().zip([false, true]).map(una).collect()
}

/// Lo más alto que se abre una lista: las largas se deslizan.
const ALTO_LISTA: f32 = 320.0;

fn menu(ancla: &'static str, dice: &str, ancho: f32, todas: Vec<Opcion>, t: &Tema) -> El {
    let c = &t.c;
    let largo = todas.len() as f32 * 28.0;
    let una = |(n, o): (usize, Opcion)| {
        let elegir = o.elegir;
        let b = row()
            .key(format!("{ancla}-{n}"))
            .role("option")
            .label(o.dice.clone())
            .a11y_selected(o.elegida)
            .w_full()
            .h(28.0)
            .px(8.0)
            .radius(4.0)
            .center_y()
            .shrink_by(0.0)
            .cursor(Cursor::Pointer)
            .hover_fill(c.accent)
            .on_press(move |s: &mut App, tx: &mut Tx| {
                elegir(s, tx);
                tx.focus(ancla, false);
            })
            .child(text(o.dice).font(sm(400.0)).color(c.foreground).truncate());
        let b = b.focusable(true).press_on_return();
        match o.elegida {
            true => b.fill(c.foreground.alpha(0.08)).autofocus(),
            false => b,
        }
    };
    let filas = col()
        .w_full()
        .children(todas.into_iter().enumerate().map(una));
    let filas = match largo > ALTO_LISTA {
        true => filas.h(ALTO_LISTA).scroll(ScrollSpec::default()),
        false => filas,
    };
    superficie("ajustes-lista", "", t)
        .label(dice.to_owned())
        .min_w(ancho)
        .max_w(360.0)
        .box_shadow(sombra_de_menu(t))
        .child(filas)
        .anchored(ancla, Side::Bottom, Align::End, 4.0)
}

fn lista(s: &App, t: &Tema) -> Option<El> {
    let p = &s.ajustes.pref;
    let cambios = &s.cambios.ajustes;
    let (ancla, dice, ancho, todas) = match s.ajustes.lista? {
        Lista::Avisos => (
            "ajuste-avisos",
            "Thread notifications",
            ANCHO_AVISOS,
            opciones(p.notification_mode, |p, v: Avisar| p.notification_mode = v),
        ),
        Lista::Hora => (
            "ajuste-hora",
            "Time format",
            ANCHO_HORA,
            opciones(p.timestamp_format, |p, v: Hora| p.timestamp_format = v),
        ),
        Lista::Envio => (
            "ajuste-envio",
            "Send shortcut",
            ANCHO_ENVIO,
            opciones(p.send_shortcut, |p, v: Envio| p.send_shortcut = v),
        ),
        Lista::Seguir => (
            "ajuste-seguir",
            "Follow-up behavior",
            ANCHO_CORTO,
            opciones(p.follow_up_behavior, |p, v: Seguir| {
                p.follow_up_behavior = v
            }),
        ),
        Lista::Buscador => (
            "ajuste-buscador",
            "Search engine",
            ANCHO_ENVIO,
            opciones(p.browser_search_engine, |p, v: Buscador| {
                p.browser_search_engine = v;
            }),
        ),
        Lista::Letra => (
            "ajuste-letra",
            "Terminal font size",
            ANCHO_CORTO,
            LETRAS_DE_TERMINAL
                .map(|n| Opcion {
                    dice: format!("{n} px"),
                    elegida: n == p.font_size_terminal,
                    elegir: Box::new(move |s, tx| s.preferir(|p| p.font_size_terminal = n, tx)),
                })
                .collect(),
        ),
        Lista::Disposicion => (
            "ajuste-disposicion",
            "Diff layout",
            ANCHO_CORTO,
            dos(DISPOSICION, cambios.partido, App::partir_cambios),
        ),
        Lista::Archivos => (
            "ajuste-archivos",
            "Default diff file state",
            ANCHO_CORTO,
            dos(ARCHIVOS, p.diff_files_collapsed, |s, v, tx| {
                s.preferir(|p| p.diff_files_collapsed = v, tx);
            }),
        ),
        Lista::Enlaces => (
            "ajuste-enlaces",
            "Open links in",
            ANCHO_AVISOS,
            dos(ENLACES, s.nav.enlaces_adentro, |s, v, tx| {
                s.nav.enlaces_adentro = v;
                s.anotar(tx);
            }),
        ),
        Lista::Servidor => del_servidor::servidores(s),
        Lista::Fila(n) => del_servidor::opciones(s, n)?,
        Lista::Campo(clave) => {
            let (ancla, dice, todas) = crate::proveedores_ver::opciones(s, clave)?;
            (ancla, dice, ANCHO_AVISOS, todas)
        }
    };
    let hoja = menu(ancla, dice, ancho, todas, t);
    Some(
        tapa("ajustes-lista-fondo")
            .on_press(|s: &mut App, _: &mut Tx| s.ajustes.lista = None)
            .child(hoja.on_press(|_: &mut App, _: &mut Tx| {}))
            .on_escape(|s: &mut App, tx: &mut Tx| s.escape_en_ajustes(tx))
            .modal_trap(),
    )
}

const DISPOSICION: [&str; 2] = ["Stacked", "Split"];
const ARCHIVOS: [&str; 2] = ["Expanded", "Collapsed"];
const ENLACES: [&str; 2] = ["Your default browser", "T4"];

pub const ANCHO_AVISOS: f32 = 224.0;
const ANCHO_CORTO: f32 = 128.0;
/// Lo que entra en una tarjeta en la pantalla de un celular.
const ANCHO_ANGOSTO: f32 = 200.0;
const ANCHO_HORA: f32 = 160.0;
const ANCHO_ENVIO: f32 = 160.0;

fn general(s: &App, m: &Medidas, t: &Tema) -> Vec<El> {
    let p = &s.ajustes.pref;
    let avisos = vec![
        fila(
            "Thread notifications",
            "System alerts when a thread finishes, fails, or needs input or approval. Applies to \
             this device while T4 is open.",
            Some(desplegable(
                "ajuste-avisos",
                "Thread notifications",
                p.notification_mode.dice(),
                Lista::Avisos,
                match s.angosta() {
                    true => ANCHO_ANGOSTO,
                    false => ANCHO_AVISOS,
                },
                s,
                t,
            )),
            m,
            t,
        ),
        fila(
            "Only when a thread needs you",
            "Approvals, questions and failures. Finished turns stay quiet.",
            Some(perilla(
                "ajuste-solo-si-hace-falta",
                "Only when a thread needs you",
                p.notifications_only_when_needed,
                p.notification_mode == Avisar::Off,
                |p| &mut p.notifications_only_when_needed,
                t,
            )),
            m,
            t,
        ),
        fila(
            "In-app notifications",
            "Show a toast when another thread finishes, fails, or needs input or approval while \
             this app has focus.",
            Some(perilla(
                "ajuste-avisos-adentro",
                "In-app notifications",
                p.in_app_notifications_enabled,
                false,
                |p| &mut p.in_app_notifications_enabled,
                t,
            )),
            m,
            t,
        ),
    ];
    let barra = vec![fila(
        "Working section",
        "Fold working and monitoring threads into a Working section. They return to the top of \
         the inbox when they need you.",
        Some(perilla(
            "ajuste-working",
            "Working section",
            p.sidebar_working_shelf_enabled,
            false,
            |p| &mut p.sidebar_working_shelf_enabled,
            t,
        )),
        m,
        t,
    )];
    let preguntas = vec![
        fila(
            "Unpin confirmation",
            "Ask before unpinning a thread from the pinned section.",
            Some(perilla(
                "ajuste-desfijar",
                "Confirm thread unpinning",
                p.confirm_thread_unpin,
                false,
                |p| &mut p.confirm_thread_unpin,
                t,
            )),
            m,
            t,
        ),
        fila(
            "Archive confirmation",
            "Ask before archiving a thread.",
            Some(perilla(
                "ajuste-archivar",
                "Confirm thread archiving",
                p.confirm_thread_archive,
                false,
                |p| &mut p.confirm_thread_archive,
                t,
            )),
            m,
            t,
        ),
        fila(
            "Delete confirmation",
            "Ask before deleting a thread and its chat history.",
            Some(perilla(
                "ajuste-borrar",
                "Confirm thread deletion",
                p.confirm_thread_delete,
                false,
                |p| &mut p.confirm_thread_delete,
                t,
            )),
            m,
            t,
        ),
        fila(
            "Terminal close confirmation",
            "Ask before closing terminals and stopping their running processes.",
            Some(perilla(
                "ajuste-cerrar-terminal",
                "Confirm terminal closing",
                p.confirm_terminal_close,
                false,
                |p| &mut p.confirm_terminal_close,
                t,
            )),
            m,
            t,
        ),
    ];
    let pantalla = vec![
        fila(
            "Show usage consumed",
            "Fill usage limit bars from 0% to 100% used instead of draining the remaining \
             allowance.",
            Some(perilla(
                "ajuste-usado",
                "Show usage consumed",
                p.usage_limits_show_used,
                false,
                |p| &mut p.usage_limits_show_used,
                t,
            )),
            m,
            t,
        ),
        fila(
            "Time format",
            "System default follows your OS clock preference.",
            Some(desplegable(
                "ajuste-hora",
                "Time format",
                p.timestamp_format.dice(),
                Lista::Hora,
                ANCHO_HORA,
                s,
                t,
            )),
            m,
            t,
        ),
    ];
    vec![
        seccion("Notifications", avisos, t),
        seccion("Sidebar", barra, t),
        seccion("Confirmations", preguntas, t),
        seccion("Display", pantalla, t),
    ]
}

/// Los colores del dibujo de una ventana (`STANDARD_THEME_PREVIEW_COLORS`).
struct Muestra {
    fondo: u32,
    costado: u32,
    superficie: u32,
    acento: u32,
    mensaje: u32,
    enviar: u32,
}

const CLARA: Muestra = Muestra {
    fondo: 0xfcfcfc,
    costado: 0xfafafa,
    superficie: 0xffffff,
    acento: 0xf4f4f5,
    mensaje: 0xe4e4e7,
    enviar: 0x4f46e5,
};
const OSCURA: Muestra = Muestra {
    fondo: 0x0a0a0a,
    costado: 0x0f0f10,
    superficie: 0x121212,
    acento: 0x27272a,
    mensaje: 0x27272a,
    enviar: 0x818cf8,
};

/// `ThemeWireframePane`: una ventana en miniatura.
fn miniatura(de: &'static Muestra, ancho: f32, alto: f32) -> El {
    let raya = hex(0x7f7f7f).pintar().alpha(0.25);
    let px = move |x: f32, y: f32, w: f32, h: f32| [ancho * x, alto * y, ancho * w, alto * h];
    let caja = |[x, y, w, h]: [f32; 4], radio: f32, color: Color| {
        el().size(w, h)
            .radius(radio.min(h / 2.0))
            .fill(color)
            .pin(Some(x), Some(y), None, None)
    };
    let de_color = |n: u32| hex(n).pintar();
    let mensaje = de_color(de.mensaje);
    let [bx, _, bw, bh] = px(0.26, 0.0, 0.68, 0.15);
    let escribir = row()
        .size(bw, bh)
        .pin(Some(bx), Some(alto * 0.77), None, None)
        .radius(6.0)
        .px(4.0)
        .center_y()
        .fill(de_color(de.superficie))
        .border(1.0, raya)
        .child(
            el().size((bw - 8.0) * 0.34, bh * 0.26)
                .radius(bh * 0.13)
                .fill(raya.alpha(raya.a * 0.7)),
        )
        .child(spacer())
        .child(
            el().size(bh * 0.58, bh * 0.58)
                .radius(bh * 0.29)
                .fill(de_color(de.enviar)),
        );
    let [hx, hy, hw, hh] = px(0.75, 0.08, 0.20, 0.46);
    let puntos = [0x34d399, de.enviar, 0xfbbf24];
    let hoja = el()
        .size(hw, hh)
        .pin(Some(hx), Some(hy), None, None)
        .radius(8.0)
        .fill(de_color(de.superficie))
        .border(1.0, raya)
        .box_shadow(Shadow {
            x: 0.0,
            y: 2.0,
            blur: 5.0,
            spread: 0.0,
            color: Color::BLACK.alpha(0.14),
            inset: false,
        })
        .children(puntos.into_iter().enumerate().map(|(n, punto)| {
            let lado = hh * 0.2 * 0.26;
            row()
                .size(hw * 0.78, hh * 0.2)
                .pin(
                    Some(hw * 0.11),
                    Some(hh * (0.1 + 0.3 * n as f32)),
                    None,
                    None,
                )
                .gap(4.0)
                .center_y()
                .child(
                    el().size(lado, lado)
                        .radius(lado / 2.0)
                        .fill(de_color(punto).alpha(0.55)),
                )
                .child(
                    el().size(hw * 0.78 * 0.52, hh * 0.06)
                        .radius(2.0)
                        .fill(raya),
                )
        }));
    el().size(ancho, alto)
        .fill(de_color(de.fondo))
        .child(
            caja(px(0.0, 0.0, 0.22, 1.0), 0.0, de_color(de.costado))
                .border_sides([0.0, 1.0, 0.0, 0.0], raya),
        )
        .child(caja(px(0.03, 0.08, 0.16, 0.08), 6.0, de_color(de.superficie)).border(1.0, raya))
        .child(caja(px(0.03, 0.22, 0.16, 0.07), 6.0, de_color(de.acento)))
        .child(caja(px(0.03, 0.32, 0.16, 0.07), 6.0, mensaje.alpha(0.7)))
        .child(caja(px(0.03, 0.42, 0.16, 0.07), 6.0, mensaje.alpha(0.5)))
        .child(caja(px(0.48, 0.11, 0.24, 0.09), 8.0, mensaje))
        .child(caja(px(0.27, 0.28, 0.34, 0.05), 4.0, raya))
        .child(caja(px(0.27, 0.38, 0.26, 0.05), 4.0, raya))
        .child(escribir)
        .child(hoja)
}

fn apariencia(s: &App, m: &Medidas, t: &Tema) -> Vec<El> {
    let c = &t.c;
    let ancho = (m.columna() - 24.0) / 3.0;
    let (adentro, alto) = (ancho - 18.0, 140.0);
    let una = |de: &Colores| {
        let de = *de;
        let si = s.ajustes.pref.color_scheme == de;
        let dibujo = match de {
            Colores::Light => miniatura(&CLARA, adentro, alto),
            Colores::Dark => miniatura(&OSCURA, adentro, alto),
            Colores::System => {
                let mitad = adentro / 2.0 - 1.0;
                el().size(adentro, alto)
                    .child(
                        el().size(mitad, alto)
                            .clip_rounded(0.0)
                            .pin(Some(0.0), Some(0.0), None, None)
                            .child(miniatura(&CLARA, adentro, alto)),
                    )
                    .child(
                        el().size(mitad, alto)
                            .clip_rounded(0.0)
                            .pin(Some(mitad + 2.0), Some(0.0), None, None)
                            .child(miniatura(&OSCURA, adentro, alto).pin(
                                Some(-mitad - 2.0),
                                Some(0.0),
                                None,
                                None,
                            )),
                    )
            }
        };
        let borde = c.border.alpha(c.border.a * 0.6);
        let marco = el().size(adentro, alto).radius(8.0).border(1.0, borde).pin(
            Some(0.0),
            Some(0.0),
            None,
            None,
        );
        let b = col()
            .key(format!("ajuste-{}", de.dice().to_lowercase()))
            .role("button")
            .label(match de {
                Colores::System => "Follow the system appearance",
                Colores::Light => "Use light mode",
                Colores::Dark => "Use dark mode",
            })
            .a11y_selected(si)
            .w(ancho)
            // 8 y el borde.
            .padding(9.0)
            .gap(6.0)
            .radius(12.0)
            .cursor(Cursor::Pointer)
            .on_press(move |s: &mut App, tx: &mut Tx| s.preferir(|p| p.color_scheme = de, tx))
            .child(
                el().size(adentro, alto)
                    .radius(8.0)
                    .clip_rounded(8.0)
                    .child(dibujo)
                    .child(marco),
            )
            .child(row().w_full().justify_center().child(
                text(de.dice()).font(xs(500.0)).color(if si {
                    c.foreground
                } else {
                    c.muted_foreground
                }),
            ));
        match si {
            true => b
                .fill(c.accent.alpha(c.accent.a * 0.3))
                .border(2.0, c.primary),
            false => b
                .fill(c.card.alpha(0.6))
                .hover_fill(c.accent.alpha(c.accent.a * 0.1))
                .border(1.0, c.border.alpha(c.border.a * 0.7)),
        }
    };
    vec![
        col()
            .w_full()
            .gap(12.0)
            .child(
                row().h(28.0).px(16.0).center_y().child(
                    text("Color scheme")
                        .role("heading")
                        .font(letra(16.0, 24.0, 600.0))
                        .color(c.foreground),
                ),
            )
            .child(
                row()
                    .role("group")
                    .label("Appearance mode")
                    .w_full()
                    .gap(12.0)
                    .children(Colores::TODAS.iter().map(una)),
            ),
        seccion(
            "Fonts",
            vec![fila(
                "Terminal font size",
                "",
                Some(desplegable(
                    "ajuste-letra",
                    "Terminal font size",
                    &format!("{} px", s.ajustes.pref.font_size_terminal),
                    Lista::Letra,
                    ANCHO_CORTO,
                    s,
                    t,
                )),
                m,
                t,
            )],
            t,
        ),
    ]
}

fn charla(s: &App, m: &Medidas, t: &Tema) -> Vec<El> {
    let enviar = fila(
        "Send shortcut",
        "Choose when Enter sends a prompt or inserts a new line",
        Some(desplegable(
            "ajuste-envio",
            "Send shortcut",
            s.ajustes.pref.send_shortcut.dice(),
            Lista::Envio,
            ANCHO_ENVIO,
            s,
            t,
        )),
        m,
        t,
    );
    let p = &s.ajustes.pref;
    let skills = fila(
        "Show skills in slash menu",
        "Also include skills in the / command menu. Skills always appear when you type $.",
        Some(perilla(
            "ajuste-skills",
            "Show skills in slash menu",
            p.show_skills_in_slash_menu,
            false,
            |p| &mut p.show_skills_in_slash_menu,
            t,
        )),
        m,
        t,
    );
    let al_reves = match (crate::TECLAS, p.send_shortcut) {
        (false, _) => "",
        (_, Envio::Enter) => " Press ⌘ + Enter to do the opposite for one message.",
        (_, Envio::ModEnter) => " Press ⌘ + Shift + Enter to do the opposite for one message.",
        (_, Envio::ModEnterMultiline) => {
            " Press ⌘ + Enter for single-line prompts or ⌘ + Shift + Enter for multiline prompts \
             to do the opposite for one message."
        }
    };
    let seguir = fila(
        "Follow-up behavior",
        &format!("Queue follow-ups while the agent runs or steer the current run.{al_reves}"),
        Some(desplegable(
            "ajuste-seguir",
            "Follow-up behavior",
            p.follow_up_behavior.dice(),
            Lista::Seguir,
            ANCHO_CORTO,
            s,
            t,
        )),
        m,
        t,
    );
    vec![
        seccion("Composer", vec![enviar, skills], t),
        seccion("Follow-ups", vec![seguir], t),
    ]
}

fn diferencias(s: &App, m: &Medidas, t: &Tema) -> Vec<El> {
    let a = &s.cambios.ajustes;
    let lista = |clave, dice: &str, elegido: &str, cual| {
        Some(desplegable(clave, dice, elegido, cual, ANCHO_CORTO, s, t))
    };
    let filas = vec![
        fila(
            "Diff layout",
            "Show diffs stacked or side by side. The toggle in the diff toolbar changes this too.",
            lista(
                "ajuste-disposicion",
                "Diff layout",
                DISPOSICION[usize::from(a.partido)],
                Lista::Disposicion,
            ),
            m,
            t,
        ),
        fila(
            "Word wrap",
            "Wrap long lines in diffs.",
            Some(llave(
                "ajuste-renglones",
                "Word wrap",
                !a.sin_ajuste,
                false,
                App::ajustar_cambios,
                t,
            )),
            m,
            t,
        ),
        fila(
            "Hide whitespace changes",
            "Set whether the diff panel ignores whitespace-only edits by default.",
            Some(llave(
                "ajuste-espacios",
                "Hide whitespace changes",
                !a.con_espacios,
                false,
                App::alternar_espacios,
                t,
            )),
            m,
            t,
        ),
        fila(
            "Default diff file state",
            "Start with files expanded or collapsed when opening diffs.",
            lista(
                "ajuste-archivos",
                "Default diff file state",
                ARCHIVOS[usize::from(s.ajustes.pref.diff_files_collapsed)],
                Lista::Archivos,
            ),
            m,
            t,
        ),
    ];
    vec![seccion("Diffs", filas, t)]
}

fn navegador(s: &App, m: &Medidas, t: &Tema) -> Vec<El> {
    let enlaces = fila(
        "Open links in",
        "Where links in the chat open.",
        Some(desplegable(
            "ajuste-enlaces",
            "Open links in",
            ENLACES[usize::from(s.nav.enlaces_adentro)],
            Lista::Enlaces,
            ANCHO_ANGOSTO,
            s,
            t,
        )),
        m,
        t,
    );
    let buscador = fila(
        "Search engine",
        "What the address bar searches when you type something that isn't a URL.",
        Some(desplegable(
            "ajuste-buscador",
            "Search engine",
            s.ajustes.pref.browser_search_engine.dice(),
            Lista::Buscador,
            ANCHO_ENVIO,
            s,
            t,
        )),
        m,
        t,
    );
    let mut todo = vec![seccion("Browser", vec![enlaces, buscador], t)];
    todo.extend(del_servidor::secciones(s, Pagina::Browser, m, t));
    todo
}

fn teclas(s: &App, m: &Medidas, t: &Tema) -> Vec<El> {
    let c = &t.c;
    // `Kbd`: cada tecla en su cuadro.
    let una = |dice: &'static str| {
        row()
            .h(20.0)
            .min_w(20.0)
            .px(4.0)
            .radius(4.0)
            .center()
            .fill(c.foreground.alpha(0.07))
            .child(text(dice).font(xs(500.0)).color(c.muted_foreground))
    };
    let tecla = |con: &'static str| row().gap(4.0).children(con.split(' ').map(una));
    let grupos = atajos(s.ajustes.pref.send_shortcut);
    let uno = |(dice, atajos): (&'static str, Vec<(&'static str, &'static str)>)| {
        let filas = atajos
            .into_iter()
            .map(|(que, con)| fila(que, "", Some(tecla(con)), m, t));
        seccion(dice, filas.collect(), t)
    };
    grupos.into_iter().map(uno).collect()
}

fn datos(s: &App, m: &Medidas, t: &Tema) -> Vec<El> {
    use crate::actualizar_ver as a;
    let version = format!("Version {}", crate::VERSION);
    let mut filas = vec![fila(&version, &a::detalle(s), Some(a::boton(s, t)), m, t)];
    if let Some((anterior, boton)) = a::volver(s, t) {
        filas.push(fila(
            &format!("Previous version {anterior}"),
            "Restarts the app. Your threads, drafts and settings stay as they are.",
            Some(boton),
            m,
            t,
        ));
    }
    let mut todo = vec![seccion("App", filas, t)];
    let cambios = a::cambios(s);
    if !cambios.is_empty() {
        let filas = cambios.iter().map(|c| fila(c, "", None, m, t)).collect();
        todo.push(seccion("What\u{2019}s new", filas, t));
    }
    todo.push(seccion(
        "Unofficial",
        vec![fila(
            "Not made by T3 Tools",
            "T4 is an independent client for T3 Code. It is not affiliated with, endorsed by or \
             maintained by T3 Tools, Inc. The website has the licenses of everything it includes.",
            Some(a::sitio(t)),
            m,
            t,
        )],
        t,
    ));
    todo
}

/// La ventana de Settings y lo que se abre encima.
pub fn flotante(s: &App) -> Vec<El> {
    if !s.ajustes.abierto {
        return Vec::new();
    }
    let t = s.tema();
    let c = &t.c;
    let m = Medidas::de(s);
    let secciones = match s.ajustes.pagina {
        Pagina::General => general(s, &m, t),
        Pagina::Appearance => apariencia(s, &m, t),
        Pagina::Chat => charla(s, &m, t),
        Pagina::Diffs => diferencias(s, &m, t),
        Pagina::Keybindings => teclas(s, &m, t),
        Pagina::Browser => navegador(s, &m, t),
        p @ (Pagina::Providers
        | Pagina::Threads
        | Pagina::SourceControl
        | Pagina::Worktrees
        | Pagina::Maintenance) => del_servidor::secciones(s, p, &m, t),
        Pagina::About => datos(s, &m, t),
    };
    let (redondo, borde) = match m.margen > 0.0 {
        true => (16.0, 1.0),
        false => (0.0, 0.0),
    };
    let derecha = col()
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .h_full()
        .child(encabezado(s, t))
        .child(
            col()
                // Cada página arranca arriba.
                .key(format!("ajustes-rollo-{}", s.ajustes.pagina.dice()))
                .w_full()
                .grow(1.0)
                .shrink()
                .min_h(0.0)
                .scroll(ScrollSpec::default())
                .child(
                    row().w_full().justify_center().child(
                        col()
                            .w(m.columna())
                            .pt(24.0)
                            .pb(48.0)
                            .gap(32.0)
                            .children(secciones),
                    ),
                ),
        );
    let hoja = row()
        .key("ajustes-ventana")
        .role("dialog")
        .label("Settings")
        .size(m.hoja[0], m.hoja[1])
        .padding(borde)
        .radius(redondo)
        .clip_rounded(redondo)
        .fill(c.background)
        .border(borde, c.border)
        // Un clic en la ventana no es un clic afuera.
        .on_press(|_: &mut App, _: &mut Tx| {})
        .child(paginas(s, &m, t))
        .child(derecha);
    let fondo = tapa("ajustes-fondo")
        .center()
        .fill(velo(t))
        .backdrop_blur(4.0)
        .on_press(|s: &mut App, tx: &mut Tx| s.abrir_ajustes(false, tx))
        .child(
            el().radius(redondo)
                .shadow(25.0, 50.0, Color::BLACK.alpha(0.4))
                .child(hoja),
        )
        .on_escape(|s: &mut App, tx: &mut Tx| s.escape_en_ajustes(tx))
        .modal_trap();
    let mut todo = vec![fondo];
    todo.extend(lista(s, t));
    todo.extend(crate::proveedores_ver::pregunta(s, t));
    if s.ajustes.restaurando {
        todo.push(confirmacion(
            [
                "ajustes-restaurar-velo",
                "ajustes-restaurar-hoja",
                "ajustes-restaurar-no",
                "ajustes-restaurar-si",
            ],
            "Restore default settings?".into(),
            format!("This will reset: {}.", s.ajustes_cambiados().join(", ")),
            App::responder_restaurar,
            t,
        ));
    }
    todo
}
