//! La barra lateral, con el diseño de `apps/web/src/components/sidebar/SidebarThreadRow.tsx` de T3
//! Code (MIT). Qué hilo va en cada sección lo decide t3-state; acá solo se aplana y se dibuja.

use std::borrow::Cow;
use std::collections::HashSet;
use std::sync::Arc;

use rune::{
    Color, Cursor, El, GrowthSpec, Icon, Phase, ScrollSpec, TextEdit, Tx, col, el, icon, memo, row,
    spacer, text, text_input,
};
use t3_state::sidebar::{Row, Section, Shelf, Sidebar, Status, ThreadKey};

use crate::app::App;
use crate::barra_acciones_ver::Extra;
use crate::borradores_ver::{self, Borrador, dejados};
use crate::filtro::{De, dejar};
use crate::formato::{self, una_linea};
use crate::globos::{EQUIPOS, Lugar, Que, con_globo, insignias};
use crate::iconos as i;
use crate::tema::{Tema, Tokens, chico, letra, sm};

pub const ANCHO: f32 = 256.0;
pub const ANCHOS: std::ops::RangeInclusive<f32> = 208.0..=480.0;
/// La lista: lo que recibe el foco y las teclas.
pub const LISTA: &str = "barra-lista";
pub const BUSCAR: &str = "barra-buscar";
/// Lo que ocupan el encabezado, la búsqueda y el pie.
const FIJO: f32 = 102.0 + 48.0;
const FIJO_ANGOSTO: f32 = 52.0 + 48.0;

#[derive(Clone, Debug, PartialEq)]
pub enum Fila {
    /// Encabezado de una sección, con cuántos hilos tiene y si está abierta.
    Seccion(Section, usize, bool),
    Tarjeta(Arc<Row>),
    /// Una línea: pausados y cerrados.
    Fina(Arc<Row>),
    Grupo {
        id: Arc<str>,
        nombre: Arc<str>,
        seccion: Section,
        filas: Vec<Arc<Row>>,
        abierto: bool,
    },
    /// Un hilo de un grupo, y si es el último.
    EnGrupo(Arc<Row>, bool),
    Hallada(Arc<Row>),
    /// Hay más en el servidor. Con filtro no se sabe cuántas son de acá: 0.
    Mas(usize),
    /// Un hilo nuevo con algo escrito.
    Borrador(Arc<Borrador>),
    /// Lo que separa los borradores de los hilos.
    Raya,
    /// El filtro no dejó ninguno arriba.
    Ninguno,
    /// Empuja las secciones de abajo contra el pie.
    Hueco(f32),
}

impl Fila {
    pub fn clave(&self) -> Cow<'_, str> {
        match self {
            Fila::Seccion(s, ..) => clave_seccion(*s).into(),
            Fila::Tarjeta(r) | Fila::Fina(r) | Fila::EnGrupo(r, _) | Fila::Hallada(r) => {
                clave(&r.key).into()
            }
            Fila::Grupo { id, seccion, .. } => clave_grupo(*seccion, id).into(),
            Fila::Mas(_) => "mas".into(),
            Fila::Borrador(b) => b.clave().into(),
            Fila::Raya => "raya".into(),
            Fila::Ninguno => "ninguno".into(),
            Fila::Hueco(_) => "hueco".into(),
        }
    }

    pub fn alto(&self) -> f32 {
        match self {
            Fila::Seccion(..) => 32.0,
            // 60 de tarjeta y 5 hasta la siguiente.
            Fila::Tarjeta(_) | Fila::Borrador(_) => 65.0,
            Fila::Raya => 13.0,
            Fila::Fina(_) | Fila::Hallada(_) | Fila::Mas(_) | Fila::Grupo { .. } => 36.0,
            Fila::EnGrupo(..) => 34.0,
            Fila::Ninguno => 98.0,
            Fila::Hueco(h) => *h,
        }
    }

    /// El hilo que abre, exista o no todavía.
    pub fn key(&self) -> Option<&ThreadKey> {
        match self {
            Fila::Borrador(b) => Some(&b.key),
            f => f.hilo().map(|r| &r.key),
        }
    }

    pub fn hilo(&self) -> Option<&Arc<Row>> {
        match self {
            Fila::Tarjeta(r) | Fila::Fina(r) | Fila::EnGrupo(r, _) | Fila::Hallada(r) => Some(r),
            _ => None,
        }
    }
}

pub fn clave(k: &ThreadKey) -> String {
    format!("{}|{}", k.environment, k.thread)
}

fn clave_seccion(s: Section) -> &'static str {
    match s {
        Section::Pinned => "seccion:pinned",
        Section::Active => "seccion:active",
        Section::Working => "seccion:working",
        Section::Snoozed => "seccion:snoozed",
        Section::Settled => "seccion:settled",
    }
}

/// Las secciones que T3 trae cerradas.
pub fn plegadas_de_fabrica() -> Vec<String> {
    [Section::Working, Section::Snoozed, Section::Settled]
        .map(|s| clave_seccion(s).to_owned())
        .into()
}

fn clave_grupo(s: Section, id: &str) -> String {
    format!("grupo:{}:{id}", clave_seccion(s))
}

pub struct Barra {
    pub lado: Arc<Sidebar>,
    pub filas: Vec<Fila>,
    /// Los hilos nuevos sin mandar.
    pub nuevos: Vec<Borrador>,
    /// Cuántas de las últimas filas, títulos cerrados, quedan fijas al pie: abrir una sección no
    /// esconde las de más abajo.
    pub al_pie: usize,
    /// Secciones y grupos cerrados, por clave.
    pub plegadas: HashSet<String>,
    pub buscar: TextEdit,
    /// Los proyectos que se ven. `None`: todos.
    solo: Option<HashSet<De>>,
    /// La fila en la que está el teclado, por clave.
    pub cursor: Option<String>,
    pub ancho: f32,
    pub oculta: bool,
    /// Sube cuando cambian las filas.
    pub version: u64,
    alto: f32,
}

impl Barra {
    pub fn nueva(ancho: Option<f32>, plegadas: impl IntoIterator<Item = String>) -> Self {
        Self {
            lado: Arc::new(Sidebar {
                environments: Vec::new(),
                shelves: Vec::new(),
                refresh_at: None,
            }),
            filas: Vec::new(),
            nuevos: Vec::new(),
            al_pie: 0,
            plegadas: plegadas.into_iter().collect(),
            buscar: TextEdit::new(""),
            solo: None,
            cursor: None,
            ancho: ancho.unwrap_or(ANCHO).clamp(*ANCHOS.start(), *ANCHOS.end()),
            oculta: false,
            version: 0,
            alto: 0.0,
        }
    }

