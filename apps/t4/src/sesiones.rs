//! Traer al navegador de T4 las sesiones iniciadas en otro navegador de esta Mac.
//!
//! El navegador de T4 corre en el servidor de T3, que no recibe cookies: se arma aparte la carpeta de
//! su perfil y se cambia por la que está en uso. Por eso solo se puede si ese T3 corre en esta Mac.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use rune::{Align, Cursor, El, Side, Tx, col, icon, row, spacer, text};
use t3_actions::config::Config;
use t3_state::Link;
use t3_wire::Client;
use t3_wire::preview::{self, PROFILE};
use t4_sesiones::{Cookies, Falla, Origen};

use crate::app::App;
use crate::barra::{boton_con, boton_de_arriba};
use crate::iconos as i;
use crate::navegador::{Estado, girando};
use crate::navegador_red::{Aviso, Salida, decir, hilo};
use crate::panel::caja_menu;
use crate::tema::{Tema, chico, sm};

pub struct Sesiones {
    pub menu: bool,
    /// Los navegadores de esta Mac, cuando ya se miró.
    pub hay: Option<Vec<Origen>>,
    /// De dónde se está copiando.
    pub copiando: Option<Origen>,
    /// Las pestañas que hay que volver a abrir al terminar.
    esperan: Vec<(u64, String)>,
    pub soporte: PathBuf,
    pub clave: fn(&Origen) -> Result<Vec<u8>, Falla>,
}

impl Default for Sesiones {
    fn default() -> Self {
        // Las pruebas ponen un navegador inventado: nunca se mira el de la persona.
        let casa = match cfg!(test) {
            true => None,
            false => std::env::home_dir(),
        };
        Self {
            menu: false,
            hay: None,
            copiando: None,
            esperan: Vec::new(),
            soporte: casa
                .map(|c| c.join("Library/Application Support"))
                .unwrap_or_default(),
            clave: match cfg!(test) {
                true => |_| Err(Falla::SinPermiso),
                false => t4_sesiones::clave,
            },
        }
    }
}

/// Un perfil nuevo, listo para tomar el lugar del que está en uso.
pub struct Armado {
    nuevo: PathBuf,
    destino: PathBuf,
    ilegibles: usize,
}

impl Drop for Armado {
    fn drop(&mut self) {
        // Si se llegó a usar, ya no está acá.
        let _ = std::fs::remove_dir_all(&self.nuevo);
    }
}

/// La carpeta de datos de ese T3, si de verdad es de esta Mac: `localhost` puede ser un túnel.
pub fn carpeta_de_t3(c: &Client) -> Result<PathBuf, String> {
    let c = c.call("server.getConfig", &serde_json::json!({}));
    let c = c.map_err(|e| decir(&e))?;
    let c = Config::read(&serde_json::from_str(c.get()).map_err(|e| e.to_string())?);
    let suya = c.state_dir.map(PathBuf::from).filter(|d| {
        let id = std::fs::read_to_string(d.join("environment-id"));
        id.is_ok_and(|id| id.trim() == c.environment)
    });
    suya.ok_or_else(|| "Sign-ins can only be copied to a T3 that runs on this Mac".into())
}

/// Cómo se llama un perfil mientras se arma.
const A_MEDIAS: &str = "t4-a-medias-";

/// Lo que quedó si T4 se cerró en medio de una copia: son sesiones, no tienen que quedar tiradas.
fn limpiar(navegador: &Path) {
    for e in std::fs::read_dir(navegador).into_iter().flatten().flatten() {
        if e.file_name().to_string_lossy().starts_with(A_MEDIAS) {
            let _ = std::fs::remove_dir_all(e.path());
        }
    }
}

fn armar(
    link: &Link,
    o: &Origen,
    clave: fn(&Origen) -> Result<Vec<u8>, Falla>,
) -> Result<Armado, String> {
    let c = link.client().ok_or("This server is not connected")?;
    let datos = carpeta_de_t3(&c)?;
    let casa = datos.parent().unwrap_or(&datos);
    let programa = t4_sesiones::chromium(casa)
        .ok_or("Open a page here first, so T3 downloads its browser. Then try again.")?;
    let de = clave(o).and_then(|k| t4_sesiones::leer(&o.carpeta, &k));
    let Cookies { todas, ilegibles } = de.map_err(|e| e.to_string())?;
    if todas.is_empty() {
        return Err(match ilegibles {
            0 => Falla::Nada.to_string(),
            _ => format!("{} locks its sign-ins with a key T4 can't use", o.navegador),
        });
    }
    let navegador = datos.join("server-browser");
    limpiar(&navegador);
    let destino = navegador.join("profiles").join(PROFILE);
    let armado = Armado {
        nuevo: navegador.join(format!("{A_MEDIAS}{}", t3_wire::new_id())),
        ilegibles,
        destino,
    };
    // Primero las que había: donde se entró a mano desde T4 se sigue adentro.
    let mut cookies = t4_sesiones::las_de_antes(&armado.destino).todas;
    cookies.extend(todas);
    t4_sesiones::llenar(&programa, &armado.nuevo, &cookies).map_err(|e| e.to_string())?;
    Ok(armado)
}

