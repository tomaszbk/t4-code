//! La ventana de Usage, con las medidas de `apps/web/src/components/usage/{UsagePage,
//! UsageLimitsPooled,UsageProviderChart,UsageShareBar,UsageAccessDialog}.tsx` y `AppRouteModal.tsx`
//! de T3 Code (MIT).

use std::time::Duration;

use rune::{
    Align, Color, Cursor, El, Icon, LineCap, Path, PointerEvent, ScrollSpec, Shape, Side,
    TextStyle, Tx, canvas_with, col, el, icon, row, spacer, text,
};
use t3_actions::limits::{self, Account, Kind, Member, Pace, Pool, PoolCap, Reset};
use t3_actions::usage::{
    self, Agent, Amount, ByType, Merged, Period, Savings, Window, count, percent, tokens, usd,
};

use crate::app::App;
use crate::barra::{boton, boton_con};
use crate::barra_acciones_ver::{sombra_de_menu, superficie, tapa, velo};
use crate::borrar::confirmacion;
use crate::color::{Css, hex, oklch};
use crate::devices_ver::boton_texto;
use crate::iconos as i;
use crate::navegador_vista::girando;
use crate::tema::{self, Tema};
use crate::uso::{Cargando, Menu, Metrica, PERIODOS, clave_de_permiso};

/// Los números van todos del mismo ancho, para que no salten al cambiar. `tabular-nums`.
fn letra(tam: f32, renglon: f32, peso: f32) -> TextStyle {
    tema::letra(tam, renglon, peso).features("\"tnum\"")
}

fn sm(peso: f32) -> TextStyle {
    letra(14.0, 20.0, peso)
}

fn xs(peso: f32) -> TextStyle {
    letra(12.0, 16.0, peso)
}

const ALTO_GRAFICO: f32 = 224.0;
/// `PLOT_TOP` sobre `VIEW_HEIGHT`: el lugar de la línea del máximo.
const TECHO: f32 = ALTO_GRAFICO * 8.0 / 260.0;

/// Lo que se ocupa con la ventana de este tamaño.
#[derive(Clone, Copy)]
struct Medidas {
    hoja: [f32; 2],
    /// El ancho de lo que se lee.
    ancho: f32,
    /// `lg`, `md` y `sm`.
    grande: bool,
    medio: bool,
    chico: bool,
}

impl Medidas {
    fn de(s: &App) -> Self {
        let (ancho, alto) = (s.ancho.get(), s.alto.get());
        let margen = match ancho {
            1024.0.. => 40.0,
            640.0.. => 24.0,
            _ => 0.0,
        };
        let hoja = [
            (ancho - 2.0 * margen).min(1280.0),
            (alto - 2.0 * margen).min(960.0),
        ];
        Self {
            hoja,
            ancho: (hoja[0] - 2.0).min(1024.0) - 48.0,
            grande: ancho >= 1024.0,
            medio: ancho >= 768.0,
            chico: ancho >= 640.0,
        }
    }

    /// Las tiras no entran: van en menús.
    fn angosta(&self) -> bool {
        self.hoja[0] - 30.0 < 896.0
    }
}

fn color(a: Agent, t: &Tema) -> Color {
    match a {
        Agent::Codex if t.oscuro => Color::WHITE,
        Agent::Codex => t.c.foreground,
        Agent::Claude => hex(0xd97757).pintar(),
        Agent::Antigravity => hex(0x8c7bd1).pintar(),
    }
}

fn marca(a: Agent, tam: f32, t: &Tema) -> El {
    let dibujo = i::proveedor(a.driver()).unwrap_or(&i::AGENTE);
    let tinta = match a {
        Agent::Claude => color(a, t),
        _ => t.c.foreground,
    };
    // El dibujo de los logos deja más aire alrededor que el de T3.
    let grande = tam * 1.2;
    let corre = Some((tam - grande) / 2.0);
    el().size(tam, tam).shrink_by(0.0).child(
        icon(dibujo, grande)
            .color(tinta)
            .pin(corre, corre, None, None),
    )
}

/// Una cifra que se está por actualizar se ve apagada.
fn cifra(e: El, cargando: bool) -> El {
    match cargando {
        true => e.opacity(0.4),
        false => e,
    }
}

/// Las opciones de una tira: clave, qué dice, si está elegida, y su atajo.
type Opcion = (String, String, bool, String);

fn tira(
    dice: &'static str,
    opciones: Vec<Opcion>,
    elegir: impl Fn(&mut App, usize, &mut Tx) + Clone + 'static,
    t: &Tema,
) -> El {
    let c = &t.c;
    let opcion = |(n, (clave, dice, si, ayuda)): (usize, Opcion)| {
        let elegir = elegir.clone();
        let b = row()
            .key(clave)
            .role("button")
            .label(dice.clone())
            .help(ayuda)
            .a11y_selected(si)
            .h(24.0)
            .px(11.0)
            .radius(6.0)
            .center()
            .cursor(Cursor::Pointer)
            .on_press(move |s: &mut App, tx: &mut Tx| elegir(s, n, tx));
        let letras = text(dice).font(tema::sm(500.0));
        match (si, t.oscuro) {
            (true, true) => b
                .fill(c.input.alpha(c.input.a * 0.72))
                .child(letras.color(c.foreground)),
            (true, false) => b
                .fill(c.background)
                .shadow(1.0, 2.0, Color::BLACK.alpha(0.1))
                .child(letras.color(c.foreground)),
            (false, oscuro) => b
                .hover_fill(match oscuro {
                    true => c.input.alpha(c.input.a * 0.32),
                    false => c.background.alpha(0.55),
                })
                .child(letras.color(c.muted_foreground)),
        }
    };
    row()
        .key(dice)
        .role("group")
        .label(dice)
        .padding(2.0)
        .gap(2.0)
        .radius(8.0)
        .shrink_by(0.0)
        .fill(c.input.alpha(c.input.a * 0.4))
        .children(opciones.into_iter().enumerate().map(opcion))
}

const ATAJOS: [&str; 4] = ["⇧⌘1", "⇧⌘2", "⌥⌘3", "⌥⌘4"];

fn periodos(s: &App) -> Vec<Opcion> {
    let una = |((dias, dice), atajo): ((i64, &str), &str)| {
        let si = s.uso.dias == dias;
        (
            format!("uso-{dias}"),
            dice.to_owned(),
            si,
            format!("{dice} ({atajo})"),
        )
    };
    PERIODOS.into_iter().zip(ATAJOS).map(una).collect()
}

fn metricas(s: &App) -> Vec<Opcion> {
    let una = |m: Metrica| {
        let atajo = m.id()[..1].to_uppercase();
        (
            format!("uso-{}", m.id()),
            m.dice().to_owned(),
            s.uso.metrica == m,
            format!("{} ({atajo})", m.dice()),
        )
    };
    Metrica::TODAS.into_iter().map(una).collect()
}

/// Lo que abre un menú: qué dice, y la flecha.
fn desplega(
    clave: &'static str,
    dice: String,
    menu: Menu,
    problema: bool,
    s: &App,
    t: &Tema,
) -> El {
    let c = &t.c;
    let abierto = s.uso.menu == Some(menu);
    let flecha = match problema {
        true => icon(&i::ERROR, 14.0).color(c.warning_foreground),
        false => {
            icon(&i::ABAJO, 14.0).color(c.muted_foreground.alpha(if abierto { 1.0 } else { 0.6 }))
        }
    };
    row()
        .key(clave)
        .role("button")
        .label(dice.clone())
        .expanded(abierto)
        .gap(2.0)
        .center_y()
        .shrink()
        .min_w(40.0)
        .cursor(Cursor::Pointer)
        .on_press(move |s: &mut App, _: &mut Tx| {
            s.uso.menu = (s.uso.menu != Some(menu)).then_some(menu);
        })
        .child(
            text(dice)
                .font(sm(500.0))
                .color(c.foreground)
                .truncate()
                .shrink()
                .min_w(0.0),
        )
        .child(flecha.shrink_by(0.0))
}

fn encabezado(s: &App, m: Medidas, t: &Tema) -> El {
    let c = &t.c;
    let u = &s.uso;
    let limites = u.metrica == Metrica::Limites;
    let mut elegidos = s.equipos_de_uso();
    let equipos = match (&u.equipos, elegidos.next(), elegidos.next()) {
        (None, ..) => "All environments".into(),
        (_, Some(uno), None) => uno.1.clone(),
        _ => format!("{} environments", s.equipos_de_uso().count()),
    };
    let mut visibles = Agent::ALL.into_iter().filter(|a| u.ve(*a));
    let agentes = match (visibles.next(), visibles.next(), visibles.next()) {
        (None, ..) => "No providers".into(),
        (Some(uno), None, _) => uno.label().into(),
        (_, _, None) => "2 providers".into(),
        _ => "All providers".to_owned(),
    };
    let falla = s.equipos_de_uso().any(|e| s.falla_de_uso(&e.0).is_some());
    let vieja = u
        .mostrado
        .as_ref()
        .is_some_and(|m| !m.suma.excluded.is_empty());
    let barra = || {
        text("/")
            .font(sm(400.0))
            .color(c.muted_foreground.alpha(0.8))
    };
    let ocupado = u.actualizando();
    let puede = limites
        || s.equipos_de_uso()
            .any(|e| u.lecturas.get(&e.0).and_then(|l| l.lee) == Some(true));
    let actualizar = match ocupado {
        true => el()
            .key("uso-actualizar")
            .size(28.0, 28.0)
            .center()
            .shrink_by(0.0)
            .child(girando(16.0, c.muted_foreground)),
        false => {
            let dice = if limites {
                "Refresh limits"
            } else {
                "Refresh usage"
            };
            let dibujo = icon(&i::RECARGAR_TODO, 14.0).color(c.sidebar_icon);
            let b = boton_con("uso-actualizar", dibujo, dice, t).shrink_by(0.0);
            match puede {
                true => b.on_press(|s: &mut App, _: &mut Tx| s.actualizar_uso()),
                false => b.disabled(true).opacity(0.5),
            }
        }
    };
    let en_periodo = |s: &mut App, n: usize, tx: &mut Tx| s.elegir_periodo(PERIODOS[n].0, tx);
    let en_metrica = |s: &mut App, n: usize, tx: &mut Tx| s.elegir_metrica(Metrica::TODAS[n], tx);
    let mut controles = row().gap(8.0).center_y().shrink_by(0.0);
    if m.angosta() {
        controles = controles
            .children((!limites).then(|| {
                let dice = PERIODOS.iter().find(|p| p.0 == u.dias).map_or("", |p| p.1);
                desplega("uso-periodo", dice.into(), Menu::Periodo, false, s, t)
            }))
            .child(desplega(
                "uso-metrica",
                u.metrica.dice().into(),
                Menu::Metrica,
                false,
                s,
                t,
            ));
    } else {
        controles = controles
            .children((!limites).then(|| tira("Usage period", periodos(s), en_periodo, t)))
            .child(tira("Usage metric", metricas(s), en_metrica, t));
    }
    row()
        .key("uso-encabezado")
        .w_full()
        .min_h(49.0)
        .pl(21.0)
        .pr(8.0)
        .gap(4.0)
        .center_y()
        .shrink_by(0.0)
        .border_sides([0.0, 0.0, 1.0, 0.0], c.border)
        .child(
            row()
                .gap(12.0)
                .center_y()
                .shrink()
                .min_w(0.0)
                .child(
                    text("Usage")
                        .role("heading")
                        .font(sm(500.0))
                        .color(c.muted_foreground),
                )
                .child(barra())
                .child(desplega(
                    "uso-equipos",
                    equipos,
                    Menu::Equipos,
                    !limites && (falla || vieja),
                    s,
                    t,
                ))
                .child(barra())
                .child(desplega("uso-agentes", agentes, Menu::Agentes, false, s, t)),
        )
        .child(spacer())
        .child(controles.child(actualizar))
        .child(
            boton("uso-cerrar", &i::CERRAR, "Close", t)
                .shrink_by(0.0)
                .on_press(|s: &mut App, tx: &mut Tx| s.abrir_uso(false, tx)),
        )
}

