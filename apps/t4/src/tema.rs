//! El tema de T3 Code, claro y oscuro.
//!
//! Traducido de `apps/web/src/index.css` de T3 Code (MIT). `fixtures/tokens-*.json` guarda lo que
//! calcula Chromium con la hoja oficial (`tools/compare/tokens.js`) y la prueba los compara.

use std::sync::{Arc, OnceLock};

use opencode_ui::palette::Pal;
use rune::{Color, HelpLook, Shadow, Side, TextStyle};
use serde_json::{Map, Value};

use crate::color::{Css, hex, oklch};

macro_rules! tokens {
    ($($campo:ident $css:literal,)*) => {
        /// Los tokens que se usan, con el nombre que tienen en la hoja de estilos.
        #[derive(Clone, Copy, Debug)]
        pub struct Tokens<C> { $(pub $campo: C,)* }

        impl<C: Copy> Tokens<C> {
            pub fn map<D>(&self, f: impl Fn(C) -> D) -> Tokens<D> {
                Tokens { $($campo: f(self.$campo),)* }
            }

            #[cfg(test)]
            fn lista(&self) -> Vec<(&'static str, C)> {
                vec![$(($css, self.$campo),)*]
            }
        }
    };
}

tokens! {
    background "pagina/background",
    foreground "pagina/foreground",
    card "pagina/card",
    primary "pagina/primary",
    muted "pagina/muted",
    muted_foreground "pagina/muted-foreground",
    message_surface "pagina/message-surface",
    accent "pagina/accent",
    error "pagina/error",
    error_foreground "pagina/error-foreground",
    error_surface "pagina/error-surface",
    border "pagina/border",
    input "pagina/input",
    info "pagina/info",
    info_foreground "pagina/info-foreground",
    guest_foreground "pagina/guest-foreground",
    success "pagina/success",
    success_foreground "pagina/success-foreground",
    warning "pagina/warning",
    warning_foreground "pagina/warning-foreground",
    warning_surface "pagina/warning-surface",
    code_background "pagina/code-background",
    sidebar "lateral/sidebar",
    sidebar_foreground "lateral/sidebar-foreground",
    sidebar_muted "lateral/sidebar-muted-foreground",
    sidebar_border "lateral/sidebar-border",
    row_hover "lateral/sidebar-row-hover",
    row_active "lateral/sidebar-row-active",
    row_selected "lateral/sidebar-row-selected",
    secondary_label "lateral/secondary-label",
    sidebar_icon "lateral/sidebar-icon-color",
    indigo "base/indigo",
}

/// Colores base de Tailwind 4 que usa la hoja.
mod base {
    use super::{Css, oklch};

    pub fn zinc(t: u32) -> Css {
        match t {
            25 => oklch(0.992, 0.0, 0.0),
            50 => oklch(0.985, 0.0, 0.0),
            100 => oklch(0.967, 0.001, 286.375),
            200 => oklch(0.92, 0.004, 286.32),
            300 => oklch(0.871, 0.006, 286.286),
            500 => oklch(0.552, 0.016, 285.938),
            _ => oklch(0.21, 0.006, 285.885),
        }
    }
    pub fn neutral(t: u32) -> Css {
        match t {
            100 => oklch(0.97, 0.0, 0.0),
            400 => oklch(0.708, 0.0, 0.0),
            _ => oklch(0.145, 0.0, 0.0),
        }
    }
    pub fn red_500() -> Css {
        oklch(0.637, 0.237, 25.331)
    }
    pub fn blue_500() -> Css {
        oklch(0.623, 0.214, 259.815)
    }
    pub fn emerald_500() -> Css {
        oklch(0.696, 0.17, 162.48)
    }
    pub fn amber_500() -> Css {
        oklch(0.769, 0.188, 70.08)
    }
}

