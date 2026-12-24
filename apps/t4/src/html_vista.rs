//! Vista previa interactiva inline de `html_render` dentro del chat (igual que T3):
//! - Sin barra de título ni caja/borde/fondo: el HTML transparente se integra directo en el chat
//!   con un botón circular flotante (`⤢`) arriba a la derecha para abrirlo a pantalla completa.
//! - En **macOS**: monta un `WKWebView` vivo y transparente dentro de `El::native_view`.
//! - En **Android**: sincroniza un `WebView` vivo y transparente en `HtmlVivo.kt` siguiendo el
//!   rectángulo dibujado (`on_drawn_layout_tx`) y recortado al área visible del chat.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use rune::{Cursor, El, Tx, Waker, el, icon, text};
use session_view::palette::Pal;

use crate::app::App;
use crate::iconos as i;
use crate::medios::Medios;
use crate::tema::xs;

const ALTO_DEFECTO: f32 = 320.0;
const ALTO_MIN: f32 = 80.0;
const ALTO_MAX: f32 = 1600.0;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Clave {
    id: String,
    oscuro: bool,
}

#[derive(Clone)]
enum EstadoUrl {
    Pidiendo,
    Lista(String),
    Fallo,
}

#[derive(Clone)]
struct CajaVisible {
    titulo: String,
    oscuro: bool,
    rect: [f32; 4],
}

#[derive(Default)]
struct Caja {
    medios: Option<Arc<Mutex<Medios>>>,
    waker: Option<Waker>,
    escala_fisica: f32,
    tapado: bool,
    oscuro_actual: bool,
    fragmento_claro: String,
    fragmento_oscuro: String,
    urls: HashMap<Clave, EstadoUrl>,
    alturas: HashMap<String, f32>,
    marco: [f32; 4],
    visibles: HashMap<String, CajaVisible>,
    ultimo_enviado: String,
    cambio: bool,
}

static VERSION: AtomicU64 = AtomicU64::new(1);
static CAJA: OnceLock<Mutex<Caja>> = OnceLock::new();