fn renglon(clave: String, dice: String, si: bool, adentro: El, t: &Tema) -> El {
    row()
        .key(clave)
        .role("menuitemcheckbox")
        .label(dice)
        .checked(si)
        .w_full()
        .min_h(28.0)
        .pl(8.0)
        .pr(16.0)
        .gap(8.0)
        .radius(4.0)
        .center_y()
        .cursor(Cursor::Pointer)
        .hover_fill(t.c.accent)
        .child(
            el().size(16.0, 16.0)
                .shrink_by(0.0)
                .children(si.then(|| icon(&i::TILDE, 16.0).color(t.c.foreground))),
        )
        .child(adentro.grow(1.0).shrink().min_w(0.0))
}

fn letras(dice: impl Into<String>, t: &Tema) -> El {
    text(dice.into())
        .font(sm(400.0))
        .color(t.c.foreground)
        .truncate()
        .shrink()
        .min_w(0.0)
}

fn raya(t: &Tema) -> El {
    el().h(1.0)
        .mx(8.0)
        .my(4.0)
        .fill(t.c.border)
        .role("separator")
}

fn menu_de_equipos(s: &App, t: &Tema) -> El {
    let c = &t.c;
    let u = &s.uso;
    let con_estado = u.metrica != Metrica::Limites;
    let nota = |dice: String| {
        text(dice)
            .font(xs(400.0))
            .color(c.muted_foreground)
            .wrap()
            .w_full()
    };
    let uno = |(id, nombre): &(std::sync::Arc<str>, String)| {
        let (estado, mal) = s.estado_de_uso(id);
        let estado = con_estado.then(|| {
            text(estado)
                .font(xs(400.0))
                .color(if mal { c.error } else { c.muted_foreground })
                .shrink_by(0.0)
        });
        let adentro = row()
            .gap(8.0)
            .center_y()
            .child(letras(nombre.as_str(), t).grow(1.0))
            .children(estado);
        let clave = format!("uso-equipo-{id}");
        let id = id.clone();
        renglon(clave, nombre.clone(), u.elegido(&id), adentro, t)
            .on_press(move |s: &mut App, tx: &mut Tx| s.alternar_equipo(Some(&id), tx))
    };
    let leidos = |con: bool| {
        let resumen = |id: &str| u.lecturas.get(id).is_some_and(|l| l.resumen.is_some());
        s.equipos_de_uso()
            .filter(|e| resumen(&e.0) == con && s.falla_de_uso(&e.0).is_none())
            .count()
    };
    let parcial = con_estado && leidos(true) > 0 && leidos(false) > 0;
    let mut avisos = Vec::new();
    if con_estado {
        for (id, nombre) in s.equipos_de_uso() {
            avisos.extend(s.falla_de_uso(id).map(|f| format!("{nombre}: {f}")));
        }
        if let Some(m) = &u.mostrado {
            avisos.extend(m.suma.excluded.iter().map(|e| e.1.clone()));
            if !m.suma.duplicates.is_empty() {
                avisos.push(format!(
                    "Counted once across environments sharing a transcript directory: {}",
                    m.suma.duplicates.join(", ")
                ));
            }
        }
    }
    superficie("uso-menu-equipos", "Environments", t)
        .min_w(224.0)
        .max_w(384.0)
        .box_shadow(sombra_de_menu(t))
        .child(
            renglon(
                "uso-equipo-todos".into(),
                "All environments".into(),
                u.equipos.is_none(),
                letras("All environments", t),
                t,
            )
            .on_press(|s: &mut App, tx: &mut Tx| s.alternar_equipo(None, tx)),
        )
        .child(raya(t))
        .children(s.servidores.iter().map(uno))
        .children(
            s.servidores
                .is_empty()
                .then(|| nota("No environments connected.".into()).padding(8.0)),
        )
        .children(parcial.then(|| {
            nota("Totals are partial while selected environments scan.".into()).padding(8.0)
        }))
        .children((!avisos.is_empty()).then(|| {
            col()
                .w_full()
                .padding(8.0)
                .gap(4.0)
                .border_sides([1.0, 0.0, 0.0, 0.0], c.border)
                .children(avisos.into_iter().map(nota))
        }))
        .anchored("uso-equipos", Side::Bottom, Align::Start, 4.0)
}

fn menu_de_agentes(s: &App, t: &Tema) -> El {
    let u = &s.uso;
    let uno = |a: Agent| {
        let adentro = row()
            .gap(8.0)
            .center_y()
            .child(marca(a, 14.0, t))
            .child(letras(a.label(), t));
        renglon(
            format!("uso-agente-{}", a.id()),
            a.label().into(),
            u.ve(a),
            adentro,
            t,
        )
        .on_press(move |s: &mut App, tx: &mut Tx| s.alternar_agente(Some(a), tx))
    };
    superficie("uso-menu-agentes", "Providers", t)
        .min_w(176.0)
        .box_shadow(sombra_de_menu(t))
        .child(
            renglon(
                "uso-agente-todos".into(),
                "All providers".into(),
                u.ocultos.is_empty(),
                letras("All providers", t),
                t,
            )
            .on_press(|s: &mut App, tx: &mut Tx| s.alternar_agente(None, tx)),
        )
        .child(raya(t))
        .children(Agent::ALL.map(uno))
        .anchored("uso-agentes", Side::Bottom, Align::Start, 4.0)
}

fn menu_de_opciones(
    clave: &'static str,
    dice: &'static str,
    ancla: &'static str,
    opciones: Vec<Opcion>,
    elegir: impl Fn(&mut App, usize, &mut Tx) + Clone + 'static,
    t: &Tema,
) -> El {
    let una = |(n, (clave, dice, si, _)): (usize, Opcion)| {
        let elegir = elegir.clone();
        renglon(clave, dice.clone(), si, letras(dice, t), t)
            .on_press(move |s: &mut App, tx: &mut Tx| elegir(s, n, tx))
    };
    superficie(clave, dice, t)
        .min_w(128.0)
        .box_shadow(sombra_de_menu(t))
        .children(opciones.into_iter().enumerate().map(una))
        .anchored(ancla, Side::Bottom, Align::End, 4.0)
}

fn menu(s: &App, t: &Tema) -> Option<El> {
    let hoja = match s.uso.menu? {
        Menu::Equipos => menu_de_equipos(s, t),
        Menu::Agentes => menu_de_agentes(s, t),
        Menu::Periodo => menu_de_opciones(
            "uso-menu-periodo",
            "Usage period",
            "uso-periodo",
            periodos(s),
            |s: &mut App, n, tx: &mut Tx| s.elegir_periodo(PERIODOS[n].0, tx),
            t,
        ),
        Menu::Metrica => menu_de_opciones(
            "uso-menu-metrica",
            "Usage metric",
            "uso-metrica",
            metricas(s),
            |s: &mut App, n, tx: &mut Tx| s.elegir_metrica(Metrica::TODAS[n], tx),
            t,
        ),
    };
    Some(
        tapa("uso-menu-fondo")
            .on_press(|s: &mut App, _: &mut Tx| s.uso.menu = None)
            // Un clic en el menú no es un clic afuera.
            .child(hoja.on_press(|_: &mut App, _: &mut Tx| {}))
            .on_escape(|s: &mut App, tx: &mut Tx| s.escape_en_uso(tx))
            .modal_trap(),
    )
}

fn titulo(dice: impl Into<String>, t: &Tema) -> El {
    text(dice.into())
        .role("heading")
        .font(sm(500.0))
        .color(t.c.foreground)
}

fn gris(dice: impl Into<String>, t: &Tema) -> El {
    text(dice.into())
        .font(sm(400.0))
        .color(t.c.muted_foreground)
}

/// Lo que va mientras no hay nada que mostrar todavía.
fn hueco(ancho: f32, alto: f32, radio: f32, t: &Tema) -> El {
    el().size(ancho, alto)
        .radius(radio)
        .shrink_by(0.0)
        .fill(t.c.muted_foreground.alpha(0.15))
}

fn esqueleto(m: Medidas, t: &Tema) -> Vec<El> {
    let agente = |_| {
        col()
            .w_full()
            .gap(4.0)
            .child(
                row()
                    .w_full()
                    .min_h(20.0)
                    .gap(8.0)
                    .center_y()
                    .child(hueco(8.0, 8.0, 4.0, t))
                    .child(hueco(16.0, 16.0, 8.0, t))
                    .child(hueco(80.0, 14.0, 4.0, t))
                    .child(spacer())
                    .child(hueco(56.0, 14.0, 4.0, t)),
            )
            .child(hueco(144.0, 16.0, 4.0, t))
    };
    let izquierda = col()
        .gap(20.0)
        .child(
            col()
                .gap(4.0)
                .child(hueco(144.0, 40.0, 4.0, t))
                .child(hueco(128.0, 16.0, 4.0, t)),
        )
        .children(Agent::ALL.map(agente));
    let [_, ancho] = columnas(m);
    let derecha = col()
        .gap(12.0)
        .child(hueco(96.0, 20.0, 4.0, t))
        .child(hueco(ancho - 64.0, ALTO_GRAFICO, 4.0, t).ml(64.0));
    vec![
        dos_columnas(m, izquierda, derecha).key("uso-esqueleto"),
        titulo("Totals", t),
        titulo("Breakdown", t),
    ]
}

/// Los totales a la izquierda y el gráfico a la derecha, o uno debajo del otro.
fn columnas(m: Medidas) -> [f32; 2] {
    match m.grande {
        true => [288.0, m.ancho - 288.0 - 24.0],
        false => [m.ancho; 2],
    }
}

fn dos_columnas(m: Medidas, izquierda: El, derecha: El) -> El {
    let [a, b] = columnas(m);
    let caja = if m.grande { row() } else { col() };
    caja.gap(24.0)
        .child(izquierda.w(a).shrink_by(0.0))
        .child(derecha.w(b).shrink_by(0.0))
}

fn plural(n: f64, uno: &str) -> String {
    let s = if n == 1.0 { "" } else { "s" };
    format!("{} {uno}{s}", count(n))
}

fn valor(de: Amount, metrica: Metrica) -> f64 {
    match metrica {
        Metrica::Tokens => de.tokens,
        _ => de.cost,
    }
}

fn dinero_o_tokens(n: f64, metrica: Metrica) -> String {
    match metrica {
        Metrica::Tokens => tokens(n),
        _ => usd(n),
    }
}

