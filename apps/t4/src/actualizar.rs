//! Enterarse de una versión nueva, bajarla y ponerla; y volver a la anterior.
//!
//! Sigue a `desktopUpdate.logic.ts` y `SidebarUpdatePill.tsx` de T3 Code (MIT): mira al abrir y cada
//! una hora, un clic la baja y otro cierra la app y la abre cambiada. A diferencia de T3 no pregunta
//! antes de cerrar: los agentes corren en el servidor y siguen. Lo que toca el disco y la red es de
//! [`t4_update`], y va en un hilo aparte menos el cambio, que es lo último antes de cerrarse.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use rune::{QuitResponse, Tx};
use t4_update::{Feed, Release, Version};

use crate::app::App;

/// Cada cuánto se mira solo.
const CADA: i64 = 60 * 60_000;

#[derive(Clone, Debug, Default, PartialEq)]
pub enum Paso {
    #[default]
    Nada,
    Buscando,
    AlDia,
    /// Hay una y no se bajó.
    Hay(Release),
    /// De 0 a 1.
    Bajando(Release, f32),
    /// Bajada y comprobada, en esa carpeta.
    Lista(Release, PathBuf),
}

/// Con qué se va a abrir la próxima vez.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cambio {
    Nueva,
    Anterior,
}

#[derive(Debug)]
enum Carta {
    Ultima(Result<Release, String>),
    Va(f32),
    Bajo(Result<PathBuf, String>),
}

#[derive(Default)]
pub struct Actualizar {
    /// De dónde salen, si esta copia se armó para actualizarse.
    pub fuente: Option<Feed>,
    /// La app que se reemplaza: el paquete desde el que corre.
    pub paquete: Option<PathBuf>,
    /// En Android la cambia el sistema: acá se le pasa el instalador.
    pub instala: Option<fn(&Path)>,
    /// Donde se baja la nueva y se guarda la anterior.
    pub carpeta: Option<PathBuf>,
    pub paso: Paso,
    pub falla: Option<String>,
    /// La que se guardó al actualizar.
    pub anterior: Option<Version>,
    /// Se volvió atrás desde esta: no se vuelve a ofrecer sola.
    pub omitida: Option<String>,
    /// La app se está cerrando para esto.
    pub cambio: Option<Cambio>,
    /// Se cambió, y al terminar se abre esta.
    pub abre: Option<PathBuf>,
    /// Cuándo mirar solo.
    proxima: i64,
    buzon: Arc<Mutex<Vec<Carta>>>,
}

impl Actualizar {
    pub fn puede(&self) -> bool {
        let pone = self.paquete.is_some() || self.instala.is_some();
        self.fuente.is_some() && pone && self.carpeta.is_some()
    }

    fn guardada(&self) -> Option<PathBuf> {
        Some(self.carpeta.as_ref()?.join("previous").join(t4_update::APP))
    }

    /// La versión que se ofrece abajo en la barra. La que se dejó atrás a propósito, no.
    pub fn se_ofrece(&self) -> Option<&Release> {
        let r = match &self.paso {
            Paso::Hay(r) if self.omitida.as_deref() != Some(&*r.version.to_string()) => r,
            Paso::Bajando(r, _) | Paso::Lista(r, _) => r,
            _ => return None,
        };
        Some(r)
    }

    /// `getDesktopUpdateButtonTooltip`.
    pub fn dice(&self) -> String {
        let toque = if self.instala.is_some() {
            "Tap"
        } else {
            "Click"
        };
        match &self.paso {
            Paso::Hay(r) if self.falla.is_some() => {
                format!("Download failed for {}. {toque} to retry.", r.version)
            }
            Paso::Hay(r) => format!("Update {} ready to download", r.version),
            Paso::Bajando(_, va) => {
                format!("Downloading update ({}%)", (va * 100.0).floor() as u32)
            }
            Paso::Lista(r, _) if self.falla.is_some() => {
                format!("Install failed for {}. {toque} to retry.", r.version)
            }
            Paso::Lista(r, _) if self.instala.is_some() => {
                format!("Update {} downloaded. {toque} to install.", r.version)
            }
            Paso::Lista(r, _) => format!(
                "Update {} downloaded. Click to restart and install.",
                r.version
            ),
            _ => String::new(),
        }
    }
}

impl App {
    /// Solo la app empaquetada se actualiza. Las que se compilan para probar, no.
    pub fn preparar_actualizar(&mut self) {
        let a = &mut self.actualizar;
        a.carpeta = self.almacen.as_ref().map(|al| al.raiz().join("update"));
        if rune::is_headless() {
            return;
        }
        a.fuente = option_env!("T4_FEED")
            .zip(option_env!("T4_FEED_KEY"))
            .and_then(|(de, llave)| Feed::new(de, llave).ok());
        if cfg!(target_os = "android") {
            a.instala = Some(|apk| {
                if let Some(instalar) = crate::INSTALAR.get() {
                    instalar(apk);
                }
            });
            // Lo que se bajó la vez pasada: ya se instaló, o hay una más nueva.
            if let Some(c) = &a.carpeta {
                let _ = std::fs::remove_dir_all(c);
            }
            return;
        }
        let exe = std::env::current_exe().ok();
        a.paquete = exe.and_then(|e| t4_update::bundle_of(&e));
        self.mirar_anterior();
    }

    pub fn mirar_anterior(&mut self) {
        let a = &mut self.actualizar;
        if let (Some(app), Some(guardada)) = (&a.paquete, a.guardada()) {
            t4_update::recover(app, &guardada);
        }
        a.anterior = a
            .guardada()
            .filter(|p| p.exists())
            .and_then(|p| t4_update::version_of(&p).ok());
    }