fn claro() -> Tokens<Css> {
    use base::*;
    let blanco = hex(0xffffff);
    let (error, warning) = (red_500(), amber_500());
    Tokens {
        background: zinc(25),
        foreground: zinc(900),
        card: blanco,
        primary: oklch(0.488, 0.217, 264.0),
        muted: zinc(50),
        muted_foreground: zinc(500),
        message_surface: zinc(200).mezcla(0.55, zinc(100)),
        accent: zinc(100),
        error,
        error_foreground: oklch(0.505, 0.213, 27.518),
        error_surface: error.alfa(0.08),
        border: zinc(200),
        input: zinc(300),
        info: blue_500(),
        info_foreground: oklch(0.488, 0.243, 264.376),
        guest_foreground: oklch(0.591, 0.293, 322.896),
        success: emerald_500(),
        success_foreground: oklch(0.508, 0.118, 165.612),
        warning,
        warning_foreground: oklch(0.555, 0.163, 48.998),
        warning_surface: warning.alfa(0.08),
        code_background: blanco.mezcla(0.9, zinc(25)),
        sidebar: zinc(50),
        sidebar_foreground: zinc(900),
        sidebar_muted: zinc(500),
        sidebar_border: zinc(200),
        row_hover: zinc(25),
        row_active: blanco,
        row_selected: blanco,
        secondary_label: zinc(500),
        sidebar_icon: zinc(500).mezcla(0.85, zinc(50)),
        indigo: oklch(0.511, 0.262, 276.966),
    }
}

fn oscuro() -> Tokens<Css> {
    use base::*;
    let (blanco, negro) = (hex(0xffffff), hex(0));
    let card = neutral(950).mezcla(0.97, blanco);
    let error = red_500().mezcla(0.9, blanco);
    let warning = amber_500();
    let (texto, apagado) = (hex(0xf1f3f7), hex(0xa3a3a3));
    Tokens {
        background: negro,
        foreground: neutral(100),
        card,
        primary: oklch(0.571, 0.21, 264.0),
        muted: blanco.alfa(0.03),
        muted_foreground: neutral(400),
        message_surface: neutral(950).mezcla(0.92, blanco),
        accent: blanco.alfa(0.04),
        error,
        error_foreground: oklch(0.704, 0.191, 22.216),
        error_surface: error.alfa(0.16),
        border: blanco.alfa(0.08),
        input: blanco.alfa(0.11),
        info: blue_500(),
        info_foreground: oklch(0.707, 0.165, 254.624),
        guest_foreground: oklch(0.833, 0.145, 321.434),
        success: emerald_500(),
        success_foreground: oklch(0.765, 0.177, 163.223),
        warning,
        warning_foreground: oklch(0.828, 0.189, 84.429),
        warning_surface: warning.alfa(0.16),
        code_background: card.mezcla(0.9, negro),
        sidebar: negro,
        sidebar_foreground: texto,
        sidebar_muted: apagado,
        sidebar_border: blanco.alfa(0.08),
        row_hover: texto.alfa(0.08),
        row_active: texto.alfa(0.11),
        row_selected: texto.alfa(0.07),
        secondary_label: hex(0x8f8f8f),
        // La hoja lo define en la raíz, con los colores de la página y no con los de la barra.
        sidebar_icon: neutral(400).mezcla(0.85, card),
        indigo: oklch(0.785, 0.115, 274.713),
    }
}

/// Los colores de una línea agregada o quitada.
#[derive(Clone, Copy)]
pub struct Tono {
    pub linea: Color,
    /// Detrás del número.
    pub margen: Color,
    /// La barra y el número.
    pub barra: Color,
    /// Lo que cambió dentro de la línea, encima de `linea`.
    pub palabra: Color,
}

/// Los de los cambios: las cuentas que hace `@pierre/diffs` con los de T3, y los de su tema.
#[derive(Clone, Copy)]
pub struct Cambiado {
    pub mas: Tono,
    pub menos: Tono,
    pub numero: Color,
    pub salteado: Color,
    pub salteado_pasar: Color,
    pub pasar: Color,
    /// Donde el otro lado no tiene línea.
    pub vacio: Color,
    /// El nombre de un archivo al pasar por encima.
    pub titulo: Color,
    pub agregado: Color,
    pub editado: Color,
    pub quitado: Color,
    /// En el árbol: agregado, quitado, movido y editado.
    pub arbol: [Color; 4],
}