/// Los agentes con actividad, o de los que todavía se espera algo.
fn activos(suma: &Merged, cargando: &Cargando) -> Vec<Agent> {
    let con = |a: &Agent| {
        let total = suma.agents.iter().find(|x| x.agent == *a);
        total.is_some_and(|x| x.amount.tokens > 0.0 || x.amount.cost > 0.0)
            || cargando.de.contains(a)
    };
    Agent::ALL.into_iter().filter(con).collect()
}

fn resumen(s: &App, suma: &Merged, cargando: &Cargando, t: &Tema) -> El {
    let c = &t.c;
    let metrica = s.uso.metrica;
    let algo = cargando.algo();
    let cuanto = dinero_o_tokens(valor(suma.total, metrica), metrica);
    let costo = metrica == Metrica::Costo;
    let sesiones = plural(suma.sessions, "session");
    let detalle = row()
        .gap(4.0)
        .center_y()
        .child(cifra(
            text(sesiones).font(xs(400.0)).color(c.muted_foreground),
            algo,
        ))
        .children(costo.then(|| {
            text("· API estimate")
                .font(xs(400.0))
                .color(c.muted_foreground)
        }))
        .children((costo && suma.unpriced_share > 0.0).then(|| {
            el().key("uso-sin-precio")
                .size(12.0, 12.0)
                .help(format!(
                    "API estimate excludes {} unpriced records.",
                    percent(suma.unpriced_share)
                ))
                .child(icon(&i::INFORMA, 12.0).color(c.muted_foreground))
        }));
    let mut agentes = activos(suma, cargando);
    let de = |a: Agent| suma.agents.iter().find(|x| x.agent == a);
    let total = |a: Agent| de(a).map_or(0.0, |x| valor(x.amount, metrica));
    agentes.sort_by(|a, b| total(*b).total_cmp(&total(*a)));
    let uno = |a: Agent| {
        let datos = de(a);
        let monto = datos.map_or(Amount::default(), |x| x.amount);
        let espera = cargando.a(a);
        // Todavía no se sabe nada de él.
        let vacio = espera && monto == Amount::default();
        let (parte, resto) = match costo {
            true => (
                datos.map_or(0.0, |x| x.cost_share),
                format!("of cost · {} tokens", tokens(monto.tokens)),
            ),
            false => (
                datos.map_or(0.0, |x| x.token_share),
                format!("of tokens · {}", usd(monto.cost)),
            ),
        };
        let numero = match vacio {
            true => "-".to_owned(),
            false => dinero_o_tokens(valor(monto, metrica), metrica),
        };
        let sesiones = plural(datos.map_or(0.0, |x| x.sessions), "session");
        let sesiones = text(if vacio { String::new() } else { sesiones })
            .font(letra(11.0, 16.0, 400.0))
            .color(c.muted_foreground)
            .shrink_by(0.0);
        let segunda = match vacio {
            true => String::new(),
            false => format!("{} {resto}", percent(parte)),
        };
        col()
            .key(format!("uso-de-{}", a.id()))
            .w_full()
            .gap(4.0)
            .child(
                row()
                    .w_full()
                    .h(21.0)
                    .gap(8.0)
                    .center_y()
                    .child(
                        el().size(8.0, 8.0)
                            .radius(4.0)
                            .fill(color(a, t))
                            .shrink_by(0.0),
                    )
                    .child(marca(a, 16.0, t))
                    .child(
                        row()
                            .gap(6.0)
                            .center_y()
                            .shrink()
                            .min_w(0.0)
                            .child(letras(a.label(), t))
                            .child(cifra(sesiones, espera)),
                    )
                    .child(spacer())
                    .child(cifra(
                        text(numero)
                            .font(sm(500.0))
                            .color(c.foreground)
                            .shrink_by(0.0),
                        espera,
                    )),
            )
            .child(cifra(
                text(segunda)
                    .font(tema::xs(400.0))
                    .color(c.muted_foreground)
                    .min_h(16.0),
                espera,
            ))
    };
    col()
        .gap(20.0)
        .child(
            col()
                .gap(4.0)
                .child(cifra(
                    text(cuanto)
                        .key("uso-total")
                        .font(letra(36.0, 40.0, 600.0))
                        .color(c.foreground),
                    algo,
                ))
                .child(detalle),
        )
        .children(agentes.into_iter().map(uno))
}

/// Hasta dónde llega el eje y dónde van sus marcas, en números redondos. `niceScale`.
fn escala(pico: f64, minimo: f64) -> (f64, Vec<f64>) {
    if pico <= 0.0 {
        return (0.0, vec![0.0]);
    }
    let paso = pico / 4.0;
    let orden = 10f64.powf(paso.log10().floor());
    let redondo = match paso / orden {
        n if n > 5.0 => 10.0,
        n if n > 2.0 => 5.0,
        n if n > 1.0 => 2.0,
        _ => 1.0,
    };
    let paso = (redondo * orden).max(minimo);
    let cuantas = (pico / paso).ceil() as i32;
    let marcas = (0..=cuantas).map(|n| f64::from(n) * paso).collect();
    (f64::from(cuantas) * paso, marcas)
}

/// Una curva que pasa por todos los puntos sin pasarse de largo. `smoothCurve`.
fn curva(puntos: &[[f32; 2]]) -> Option<Path> {
    let n = puntos.len();
    let primero = *puntos.first().filter(|_| n > 1)?;
    let ancho = |i: usize| puntos[i + 1][0] - puntos[i][0];
    let pendiente = |i: usize| (puntos[i + 1][1] - puntos[i][1]) / ancho(i);
    let pendientes: Vec<f32> = (0..n - 1).map(pendiente).collect();
    let mut tangentes: Vec<f32> = (0..n)
        .map(|i| match i {
            0 => pendientes[0],
            i if i == n - 1 => pendientes[n - 2],
            i if pendientes[i - 1] * pendientes[i] <= 0.0 => 0.0,
            i => f32::midpoint(pendientes[i - 1], pendientes[i]),
        })
        .collect();
    for (i, p) in pendientes.iter().copied().enumerate() {
        if p == 0.0 {
            tangentes[i] = 0.0;
            tangentes[i + 1] = 0.0;
            continue;
        }
        let largo = (tangentes[i] / p).hypot(tangentes[i + 1] / p);
        if largo > 3.0 {
            tangentes[i] *= 3.0 / largo;
            tangentes[i + 1] *= 3.0 / largo;
        }
    }
    let tramo = |camino: Path, i: usize| {
        let ([x, y], [x2, y2]) = (puntos[i], puntos[i + 1]);
        let d = ancho(i) / 3.0;
        camino.cubic_to(
            [x + d, y + tangentes[i] * d],
            [x2 - d, y2 - tangentes[i + 1] * d],
            [x2, y2],
        )
    };
    Some((0..n - 1).fold(Path::new().move_to(primero), tramo))
}

/// Qué período queda bajo el puntero.
fn senalado(puntero: Option<[f32; 4]>, cuantos: usize) -> Option<usize> {
    let [x, _, ancho, _] = puntero?;
    let ultimo = cuantos.checked_sub(1)?;
    let parte = (x / ancho.max(1.0)).clamp(0.0, 1.0);
    Some(((parte * ultimo as f32).round() as usize).min(ultimo))
}

fn grafico(s: &App, suma: &Merged, ventana: &Window, cargando: &Cargando, t: &Tema) -> El {
    let c = &t.c;
    let metrica = s.uso.metrica;
    let periodos = ventana.periods();
    let vacio = Period::default();
    let de = |p: &i64, a: Agent| {
        let periodo = suma.periods.get(p).unwrap_or(&vacio);
        periodo.by_agent.get(&a).map_or(0.0, |x| valor(*x, metrica))
    };
    let agentes = activos(suma, cargando);
    let mut series: Vec<(Agent, Vec<f64>)> = agentes
        .iter()
        .map(|a| (*a, periodos.iter().map(|p| de(p, *a)).collect()))
        .collect();
    let total = |serie: &(Agent, Vec<f64>)| serie.1.iter().sum::<f64>();
    series.sort_by(|a, b| total(b).total_cmp(&total(a)));
    let pico = series.iter().flat_map(|x| x.1.iter().copied());
    let pico = pico.fold(0.0, f64::max);
    let minimo = if metrica == Metrica::Tokens {
        1.0
    } else {
        0.01
    };
    let con_numeros = pico > 0.0 || !cargando.algo();
    let (tope, marcas) = match con_numeros {
        true => escala(pico, minimo),
        false => (4.0, vec![0.0, 1.0, 2.0, 3.0, 4.0]),
    };
    let alto = move |n: f64| match tope {
        0.0 => ALTO_GRAFICO,
        _ => ALTO_GRAFICO - (n / tope) as f32 * (ALTO_GRAFICO - TECHO),
    };
    let chico = |dice: String| {
        text(dice)
            .font(letra(10.0, 14.0, 400.0))
            .color(c.muted_foreground)
    };
    let eje = marcas.iter().filter(|_| con_numeros).map(|n| {
        let dice = match *n {
            0.0 => "0".to_owned(),
            n => dinero_o_tokens(n, metrica),
        };
        chico(dice).pin(None, Some(alto(*n) - 6.0), Some(0.0), None)
    });
    let eje = el().size(56.0, ALTO_GRAFICO).shrink_by(0.0).children(eje);
    let en = senalado(s.uso.puntero, periodos.len());
    let rayas: Vec<f32> = marcas.iter().map(|n| alto(*n)).collect();
    let lineas: Vec<(Color, f32, Vec<f32>)> = series
        .iter()
        .map(|(a, valores)| {
            let apagada = if cargando.a(*a) { 0.4 } else { 1.0 };
            let alturas = valores.iter().map(|n| alto(*n)).collect();
            (color(*a, t), apagada, alturas)
        })
        .collect();
    let (borde, guia) = (c.border, c.muted_foreground);
    let cuantos = periodos.len();
    let dibujo = canvas_with(move |[ancho, _], _| {
        let paso = ancho / (cuantos.max(2) - 1) as f32;
        let mut figura = rayas.iter().fold(Shape::new(), |f, y| {
            f.rect([0.0, (y - 0.5).min(ALTO_GRAFICO - 0.5), ancho, 1.0], borde)
        });
        let camino = |alturas: &[f32]| {
            let puntos = alturas.iter().enumerate();
            let puntos: Vec<_> = puntos.map(|(i, y)| [i as f32 * paso, *y]).collect();
            curva(&puntos)
        };
        for (color, apagada, alturas) in &lineas {
            if let Some(linea) = camino(alturas) {
                let area = linea
                    .line_to([ancho, ALTO_GRAFICO])
                    .line_to([0.0, ALTO_GRAFICO])
                    .close();
                figura = figura.fill_path(&area, color.alpha(0.12 * apagada));
            }
        }
        for (color, apagada, alturas) in &lineas {
            if let Some(linea) = camino(alturas) {
                figura = figura.stroke_path(&linea, 2.0, LineCap::Round, color.alpha(*apagada));
            }
        }
        match en {
            Some(i) => figura.rect(
                [i as f32 * paso - 0.5, TECHO, 1.0, ALTO_GRAFICO - TECHO],
                guia,
            ),
            None => figura,
        }
    });
    let plano = el()
        .key("uso-grafico")
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .h(ALTO_GRAFICO)
        .clip_rounded(0.0)
        .on_pointer_move_local(|s: &mut App, p: PointerEvent, _: &mut Tx| {
            s.uso.puntero = Some([p.x, p.y, p.w, p.h]);
        })
        .on_hover_change(|s: &mut App, si: bool, _: &mut Tx| {
            if !si {
                s.uso.puntero = None;
            }
        })
        .child(dibujo.w_full().h(ALTO_GRAFICO));
    let globo = en.map(|n| {
        let periodo = periodos[n];
        let fila = |dibujo: Option<El>, dice: &'static str, cuanto: f64| {
            row()
                .w_full()
                .gap(12.0)
                .center_y()
                .child(
                    row()
                        .gap(6.0)
                        .center_y()
                        .children(dibujo)
                        .child(text(dice).font(xs(400.0)).color(c.muted_foreground)),
                )
                .child(spacer())
                .child(
                    text(dinero_o_tokens(cuanto, metrica))
                        .font(xs(400.0))
                        .color(c.foreground),
                )
        };
        let filas = agentes
            .iter()
            .map(|a| fila(Some(marca(*a, 12.0, t)), a.label(), de(&periodo, *a)));
        let todo = agentes.iter().map(|a| de(&periodo, *a)).sum();
        let [x, y, ancho, _] = s.uso.puntero.unwrap_or_default();
        // Del lado donde entra, y nunca bajo el puntero.
        let caja = col()
            .key("uso-globo")
            .role("tooltip")
            .min_w(144.0)
            .px(11.0)
            .py(9.0)
            .radius(12.0)
            .fill(c.background.alpha(0.84))
            .backdrop_blur(12.0)
            .border(1.0, c.border.alpha(c.border.a * 0.5))
            .shadow(
                8.0,
                24.0,
                Color::BLACK.alpha(if t.oscuro { 0.5 } else { 0.12 }),
            )
            .child(
                text(ventana.pointed(periodo, s.doce()))
                    .font(xs(400.0))
                    .color(c.muted_foreground)
                    .mb(4.0),
            )
            .children(filas)
            .child(
                fila(None, "Total", todo)
                    .mt(4.0)
                    .pt(4.0)
                    .border_sides([1.0, 0.0, 0.0, 0.0], c.border),
            );
        let arriba = (y > ALTO_GRAFICO / 2.0).then_some(ALTO_GRAFICO - y + 12.0);
        let abajo = arriba.is_none().then_some(y + 12.0);
        // Lo que ocupa con el nombre más largo y una cifra de siete.
        match x + 12.0 + 180.0 <= ancho {
            true => caja.pin(Some(64.0 + x + 12.0), abajo, None, arriba),
            false => caja.pin(None, abajo, Some(ancho - x + 12.0), arriba),
        }
    });
    let pie = |i: usize| {
        let dice = periodos.get(i).map(|p| ventana.period(*p, s.doce()));
        chico(dice.unwrap_or_default().to_uppercase())
    };
    col()
        .gap(12.0)
        .child(titulo(
            match (ventana.is_hourly(), metrica) {
                (true, Metrica::Tokens) => "Hourly processed tokens",
                (true, _) => "Hourly cost",
                (_, Metrica::Tokens) => "Daily processed tokens",
                _ => "Daily cost",
            },
            t,
        ))
        .child(
            col()
                .w_full()
                .gap(4.0)
                .child(
                    row()
                        .w_full()
                        .gap(8.0)
                        .child(eje)
                        .child(plano)
                        .children(globo),
                )
                .child(
                    row()
                        .w_full()
                        .pl(64.0)
                        .child(pie(0))
                        .child(spacer())
                        .child(pie(cuantos / 2))
                        .child(spacer())
                        .child(pie(cuantos.saturating_sub(1))),
                ),
        )
}