    pub fn poner(&mut self, lado: Arc<Sidebar>) -> bool {
        if Arc::ptr_eq(&lado, &self.lado) {
            return false;
        }
        self.lado = lado;
        self.rehacer();
        true
    }

    /// El alto de la ventana (en puntos lógicos), para saber cuánto sobra debajo de las filas.
    pub fn poner_alto(&mut self, ventana: f32, angosta: bool) -> bool {
        let fijo = if angosta { FIJO_ANGOSTO } else { FIJO };
        let alto = (ventana - fijo).max(0.0);
        let cambio = alto != std::mem::replace(&mut self.alto, alto);
        if cambio {
            self.rehacer();
        }
        cambio
    }

    /// El alto de ventana al que corresponde el cálculo actual de `Hueco`.
    pub fn alto_esperado(&self, angosta: bool) -> f32 {
        self.alto + if angosta { FIJO_ANGOSTO } else { FIJO }
    }

    pub fn rehacer(&mut self) {
        let solo = self.solo.as_ref().map(|s| dejar(&self.lado, s));
        let lado = solo.as_ref().unwrap_or(&self.lado);
        let filtra = solo.is_some();
        let nuevos = dejados(&self.nuevos, self.solo.as_ref()).collect();
        let busca = &self.buscar.text;
        self.filas = aplanar(lado, nuevos, &self.plegadas, busca, self.alto, filtra);
        self.al_pie = al_pie(&self.filas, self.alto);
        self.version += 1;
    }

    /// Hasta qué fila bajar para que se vea lo que se acaba de abrir, sin perder su título.
    pub fn para_ver(&self, clave: &str) -> Option<String> {
        let titulo = self.filas.iter().position(|f| f.clave() == clave)?;
        let rollo = &self.filas[titulo..self.filas.len() - self.al_pie];
        let abre = matches!(
            rollo.first()?,
            Fila::Seccion(_, _, true) | Fila::Grupo { abierto: true, .. }
        );
        let mut lugar = self.alto * 0.6;
        let entran = rollo.iter().take_while(|f| {
            lugar -= f.alto();
            lugar > 0.0
        });
        abre.then(|| Some(entran.last()?.clave().into_owned()))?
    }

    pub fn filtrar(&mut self, solo: Option<HashSet<De>>) {
        if solo != self.solo {
            self.solo = solo;
            self.rehacer();
        }
    }

    /// Está en la lista, pero el filtro no lo deja ver.
    pub fn tapado(&self, key: &ThreadKey) -> bool {
        self.solo.as_ref().is_some_and(|solo| {
            let r = self.fila_de(key);
            r.is_some_and(|r| !solo.contains(&(key.environment.to_string(), r.project_id.clone())))
        })
    }

    /// Con filtro y Settled abierta: cuántas se ven y cuántas faltan, si se ven menos que `pocas`.
    pub fn settled_a_medias(&self, pocas: usize) -> Option<(usize, usize)> {
        let abierta = !self.plegadas.contains(clave_seccion(Section::Settled));
        let solo = self.solo.as_ref().filter(|_| abierta)?;
        let mut estantes = self.lado.shelves.iter();
        let s = estantes.find(|s| s.section == Section::Settled && s.more > 0)?;
        let suya =
            |r: &&Arc<Row>| solo.contains(&(r.key.environment.to_string(), r.project_id.clone()));
        let ve = s.rows.iter().filter(suya).count();
        (ve < pocas).then_some((ve, s.more))
    }

    pub fn plegar(&mut self, clave: &str) {
        if !self.plegadas.remove(clave) {
            self.plegadas.insert(clave.to_owned());
        }
        self.rehacer();
    }

    pub fn fila_de(&self, key: &ThreadKey) -> Option<&Arc<Row>> {
        self.lado
            .shelves
            .iter()
            .flat_map(|s| &s.rows)
            .find(|r| r.key == *key)
    }

    pub fn entorno(&self, id: &str) -> &str {
        self.lado
            .environments
            .iter()
            .find(|e| *e.id == *id)
            .map_or("", |e| e.name.as_str())
    }

    /// Mueve el cursor `paso` filas, salteando los huecos.
    pub fn mover(&mut self, paso: isize) {
        let utiles: Vec<usize> = (0..self.filas.len())
            .filter(|i| !matches!(self.filas[*i], Fila::Hueco(_) | Fila::Ninguno | Fila::Raya))
            .collect();
        let Some(ultima) = utiles.len().checked_sub(1) else {
            return;
        };
        let actual = self
            .cursor
            .as_deref()
            .and_then(|c| utiles.iter().position(|i| self.filas[*i].clave() == c));
        let nueva = match actual {
            Some(a) => a.saturating_add_signed(paso).min(ultima),
            None if paso < 0 => ultima,
            None => 0,
        };
        self.cursor = Some(self.filas[utiles[nueva]].clave().into_owned());
    }

    pub fn bajo_cursor(&self) -> Option<&Fila> {
        let c = self.cursor.as_deref()?;
        self.filas.iter().find(|f| f.clave() == c)
    }

    /// Si alguna fila muestra un tiempo que corre de a segundos.
    pub fn con_segundos(&self) -> bool {
        self.filas.iter().filter_map(Fila::hilo).any(|r| {
            matches!(
                r.status,
                Status::Working | Status::Preparing | Status::Waiting
            ) && r.working_since.is_some()
        })
    }
}

/// Los títulos cerrados del final, si la lista no entra entera.
fn al_pie(filas: &[Fila], alto: f32) -> usize {
    let ocupado: f32 = filas.iter().map(Fila::alto).sum();
    if alto <= 0.0 || ocupado <= alto {
        return 0;
    }
    let cerrada = |f: &&Fila| matches!(f, Fila::Seccion(_, _, false));
    filas.iter().rev().take_while(cerrada).count()
}