fn cambiado(oscuro: bool, t: &Tokens<Css>) -> Cambiado {
    let (fondo, texto) = (t.background, t.foreground);
    let de = |o: f64, c: f64| if oscuro { o } else { c };
    let tono = |color: Css, barra: (u32, u32)| {
        let linea = fondo.mezcla(de(0.70, 0.50), color);
        let margen = fondo.mezcla(de(0.60, 0.35), color);
        let barra = hex(if oscuro { barra.0 } else { barra.1 }).pintar();
        Tono {
            linea: fondo.mezcla_lab(de(0.80, 0.88), linea).pintar(),
            margen: fondo.mezcla_lab(de(0.85, 0.91), margen).pintar(),
            barra,
            palabra: barra.alpha(de(0.2, 0.15) as f32),
        }
    };
    let gris = |p: f64| fondo.mezcla_lab(p, texto).pintar();
    Cambiado {
        mas: tono(t.success, (0x07c480, 0x18a46c)),
        menos: tono(t.error, (0xff2e3f, 0xd52c36)),
        numero: texto.mezcla_lab(0.65, fondo).pintar(),
        salteado: gris(0.97),
        salteado_pasar: gris(0.92),
        pasar: gris(de(0.91, 0.97)),
        vacio: gris(0.97),
        titulo: texto.mezcla(0.84, t.primary).pintar(),
        agregado: match oscuro {
            true => t.success_foreground,
            false => hex(0x18a46c),
        }
        .pintar(),
        // Medidos en T3: los da el tema de su visor, no los tokens.
        editado: hex(if oscuro { 0x3469a9 } else { 0x425cb1 }).pintar(),
        quitado: hex(if oscuro { 0xff2e3f } else { 0xc10007 }).pintar(),
        arbol: match oscuro {
            true => [0x00cab1, 0xff6762, 0xffd452, 0x08c0ef],
            false => [0x16a994, 0xff2e3f, 0xd5a910, 0x1ca1c7],
        }
        .map(|c| hex(c).pintar()),
    }
}

/// Los de un archivo que se edita. Medidos en T3: los calcula su editor.
#[derive(Clone, Copy)]
pub struct Codigo {
    pub fondo: Color,
    /// La línea del cursor, antes de que Rune la aclare, y su número.
    pub renglon: Color,
    pub numero: Color,
    pub cursor: Color,
}

fn codigo(oscuro: bool, t: &Tokens<Css>) -> Codigo {
    Codigo {
        fondo: t.code_background.pintar(),
        renglon: hex(if oscuro { 0x5798e6 } else { 0x155dfc }).pintar(),
        numero: hex(if oscuro { 0x72b6ff } else { 0x155dfc }).pintar(),
        cursor: hex(0x009fff).pintar(),
    }
}

/// El tema listo para pintar.
pub struct Tema {
    pub oscuro: bool,
    pub c: Tokens<Color>,
    /// La paleta de session-view, con los mismos colores.
    pub pal: Pal,
    /// Un PR unido o un issue cerrado.
    pub violeta: Color,
    pub cambios: Cambiado,
    pub codigo: Codigo,
    pub claude: Color,
    /// Lo que se encontró al buscar en el hilo, y la elegida: fondo y letra.
    pub halladas: (Color, Color),
    pub hallada: (Color, Color),
    /// La barra con su grano. T3 le pone un ruido casi invisible; acá va el promedio, liso.
    pub barra: Color,
    /// La barra de arriba en celular (como `--color-header` en T3 Android) y su borde inferior.
    pub encabezado: Color,
    pub encabezado_borde: Color,
    pub compositor: Color,
    /// La caja de escribir de un celular y su borde, y el botón de frenar: fondo y dibujo.
    pub compositor_angosto: (Color, Color),
    pub parar: (Color, Color),
    proyectos: [Color; 18],
}

impl Tema {
    pub fn proyecto(&self, nombre: &str) -> Color {
        self.proyectos[crate::formato::color_de(nombre, self.proyectos.len())]
    }