/// Lo que se midió en total, en cinco columnas.
fn totales(suma: &Merged, cargando: bool, m: Medidas, t: &Tema) -> El {
    let c = &t.c;
    let ahorro = match suma.savings {
        Savings::All(n) => usd(n),
        Savings::Some(n) => format!("{} (partial)", usd(n)),
        Savings::Unknown => "Unavailable".into(),
    };
    let todos = [
        ("Processed tokens", tokens(suma.total.tokens)),
        ("Cached input", tokens(suma.tokens.cached)),
        ("Uncached input", tokens(suma.tokens.input)),
        ("Output", tokens(suma.tokens.output)),
        ("Cache savings", ahorro),
    ];
    let cuantas = if m.medio { 5.0 } else { 2.0 };
    let ancho = ((m.ancho - 24.0 * (cuantas - 1.0)) / cuantas).floor();
    let uno = |(dice, cuanto): (&'static str, String)| {
        col()
            .w(ancho)
            .gap(2.0)
            .shrink_by(0.0)
            .child(text(dice).font(xs(400.0)).color(c.muted_foreground))
            .child(cifra(
                text(cuanto)
                    .font(letra(16.0, 24.0, 500.0))
                    .color(c.foreground),
                cargando,
            ))
    };
    col()
        .key("uso-totales")
        .w_full()
        .gap(8.0)
        .child(titulo("Totals", t))
        .child(
            row()
                .w_full()
                .flex_wrap()
                .py(4.0)
                .gap(24.0)
                .children(todos.map(uno)),
        )
}

type Parte = (&'static str, f64, Color);

/// `ink`: cuánto de la tinta lleva sobre el fondo.
fn tinta(parte: f32, t: &Tema) -> Color {
    Css::de(t.c.foreground)
        .mezcla_oklab(parte.into(), Css::de(t.c.background))
        .pintar()
}

fn por_tipo(
    suma: &Merged,
    metrica: Metrica,
    t: &Tema,
) -> Vec<(&'static str, Vec<Parte>, Option<f64>)> {
    let [entra, lee, escribe, sale, otro] = [0.6, 0.3, 0.72, 1.0, 0.44].map(|p| tinta(p, t));
    if metrica == Metrica::Tokens {
        let k = &suma.tokens;
        let piensa = k.reasoning.clamp(0.0, k.output);
        let resto = if piensa > 0.0 {
            "Other output"
        } else {
            "Output"
        };
        let partes = vec![
            ("Input", k.input, entra),
            ("Cache read", k.cached, lee),
            ("Cache write", k.written, escribe),
            ("Thinking", piensa, otro),
            (resto, k.output - piensa, sale),
        ];
        return vec![("Tokens by type", partes, None)];
    }
    let ByType {
        input,
        cache_read,
        cache_write,
        output,
        other,
    } = suma.by_type;
    let mut todas = vec![(
        "Cost by type",
        vec![
            ("Input", input, entra),
            ("Cache read", cache_read, lee),
            ("Cache write", cache_write, escribe),
            ("Output", output, sale),
            // Menos de un centavo es solo redondeo.
            ("Other", if other >= 0.005 { other } else { 0.0 }, otro),
        ],
        None,
    )];
    let v = &suma.by_speed;
    if v.fast + v.ultrafast > 0.0 {
        let partes = vec![
            ("Standard", v.standard, tinta(0.34, t)),
            ("Fast", v.fast, tinta(0.66, t)),
            ("Ultrafast", v.ultrafast, tinta(1.0, t)),
        ];
        todas.push(("Cost by speed", partes, Some(v.premium)));
    }
    todas
}

/// Una barra repartida, y qué es cada parte. `UsageShareBar`.
fn reparto(
    dice: &'static str,
    partes: Vec<Parte>,
    de_mas: Option<f64>,
    ancho: f32,
    metrica: Metrica,
    t: &Tema,
) -> Option<El> {
    let c = &t.c;
    let partes: Vec<Parte> = partes.into_iter().filter(|p| p.1 > 0.0).collect();
    let total: f64 = partes.iter().map(|p| p.1).sum();
    if total <= 0.0 {
        return None;
    }
    let ultima = partes.len() - 1;
    let tramo = |(n, p): (usize, &Parte)| {
        let (a, b) = (
            if n == 0 { 4.0 } else { 2.0 },
            if n == ultima { 4.0 } else { 2.0 },
        );
        el().key(format!("uso-tramo-{dice}-{n}"))
            .h(8.0)
            .grow((p.1 / total * 100.0) as f32)
            .flex_basis(0.0)
            .min_w(4.0)
            .corners([a, b, b, a])
            .fill(p.2)
            .help(format!(
                "{} · {} · {}",
                p.0,
                dinero_o_tokens(p.1, metrica),
                percent(p.1 / total)
            ))
    };
    let nombre = |p: &Parte| {
        row()
            .gap(6.0)
            .center_y()
            .shrink_by(0.0)
            .child(el().size(8.0, 8.0).radius(2.0).fill(p.2))
            .child(text(p.0).font(xs(400.0)).color(c.muted_foreground))
            .child(
                text(dinero_o_tokens(p.1, metrica))
                    .font(xs(400.0))
                    .color(c.foreground),
            )
    };
    Some(
        col()
            .w(ancho)
            .gap(10.0)
            .child(
                row()
                    .w_full()
                    .center_y()
                    .child(titulo(dice, t))
                    .child(spacer())
                    .children(de_mas.map(|n| {
                        row()
                            .gap(4.0)
                            .child(text("Premium").font(xs(400.0)).color(c.muted_foreground))
                            .child(text(usd(n)).font(xs(400.0)).color(c.foreground))
                    })),
            )
            .child(
                row()
                    .w_full()
                    .gap(2.0)
                    .children(partes.iter().enumerate().map(tramo)),
            )
            .child(
                row()
                    .w_full()
                    .flex_wrap()
                    .gaps(4.0, 16.0)
                    .children(partes.iter().map(nombre)),
            ),
    )
}

/// Cuánto ocupa una cifra: los números van todos del mismo ancho.
fn ancho_de(dice: &str, tam: f32) -> f32 {
    let uno = |l: char| match l {
        '0'..='9' | '$' | '-' | '<' | '>' => 0.625,
        '.' | ',' | ' ' | ':' => 0.29,
        '%' | 'M' => 0.87,
        _ => 0.55,
    };
    dice.chars().map(uno).sum::<f32>() * tam
}

/// El ancho de una columna, con su título de 12 y sus celdas de 14.
fn columna<'a>(titulo: &str, celdas: impl Iterator<Item = &'a str>) -> f32 {
    let celdas = celdas.map(|c| ancho_de(c, 14.0));
    celdas.fold(ancho_de(titulo, 12.0), f32::max)
}

/// Un texto contra la derecha de su columna.
fn celda(dice: impl Into<String>, ancho: f32, tinta: Color) -> El {
    let dice = text(dice.into()).font(sm(400.0)).color(tinta);
    row().w(ancho).shrink_by(0.0).justify_end().child(dice)
}

fn cabeza(dice: &str, ancho: f32, t: &Tema) -> El {
    row()
        .w(ancho)
        .shrink_by(0.0)
        .justify_end()
        .child(rotulo(dice, t))
}

fn rotulo(dice: &str, t: &Tema) -> El {
    text(dice.to_owned())
        .font(xs(400.0))
        .color(t.c.muted_foreground)
}