/// Las filas que se ven, en orden.
pub fn aplanar(
    lado: &Sidebar,
    nuevos: Vec<Arc<Borrador>>,
    plegadas: &HashSet<String>,
    busqueda: &str,
    alto: f32,
    filtra: bool,
) -> Vec<Fila> {
    let palabras: Vec<String> = busqueda.split_whitespace().map(str::to_lowercase).collect();
    if !palabras.is_empty() {
        return lado
            .shelves
            .iter()
            .flat_map(|s| &s.rows)
            .filter(|r| coincide(r, &palabras))
            .map(|r| Fila::Hallada(r.clone()))
            .collect();
    }
    let mut arriba: Vec<Fila> = nuevos.into_iter().map(Fila::Borrador).collect();
    let hay_nuevos = !arriba.is_empty();
    if hay_nuevos {
        arriba.push(Fila::Raya);
    }
    let mut abajo = Vec::new();
    for s in &lado.shelves {
        // Lo que falta traer puede ser de otro proyecto: con filtro no se cuenta.
        let faltan = if filtra { 0 } else { s.more };
        let cuantos = s.rows.len() + faltan;
        let con_titulo = !matches!(s.section, Section::Pinned | Section::Active);
        let destino = if con_titulo { &mut abajo } else { &mut arriba };
        if con_titulo && s.rows.len() + s.more > 0 {
            let abierta = !plegadas.contains(clave_seccion(s.section));
            destino.push(Fila::Seccion(s.section, cuantos, abierta));
            if !abierta {
                continue;
            }
        }
        let fina = matches!(s.section, Section::Snoozed | Section::Settled);
        let mut vistos = HashSet::new();
        for r in &s.rows {
            let Some(g) = &r.group else {
                destino.push(if fina {
                    Fila::Fina(r.clone())
                } else {
                    Fila::Tarjeta(r.clone())
                });
                continue;
            };
            // El grupo va donde está el primero de sus hilos, con todos juntos.
            if !vistos.insert(g.clone()) {
                continue;
            }
            let filas: Vec<_> = s
                .rows
                .iter()
                .filter(|r| r.group.as_ref() == Some(g))
                .cloned()
                .collect();
            let abierto = !plegadas.contains(&clave_grupo(s.section, g));
            let ultimo = filas.len() - 1;
            destino.push(Fila::Grupo {
                id: g.clone(),
                nombre: r.group_name.as_deref().map_or_else(|| g.clone(), Arc::from),
                seccion: s.section,
                filas: filas.clone(),
                abierto,
            });
            if abierto {
                destino.extend(
                    filas
                        .into_iter()
                        .enumerate()
                        .map(|(i, r)| Fila::EnGrupo(r, i == ultimo)),
                );
            }
        }
        if s.more > 0 {
            destino.push(Fila::Mas(faltan));
        }
    }
    let abiertos = |s: &Shelf| s.section != Section::Settled && !s.rows.is_empty();
    if filtra && !hay_nuevos && !lado.shelves.iter().any(abiertos) {
        arriba.push(Fila::Ninguno);
    }
    let ocupado: f32 = arriba.iter().chain(&abajo).map(Fila::alto).sum();
    if !abajo.is_empty() && alto > ocupado {
        arriba.push(Fila::Hueco(alto - ocupado));
    }
    arriba.append(&mut abajo);
    arriba
}

/// Todas las palabras, en cualquier dato que la fila muestra.
fn coincide(r: &Row, palabras: &[String]) -> bool {
    let enlaces = r.pull_requests.iter().chain(&r.issues);
    let mut donde = [
        &r.title,
        &r.project,
        r.branch.as_deref().unwrap_or_default(),
        r.group_name.as_deref().unwrap_or_default(),
    ]
    .join("\n")
    .to_lowercase();
    for e in enlaces {
        donde.push_str(&format!("\n{} {}", e.label, e.title).to_lowercase());
    }
    palabras.iter().all(|p| donde.contains(p.as_str()))
}

