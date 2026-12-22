//! La ventana: barra de dirección, la página y lo que Chromium no dibuja (selects y diálogos).

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use rune::tok::{self, radius, space, type_};
use rune::{
    Align, App, AppSpec, Cursor, Cx, Drag, El, Ime, Key, KeyEvent, NativeSurface, Phase,
    PointerButton, PointerEvent, ScrollSpec, SurfaceFit, TextEdit, Tx, WheelEvent, col, el, row,
    text, text_input,
};
use t3_wire::preview::{
    Controller, Dialog, Input, KeyAction, MouseAction, MouseButton, Notice, Preview, SelectMenu,
    Tab,
};

use crate::keys;
use crate::page::{Msg, SharedWaker};

const PAGE: &str = "pagina";
const ADDRESS: &str = "direccion";
/// Los mismos tiempos que el cliente web, para no reiniciar la captura en cada paso del arrastre.
const RESIZE_EVERY: Duration = Duration::from_millis(150);
const CAP_AFTER: Duration = Duration::from_millis(300);
const PROBE_EVERY: Duration = Duration::from_millis(120);
/// Lo que acepta el servidor en un solo mensaje `text`.
const MAX_TEXT: usize = 10_000;

pub struct Browser {
    messages: Receiver<Msg>,
    waker: SharedWaker,
    surface: NativeSurface,
    preview: Option<Arc<Preview>>,
    tab: Option<Tab>,
    address: TextEdit,
    status: String,
    controller: Option<Controller>,
    dialog: Option<Dialog>,
    prompt: TextEdit,
    menu: Option<SelectMenu>,

    /// Tamaño de la página según el servidor, en px CSS.
    viewport: (f32, f32),
    /// Lo que mide el hueco en la ventana, en puntos.
    room: (f32, f32),
    room_changed: Instant,
    sent_size: (u32, u32),
    sent_size_at: Instant,
    sent_cap: (u32, u32),

    focused: bool,
    buttons: u8,
    pressed: HashMap<String, Input>,
    /// Dónde va la ventanita del método de entrada: el servidor no dice dónde está el cursor.
    caret: (f32, f32),
    preedit: String,
    /// El servidor no manda la forma del cursor. Se le pregunta si abajo hay algo para escribir.
    over_text: bool,
    probe_at: Option<(f32, f32)>,
    probed: Instant,
}

impl Browser {
    pub fn new(
        url: &str,
        surface: NativeSurface,
        messages: Receiver<Msg>,
        waker: SharedWaker,
    ) -> Browser {
        let now = Instant::now();
        Browser {
            messages,
            waker,
            surface,
            preview: None,
            tab: None,
            address: TextEdit::new(url),
            status: "Abriendo…".into(),
            controller: None,
            dialog: None,
            prompt: TextEdit::new(""),
            menu: None,
            viewport: (0.0, 0.0),
            room: (0.0, 0.0),
            room_changed: now,
            sent_size: (0, 0),
            sent_size_at: now - RESIZE_EVERY,
            sent_cap: (0, 0),
            focused: false,
            buttons: 0,
            pressed: HashMap::new(),
            caret: (0.0, 0.0),
            preedit: String::new(),
            over_text: false,
            probe_at: None,
            probed: now,
        }
    }

    pub fn ready(&self) -> bool {
        self.viewport.0 > 0.0 && self.preview.as_ref().is_some_and(|p| p.in_control())
    }

    // Lo que mira el guion sin ventana.

    pub fn describe(&self) -> String {
        format!(
            "título {:?}, página {:?}, estado {:?}",
            self.title(),
            self.viewport,
            self.status
        )
    }

    pub fn page_size(&self) -> (f32, f32) {
        self.viewport
    }

    pub fn has_menu(&self) -> bool {
        self.menu.is_some()
    }

    pub fn has_dialog(&self) -> bool {
        self.dialog.is_some()
    }