    /// Uno de los dieciocho, por su lugar.
    pub fn proyecto_n(&self, n: usize) -> Color {
        self.proyectos[n % self.proyectos.len()]
    }

    /// El color de una línea del dibujo de ramas. El primero es el de la principal.
    pub fn linea(&self, n: usize) -> Color {
        const ORDEN: [usize; 8] = [11, 3, 15, 6, 2, 13, 8, 1];
        self.proyectos[ORDEN[n % ORDEN.len()]]
    }
}

/// Los colores de proyecto, en el orden de `apps/web/src/projectIdentity.ts`: `-600` en claro y
/// `-400` en oscuro de la paleta de Tailwind 4 (MIT).
#[rustfmt::skip]
const PROYECTOS: [[(f64, f64, f64); 2]; 18] = [
    [(0.446, 0.03, 256.802), (0.707, 0.022, 261.325)], // gray
    [(0.577, 0.245, 27.325), (0.704, 0.191, 22.216)], // red
    [(0.646, 0.222, 41.116), (0.75, 0.183, 55.934)], // orange
    [(0.666, 0.179, 58.318), (0.828, 0.189, 84.429)], // amber
    [(0.681, 0.162, 75.834), (0.852, 0.199, 91.936)], // yellow
    [(0.648, 0.2, 131.684), (0.841, 0.238, 128.85)], // lime
    [(0.627, 0.194, 149.214), (0.792, 0.209, 151.711)], // green
    [(0.596, 0.145, 163.225), (0.765, 0.177, 163.223)], // emerald
    [(0.6, 0.118, 184.704), (0.777, 0.152, 181.912)], // teal
    [(0.609, 0.126, 221.723), (0.789, 0.154, 211.53)], // cyan
    [(0.588, 0.158, 241.966), (0.746, 0.16, 232.661)], // sky
    [(0.546, 0.245, 262.881), (0.707, 0.165, 254.624)], // blue
    [(0.511, 0.262, 276.966), (0.673, 0.182, 276.935)], // indigo
    [(0.541, 0.281, 293.009), (0.702, 0.183, 293.541)], // violet
    [(0.558, 0.288, 302.321), (0.714, 0.203, 305.504)], // purple
    [(0.591, 0.293, 322.896), (0.74, 0.238, 322.16)], // fuchsia
    [(0.592, 0.249, 0.584), (0.718, 0.202, 349.761)], // pink
    [(0.586, 0.253, 17.585), (0.712, 0.194, 13.428)], // rose
];

const ID: &str = "t4";
const ID_MOVIL: &str = "t4-movil";

fn claro_movil() -> Tokens<Css> {
    let mut t = claro();
    t.background = hex(0xf7f7f9);
    t.sidebar = hex(0xf7f7f9);
    t.card = hex(0xfcfcfd);
    t.message_surface = hex(0xebedf2);
    t.border = hex(0xe0e2e8);
    t.sidebar_border = hex(0xe0e2e8);
    t
}

fn oscuro_movil() -> Tokens<Css> {
    let mut t = oscuro();
    let fondo = hex(0x111216);
    let texto = hex(0xdfe2e8);
    let apagado = hex(0x8f939e);
    t.background = fondo;
    t.foreground = texto;
    t.card = hex(0x181a1f);
    t.muted = hex(0x181a1f);
    t.muted_foreground = apagado;
    t.message_surface = hex(0x1e2027);
    t.accent = texto.alfa(0.06);
    t.border = hex(0x262830);
    t.input = hex(0x2b2e37);
    t.code_background = hex(0x15171c);
    t.sidebar = fondo;
    t.sidebar_foreground = texto;
    t.sidebar_muted = apagado;
    t.sidebar_border = hex(0x22242b);
    t.row_hover = texto.alfa(0.06);
    t.row_active = texto.alfa(0.09);
    t.row_selected = texto.alfa(0.06);
    t.secondary_label = hex(0x7f838e);
    t.sidebar_icon = apagado;
    t
}