fn sin_actividad(t: &Tema) -> El {
    row()
        .w_full()
        .py(24.0)
        .center()
        .child(gris("No activity in this window.", t))
}

fn por_modelo(suma: &Merged, metrica: Metrica, cargando: &Cargando, m: Medidas, t: &Tema) -> El {
    let c = &t.c;
    let mut modelos: Vec<_> = suma.models.iter().collect();
    if metrica == Metrica::Tokens {
        modelos.sort_by(|a, b| {
            let mas = b.amount.tokens.total_cmp(&a.amount.tokens);
            mas.then(b.amount.cost.total_cmp(&a.amount.cost))
        });
    }
    let pico = modelos.iter().map(|x| valor(x.amount, metrica));
    let pico = pico.fold(0.0, f64::max);
    let filas: Vec<[String; 3]> = modelos
        .iter()
        .map(|x| {
            let sin = x.is_unpriced();
            [
                if sin {
                    "Unpriced".into()
                } else {
                    usd(x.amount.cost)
                },
                match metrica {
                    Metrica::Tokens => percent(x.token_share),
                    _ if sin => String::new(),
                    _ => percent(x.cost_share),
                },
                tokens(x.amount.tokens),
            ]
        })
        .collect();
    let ancho = |n: usize, dice: &str| columna(dice, filas.iter().map(|f| f[n].as_str()));
    let [costo, parte, gasto] = [ancho(0, "Cost"), ancho(1, "Share"), ancho(2, "Tokens")];
    let numero = columna("#", [modelos.len().to_string().as_str()].into_iter());
    let caja = || row().w_full().pl(8.0).pr(8.0).center_y();
    let encabezado = caja()
        .h(33.0)
        .border_sides([0.0, 0.0, 1.0, 0.0], c.border)
        .child(rotulo("#", t).w(numero).shrink_by(0.0))
        .child(rotulo("Model", t).grow(1.0).pl(12.0))
        .child(cabeza("Cost", costo, t).ml(24.0))
        .children(m.chico.then(|| cabeza("Share", parte, t).ml(24.0)))
        .child(cabeza("Tokens", gasto, t).ml(24.0));
    let una = |(n, (x, [dolares, cuanto, k])): (usize, (&&usage::ModelTotals, &[String; 3]))| {
        let v = valor(x.amount, metrica);
        let espera = cargando.a(x.agent);
        let barra = (v > 0.0 && pico > 0.0).then(|| {
            let ancho = ((v / pico) as f32 * 192.0).max(8.0);
            cifra(
                el().mt(6.0)
                    .size(ancho, 2.0)
                    .radius(1.0)
                    .fill(color(x.agent, t)),
                espera,
            )
        });
        let tinta = if x.is_unpriced() {
            c.muted_foreground
        } else {
            c.foreground
        };
        caja()
            .key(format!("uso-modelo-{n}"))
            .h(49.0)
            .hover_fill(c.muted.alpha(c.muted.a * 0.5))
            .border_sides([0.0, 0.0, 1.0, 0.0], c.border.alpha(c.border.a * 0.5))
            .child(rotulo(&(n + 1).to_string(), t).w(numero).shrink_by(0.0))
            .child(
                col()
                    .grow(1.0)
                    .shrink()
                    .min_w(0.0)
                    .pl(12.0)
                    .child(
                        row()
                            .gap(8.0)
                            .center_y()
                            .child(marca(x.agent, 14.0, t))
                            .child(letras(x.model.as_str(), t)),
                    )
                    .children(barra),
            )
            .child(cifra(
                celda(dolares.as_str(), costo, tinta).ml(24.0),
                espera,
            ))
            .children(m.chico.then(|| {
                let e = celda(cuanto.as_str(), parte, c.muted_foreground);
                cifra(e.ml(24.0), espera)
            }))
            .child(cifra(
                celda(k.as_str(), gasto, c.muted_foreground).ml(24.0),
                espera,
            ))
    };
    col()
        .key("uso-por-modelo")
        .w_full()
        .child(encabezado)
        .children(modelos.iter().zip(&filas).enumerate().map(una))
        .children(modelos.is_empty().then(|| sin_actividad(t)))
}

fn por_periodo(
    s: &App,
    suma: &Merged,
    ventana: &Window,
    cargando: &Cargando,
    m: Medidas,
    t: &Tema,
) -> El {
    let c = &t.c;
    let agentes = activos(suma, cargando);
    let mut titulos: Vec<&str> = agentes.iter().map(|a| a.label()).collect();
    titulos.extend(["Total", "Tokens"]);
    let filas: Vec<(i64, Vec<String>)> = suma
        .periods
        .iter()
        .rev()
        .map(|(cuando, p)| {
            let de = |a: &Agent| usd(p.by_agent.get(a).map_or(0.0, |x| x.cost));
            let mut celdas: Vec<String> = agentes.iter().map(de).collect();
            celdas.extend([usd(p.total.cost), tokens(p.total.tokens)]);
            (*cuando, celdas)
        })
        .collect();
    // La primera columna ocupa dos quintos; el resto se reparte según lo que cada una necesita.
    let primera = (m.ancho * 0.4).floor();
    let pide =
        |(n, dice): (usize, &&str)| columna(dice, filas.iter().map(|f| f.1[n].as_str())) + 16.0;
    let piden: Vec<f32> = titulos.iter().enumerate().map(pide).collect();
    let sobra = (m.ancho - primera - 8.0) / piden.iter().sum::<f32>();
    let anchos: Vec<f32> = piden.iter().map(|a| a * sobra.max(1.0)).collect();
    let caja = || row().w_full().pr(8.0).center_y();
    let encabezado = caja()
        .h(33.0)
        .border_sides([0.0, 0.0, 1.0, 0.0], c.border)
        .child(
            rotulo(if ventana.is_hourly() { "Hour" } else { "Day" }, t)
                .w(primera)
                .pl(8.0)
                .shrink_by(0.0),
        )
        .children(
            titulos
                .iter()
                .zip(&anchos)
                .map(|(dice, a)| cabeza(dice, *a, t)),
        );
    let una = |(n, (cuando, celdas)): (usize, &(i64, Vec<String>))| {
        let columnas = celdas
            .iter()
            .zip(&anchos)
            .enumerate()
            .map(|(k, (dice, a))| {
                let (tinta, espera) = match agentes.get(k) {
                    Some(a) => (c.muted_foreground, cargando.a(*a)),
                    None if k == agentes.len() => (c.foreground, cargando.algo()),
                    None => (c.muted_foreground, cargando.algo()),
                };
                cifra(celda(dice.as_str(), *a, tinta), espera)
            });
        caja()
            .key(format!("uso-periodo-{n}"))
            .h(37.0)
            .hover_fill(c.muted.alpha(c.muted.a * 0.5))
            .border_sides([0.0, 0.0, 1.0, 0.0], c.border.alpha(c.border.a * 0.5))
            .child(
                letras(ventana.row(*cuando, s.doce()), t)
                    .w(primera)
                    .pl(8.0)
                    .shrink_by(0.0),
            )
            .children(columnas)
    };
    col()
        .key("uso-por-periodo")
        .w_full()
        .child(encabezado)
        .children(filas.iter().enumerate().map(una))
        .children(filas.is_empty().then(|| sin_actividad(t)))
}

fn consumo(s: &App, m: Medidas, t: &Tema) -> Vec<El> {
    let u = &s.uso;
    let Some(mostrado) = &u.mostrado else {
        return esqueleto(m, t);
    };
    // Ninguno contestó, o a ninguno se le puede preguntar.
    let con = |id: &str| u.lecturas.get(id).is_some_and(|l| l.resumen.is_some());
    if !s.equipos_de_uso().any(|e| con(&e.0)) && !u.de_antes() {
        let varios = s.equipos_de_uso().count() > 1;
        let falla = |(id, nombre): &(std::sync::Arc<str>, String)| {
            let falla = s.falla_de_uso(id)?;
            Some(match varios {
                true => gris(format!("{nombre}: {falla}"), t),
                false => gris(falla, t),
            })
        };
        return vec![
            col()
                .key("uso-sin-datos")
                .w_full()
                .py(48.0)
                .gap(8.0)
                .center()
                .children(s.equipos_de_uso().filter_map(falla)),
        ];
    }
    let (suma, ventana) = (&mostrado.suma, &mostrado.ventana);
    let cargando = s.cargando_uso();
    let algo = cargando.algo();
    let mut todo: Vec<El> = suma
        .messages
        .iter()
        .map(|dice| gris(dice.as_str(), t).wrap().w_full().mb(16.0))
        .collect();
    todo.push(dos_columnas(
        m,
        resumen(s, suma, &cargando, t),
        grafico(s, suma, ventana, &cargando, t),
    ));
    todo.push(totales(suma, algo, m, t));
    if suma.total.tokens > 0.0 {
        let ancho = match m.grande {
            true => (m.ancho - 48.0) / 2.0,
            false => m.ancho,
        };
        let una = |(dice, partes, de_mas)| reparto(dice, partes, de_mas, ancho, u.metrica, t);
        let caja = if m.grande {
            row().gap(48.0)
        } else {
            col().gap(32.0)
        };
        let partes = por_tipo(suma, u.metrica, t).into_iter().filter_map(una);
        todo.push(cifra(caja.w_full().children(partes), algo));
    }
    let como =
        |clave: &str, dice: &str, si: bool| (clave.to_owned(), dice.to_owned(), si, String::new());
    let opciones = vec![
        como("uso-modelo", "Model", !u.por_tiempo),
        como(
            "uso-dia",
            if ventana.is_hourly() { "Hour" } else { "Day" },
            u.por_tiempo,
        ),
    ];
    let elegir = |s: &mut App, n: usize, _: &mut Tx| s.uso.por_tiempo = n == 1;
    todo.push(
        col()
            .w_full()
            .gap(12.0)
            .child(
                row()
                    .w_full()
                    .center_y()
                    .child(titulo("Breakdown", t))
                    .child(spacer())
                    .child(tira("Usage breakdown", opciones, elegir, t)),
            )
            .child(match u.por_tiempo {
                true => por_periodo(s, suma, ventana, &cargando, m, t),
                false => por_modelo(suma, u.metrica, &cargando, m, t),
            }),
    );
    todo
}

/// Las letras de un correo: la primera del nombre y la del dominio.
fn iniciales(correo: &str) -> String {
    let (nombre, dominio) = correo.split_once('@').unwrap_or((correo, ""));
    let dos = [nombre, dominio]
        .into_iter()
        .filter_map(|p| p.chars().next());
    let dos: String = dos.collect::<String>().to_uppercase();
    if dos.is_empty() { "?".into() } else { dos }
}

fn redondel(correo: &str) -> El {
    let suma = correo
        .encode_utf16()
        .fold(0i32, |h, l| h.wrapping_mul(31).wrapping_add(i32::from(l)));
    let tono = f64::from(suma.unsigned_abs() % 360);
    row()
        .size(16.0, 16.0)
        .radius(8.0)
        .center()
        .shrink_by(0.0)
        .fill(oklch(0.85, 0.08, tono).pintar())
        .child(
            text(iniciales(correo))
                .font(letra(10.0, 10.0, 600.0))
                .color(oklch(0.35, 0.1, tono).pintar()),
        )
}