    /// El centro de una opción del select, en la página.
    pub fn menu_row(&self, index: usize) -> (f32, f32) {
        let menu = self.menu.as_ref().expect("no hay select abierto");
        (
            menu.x + 40.0,
            menu.y + menu.height + 2.0 + 4.0 + 26.0 * (index as f32 + 0.5),
        )
    }

    pub fn title(&self) -> &str {
        self.tab.as_ref().map_or("", |t| &t.nav_status.title)
    }

    pub fn send(&self, input: &Input) -> bool {
        self.preview.as_ref().is_some_and(|p| p.send(input))
    }

    /// Cuánto se achica la página al dibujarla. Solo si alguien le puso un tamaño fijo; cuando
    /// sigue a la ventana va siempre 1 a 1, también mientras llega el cuadro del tamaño nuevo.
    fn shrink(&self) -> f32 {
        if self.viewport.0 <= 0.0 || self.tab.as_ref().is_none_or(Tab::follows_size) {
            return 1.0;
        }
        (self.room.0 / self.viewport.0)
            .min(self.room.1 / self.viewport.1)
            .min(1.0)
    }

    fn to_page(&self, x: f32, y: f32) -> (f32, f32) {
        let k = self.shrink();
        (x / k, y / k)
    }

    /// Manda el tamaño nuevo de a pasos y, cuando se queda quieto, el tope del cuadro.
    fn sync_size(&mut self, tx: &mut Tx) {
        let Some(preview) = self.preview.clone() else {
            return;
        };
        let size = (self.room.0.floor() as u32, self.room.1.floor() as u32);
        if size.0 == 0 || size.1 == 0 || !preview.in_control() {
            return;
        }
        if size != self.sent_size {
            let wait = RESIZE_EVERY.saturating_sub(self.sent_size_at.elapsed());
            if wait.is_zero() {
                preview.send(&Input::Resize {
                    width: size.0,
                    height: size.1,
                });
                self.sent_size = size;
                self.sent_size_at = Instant::now();
            } else {
                tx.wake_after(wait);
            }
        }
        let scale = tx.scale();
        let cap = (
            (size.0 as f32 * scale).round() as u32,
            (size.1 as f32 * scale).round() as u32,
        );
        if cap != self.sent_cap {
            let wait = CAP_AFTER.saturating_sub(self.room_changed.elapsed());
            if wait.is_zero() {
                preview.set_frame_cap(cap.0, cap.1);
                self.sent_cap = cap;
            } else {
                tx.wake_after(wait);
            }
        }
    }

    fn sync_probe(&mut self, tx: &mut Tx) {
        if let Some((x, y)) = self.probe_at {
            let wait = PROBE_EVERY.saturating_sub(self.probed.elapsed());
            if wait.is_zero() {
                self.probe_at = None;
                self.probed = Instant::now();
                self.send(&Input::Probe { x, y });
            } else {
                tx.wake_after(wait);
            }
        }
    }

    fn mouse(
        &mut self,
        action: MouseAction,
        x: f32,
        y: f32,
        button: MouseButton,
        clicks: u32,
        tx: &Tx,
    ) {
        match action {
            MouseAction::Down => self.buttons |= button.bit(),
            MouseAction::Up => self.buttons &= !button.bit(),
            MouseAction::Move => {}
        }
        let (x, y) = self.to_page(x, y);
        self.send(&Input::Mouse {
            action,
            x,
            y,
            button,
            buttons: self.buttons,
            click_count: clicks,
            modifiers: keys::mods(tx.mods()),
        });
    }

