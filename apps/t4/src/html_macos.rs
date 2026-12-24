//! Puente con `WKWebView` en macOS (`html_macos.m`):
//! - Monta un `WKWebView` vivo y transparente dentro de `rune::NativeView` (`El::native_view`)
//!   para que cada `html_render` sea interactivo directo adentro del chat.
//! - Abre una ventana nativa `WKWebView` al tocar el botón de pantalla completa.

use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::{CStr, CString, c_char, c_void};

use rune::NativeView;
use rune::raw_window_handle::{HasWindowHandle, RawWindowHandle};

const MAX_VIVOS: usize = 12;

unsafe extern "C" {
    fn t4_macos_montar_html(
        container: *mut c_void,
        id: *const c_char,
        url: *const c_char,
        cb: extern "C" fn(*const c_char, f32),
    );
    fn t4_macos_desmontar_html(container: *mut c_void);
    fn t4_macos_abrir_html(titulo: *const c_char, url: *const c_char);
}

extern "C" fn al_medir_altura(id_c: *const c_char, alto: f32) {
    if id_c.is_null() {
        return;
    }
    // SAFETY: `html_macos.m` entrega una cadena UTF-8 terminada en NUL válida durante la llamada.
    let Ok(id) = unsafe { CStr::from_ptr(id_c) }.to_str() else {
        return;
    };
    crate::html_vista::reportar_altura(id, alto);
}

struct SlotMac {
    slot: NativeView,
    url: String,
    uso: u64,
}

impl Drop for SlotMac {
    fn drop(&mut self) {
        if let Some(ptr) = container_nsview(&self.slot) {
            // SAFETY: se ejecuta en el hilo principal donde vive el `NativeView`.
            unsafe { t4_macos_desmontar_html(ptr) };
        }
    }
}

thread_local! {
    static SLOTS: RefCell<(u64, HashMap<String, SlotMac>)> = RefCell::new((0, HashMap::new()));
}

fn container_nsview(slot: &NativeView) -> Option<*mut c_void> {
    let handle = slot.window_handle().ok()?;
    match handle.as_raw() {
        RawWindowHandle::AppKit(ak) => Some(ak.ns_view.as_ptr()),
        _ => None,
    }
}

/// Devuelve (o crea) el `NativeView` con el `WKWebView` vivo cargado en `url`.
/// En tests sin ventana devuelve `None` para no tocar AppKit.
pub fn vista_viva(id: &str, url: &str) -> Option<NativeView> {
    if rune::is_headless() {
        return None;
    }
    SLOTS.with(|celda| {
        let mut g = celda.borrow_mut();
        g.0 += 1;
        let turno = g.0;
        if let Some(e) = g.1.get_mut(id) {
            e.uso = turno;
            if e.url != url
                && let Some(ptr) = container_nsview(&e.slot)
                && let (Ok(c_id), Ok(c_url)) = (CString::new(id), CString::new(url))
            {
                e.url = url.to_owned();
                // SAFETY: `ptr` es el `NSView` vivo del slot y las cadenas terminan en NUL.
                unsafe {
                    t4_macos_montar_html(ptr, c_id.as_ptr(), c_url.as_ptr(), al_medir_altura)
                };
            }
            return Some(e.slot.clone());
        }
        if g.1.len() >= MAX_VIVOS
            && let Some(vieja) =
                g.1.iter()
                    .min_by_key(|(_, v)| v.uso)
                    .map(|(k, _)| k.clone())
        {
            g.1.remove(&vieja);
        }
        let slot = NativeView::new();
        let ptr = container_nsview(&slot)?;
        let (Ok(c_id), Ok(c_url)) = (CString::new(id), CString::new(url)) else {
            return None;
        };
        // SAFETY: `ptr` es el `NSView` vivo recién creado en el hilo principal.
        unsafe { t4_macos_montar_html(ptr, c_id.as_ptr(), c_url.as_ptr(), al_medir_altura) };
        let res = slot.clone();
        g.1.insert(
            id.to_owned(),
            SlotMac {
                slot,
                url: url.to_owned(),
                uso: turno,
            },
        );
        Some(res)
    })
}

pub fn instalar() {
    if rune::is_headless() {
        return;
    }
    let _ = crate::ABRIR_HTML.set(|titulo, url| {
        let Ok(c_titulo) = CString::new(titulo) else {
            return;
        };
        let Ok(c_url) = CString::new(url) else {
            return;
        };
        // SAFETY: ambas cadenas terminan en NUL y se copian en Objective-C antes de volver.
        unsafe { t4_macos_abrir_html(c_titulo.as_ptr(), c_url.as_ptr()) };
    });
}
