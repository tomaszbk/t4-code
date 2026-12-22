//! El host mínimo que pide session-view para dibujar un hilo de T3.

use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap};

use opencode_kit::model::{ModelRef, Transcript};
use rune::{Cx, El, Key, KeyEvent, Tx, Waker, col, el};
use rune_knobs::Knobs;
use serde_json::{Value, json};
use session_view::detail::{Detail, PRESETS};
use session_view::palette::{Pal, pal};
use session_view::turn_diff::{State, TurnDiffFile};
use session_view::working::Waiting;
use session_view::{ScriptFileFallback, TimelineHost, ViewState};
use t3_state::Projection;
use t3_transcript::{Hilo, NADA};

use crate::fuente;

pub struct Host {
    pub knobs: Knobs,
    pub clock: f64,
    pub base_ms: i64,
    pub zoom: f32,
    pub detalle: Detail,
    pub sesion: String,
    pub carpeta: String,
    pub hilo: Option<Hilo>,
    pub proyeccion: Option<Projection>,
    pub vivo: Option<fuente::Vivo>,
    pub cambios: HashMap<String, Box<[TurnDiffFile]>>,
    pub version_cambios: u64,
    /// El detalle de cada cambio de archivo, por ítem; `None` si el servidor no lo tiene.
    pub detalles: HashMap<String, Option<Box<[TurnDiffFile]>>>,
    /// Ítems cuyo detalle ya se pidió. `RefCell` porque se pide mientras se dibuja.
    pub pedidos: RefCell<BTreeSet<String>>,
    abiertos: u64,
    pub view: ViewState,
    pub novedades: usize,
}

impl Host {
    pub fn nuevo(p: Option<Projection>) -> Self {
        let mut h = Self {
            knobs: Knobs::default(),
            clock: 0.0,
            base_ms: ahora(),
            zoom: arg("--zoom").and_then(|z| z.parse().ok()).unwrap_or(1.0),
            detalle: arg("--detalle")
                .and_then(|d| PRESETS.iter().find(|p| p.0 == d))
                .map_or_else(Detail::default, |p| p.2),
            sesion: String::new(),
            carpeta: String::new(),
            hilo: None,
            proyeccion: None,
            vivo: None,
            cambios: HashMap::new(),
            version_cambios: 0,
            detalles: HashMap::new(),
            pedidos: RefCell::default(),
            abiertos: 0,
            view: ViewState::default(),
            novedades: 0,
        };
        h.proyeccion = p;
        h.al_dia();
        h
    }

    pub fn desde_argumentos() -> Self {
        opencode_i18n::set_locale(&arg("--idioma").unwrap_or_else(|| "es".into()));
        let p = arg("--hilo").map(|ruta| match fuente::de_archivo(&ruta) {
            Ok(p) => p,
            Err(e) => {
                eprintln!("t4-lab: no se pudo leer {ruta}: {e}");
                std::process::exit(1);
            }
        });
        let p = match (p, arg("--tipo")) {
            (Some(p), Some(tipo)) => Some(solo(p, &tipo)),
            (p, _) => p,
        };
        Self::nuevo(p)
    }

    /// Pone el transcript al día con la proyección.
    pub fn al_dia(&mut self) -> bool {
        let Some(p) = &self.proyeccion else {
            return false;
        };
        let id = p.thread["id"].as_str().unwrap_or_default();
        let trabajaba = self.trabajando();
        let cambio = match &mut self.hilo {
            Some(h) if h.transcript().session == id => h.sync(p),
            otro => {
                *otro = Some(Hilo::nuevo(p));
                self.sesion = id.to_owned();
                self.carpeta = p.thread["worktreePath"]
                    .as_str()
                    .unwrap_or_default()
                    .to_owned();
                0
            }
        };
        if cambio == NADA {
            // Lo último de un turno suele ser su propio estado, sin ningún ítem.
            return self.trabajando() != trabajaba;
        }
        if let Some((version, archivos)) = self.hilo.as_ref().map(Hilo::todos_los_archivos)
            && version != self.version_cambios
        {
            self.version_cambios = version;
            self.cambios = archivos
                .iter()
                .map(|(p, a)| (p.clone(), en_diff(a)))
                .collect();
        }
        true
    }
}