fn caja() -> &'static Mutex<Caja> {
    CAJA.get_or_init(|| {
        Mutex::new(Caja {
            escala_fisica: 2.0,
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
}

/// Actualiza escala física (`scale * zoom`), fragmentos de tema y si hay algo tapando el chat.
pub fn actualizar_entorno(
    escala_fisica: f32,
    oscuro: bool,
    tapado: bool,
    frag_claro: String,
    frag_oscuro: String,
) {
    let payload = {
        let mut g = caja().lock().unwrap_or_else(PoisonError::into_inner);
        if escala_fisica > 0.5 {
            g.escala_fisica = escala_fisica;
        }
        g.oscuro_actual = oscuro;
        g.tapado = tapado;
        g.fragmento_claro = frag_claro;
        g.fragmento_oscuro = frag_oscuro;
        preparar_payload_android(&mut g)
    };
    if let Some(json) = payload
        && let Some(f) = crate::SINCRONIZAR_HTML.get()
    {
        f(&json);
    }
}

/// Registra la altura real reportada por el `WKWebView` (Mac) o `WebView` (Android).
pub fn reportar_altura(id: &str, alto: f32) {
    if !alto.is_finite() {
        return;
    }
    let alto = alto.clamp(ALTO_MIN, ALTO_MAX).ceil();
    let cambio = {
        let mut g = caja().lock().unwrap_or_else(PoisonError::into_inner);
        let prev = g.alturas.get(id).copied();
        if prev.is_some_and(|p| (p - alto).abs() < 2.0) {
            false
        } else {
            g.alturas.insert(id.to_owned(), alto);
            true
        }
    };
    if cambio {
        tocar();
    }
}

/// Procesa cambios pendientes y re-sincroniza Android si hace falta. Devuelve `true` si cambió algo.
pub fn poll() -> bool {
    let (cambio, payload) = {
        let mut g = caja().lock().unwrap_or_else(PoisonError::into_inner);
        let c = std::mem::replace(&mut g.cambio, false);
        let p = preparar_payload_android(&mut g);
        (c, p)
    };
    if let Some(json) = payload
        && let Some(f) = crate::SINCRONIZAR_HTML.get()
    {
        f(&json);
    }
    cambio
}

/// Anota el rectángulo visible del área del chat (`col().key("hilo")`) para recortar en Android.
pub fn anotar_marco(rect: [f32; 4]) {
    let payload = {
        let mut g = caja().lock().unwrap_or_else(PoisonError::into_inner);
        g.marco = rect;
        preparar_payload_android(&mut g)
    };
    if let Some(json) = payload
        && let Some(f) = crate::SINCRONIZAR_HTML.get()
    {
        f(&json);
    }
}

/// Anota la posición dibujada de una vista HTML en Android.
pub fn anotar_caja(id: &str, titulo: &str, oscuro: bool, rect: [f32; 4]) {
    let payload = {
        let mut g = caja().lock().unwrap_or_else(PoisonError::into_inner);
        g.visibles.insert(
            id.to_owned(),
            CajaVisible {
                titulo: titulo.to_owned(),
                oscuro,
                rect,
            },
        );
        preparar_payload_android(&mut g)
    };
    if let Some(json) = payload
        && let Some(f) = crate::SINCRONIZAR_HTML.get()
    {
        f(&json);
    }
}

/// Quita una vista HTML cuando sale de pantalla o se desmonta en Android.
pub fn anotar_visible(id: &str, visible: bool) {
    if visible {
        return;
    }
    let payload = {
        let mut g = caja().lock().unwrap_or_else(PoisonError::into_inner);
        if g.visibles.remove(id).is_none() {
            return;
        }
        preparar_payload_android(&mut g)
    };
    if let Some(json) = payload
        && let Some(f) = crate::SINCRONIZAR_HTML.get()
    {
        f(&json);
    }
}

fn preparar_payload_android(g: &mut Caja) -> Option<String> {
    crate::SINCRONIZAR_HTML.get()?;
    let json = construir_payload_android(g);
    if json == g.ultimo_enviado {
        return None;
    }
    g.ultimo_enviado = json.clone();
    Some(json)
}

fn construir_payload_android(g: &Caja) -> String {
    if g.tapado || g.visibles.is_empty() || g.marco[2] <= 1.0 || g.marco[3] <= 1.0 {
        return r#"{"items":[]}"#.to_owned();
    }
    let esc = g.escala_fisica.max(1.0);
    let px = |v: f32| (v * esc).round() as i32;
    let clip = [
        px(g.marco[0]),
        px(g.marco[1]),
        px(g.marco[0] + g.marco[2]),
        px(g.marco[1] + g.marco[3]),
    ];
    let mut claves: Vec<&String> = g.visibles.keys().collect();
    claves.sort();
    let mut items = Vec::with_capacity(claves.len());
    for id in claves {
        let c = &g.visibles[id];
        if c.rect[2] < 20.0 || c.rect[3] < 20.0 {
            continue;
        }
        let clave = Clave {
            id: id.clone(),
            oscuro: c.oscuro,
        };
        let Some(EstadoUrl::Lista(url)) = g.urls.get(&clave) else {
            continue;
        };
        items.push(serde_json::json!({
            "id": id,
            "title": c.titulo,
            "url": url,
            "x": px(c.rect[0]),
            "y": px(c.rect[1]),
            "w": px(c.rect[2]),
            "h": px(c.rect[3]),
            "dark": c.oscuro,
        }));
    }
    serde_json::json!({
        "clip": clip,
        "dark": g.oscuro_actual,
        "items": items,
    })
    .to_string()
}

fn estado_url(id: &str, titulo: &str, oscuro: bool) -> EstadoUrl {
    let mut g = caja().lock().unwrap_or_else(PoisonError::into_inner);
    let clave = Clave {
        id: id.to_owned(),
        oscuro,
    };
    if let Some(est) = g.urls.get(&clave) {
        return est.clone();
    }
    // En tests sin ventana no disparamos llamadas de red reales.
    if rune::is_headless() {
        return EstadoUrl::Pidiendo;
    }
    let Some(medios) = g.medios.clone() else {
        return EstadoUrl::Pidiendo;
    };
    let fragmento = if oscuro {
        g.fragmento_oscuro.clone()
    } else {
        g.fragmento_claro.clone()
    };
    g.urls.insert(clave.clone(), EstadoUrl::Pidiendo);
    let id_req = id.to_owned();
    let nombre = crate::navegador::nombre_archivo_html(titulo);
    drop(g);

    let _ = std::thread::Builder::new()
        .name("t4-html-url".into())
        .spawn(move || {
            let res = crate::medios::url_html_firmada(&medios, &id_req, &nombre)
                .map(|u| format!("{u}{fragmento}"));
            {
                let mut g = caja().lock().unwrap_or_else(PoisonError::into_inner);
                g.urls.insert(
                    clave,
                    match res {
                        Some(url) => EstadoUrl::Lista(url),
                        None => EstadoUrl::Fallo,
                    },
                );
            }
            tocar();
        });

    EstadoUrl::Pidiendo
}

fn altura_de(id: &str, alto_hint: f32) -> f32 {
    let g = caja().lock().unwrap_or_else(PoisonError::into_inner);
    g.alturas
        .get(id)
        .copied()
        .unwrap_or_else(|| alto_hint.clamp(ALTO_MIN, ALTO_MAX))
}

fn boton_agrandar(p: &Pal, id: &str, titulo: &str) -> El {
    let id_clic = id.to_owned();
    let titulo_clic = titulo.to_owned();
    el().key(format!("html-abrir-{id}"))
        .role("button")
        .label(format!("Open {titulo} full screen"))
        .help("Open full screen")
        .focusable(true)
        .pin(None, Some(8.0), Some(8.0), None)
        .size(28.0, 28.0)
        .radius(14.0)
        .fill(p.layer1.alpha(0.84))
        .border(1.0, p.border.alpha(0.75))
        .center()
        .cursor(Cursor::Pointer)
        .hover_fill(p.hover)
        .on_press(move |s: &mut App, tx: &mut Tx| {
            s.abrir_html_render(&id_clic, &titulo_clic, tx);
        })
        .child(icon(&i::AGRANDAR, 13.0).color(p.muted))
}

/// Dibuja un `html_render` embebido directo en el chat: transparente, sin tarjeta ni encabezado,
/// con botón circular flotante `⤢` arriba a la derecha (igual que T3).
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
    let alto = altura_de(&id, alto_hint);
    let est = estado_url(&id, &titulo, p.dark);

    if matches!(est, EstadoUrl::Fallo) {
        let id_clic = id.clone();
        let titulo_clic = titulo.clone();
        return Some(
            el().key(format!("html-render-{id}"))
                .role("button")
                .label(format!("Page unavailable — Open {titulo}"))
                .focusable(true)
                .w_full()
                .h(72.0)
                .center()
                .cursor(Cursor::Pointer)
                .on_press(move |s: &mut App, tx: &mut Tx| {
                    s.abrir_html_render(&id_clic, &titulo_clic, tx);
                })
                .child(text("Page unavailable").font(xs(400.0)).color(p.muted)),
        );
    }

    let mut caja_el = el().key(format!("html-render-{id}")).w_full().h(alto);

    #[cfg(target_os = "macos")]
    if let EstadoUrl::Lista(url) = &est
        && let Some(slot) = crate::html_macos::vista_viva(&id, url)
    {
        caja_el = caja_el.child(
            el().key(format!("html-vista-{id}"))
                .w_full()
                .h_full()
                .native_view(&slot),
        );
    }

    let id_rect = id.clone();
    let titulo_rect = titulo.clone();
    let oscuro = p.dark;
    let id_vis = id.clone();
    caja_el = caja_el
        .on_drawn_layout_tx(move |_: &mut App, rect, tx| {
            anotar_caja(&id_rect, &titulo_rect, oscuro, rect);
            tx.live_only();
        })
        .on_visible_any(move |vis, tx| {
            anotar_visible(&id_vis, vis);
            tx.live_only();
        })
        .child(boton_agrandar(p, &id, &titulo));

    Some(caja_el)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn payload_android_escala_y_se_oculta_al_tapar() {
        let mut g = Caja {
            escala_fisica: 3.0,
            oscuro_actual: true,
            marco: [0.0, 56.0, 360.0, 600.0],
            ..Caja::default()
        };
        g.urls.insert(
            Clave {
                id: "att-1".into(),
                oscuro: true,
            },
            EstadoUrl::Lista("http://100.64.0.1:3773/a.html".into()),
        );
        g.visibles.insert(
            "att-1".into(),
            CajaVisible {
                titulo: "Atlas".into(),
                oscuro: true,
                rect: [16.0, 120.0, 328.0, 420.0],
            },
        );
        let v: serde_json::Value = serde_json::from_str(&construir_payload_android(&g)).unwrap();
        assert_eq!(v["clip"], serde_json::json!([0, 168, 1080, 1968]));
        let item = &v["items"][0];
        assert_eq!(item["id"], "att-1");
        assert_eq!(item["x"], 48);
        assert_eq!(item["y"], 360);
        assert_eq!(item["w"], 984);
        assert_eq!(item["h"], 1260);

        g.tapado = true;
        assert_eq!(construir_payload_android(&g), r#"{"items":[]}"#);
    }
}