/// El ícono de un estado.
#[derive(Clone, Copy)]
enum Signo {
    Trazo(&'static Icon),
    Relleno(&'static i::Relleno),
}

impl Signo {
    fn ver(self, color: Color, t: &Tema) -> El {
        match self {
            Signo::Trazo(d) => icon(d, 14.0).color(color),
            Signo::Relleno(r) => el()
                .w(14.0)
                .h(14.0)
                .child(icon(&r.forma, 14.0).color(color))
                .children(r.dibujo.as_ref().map(|d| {
                    icon(d, 14.0)
                        .color(t.barra)
                        .pin(Some(0.0), Some(0.0), None, None)
                })),
        }
    }
}

/// Lo que dice una fila arriba a la derecha: ícono, color y texto.
fn estado(r: &Row, ahora: i64, t: &Tema) -> Option<(Signo, Color, String)> {
    let c = &t.c;
    let conexion = |s: &str| {
        Some((
            Signo::Trazo(&i::SIN_CONEXION),
            c.muted_foreground,
            s.to_owned(),
        ))
    };
    let hace = r
        .working_since
        .map(|d| format!(" {}", formato::trabajo(ahora, d)))
        .unwrap_or_default();
    let trabajo = |s: &str| {
        Some((
            Signo::Trazo(&i::TRABAJANDO),
            c.info_foreground,
            format!("{s}{hace}"),
        ))
    };
    let con = |forma, color, s: &str| Some((Signo::Relleno(forma), color, s.to_owned()));
    match r.status {
        Status::Connecting => conexion("Connecting"),
        Status::Reconnecting => conexion("Reconnecting"),
        Status::Offline => conexion("Offline"),
        Status::Preparing => trabajo("Setting up"),
        Status::Working => trabajo("Working"),
        Status::Waiting => Some((
            Signo::Trazo(&i::ESPERANDO),
            c.muted_foreground,
            format!("Waiting{hace}"),
        )),
        Status::Approval => con(&i::PERMISO, c.warning_foreground, "Approval"),
        Status::Input => con(&i::PREGUNTA, c.indigo, "Input"),
        Status::Action => con(&i::ACCION, c.indigo, "Needs you"),
        Status::Request => con(&i::PEDIDO, c.guest_foreground, "Request"),
        Status::Limited => con(&i::FALLO, c.warning_foreground, "Limited"),
        Status::Failed => con(&i::FALLO, c.error_foreground, "Failed"),
        Status::Ready if r.woke => con(&i::DESPERTO, c.info_foreground, "Woke"),
        Status::Ready if r.unread => con(&i::HECHO, c.success_foreground, "Done"),
        Status::Ready => None,
    }
}

fn hora(r: &Row, ahora: i64) -> String {
    r.at.map(|a| formato::hace(ahora, a)).unwrap_or_default()
}

/// La esquina derecha: el estado, o la hora.
fn esquina(r: &Row, ahora: i64, t: &Tema) -> El {
    match estado(r, ahora, t) {
        Some((dibujo, color, texto)) => row()
            .gap(4.0)
            .center_y()
            .child(dibujo.ver(color, t))
            .child(chico(texto, 500.0).color(color).cifras()),
        None => chico(hora(r, ahora), 400.0).color(t.c.secondary_label),
    }
}

/// El cuadrito con la sigla del proyecto.
pub fn insignia(proyecto: &str, tam: f32, t: &Tema) -> El {
    insignia_con(formato::sigla(proyecto), t.proyecto(proyecto), tam)
}

pub fn insignia_con(dice: String, color: Color, tam: f32) -> El {
    el().w(tam)
        .h(tam)
        .radius(tam * 0.25)
        .fill(color.alpha(0.14))
        .center()
        .child(
            text(dice)
                .font(letra(tam * 0.515, tam, 700.0).mono())
                .color(color),
        )
}

pub fn color_pr(estado: &str, t: &Tema) -> (&'static Icon, Color) {
    match estado {
        "merged" => (&i::PR_UNIDO, t.violeta),
        "closed" => (&i::PR_CERRADO, t.c.error_foreground),
        "draft" => (&i::PR_BORRADOR, t.c.muted_foreground),
        _ => (&i::PR, t.c.success_foreground),
    }
}

/// Solo direcciones web: el servidor manda el texto, y otra cosa abriría un programa.
pub fn abrir_url(url: &str, tx: &mut Tx) {
    if (url.starts_with("https://") || url.starts_with("http://"))
        && let Err(e) = tx.open_url(url)
    {
        eprintln!("t4: could not open the link: {e}");
    }
}

/// Números que no bailan al cambiar.
pub trait Cifras {
    fn cifras(self) -> Self;
}

impl Cifras for El {
    fn cifras(self) -> El {
        self.font_features([(*b"tnum", 1)])
    }
}

/// `draftSurfaceClassName`.
fn de_borrador(e: El, t: &Tema) -> El {
    let ambar = t.c.warning;
    e.fill(ambar.alpha(0.04)).hover_fill(ambar.alpha(0.08))
}

struct Pinta<'a> {
    t: &'static Tema,
    ahora: i64,
    activa: bool,
    cursor: bool,
    /// Quedó algo escrito sin mandar.
    borrador: bool,
    /// Lo que agregan las acciones: el campo del nombre y los botones.
    extra: Extra<'a>,
}

impl Pinta<'_> {
    fn fondo(&self, e: El) -> El {
        let c = &self.t.c;
        let e = e.hover_fill(c.row_hover).cursor(Cursor::Pointer);
        if self.activa {
            let e = e.fill(c.row_active);
            // En claro la fila abierta es blanca con un borde apenas visible.
            if self.t.oscuro {
                e
            } else {
                e.border(1.0, c.border.alpha(0.7))
            }
        } else if self.cursor {
            e.fill(c.row_selected).border(1.0, c.input)
        } else if self.borrador {
            de_borrador(e, self.t)
        } else {
            e
        }
    }

    fn titulo(&self, r: &Row) -> El {
        if let Some(campo) = self.extra.campo() {
            return campo;
        }
        let c = &self.t.c;
        let apagado = r.recede && !self.activa;
        let (peso, color) = if apagado {
            (400.0, c.sidebar_foreground.alpha(0.75))
        } else {
            (500.0, c.sidebar_foreground)
        };
        text(una_linea(self.extra.nombre(r)))
            .font(sm(peso))
            .color(color)
            .truncate()
            .shrink()
            .min_w(0.0)
    }

    /// El estado o la hora, o los botones que toman su lugar.
    fn esquina(&self, r: &Row) -> El {
        self.extra
            .botones(r)
            .unwrap_or_else(|| esquina(r, self.ahora, self.t))
    }

    fn tarjeta(&self, r: &Row) -> El {
        let c = &self.t.c;
        let mut arriba = row()
            .w_full()
            .h(20.0)
            .gap(6.0)
            .center_y()
            .children(self.extra.lapiz())
            .child(self.extra.icono(r))
            .child(
                chico(r.project.clone(), 400.0)
                    .color(c.secondary_label)
                    .truncate()
                    .shrink()
                    .min_w(0.0),
            );
        if r.section == Section::Pinned {
            arriba = arriba.child(self.extra.fijado(r));
        }
        let tarjeta = col()
            .w_full()
            .h(60.0)
            .px(10.0)
            .py(8.0)
            .radius(6.0)
            .child(arriba.child(spacer()).child(self.esquina(r)))
            .child(
                row()
                    .w_full()
                    .mt(4.0)
                    .h(20.0)
                    .center_y()
                    .child(self.titulo(r)),
            );
        let ocupada = matches!(r.status, Status::Working | Status::Preparing);
        let tarjeta = match r.recede && !self.activa && ocupada {
            true => tarjeta.dim(0.7),
            false => tarjeta,
        };
        self.fondo(tarjeta)
    }

