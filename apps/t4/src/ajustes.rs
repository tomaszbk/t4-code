//! Los ajustes de esta app: qué se puede elegir, cómo se guarda y a qué le cambia algo.
//!
//! Los nombres y los textos son los de `packages/contracts/src/settings.ts` y
//! `apps/web/src/components/settings/` de T3 Code (MIT). Acá están los que son de cada equipo; los
//! que guarda el servidor, en [`crate::ajustes_servidor`].

use rune::{Key, KeyEvent, Tx};
use serde::{Deserialize, Serialize};
use t3_actions::Delivery;
use t3_state::shell::list;
use t3_state::sidebar::ThreadKey;

use crate::ajustes_servidor::DelServidor;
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

/// `followUpBehavior`: qué pasa con lo que se manda mientras el agente trabaja.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Seguir {
    Queue,
    #[default]
    #[serde(other)]
    Steer,
}

impl Seguir {
    pub fn entrega(self) -> Delivery {
        match self {
            Self::Queue => Delivery::Queue,
            Self::Steer => Delivery::Steer,
        }
    }
}

impl Elegible for Seguir {
    const TODAS: &'static [Self] = &[Self::Queue, Self::Steer];
    fn dice(self) -> &'static str {
        match self {
            Self::Queue => "Queue",
            Self::Steer => "Steer",
        }
    }
}

/// `browserSearchEngine`, sin el que se escribe a mano.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Buscador {
    Google,
    Bing,
    Brave,
    Kagi,
    Ecosia,
    #[default]
    #[serde(other)]
    Duckduckgo,
}

impl Buscador {
    /// Lo que va antes de lo que se busca.
    pub fn url(self) -> &'static str {
        match self {
            Self::Duckduckgo => "https://duckduckgo.com/?q=",
            Self::Google => "https://www.google.com/search?q=",
            Self::Bing => "https://www.bing.com/search?q=",
            Self::Brave => "https://search.brave.com/search?q=",
            Self::Kagi => "https://kagi.com/search?q=",
            Self::Ecosia => "https://www.ecosia.org/search?q=",
        }
    }
}

impl Elegible for Buscador {
    const TODAS: &'static [Self] = &[
        Self::Duckduckgo,
        Self::Google,
        Self::Bing,
        Self::Brave,
        Self::Kagi,
        Self::Ecosia,
    ];
    fn dice(self) -> &'static str {
        match self {
            Self::Duckduckgo => "DuckDuckGo",
            Self::Google => "Google",
            Self::Bing => "Bing",
            Self::Brave => "Brave Search",
            Self::Kagi => "Kagi",
            Self::Ecosia => "Ecosia",
        }
    }
}

/// `fontSizeTerminal`.
pub const LETRAS_DE_TERMINAL: std::ops::RangeInclusive<u8> = 10..=20;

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
    pub confirm_thread_archive: bool,
    pub follow_up_behavior: Seguir,
    pub show_skills_in_slash_menu: bool,
    pub browser_search_engine: Buscador,
    pub font_size_terminal: u8,
    pub diff_files_collapsed: bool,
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
            confirm_thread_archive: false,
            follow_up_behavior: Seguir::Steer,
            show_skills_in_slash_menu: true,
            browser_search_engine: Buscador::Duckduckgo,
            font_size_terminal: crate::terminales::TAMANO as u8,
            diff_files_collapsed: true,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Pagina {
    #[default]
    General,
    Appearance,
    Chat,
    Diffs,
    Keybindings,
    Providers,
    Threads,
    Browser,
    SourceControl,
    Worktrees,
    Maintenance,
    About,
}

impl Pagina {
    pub const TODAS: [Self; 12] = [
        Self::General,
        Self::Appearance,
        Self::Chat,
        Self::Diffs,
        Self::Keybindings,
        Self::Providers,
        Self::Threads,
        Self::Browser,
        Self::SourceControl,
        Self::Worktrees,
        Self::Maintenance,
        Self::About,
    ];

