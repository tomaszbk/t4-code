//! La mitad derecha: encabezado, hilo y compositor, como `apps/web/src/components/chat/` de T3.

use opencode_kit::model::{ModelRef, Transcript};
use rune::{Cursor, El, Tx, col, el, icon, row, spacer, text};
use rune_knobs::Knobs;
use session_view::detail::Detail;
use session_view::turn_diff::State;
use session_view::working::Waiting;
use session_view::{ScriptFileFallback, TimelineHost};
use t3_state::Phase;
use t3_state::sidebar::{Connection, Row};
use t3_transcript::Hilo;

use crate::app::App;
use crate::barra::{abrir_url, boton, enlaces, insignia};
use crate::formato::una_linea;
use crate::iconos as i;
use crate::panel::boton_panel;
use crate::tema::{Tema, chico, letra, sm};

/// La columna del hilo (`max-w-3xl` con sus márgenes) y el compositor.
const COLUMNA: f32 = 736.0;

impl TimelineHost for App {
    fn knobs(&self) -> &Knobs {
        &self.knobs
    }
    fn clock(&self) -> f64 {
        self.reloj
    }
    fn now_ms(&self) -> i64 {
        self.ahora_ms()
    }
    fn active_session_id(&self) -> Option<&str> {
        self.activo.as_ref().map(|k| &*k.thread)
    }
    fn transcript(&self, session: &str) -> Option<&Transcript> {
        self.de_sesion(session)?.hilo.as_ref().map(Hilo::transcript)
    }
    fn transcript_version(&self, session: &str) -> Option<u64> {
        self.de_sesion(session)?.hilo.as_ref().map(Hilo::version)
    }
    fn transcript_changed_from(&self, session: &str, since: u64) -> Option<usize> {
        self.de_sesion(session)?.hilo.as_ref()?.cambio_desde(since)
    }
    /// Dos servidores pueden tener un hilo con el mismo id.
    fn transcript_source_id(&self) -> u64 {
        use std::hash::{DefaultHasher, Hash, Hasher};
        let mut h = DefaultHasher::new();
        self.activo.as_ref().map(|k| &k.environment).hash(&mut h);
        h.finish()
    }
    fn is_session_live(&self, session: &str) -> bool {
        self.de_sesion(session).is_some_and(|a| a.trabajando())
    }
    fn session_waiting(&self, session: &str) -> Option<Waiting> {
        let items = &self
            .de_sesion(session)?
            .proyeccion
            .as_ref()?
            .visible_turn_items;
        // Lo que espera respuesta es siempre de lo último.
        items.iter().rev().take(20).find_map(|v| {
            match (v.item["type"].as_str()?, v.item["status"].as_str()?) {
                ("approval_request", "pending" | "running" | "waiting") => Some(Waiting::Approval),
                ("user_input_request", "pending" | "running" | "waiting") => Some(Waiting::Answer),
                _ => None,
            }
        })
    }
    fn session_directory(&self, session: &str) -> Option<&str> {
        self.de_sesion(session)
            .map(|a| a.carpeta.as_str())
            .filter(|c| !c.is_empty())
    }
    fn timeline_detail(&self) -> Detail {
        self.detalle
    }
    /// Hace que los archivos de `execute` se dibujen como filas, que es como llegan los cambios de
    /// T3 sin su diff.
    fn full_codemode(&self, _: &str) -> bool {
        true
    }
    fn flatten_code_mode(&self) -> bool {
        true
    }
    fn turn_diffs(&self) -> bool {
        true
    }
    fn turn_diff(&self, session: &str, from: &str) -> State<'_> {
        self.de_sesion(session)
            .map_or(State::Failed, |a| a.diff(from))
    }
    fn retry_turn_diff(&mut self, session: &str, from: &str) {
        if let Some(a) = self.de_sesion_mut(session) {
            a.repetir_diff(from);
        }
    }
    fn script_file_fallback(
        &self,
        session: &str,
        msg: &str,
        _: &str,
        cargar: bool,
    ) -> ScriptFileFallback<'_> {
        let Some(a) = self.de_sesion(session) else {
            return ScriptFileFallback::Missing;
        };
        if cargar {
            a.pedir_item(msg);
        }
        match a.pidiendo(msg) {
            None => ScriptFileFallback::Unloaded,
            Some(true) => ScriptFileFallback::Loading,
            Some(false) => ScriptFileFallback::Missing,
        }
    }
    fn script_file_version(&self, session: &str) -> u64 {
        self.de_sesion(session).map_or(0, |a| a.version_pedidos())
    }
    fn more_above(&self, session: &str) -> bool {
        self.de_sesion(session).is_some_and(|a| a.hay_vieja)
    }
    fn loading_older(&self, session: &str) -> bool {
        self.de_sesion(session).is_some_and(|a| a.cargando_vieja)
    }
    fn on_timeline_near_top(&mut self, session: &str, near: bool) -> bool {
        near && self
            .de_sesion_mut(session)
            .is_some_and(|a| a.cargar_vieja())
    }
    /// El texto va 4 puntos más adentro que el compositor.
    fn content_width(&self) -> f32 {
        COLUMNA - 8.0
    }
    fn wrap_code_blocks(&self) -> bool {
        true
    }
    fn code_wrap_overrides(&self) -> Option<&std::collections::HashMap<String, bool>> {
        Some(&self.envolver)
    }
    fn set_code_wrap_override(&mut self, bloque: String, valor: Option<bool>) {
        match valor {
            Some(v) => self.envolver.insert(bloque, v),
            None => self.envolver.remove(&bloque),
        };
    }
    fn model_name(&self, m: &ModelRef) -> String {
        m.display()
    }
    fn can_open_subagent(&self) -> bool {
        false
    }
    fn open_external(&mut self, url: &str, tx: &mut Tx) {
        abrir_url(url, tx);
    }
    fn open_link(&mut self, url: &str, tx: &mut Tx) {
        self.abrir_enlace(url, tx);
    }
    session_view::delegate_view_state!(vista);
}