fn tokens_movil(oscuro_: bool) -> Tokens<Css> {
    if oscuro_ {
        oscuro_movil()
    } else {
        claro_movil()
    }
}

/// El tema de una apariencia en escritorio. Se arma una vez.
pub fn tema(oscuro: bool) -> &'static Tema {
    static TEMAS: [OnceLock<Tema>; 2] = [const { OnceLock::new() }; 2];
    static REGISTRO: OnceLock<()> = OnceLock::new();
    REGISTRO.get_or_init(|| {
        opencode_ui::themes::register(
            ID,
            "T4",
            [
                para_opencode_de(&tokens(false), false),
                para_opencode_de(&tokens(true), true),
            ],
        );
    });
    // El tema activo de OpenCode es por hilo de ejecución.
    opencode_ui::themes::set_active(ID);
    TEMAS[oscuro as usize].get_or_init(|| {
        let css = tokens(oscuro);
        let mut pal: Pal = *Arc::as_ref(&opencode_ui::palette::pal(oscuro));
        // Lo que OpenCode calcula y no deja elegir por nombre.
        pal.inline_code_bg = css.foreground.alfa(0.1).pintar();
        pal.scrim = Color::BLACK.alpha(if oscuro { 0.88 } else { 0.80 });
        let sobre_ambar = oklch(0.216164, 0.028283, 77.423).pintar();
        Tema {
            oscuro,
            cambios: cambiado(oscuro, &css),
            codigo: codigo(oscuro, &css),
            c: css.map(Css::pintar),
            pal,
            violeta: hex(if oscuro { 0xa78bfa } else { 0x7c3aed }).pintar(),
            claude: hex(0xd97757).pintar(),
            // T3 anota otro par para el oscuro, pero el navegador no lo aplica y se ve este.
            halladas: (oklch(0.915, 0.11, 85.0).pintar(), sobre_ambar),
            hallada: (oklch(0.774202, 0.151946, 74.331).pintar(), sobre_ambar),
            barra: if oscuro { hex(0x030303) } else { hex(0xf9f9f9) }.pintar(),
            encabezado: css.background.pintar(),
            encabezado_borde: css.border.pintar(),
            compositor: if oscuro {
                css.card.mezcla(0.82, css.background)
            } else {
                css.card
            }
            .pintar(),
            compositor_angosto: par(match oscuro {
                true => (hex(0x1a1b1b).alfa(0.9), hex(0x191919).alfa(0.8)),
                false => (hex(0xf4f4f5).alfa(0.94), hex(0xe4e4e7).alfa(0.8)),
            }),
            parar: par(match oscuro {
                true => (hex(0x301214), hex(0xff6467)),
                false => (hex(0xfcebec), hex(0xc10007)),
            }),
            proyectos: PROYECTOS.map(|p| {
                let (l, c, h) = p[oscuro as usize];
                oklch(l, c, h).pintar()
            }),
        }
    })
}

