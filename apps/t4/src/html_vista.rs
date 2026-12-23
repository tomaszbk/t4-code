//! Vista previa inline de `html_render` dentro del chat:
//! - Pide la URL firmada en segundo plano (`assets.createUrl`) con `#t3-theme=...`.
//! - Delega la captura a PNG al motor nativo (`WKWebView` en Mac, `WebView` oculto en Android).
//! - Decodifica la imagen en su propio `ImageCache` y la pinta inline al ancho del chat, con
//!   botón/toque para abrir la versión interactiva completa. Si falla o todavía está cargando,
//!   muestra una tarjeta limpia con botón "Open".

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use rune::{Cursor, El, Image, ImageCache, SurfaceFit, Tx, Waker, col, el, icon, row, text};
use session_view::palette::Pal;

use crate::app::App;
use crate::iconos as i;
use crate::medios::Medios;
use crate::tema::{sm, xs};

const ALTO_DEFECTO: f32 = 320.0;
const ALTO_MIN: f32 = 80.0;
const ALTO_MAX: f32 = 1600.0;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Clave {
    id: String,
    oscuro: bool,
    ancho: u32,
}

enum Estado {
    PidiendoUrl,
    Capturando,
    Lista {
        imagen: Image,
        ancho: f32,
        alto: f32,
    },
    Fallo,
}

pub struct PedidoCaptura {
    pub seq: u64,
    pub url: String,
    pub ancho: u32,
    pub alto: u32,
    pub escala: f32,
}

#[derive(Default)]
struct Caja {
    medios: Option<Arc<Mutex<Medios>>>,
    waker: Option<Waker>,
    cache_img: Option<Arc<ImageCache>>,
    ancho_chat: f32,
    escala: f32,
    fragmento_claro: String,
    fragmento_oscuro: String,
    seq: u64,
    en_curso: HashMap<u64, (Clave, f32)>,
    estados: HashMap<Clave, Estado>,
    por_capturar: Vec<PedidoCaptura>,
    capturadas: Vec<(u64, Option<Vec<u8>>)>,
    cambio: bool,
}

static VERSION: AtomicU64 = AtomicU64::new(1);
static CAJA: OnceLock<Mutex<Caja>> = OnceLock::new();

fn caja() -> &'static Mutex<Caja> {
    CAJA.get_or_init(|| {
        Mutex::new(Caja {
            ancho_chat: 680.0,
            escala: 2.0,
            ..Caja::default()
        })
    })
}

fn tocar() {
    VERSION.fetch_add(1, Ordering::AcqRel);
    let waker = {
        let mut g = caja().lock().unwrap_or_else(PoisonError::into_inner);
        g.cambio = true;
        g.waker.clone()
    };
    if let Some(w) = waker {
        w();
    }
}

/// Versión global para invalidar filas Markdown con bloques `~~~~~~~~t4-host`.
pub fn version() -> u64 {
    VERSION.load(Ordering::Acquire)
}

/// Conecta el despertador y los medios al iniciar la app.
pub fn conectar(medios: Arc<Mutex<Medios>>, waker: Waker) {
    let mut g = caja().lock().unwrap_or_else(PoisonError::into_inner);
    g.medios = Some(medios);
    g.waker = Some(waker);
    g.cache_img = Some(Arc::new(ImageCache::new(Arc::new(tocar))));
}

/// Actualiza ancho del chat, escala y fragmentos de tema antes de dibujar.
pub fn actualizar_entorno(ancho: f32, escala: f32, frag_claro: String, frag_oscuro: String) {
    let mut g = caja().lock().unwrap_or_else(PoisonError::into_inner);
    if ancho > 120.0 {
        g.ancho_chat = ancho;
    }
    if escala > 0.5 {
        g.escala = escala.clamp(1.0, 2.0);
    }
    g.fragmento_claro = frag_claro;
    g.fragmento_oscuro = frag_oscuro;
}

/// Entrega desde Android (JNI) o macOS (`WKWebView`) el PNG de una captura terminada.
pub fn entregar_captura(seq: u64, png: Option<Vec<u8>>) {
    {
        let mut g = caja().lock().unwrap_or_else(PoisonError::into_inner);
        g.capturadas.push((seq, png));
    }
    tocar();
}