    fn key(&mut self, event: &KeyEvent, action: KeyAction, tx: &mut Tx) -> bool {
        if let Key::Command(c) = event.key {
            if action == KeyAction::Down && self.shell_key(c, tx) {
                return true;
            }
            if c == 'v' {
                // Se pega de este lado: el portapapeles del servidor es el de otra máquina.
                if action == KeyAction::Down {
                    tx.read_clipboard(|s: &mut Browser, content, _| {
                        let chars: Vec<char> = content.text().chars().collect();
                        for part in chars.chunks(MAX_TEXT) {
                            s.send(&Input::Text {
                                text: part.iter().collect(),
                            });
                        }
                    });
                }
                return true;
            }
        }
        let Some(input) = keys::input(event, tx.physical_key(), action) else {
            return false;
        };
        let Input::Key { code, key, .. } = &input else {
            return false;
        };
        let id = if code.is_empty() { key } else { code }.clone();
        match action {
            KeyAction::Down => {
                self.send(&input);
                if matches!(event.key, Key::Command(_)) {
                    // macOS no avisa que se soltó una tecla mientras Cmd sigue apretada.
                    self.release(&input);
                } else {
                    self.pressed.insert(id, input);
                }
            }
            // Puede volver con otra letra si Mayúsculas se soltó antes: vale la que bajó.
            KeyAction::Up => {
                if let Some(down) = self.pressed.remove(&id) {
                    self.release(&down);
                }
            }
        }
        true
    }

    fn release(&self, down: &Input) {
        if let Input::Key {
            key,
            code,
            key_code,
            modifiers,
            ..
        } = down
        {
            self.send(&Input::Key {
                action: KeyAction::Up,
                key: key.clone(),
                code: code.clone(),
                key_code: *key_code,
                text: None,
                modifiers: *modifiers,
            });
        }
    }

    /// Los atajos que son de la ventana y no de la página.
    fn shell_key(&mut self, c: char, tx: &mut Tx) -> bool {
        match c {
            'l' => tx.focus(ADDRESS, false),
            'r' => {
                self.send(&Input::Reload {
                    ignore_cache: tx.mods().shift,
                });
            }
            '[' => {
                self.send(&Input::History { delta: -1 });
            }
            ']' => {
                self.send(&Input::History { delta: 1 });
            }
            _ => return false,
        }
        true
    }

    fn notice(&mut self, notice: Notice, tx: &mut Tx) {
        match notice {
            Notice::Viewport { width, height } => self.viewport = (width, height),
            Notice::Control(control) => {
                if control.dialog != self.dialog
                    && let Some(dialog) = &control.dialog
                {
                    self.prompt = TextEdit::new(dialog.default_value.as_str());
                }
                self.dialog = control.dialog;
                self.controller = Some(control.controller);
            }
            Notice::SelectMenu(menu) => self.menu = Some(menu),
            Notice::SelectMenuClosed { id } => {
                if self.menu.as_ref().is_some_and(|m| m.id == id) {
                    self.menu = None;
                }
            }
            Notice::Clipboard { text } => tx.copy(text),
            Notice::Probe { editable, .. } => self.over_text = editable,
            Notice::HostSetup { need, command } => self.status = format!("{need} {command}"),
            Notice::Unavailable { message } => self.status = message,
            Notice::Popup { .. } => self.status = "La página abrió otra pestaña".into(),
            Notice::Download { file_name, .. } => {
                self.status = format!("Descarga lista en el servidor: {file_name}");
            }
            Notice::FileChooser { .. } => {
                self.status = "La página pide un archivo (falta en la prueba)".into();
            }
            Notice::FileChooserClosed { .. }
            | Notice::Pointer { .. }
            | Notice::FrameCapSupported
            | Notice::Unknown => {}
        }
    }

    pub fn answer(&mut self, accept: bool) {
        let Some(dialog) = self.dialog.take() else {
            return;
        };
        self.send(&Input::Dialog {
            accept,
            prompt_text: (accept && dialog.kind == "prompt").then(|| self.prompt.text.to_string()),
            auth_challenge_id: dialog.auth_challenge_id,
            username: None,
            password: None,
        });
    }
}