/// El tema de celular: menos contraste duro (carbón suave y blanco apagado) y barra superior
/// levantada, como T3 en Android.
pub fn tema_movil(oscuro: bool) -> &'static Tema {
    static TEMAS: [OnceLock<Tema>; 2] = [const { OnceLock::new() }; 2];
    static REGISTRO: OnceLock<()> = OnceLock::new();
    REGISTRO.get_or_init(|| {
        opencode_ui::themes::register(
            ID_MOVIL,
            "T4 Mobile",
            [
                para_opencode_de(&tokens_movil(false), false),
                para_opencode_de(&tokens_movil(true), true),
            ],
        );
    });
    opencode_ui::themes::set_active(ID_MOVIL);
    TEMAS[oscuro as usize].get_or_init(|| {
        let css = tokens_movil(oscuro);
        let mut pal: Pal = *Arc::as_ref(&opencode_ui::palette::pal(oscuro));
        pal.inline_code_bg = css.foreground.alfa(0.1).pintar();
        pal.scrim = Color::BLACK.alpha(if oscuro { 0.88 } else { 0.80 });
        let sobre_ambar = oklch(0.216164, 0.028283, 77.423).pintar();
        Tema {
            oscuro,
            cambios: cambiado(oscuro, &css),
            codigo: codigo(oscuro, &css),
            c: css.map(Css::pintar),
            pal,
            violeta: hex(if oscuro { 0xa78bfa } else { 0x7c3aed }).pintar(),
            claude: hex(0xd97757).pintar(),
            halladas: (oklch(0.915, 0.11, 85.0).pintar(), sobre_ambar),
            hallada: (oklch(0.774202, 0.151946, 74.331).pintar(), sobre_ambar),
            barra: css.sidebar.pintar(),
            encabezado: hex(if oscuro { 0x191b20 } else { 0xeeeff3 }).pintar(),
            encabezado_borde: hex(if oscuro { 0x25272e } else { 0xe0e2e7 }).pintar(),
            compositor: css.card.pintar(),
            compositor_angosto: par(match oscuro {
                true => (hex(0x1c1e24), hex(0x292c34)),
                false => (hex(0xefeff2), hex(0xdfe1e6)),
            }),
            parar: par(match oscuro {
                true => (hex(0x301214), hex(0xff6467)),
                false => (hex(0xfcebec), hex(0xc10007)),
            }),
            proyectos: PROYECTOS.map(|p| {
                let (l, c, h) = p[oscuro as usize];
                oklch(l, c, h).pintar()
            }),
        }
    })
}

fn par((a, b): (Css, Css)) -> (Color, Color) {
    (a.pintar(), b.pintar())
}

fn tokens(oscuro_: bool) -> Tokens<Css> {
    if oscuro_ { oscuro() } else { claro() }
}