fn nombre_de(a: &Account, t: &Tema) -> El {
    match (&a.name, &a.email) {
        (None, Some(correo)) => redondel(correo),
        _ => text(a.title().to_owned())
            .font(xs(500.0))
            .color(t.c.foreground)
            .truncate()
            .shrink()
            .min_w(0.0),
    }
}

fn clave_de_cuenta(a: &Account, cap: &PoolCap) -> String {
    format!("uso-cuenta-{:?}-{}-{}", cap.kind, cap.id, a.key)
}

/// El color que le puso el usuario, o el del agente.
fn color_de_cuenta(a: &Account, t: &Tema) -> Color {
    let puesto = a.accent.as_deref().and_then(|c| c.strip_prefix('#'));
    match puesto
        .filter(|c| c.len() == 6)
        .map(|c| u32::from_str_radix(c, 16))
    {
        Some(Ok(n)) => hex(n).pintar(),
        _ => color(a.agent, t),
    }
}

/// La barra de una cuenta: lo que queda, lo que se repone y por dónde se debería ir.
fn dibujo_de_barra(
    lleno: f32,
    vuelve: f32,
    usado: bool,
    ritmo: Option<f32>,
    color: Color,
    t: &Tema,
) -> El {
    let (vacio, fondo, marca) = (t.c.muted, t.c.background, t.c.foreground);
    el().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .clip_rounded(6.0)
        .child(
            canvas_with(move |[ancho, alto], _| {
                let mut f = Shape::new().rounded_rect([0.0, 0.0, ancho, alto], 6.0, vacio);
                let lleno = ancho * lleno;
                if lleno > 0.0 {
                    f = f.rounded_rect(
                        [0.0, 0.0, lleno, alto],
                        6.0f32.min(lleno / 2.0),
                        color.alpha(0.35),
                    );
                }
                if vuelve > 0.0 {
                    // Rayas a 45 grados cada 7 puntos, contadas desde donde empieza lo que falta.
                    let hasta = if usado { lleno } else { ancho };
                    let desde = (hasta - ancho * vuelve).max(0.0);
                    let mut x = desde + 2.12 - alto;
                    while x < hasta {
                        // La raya va de (x, alto) a (x + alto, 0), sin salirse de lo que vuelve.
                        let corta = (desde - x).max(0.0);
                        let sobra = (x + alto - hasta).max(0.0);
                        if corta + sobra < alto {
                            let raya = Path::new()
                                .move_to([x + corta, alto - corta])
                                .line_to([x + alto - sobra, sobra]);
                            f = f.stroke_path(&raya, 1.0, LineCap::Round, color.alpha(0.2));
                        }
                        x += 7.0;
                    }
                }
                if let Some(ritmo) = ritmo.filter(|_| ancho >= 6.0) {
                    let x = (ancho * ritmo).clamp(3.0, ancho - 3.0);
                    f = f.rect([x - 3.0, 0.0, 6.0, alto], fondo).rounded_rect(
                        [x - 1.0, 2.0, 2.0, alto - 4.0],
                        1.0,
                        marca,
                    );
                }
                f
            })
            .w_full()
            .h_full(),
        )
}

fn vales(a: &Account, t: &Tema) -> Option<El> {
    let cuantos = a.limits.credits.as_ref().map_or(0, |c| c.available);
    (cuantos > 0).then(|| {
        row()
            .gap(2.0)
            .center_y()
            .child(icon(&i::VALE, 12.0).color(t.c.foreground))
            .child(
                text(cuantos.to_string())
                    .font(letra(11.0, 16.0, 600.0))
                    .color(t.c.foreground),
            )
    })
}

/// Lo que hace la barra de una cuenta, y su renglón cuando no entra.
fn senala(e: El, a: &Account, cap: &PoolCap) -> El {
    let tope = (cap.kind, cap.id.clone());
    let (cuenta, cuenta2) = (a.key.clone(), a.key.clone());
    let tope2 = tope.clone();
    e.role("button")
        .cursor(Cursor::Pointer)
        .hover_delays(Duration::from_millis(300), Duration::from_millis(120))
        .on_hover_change(move |s: &mut App, si: bool, _: &mut Tx| {
            s.sobre_cuenta(&cuenta, &tope, si);
        })
        .on_press(move |s: &mut App, _: &mut Tx| s.tocar_cuenta(&cuenta2, &tope2))
}

fn se_dice(s: &App, a: &Account, m: &Member, ahora: i64) -> String {
    let correo = a.email.as_deref().map(iniciales);
    let nombre = a.name.clone().or(correo).unwrap_or(a.title().into());
    let mut dice = format!(
        "{nombre}: {}% {}",
        s.como_se_ve(m.cap.remaining()),
        s.queda_o_va()
    );
    if let Some(cuando) = m.cap.resets_in(ahora) {
        dice += &format!(", resets {cuando}");
    }
    dice
}

struct EnBarra<'a> {
    a: &'a Account,
    m: &'a Member,
    /// Le vuelve algo cuando se reponga.
    repone: bool,
    /// Hay varias: cada una dice de quién es.
    con_nombre: bool,
    /// Con lugar para los números adentro.
    ancha: bool,
    /// Su número, para el renglón de abajo.
    n: usize,
}

fn cuenta(s: &App, b: &EnBarra, cap: &PoolCap, ahora: i64, t: &Tema) -> El {
    let c = &t.c;
    let EnBarra { a, m, .. } = *b;
    let queda = m.cap.remaining();
    let vuelve = match b.repone && queda < 100 {
        true => (100.0 - queda as f32).min(m.refill as f32) / 100.0,
        false => 0.0,
    };
    let ritmo = m.cap.even(ahora).map(|p| s.como_se_ve(p) as f32 / 100.0);
    let alto = if b.ancha { 32.0 } else { 20.0 };
    let clave = clave_de_cuenta(a, cap);
    let barra = dibujo_de_barra(
        s.como_se_ve(queda) as f32 / 100.0,
        // Lo que vuelve se saca de lo gastado, o se suma a lo que queda.
        vuelve,
        s.ajustes.pref.usage_limits_show_used,
        ritmo,
        color_de_cuenta(a, t),
        t,
    );
    let e = el()
        .key(clave)
        .label(se_dice(s, a, m, ahora))
        .grow(1.0)
        .flex_basis(0.0)
        .min_w(0.0)
        .h(alto)
        .child(barra);
    let e = senala(e, a, cap);
    if !b.ancha {
        // La marca del ritmo no le pasa por encima al número: si está en el medio, se corre.
        let corrido = b.m.cap.even(ahora).map(|p| s.como_se_ve(p) - 50);
        let [izquierda, derecha] = match corrido {
            Some(0..=12) => [0.0, 18.0],
            Some(-12..0) => [18.0, 0.0],
            _ => [0.0, 0.0],
        };
        let centro = row().w_full().h_full().pl(izquierda).pr(derecha).center();
        return e.child(
            centro.child(
                text(b.n.to_string())
                    .font(letra(10.0, 10.0, 600.0))
                    .color(c.foreground.alpha(0.8)),
            ),
        );
    }
    let repone = m.cap.refill(ahora);
    let vales = vales(a, t);
    let pastilla = (repone.is_some() || vales.is_some()).then(|| {
        let con_los_dos = repone.is_some() && vales.is_some();
        row()
            .px(6.0)
            .py(2.0)
            .gap(6.0)
            .radius(4.0)
            .center_y()
            .shrink_by(0.0)
            .fill(c.background.alpha(0.85))
            .children(repone.map(|r| text(r).font(letra(11.0, 16.0, 400.0)).color(c.foreground)))
            .children(con_los_dos.then(|| {
                text("·")
                    .font(letra(11.0, 16.0, 400.0))
                    .color(c.muted_foreground)
            }))
            .children(vales)
    });
    let quien = b.con_nombre.then(|| {
        row()
            .gap(6.0)
            .center_y()
            .shrink()
            .min_w(0.0)
            .child(nombre_de(a, t))
            .child(
                text(format!("{}%", s.como_se_ve(queda)))
                    .font(xs(600.0))
                    .color(c.foreground)
                    .shrink_by(0.0),
            )
    });
    e.child(
        row()
            .w_full()
            .h_full()
            .px(8.0)
            .gap(6.0)
            .center_y()
            .children(quien)
            .child(spacer())
            .children(pastilla),
    )
}

/// Con la barra angosta, los números van abajo.
fn renglon_de_cuenta(s: &App, b: &EnBarra, cap: &PoolCap, ahora: i64, t: &Tema) -> El {
    let c = &t.c;
    let cuadro = row()
        .size(16.0, 16.0)
        .radius(4.0)
        .center()
        .shrink_by(0.0)
        .fill(color_de_cuenta(b.a, t).alpha(0.35))
        .child(
            text(b.n.to_string())
                .font(letra(10.0, 10.0, 600.0))
                .color(c.foreground.alpha(0.8)),
        );
    let e = row()
        .key(format!("{}-renglon", clave_de_cuenta(b.a, cap)))
        .label(se_dice(s, b.a, b.m, ahora))
        .w_full()
        .h(24.0)
        .px(6.0)
        .gap(6.0)
        .radius(6.0)
        .center_y()
        .hover_fill(c.accent)
        .child(cuadro)
        .child(nombre_de(b.a, t))
        .child(
            text(format!("{}%", s.como_se_ve(b.m.cap.remaining())))
                .font(xs(600.0))
                .color(c.foreground)
                .shrink_by(0.0),
        )
        .child(spacer())
        .children(b.m.cap.refill(ahora).map(|r| {
            text(r)
                .font(letra(11.0, 16.0, 400.0))
                .color(c.muted_foreground)
        }))
        .children(vales(b.a, t));
    senala(e, b.a, cap)
}

fn ritmo(p: Pace, clave: String, t: &Tema) -> El {
    let dibujo: &'static Icon = match p {
        Pace::Ahead => &i::SUBE,
        Pace::On => &i::PAREJO,
        Pace::Under => &i::BAJA,
    };
    el().key(clave)
        .size(14.0, 14.0)
        .shrink_by(0.0)
        .label(p.label())
        .help(p.label())
        .child(icon(dibujo, 14.0).color(t.c.muted_foreground))
}