fn poll(s: &mut Browser, _time: f64, tx: &mut Tx) -> bool {
    let mut changed = false;
    while let Ok(message) = s.messages.try_recv() {
        changed = true;
        match message {
            Msg::Connected(preview) => {
                s.preview = Some(preview);
                s.sent_size = (0, 0);
                s.sent_cap = (0, 0);
                s.status.clear();
            }
            Msg::Tab(tab) => {
                if !tab.nav_status.url.is_empty() && tx.focused() != Some(ADDRESS) {
                    s.address = TextEdit::new(tab.nav_status.url.as_str());
                }
                s.status = tab.nav_status.description.clone();
                s.tab = Some(*tab);
            }
            Msg::Notice(notice) => s.notice(notice, tx),
            Msg::Ended(retrying) => {
                s.preview = None;
                s.menu = None;
                s.dialog = None;
                s.pressed.clear();
                s.buttons = 0;
                if retrying {
                    s.status = "Se cortó. Reconectando…".into();
                } else if s.status.is_empty() {
                    s.status = "La pestaña se cerró".into();
                }
            }
            Msg::Failed(reason) => s.status = reason,
        }
    }
    s.sync_size(tx);
    s.sync_probe(tx);
    changed
}

/// El texto compuesto (´ + e, ~ + n, o un teclado japonés) llega por acá y no como tecla.
fn on_ime(s: &mut Browser, ime: &Ime, _tx: &mut Tx) -> bool {
    if !s.focused {
        return false;
    }
    match ime {
        Ime::Preedit(text, ..) => s.preedit = text.clone(),
        Ime::Commit(text) => {
            s.preedit.clear();
            s.send(&Input::Text { text: text.clone() });
        }
        _ => s.preedit.clear(),
    }
    true
}

fn button(
    key: &'static str,
    label: &'static str,
    t: tok::Theme,
    press: impl Fn(&mut Browser, &mut Tx) + 'static,
) -> El {
    row()
        .key(key)
        .role("button")
        .label(label)
        .h(26.0)
        .px(space::S2)
        .center()
        .radius(radius::MD)
        .hover_fill(t.hover)
        .on_press(press)
        .child(text(label).font(type_::BODY).color(t.text))
}

fn bar(s: &Browser, t: tok::Theme) -> El {
    let (back, forward) = s
        .tab
        .as_ref()
        .map_or((false, false), |t| (t.can_go_back, t.can_go_forward));
    row()
        .h(40.0)
        .w_full()
        .px(space::S2)
        .gap(space::S1)
        .center_y()
        .child(
            button("atras", "←", t, |s, _| {
                s.send(&Input::History { delta: -1 });
            })
            .disabled(!back),
        )
        .child(
            button("adelante", "→", t, |s, _| {
                s.send(&Input::History { delta: 1 });
            })
            .disabled(!forward),
        )
        .child(button("recargar", "↻", t, |s, _| {
            s.send(&Input::Reload {
                ignore_cache: false,
            });
        }))
        .child(
            row()
                .grow(1.0)
                .h(28.0)
                .px(space::S3)
                .center_y()
                .radius(radius::MD)
                .fill(t.card)
                .border(1.0, t.card_border)
                .child(
                    text_input(&s.address, type_::BODY)
                        .key(ADDRESS)
                        .label("Dirección")
                        .single_line()
                        .grow(1.0)
                        .color(t.text)
                        .on_edit(|s: &mut Browser| &mut s.address)
                        .on_submit(|s: &mut Browser, tx| {
                            let url = s.address.text.trim();
                            let url = if url.contains("://") {
                                url.to_owned()
                            } else {
                                format!("http://{url}")
                            };
                            s.send(&Input::Navigate { url });
                            tx.focus(PAGE, false);
                        }),
                ),
        )
        .child(
            text(s.status.clone())
                .font(type_::LABEL)
                .color(t.text_secondary),
        )
}