/// Pone el perfil nuevo en lugar del que está en uso. El servidor cierra las pestañas que lo usan.
fn cambiar(link: &Link, a: &Armado) -> Result<(), String> {
    let c = link.client().ok_or("This server is not connected")?;
    if let Some(p) = a.destino.parent() {
        std::fs::create_dir_all(p).map_err(|e| e.to_string())?;
    }
    let mut falla = String::new();
    // Otro aparato puede abrir una pestaña justo en el medio.
    for _ in 0..3 {
        preview::clear_profile(&c, PROFILE).map_err(|e| decir(&e))?;
        match std::fs::rename(&a.nuevo, &a.destino) {
            Ok(()) => return Ok(()),
            Err(e) => falla = e.to_string(),
        }
    }
    Err(format!("Could not save the sign-ins: {falla}"))
}

fn buscar(soporte: &Path, salida: &Salida) {
    let (soporte, salida) = (soporte.to_owned(), salida.clone());
    hilo("t4-navegadores", move || {
        salida.mandar(Aviso::Navegadores(t4_sesiones::origenes(&soporte)));
    });
}

impl App {
    /// El entorno del navegador que se ve, si se le pueden traer sesiones.
    fn trae_sesiones(&self) -> Option<Arc<str>> {
        let p = self.nav.pestana(self.navegador_a_la_vista()?)?;
        let e = &p.hilo.environment;
        (cfg!(target_os = "macos") && self.es_esta_pc(e)).then(|| e.clone())
    }

    pub fn menu_de_sesiones(&mut self) {
        let s = &mut self.nav.sesiones;
        s.menu = !s.menu;
        if s.menu {
            s.hay = None;
            buscar(&s.soporte, &self.nav.salida);
        }
    }

    pub fn traer_sesiones(&mut self, o: Origen) {
        let Some(e) = self.trae_sesiones() else {
            return;
        };
        let Some(link) = self.nav.link(&e) else {
            return self.nav.avisar("This server is not connected");
        };
        let s = &mut self.nav.sesiones;
        s.menu = false;
        if s.copiando.is_some() {
            return;
        }
        s.copiando = Some(o.clone());
        let (salida, clave) = (self.nav.salida.clone(), s.clave);
        hilo("t4-sesiones", move || {
            let r = armar(&link, &o, clave);
            salida.mandar(Aviso::SesionesListas(e, r));
        });
    }

    /// Ya está todo leído: ahora sí se cierran las pestañas que usan el perfil.
    pub fn sesiones_listas(&mut self, e: &Arc<str>, r: Result<Armado, String>) {
        let armado = match r {
            Ok(a) => a,
            Err(e) => return self.sesiones_puestas(Err(e)),
        };
        let Some(link) = self.nav.link(e) else {
            return self.sesiones_puestas(Err("This server is not connected".into()));
        };
        self.nav.sesiones.esperan = self.nav.apartar(e, PROFILE);
        let salida = self.nav.salida.clone();
        hilo("t4-sesiones", move || {
            let r = cambiar(&link, &armado).map(|()| armado.ilegibles);
            salida.mandar(Aviso::SesionesPuestas(r));
        });
    }

    pub fn sesiones_puestas(&mut self, r: Result<usize, String>) {
        for (id, url) in std::mem::take(&mut self.nav.sesiones.esperan) {
            self.abrir_en_el_servidor(id, url);
        }
        let Some(o) = self.nav.sesiones.copiando.take() else {
            return;
        };
        let de = o.navegador;
        self.nav.avisar(match r {
            Ok(0) => format!("Sign-ins copied from {de}"),
            Ok(n) => format!("Sign-ins copied from {de}. {n} cookies could not be read."),
            Err(e) => e,
        });
    }
}

