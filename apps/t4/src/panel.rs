//! El panel de la derecha: qué pestañas tiene cada hilo, su ancho y sus atajos.
//!
//! No sabe nada de lo que muestra cada pestaña. Para sumar otra clase (los cambios, una terminal)
//! alcanza con un caso más en [`Contenido`] y sus ramas en [`App::cara`], [`App::cuerpo`] y
//! [`App::cerrar_contenido`].
//!
//! Medidas y atajos de `RightPanelTabs.tsx`, `usePreviewPanelInlineSize.ts` y
//! `packages/shared/src/keybindings.ts` de T3 Code (MIT).

use std::collections::HashMap;

use rune::{
    Align, Cursor, Cx, El, Icon, Key, KeyEvent, PhysicalKeyCode, ScrollSpec, Side, Tx, col, el,
    icon, row, spacer, text,
};
use t3_state::sidebar::ThreadKey;

use crate::app::App;
use crate::barra::{boton_con, boton_de_arriba};
use crate::iconos as i;
use crate::navegador;
use crate::tema::{Tema, chico, sm};

pub const ANCHO: f32 = 540.0;
const MINIMO: f32 = 360.0;
/// Lo que se le deja siempre al chat, si entra.
const CHAT: f32 = 360.0;
/// Con menos que esto el chat y la terminal no se pueden usar.
const CHAT_ANGOSTO: f32 = 300.0;

/// Lo que puede haber en una pestaña del panel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Contenido {
    /// Una pestaña del navegador, por su número en [`navegador::Navegador`].
    Navegador(u64),
    /// Las ramas del proyecto.
    Ramas,
    /// Lo que cambió en la carpeta del hilo.
    Cambios,
    /// El árbol de archivos, solo.
    Archivos,
    /// Un archivo, por su número en [`crate::carpeta::Carpeta`].
    Archivo(u64),
}

impl Contenido {
    fn numero(self) -> u64 {
        match self {
            Self::Navegador(n) => n,
            Self::Ramas => u64::MAX,
            Self::Cambios => u64::MAX - 1,
            Self::Archivos => u64::MAX - 2,
            Self::Archivo(n) => (1 << 62) + n,
        }
    }
}

/// Cómo se ve una pestaña en la tira.
pub struct Cara {
    pub titulo: String,
    pub dibujo: &'static Icon,
    pub cargando: bool,
    /// El dibujo trae sus colores.
    pub con_color: bool,
    /// Lo próximo que se mire va en su lugar: se escribe inclinada.
    pub de_paso: bool,
}

impl Cara {
    pub fn nueva(titulo: impl Into<String>, dibujo: &'static Icon) -> Self {
        Self {
            titulo: titulo.into(),
            dibujo,
            cargando: false,
            con_color: false,
            de_paso: false,
        }
    }
}

/// El panel de un hilo.
#[derive(Default)]
pub struct DelHilo {
    pub abierto: bool,
    pub pestanas: Vec<Contenido>,
    pub activa: Option<Contenido>,
}

impl DelHilo {
    pub fn agregar(&mut self, c: Contenido, activar: bool) {
        if !self.pestanas.contains(&c) {
            self.pestanas.push(c);
        }
        if activar || self.activa.is_none() {
            self.activa = Some(c);
        }
    }

    /// La muestra en el lugar de `en`; si no está, al final.
    pub fn poner(&mut self, c: Contenido, en: Option<Contenido>) {
        let lugar = en.and_then(|en| self.pestanas.iter().position(|p| *p == en));
        match lugar.filter(|_| !self.pestanas.contains(&c)) {
            Some(n) => {
                self.pestanas[n] = c;
                self.activa = Some(c);
            }
            None => self.agregar(c, true),
        }
    }

    /// La saca. Si era la que se veía, pasa a `sigue` o a la vecina.
    pub fn quitar(&mut self, c: Contenido, sigue: Option<Contenido>) {
        let Some(n) = self.pestanas.iter().position(|p| *p == c) else {
            return;
        };
        self.pestanas.remove(n);
        if self.activa == Some(c) {
            self.activa = sigue.filter(|s| self.pestanas.contains(s)).or_else(|| {
                self.pestanas
                    .get(n.min(self.pestanas.len().max(1) - 1))
                    .copied()
            });
        }
    }
}