fn encabezado(s: &App, fila: Option<&Row>, luces: f32) -> El {
    let t = s.tema();
    let c = &t.c;
    let oculta = s.barra.oculta;
    let mut l = row()
        .key("encabezado")
        .w_full()
        .h(52.0)
        .pl(if oculta { 10.0 + luces } else { 20.0 })
        .pr(20.0)
        .gap(6.0)
        .center_y()
        .window_drag();
    if oculta {
        l = l.child(
            boton("desplegar-barra", &i::DESPLEGAR, "Show sidebar", t)
                .on_press(|s: &mut App, tx: &mut Tx| s.mostrar_barra(true, tx)),
        );
    }
    let Some(r) = fila else {
        // Todavía no llegó la barra, pero la copia del hilo ya dice cómo se llama.
        let titulo = s
            .abierto()
            .and_then(|a| a.proyeccion.as_ref()?.thread["title"].as_str());
        return l.children(titulo.map(|t| {
            text(una_linea(t))
                .font(sm(500.0))
                .color(c.foreground)
                .truncate()
                .shrink()
                .min_w(0.0)
        }));
    };
    l = l
        .child(insignia(&r.project, 14.0, t))
        .child(
            text(r.project.clone())
                .font(sm(500.0))
                .color(c.muted_foreground)
                .truncate(),
        )
        .child(text("/").font(sm(400.0)).color(c.muted_foreground).px(6.0))
        .child(
            text(una_linea(&r.title))
                .key("titulo-hilo")
                .role("heading")
                .font(sm(500.0))
                .color(c.foreground)
                .truncate()
                .shrink()
                .min_w(0.0),
        )
        .child(spacer());
    if let Some(b) = &r.branch {
        l = l.child(
            row()
                .key("rama")
                .gap(4.0)
                .center_y()
                .shrink()
                .min_w(0.0)
                .help(
                    r.worktree
                        .clone()
                        .unwrap_or_else(|| "Local checkout".into()),
                )
                .child(icon(&i::RAMA, 14.0).color(c.muted_foreground))
                .child(
                    chico(b.clone(), 400.0)
                        .color(c.muted_foreground)
                        .truncate()
                        .shrink()
                        .min_w(0.0),
                ),
        );
    }
    l.child(row().gap(8.0).pl(6.0).children(enlaces(r, t)))
        .children((!s.panel_abierto()).then(|| boton_panel(s, t)))
}