impl Host {
    fn trabajando(&self) -> bool {
        self.hilo.as_ref().is_some_and(Hilo::trabajando)
    }

    /// Pide una sola vez el ítem completo.
    fn pedir(&self, id: &str) {
        if let Some(v) = &self.vivo
            && self.pedidos.borrow_mut().insert(id.to_owned())
        {
            let _ = v.pedir.send(id.to_owned());
        }
    }

    /// T3 manda comandos y herramientas sin su salida: se pide al abrir la fila.
    fn pedir_abiertos(&mut self) {
        let Some(p) = self.proyeccion.as_ref().filter(|_| self.vivo.is_some()) else {
            return;
        };
        if flag("--abrir") && self.abiertos == 0 {
            for v in &p.visible_turn_items {
                let id = v.item["id"].as_str().unwrap_or_default();
                self.view.expanded.insert(session_view::tools::key(id));
            }
        }
        let rev = self.view.expanded.mutation_rev();
        if rev == std::mem::replace(&mut self.abiertos, rev) {
            return;
        }
        for v in &p.visible_turn_items {
            if v.item["outputOmitted"] == true
                && let Some(id) = v.item["id"].as_str()
                && self.view.expanded.contains(&session_view::tools::key(id))
            {
                self.pedir(id);
            }
        }
    }
}

/// El diff de un `file_change` completo, si trae uno.
fn diff_del_item(item: &Value) -> Option<Box<[TurnDiffFile]>> {
    let diff = item["diffStr"].as_str().filter(|d| d.contains("@@ "))?;
    let cuenta = |c: char, cabecera: &str| {
        diff.lines()
            .filter(|l| l.starts_with(c) && !l.starts_with(cabecera))
            .count()
    };
    let lista = json!([{
        "file": item["fileName"], "status": "modified", "patch": diff,
        "additions": cuenta('+', "+++"), "deletions": cuenta('-', "---"),
    }]);
    TurnDiffFile::parse_json_bytes(&serde_json::to_vec(&lista).ok()?).ok()
}

/// El checkpoint de T3 trae cuentas; las líneas salen de `orchestration.getTurnDiff`.
fn en_diff(archivos: &[t3_transcript::Archivo]) -> Box<[TurnDiffFile]> {
    let lista: Vec<_> = archivos
        .iter()
        .map(|a| {
            json!({
                "file": a.ruta, "status": a.estado, "patch": "",
                "additions": a.sumadas, "deletions": a.quitadas,
            })
        })
        .collect();
    TurnDiffFile::parse_json_bytes(&serde_json::to_vec(&lista).unwrap_or_default())
        .unwrap_or_default()
}

/// Solo los turnos cuyo pedido está en `tipos` (separados por coma): para capturar de a poco.
fn solo(mut p: Projection, tipos: &str) -> Projection {
    let tipos: Vec<_> = tipos.split(',').collect();
    let mut dentro = false;
    p.visible_turn_items.retain(|v| {
        if v.item["type"] == "user_message" {
            dentro = v.item["text"].as_str().is_some_and(|t| tipos.contains(&t));
        }
        dentro
    });
    p
}