    fn en_otro_hilo(&self, f: impl FnOnce(&Feed, &dyn Fn(Carta)) + Send + 'static) {
        let Some(fuente) = self.actualizar.fuente.clone() else {
            return;
        };
        let (buzon, avisar) = (self.actualizar.buzon.clone(), self.avisar.clone());
        std::thread::spawn(move || {
            f(&fuente, &|carta| {
                buzon
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .push(carta);
                if let Some(avisar) = &avisar {
                    avisar();
                }
            });
        });
    }

    pub fn buscar_version(&mut self) {
        let libre = !matches!(
            self.actualizar.paso,
            Paso::Buscando | Paso::Bajando(..) | Paso::Lista(..)
        );
        self.actualizar.proxima = self.ahora_ms() + CADA;
        if self.actualizar.puede() && libre {
            self.actualizar.paso = Paso::Buscando;
            self.actualizar.falla = None;
            self.en_otro_hilo(|fuente, contar| contar(Carta::Ultima(fuente.latest())));
        }
    }

    /// El botón: lo que toque según cómo está.
    pub fn seguir_actualizando(&mut self, tx: &mut Tx) {
        match &self.actualizar.paso {
            Paso::Buscando | Paso::Bajando(..) => {}
            Paso::Nada | Paso::AlDia => self.buscar_version(),
            Paso::Hay(r) => {
                let (r, carpeta) = (r.clone(), self.actualizar.carpeta.clone());
                let Some(carpeta) = carpeta.map(|c| c.join("next")) else {
                    return;
                };
                self.actualizar.falla = None;
                self.actualizar.paso = Paso::Bajando(r.clone(), 0.0);
                self.en_otro_hilo(move |fuente, contar| {
                    let bajo = fuente.fetch(&r, &carpeta, &|va| contar(Carta::Va(va)));
                    contar(Carta::Bajo(bajo));
                });
            }
            Paso::Lista(_, nueva) => match self.actualizar.instala {
                Some(instalar) => instalar(nueva),
                None => self.cambiar_version(Cambio::Nueva, tx),
            },
        }
    }

    /// Se cierra como con ⌘Q: guarda todo y pregunta si algo no se puede guardar.
    pub fn cambiar_version(&mut self, cambio: Cambio, tx: &mut Tx) {
        self.actualizar.falla = None;
        self.actualizar.cambio = Some(cambio);
        tx.request_quit();
    }

    /// Lo último antes de cerrarse: si había que cambiar de versión, se cambia. Si no se puede, la
    /// app no se cierra y dice por qué.
    pub fn cerrar_o_cambiar(&mut self) -> QuitResponse {
        let Some(cambio) = self.actualizar.cambio.take() else {
            return QuitResponse::Quit;
        };
        let a = &mut self.actualizar;
        let nueva = match (cambio, &a.paso) {
            (Cambio::Nueva, Paso::Lista(_, app)) => Some(app.clone()),
            (Cambio::Anterior, _) => a.guardada(),
            _ => None,
        };
        let (Some(app), Some(nueva), Some(guardada)) = (a.paquete.clone(), nueva, a.guardada())
        else {
            return QuitResponse::Quit;
        };
        if let Err(por) = t4_update::swap(&app, &nueva, &guardada) {
            a.falla = Some(por);
            // Si lo dañado es lo que se bajó, hay que bajarlo de nuevo.
            if let Paso::Lista(r, app) = &a.paso
                && !t4_update::is_whole(app)
            {
                a.paso = Paso::Hay(r.clone());
            }
            return QuitResponse::Defer;
        }
        a.omitida = (cambio == Cambio::Anterior).then(|| crate::VERSION.to_owned());
        a.abre = Some(app.clone());
        if let Some(c) = &a.carpeta {
            let _ = std::fs::remove_dir_all(c.join("next"));
        }
        if !rune::is_headless() {
            let casa = std::env::var("T4_HOME").ok().map(|c| ("T4_HOME", c));
            let casa: Vec<_> = casa.into_iter().collect();
            // Ya está cambiada: si no se abre sola, se abre a mano.
            let _ = t4_update::open_after(std::process::id(), &app, &casa);
        }
        QuitResponse::Quit
    }

    pub fn poll_actualizar(&mut self) -> bool {
        let llego = std::mem::take(
            &mut *self
                .actualizar
                .buzon
                .lock()
                .unwrap_or_else(PoisonError::into_inner),
        );
        let cambio = !llego.is_empty();
        for carta in llego {
            let a = &mut self.actualizar;
            let paso = std::mem::take(&mut a.paso);
            a.paso = match (carta, paso) {
                (Carta::Ultima(Ok(r)), _) => match crate::VERSION.parse::<Version>() {
                    Ok(esta) if r.version > esta => Paso::Hay(r),
                    _ => Paso::AlDia,
                },
                (Carta::Ultima(Err(por)), _) => {
                    a.falla = Some(por);
                    Paso::Nada
                }
                (Carta::Va(va), Paso::Bajando(r, _)) => Paso::Bajando(r, va),
                (Carta::Bajo(Ok(app)), Paso::Bajando(r, _)) => Paso::Lista(r, app),
                (Carta::Bajo(Err(por)), Paso::Bajando(r, _)) => {
                    a.falla = Some(por);
                    Paso::Hay(r)
                }
                (_, paso) => paso,
            };
        }
        if self.actualizar.puede() && self.actualizar.proxima <= self.ahora_ms() {
            self.buscar_version();
            return true;
        }
        cambio
    }
}