/// Los tokens de OpenCode que pinta session-view, con los colores de T3.
fn para_opencode_de(t: &Tokens<Css>, oscuro: bool) -> Map<String, Value> {
    let texto = t.foreground;
    // Sobre un fondo opaco, para lo que OpenCode dibuja encima de otra cosa.
    let sobre = |c: Css| Css { a: 1.0, ..c }.mezcla(c.a, t.background);
    // `components/chat/MessagesTimeline.tsx` atenúa el texto así.
    let tenue = t.muted_foreground.alfa(0.7);
    let mut m = Map::new();
    let mut poner = |nombres: &[&str], c: Css| {
        for n in nombres {
            m.insert((*n).into(), Value::String(c.hex()));
        }
    };
    poner(
        &[
            "background-bg-base",
            "background-bg-deep",
            "text-text-inverse",
            "icon-icon-inverse",
        ],
        t.background,
    );
    poner(&["background-bg-layer-01"], sobre(t.card));
    // La burbuja del pedido.
    poner(&["background-bg-layer-02"], t.message_surface);
    poner(
        &["background-bg-layer-03", "background-bg-layer-04"],
        sobre(t.input),
    );
    // El bloque de código: `bg-muted/…` sobre el fondo.
    poner(
        &["background-stronger"],
        if oscuro {
            sobre(texto.alfa(0.035))
        } else {
            t.muted
        },
    );
    poner(
        &[
            "text-text-base",
            "icon-icon-base",
            "text-base",
            "text-strong",
            "text-stronger",
        ],
        texto.alfa(0.9),
    );
    poner(
        &[
            "text-text-muted",
            "text-weak",
            "icon-icon-muted",
            "icon-base",
        ],
        t.muted_foreground,
    );
    poner(&["text-text-faint", "icon-icon-faint"], tenue);
    poner(
        &[
            "text-text-accent",
            "text-text-accent-hover",
            "background-bg-accent",
            "border-border-focus",
            "icon-icon-accent",
            "icon-icon-accent-hover",
            "text-text-code-accent",
        ],
        t.primary,
    );
    // Los enlaces de los mensajes.
    poner(&["text-text-code-path"], t.info_foreground);
    poner(&["background-bg-button-neutral"], sobre(t.card));
    poner(
        &[
            "background-bg-icon-button-contrast",
            "background-bg-contrast",
        ],
        texto,
    );
    poner(
        &["border-border-base", "surface-raised-base-hover"],
        t.border,
    );
    poner(&["border-border-muted"], t.border.alfa(0.6));
    poner(&["border-border-strong"], t.input);
    poner(
        &["overlay-simple-overlay-hover"],
        if oscuro { t.accent } else { t.accent.alfa(0.7) },
    );
    poner(&["overlay-simple-overlay-pressed"], t.input.alfa(0.6));
    poner(&["surface-raised-stronger-non-alpha"], sobre(t.card));
    for (n, letra, fondo, base) in [
        (
            "success",
            t.success_foreground,
            t.success.alfa(if oscuro { 0.16 } else { 0.08 }),
            t.success,
        ),
        (
            "warning",
            t.warning_foreground,
            t.warning_surface,
            t.warning,
        ),
        ("danger", t.error_foreground, t.error_surface, t.error),
        (
            "info",
            t.info_foreground,
            t.info.alfa(if oscuro { 0.16 } else { 0.08 }),
            t.info,
        ),
    ] {
        poner(&[&format!("state-fg-{n}")], letra);
        poner(&[&format!("state-bg-{n}")], sobre(fondo));
        poner(&[&format!("state-border-{n}")], sobre(base.alfa(0.32)));
    }
    poner(
        &["syntax-diff-add", "icon-interactive-base"],
        t.success_foreground,
    );
    poner(&["syntax-diff-delete"], t.error_foreground);
    // `pierre-dark` y `t3-light`: el segundo es `pierre-light` oscurecido por
    // `apps/web/src/lib/readableSyntaxTheme.ts`.
    let codigo: [(&str, u32, u32); 12] = [
        ("syntax-comment", 0x737373, 0x5c5c5c),
        ("syntax-string", 0x5ecc71, 0x106a2b),
        ("syntax-keyword", 0xff678d, 0xb12251),
        ("syntax-primitive", 0x9d6afb, 0x693acf),
        ("syntax-property", 0x60d199, 0x0e6944),
        ("syntax-type", 0xd568ea, 0x912ba7),
        ("syntax-constant", 0x68cdf2, 0x0b5267),
        ("syntax-punctuation", 0x636363, 0x4b4b4b),
        ("syntax-variable", 0xffa359, 0x8f4e17),
        ("syntax-operator", 0x08c0ef, 0x006781),
        ("syntax-regexp", 0x64d1db, 0x0d6971),
        ("syntax-info", 0xff855e, 0xa43d23),
    ];
    for (n, o, c) in codigo {
        poner(&[n], hex(if oscuro { o } else { c }));
    }
    m
}

/// Texto de la interfaz con la letra del sistema: tamaño, renglón y peso.
pub fn letra(tam: f32, renglon: f32, peso: f32) -> TextStyle {
    TextStyle {
        line_height: renglon,
        ..TextStyle::new(tam, peso)
    }
}

/// `text-sm`.
pub fn sm(peso: f32) -> TextStyle {
    letra(14.0, 20.0, peso)
}

/// `text-xs`.
pub fn xs(peso: f32) -> TextStyle {
    letra(12.0, 16.0, peso)
}

/// El globo de ayuda (`components/ui/tooltip.tsx`), con la espera de `shared-tooltip.tsx`.
pub fn globo(t: &Tema) -> HelpLook {
    let sombra = |y, blur, spread| Shadow {
        x: 0.0,
        y,
        blur,
        spread,
        color: Color::BLACK.alpha(0.05),
        inset: false,
    };
    HelpLook::system(t.oscuro)
        .fill(t.c.card)
        .ink(t.c.foreground)
        .ring(1.0, t.c.border)
        .radius(6.0)
        // 8 y 4, y el borde.
        .padding(9.0, 5.0)
        .font(letra(12.0, 16.5, 400.0))
        .max_width(Some(320.0))
        .gap(4.0)
        .delay(0.6)
        .skip_delay(0.4)
        .fade(0.15, 0.15, 0.98)
        .side(Side::Top)
        .shadows([sombra(4.0, 6.0, -1.0), sombra(2.0, 4.0, -2.0)])
}