pub struct Panel {
    /// El que se eligió. El que se dibuja depende además de la ventana.
    pub ancho: f32,
    pub entero: bool,
    pub menu: bool,
    pub hilos: HashMap<ThreadKey, DelHilo>,
}

impl Panel {
    pub fn nuevo(ancho: Option<f32>) -> Self {
        Self {
            ancho: ancho.filter(|a| a.is_finite()).unwrap_or(ANCHO).max(MINIMO),
            entero: false,
            menu: false,
            hilos: HashMap::new(),
        }
    }

    /// El ancho que entra en una ventana, con `resto` para el chat y el panel.
    pub fn ancho_en(&self, ventana: f32, resto: f32) -> f32 {
        self.ancho.clamp(MINIMO, tope(ventana, resto))
    }
}

/// Al lado del panel queda lugar para usar el chat. Si no, el panel va en su lugar.
fn entra_al_lado(resto: f32) -> bool {
    resto >= MINIMO + CHAT_ANGOSTO
}

fn tope(ventana: f32, resto: f32) -> f32 {
    (ventana * 0.7).min(resto - CHAT).max(MINIMO)
}

impl App {
    pub fn del_hilo(&self) -> Option<&DelHilo> {
        self.panel.hilos.get(self.activo.as_ref()?)
    }

    pub fn del_hilo_mut(&mut self) -> Option<&mut DelHilo> {
        Some(self.panel.hilos.entry(self.activo.clone()?).or_default())
    }

    pub fn panel_abierto(&self) -> bool {
        self.del_hilo().is_some_and(|h| h.abierto)
    }

    /// El panel ocupa también el lugar del chat: porque se pidió, o porque los dos no entran.
    pub fn panel_entero(&self) -> bool {
        self.panel.entero || !self.panel_al_lado()
    }

    /// El panel está en el lugar del chat, que no se dibuja.
    pub fn chat_tapado(&self) -> bool {
        self.panel_abierto() && self.panel_entero()
    }

    /// Deja ver el chat: achica el panel, o lo cierra si los dos no entran.
    pub fn descubrir_chat(&mut self) {
        self.panel.entero = false;
        if self.panel_entero()
            && let Some(h) = self.del_hilo_mut()
        {
            h.abierto = false;
        }
    }

    fn panel_al_lado(&self) -> bool {
        entra_al_lado(self.ancho.get() - self.ancho_barra())
    }

    pub fn ancho_del_panel(&self) -> f32 {
        let ventana = self.ancho.get();
        let barra = self.ancho_barra();
        match self.panel_entero() {
            true => ventana - barra,
            // Sin la raya que lo separa del chat.
            false => self.panel.ancho_en(ventana, ventana - barra) - 1.0,
        }
    }

    /// Lo que se está viendo en el panel, si está abierto.
    pub fn a_la_vista(&self) -> Option<Contenido> {
        self.del_hilo().filter(|h| h.abierto)?.activa
    }

    pub fn abrir_panel(&mut self, si: bool, tx: &mut Tx) {
        self.panel.menu = false;
        if let Some(h) = self.del_hilo_mut() {
            h.abierto = si;
        }
        if !si {
            self.panel.entero = false;
            tx.focus(crate::barra::LISTA, false);
        }
        tx.request_poll();
    }

    pub fn elegir(&mut self, c: Contenido, tx: &mut Tx) {
        if let Some(h) = self.del_hilo_mut() {
            h.abierto = true;
            h.activa = Some(c);
        }
        match c {
            Contenido::Navegador(id) => self.enfocar_navegador(id, tx),
            Contenido::Archivos if self.angosta() => {}
            Contenido::Archivos => tx.focus_when_shown(crate::carpeta::BUSCAR, true),
            Contenido::Ramas | Contenido::Cambios | Contenido::Archivo(_) => {
                tx.focus(crate::barra::LISTA, false);
            }
        }
        tx.request_poll();
    }