/// Procesa solicitudes listas para capturar y PNGs recién llegados. Devuelve `true` si cambió algo.
pub fn poll() -> bool {
    let (cambio_previo, pedidos, llegadas, cache_img) = {
        let mut g = caja().lock().unwrap_or_else(PoisonError::into_inner);
        let cambio = std::mem::replace(&mut g.cambio, false);
        let pedidos = std::mem::take(&mut g.por_capturar);
        let llegadas = std::mem::take(&mut g.capturadas);
        let cache = g.cache_img.clone();
        if pedidos.is_empty() && llegadas.is_empty() {
            return cambio;
        }
        (cambio, pedidos, llegadas, cache)
    };

    for p in pedidos {
        if let Some(f) = crate::CAPTURAR_HTML.get() {
            f(p.seq, &p.url, p.ancho, p.alto, p.escala);
        } else {
            // Sin motor de captura disponible (p.ej. tests headless sin hook): queda la tarjeta.
            entregar_captura(p.seq, None);
        }
    }

    let mut cambio = cambio_previo;
    if !llegadas.is_empty() {
        let resueltas: Vec<_> = {
            let mut g = caja().lock().unwrap_or_else(PoisonError::into_inner);
            llegadas
                .into_iter()
                .filter_map(|(seq, png)| g.en_curso.remove(&seq).map(|(c, e)| (c, e, png)))
                .collect()
        };
        let mut listas = Vec::with_capacity(resueltas.len());
        for (clave, _escala, png) in resueltas {
            let nuevo = match (png, &cache_img) {
                (Some(bytes), Some(cache)) if !bytes.is_empty() => {
                    let bytes: Arc<[u8]> = bytes.into();
                    let dims = dimensiones_png(&bytes);
                    let imagen = cache.load(bytes);
                    let ancho = clave.ancho as f32;
                    let alto = match dims {
                        Some((w, h)) if w > 0 && h > 0 => {
                            (ancho * h as f32 / w as f32).clamp(ALTO_MIN, ALTO_MAX)
                        }
                        _ => ALTO_DEFECTO,
                    };
                    Estado::Lista {
                        imagen,
                        ancho,
                        alto,
                    }
                }
                _ => Estado::Fallo,
            };
            listas.push((clave, nuevo));
        }
        if !listas.is_empty() {
            let mut g = caja().lock().unwrap_or_else(PoisonError::into_inner);
            for (clave, nuevo) in listas {
                g.estados.insert(clave, nuevo);
            }
            cambio = true;
        }
    }
    if cambio {
        VERSION.fetch_add(1, Ordering::AcqRel);
    }
    cambio
}

fn dimensiones_png(bytes: &[u8]) -> Option<(u32, u32)> {
    // Cabecera PNG IHDR: 8 bytes firma + 4 len + 4 "IHDR" + 4 width + 4 height.
    if bytes.len() < 24 || &bytes[..8] != b"\x89PNG\r\n\x1a\n" {
        return None;
    }
    let w = u32::from_be_bytes(bytes[16..20].try_into().ok()?);
    let h = u32::from_be_bytes(bytes[20..24].try_into().ok()?);
    Some((w, h))
}