    pub fn dice(self) -> &'static str {
        match self {
            Self::General => "General",
            Self::Appearance => "Appearance",
            Self::Chat => "Chat",
            Self::Diffs => "Diffs",
            Self::Providers => "Providers",
            Self::Threads => "Threads",
            Self::Browser => "Browser",
            Self::SourceControl => "Source control",
            Self::Worktrees => "Worktrees",
            Self::Maintenance => "Maintenance",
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
    Seguir,
    Buscador,
    Letra,
    Disposicion,
    Archivos,
    Enlaces,
    /// De qué servidor.
    Servidor,
    /// Una de [`crate::ajustes_servidor::FILAS`].
    Fila(usize),
    /// Un campo del proveedor elegido.
    Campo(&'static str),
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
    pub servidor: DelServidor,
    pub prov: crate::proveedores::Proveedores,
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
            servidor: DelServidor::default(),
            prov: Default::default(),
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
            (
                self.confirm_thread_archive != f.confirm_thread_archive,
                "Archive confirmation",
            ),
            (
                self.follow_up_behavior != f.follow_up_behavior,
                "Follow-up behavior",
            ),
            (
                self.show_skills_in_slash_menu != f.show_skills_in_slash_menu,
                "Show skills in slash menu",
            ),
            (
                self.browser_search_engine != f.browser_search_engine,
                "Search engine",
            ),
            (
                self.font_size_terminal != f.font_size_terminal,
                "Terminal font size",
            ),
            (
                self.diff_files_collapsed != f.diff_files_collapsed,
                "Default diff file state",
            ),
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
        tx.instant();
        if !abrir {
            self.dejar_proveedores();
        }
        self.ajustes.abierto = abrir;
        self.ajustes.lista = None;
        self.ajustes.restaurando = false;
        self.ajustes.servidor.falla = None;
        if abrir {
            self.abrir_uso(false, tx);
            self.mirar_reloj_del_sistema();
            // Sin un hilo abierto nadie le pidió la configuración a su servidor.
            for (id, enlace) in &self.enlaces {
                self.comp.reconectar(id, enlace);
            }
            self.asegurar_campos();
            tx.blur();
        }
    }

    pub fn mirar_reloj_del_sistema(&mut self) {
        if !rune::is_headless() {
            self.ajustes.doce_del_sistema = crate::formato::doce_en_el_sistema();
        }
    }

    pub fn ver_ajustes(&mut self, pagina: Pagina, tx: &mut Tx) {
        tx.instant();
        self.dejar_proveedores();
        self.ajustes.pagina = pagina;
        self.ajustes.lista = None;
        self.asegurar_campos();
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
        let pref = &self.ajustes.pref;
        let letra = pref
            .font_size_terminal
            .clamp(*LETRAS_DE_TERMINAL.start(), *LETRAS_DE_TERMINAL.end());
        self.knobs = crate::terminales::letra(letra.into());
        self.comp.seguir = pref.follow_up_behavior.entrega();
        self.cambios.de_entrada_abiertos(!pref.diff_files_collapsed);
        if !self.ajustes.pref.in_app_notifications_enabled
            && !self.ajustes.pref.notification_mode.avisa()
        {
            self.avisos.carteles.clear();
        }
    }

    pub fn responder_restaurar(&mut self, si: bool, tx: &mut Tx) {
        self.ajustes.restaurando = false;
        if si {
            let de_fabrica = crate::cambios::Ajustes::default();
            let c = &mut self.cambios.ajustes;
            c.partido = de_fabrica.partido;
            c.sin_ajuste = de_fabrica.sin_ajuste;
            c.con_espacios = de_fabrica.con_espacios;
            self.cambios.poner_vista();
            self.nav.enlaces_adentro = false;
            self.preferir(|p| *p = Preferencias::default(), tx);
        }
    }

    pub fn escape_en_ajustes(&mut self, tx: &mut Tx) {
        if self.ajustes.lista.take().is_some() || tx.key_repeat() {
            return;
        }
        // Lo que se abrió adentro de la página va primero.
        if self.ajustes.prov.agregar.is_some() {
            self.abrir_agregar(false, tx);
        } else if self.ajustes.prov.propio.is_some() {
            self.escribir_modelo(false, tx);
        } else {
            self.abrir_ajustes(false, tx);
        }
    }

    /// Lo que pide la persona. Si eligió que se le pregunte antes, primero se pregunta.
    pub fn pedir_con(&mut self, key: &ThreadKey, accion: Accion) {
        if accion == Accion::Desfijar && self.ajustes.pref.confirm_thread_unpin {
            self.acciones.desfijar = Some(key.clone());
            return;
        }
        if accion == Accion::Archivar && self.ajustes.pref.confirm_thread_archive {
            self.acciones.archivar = Some(key.clone());
            return;
        }
        self.hacer_con(key, accion);
    }

    /// Todo lo que no está como viene, también lo que se cambia desde Changes y el navegador.
    pub fn ajustes_cambiados(&self) -> Vec<&'static str> {
        let c = &self.cambios.ajustes;
        let de_otros = [
            (c.partido, "Diff layout"),
            (c.sin_ajuste, "Word wrap"),
            (c.con_espacios, "Hide whitespace changes"),
            (self.nav.enlaces_adentro, "Open links in"),
        ];
        let mut todos = self.ajustes.pref.cambiados();
        todos.extend(de_otros.into_iter().filter(|c| c.0).map(|c| c.1));
        todos
    }

    pub fn responder_archivar(&mut self, si: bool, tx: &mut Tx) {
        if let Some(key) = self.acciones.archivar.take().filter(|_| si) {
            self.hacer_con(&key, Accion::Archivar);
        }
        tx.focus(crate::barra::LISTA, false);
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