/// Dibujado como el de T3, sin función: escribir es la fase 2.
fn compositor(modelo: Option<(&str, Option<&str>)>, t: &Tema) -> El {
    let c = &t.c;
    let tenue = c.muted_foreground;
    let mut abajo = row()
        .w_full()
        .h(32.0)
        .gap(12.0)
        .center_y()
        .child(
            el().w(28.0)
                .h(28.0)
                .center()
                .child(icon(&i::ADJUNTAR, 16.0).color(tenue)),
        )
        .child(spacer());
    if let Some((nombre, proveedor)) = modelo {
        let dibujo = proveedor.map(|p| i::proveedor(p).unwrap_or(&i::AGENTE));
        abajo = abajo.child(
            row()
                .gap(6.0)
                .center_y()
                .children(dibujo.map(|d| icon(d, 16.0).color(c.foreground.alpha(0.8))))
                .child(
                    text(nombre.to_owned())
                        .font(sm(500.0))
                        .color(c.foreground.alpha(0.8)),
                ),
        );
    }
    let caja = col()
        .key("compositor")
        .role("textbox")
        .label("Message (writing is not available yet)")
        .help("Read-only for now: writing is not available yet")
        .disabled(true)
        .no_disabled_cursor()
        .w_full()
        .max_w(COLUMNA)
        .h(112.0)
        .radius(16.0)
        .fill(t.compositor)
        .border(1.0, c.border)
        .px(9.0)
        .pt(16.0)
        .pb(9.0)
        .child(
            text("Ask anything. @ files, $ skills, / commands")
                .font(letra(14.0, 22.75, 400.0))
                .color(tenue)
                .px(7.0),
        )
        .child(spacer())
        .child(
            abajo
                .child(icon(&i::MICROFONO, 16.0).color(tenue).mr(2.0))
                .child(
                    el().w(32.0)
                        .h(32.0)
                        .radius(16.0)
                        .center()
                        .fill(c.foreground.alpha(0.12))
                        .child(icon(&i::ENVIAR, 16.0).color(tenue)),
                ),
        );
    row()
        .w_full()
        .px(20.0)
        .pb(20.0)
        .pt(4.0)
        .justify_center()
        .child(caja)
}

/// Un cartel en el medio, cuando no hay hilo para mostrar.
fn cartel(
    clave: &'static str,
    dibujo: &'static rune::Icon,
    titulo: &str,
    detalle: &str,
    mas: Option<El>,
    t: &Tema,
) -> El {
    let c = &t.c;
    col()
        .key(clave)
        .grow(1.0)
        .w_full()
        .center()
        .gap(6.0)
        .px(32.0)
        .child(icon(dibujo, 24.0).color(c.muted_foreground.alpha(0.6)))
        .child(
            text(titulo.to_owned())
                .font(sm(500.0))
                .color(c.foreground)
                .mt(6.0),
        )
        .child(
            text(detalle.to_owned())
                .font(sm(400.0))
                .color(c.muted_foreground)
                .max_w(420.0),
        )
        .children(mas)
}

fn reintentar(t: &Tema) -> El {
    row()
        .key("reintentar")
        .role("button")
        .label("Try again")
        .mt(8.0)
        .h(32.0)
        .px(12.0)
        .gap(6.0)
        .radius(8.0)
        .center_y()
        .border(1.0, t.c.input)
        .cursor(Cursor::Pointer)
        .hover_fill(t.c.accent)
        .on_press(|s: &mut App, tx: &mut Tx| s.reintentar(tx))
        .child(icon(&i::REINTENTAR, 14.0).color(t.c.foreground))
        .child(text("Try again").font(sm(500.0)).color(t.c.foreground))
}

/// Renglones grises mientras llega un hilo que no tiene copia.
fn esperando(t: &Tema) -> El {
    let raya = |ancho: f32| el().w(ancho).h(12.0).radius(6.0).fill(t.c.accent);
    let bloque =
        |a: f32, b: f32, c: f32| col().gap(12.0).child(raya(a)).child(raya(b)).child(raya(c));
    row()
        .key("cargando")
        .role("status")
        .label("Loading thread")
        .grow(1.0)
        .w_full()
        .justify_center()
        .px(20.0)
        .child(
            col()
                .w_full()
                .max_w(COLUMNA - 40.0)
                .pt(40.0)
                .gap(32.0)
                .child(
                    row()
                        .w_full()
                        .child(spacer())
                        .child(el().w(260.0).h(44.0).radius(16.0).fill(t.c.message_surface)),
                )
                .child(bloque(420.0, 560.0, 340.0))
                .child(bloque(500.0, 300.0, 460.0)),
        )
}