fn pedir_si_falta(
    id: &str,
    titulo: &str,
    alto_hint: f32,
    oscuro: bool,
) -> (Clave, Option<Image>, Option<(f32, f32)>, bool) {
    let mut g = caja().lock().unwrap_or_else(PoisonError::into_inner);
    let ancho_chat = g.ancho_chat.clamp(240.0, 728.0);
    let ancho = ((ancho_chat / 32.0).round() as u32 * 32).max(256);
    let clave = Clave {
        id: id.to_owned(),
        oscuro,
        ancho,
    };
    let respaldo = g
        .estados
        .iter()
        .filter(|(k, _)| k.id == id && k.oscuro == oscuro)
        .filter_map(|(k, v)| match v {
            Estado::Lista {
                imagen,
                ancho: w,
                alto: h,
            } if imagen.is_ready() && imagen.error().is_none() => {
                Some((k.ancho.abs_diff(ancho), imagen.clone(), *w, *h))
            }
            _ => None,
        })
        .min_by_key(|(diff, _, _, _)| *diff)
        .map(|(_, img, w, h)| {
            let esc = if w > ancho_chat { ancho_chat / w } else { 1.0 };
            (
                img,
                (w * esc).max(80.0),
                (h * esc).clamp(ALTO_MIN, ALTO_MAX),
            )
        });
    if let Some(est) = g.estados.get(&clave) {
        return match est {
            Estado::Lista {
                imagen,
                ancho: w,
                alto: h,
            } if imagen.is_ready() && imagen.error().is_none() => {
                let esc = if *w > ancho_chat {
                    ancho_chat / *w
                } else {
                    1.0
                };
                (
                    clave,
                    Some(imagen.clone()),
                    Some(((*w * esc).max(80.0), (*h * esc).clamp(ALTO_MIN, ALTO_MAX))),
                    false,
                )
            }
            Estado::Lista { .. } | Estado::PidiendoUrl | Estado::Capturando => {
                if let Some((img, w, h)) = respaldo {
                    (clave, Some(img), Some((w, h)), false)
                } else {
                    (clave, None, None, true)
                }
            }
            Estado::Fallo => (clave, None, None, false),
        };
    }

    // Si no hay capturador registrado (p.ej. tests sin ventana), usamos el respaldo si existe.
    if crate::CAPTURAR_HTML.get().is_none() {
        return match respaldo {
            Some((img, w, h)) => (clave, Some(img), Some((w, h)), false),
            None => (clave, None, None, false),
        };
    }
    let Some(medios) = g.medios.clone() else {
        return match respaldo {
            Some((img, w, h)) => (clave, Some(img), Some((w, h)), false),
            None => (clave, None, None, false),
        };
    };
    let escala = g.escala;
    let fragmento = if oscuro {
        g.fragmento_oscuro.clone()
    } else {
        g.fragmento_claro.clone()
    };
    g.seq += 1;
    let seq = g.seq;
    let alto_inicial = alto_hint.clamp(ALTO_MIN, ALTO_MAX).round() as u32;
    g.estados.insert(clave.clone(), Estado::PidiendoUrl);
    g.en_curso.insert(seq, (clave.clone(), escala));
    let id_req = id.to_owned();
    let nombre = crate::navegador::nombre_archivo_html(titulo);
    let clave_hilo = clave.clone();
    drop(g);

    let _ = std::thread::Builder::new()
        .name("t4-html-url".into())
        .spawn(move || {
            let url = crate::medios::url_html_firmada(&medios, &id_req, &nombre)
                .map(|u| format!("{u}{fragmento}"));
            match url {
                Some(url) => {
                    {
                        let mut g = caja().lock().unwrap_or_else(PoisonError::into_inner);
                        g.estados.insert(clave_hilo, Estado::Capturando);
                        g.por_capturar.push(PedidoCaptura {
                            seq,
                            url,
                            ancho,
                            alto: alto_inicial,
                            escala,
                        });
                    }
                    tocar();
                }
                None => {
                    entregar_captura(seq, None);
                }
            }
        });

    match respaldo {
        Some((img, w, h)) => (clave, Some(img), Some((w, h)), false),
        None => (clave, None, None, true),
    }
}