    pub fn cerrar_pestana(&mut self, c: Contenido, tx: &mut Tx) {
        let sigue = self.cerrar_contenido(c);
        if let Some(h) = self.del_hilo_mut() {
            h.quitar(c, sigue);
        }
        if let Contenido::Archivo(id) = c {
            self.cerrar_archivo(id);
        }
        tx.request_poll();
    }

    /// Avisa a quien la muestra que se cerró. Devuelve la que conviene mostrar después.
    fn cerrar_contenido(&mut self, c: Contenido) -> Option<Contenido> {
        match c {
            Contenido::Navegador(id) => self.cerrar_navegador(id).map(Contenido::Navegador),
            _ => None,
        }
    }

    fn cara(&self, c: Contenido) -> Cara {
        match c {
            Contenido::Navegador(id) => self.cara_navegador(id),
            Contenido::Ramas => Cara::nueva("Branches", &i::RAMA),
            Contenido::Cambios => Cara::nueva("Diff", &i::CAMBIOS),
            Contenido::Archivos => Cara::nueva("Files", &i::ARCHIVOS),
            Contenido::Archivo(id) => match self.carpeta.abierto(id) {
                Some(a) => Cara {
                    con_color: true,
                    de_paso: a.previa,
                    ..Cara::nueva(
                        a.nombre(),
                        rune_theme_opencode::file_icons::file(a.nombre()),
                    )
                },
                None => Cara::nueva("File", &i::ARCHIVOS),
            },
        }
    }

    fn cuerpo(&self, c: Contenido) -> El {
        match c {
            Contenido::Navegador(id) => navegador::vista(self, id),
            Contenido::Ramas => crate::ramas_ver::vista(self),
            Contenido::Cambios => crate::cambios_ver::vista(self),
            Contenido::Archivos => crate::carpeta_ver::arbol(self),
            Contenido::Archivo(id) => crate::carpeta_ver::archivo(self, id),
        }
    }

    pub fn nueva_del_navegador(&mut self, tx: &mut Tx) {
        self.panel.menu = false;
        if let Some(id) = self.crear_navegador() {
            if let Some(h) = self.del_hilo_mut() {
                h.abierto = true;
                h.agregar(Contenido::Navegador(id), true);
            }
            tx.focus(navegador::DIRECCION, true);
            tx.request_poll();
        }
    }

    /// Cmd+Mayús+J: muestra el navegador del hilo, o lo esconde si ya se ve.
    fn alternar_navegador(&mut self, tx: &mut Tx) {
        if let Some(Contenido::Navegador(_)) = self.a_la_vista() {
            return self.abrir_panel(false, tx);
        }
        let ultima = self.del_hilo().and_then(|h| {
            h.pestanas
                .iter()
                .rev()
                .find(|c| matches!(c, Contenido::Navegador(_)))
                .copied()
        });
        match ultima {
            Some(c) => self.elegir(c, tx),
            None => self.nueva_del_navegador(tx),
        }
    }
}

/// Los atajos del panel. Van antes que los de la app: Cmd+B es la barra y Cmd+Opción+B, el panel.
pub fn atajo(s: &mut App, ev: &KeyEvent, tx: &mut Tx) -> bool {
    let Key::Command(letra) = ev.key else {
        return false;
    };
    // Con Opción la letra puede venir cambiada: vale la tecla.
    let letra = match tx.physical_key() {
        Some(PhysicalKeyCode::KeyB) if ev.mods.alt => 'b',
        Some(PhysicalKeyCode::KeyE) if ev.mods.alt => 'e',
        Some(PhysicalKeyCode::KeyG) if ev.mods.alt => 'g',
        _ => letra,
    };
    if s.activo.is_none() {
        return false;
    }
    let abierto = s.panel_abierto();
    match (letra, ev.mods.alt, ev.mods.shift) {
        ('b', true, false) => s.abrir_panel(!abierto, tx),
        ('e', true, false) if abierto && s.panel_al_lado() => s.panel.entero = !s.panel.entero,
        ('j', false, true) => s.alternar_navegador(tx),
        // T3 no tiene esta pestaña; el atajo es de T4.
        ('g', true, false) => s.alternar_ramas(tx),
        ('d', false, false) => s.alternar_cambios(tx),
        ('t', false, false) if abierto => s.nueva_del_navegador(tx),
        ('w', false, false) if abierto => match s.a_la_vista() {
            Some(c) => s.cerrar_pestana(c, tx),
            None => s.abrir_panel(false, tx),
        },
        _ => return false,
    }
    true
}