/// Un aviso finito arriba del compositor: lo que se ve puede estar atrasado.
fn aviso(dibujo: &'static rune::Icon, dice: String, t: &Tema) -> El {
    row().w_full().justify_center().child(
        row()
            .key("aviso")
            .role("status")
            .h(28.0)
            .px(10.0)
            .gap(6.0)
            .radius(14.0)
            .center_y()
            .fill(t.c.warning_surface)
            .child(icon(dibujo, 14.0).color(t.c.warning_foreground))
            .child(
                chico(dice, 500.0)
                    .color(t.c.warning_foreground)
                    .truncate()
                    .shrink()
                    .min_w(0.0),
            ),
    )
}

pub fn ver(s: &App, luces: f32) -> El {
    let t = s.tema();
    let c = &t.c;
    let fila = s.activo.as_ref().and_then(|k| s.barra.fila_de(k));
    let marco = col()
        .key("chat")
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .h_full()
        .fill(c.background)
        .child(encabezado(s, fila.map(|r| &**r), luces));
    let Some(a) = s.abierto() else {
        let (dibujo, titulo, detalle) = s.sin_hilo();
        return marco.child(cartel("sin-hilo", dibujo, titulo, &detalle, None, t));
    };
    let entorno = s
        .barra
        .lado
        .environments
        .iter()
        .find(|e| e.id == a.key.environment);
    let cortado = entorno.and_then(|e| match &e.link {
        Connection::Reconnecting | Connection::Cached => Some(None),
        Connection::Offline(por) => Some(Some(por.as_str())),
        _ => None,
    });
    let cuerpo = match (&a.hilo, a.fase) {
        (_, Phase::Missing | Phase::Deleted) => cartel(
            "hilo-borrado",
            &i::MENSAJE,
            "This thread is not on the server",
            "It may have been deleted. Pick another one from the sidebar.",
            None,
            t,
        ),
        (Some(h), _) if h.transcript().messages.is_empty() && !a.trabajando() => cartel(
            "hilo-vacio",
            &i::MENSAJE,
            "No messages yet",
            "This thread has not started.",
            None,
            t,
        ),
        // Falta la parte donde se había quedado leyendo.
        (Some(_), _) if s.vista.ends.due(&a.key.thread) => esperando(t),
        (Some(h), _) => session_view::read_only(s, &t.pal, &a.key.thread, Some(h.transcript())),
        (None, _) if a.error.is_some() || cortado.is_some() => {
            let detalle = match (&a.error, cortado) {
                (Some(e), _) => e.clone(),
                (None, Some(Some(por))) => por.to_owned(),
                _ => "The server is not reachable and there is no saved copy of this thread."
                    .to_owned(),
            };
            cartel(
                "error-hilo",
                &i::ALERTA,
                "Could not open this thread",
                &detalle,
                Some(reintentar(t)),
                t,
            )
        }
        _ => esperando(t),
    };
    let abajo = match (&a.hilo, cortado, &a.error) {
        (Some(_), Some(_), _) => Some(aviso(
            &i::SIN_CONEXION,
            "Not connected. Showing the last saved copy.".into(),
            t,
        )),
        (Some(_), None, Some(e)) => Some(aviso(&i::ALERTA, format!("Not up to date: {e}"), t)),
        _ => None,
    };
    let modelo = fila.and_then(|r| {
        Some((
            s.nombre_modelo(r.model.as_deref()?),
            r.providers.last().map(String::as_str),
        ))
    });
    marco
        .child(
            col()
                .key("hilo")
                .grow(1.0)
                .shrink()
                .min_h(0.0)
                .w_full()
                .child(cuerpo),
        )
        .children(abajo)
        .child(compositor(
            modelo.as_ref().map(|(n, p)| (n.as_str(), *p)),
            t,
        ))
}