/// Dibuja la vista previa inline de un `html_render` (imagen renderizada cuando está lista, o
/// tarjeta limpia con botón "Open" mientras carga o si falló).
pub fn tarjeta_html(p: &Pal, raw: &str) -> Option<El> {
    let v: serde_json::Value = serde_json::from_str(raw.trim()).ok()?;
    let id = v["id"].as_str()?.trim().to_owned();
    if id.is_empty() {
        return None;
    }
    let titulo = v["title"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("HTML preview")
        .to_owned();
    let alto_hint = v["height"]
        .as_f64()
        .map(|h| h as f32)
        .unwrap_or(ALTO_DEFECTO);

    let (_clave, imagen, tam, cargando) = pedir_si_falta(&id, &titulo, alto_hint, p.dark);

    let id_clic = id.clone();
    let titulo_clic = titulo.clone();

    if let (Some(img), Some((w, h))) = (imagen, tam) {
        let barra = row()
            .w_full()
            .h(32.0)
            .px(10.0)
            .gap(8.0)
            .center_y()
            .border_sides([0.0, 0.0, 1.0, 0.0], p.border)
            .child(icon(&i::MUNDO, 13.0).color(p.muted).shrink_by(0.0))
            .child(
                text(titulo.clone())
                    .font(xs(500.0))
                    .color(p.muted)
                    .truncate()
                    .grow(1.0)
                    .shrink()
                    .min_w(0.0),
            )
            .child(
                row()
                    .gap(4.0)
                    .center_y()
                    .shrink_by(0.0)
                    .child(text("Open").font(xs(500.0)).color(p.muted))
                    .child(icon(&i::AFUERA, 12.0).color(p.muted)),
            );
        let cuerpo = el()
            .w_full()
            .h(h)
            .max_w(w)
            .pixels_fit(img.pixels(), SurfaceFit::Fit);
        return Some(
            col()
                .key(format!("html-render-{id}"))
                .role("button")
                .label(format!("{titulo} — Open interactive HTML preview"))
                .focusable(true)
                .w_full()
                .radius(10.0)
                .clip_rounded(10.0)
                .fill(p.layer1)
                .border(1.0, p.border)
                .cursor(Cursor::Pointer)
                .on_press(move |s: &mut App, tx: &mut Tx| {
                    s.abrir_html_render(&id_clic, &titulo_clic, tx);
                })
                .child(barra)
                .child(cuerpo),
        );
    }

    let subtitulo = if cargando {
        "Rendering HTML preview…"
    } else {
        "HTML preview"
    };
    let icono = el()
        .size(32.0, 32.0)
        .radius(8.0)
        .fill(p.hover)
        .center()
        .shrink_by(0.0)
        .child(icon(&i::MUNDO, 16.0).color(p.text));
    let textos = col()
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .gap(2.0)
        .child(
            text(titulo.clone())
                .font(sm(500.0))
                .color(p.text)
                .truncate(),
        )
        .child(text(subtitulo).font(xs(400.0)).color(p.muted));
    let abrir = row()
        .gap(4.0)
        .center_y()
        .shrink_by(0.0)
        .child(text("Open").font(xs(500.0)).color(p.muted))
        .child(icon(&i::AFUERA, 13.0).color(p.muted));
    Some(
        row()
            .key(format!("html-render-{id}"))
            .role("button")
            .label(format!("{titulo} — Open HTML preview"))
            .focusable(true)
            .w_full()
            .px(12.0)
            .py(10.0)
            .gap(10.0)
            .radius(10.0)
            .fill(p.layer1)
            .border(1.0, p.border)
            .center_y()
            .cursor(Cursor::Pointer)
            .hover_fill(p.hover)
            .on_press(move |s: &mut App, tx: &mut Tx| {
                s.abrir_html_render(&id_clic, &titulo_clic, tx);
            })
            .child(icono)
            .child(textos)
            .child(abrir),
    )
}

#[cfg(test)]
pub fn inyectar_png_prueba(id: &str, oscuro: bool, ancho_chat: f32, escala: f32, png: Vec<u8>) {
    let (clave, cache) = {
        let mut g = caja().lock().unwrap_or_else(PoisonError::into_inner);
        if g.cache_img.is_none() {
            g.cache_img = Some(Arc::new(ImageCache::new(Arc::new(tocar))));
        }
        g.ancho_chat = ancho_chat;
        g.escala = escala;
        let ancho = ((ancho_chat.clamp(240.0, 728.0) / 32.0).round() as u32 * 32).max(256);
        let clave = Clave {
            id: id.to_owned(),
            oscuro,
            ancho,
        };
        let cache = g.cache_img.as_ref().unwrap().clone();
        (clave, cache)
    };
    let bytes: Arc<[u8]> = png.into();
    let dims = dimensiones_png(&bytes);
    let imagen = cache.load(bytes);
    let _ = imagen.wait();
    let w = clave.ancho as f32;
    let h = match dims {
        Some((pw, ph)) if pw > 0 && ph > 0 => (w * ph as f32 / pw as f32).clamp(ALTO_MIN, ALTO_MAX),
        _ => ALTO_DEFECTO,
    };
    {
        let mut g = caja().lock().unwrap_or_else(PoisonError::into_inner);
        g.estados.insert(
            clave,
            Estado::Lista {
                imagen,
                ancho: w,
                alto: h,
            },
        );
    }
    VERSION.fetch_add(1, Ordering::AcqRel);
}