impl TimelineHost for Host {
    fn knobs(&self) -> &Knobs {
        &self.knobs
    }
    fn clock(&self) -> f64 {
        self.clock
    }
    fn now_ms(&self) -> i64 {
        self.base_ms + (self.clock * 1000.0) as i64
    }
    fn active_session_id(&self) -> Option<&str> {
        self.hilo.is_some().then_some(self.sesion.as_str())
    }
    fn transcript(&self, session: &str) -> Option<&Transcript> {
        self.hilo
            .as_ref()
            .map(Hilo::transcript)
            .filter(|t| t.session == session)
    }
    fn transcript_version(&self, _: &str) -> Option<u64> {
        self.hilo.as_ref().map(Hilo::version)
    }
    fn transcript_changed_from(&self, _: &str, since: u64) -> Option<usize> {
        self.hilo.as_ref()?.cambio_desde(since)
    }
    fn is_session_live(&self, _: &str) -> bool {
        self.trabajando()
    }
    fn session_waiting(&self, _: &str) -> Option<Waiting> {
        let items = &self.proyeccion.as_ref()?.visible_turn_items;
        // Lo que espera respuesta es siempre de lo último.
        items.iter().rev().take(20).find_map(|v| {
            match (v.item["type"].as_str()?, v.item["status"].as_str()?) {
                ("approval_request", "pending" | "running" | "waiting") => Some(Waiting::Approval),
                ("user_input_request", "pending" | "running" | "waiting") => Some(Waiting::Answer),
                _ => None,
            }
        })
    }
    fn session_directory(&self, _: &str) -> Option<&str> {
        Some(self.carpeta.as_str()).filter(|c| !c.is_empty())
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
    fn turn_diff(&self, _: &str, from: &str) -> State<'_> {
        self.cambios
            .get(from)
            .map_or(State::Failed, |d| State::Ready(d))
    }
    fn script_file_fallback(
        &self,
        _: &str,
        msg: &str,
        _: &str,
        cargar: bool,
    ) -> ScriptFileFallback<'_> {
        if let Some(d) = self.detalles.get(msg) {
            return match d.as_deref() {
                Some([d, ..]) => ScriptFileFallback::Diff(d),
                _ => ScriptFileFallback::Missing,
            };
        }
        if self.vivo.is_none() {
            return ScriptFileFallback::Missing;
        }
        if cargar {
            self.pedir(msg);
        }
        match self.pedidos.borrow().contains(msg) {
            true => ScriptFileFallback::Loading,
            false => ScriptFileFallback::Unloaded,
        }
    }
    fn script_file_version(&self, _: &str) -> u64 {
        (self.detalles.len() + self.pedidos.borrow().len()) as u64
    }
    fn model_name(&self, m: &ModelRef) -> String {
        m.display()
    }
    fn can_open_subagent(&self) -> bool {
        true
    }
    session_view::delegate_view_state!(view);
}

pub fn setup(s: &mut Host, waker: Waker) {
    s.view.setup(waker.clone(), rune::is_headless());
    if let Some(hilo) = arg("--vivo") {
        s.vivo = Some(fuente::en_vivo(hilo, waker));
    }
}

pub fn poll(s: &mut Host, now: f64, tx: &mut Tx) -> bool {
    s.clock = now;
    let (mut hay, mut detalle) = (false, false);
    s.pedir_abiertos();
    if let Some(vivo) = s.vivo.take() {
        while let Ok(novedad) = vivo.novedades.try_recv() {
            match novedad {
                Ok(v) => {
                    s.novedades += 1;
                    if v["kind"] == "detalle"
                        && let Some(id) = v["id"].as_str()
                    {
                        s.detalles.insert(id.to_owned(), diff_del_item(&v["item"]));
                        detalle = true;
                    }
                    hay |= fuente::aplicar(&mut s.proyeccion, v);
                }
                Err(e) => eprintln!("t4-lab: se cortó la conexión: {e}"),
            }
        }
        s.vivo = Some(vivo);
    }
    let cambio = hay && s.al_dia();
    cambio | detalle | session_view::poll(s, now, tx)
}

pub fn on_key(s: &mut Host, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if ev.key == Key::Escape && s.view.diagram.is_open() {
        session_view::diagram::close(s, tx);
        return true;
    }
    false
}

pub fn view(s: &Host, cx: &mut Cx<Host>) -> El {
    cx.zoom(s.zoom);
    session_view::scroller::set_device_scale(cx.env().scale);
    let oscuro = match arg("--theme").as_deref() {
        Some("light") => false,
        Some("dark") => true,
        _ => cx.system_dark(),
    };
    let p: &Pal = &pal(oscuro);
    let cuerpo = session_view::read_only(s, p, &s.sesion, s.hilo.as_ref().map(Hilo::transcript));
    let marco = col()
        .key("hilo")
        .w_full()
        .h_full()
        .fill(p.bg_base)
        .child(cuerpo)
        .children(session_view::overlays(s, p, cx));
    el().key("raiz").w_full().h_full().child(marco)
}

pub fn arg(nombre: &str) -> Option<String> {
    let mut args = std::env::args();
    args.by_ref().find(|a| a == nombre)?;
    args.next()
}

pub fn flag(nombre: &str) -> bool {
    std::env::args().any(|a| a == nombre)
}

fn ahora() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}
