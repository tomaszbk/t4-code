//! El permiso de macOS para grabar el audio del sistema. No hay una forma pública de preguntarlo.
//!
//! De Hex (https://github.com/anomalyco/hex), MIT, Copyright (c) 2026 Christopher Langton:
//! `src/meeting/macos.rs`.

use std::ffi::c_void;
use std::sync::OnceLock;

use block2::RcBlock;
use objc2::runtime::Bool;
use objc2_core_foundation::CFString;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Permiso {
    Si,
    No,
    /// Todavía no se preguntó, o no se puede saber.
    Falta,
}

type Preflight = unsafe extern "C" fn(*const c_void, *const c_void) -> i32;
type Request = unsafe extern "C" fn(*const c_void, *const c_void, *mut c_void);

fn tcc() -> Option<(Preflight, Request)> {
    static TCC: OnceLock<Option<(Preflight, Request)>> = OnceLock::new();
    *TCC.get_or_init(|| {
        // SAFETY: dlopen/dlsym of a system framework; symbols are checked.
        unsafe {
            let handle = libc::dlopen(
                c"/System/Library/PrivateFrameworks/TCC.framework/Versions/A/TCC".as_ptr(),
                libc::RTLD_NOW,
            );
            if handle.is_null() {
                return None;
            }
            let preflight = libc::dlsym(handle, c"TCCAccessPreflight".as_ptr());
            let request = libc::dlsym(handle, c"TCCAccessRequest".as_ptr());
            if preflight.is_null() || request.is_null() {
                return None;
            }
            Some((
                std::mem::transmute::<*mut c_void, Preflight>(preflight),
                std::mem::transmute::<*mut c_void, Request>(request),
            ))
        }
    })
}

const SERVICIO: &str = "kTCCServiceAudioCapture";

/// No pregunta nada.
pub fn permiso() -> Permiso {
    let Some((preflight, _)) = tcc() else {
        return Permiso::Falta;
    };
    let service = CFString::from_static_str(SERVICIO);
    // SAFETY: A CFString service name and no options.
    match unsafe { preflight((&*service as *const CFString).cast(), std::ptr::null()) } {
        0 => Permiso::Si,
        1 => Permiso::No,
        _ => Permiso::Falta,
    }
}

/// Muestra el cartel de macOS y llama a `listo` con la respuesta. `false` si no se puede: entonces
/// lo muestra macOS al empezar a escuchar.
pub fn pedir_permiso(listo: impl Fn(bool) + 'static) -> bool {
    let Some((_, request)) = tcc() else {
        return false;
    };
    let service = CFString::from_static_str(SERVICIO);
    let done = RcBlock::new(move |granted: Bool| listo(granted.as_bool()));
    // SAFETY: TCC copies the completion block before returning.
    unsafe {
        request(
            (&*service as *const CFString).cast(),
            std::ptr::null(),
            RcBlock::as_ptr(&done).cast(),
        );
    }
    true
}