/// El botón del encabezado del chat.
pub fn boton_panel(s: &App, t: &Tema) -> El {
    let abierto = s.panel_abierto();
    boton_de_arriba("panel", &i::PANEL, "Toggle right panel", t)
        .help("Toggle right panel (⌥⌘B)")
        .expanded(abierto)
        .fill(if abierto {
            t.c.accent
        } else {
            t.c.accent.alpha(0.0)
        })
        .on_press(move |s: &mut App, tx: &mut Tx| s.abrir_panel(!abierto, tx))
}

fn lengueta(s: &App, c: Contenido, activa: bool) -> El {
    let t = s.tema();
    let cara = s.cara(c);
    let n = c.numero();
    let color = if activa {
        t.c.foreground
    } else {
        t.c.muted_foreground
    };
    let dibujo = icon(cara.dibujo, 12.0);
    let dibujo = match cara.con_color {
        true => dibujo,
        false => dibujo.color(color),
    };
    let letra = crate::tema::xs(400.0);
    let letra = if cara.de_paso { letra.italic() } else { letra };
    // Al pasar por encima, la cruz ocupa el lugar del ícono.
    let cruz = el()
        .key(format!("cerrar-pestana-{n}"))
        .role("button")
        .label(format!("Close {}", cara.titulo))
        .pin(Some(-2.0), Some(-2.0), None, None)
        .size(16.0, 16.0)
        .radius(4.0)
        .center()
        .fill(t.c.background)
        .group_opacity(0.0, 1.0)
        .on_press(move |s: &mut App, tx: &mut Tx| s.cerrar_pestana(c, tx))
        .child(icon(&i::CERRAR, 12.0).color(t.c.muted_foreground));
    row()
        .key(format!("pestana-{n}"))
        .role("tab")
        .label(cara.titulo.clone())
        .help(cara.titulo.clone())
        .a11y_selected(activa)
        .h(24.0)
        .max_w(144.0)
        .shrink()
        .min_w(40.0)
        .pl(6.0)
        .pr(8.0)
        .gap(6.0)
        .radius(6.0)
        .center_y()
        .cursor(Cursor::Pointer)
        .hover_group()
        .fill(if activa {
            t.c.accent
        } else {
            t.c.accent.alpha(0.0)
        })
        .hover_fill(t.c.accent)
        .on_press(move |s: &mut App, tx: &mut Tx| s.elegir(c, tx))
        .on_middle_press(move |s: &mut App, tx: &mut Tx| s.cerrar_pestana(c, tx))
        .on_double_press(move |s: &mut App| {
            if let Contenido::Archivo(id) = c {
                s.fijar_archivo(id);
            }
        })
        .child(
            el().size(12.0, 12.0)
                .child(if cara.cargando {
                    navegador::girando(12.0, color)
                } else {
                    dibujo
                })
                .child(cruz),
        )
        .child(
            text(cara.titulo)
                .font(letra)
                .pb(1.0)
                .color(color)
                .truncate()
                .shrink()
                .min_w(0.0),
        )
}

