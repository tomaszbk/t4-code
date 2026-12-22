//! Lo que el emulador de OpenCode le pregunta a la app: qué terminal se ve, quién tiene el teclado,
//! los colores y qué hacer con lo que se toca.
//!
//! Sus terminales van por hilo y salen todas de T4: nunca abre una por su cuenta.

use opencode_feature_terminal_surface as superficie;
use opencode_kernel::{AppEnv, AppFeedback, AppOverlays};
use opencode_kit::client::Server as DeOpenCode;
use opencode_ui::palette::Pal;
use rune::{Color, KeyEvent, SystemContrast, Tx, Waker};
use rune_knobs::Knobs;
use std::sync::Arc;
use superficie::{TerminalKeyIntercept, TerminalPane, TerminalSurfaceHost};
use terminal::{Rgb, TerminalTheme};

use crate::app::App;
use crate::archivos::Archivo;

/// `terminalThemeFromApp` de T3.
const ANSI_OSCURO: [u32; 16] = [
    0x000000, 0xcd3131, 0x0dbc79, 0xe5e510, 0x2472c8, 0xbc3fbc, 0x11a8cd, 0xe5e5e5, 0x666666,
    0xf14c4c, 0x23d18b, 0xf5f543, 0x3b8eea, 0xd670d6, 0x29b8db, 0xe5e5e5,
];
const ANSI_CLARO: [u32; 16] = [
    0x000000, 0xcd3131, 0x107c10, 0x949800, 0x0451a5, 0xbc05bc, 0x0598bc, 0x555555, 0x666666,
    0xcd3131, 0x14ce14, 0xb5ba00, 0x0451a5, 0xbc05bc, 0x0598bc, 0xa5a5a5,
];

fn rgb(n: u32) -> Rgb {
    Rgb::new((n >> 16) as u8, (n >> 8) as u8, n as u8)
}

fn de(c: Color) -> Rgb {
    Rgb::from_rune(c)
}

impl AppEnv for App {
    fn clock(&self) -> f64 {
        self.reloj
    }

    fn now_ms(&self) -> i64 {
        self.ahora_ms()
    }

    fn waker(&self) -> Option<Waker> {
        self.avisar.clone()
    }

    fn active_session_id(&self) -> Option<&str> {
        self.activo.as_ref().map(|k| &*k.thread)
    }
}

impl AppFeedback for App {}
impl AppOverlays for App {}

impl TerminalSurfaceHost for App {
    fn terminal(&self) -> &TerminalPane {
        &self.term.superficie
    }

    fn terminal_mut(&mut self) -> &mut TerminalPane {
        &mut self.term.superficie
    }

    fn terminal_palette(&self, _: bool, _: Option<SystemContrast>, _: bool) -> Arc<Pal> {
        Arc::new(self.tema().pal)
    }

    fn terminal_theme(&self, dark: bool) -> TerminalTheme {
        let c = &crate::tema::tema(dark).c;
        let (ansi, cursor) = match dark {
            true => (ANSI_OSCURO, Rgb::new(180, 203, 255)),
            false => (ANSI_CLARO, Rgb::new(38, 56, 78)),
        };
        TerminalTheme {
            dark,
            fg: de(c.foreground),
            bg: de(c.background),
            cursor,
            selection_alpha: if dark { 0.25 } else { 0.20 },
            ansi_base: ansi.map(rgb),
        }
    }

    fn session_directory(&self, _: &str) -> Option<&str> {
        None
    }

    /// No hay un servidor de OpenCode: las terminales las trae T4.
    fn live_server(&self) -> Option<&DeOpenCode> {
        None
    }

    fn knobs(&self) -> &Knobs {
        &self.knobs
    }

    fn terminal_font(&self) -> (usize, &str) {
        (crate::terminales::LETRA, "")
    }

    fn terminal_dark_default(&self) -> bool {
        self.tema().oscuro
    }

    fn intercept_terminal_key(&mut self, ev: &KeyEvent, tx: &mut Tx) -> TerminalKeyIntercept {
        crate::terminales::tecla_en_la_terminal(self, ev, tx)
    }

    fn is_composer_focused(&self) -> bool {
        self.term.escribe_en_otro
    }

    fn is_side_focused(&self) -> bool {
        self.terminal_a_la_vista().is_some()
    }

    fn focused_pane_shown_tab(&self) -> Option<String> {
        self.terminal_a_la_vista()
            .map(|ficha| superficie::panel_key(&ficha))
    }

    fn side_tab_visible(&self, key: &str) -> bool {
        self.focused_pane_shown_tab().as_deref() == Some(key)
    }

    fn focus_side_pane(&mut self, _: Option<(&str, &str)>) {
        self.term.escribe_en_otro = false;
    }

    fn keeping_keyboard(&mut self, f: &mut dyn FnMut(&mut dyn TerminalSurfaceHost)) {
        f(self);
    }

    fn open_link(&mut self, _: &str, href: &str, tx: &mut Tx) {
        if let Some(a) = Archivo::de_terminal(href) {
            self.abrir_archivo(&a, tx);
        }
    }

    fn open_web_link(&mut self, _: &str, href: &str, _: bool, tx: &mut Tx) {
        // Se llega con ⌘ apretada: para el navegador de adentro no cuenta como "afuera".
        self.abrir_en_el_panel(href, tx);
    }

    fn read_clipboard_for_paste(&mut self, ws: String, ficha: String, tx: &mut Tx) {
        superficie::input::read_clipboard_into_terminal::<App>(ws, ficha, tx);
    }
}
