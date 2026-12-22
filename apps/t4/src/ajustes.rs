//! Los ajustes de esta app: qué se puede elegir, cómo se guarda y a qué le cambia algo.
//!
//! Los nombres y los textos son los de `packages/contracts/src/settings.ts` y
//! `apps/web/src/components/settings/` de T3 Code (MIT). Acá están los que son de cada equipo; los del
//! servidor (cuándo se cierra solo un hilo, con qué modelo se ponen los títulos) siguen en la app de
//! T3.

use rune::{Key, KeyEvent, Tx};
use serde::{Deserialize, Serialize};
use t3_state::shell::list;
use t3_state::sidebar::ThreadKey;

use crate::app::App;
use crate::barra_acciones::Accion;

/// Una elección entre varias, con lo que dice cada una.
pub trait Elegible: Copy + PartialEq + 'static {
    const TODAS: &'static [Self];
    fn dice(self) -> &'static str;
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Colores {
    Light,
    Dark,
    // Lo que no se conoce, de una versión más nueva, es lo de fábrica.
    #[default]
    #[serde(other)]
    System,
}

impl Elegible for Colores {
    const TODAS: &'static [Self] = &[Self::System, Self::Light, Self::Dark];
    fn dice(self) -> &'static str {
        match self {
            Self::System => "System",
            Self::Light => "Light",
            Self::Dark => "Dark",
        }
    }
}

/// `notificationMode`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Avisar {
    Off,
    Sound,
    NotificationsAndSound,
    #[default]
    #[serde(other)]
    Notifications,
}

impl Avisar {
    pub fn avisa(self) -> bool {
        matches!(self, Self::Notifications | Self::NotificationsAndSound)
    }

    pub fn suena(self) -> bool {
        matches!(self, Self::Sound | Self::NotificationsAndSound)
    }
}

impl Elegible for Avisar {
    const TODAS: &'static [Self] = &[
        Self::Off,
        Self::Notifications,
        Self::Sound,
        Self::NotificationsAndSound,
    ];
    fn dice(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::Notifications => "Notifications only",
            Self::Sound => "Sound only",
            Self::NotificationsAndSound => "Notifications with sound",
        }
    }
}

/// `timestampFormat`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Hora {
    #[serde(rename = "12-hour")]
    Doce,
    #[serde(rename = "24-hour")]
    Veinticuatro,
    #[default]
    #[serde(rename = "locale", other)]
    Sistema,
}

impl Elegible for Hora {
    const TODAS: &'static [Self] = &[Self::Sistema, Self::Doce, Self::Veinticuatro];
    fn dice(self) -> &'static str {
        match self {
            Self::Sistema => "System default",
            Self::Doce => "12-hour",
            Self::Veinticuatro => "24-hour",
        }
    }
}

/// `sendShortcut`: cuándo Enter manda y cuándo baja de renglón.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Envio {
    ModEnterMultiline,
    ModEnter,
    #[default]
    #[serde(other)]
    Enter,
}

impl Envio {
    /// Con este texto, Enter solo no manda (`composerRequiresModifier`).
    pub fn pide_cmd(self, texto: &str) -> bool {
        match self {
            Self::Enter => false,
            Self::ModEnterMultiline => texto.contains(['\n', '\r']),
            Self::ModEnter => true,
        }
    }
}