fn tira(s: &App, h: &DelHilo, luces: f32) -> El {
    let t = s.tema();
    let (entero, angosta) = (s.panel_entero(), s.angosta());
    let mas = icon(&i::MAS, 16.0).color(t.c.muted_foreground);
    row()
        .key("tira-panel")
        .role("tablist")
        .label("Right panel tabs")
        .w_full()
        .h(52.0)
        .pl(8.0 + if entero && s.barra.oculta { luces } else { 0.0 })
        .pr(12.0)
        .gap(2.0)
        .center_y()
        .window_drag()
        .children(angosta.then(|| {
            boton_de_arriba("volver-al-chat", &i::ATRAS, "Back", t)
                .on_press(|s: &mut App, tx: &mut Tx| s.atras(tx))
        }))
        .children(
            h.pestanas
                .iter()
                .map(|c| lengueta(s, *c, h.activa == Some(*c))),
        )
        .child(
            boton_con("nueva-pestana", mas, "Add panel surface", t)
                .size(24.0, 24.0)
                .radius(6.0)
                .expanded(s.panel.menu)
                .on_press(|s: &mut App, _: &mut Tx| s.panel.menu = !s.panel.menu),
        )
        .child(spacer())
        .children(crate::sesiones::boton(s, t))
        // Sin lugar para los dos no hay qué achicar.
        .children(s.panel_al_lado().then(|| {
            boton_de_arriba(
                "panel-entero",
                if entero { &i::ACHICAR } else { &i::AGRANDAR },
                if entero {
                    "Restore panel"
                } else {
                    "Maximize panel"
                },
                t,
            )
            .on_press(|s: &mut App, _: &mut Tx| s.panel.entero = !s.panel.entero)
        }))
        .children(match angosta {
            true => None,
            false => crate::terminales_ver::boton_terminal(s, t),
        })
        .children((!angosta).then(|| boton_panel(s, t)))
}

/// Lo que se puede abrir cuando el panel está vacío.
fn lanzador(t: &Tema) -> El {
    col().key("lanzador").grow(1.0).w_full().center().child(
        col()
            .w(320.0)
            .gap(8.0)
            .child(
                text("Open a surface")
                    .font(sm(500.0))
                    .color(t.c.muted_foreground)
                    .px(8.0),
            )
            .child(opcion(
                "abrir-navegador",
                &i::MUNDO,
                ("Browser", "⇧⌘J"),
                App::nueva_del_navegador,
                t,
            ))
            .child(opcion(
                "abrir-archivos",
                &i::ARCHIVOS,
                ARCHIVOS,
                App::abrir_archivos,
                t,
            ))
            .child(opcion(
                "abrir-cambios",
                &i::CAMBIOS,
                CAMBIOS,
                App::abrir_cambios,
                t,
            ))
            .child(opcion("abrir-ramas", &i::RAMA, RAMAS, App::abrir_ramas, t)),
    )
}

/// El nombre y el atajo.
const RAMAS: (&str, &str) = ("Branches", "⌥⌘G");
const CAMBIOS: (&str, &str) = ("Diff", "⌘D");
const ARCHIVOS: (&str, &str) = ("Files", "");

fn opcion(
    id: &'static str,
    dibujo: &'static Icon,
    (dice, atajo): (&'static str, &'static str),
    abrir: fn(&mut App, &mut Tx),
    t: &Tema,
) -> El {
    row()
        .key(id)
        .role("button")
        .label(dice)
        .w_full()
        .h(32.0)
        .px(8.0)
        .gap(8.0)
        .radius(6.0)
        .center_y()
        .cursor(Cursor::Pointer)
        .hover_fill(t.c.accent)
        .on_press(move |s: &mut App, tx: &mut Tx| abrir(s, tx))
        .child(icon(dibujo, 16.0).color(t.c.muted_foreground))
        .child(text(dice).font(sm(400.0)).color(t.c.foreground))
        .child(spacer())
        .children(crate::TECLAS.then(|| chico(atajo, 400.0).color(t.c.muted_foreground)))
}

/// La caja de un menú que flota, con lo que va adentro.
pub fn caja_menu(clave: &'static str, ancho: f32, t: &Tema) -> El {
    col()
        .key(clave)
        .role("menu")
        .w(ancho)
        .padding(4.0)
        .radius(10.0)
        .fill(t.c.background)
        .border(1.0, t.c.border)
        .shadow(
            8.0,
            24.0,
            rune::Color::BLACK.alpha(if t.oscuro { 0.5 } else { 0.12 }),
        )
}