fn tarjeta(s: &App, pool: &Pool, cap: &PoolCap, m: Medidas, t: &Tema) -> El {
    let c = &t.c;
    let ahora = s.uso.ahora;
    let varias = cap.members.len() > 1;
    let cual = format!("{}-{:?}-{}", pool.agent.id(), cap.kind, cap.id);
    let proxima = cap.next(ahora).filter(|_| varias).map(|r| {
        row()
            .gap(4.0)
            .child(
                text(format!("↻ +{}%", r.restores))
                    .font(xs(500.0))
                    .color(c.foreground),
            )
            .child(
                text(format!("in {}", limits::duration(r.at - ahora)))
                    .font(xs(400.0))
                    .color(c.muted_foreground),
            )
    });
    let izquierda = col()
        .gap(4.0)
        .shrink_by(0.0)
        .child(titulo(cap.label.as_str(), t))
        .child(
            row()
                .gap(8.0)
                .items_baseline()
                .child(
                    text(format!("{}%", s.como_se_ve(cap.remaining)))
                        .key(format!("uso-queda-{cual}"))
                        .font(letra(30.0, 36.0, 600.0))
                        .color(c.foreground),
                )
                .child(
                    row()
                        .gap(8.0)
                        .center_y()
                        .child(gris(s.queda_o_va(), t))
                        .children(cap.pace.map(|p| ritmo(p, format!("uso-ritmo-{cual}"), t))),
                ),
        )
        .children(proxima);
    let ancho = m.ancho - 34.0 - if m.medio { 200.0 } else { 0.0 };
    let ancha = ancho >= 672.0;
    let con_datos: Vec<EnBarra> = pool
        .accounts
        .iter()
        .zip(&cap.members)
        .enumerate()
        .filter_map(|(n, (a, m))| {
            Some(EnBarra {
                a,
                m: m.as_ref()?,
                repone: cap.resets.iter().any(|r: &Reset| r.account == n),
                con_nombre: varias,
                ancha,
                n: n + 1,
            })
        })
        .collect();
    let mut vistas = con_datos.iter().peekable();
    let barras = pool.accounts.iter().enumerate().map(|(n, a)| {
        if vistas.peek().is_some_and(|b| b.n == n + 1)
            && let Some(b) = vistas.next()
        {
            return cuenta(s, b, cap, ahora, t);
        }
        // Su lugar queda vacío, o dice que el gasto extra está en cero.
        let hueco = row()
            .grow(1.0)
            .flex_basis(0.0)
            .min_w(0.0)
            .h(if ancha { 32.0 } else { 20.0 });
        match cap.kind == Kind::Monthly && a.limits.zero_cap {
            false => hueco,
            true => hueco
                .px(8.0)
                .gap(6.0)
                .radius(6.0)
                .center_y()
                .border(1.0, c.border)
                .child(nombre_de(a, t))
                .child(text("$0 cap").font(xs(400.0)).color(c.muted_foreground)),
        }
    });
    let barra = col()
        .w(ancho)
        .gap(4.0)
        .shrink_by(0.0)
        .child(row().w_full().gap(4.0).children(barras.collect::<Vec<_>>()))
        .children((!ancha).then_some(()).into_iter().flat_map(|()| {
            let una = |b| renglon_de_cuenta(s, b, cap, ahora, t);
            con_datos.iter().map(una).collect::<Vec<_>>()
        }));
    let caja = match m.medio {
        true => row().gap(24.0).center_y().child(izquierda.w(176.0)),
        false => col().gap(12.0).child(izquierda),
    };
    caja.key(format!("uso-tope-{cual}"))
        .w_full()
        .padding(17.0)
        .radius(8.0)
        .border(1.0, c.border.alpha(c.border.a * 0.6))
        .child(barra)
}

fn enlace(l: &limits::Link, t: &Tema) -> El {
    let c = &t.c;
    let chico = |dice: String| {
        text(dice)
            .font(xs(400.0))
            .color(c.muted_foreground)
            .wrap()
            .w_full()
    };
    let url = l.url.clone();
    row()
        .key(format!("uso-enlace-{}", l.agent.id()))
        .w_full()
        .padding(17.0)
        .gap(12.0)
        .radius(12.0)
        .center_y()
        .border(1.0, c.border)
        .child(
            col()
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .gap(4.0)
                .child(titulo(l.label.as_str(), t))
                .child(chico(l.accounts.join(", ")))
                .children(l.message.clone().map(chico)),
        )
        .child(
            boton_texto(
                format!("uso-abrir-{}", l.agent.id()),
                "Manage usage",
                false,
                t,
                move |_, tx| {
                    let _ = tx.open_url(&url);
                },
            )
            .shrink_by(0.0),
        )
}

fn avisos(todos: Vec<String>, t: &Tema) -> Option<El> {
    let c = &t.c;
    (!todos.is_empty()).then(|| {
        row()
            .key("uso-avisos")
            .role("alert")
            .w_full()
            .px(14.0)
            .py(12.0)
            .gap(8.0)
            .radius(12.0)
            .fill(c.warning_surface)
            .border(1.0, c.warning.alpha(0.32))
            .child(
                icon(&i::ALERTA, 16.0)
                    .color(c.warning)
                    .mt(2.0)
                    .shrink_by(0.0),
            )
            .child(
                col()
                    .grow(1.0)
                    .shrink()
                    .min_w(0.0)
                    .gap(4.0)
                    .children(todos.into_iter().map(|dice| {
                        text(dice)
                            .font(sm(500.0))
                            .color(c.foreground)
                            .wrap()
                            .w_full()
                    })),
            )
    })
}

/// Los límites de los agentes a la vista.
fn grupos(s: &App) -> Vec<Pool> {
    let mut cuentas = s.con_lugares(limits::accounts);
    cuentas.retain(|a| s.uso.ve(a.agent));
    limits::pools(cuentas, s.uso.ahora)
}

fn limites(s: &App, m: Medidas, t: &Tema) -> Vec<El> {
    let sin_config = |id: &str| s.comp.config(id).is_none() && s.falla_de_uso(id).is_none();
    if s.equipos_de_uso().any(|e| sin_config(&e.0)) && s.con_lugares(|l| l.is_empty()) {
        let barra = |_| hueco(m.ancho, 104.0, 8.0, t);
        return vec![col().gap(12.0).children((0..2).map(barra))];
    }
    let grupos = grupos(s);
    let (notas, mut enlaces) = s.con_lugares(|l| (limits::notices(l), limits::links(l)));
    enlaces.retain(|l| s.uso.ve(l.agent) && !grupos.iter().any(|p| p.agent == l.agent));
    if grupos.is_empty() && notas.is_empty() && enlaces.is_empty() {
        return vec![gris(
            "No provider on the selected environments reports subscription limits.",
            t,
        )];
    }
    let canje = |a: &Account| {
        let dice = match s.uso.canjeando.contains(&a.key) {
            true => "Using reset credit…",
            false => s.uso.canjes.get(&a.key)?,
        };
        let dice = dice.to_owned();
        Some(
            row()
                .key(format!("uso-canje-{}", a.key))
                .role("status")
                .gap(6.0)
                .center_y()
                .child(nombre_de(a, t))
                .child(text(dice).font(xs(400.0)).color(t.c.muted_foreground)),
        )
    };
    let seccion = |p: &Pool| {
        col()
            .key(format!("uso-limites-{}", p.agent.id()))
            .w_full()
            .gap(12.0)
            .child(
                row()
                    .gap(8.0)
                    .center_y()
                    .child(
                        row()
                            .size(20.0, 20.0)
                            .center()
                            .child(marca(p.agent, 16.0, t))
                            .opacity(if p.agent == Agent::Claude { 1.0 } else { 0.8 }),
                    )
                    .child(titulo(limits::name_of(p.agent), t)),
            )
            .children(p.caps.iter().map(|cap| tarjeta(s, p, cap, m, t)))
            .children(p.accounts.iter().filter_map(canje))
    };
    vec![
        col()
            .w_full()
            .gap(32.0)
            .children(grupos.iter().map(seccion))
            .children(enlaces.iter().map(|l| enlace(l, t)))
            .children(avisos(notas, t)),
    ]
}

/// El correo tapado: letras que no son las suyas.
fn tapado(correo: &str) -> String {
    let tapa = |l: char| if "@.-_".contains(l) { l } else { '•' };
    correo.chars().map(tapa).collect()
}

/// Lo que se sabe de la cuenta señalada.
fn detalle(s: &App, t: &Tema) -> Option<El> {
    let c = &t.c;
    let d = s.uso.detalle.as_ref()?;
    let ahora = s.uso.ahora;
    let grupos = grupos(s);
    let hallada = grupos.iter().find_map(|p| {
        let cap = p
            .caps
            .iter()
            .find(|cap| (cap.kind, &cap.id) == (d.tope.0, &d.tope.1))?;
        let n = p.accounts.iter().position(|a| a.key == d.cuenta)?;
        Some((p, cap, n))
    });
    let (pool, cap, n) = hallada?;
    let (a, m) = (&pool.accounts[n], cap.members[n].as_ref()?);
    let fila = |que: &'static str, dice: String| {
        row()
            .w_full()
            .gap(12.0)
            .child(
                text(que)
                    .font(xs(400.0))
                    .color(c.muted_foreground)
                    .w(72.0)
                    .shrink_by(0.0),
            )
            .child(
                text(dice)
                    .font(xs(400.0))
                    .color(c.foreground)
                    .wrap()
                    .grow(1.0)
                    .shrink()
                    .min_w(0.0),
            )
    };
    let bloque = || {
        col()
            .w_full()
            .gap(4.0)
            .pt(10.0)
            .border_sides([1.0, 0.0, 0.0, 0.0], c.border.alpha(c.border.a * 0.6))
    };
    let correo = a.email.as_deref().map(|correo| {
        let a_la_vista = d.correo_a_la_vista;
        let (dice, ayuda) = match a_la_vista {
            true => (correo.to_owned(), "Click to hide email"),
            false => (tapado(correo), "Click to reveal email"),
        };
        el().key("uso-correo")
            .role("button")
            .label("Toggle account email visibility")
            .help(ayuda)
            .cursor(Cursor::Pointer)
            .on_press(|s: &mut App, _: &mut Tx| {
                if let Some(d) = &mut s.uso.detalle {
                    d.correo_a_la_vista = !d.correo_a_la_vista;
                }
            })
            .child(
                text(dice)
                    .font(letra(11.0, 16.0, 400.0).mono())
                    .color(c.muted_foreground),
            )
    });
    let dibujo = match (&a.redeem, &a.email) {
        (None, Some(correo)) => redondel(correo),
        _ => marca(a.agent, 16.0, t),
    };
    let donde = match (a.places.is_empty(), &a.via) {
        (false, _) => Some(fila("Signed in", a.places.join(", "))),
        (true, Some(via)) => Some(fila("Via", via.clone())),
        _ => None,
    };
    let quien = a
        .plan
        .clone()
        .map(|p| fila("Plan", p))
        .into_iter()
        .chain(donde);
    let quien: Vec<El> = quien.collect();
    let vuelve = cap.resets.iter().find(|r| r.account == n);
    let vuelve = vuelve.filter(|r| r.restores > 0);
    let usado = s.ajustes.pref.usage_limits_show_used;
    let datos = bloque()
        .child(fila(
            if usado { "Used" } else { "Left" },
            format!("{}%", s.como_se_ve(m.cap.remaining())),
        ))
        .children(m.cap.resets_at.map(|cuando| {
            let mut dice = usage::upcoming(cuando, ahora, s.doce());
            if let Some(falta) = m.cap.resets_in(ahora) {
                dice += &format!(" · {falta}");
            }
            fila("Resets", dice)
        }))
        .children(m.cap.even(ahora).map(|p| {
            fila(
                "Even pace",
                format!("{}% {} by now", s.como_se_ve(p), s.queda_o_va()),
            )
        }))
        .children(vuelve.map(|r| fila("Restores", format!("+{}% of pool", r.restores))));
    let canjes = a.choices(ahora);
    let ocupado = s.uso.canjeando.contains(&a.key);
    let canjes = (!canjes.is_empty()).then(|| {
        bloque()
            .gap(6.0)
            .children(canjes.into_iter().enumerate().map(|(n, canje)| {
                let puede = s.puede_canjear(&canje.redeem.environment) && !ocupado;
                let dice: &'static str = match (ocupado, canje.action) {
                    (true, _) => "Using…",
                    (_, action) => action,
                };
                let hay = canje.available > 0;
                let resumen = text(canje.summary.clone())
                    .font(xs(400.0))
                    .color(c.muted_foreground)
                    .wrap()
                    .shrink()
                    .min_w(0.0);
                let cuenta = a.key.clone();
                let b = boton_texto(format!("uso-canjear-{n}"), dice, false, t, move |s, _| {
                    if puede {
                        s.soltar_detalle();
                        s.uso.canje = Some((cuenta.clone(), canje.clone()));
                    }
                });
                row()
                    .w_full()
                    .gap(12.0)
                    .center_y()
                    .child(resumen)
                    .child(spacer())
                    .children(hay.then(|| {
                        let b = b.h(24.0).px(8.0).shrink_by(0.0);
                        if puede {
                            b
                        } else {
                            b.disabled(true).opacity(0.5)
                        }
                    }))
            }))
    });
    Some(
        col()
            .key("uso-detalle")
            .role("dialog")
            .label(a.title().to_owned())
            // 288 de lectura, 16 de cada lado y el borde.
            .w(322.0)
            .padding(17.0)
            .gap(10.0)
            .radius(8.0)
            .fill(c.card)
            .border(1.0, c.border)
            .box_shadow(sombra_de_menu(t))
            .on_hover_change(|s: &mut App, si: bool, _: &mut Tx| s.sobre_globo(si))
            // Para que un clic adentro no llegue a la ventana.
            .on_press(|_: &mut App, _: &mut Tx| {})
            .child(
                col()
                    .w_full()
                    .gap(2.0)
                    .child(
                        row()
                            .w_full()
                            .gap(8.0)
                            .center_y()
                            .child(row().size(20.0, 20.0).center().child(dibujo))
                            .child(titulo(a.title(), t).truncate().shrink().min_w(0.0)),
                    )
                    .children(correo),
            )
            .children((!quien.is_empty()).then(|| bloque().children(quien)))
            .child(datos)
            .children(canjes)
            .anchored(clave_de_cuenta(a, cap), Side::Top, Align::Center, 6.0),
    )
}