/// Un renglón `text-xs`. Chromium lo apoya medio punto más arriba que Rune.
pub fn chico(texto: impl Into<String>, peso: f32) -> rune::El {
    rune::text(texto.into()).font(xs(peso)).pb(1.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::color::oklab;

    /// Lo que devuelve `getComputedStyle`: `rgb()`, `oklch()`, `oklab()` o `color(srgb …)`.
    fn leer(s: &str) -> Css {
        let (f, dentro) = s.trim_end_matches(')').split_once('(').unwrap();
        let dentro = dentro.trim_start_matches("srgb ");
        let n: Vec<f64> = dentro
            .split([' ', ',', '/'])
            .filter(|p| !p.is_empty())
            .map(|p| match p {
                "none" => 0.0,
                p => p.parse().unwrap(),
            })
            .collect();
        let c = match f {
            "oklch" => oklch(n[0], n[1], n[2]),
            "oklab" => oklab(n[0], n[1], n[2]),
            "rgb" | "rgba" => Css {
                r: n[0] / 255.0,
                g: n[1] / 255.0,
                b: n[2] / 255.0,
                a: 1.0,
            },
            "color" => Css {
                r: n[0],
                g: n[1],
                b: n[2],
                a: 1.0,
            },
            otro => panic!("{otro}"),
        };
        Css {
            a: n.get(3).copied().unwrap_or(1.0),
            ..c
        }
    }

    /// Lo que mide Chromium para el proyecto «bench».
    #[test]
    fn color_de_proyecto() {
        let color = |i: usize| {
            let (l, c, h) = PROYECTOS[8][i];
            oklch(l, c, h).hex()
        };
        assert_eq!([color(0), color(1)], ["#009689ff", "#00d5beff"]);
    }

    #[test]
    fn iguales_a_los_de_chromium() {
        for (oscuro, json) in [
            (true, include_str!("../fixtures/tokens-dark.json")),
            (false, include_str!("../fixtures/tokens-light.json")),
        ] {
            let v: Value = serde_json::from_str(json).unwrap();
            for (nombre, nuestro) in tokens(oscuro).lista() {
                let (grupo, token) = nombre.split_once('/').unwrap();
                let suyo = match grupo {
                    // T3 usa este color por su clase y no por un token.
                    "base" => {
                        let t = if oscuro { "indigo-300" } else { "indigo-600" };
                        let s = v["base"][t].as_str().unwrap().replace("% ", " ");
                        let mut c = s[6..s.len() - 1]
                            .split(' ')
                            .map(|n| n.parse::<f64>().unwrap());
                        let mut n = || c.next().unwrap();
                        oklch(n() / 100.0, n(), n())
                    }
                    _ => leer(
                        v[grupo][token]
                            .as_str()
                            .unwrap_or_else(|| panic!("falta {nombre}")),
                    ),
                };
                let cerca = |a: f64, b: f64| (a - b).abs() < 0.0015;
                assert!(
                    cerca(nuestro.r, suyo.r)
                        && cerca(nuestro.g, suyo.g)
                        && cerca(nuestro.b, suyo.b)
                        && cerca(nuestro.a, suyo.a),
                    "{nombre} oscuro={oscuro}: {nuestro:?} y en Chromium {suyo:?}"
                );
                for (a, b) in nuestro.bytes().into_iter().zip(suyo.bytes()) {
                    assert!(
                        a.abs_diff(b) <= 1,
                        "{nombre}: {} y {}",
                        nuestro.hex(),
                        suyo.hex()
                    );
                }
            }
        }
    }

    #[test]
    fn session_view_pinta_con_estos_colores() {
        let t = tema(true);
        assert_eq!(t.pal.bg_base.hex()[..7], *"#000000");
        assert_eq!(t.pal.layer2.hex()[..7], *"#1e1e1e");
        assert_eq!(tema(false).pal.bg_base.hex()[..7], *"#fcfcfc");
        assert_ne!(t.pal.theme, 0, "el tema propio quedó registrado");
    }
}