    fn fina(&self, r: &Row) -> El {
        let c = &self.t.c;
        // Lo terminado va todo en gris hasta que se lo señala (`[&:not(:hover)…]:text-secondary-label`).
        let apagada = !self.activa && !self.extra.con_botones();
        let gris = (apagada && r.section == Section::Settled).then_some(c.secondary_label);
        let icono = self.extra.icono(r);
        let icono = match apagada {
            true => icono.dim(0.4).grayscale(1.0),
            false => icono,
        };
        let color = match r {
            _ if self.activa => c.sidebar_foreground,
            _ if gris.is_some() => c.secondary_label,
            r if r.unread => c.sidebar_muted,
            r if r.recede => c.secondary_label,
            _ => c.secondary_label.alpha(0.7),
        };
        let mut l = row()
            .w_full()
            .h(36.0)
            .px(10.0)
            .gap(10.0)
            .radius(6.0)
            .center_y()
            .child(icono)
            .children(self.extra.lapiz())
            .child(
                text(una_linea(self.extra.nombre(r)))
                    .font(sm(400.0))
                    .color(color)
                    .truncate()
                    .shrink()
                    .min_w(0.0),
            )
            .child(spacer())
            .children(insignias(r, Lugar::Barra, gris, self.t));
        let pausa = r.snoozed_until.filter(|_| r.section == Section::Snoozed);
        l = match pausa.filter(|_| !self.extra.con_botones()) {
            Some(d) => l.child(
                row()
                    .gap(4.0)
                    .center_y()
                    .child(icon(&i::PAUSA, 12.0).color(c.info_foreground))
                    .child(
                        chico(formato::despierta(self.ahora, d), 400.0).color(c.info_foreground),
                    ),
            ),
            None => {
                // De las que no son tarjetas, T3 solo dice si volvió de una pausa.
                let hora = || chico(hora(r, self.ahora), 400.0).color(c.secondary_label);
                let botones = self.extra.botones(r);
                l.child(botones.unwrap_or_else(|| match r.woke && gris.is_none() {
                    true => esquina(r, self.ahora, self.t),
                    false => hora(),
                }))
            }
        };
        self.fondo(l)
    }

    fn en_grupo(&self, r: &Row, ultimo: bool) -> El {
        let c = &self.t.c;
        let riel = c
            .sidebar_foreground
            .alpha(if self.activa { 0.4 } else { 0.2 });
        // El riel baja por la izquierda y se curva hacia cada hilo.
        let guia = el()
            .pin(Some(12.0), Some(0.0), None, Some(0.0))
            .w(8.0)
            .child(match ultimo {
                true => el()
                    .pin(Some(0.0), Some(0.0), None, None)
                    .w(1.0)
                    .h(12.0)
                    .fill(riel),
                false => el()
                    .pin(Some(0.0), Some(0.0), None, Some(0.0))
                    .w(1.0)
                    .fill(riel),
            })
            .child(
                el().pin(Some(0.0), Some(6.0), None, None)
                    .w(8.0)
                    .h(12.0)
                    .border_sides([0.0, 0.0, 1.0, 1.0], riel)
                    .corners([0.0, 0.0, 0.0, 6.0]),
            );
        let cuerpo = col().w_full().h(34.0).px(10.0).py(5.0).radius(6.0).child(
            row()
                .w_full()
                .h(24.0)
                .gap(8.0)
                .center_y()
                .children(self.extra.lapiz())
                .child(self.titulo(r))
                .child(spacer())
                .child(self.esquina(r)),
        );
        el().w_full()
            .child(guia)
            .child(el().w_full().pl(20.0).child(self.fondo(cuerpo)))
    }

    fn hallada(&self, r: &Row) -> El {
        let c = &self.t.c;
        let l = row()
            .w_full()
            .h(36.0)
            .px(10.0)
            .gap(10.0)
            .radius(6.0)
            .center_y()
            .child(self.extra.icono(r))
            .child(
                text(una_linea(self.extra.nombre(r)))
                    .font(sm(400.0))
                    .color(c.sidebar_foreground)
                    .truncate()
                    .shrink()
                    .min_w(0.0),
            )
            .child(spacer())
            .child(self.esquina(r));
        self.fondo(l)
    }
}