/// El botón de arriba del panel, al lado de los que lo agrandan y lo cierran.
pub fn boton(s: &App, t: &Tema) -> Option<El> {
    s.trae_sesiones()?;
    let que = &s.nav.sesiones;
    Some(match &que.copiando {
        Some(o) => {
            let dice = format!("Copying sign-ins from {}…", o.navegador);
            let aro = girando(16.0, t.c.foreground.alpha(0.8));
            boton_con("traer-sesiones", aro, dice, t).disabled(true)
        }
        None => boton_de_arriba(
            "traer-sesiones",
            &i::LLAVE,
            "Import sign-ins from your browser",
            t,
        )
        .expanded(que.menu)
        .on_press(|s: &mut App, _: &mut Tx| s.menu_de_sesiones()),
    })
}

fn renglon(n: usize, o: &Origen, con_perfil: bool, t: &Tema) -> El {
    let cual = o.clone();
    let dice = match con_perfil {
        true => format!("{}, {}", o.navegador, o.perfil),
        false => o.navegador.to_owned(),
    };
    row()
        .key(format!("sesiones-de-{n}"))
        .role("menuitem")
        .label(dice)
        .w_full()
        .h(32.0)
        .px(8.0)
        .gap(8.0)
        .radius(6.0)
        .center_y()
        .cursor(Cursor::Pointer)
        .hover_fill(t.c.accent)
        .on_press(move |s: &mut App, _: &mut Tx| s.traer_sesiones(cual.clone()))
        .child(icon(&i::MUNDO, 16.0).color(t.c.muted_foreground))
        .child(
            text(o.navegador)
                .font(sm(400.0))
                .color(t.c.foreground)
                .shrink_by(0.0),
        )
        .child(spacer())
        .children(con_perfil.then(|| {
            chico(o.perfil.clone(), 400.0)
                .color(t.c.muted_foreground)
                .truncate()
                .shrink()
                .min_w(0.0)
        }))
}

pub fn flotante(s: &App) -> Option<El> {
    if !s.nav.sesiones.menu {
        return None;
    }
    s.trae_sesiones()?;
    let t = s.tema();
    let gris = |dice: &'static str| {
        chico(dice, 400.0)
            .color(t.c.muted_foreground)
            .wrap()
            .w_full()
    };
    let hay = s.nav.sesiones.hay.as_deref();
    let todos = hay.unwrap_or_default();
    let repetido = |o: &Origen| todos.iter().filter(|x| x.navegador == o.navegador).count() > 1;
    let menu = caja_menu("menu-sesiones", 288.0, t)
        .child(
            text("Import sign-ins")
                .font(sm(500.0))
                .color(t.c.foreground)
                .px(8.0)
                .py(6.0),
        )
        .children(
            todos
                .iter()
                .enumerate()
                .map(|(n, o)| renglon(n, o, repetido(o), t)),
        )
        .children(hay.is_some_and(<[_]>::is_empty).then(|| {
            col()
                .px(8.0)
                .py(4.0)
                .child(gris("No browser to copy from was found on this Mac."))
        }))
        .child(
            col()
                .w_full()
                .px(8.0)
                .pt(6.0)
                .pb(6.0)
                .gap(6.0)
                .child(gris(
                    "macOS asks for your Mac password to unlock them. Your open pages reload.",
                ))
                .child(gris(
                    "An agent in a thread can use the pages you open in it, with your accounts.",
                )),
        );
    Some(
        menu.anchored("traer-sesiones", Side::Bottom, Align::End, 4.0)
            .modal(true, |s: &mut App| s.nav.sesiones.menu = false),
    )
}

/// Las pestañas de un entorno que usan ese perfil, para volver a abrirlas.
impl crate::navegador::Navegador {
    fn apartar(&mut self, entorno: &str, perfil: &str) -> Vec<(u64, String)> {
        let mut van = Vec::new();
        for p in &mut self.pestanas {
            let suya = |t: &&preview::Tab| t.profile_id.as_deref() == Some(perfil);
            let Some(t) = p.tab().filter(suya) else {
                continue;
            };
            if *p.hilo.environment != *entorno {
                continue;
            }
            let (tab, url) = (t.tab_id.clone(), p.url().to_owned());
            self.cerradas.insert(tab);
            p.viva = None;
            if let Some(x) = p.pintor.take() {
                x.cerrar();
            }
            p.estado = Estado::Abriendo(url.clone());
            van.push((p.id, url));
        }
        van
    }
}
