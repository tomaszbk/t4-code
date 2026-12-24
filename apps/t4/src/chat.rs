//! La mitad derecha: encabezado, hilo y compositor, como `apps/web/src/components/chat/` de T3.

use std::ops::Range;

use opencode_kit::model::{Assistant, ModelRef, ToolStatus, Transcript};
use rune::{Cursor, El, PointerPress, TextHighlight, Tx, col, el, icon, row, spacer, text};
use rune_knobs::Knobs;
use session_view::detail::Detail;
use session_view::palette::Pal;
use session_view::subagent_card::{Run, State as Va};
use session_view::working::Waiting;
use session_view::{ScriptFileFallback, TimelineHost};
use t3_state::Phase;
use t3_state::shell::time;
use t3_state::sidebar::{Connection, Row};
use t3_transcript::Hilo;

use crate::app::App;
use crate::archivos;
use crate::barra::{abrir_url, boton, boton_con, insignia};
use crate::barra_acciones_ver::campo_de_nombre;
use crate::devices_ver::boton_texto;
use crate::formato::{hora, una_linea};
use crate::iconos as i;
use crate::panel::boton_panel;
use crate::tema::{Tema, chico, sm, xs};

/// Un turno que falló, como en T3: qué pasó, el motivo y la hora.
fn error_del_proveedor(paso: &Assistant, doce: bool, t: &Tema) -> Option<El> {
    let falla = paso.failure()?;
    let titulo = falla.body.as_deref()?.to_owned();
    if !falla.kind.starts_with("t3.") {
        return None;
    }
    let c = &t.c;
    let cuando = paso.completed.unwrap_or(paso.created);
    let arriba = row()
        .w_full()
        .gap(10.0)
        .center_y()
        .child(
            icon(&i::ERROR, 16.0)
                .color(c.error_foreground)
                .shrink_by(0.0),
        )
        .child(
            text(titulo)
                .font(sm(500.0))
                .color(c.error_foreground)
                .wrap()
                .grow(1.0)
                .shrink()
                .min_w(0.0),
        )
        .child(
            chico(hora(cuando, doce), 400.0)
                .color(c.muted_foreground)
                .shrink_by(0.0),
        );
    let motivo = text(falla.message.to_string())
        .font(sm(400.0))
        .color(c.foreground.alpha(0.8))
        .selectable(true)
        .selection_color(c.primary.alpha(0.35))
        .wrap_anywhere()
        .w_full();
    Some(
        col()
            .key(format!("error-{}", paso.id))
            .role("alert")
            .w_full()
            .px(2.0)
            .gap(7.0)
            .child(arriba)
            .child(row().w_full().pl(26.0).child(motivo)),
    )
}