/// Lo que va por encima de toda la ventana.
pub fn flotantes(s: &App) -> Vec<El> {
    let t = s.tema();
    let mut v = navegador::flotantes(s);
    v.extend(crate::cambios_ver::flotantes(s));
    v.extend(crate::carpeta_ver::flotantes(s));
    v.extend(crate::sesiones::flotante(s));
    if s.panel.menu && s.panel_abierto() {
        v.push(
            caja_menu("menu-pestana", 200.0, t)
                .child(opcion(
                    "menu-navegador",
                    &i::MUNDO,
                    ("Browser", "⌘T"),
                    App::nueva_del_navegador,
                    t,
                ))
                .child(opcion(
                    "menu-archivos",
                    &i::ARCHIVOS,
                    ARCHIVOS,
                    App::abrir_archivos,
                    t,
                ))
                .child(opcion(
                    "menu-cambios",
                    &i::CAMBIOS,
                    CAMBIOS,
                    App::abrir_cambios,
                    t,
                ))
                .child(opcion("menu-ramas", &i::RAMA, RAMAS, App::abrir_ramas, t))
                .anchored("nueva-pestana", Side::Bottom, Align::Start, 4.0)
                .modal(true, |s: &mut App| s.panel.menu = false),
        );
    }
    v
}

/// El panel, si el hilo abierto lo tiene abierto.
pub fn ver(s: &App, cx: &mut Cx<App>, luces: f32) -> Option<El> {
    let h = s.del_hilo().filter(|h| h.abierto)?;
    let t = s.tema();
    let entero = s.panel_entero();
    let barra = s.ancho_barra();
    let ventana = cx.window_width();
    let ancho = s.panel.ancho_en(ventana, ventana - barra);
    let tirador = el()
        .key("ancho-panel")
        .role("separator")
        .label("Resize right panel")
        .pin(Some(-4.0), Some(0.0), None, Some(0.0))
        .w(8.0)
        .paint_order(2)
        .cursor(Cursor::ResizeColumn)
        .on_drag(move |s: &mut App, d: &mut rune::Drag, tx: &mut Tx| {
            if d.phase == rune::Phase::Down {
                d.data = ancho;
            }
            tx.instant();
            s.panel.ancho = (d.data - d.dx)
                .round()
                .clamp(MINIMO, tope(ventana, ventana - barra));
            s.anotar(tx);
        });
    let panel = el()
        .key("panel-derecho")
        .role("complementary")
        .label("Right panel")
        .h_full()
        .fill(t.c.background)
        .border_sides([0.0, 0.0, 0.0, if entero { 0.0 } else { 1.0 }], t.c.border)
        .child(
            col()
                .w_full()
                .h_full()
                .pl(if entero { 0.0 } else { 1.0 })
                .child(tira(s, h, luces))
                .child(match h.activa {
                    Some(c) => s.cuerpo(c),
                    None => lanzador(t),
                }),
        );
    Some(if entero {
        panel.grow(1.0).shrink().min_w(0.0)
    } else {
        panel.w(ancho).shrink_by(0.0).child(tirador)
    })
}

/// Una lista que rueda adentro del panel.
pub fn rollo(clave: &'static str) -> El {
    col()
        .key(clave)
        .grow(1.0)
        .shrink()
        .min_h(0.0)
        .w_full()
        .scroll(ScrollSpec::default())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn el_ancho_respeta_al_chat() {
        let p = Panel::nuevo(None);
        assert_eq!(p.ancho_en(1600.0, 1344.0), 540.0);
        assert_eq!(p.ancho_en(1100.0, 844.0), 484.0);
        assert_eq!(p.ancho_en(720.0, 464.0), 360.0, "nunca menos del mínimo");
        assert!(entra_al_lado(844.0) && !entra_al_lado(464.0));
        assert_eq!(Panel::nuevo(Some(2000.0)).ancho_en(1000.0, 1000.0), 640.0);
        assert_eq!(Panel::nuevo(Some(f32::NAN)).ancho, ANCHO);
    }

    #[test]
    fn cerrar_pasa_a_la_vecina() {
        use Contenido::Navegador as N;
        let mut h = DelHilo::default();
        for n in 1..=4 {
            h.agregar(N(n), n == 3);
        }
        assert_eq!(h.activa, Some(N(3)));
        h.quitar(N(3), None);
        assert_eq!(h.activa, Some(N(4)));
        h.quitar(N(4), None);
        assert_eq!(h.activa, Some(N(2)));
        h.quitar(N(2), Some(N(1)));
        assert_eq!(h.activa, Some(N(1)));
        h.quitar(N(1), None);
        assert_eq!(h.activa, None);
    }
}