fn dibujar_fila(s: &App, n: usize) -> El {
    let Some(f) = s.barra.filas.get(n) else {
        return el();
    };
    let t = s.tema();
    let c = &t.c;
    let clave = f.clave().into_owned();
    let ahora = s.ahora_ms();
    let angosta = s.angosta();
    let cursor = !angosta && s.barra.cursor.as_deref() == Some(&*clave);
    let activa = !angosta && f.key().is_some_and(|k| s.activo.as_ref() == Some(k));
    let borrador = f.key().is_some_and(|k| s.sin_mandar(k));
    // Los relojes entran en la versión como texto: una fila se rehace solo si cambia lo que dice.
    let reloj = f.hilo().map(|r| match r.section {
        Section::Snoozed => formato::despierta(ahora, r.snoozed_until.unwrap_or_default()),
        _ => estado(r, ahora, t).map_or_else(|| hora(r, ahora), |e| e.2),
    });
    let extra = f.key().map(|k| s.acciones.version(k));
    let version = (
        s.barra.version,
        angosta,
        (activa, borrador),
        cursor,
        reloj,
        t.oscuro,
        extra,
    );
    memo(&clave, version, || {
        let deslizar = rune::Spring::new(0.20, 0.0);
        let caja = |e: El| el().w_full().h(f.alto()).px(8.0).child(e);
        match f {
            Fila::Hueco(h) => el().h(*h).fold_glide(deslizar).fold_feather(0.0),
            Fila::Ninguno => crate::filtro_ver::nada(s, t),
            Fila::Raya => el().h(13.0).px(18.0).py(6.0).child(
                el().w_full()
                    .h(1.0)
                    .fill(c.sidebar_border.alpha(c.sidebar_border.a * 0.6)),
            ),
            Fila::Borrador(b) => {
                let (key, sobre) = (b.key.clone(), b.key.clone());
                let encima = s.acciones.encima.as_ref() == Some(&b.key);
                let e = borradores_ver::tarjeta(s, b, encima, t).cursor(Cursor::Pointer);
                let e = match (activa, cursor) {
                    (true, _) => e.fill(c.row_active),
                    (_, true) => e.fill(c.row_selected).border(1.0, c.input),
                    _ => de_borrador(e, t),
                };
                caja(
                    e.role("option")
                        .label("Unsent draft")
                        .a11y_selected(activa)
                        .on_press(move |s: &mut App, tx: &mut Tx| s.abrir(&key, tx))
                        .on_hover_change(move |s: &mut App, dentro, _: &mut Tx| {
                            s.acciones.pasar_por(&sobre, dentro);
                        }),
                )
            }
            Fila::Seccion(sec, cuantos, abierta) => {
                let nombre = match sec {
                    Section::Pinned => "Pinned",
                    Section::Active => "Active",
                    Section::Working => "Working",
                    Section::Snoozed => "Snoozed",
                    Section::Settled => "Settled",
                };
                let k = clave.clone();
                let mut cabeza = row()
                    .role("button")
                    .label(format!("{nombre}, {cuantos}"))
                    .expanded(*abierta)
                    .w_full()
                    .h(32.0)
                    .px(10.0)
                    .gap(6.0)
                    .radius(6.0)
                    .center_y()
                    .cursor(Cursor::Pointer)
                    .hover_group()
                    .on_press(move |s: &mut App, tx: &mut Tx| s.plegar(&k, tx))
                    .child(chico(nombre, 500.0).color(c.sidebar_muted))
                    .child(
                        icon(if *abierta { &i::ABAJO } else { &i::DERECHA }, 12.0)
                            .color(c.sidebar_muted),
                    )
                    .child(spacer())
                    .child(
                        chico(cuantos.to_string(), 400.0)
                            .color(c.sidebar_muted)
                            .cifras(),
                    );
                if cursor {
                    cabeza = cabeza.fill(c.row_selected);
                }
                caja(cabeza)
            }
            Fila::Grupo {
                nombre,
                filas,
                abierto,
                ..
            } => {
                let k = clave.clone();
                // Cerrado, muestra el estado del primero que tenga algo que decir.
                let aviso = (!abierto)
                    .then(|| filas.iter().find_map(|r| estado(r, ahora, t)))
                    .flatten();
                let mut cabeza = row()
                    .role("button")
                    .label(format!("{nombre}, {} threads", filas.len()))
                    .expanded(*abierto)
                    .w_full()
                    .h(32.0)
                    .pl(6.0)
                    .pr(10.0)
                    .gap(6.0)
                    .radius(6.0)
                    .center_y()
                    .cursor(Cursor::Pointer)
                    .hover_fill(c.row_hover)
                    .on_press(move |s: &mut App, tx: &mut Tx| s.plegar(&k, tx))
                    .child(
                        icon(if *abierto { &i::ABAJO } else { &i::DERECHA }, 12.0)
                            .color(c.sidebar_muted),
                    )
                    .child(
                        text(nombre.to_string())
                            .font(sm(500.0))
                            .color(c.sidebar_foreground.alpha(0.75))
                            .truncate()
                            .shrink()
                            .min_w(0.0),
                    )
                    .child(spacer());
                if cursor {
                    cabeza = cabeza.fill(c.row_selected);
                }
                caja(
                    el().w_full().pt(4.0).child(match aviso {
                        Some((dibujo, color, texto)) => cabeza
                            .child(dibujo.ver(color, t))
                            .child(chico(texto, 500.0).color(color)),
                        None => cabeza
                            .child(chico(filas.len().to_string(), 400.0).color(c.secondary_label)),
                    }),
                )
                .fold_glide(deslizar)
                .fold_feather(16.0)
            }
            Fila::Mas(n) => {
                let mas = match n {
                    0 => "Show more".to_owned(),
                    n => format!("Show more ({n})"),
                };
                caja(
                    row()
                        .role("button")
                        .w_full()
                        .h(36.0)
                        .px(10.0)
                        .radius(6.0)
                        .center_y()
                        .cursor(Cursor::Pointer)
                        .fill(if cursor {
                            c.row_selected
                        } else {
                            c.row_selected.alpha(0.0)
                        })
                        .hover_fill(c.row_hover)
                        .on_press(|s: &mut App, _: &mut Tx| s.pedir_mas())
                        .child(chico(mas, 500.0).color(c.sidebar_muted)),
                )
                .fold_glide(deslizar)
                .fold_feather(16.0)
            }
            Fila::Tarjeta(r) | Fila::Fina(r) | Fila::EnGrupo(r, _) | Fila::Hallada(r) => {
                let pinta = Pinta {
                    t,
                    ahora,
                    activa,
                    cursor,
                    borrador,
                    extra: Extra::de(s, f, r, t),
                };
                let cuerpo = match f {
                    Fila::Fina(_) => pinta.fina(r),
                    Fila::EnGrupo(_, ultimo) => pinta.en_grupo(r, *ultimo),
                    Fila::Hallada(_) => pinta.hallada(r),
                    _ => pinta.tarjeta(r),
                };
                let key = r.key.clone();
                let dice = estado(r, ahora, t).map_or_else(|| hora(r, ahora), |e| e.2);
                let cuerpo = cuerpo
                    .role("option")
                    .label(format!("{}, {}, {dice}", r.title, r.project))
                    .a11y_selected(activa)
                    .on_press(move |s: &mut App, tx: &mut Tx| s.tocar_fila(&key, tx));
                let fila = caja(s.con_acciones(cuerpo, r));
                if matches!(f, Fila::Hallada(_)) {
                    fila
                } else {
                    fila.fold_glide(deslizar).fold_feather(16.0)
                }
            }
        }
    })
}

/// Un botón de ícono de 28 por 28.
pub fn boton(id: impl Into<String>, dibujo: &'static Icon, dice: &'static str, t: &Tema) -> El {
    boton_con(id, icon(dibujo, 16.0).color(t.c.sidebar_icon), dice, t)
}

/// Los de los encabezados, más marcados.
pub fn boton_de_arriba(
    id: &'static str,
    dibujo: &'static Icon,
    dice: &'static str,
    t: &Tema,
) -> El {
    let color = t.c.foreground.alpha(0.8);
    boton_con(id, icon(dibujo, 16.0).color(color), dice, t)
}

/// Los del pie de la barra (`SidebarUtilityItem`).
fn de_abajo(
    id: &'static str,
    dibujo: &'static Icon,
    dice: &'static str,
    teclas: &str,
    c: &Tokens<Color>,
) -> El {
    el().key(id)
        .role("button")
        .label(dice)
        .help(match teclas {
            "" => dice.to_owned(),
            _ => format!("{dice} ({teclas})"),
        })
        .size(32.0, 32.0)
        .radius(8.0)
        .center()
        .cursor(Cursor::Pointer)
        .hover_fill(c.row_hover)
        .child(icon(dibujo, 16.0).color(c.sidebar_icon))
}

/// El mismo, con otra cosa adentro.
pub fn boton_con(id: impl Into<String>, adentro: El, dice: impl Into<String>, t: &Tema) -> El {
    let dice = dice.into();
    el().key(id.into())
        .role("button")
        .label(dice.clone())
        .help(dice)
        .w(28.0)
        .h(28.0)
        .radius(8.0)
        .center()
        .cursor(Cursor::Pointer)
        .hover_fill(t.c.accent)
        .child(adentro)
}

/// Dónde empieza el encabezado: después de los botones de la ventana, si están encima.
pub fn orilla(luces: f32) -> f32 {
    if luces > 0.0 { 90.0 } else { 10.0 }
}