impl TimelineHost for App {
    const HAS_MESSAGE_MENU: bool = false;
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
    /// Lo dice el servidor: un turno puede terminar sin haber contestado nada.
    fn timeline_busy(&self, _: &Transcript) -> bool {
        false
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
    /// Correr un comando de la respuesta, y lo que va escribiendo.
    fn code_block_own(
        p: &Pal,
        bloque: &str,
        lenguaje: Option<&str>,
        codigo: &str,
    ) -> (Vec<El>, Option<El>) {
        crate::correr_ver::en_el_bloque(p, bloque, lenguaje, codigo)
    }
    fn code_block_own_version() -> u64 {
        crate::correr::mostrado(|m| m.version).wrapping_add(crate::html_vista::version())
    }
    fn code_links_version(&self, _: &str) -> u64 {
        crate::correr::mostrado(|m| m.version).wrapping_add(crate::html_vista::version())
    }
    /// Lo que se puede hacer con un pedido, después de copiarlo.
    fn user_actions(&self, p: &Pal, session: &str, id: &str) -> Option<El> {
        crate::acciones_ver::de_un_pedido(self, p, session, id)
    }
    fn user_actions_version(&self, session: &str, id: &str) -> u64 {
        self.version_de_pedido(session, id)
    }
    fn user_lead_action(&self, p: &Pal, session: &str, id: &str) -> Option<El> {
        crate::acciones_ver::editar(self, p, session, id)
    }
    fn user_quote(&self, _: &Pal, session: &str, id: &str) -> Option<El> {
        crate::acciones_ver::cita(self, session, id)
    }
    fn user_above(&self, _: &Pal, session: &str, id: &str) -> Option<El> {
        crate::acciones_ver::sesion_nueva(self, session, id)
    }
    fn step_error(&self, _: &Pal, paso: &Assistant) -> Option<El> {
        error_del_proveedor(paso, self.doce(), self.tema())
    }
    fn on_timeline_selection_change(s: &mut App, cambio: &rune::SelectionChange, tx: &mut Tx) {
        crate::citar::eligio(s, cambio, tx);
    }
    fn reply_actions(&self, p: &Pal, session: &str, id: &str) -> Vec<El> {
        crate::acciones_ver::de_una_respuesta(self, p, session, id)
    }
    fn reply_actions_version(&self, session: &str, id: &str) -> u64 {
        self.version_de_respuesta(session, id)
    }
    /// Buscando se ve también lo que un turno dijo en el medio, que si no queda plegado.
    fn timeline_detail(&self) -> Detail {
        match self.busca_en_el_hilo() {
            true => crate::mensajes::desplegado(),
            false => self.detalle,
        }
    }
    fn fold_user_messages(&self) -> bool {
        !self.busca_en_el_hilo()
    }
    fn find_row_version(&self, fila: &str) -> u64 {
        self.version_de_busqueda(fila)
    }
    fn find_text_highlights(&self, _: &Pal, fila: &str) -> Vec<TextHighlight> {
        self.marcas_lisas(fila)
    }
    fn find_markdown_highlights(
        &self,
        _: &Pal,
        fila: &str,
    ) -> Vec<(&[Range<usize>], rune_kit::Highlight)> {
        self.marcas_con_formato(fila)
    }
    fn find_row_hits(&self, fila: &str) -> session_view::genui::Hits<'_> {
        self.lugares_de_busqueda(fila)
    }
    /// Hace que los archivos de `execute` se dibujen como filas, que es como llegan los cambios de
    /// T3 sin su diff.
    fn full_codemode(&self, _: &str) -> bool {
        true
    }
    fn flatten_code_mode(&self) -> bool {
        true
    }
    fn working_for(&self) -> Option<&rune::LiveText> {
        self.poner_trabajo();
        Some(&self.trabajo)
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
    fn render_tier(&self) -> Option<rune::RenderTier> {
        self.render_tier.get()
    }
    fn content_width(&self) -> f32 {
        self.columna().ancho - 8.0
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
        true
    }
    /// La fila de un subagente con su dibujo a la izquierda y cuánto lleva a la derecha, como T3.
    fn timeline_tiles(&self) -> bool {
        true
    }
    fn subagent_run(&self, padre: &str, _: &str, hijo: Option<&str>, como: &ToolStatus) -> Run {
        let mut va = Run::from_status(como);
        let item = hijo.and_then(|hijo| {
            let p = self.de_sesion(padre)?.proyeccion.as_ref()?;
            let mut items = p.turn_items.iter().rev();
            items.find(|i| {
                let suyo = i["childThreadId"] == hijo || i["remoteChild"]["threadId"] == hijo;
                i["type"] == "subagent" && suyo
            })
        });
        let Some(item) = item else { return va };
        va.state = match item["status"].as_str().unwrap_or_default() {
            "pending" | "running" | "waiting" => Va::Running,
            "failed" => Va::Failed,
            "cancelled" | "interrupted" => Va::Stopped,
            _ => va.state,
        };
        let hora = |c: &str| time::parse(item[c].as_str()?);
        let fin = match va.state {
            Va::Running => Some(self.ahora_ms()),
            _ => hora("completedAt"),
        };
        va.ms = hora("startedAt")
            .zip(fin)
            .map(|(desde, hasta)| (hasta - desde).max(0));
        // Lo que va haciendo, o lo que contestó (`SubagentTimelineLink`).
        let dice = |c: &str| item[c].as_str().filter(|t| !t.trim().is_empty());
        let texto = match va.state {
            Va::Running => dice("progress").or(dice("result")),
            _ => dice("result").or(dice("progress")),
        };
        va.result = texto.map(|t| session_view::tools::flat(&t[..t.floor_char_boundary(500)]));
        va
    }
    fn agent_icon(&self, p: &Pal, agente: &str) -> Option<(&'static rune::Icon, rune::Color)> {
        let driver = match agente {
            "Claude" => "claudeAgent",
            otro => otro,
        };
        let color = crate::compositor_ver::marca(driver, crate::tema::tema(p.dark));
        Some((i::proveedor(driver)?, color))
    }
    fn subagent_waiting(&self, hijo: &str) -> bool {
        self.ped.espera(hijo)
    }
    fn open_subagent(&mut self, _: &str, hijo: &str, _: &str, _: &str, tx: &mut Tx) {
        self.abrir_subagente(hijo, tx);
    }
    fn rewrite_markdown(texto: &str) -> Option<String> {
        archivos::enlazar(texto)
    }
    const REWRITES_BLOCKS: bool = true;
    fn link_pill(p: &Pal, url: &str) -> Option<rune::PillStyle> {
        archivos::ficha(p.dark, url)
    }
    fn host_fence(p: &Pal, bloque: &str) -> Option<El> {
        if let Some(json) = bloque.strip_prefix("html:") {
            return crate::html_vista::tarjeta_html(p, json);
        }
        Some(crate::tabla::boton(p, bloque))
    }
    fn reply_link_help(url: &str) -> Option<String> {
        archivos::de_enlace(url).map(|(a, _)| a.to_string())
    }
    fn open_external(&mut self, url: &str, tx: &mut Tx) {
        abrir_url(url, tx);
    }
    fn open_link(&mut self, url: &str, tx: &mut Tx) {
        self.abrir_enlace(url, tx);
    }
    session_view::delegate_view_state!(vista);
}

/// Cómo se llama lo que se ve. Sin fila en la barra, la copia del hilo ya lo dice.
fn titulo_de<'a>(s: &'a App, fila: Option<&'a Row>) -> Option<&'a str> {
    if s.borrador().is_some() {
        return Some("New thread");
    }
    if let Some(r) = fila {
        return Some(s.acciones.titulo_puesto(&r.key).unwrap_or(&r.title));
    }
    s.abierto()?.proyeccion.as_ref()?.thread["title"].as_str()
}

pub const ENCABEZADO_ANGOSTO: f32 = 54.0;

/// El de una pantalla angosta, como la app de celular de T3: abajo del título, el proyecto y la
/// computadora, y a la derecha lo que se abre en lugar del chat.
fn encabezado_angosto(s: &App, fila: Option<&Row>) -> El {
    let t = s.tema();
    let c = &t.c;
    let grande = |id, dibujo, dice| {
        boton_con(id, icon(dibujo, 18.0).color(c.foreground), dice, t).size(36.0, 36.0)
    };
    let volver = grande("desplegar-barra", &i::ATRAS, "Back")
        .on_press(|s: &mut App, tx: &mut Tx| s.atras(tx));
    let padre = s.ped.padre.as_ref();
    let r = fila.or_else(|| padre.and_then(|(k, _)| s.barra.fila_de(k)).map(|r| &**r));
    let proyecto = s.borrador().map(|n| n.titulo()).or(r.map(|r| &*r.project));
    let entornos = &s.barra.lado.environments;
    let equipo = s.activo.as_ref().and_then(|k| {
        let e = entornos.iter().find(|e| e.id == k.environment)?;
        Some(e.name.as_str())
    });
    let debajo = [proyecto, equipo].into_iter().flatten();
    let debajo = debajo.collect::<Vec<_>>().join(" · ");
    let con_menu = s.borrador().is_none() && fila.is_some();
    let nombrando = fila.and_then(|r| s.acciones.renombrando_arriba(&r.key));
    let titulo = titulo_de(s, fila).map(|titulo| match nombrando {
        Some(texto) => campo_de_nombre(texto, t)
            .px(0.0)
            .fill(c.background)
            .border(1.0, c.primary),
        None => titulo_con_menu(una_linea(titulo), con_menu, true, t),
    });
    let medio = col()
        .key("titulo-y-lugar")
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .pl(2.0)
        .children(titulo)
        .child(
            text(debajo)
                .key("lugar-hilo")
                .font(xs(400.0))
                .color(c.muted_foreground)
                .truncate(),
        );
    let superficies = s.abierto().filter(|_| s.borrador().is_none()).map(|_| {
        row()
            .key("botones")
            .center_y()
            .child(
                grande("ver-archivos", &i::CARPETA, "Files")
                    .on_press(|s: &mut App, tx: &mut Tx| s.abrir_archivos(tx)),
            )
            .child(
                grande("ver-cambios", &i::GIT, "Changes")
                    .on_press(|s: &mut App, tx: &mut Tx| s.abrir_cambios(tx)),
            )
    });
    row()
        .key("encabezado")
        .w_full()
        .h(ENCABEZADO_ANGOSTO)
        .px(4.0)
        .fill(t.encabezado)
        .border_sides([0.0, 0.0, 1.0, 0.0], t.encabezado_borde)
        .center_y()
        .child(volver)
        .child(medio)
        .children(superficies)
}

fn encabezado(s: &App, fila: Option<&Row>, luces: f32) -> El {
    if s.angosta() {
        return encabezado_angosto(s, fila);
    }
    let t = s.tema();
    let c = &t.c;
    let oculta = s.barra.oculta;
    let mut l = row()
        .key("encabezado")
        .w_full()
        .h(52.0)
        .pl(if oculta {
            crate::barra::orilla(luces)
        } else {
            20.0
        })
        .pr(12.0)
        .gap(6.0)
        .center_y()
        .window_drag();
    if oculta {
        l = l.child(
            boton("desplegar-barra", &i::DESPLEGAR, "Show sidebar", t)
                .on_press(|s: &mut App, tx: &mut Tx| s.mostrar_barra(true, tx)),
        );
    }
    let nuevo = s.borrador();
    let barra_inclinada = |clave| {
        let barra = text("/").key(clave).font(sm(400.0));
        barra.color(c.muted_foreground).px(6.0)
    };
    let padre = s.ped.padre.as_ref();
    // Un subagente no tiene fila propia: el proyecto y la rama son los de quien lo lanzó.
    let r = fila.or_else(|| padre.and_then(|(k, _)| s.barra.fila_de(k)).map(|r| &**r));
    let proyecto = nuevo.map(|n| n.titulo()).or(r.map(|r| &*r.project));
    if let Some(proyecto) = proyecto {
        l = l
            .child(otro_en_el_proyecto(s, proyecto, t))
            .child(barra_inclinada("barra-proyecto"));
    }
    if let Some((_, titulo)) = padre {
        l = l
            .child(
                text(una_linea(titulo))
                    .key("hilo-padre")
                    .role("button")
                    .label(format!("Open parent thread: {titulo}"))
                    .help(titulo.clone())
                    .font(sm(500.0))
                    .color(c.muted_foreground)
                    .cursor(Cursor::Pointer)
                    .hover_brightness(1.3)
                    .max_w(280.0)
                    .truncate()
                    .shrink()
                    .min_w(0.0)
                    .on_press(|s: &mut App, tx: &mut Tx| s.volver_al_padre(tx)),
            )
            .child(barra_inclinada("barra-padre"));
    }
    // Un subagente y un hilo sin empezar no tienen menú.
    let con_menu = nuevo.is_none() && fila.is_some();
    if con_menu {
        l = l.on_secondary_press(|s: &mut App, p: PointerPress, tx: &mut Tx| {
            s.abrir_menu_de_titulo(Some([p.x, p.y]), tx)
        });
    }
    let renombra = fila.is_some_and(|r| s.acciones.renombrando_arriba(&r.key).is_some());
    l = l
        .children(titulo_de(s, fila).map(|titulo| {
            let titulo = una_linea(titulo);
            let campo = fila.and_then(|r| s.acciones.renombrando_arriba(&r.key));
            match campo {
                Some(texto) => campo_de_nombre(texto, t)
                    .px(0.0)
                    .fill(c.background)
                    .border(1.0, c.primary),
                None => titulo_con_menu(titulo, con_menu, false, t),
            }
        }))
        // Renombrando, el campo se queda con todo el ancho.
        .children((!renombra).then(|| spacer().key("aire")));
    if let Some(r) = r {
        l = l.child(
            row()
                .key("enlaces")
                .gap(8.0)
                .pl(6.0)
                .children(crate::globos::insignias(
                    r,
                    crate::globos::Lugar::Arriba,
                    None,
                    t,
                )),
        );
    }
    let detalles = s
        .abierto()
        .map(|_| crate::detalles_ver::boton_detalles(s, t));
    let panel = (!s.panel_abierto()).then(|| boton_panel(s, t));
    let botones = row().key("botones").gap(4.0).center_y();
    let terminal = panel
        .as_ref()
        .and_then(|_| crate::terminales_ver::boton_terminal(s, t));
    l.child(
        botones
            .children(detalles)
            .children(terminal)
            .children(panel),
    )
}

/// El proyecto, que empieza otro hilo ahí.
fn otro_en_el_proyecto(s: &App, proyecto: &str, t: &Tema) -> El {
    let c = &t.c;
    let nombre = text(proyecto.to_owned())
        .font(sm(500.0))
        .color(c.muted_foreground);
    let l = row()
        .key("proyecto-hilo")
        .gap(6.0)
        .center_y()
        .shrink()
        .min_w(0.0)
        .child(match s.proyecto_a_la_vista() {
            Some((e, id)) => s.icono_de(e, id, proyecto, 14.0, t),
            None => insignia(proyecto, 14.0, t),
        });
    let entorno = s.activo.as_ref().map(|k| &k.environment);
    if entorno.is_some_and(|e| s.comp.solo_mira(e)) {
        return l.child(nombre.truncate());
    }
    let dice = format!("New thread in {proyecto}");
    l.role("button")
        .label(dice.clone())
        .help(dice)
        .cursor(Cursor::Pointer)
        .hover_group_pointer()
        .on_press(|s: &mut App, tx: &mut Tx| s.hilo_nuevo_aca(tx))
        .child(nombre.group_color(c.foreground).truncate())
}

/// El título abre el menú del hilo, si tiene; con dos clics se cambia.
fn titulo_con_menu(titulo: String, con_menu: bool, tocando: bool, t: &Tema) -> El {
    let c = &t.c;
    if !con_menu {
        return text(titulo)
            .key("titulo-hilo")
            .role("heading")
            .font(sm(500.0))
            .color(c.foreground)
            .truncate()
            .shrink()
            .min_w(0.0);
    }
    row()
        .key("titulo-hilo")
        .role("button")
        .label(format!("Thread actions for {titulo}"))
        .help(titulo.clone())
        .h(22.0)
        .gap(4.0)
        .center_y()
        .shrink()
        .min_w(0.0)
        .cursor(Cursor::Pointer)
        .hover_group_pointer()
        .on_press(|s: &mut App, tx: &mut Tx| s.abrir_menu_de_titulo(None, tx))
        .child(
            text(titulo)
                .role("heading")
                .font(sm(500.0))
                .color(c.foreground)
                .truncate()
                .shrink()
                .min_w(0.0),
        )
        .child(
            icon(&i::ABAJO, 14.0)
                .color(c.muted_foreground)
                .shrink_by(0.0)
                .group_opacity(if tocando { 1.0 } else { 0.0 }, 1.0),
        )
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

/// La primera vez: el T3 de esta computadora con un clic, u otro con un código.
pub fn conectarse(s: &App, t: &Tema) -> El {
    let dice = match s.devices.entrando {
        true => "Connecting…",
        false => "Connect this computer",
    };
    // Un celular no corre T3.
    let esta = (!cfg!(target_os = "android"))
        .then(|| boton_texto("conectar-esta", dice, true, t, |s, _| s.conectar_esta()));
    let sola = esta.is_none();
    let dice = match sola {
        true => "Connect a computer",
        false => "Add another device",
    };
    let otra = boton_texto("conectar-otra", dice, sola, t, |s, tx| {
        s.abrir_devices(true, tx);
        s.abrir_dialogo(tx);
    });
    let falla = s.devices.falla.as_ref().map(|por| {
        text(por.clone())
            .key("conectar-falla")
            .role("alert")
            .font(sm(400.0))
            .color(t.c.error_foreground)
            .max_w(420.0)
    });
    col()
        .mt(10.0)
        .gap(10.0)
        .items_center()
        .child(row().key("conectar").gap(8.0).children(esta).child(otra))
        .children(falla)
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
fn esperando(ancho: f32, t: &Tema) -> El {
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
                .max_w(ancho - 40.0)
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
        .children((!s.apretada()).then(|| encabezado(s, fila.map(|r| &**r), luces)));
    let Some(a) = s.abierto() else {
        let (dibujo, titulo, detalle) = s.sin_hilo();
        let mas = s.sin_equipos().then(|| conectarse(s, t));
        return marco.child(cartel("sin-hilo", dibujo, titulo, &detalle, mas, t));
    };
    let columna = s.columna();
    let ancho = columna.ancho;
    let ficha = s
        .ficha_al_costado()
        .then(|| crate::detalles_ver::al_costado(s, t));
    if let Some(n) = s.borrador() {
        let hoja = crate::nuevo_ver::borrador(s, n, columna.ancho);
        return marco.child(corrida(columna).child(hoja)).children(ficha);
    }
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
        (Some(_), _) if s.vista.ends.due(&a.key.thread) => esperando(ancho, t),
        (Some(h), _) => crate::citar_ver::con_menu(session_view::read_only(
            s,
            &t.pal,
            &a.key.thread,
            Some(h.transcript()),
        )),
        (None, _) if a.error.is_some() || matches!(cortado, Some(Some(_))) => {
            let detalle = a.error.as_deref().or(cortado.flatten());
            cartel(
                "error-hilo",
                &i::ALERTA,
                "Could not open this thread",
                detalle.unwrap_or_default(),
                Some(reintentar(t)),
                t,
            )
        }
        // Recién se da por perdido cuando un intento falló: hasta ahí, está conectando.
        (None, _) if cortado.is_some() && s.no_llega(&a.key.environment) => {
            let donde = entorno.map_or("The server", |e| e.name.as_str());
            cartel(
                "error-hilo",
                &i::SIN_CONEXION,
                &format!("{donde} is not reachable"),
                "Check that it is on and that this device can get to it, on the same network or \
                 VPN. The thread opens by itself when it answers.",
                Some(reintentar(t)),
                t,
            )
        }
        _ => esperando(ancho, t),
    };
    let abajo = match (&a.hilo, cortado, &a.error) {
        (Some(_), Some(_), _) if s.no_llega(&a.key.environment) => Some(aviso(
            &i::SIN_CONEXION,
            "Not connected. Showing the last saved copy.".into(),
            t,
        )),
        (Some(_), None, Some(e)) => Some(aviso(&i::ALERTA, format!("Not up to date: {e}"), t)),
        _ => None,
    };
    let hoja = corrida(columna)
        .child(
            col()
                .key("hilo")
                .grow(1.0)
                .shrink()
                .min_h(0.0)
                .w_full()
                .on_drawn_layout_tx(|_: &mut App, rect, tx| {
                    crate::html_vista::anotar_marco(rect);
                    tx.live_only();
                })
                .child(cuerpo),
        )
        .children(abajo)
        .children(crate::compositor_ver::ver(s, ancho));
    let buscar = crate::buscar_ver::barrita(s, t);
    let cajon = crate::terminales_ver::cajon(s, t);
    let tapa = s.angosta() && cajon.is_some();
    marco
        .children((!tapa).then_some(hoja))
        .children(cajon)
        .children(ficha)
        .children(buscar)
}

/// Lo que va debajo del encabezado, dejando a la derecha el lugar del panel de detalles.
fn corrida(columna: crate::detalles::Columna) -> El {
    col()
        .key("columna")
        .grow(1.0)
        .shrink()
        .min_h(0.0)
        .w_full()
        .pr(columna.derecha)
}