impl Elegible for Envio {
    const TODAS: &'static [Self] = &[Self::Enter, Self::ModEnterMultiline, Self::ModEnter];
    fn dice(self) -> &'static str {
        match self {
            Self::Enter => "Enter",
            Self::ModEnterMultiline => "⌘ + Enter for multiline prompts",
            Self::ModEnter => "⌘ + Enter always",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Preferencias {
    pub color_scheme: Colores,
    pub notification_mode: Avisar,
    pub notifications_only_when_needed: bool,
    pub in_app_notifications_enabled: bool,
    pub sidebar_working_shelf_enabled: bool,
    pub confirm_thread_unpin: bool,
    pub confirm_thread_delete: bool,
    pub confirm_terminal_close: bool,
    pub usage_limits_show_used: bool,
    pub timestamp_format: Hora,
    pub send_shortcut: Envio,
}

impl Default for Preferencias {
    /// Los de T3, salvo los avisos: T3 los trae apagados y T4 siempre avisó.
    fn default() -> Self {
        Self {
            color_scheme: Colores::System,
            notification_mode: Avisar::Notifications,
            notifications_only_when_needed: false,
            in_app_notifications_enabled: true,
            sidebar_working_shelf_enabled: true,
            confirm_thread_unpin: false,
            confirm_thread_delete: true,
            confirm_terminal_close: true,
            usage_limits_show_used: false,
            timestamp_format: Hora::Sistema,
            send_shortcut: Envio::Enter,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Pagina {
    #[default]
    General,
    Appearance,
    Chat,
    Keybindings,
    About,
}

impl Pagina {
    pub const TODAS: [Self; 5] = [
        Self::General,
        Self::Appearance,
        Self::Chat,
        Self::Keybindings,
        Self::About,
    ];

    pub fn dice(self) -> &'static str {
        match self {
            Self::General => "General",
            Self::Appearance => "Appearance",
            Self::Chat => "Chat",
            Self::Keybindings => "Keybindings",
            Self::About => "About",
        }
    }
}

/// Qué lista desplegable está abierta.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lista {
    Avisos,
    Hora,
    Envio,
}

pub struct Ajustes {
    pub abierto: bool,
    pub pagina: Pagina,
    pub lista: Option<Lista>,
    /// Se preguntó si volver todo a como viene.
    pub restaurando: bool,
    pub pref: Preferencias,
    /// macOS muestra las horas con AM y PM.
    pub doce_del_sistema: bool,
}

impl Default for Ajustes {
    fn default() -> Self {
        Self {
            abierto: false,
            pagina: Pagina::General,
            lista: None,
            restaurando: false,
            pref: Preferencias::default(),
            doce_del_sistema: true,
        }
    }
}

impl Preferencias {
    /// Lo que no está como viene, con su nombre.
    pub fn cambiados(&self) -> Vec<&'static str> {
        let f = Self::default();
        let cambio = [
            (self.color_scheme != f.color_scheme, "Color scheme"),
            (
                self.notification_mode != f.notification_mode,
                "Thread notifications",
            ),
            (
                self.notifications_only_when_needed != f.notifications_only_when_needed,
                "Only when a thread needs you",
            ),
            (
                self.in_app_notifications_enabled != f.in_app_notifications_enabled,
                "In-app notifications",
            ),
            (
                self.sidebar_working_shelf_enabled != f.sidebar_working_shelf_enabled,
                "Working section",
            ),
            (
                self.confirm_thread_unpin != f.confirm_thread_unpin,
                "Unpin confirmation",
            ),
            (
                self.confirm_thread_delete != f.confirm_thread_delete,
                "Delete confirmation",
            ),
            (
                self.confirm_terminal_close != f.confirm_terminal_close,
                "Terminal close confirmation",
            ),
            (
                self.usage_limits_show_used != f.usage_limits_show_used,
                "Show usage consumed",
            ),
            (self.timestamp_format != f.timestamp_format, "Time format"),
            (self.send_shortcut != f.send_shortcut, "Send shortcut"),
        ];
        cambio.into_iter().filter(|c| c.0).map(|c| c.1).collect()
    }
}

impl App {
    /// Las horas van con AM y PM.
    pub fn doce(&self) -> bool {
        match self.ajustes.pref.timestamp_format {
            Hora::Sistema => self.ajustes.doce_del_sistema,
            Hora::Doce => true,
            Hora::Veinticuatro => false,
        }
    }

    /// Oscuro o claro, si no lo decide el sistema.
    pub fn tema_elegido(&self) -> Option<bool> {
        self.forzado.or(match self.ajustes.pref.color_scheme {
            Colores::System => None,
            Colores::Light => Some(false),
            Colores::Dark => Some(true),
        })
    }

    /// Un porcentaje que queda, como se eligió verlo (`usageLimitDisplayPercent`).
    pub fn como_se_ve(&self, queda: i64) -> i64 {
        match self.ajustes.pref.usage_limits_show_used {
            true => 100 - queda,
            false => queda,
        }
    }

    pub fn queda_o_va(&self) -> &'static str {
        match self.ajustes.pref.usage_limits_show_used {
            true => "used",
            false => "left",
        }
    }

    pub fn abrir_ajustes(&mut self, abrir: bool, tx: &mut Tx) {
        if self.ajustes.abierto == abrir {
            return;
        }
        self.ajustes.abierto = abrir;
        self.ajustes.lista = None;
        self.ajustes.restaurando = false;
        if abrir {
            self.abrir_uso(false, tx);
            self.mirar_reloj_del_sistema();
            tx.blur();
        }
    }

    pub fn mirar_reloj_del_sistema(&mut self) {
        if !rune::is_headless() {
            self.ajustes.doce_del_sistema = crate::formato::doce_en_el_sistema();
        }
    }

    pub fn ver_ajustes(&mut self, pagina: Pagina) {
        self.ajustes.pagina = pagina;
        self.ajustes.lista = None;
    }

    /// Cambia algo, lo deja andando y lo guarda.
    pub fn preferir(&mut self, cambio: impl FnOnce(&mut Preferencias), tx: &mut Tx) {
        cambio(&mut self.ajustes.pref);
        self.ajustes.lista = None;
        self.aplicar_ajustes();
        self.anotar(tx);
    }

    /// Lo que no se lee al dibujar.
    pub fn aplicar_ajustes(&mut self) {
        if let Some(l) = &self.lista {
            l.set_preferences(list::Preferences {
                working_shelf: self.ajustes.pref.sidebar_working_shelf_enabled,
            });
        }
        if !self.ajustes.pref.in_app_notifications_enabled
            && !self.ajustes.pref.notification_mode.avisa()
        {
            self.avisos.carteles.clear();
        }
    }

    pub fn responder_restaurar(&mut self, si: bool, tx: &mut Tx) {
        self.ajustes.restaurando = false;
        if si {
            self.preferir(|p| *p = Preferencias::default(), tx);
        }
    }

    pub fn escape_en_ajustes(&mut self, tx: &mut Tx) {
        if self.ajustes.lista.take().is_none() && !tx.key_repeat() {
            self.abrir_ajustes(false, tx);
        }
    }

    /// Lo que pide la persona. Si eligió que se le pregunte antes, primero se pregunta.
    pub fn pedir_con(&mut self, key: &ThreadKey, accion: Accion) {
        if accion == Accion::Desfijar && self.ajustes.pref.confirm_thread_unpin {
            self.acciones.desfijar = Some(key.clone());
            return;
        }
        self.hacer_con(key, accion);
    }

    pub fn responder_desfijar(&mut self, si: bool, tx: &mut Tx) {
        if let Some(key) = self.acciones.desfijar.take().filter(|_| si) {
            self.hacer_con(&key, Accion::Desfijar);
        }
        tx.focus(crate::barra::LISTA, false);
    }
}

/// Con la ventana abierta, ninguna tecla llega a la app. `None`: no es para acá.
pub fn tecla(s: &mut App, ev: &KeyEvent, tx: &mut Tx) -> Option<bool> {
    let m = ev.mods;
    if ev.key == Key::Command(',') && !m.shift && !m.alt && !m.ctrl {
        if !tx.key_repeat() {
            s.abrir_ajustes(!s.ajustes.abierto, tx);
        }
        return Some(true);
    }
    // ⌘U pasa a Usage: lo abre su propia tecla, después de cerrar esto.
    if s.ajustes.abierto && ev.key == Key::Command('u') && !m.shift {
        s.abrir_ajustes(false, tx);
        return None;
    }
    s.ajustes.abierto.then_some(false)
}

/// Un grupo de atajos: el título, y cada cosa con sus teclas separadas por un espacio.
pub type Grupo = (&'static str, Vec<(&'static str, &'static str)>);

/// Los atajos de T4. Los de enviar dependen de lo que se eligió.
pub fn atajos(envio: Envio) -> Vec<Grupo> {
    let mandar = match envio {
        Envio::Enter => vec![("Send message", "Enter"), ("New line", "⇧ Enter")],
        Envio::ModEnterMultiline => vec![
            ("Send single-line message", "Enter"),
            ("Send multiline message", "⌘ Enter"),
            ("New line", "⇧ Enter"),
        ],
        Envio::ModEnter => vec![("Send message", "⌘ Enter"), ("New line", "Enter")],
    };
    let otra = match envio {
        Envio::Enter => "⌘ Enter",
        _ => "⇧ ⌘ Enter",
    };
    let mut chat = mandar;
    chat.extend([
        ("Queue instead of steer, or steer instead of queue", otra),
        ("Send the first queued message now", "⌃ Enter or ⇧ ⌘ Enter"),
        ("Edit the last queued message", "⌥ ↑"),
        ("Stop the agent", "Esc"),
        ("Choose model", "⇧ ⌘ M"),
        ("Choose permissions", "⇧ ⌘ A"),
        ("Find in chat", "⌘ F"),
        ("Next match", "⌘ G"),
        ("Previous match", "⇧ ⌘ G"),
    ]);
    vec![
        (
            "Threads",
            vec![
                ("New thread", "⌘ N"),
                ("New thread in this project", "⇧ ⌘ N"),
                ("Search threads", "⌘ K"),
                ("Next thread that needs you", "⇧ ⌘ U"),
                ("Previous thread", "⇧ ⌘ ["),
                ("Next thread", "⇧ ⌘ ]"),
                ("Back", "⌘ ["),
                ("Forward", "⌘ ]"),
                ("Jump to thread 1–9", "⌘ 1–9"),
                ("Pin or unpin thread", "⇧ ⌘ P"),
                ("Settle or reopen thread", "⇧ ⌘ S"),
                ("Rename thread", "F2"),
                ("Undo settle, snooze, unpin or archive", "⌘ Z"),
            ],
        ),
        ("Chat", chat),
        (
            "Panels",
            vec![
                ("Toggle sidebar", "⌘ B"),
                ("Toggle right panel", "⌥ ⌘ B"),
                ("Expand right panel", "⌥ ⌘ E"),
                ("Changes", "⌘ D"),
                ("Branches", "⌥ ⌘ G"),
                ("Browser", "⇧ ⌘ J"),
                ("New browser tab", "⌘ T"),
                ("Close tab", "⌘ W"),
                ("Usage", "⌘ U"),
                ("Settings", "⌘ ,"),
            ],
        ),
        (
            "Browser",
            vec![
                ("Address bar", "⌘ L"),
                ("Reload", "⌘ R"),
                ("Back", "⌘ ["),
                ("Forward", "⌘ ]"),
                ("Zoom in", "⌘ +"),
                ("Zoom out", "⌘ −"),
                ("Reset zoom", "⌘ 0"),
            ],
        ),
        (
            "Terminal",
            vec![
                ("Toggle terminal", "⌘ J"),
                ("New terminal", "⌘ N"),
                ("Close terminal", "⌘ W"),
                ("Previous terminal", "⇧ ⌘ ["),
                ("Next terminal", "⇧ ⌘ ]"),
                ("Clear terminal", "⌘ K"),
            ],
        ),
        (
            "Usage",
            vec![
                ("Cost", "C"),
                ("Tokens", "T"),
                ("Limits", "L"),
                ("Past 24h", "⇧ ⌘ 1"),
                ("7 days", "⇧ ⌘ 2"),
                ("30 days", "⌥ ⌘ 3"),
                ("90 days", "⌥ ⌘ 4"),
            ],
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn se_guarda_con_los_nombres_de_t3_y_lo_que_falta_es_lo_de_fabrica() {
        let p: Preferencias = serde_json::from_value(serde_json::json!({
            "notificationMode": "notifications-and-sound",
            "timestampFormat": "24-hour",
            "sendShortcut": "mod-enter-multiline",
            "colorScheme": "algo-nuevo",
        }))
        .unwrap();
        let esperado = Preferencias {
            notification_mode: Avisar::NotificationsAndSound,
            timestamp_format: Hora::Veinticuatro,
            send_shortcut: Envio::ModEnterMultiline,
            ..Preferencias::default()
        };
        assert_eq!(p, esperado);
        let ida = serde_json::to_value(&p).unwrap();
        assert_eq!(ida["notificationMode"], "notifications-and-sound");
        assert_eq!(ida["timestampFormat"], "24-hour");
        assert_eq!(serde_json::from_value::<Preferencias>(ida).unwrap(), p);
        let fabrica = serde_json::to_value(Preferencias::default()).unwrap();
        assert_eq!(fabrica["timestampFormat"], "locale");
        assert_eq!(fabrica["sendShortcut"], "enter");
    }

    #[test]
    fn enter_solo_no_manda_segun_lo_elegido() {
        let pide = |e: Envio| [e.pide_cmd("hola"), e.pide_cmd("hola\nchau")];
        assert_eq!(pide(Envio::Enter), [false, false]);
        assert_eq!(pide(Envio::ModEnterMultiline), [false, true]);
        assert_eq!(pide(Envio::ModEnter), [true, true]);
    }
}