fn page(s: &Browser) -> El {
    let k = s.shrink();
    let image = el()
        .absolute(0.0, 0.0)
        .size(s.viewport.0 * k, s.viewport.1 * k)
        // El cuadro en movimiento llega a la mitad de resolución: hay que estirarlo, así que nada
        // de `surface_unscaled`. Con el tamaño justo cada píxel cae en uno de la pantalla.
        .native_surface(&s.surface, SurfaceFit::Fill)
        .surface_anchor(Align::Start, Align::Start);
    let caret = s.focused.then(|| {
        el().key("ime")
            .absolute(s.caret.0, s.caret.1)
            .size(2.0, 18.0)
            .a11y_hidden()
            .ime_cursor()
    });
    el().key(PAGE)
        .grow(1.0)
        .min_h(0.0)
        .w_full()
        .clip_rounded(0.0)
        .focusable(true)
        .cursor(if s.over_text {
            Cursor::Text
        } else {
            Cursor::Default
        })
        .pointer_buttons([PointerButton::Middle])
        .child(image)
        .children(caret)
        .on_layout_tx(|s: &mut Browser, [_, _, w, h], tx| {
            if s.room != (w, h) {
                s.room = (w, h);
                s.room_changed = Instant::now();
                s.sync_size(tx);
            }
        })
        .on_focus_change(|s: &mut Browser, focused: bool, _| {
            s.focused = focused;
            if !focused {
                s.preedit.clear();
                for down in std::mem::take(&mut s.pressed).into_values() {
                    s.release(&down);
                }
            }
        })
        .on_pointer_move_local(|s: &mut Browser, p: PointerEvent, tx| {
            if s.buttons == 0 {
                s.mouse(MouseAction::Move, p.x, p.y, MouseButton::None, 0, tx);
                s.probe_at = Some(s.to_page(p.x, p.y));
                s.sync_probe(tx);
            }
            tx.live_only();
        })
        .on_drag(|s: &mut Browser, d: &mut Drag, tx| {
            let button = match tx.button() {
                PointerButton::Middle => MouseButton::Middle,
                _ => MouseButton::Left,
            };
            let action = match d.phase {
                Phase::Down => MouseAction::Down,
                Phase::Move => MouseAction::Move,
                Phase::Up => MouseAction::Up,
            };
            if d.phase == Phase::Down {
                s.caret = (d.x, d.y);
                s.menu = None;
            } else {
                tx.live_only();
            }
            s.mouse(action, d.x, d.y, button, d.clicks, tx);
        })
        .on_secondary_press_local(|s: &mut Browser, p: PointerEvent, tx| {
            s.mouse(MouseAction::Down, p.x, p.y, MouseButton::Right, 1, tx);
            s.mouse(MouseAction::Up, p.x, p.y, MouseButton::Right, 1, tx);
        })
        .on_wheel(|s: &mut Browser, w: WheelEvent, tx| {
            // La inercia de macOS llega como más eventos iguales, así que sale sola. Rune cuenta
            // hacia dónde va el contenido; el DOM, hacia dónde va la vista.
            if w.dx != 0.0 || w.dy != 0.0 {
                let (x, y) = s.to_page(w.x, w.y);
                s.send(&Input::Wheel {
                    x,
                    y,
                    delta_x: -w.dx,
                    delta_y: -w.dy,
                    modifiers: keys::mods(w.mods),
                });
            }
            tx.live_only();
            true
        })
        .on_key(|s: &mut Browser, ev: &KeyEvent, tx| s.key(ev, KeyAction::Down, tx))
        .on_key_up(|s: &mut Browser, ev: &KeyEvent, tx| s.key(ev, KeyAction::Up, tx))
}

fn select_menu(menu: &SelectMenu, k: f32, room: (f32, f32), t: tok::Theme) -> El {
    let rows = menu.options.iter().enumerate().map(|(index, option)| {
        let selected = index as i64 == menu.selected_index;
        row()
            .key(format!("opcion-{index}"))
            .role("option")
            .h(26.0)
            .px(space::S3)
            .center_y()
            .radius(radius::MD)
            .fill(if selected { t.press } else { t.card })
            .hover_fill(t.hover)
            .disabled(option.disabled)
            .on_press(move |s: &mut Browser, _: &mut Tx| {
                if let Some(menu) = s.menu.take() {
                    s.send(&Input::SelectMenu { id: menu.id, index });
                }
            })
            .child(
                text(option.label.clone())
                    .font(type_::BODY)
                    .color(if option.disabled {
                        t.text_secondary
                    } else {
                        t.text
                    }),
            )
    });
    let height = (menu.options.len() as f32 * 26.0 + 8.0).min(260.0);
    let below = (menu.y + menu.height) * k + 2.0;
    let y = if below + height > room.1 {
        (menu.y * k - height - 2.0).max(0.0)
    } else {
        below
    };
    card(t)
        .key("menu-select")
        .absolute(menu.x * k, y)
        .w((menu.width * k).max(120.0))
        .h(height)
        .padding(4.0)
        .scroll(ScrollSpec::default())
        .children(rows)
}