/// Antes de leer un agente por primera vez, se pregunta. `UsageAccessQuestion`.
fn permisos(s: &App, m: Medidas, t: &Tema) -> Option<El> {
    let c = &t.c;
    let todos = s.permisos_de_uso();
    if todos.is_empty() {
        return None;
    }
    let ocupado = s.uso.guardando > 0;
    let negado = |id: &str, ask: &usage::Ask| s.uso.negados.contains(&clave_de_permiso(id, ask));
    let ninguno = todos.iter().all(|(id, ask)| negado(id, ask));
    let una = |n: usize, id: &std::sync::Arc<str>, ask: &usage::Ask| {
        let si = !negado(id, ask);
        let config = s.comp.config(id);
        let nombre = config.and_then(|c| Some(c.provider(&ask.instance)?.name.clone()));
        let nombre = nombre.unwrap_or_else(|| ask.instance.clone());
        let clave = clave_de_permiso(id, ask);
        let perilla = el().size(14.0, 14.0).radius(7.0).fill(c.background);
        let caja = row()
            .size(30.0, 18.0)
            .px(2.0)
            .radius(9.0)
            .center_y()
            .shrink_by(0.0)
            .fill(if si { c.primary } else { c.input });
        let caja = match si {
            true => caja.child(spacer()).child(perilla),
            false => caja.child(perilla),
        };
        let agente = Agent::of_driver(&ask.driver);
        row()
            .key(format!("uso-permiso-{clave}"))
            .role("switch")
            .label(nombre.clone())
            .checked(si)
            .w_full()
            .px(15.0)
            .py(13.0)
            .gap(12.0)
            .center_y()
            .cursor(Cursor::Pointer)
            .border_sides([if n == 0 { 0.0 } else { 1.0 }, 0.0, 0.0, 0.0], c.border)
            .on_press(move |s: &mut App, _: &mut Tx| {
                if s.uso.guardando == 0 && !s.uso.negados.remove(&clave) {
                    s.uso.negados.insert(clave.clone());
                }
            })
            .children(agente.map(|a| marca(a, 20.0, t)))
            .child(
                col()
                    .grow(1.0)
                    .shrink()
                    .min_w(0.0)
                    .gap(2.0)
                    .child(titulo(nombre, t))
                    .child(
                        text(usage::reads(&ask.driver))
                            .font(xs(400.0))
                            .color(c.muted_foreground),
                    ),
            )
            .child(caja)
    };
    let mut equipos: Vec<_> = todos.iter().map(|(id, _)| id.clone()).collect();
    equipos.dedup();
    let varios = equipos.len() > 1;
    let grupo = |id: &std::sync::Arc<str>| {
        let suyos = todos.iter().filter(|x| x.0 == *id).enumerate();
        let nombre = s.servidores.iter().find(|x| x.0 == *id);
        col()
            .w_full()
            .gap(8.0)
            .children(nombre.filter(|_| varios).map(|x| {
                text(x.1.clone())
                    .font(xs(500.0))
                    .color(c.muted_foreground)
                    .pl(4.0)
            }))
            .child(
                col()
                    .w_full()
                    .radius(12.0)
                    .fill(c.card)
                    .border(1.0, c.border)
                    .children(suyos.map(|(n, (id, ask))| una(n, id, ask))),
            )
    };
    let boton = |clave, dice, si: bool, vale: bool| {
        let b = boton_texto(clave, dice, si, t, move |s: &mut App, _| {
            s.responder_permisos(si);
        });
        match vale {
            true => b.h(32.0).px(12.0),
            false => b.h(32.0).px(12.0).disabled(true).opacity(0.5),
        }
    };
    Some(
        row().w_full().justify_center().child(
            col()
                .key("uso-permisos")
                .w(384.0f32.min(m.ancho))
                .min_h(544.0f32.min(s.alto.get() * 0.7))
                .gap(20.0)
                .justify_center()
                .child(
                    col()
                        .gap(4.0)
                        .child(
                            text("Show agent usage?")
                                .role("heading")
                                .font(letra(20.0, 27.5, 600.0))
                                .color(c.foreground),
                        )
                        .child(
                            gris(
                                "T3 Code reads these from each agent, system-wide. Pick which \
                                 agents to allow.",
                                t,
                            )
                            .wrap()
                            .w_full(),
                        ),
                )
                .children(equipos.iter().map(grupo))
                .children(s.uso.falla.as_ref().map(|por| {
                    text(format!("Could not save usage access. {por}"))
                        .key("uso-permiso-falla")
                        .font(sm(400.0))
                        .color(c.error_foreground)
                        .wrap()
                        .w_full()
                }))
                .child(
                    row()
                        .w_full()
                        .gap(8.0)
                        .child(spacer())
                        .child(boton("uso-negar", "Don't allow", false, !ocupado))
                        .child(boton("uso-permitir", "Allow", true, !ocupado && !ninguno)),
                ),
        ),
    )
}

fn contenido(s: &App, m: Medidas, t: &Tema) -> Vec<El> {
    if let Some(pregunta) = permisos(s, m, t) {
        return vec![pregunta];
    }
    let limite = s.uso.metrica == Metrica::Limites;
    if s.equipos_de_uso().next().is_none() {
        let que = if limite { "limits" } else { "usage" };
        let como = if s.servidores.is_empty() {
            "Connect"
        } else {
            "Select"
        };
        return vec![gris(format!("{como} an environment to see {que}."), t)];
    }
    match limite {
        true => limites(s, m, t),
        false => consumo(s, m, t),
    }
}

/// La ventana de Usage y lo que se abre encima.
pub fn flotante(s: &App) -> Vec<El> {
    if !s.uso.abierto {
        return Vec::new();
    }
    let t = s.tema();
    let c = &t.c;
    let m = Medidas::de(s);
    let cual = match s.uso.metrica {
        Metrica::Limites => "uso-rollo-limites",
        _ => "uso-rollo",
    };
    let redondo = if m.chico { 16.0 } else { 0.0 };
    let hoja = col()
        .key("uso-ventana")
        .role("dialog")
        .label("Usage")
        .size(m.hoja[0], m.hoja[1])
        .radius(redondo)
        .clip_rounded(redondo)
        .fill(c.background)
        .border(if m.chico { 1.0 } else { 0.0 }, c.border)
        // Un clic en la ventana no es un clic afuera, pero suelta la cuenta señalada.
        .on_press(|s: &mut App, _: &mut Tx| s.soltar_detalle())
        .child(encabezado(s, m, t))
        .child(
            col()
                .key(cual)
                .w_full()
                .grow(1.0)
                .shrink()
                .min_h(0.0)
                .scroll(ScrollSpec::default())
                .child(
                    row().w_full().justify_center().child(
                        col()
                            .w(m.ancho + 48.0)
                            .px(24.0)
                            .pt(24.0)
                            .pb(48.0)
                            .gap(24.0)
                            .children(contenido(s, m, t)),
                    ),
                ),
        );
    let fondo = tapa("uso-fondo")
        .center()
        .fill(velo(t))
        .backdrop_blur(4.0)
        .on_press(|s: &mut App, tx: &mut Tx| s.abrir_uso(false, tx))
        // La sombra va por fuera: lo que recorta la hoja también la recortaría.
        .child(
            el().radius(redondo)
                .shadow(25.0, 50.0, Color::BLACK.alpha(0.4))
                .child(hoja),
        )
        .children(detalle(s, t))
        .on_escape(|s: &mut App, tx: &mut Tx| s.escape_en_uso(tx))
        .modal_trap();
    let mut todo = vec![fondo];
    todo.extend(menu(s, t));
    todo.extend(s.uso.canje.as_ref().map(|(_, canje)| {
        confirmacion(
            [
                "uso-canje-velo",
                "uso-canje-hoja",
                "uso-canje-no",
                "uso-canje-si",
            ],
            "Use a reset credit?".into(),
            canje.warning.clone(),
            |s, si, _| s.responder_canje(si),
            t,
        )
    }));
    todo
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn el_eje_va_en_numeros_redondos() {
        assert_eq!(escala(13.2, 0.01), (15.0, vec![0.0, 5.0, 10.0, 15.0]));
        assert_eq!(escala(0.0, 0.01), (0.0, vec![0.0]));
        assert_eq!(escala(3.0, 1.0).1, [0.0, 1.0, 2.0, 3.0]);
    }

    #[test]
    fn el_puntero_senala_el_periodo_mas_cercano() {
        let en = |x: f32, n| senalado(Some([x, 0.0, 100.0, 10.0]), n);
        assert_eq!(
            [en(0.0, 5), en(37.0, 5), en(38.0, 5)],
            [Some(0), Some(1), Some(2)]
        );
        assert_eq!(
            (en(200.0, 5), en(1.0, 0), senalado(None, 5)),
            (Some(4), None, None)
        );
    }

    #[test]
    fn el_correo_no_se_lee_hasta_que_se_pide() {
        assert_eq!(tapado("ana@example.com"), "•••@•••••••.•••");
        assert_eq!([iniciales("ana@example.com"), iniciales("")], ["AE", "?"]);
    }
}