/// `text-sm tracking-tight`.
fn marca(peso: f32) -> rune::TextStyle {
    sm(peso).tracking(-0.35)
}

/// Atrás o adelante entre los hilos abiertos.
fn flecha(s: &App, atras: bool) -> El {
    let t = s.tema();
    let (id, dibujo, dice) = match atras {
        true => ("hilo-atras", &i::ATRAS, "Go back"),
        false => ("hilo-adelante", &i::ADELANTE, "Go forward"),
    };
    let b = el()
        .key(id)
        .role("button")
        .label(dice)
        .help(format!("{dice} ({})", if atras { "⌘[" } else { "⌘]" }))
        .w(28.0)
        .h(28.0)
        .radius(8.0)
        .center()
        .child(icon(dibujo, 14.0).color(t.c.sidebar_icon));
    if !s.historial.puede(atras) {
        return b.disabled(true).dim(0.64);
    }
    b.cursor(Cursor::Pointer)
        .hover_fill(t.c.accent)
        .on_press(move |s: &mut App, tx: &mut Tx| s.recorrer(atras, tx))
}

pub fn ver(s: &App, luces: f32) -> El {
    let t = s.tema();
    let c = &t.c;
    let b = &s.barra;
    let angosta = s.angosta();
    let arriba = row()
        .w_full()
        .h(52.0)
        .pl(orilla(luces))
        .pr(12.0)
        .center_y()
        .window_drag()
        .children((!angosta).then(|| {
            boton("plegar-barra", &i::PLEGAR, "Hide sidebar", t)
                .on_press(|s: &mut App, tx: &mut Tx| s.mostrar_barra(false, tx))
        }))
        .child(
            row()
                .ml(12.0)
                .mr(4.0)
                .gap(4.0)
                .center_y()
                .child(text("T4").font(marca(800.0)).color(c.foreground))
                .child(text("Code").font(marca(500.0)).color(c.muted_foreground)),
        )
        .children((!angosta).then(|| flecha(s, true)))
        .children((!angosta).then(|| flecha(s, false)));
    let vacia = b.buscar.text.is_empty();
    let buscar = row()
        .w_full()
        .h(32.0)
        .center_y()
        .children((angosta && vacia).then(|| {
            el().pl(4.0)
                .pr(6.0)
                .child(text("T4").font(marca(800.0)).color(c.foreground))
        }))
        .child(
            row()
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .h(32.0)
                .px(8.0)
                .gap(8.0)
                .radius(6.0)
                .center_y()
                .cursor(Cursor::Text)
                .on_press(|_: &mut App, tx: &mut Tx| tx.focus(BUSCAR, false))
                .child(icon(&i::BUSCAR, 16.0).color(c.sidebar_icon))
                .child(
                    text_input(&b.buscar, sm(if vacia { 500.0 } else { 400.0 }))
                        .mt(1.0)
                        .key(BUSCAR)
                        .label("Search threads")
                        .placeholder("Search", c.sidebar_muted)
                        .color(c.sidebar_foreground)
                        .caret(c.sidebar_foreground, c.primary.alpha(0.35))
                        .no_focus_ring()
                        .grow(1.0)
                        .shrink()
                        .min_w(0.0)
                        .on_edit(|s: &mut App| &mut s.barra.buscar)
                        .on_input_change(|s: &mut App, _: &mut Tx| s.busco())
                        .on_submit(|s: &mut App, tx: &mut Tx| s.entrar(tx)),
                )
                .children((!vacia).then(|| {
                    boton("borrar-busqueda", &i::CERRAR, "Clear search", t)
                        .w(20.0)
                        .h(20.0)
                        .on_press(|s: &mut App, _: &mut Tx| {
                            s.barra.buscar = TextEdit::new("");
                            s.busco();
                        })
                })),
        )
        .children(vacia.then(|| crate::filtro_ver::boton_filtro(s, t)))
        .children(vacia.then(|| {
            boton("nuevo", &i::NUEVO, "New thread", t)
                .help("New thread (⌘N)")
                .on_press(|s: &mut App, tx: &mut Tx| s.hilo_nuevo(tx))
        }));
    let lista = if b.filas.iter().all(|f| matches!(f, Fila::Hueco(_))) {
        let (titulo, detalle) = s.sin_filas();
        col()
            .grow(1.0)
            .w_full()
            .px(18.0)
            .pt(12.0)
            .gap(4.0)
            .child(
                text(titulo)
                    .key("barra-vacia")
                    .font(sm(500.0))
                    .color(c.sidebar_muted),
            )
            .child(chico(detalle, 400.0).color(c.secondary_label))
            .children((angosta && s.sin_equipos()).then(|| crate::chat::conectarse(s, t)))
    } else {
        col()
            .key("barra-rollo")
            .grow(1.0)
            .shrink()
            .min_h(0.0)
            .w_full()
            .scroll(ScrollSpec {
                stick_bottom: false,
            })
            // Arriba de todo se queda arriba: el hilo nuevo tiene que verse.
            .scroll_anchor_off_top()
            .child(
                col()
                    .key("barra-filas")
                    .w_full()
                    .growth(GrowthSpec::default())
                    .virtual_rows(
                        b.filas.len() - b.al_pie,
                        60.0,
                        |s: &App, n| s.barra.filas.get(n).map_or("".into(), Fila::clave),
                        dibujar_fila,
                    )
                    .virtual_row_heights(|s: &App, n| s.barra.filas.get(n).map_or(0.0, Fila::alto))
                    .virtual_row_heights_version(b.version),
            )
    };
    let al_pie = (b.filas.len() - b.al_pie..b.filas.len()).map(|n| dibujar_fila(s, n));
    let al_pie = (b.al_pie > 0).then(|| col().key("barra-al-pie").w_full().children(al_pie));
    let abierta = s.devices.abierta;
    let pie = row()
        .key("pie")
        .w_full()
        .h(48.0)
        .px(8.0)
        .center_y()
        .gap(2.0)
        .child(
            de_abajo("ajustes", &i::ENGRANAJE, "Settings", "⌘,", c)
                .on_press(|s: &mut App, tx: &mut Tx| s.abrir_ajustes(true, tx)),
        )
        .child({
            let sola = b.lado.environments.is_empty() || !crate::TECLAS;
            let b = de_abajo(EQUIPOS, &i::EQUIPOS, "Devices", "", c).on_press(
                move |s: &mut App, tx: &mut Tx| {
                    s.cerrar_globo();
                    s.abrir_devices(!abierta, tx);
                },
            );
            // La tarjeta ya dice qué es.
            let b = if sola {
                b
            } else {
                con_globo(b.help(""), Que::Equipos)
            };
            if abierta { b.fill(c.row_active) } else { b }
        })
        .child(
            de_abajo("uso", &i::CONSUMO, "Usage", "⌘U", c)
                .on_press(|s: &mut App, tx: &mut Tx| s.abrir_uso(true, tx)),
        )
        .children(crate::reunion::SE_PUEDE.then(|| {
            let graba = s.reunion.curso.is_some();
            let dice = if graba {
                "Recording a meeting"
            } else {
                "Meetings"
            };
            let punto = el()
                .pin(None, Some(5.0), Some(5.0), None)
                .size(7.0, 7.0)
                .radius(3.5)
                .fill(c.error);
            de_abajo("reuniones", &i::ONDAS, dice, "", c)
                .on_press(|s: &mut App, tx: &mut Tx| s.abrir_reuniones(true, tx))
                .children(graba.then_some(punto))
        }))
        .children(crate::barra_acciones_ver::deshacer(s, t))
        .children(crate::actualizar_ver::en_la_barra(s, t));
    let tirador = el()
        .key("ancho-barra")
        .role("separator")
        .label("Resize sidebar")
        .pin(None, Some(0.0), Some(-4.0), Some(0.0))
        .w(8.0)
        .paint_order(2)
        .cursor(Cursor::ResizeColumn)
        .on_drag(|s: &mut App, d: &mut rune::Drag, tx: &mut Tx| {
            if d.phase == Phase::Down {
                d.data = s.barra.ancho;
            }
            tx.instant();
            s.ajustar_ancho(d.data + d.dx);
        });
    el().key("barra")
        .w(match angosta {
            true => s.ancho.get(),
            false => b.ancho,
        })
        .h_full()
        .fill(t.barra)
        .border_sides(
            [0.0, if angosta { 0.0 } else { 1.0 }, 0.0, 0.0],
            c.sidebar_border,
        )
        .child(
            col()
                .w_full()
                .h_full()
                // El borde ocupa lugar, como en CSS.
                .pr(1.0)
                .children((!angosta).then_some(arriba))
                .child({
                    let caja = el()
                        .w_full()
                        .h(if angosta { 52.0 } else { 50.0 })
                        .pt(if angosta { 10.0 } else { 8.0 })
                        .pl(8.0)
                        .pr(8.0)
                        .child(buscar);
                    if angosta {
                        caja.fill(t.encabezado)
                            .border_sides([0.0, 0.0, 1.0, 0.0], t.encabezado_borde)
                    } else {
                        caja
                    }
                })
                .child(
                    col()
                        .key(LISTA)
                        .role("listbox")
                        .label("Threads")
                        .focusable(true)
                        .no_focus_ring()
                        .grow(1.0)
                        .shrink()
                        .min_h(0.0)
                        .w_full()
                        .child(lista)
                        .children(al_pie),
                )
                .child(pie),
        )
        .children((!angosta).then_some(tirador))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::inventada;

    fn claves(f: &[Fila]) -> Vec<String> {
        f.iter().map(|f| f.clave().into_owned()).collect()
    }

    #[test]
    fn aplana_las_secciones() {
        let lado = inventada::variada(1_000_000_000);
        let nada = HashSet::new();
        let f = aplanar(&lado, Vec::new(), &nada, "", 5000.0, false);
        // Fijados y activos no llevan título; lo demás va contra el pie.
        assert!(matches!(f[0], Fila::Tarjeta(_)));
        let hueco = f.iter().position(|f| matches!(f, Fila::Hueco(_))).unwrap();
        assert!(matches!(
            f[hueco + 1],
            Fila::Seccion(Section::Working, 3, true)
        ));
        assert_eq!(f.iter().map(Fila::alto).sum::<f32>(), 5000.0);
        assert!(matches!(f.last(), Some(Fila::Mas(30))));
        // Un grupo junta sus hilos detrás de su título.
        let g = f
            .iter()
            .position(|f| matches!(f, Fila::Grupo { .. }))
            .unwrap();
        assert!(matches!(
            &f[g..g + 4],
            [
                _,
                Fila::EnGrupo(_, false),
                Fila::EnGrupo(_, false),
                Fila::EnGrupo(_, true)
            ]
        ));
        let distintas: HashSet<_> = claves(&f).into_iter().collect();
        assert_eq!(distintas.len(), f.len(), "las claves no se repiten");

        let plegadas = HashSet::from([f[g].clave().into_owned(), "seccion:settled".into()]);
        let p = aplanar(&lado, Vec::new(), &plegadas, "", 0.0, false);
        assert_eq!(
            p.len(),
            f.len() - 3 - 13 - 1,
            "sin lugar de sobra no hay hueco"
        );
    }

    #[test]
    fn busca_en_lo_que_se_ve() {
        let lado = inventada::variada(1_000_000_000);
        let buscar = |b| aplanar(&lado, Vec::new(), &HashSet::new(), b, 900.0, false);
        assert_eq!(buscar("  settings PAGE").len(), 3);
        assert_eq!(buscar("garden").len(), 1, "por proyecto");
        assert_eq!(buscar("feature/already").len(), 1, "por rama");
        assert_eq!(buscar("#131").len(), 1, "por número de PR");
        assert!(buscar("no existe").is_empty());
    }

    #[test]
    fn el_teclado_saltea_el_hueco() {
        let mut b = Barra::nueva(None, []);
        b.poner(Arc::new(inventada::variada(1_000_000_000)));
        b.poner_alto(4000.0, false);
        b.mover(1);
        assert_eq!(b.cursor.as_deref(), Some(&*b.filas[0].clave()));
        for _ in 0..100 {
            b.mover(1);
            assert!(!matches!(b.bajo_cursor(), None | Some(Fila::Hueco(_))));
        }
        assert!(matches!(b.bajo_cursor(), Some(Fila::Mas(_))));
        b.mover(-1000);
        assert_eq!(b.cursor.as_deref(), Some(&*b.filas[0].clave()));
    }
}