fn card(t: tok::Theme) -> El {
    col()
        .radius(radius::MD)
        .fill(t.card)
        .border(1.0, t.card_border)
}

fn dialog(s: &Browser, dialog: &Dialog, t: tok::Theme) -> El {
    let message = if dialog.kind == "auth" {
        format!("{} (usuario y clave: falta en la prueba)", dialog.message)
    } else {
        dialog.message.clone()
    };
    let mut content = card(t)
        .w(360.0)
        .padding(space::S3)
        .gap(space::S3)
        .child(text(message).font(type_::BODY).color(t.text));
    if dialog.kind == "prompt" {
        content = content.child(
            text_input(&s.prompt, type_::BODY)
                .key("respuesta")
                .label("Respuesta")
                .single_line()
                .color(t.text)
                .on_edit(|s: &mut Browser| &mut s.prompt)
                .on_submit(|s: &mut Browser, _| s.answer(true)),
        );
    }
    let mut actions = row().gap(space::S2);
    if dialog.kind != "alert" {
        actions = actions.child(button("cancelar", "Cancelar", t, |s, _| s.answer(false)));
    }
    if dialog.kind != "auth" {
        actions = actions.child(button("aceptar", "Aceptar", t, |s, _| s.answer(true)));
    }
    el().key("dialogo")
        .absolute(0.0, 0.0)
        .size(s.room.0, s.room.1)
        .center()
        .child(content.child(actions))
}

fn view(s: &Browser, cx: &mut Cx<Browser>) -> El {
    let t = tok::theme(cx.system_dark());
    let mut stage = col().grow(1.0).min_h(0.0).w_full().child(page(s));
    if let Some(menu) = &s.menu {
        stage = stage.child(select_menu(menu, s.shrink(), s.room, t));
    }
    if !s.preedit.is_empty() {
        // Lo que se está componiendo no viaja: el protocolo solo lleva el texto terminado.
        stage = stage.child(
            card(t)
                .key("composicion")
                .absolute(s.caret.0, s.caret.1 + 14.0)
                .px(space::S2)
                .child(text(s.preedit.clone()).font(type_::BODY).color(t.text)),
        );
    }
    if let Some(d) = &s.dialog {
        stage = stage.child(dialog(s, d, t));
    }
    let taken = matches!(
        s.controller,
        Some(Controller::Agent | Controller::AnotherViewer)
    );
    if taken {
        stage = stage.child(
            card(t)
                .key("control")
                .absolute(space::S3, space::S3)
                .child(button(
                    "tomar",
                    "La está usando otro. Tomar el control",
                    t,
                    |s, _| {
                        s.send(&Input::TakeControl);
                    },
                )),
        );
    }
    col().fill(t.bg).child(bar(s, t)).child(stage)
}

pub fn app(size: (f32, f32), init: impl FnOnce() -> Browser + 'static) -> App<Browser> {
    AppSpec {
        min_size: Some((320.0, 240.0)),
        setup: Some(|s: &mut Browser, waker| {
            s.surface.set_waker(waker.clone());
            *s.waker.lock().unwrap() = Some(waker);
        }),
        poll: Some(poll),
        ..AppSpec::new(
            "T4 · navegador",
            size,
            || unreachable!("usa with_init"),
            view,
        )
    }
    .with_init(init)
    .on_ime(on_ime)
}
