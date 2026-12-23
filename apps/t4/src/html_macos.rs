//! Puente con `WKWebView` en macOS (`html_macos.m`): captura a PNG para vista previa inline
//! en el chat y abre una ventana nativa interactiva al tocarla.

use std::ffi::{CString, c_char};

unsafe extern "C" {
    fn t4_macos_capturar_html(
        seq: u64,
        url: *const c_char,
        ancho: u32,
        alto: u32,
        escala: f32,
        cb: extern "C" fn(u64, *const u8, usize),
    );
    fn t4_macos_abrir_html(titulo: *const c_char, url: *const c_char);
}

extern "C" fn al_capturar(seq: u64, bytes: *const u8, len: usize) {
    let png = if bytes.is_null() || len == 0 {
        None
    } else {
        // SAFETY: `html_macos.m` entrega el buffer válido de `NSData` durante el callback.
        Some(unsafe { std::slice::from_raw_parts(bytes, len) }.to_vec())
    };
    crate::html_vista::entregar_captura(seq, png);
}

pub fn instalar() {
    if rune::is_headless() {
        return;
    }
    let _ = crate::CAPTURAR_HTML.set(|seq, url, ancho, alto, escala| {
        let Ok(c_url) = CString::new(url) else {
            crate::html_vista::entregar_captura(seq, None);
            return;
        };
        // SAFETY: `c_url` termina en NUL y `t4_macos_capturar_html` copia la cadena antes de volver.
        unsafe { t4_macos_capturar_html(seq, c_url.as_ptr(), ancho, alto, escala, al_capturar) };
    });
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
