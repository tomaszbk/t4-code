//! Lo que llama `kotlin/Principal.kt`, siempre desde el hilo de la pantalla.

use std::ffi::c_void;
use std::time::{SystemTime, UNIX_EPOCH};

use rune_notify::android;

#[unsafe(no_mangle)]
extern "C" fn Java_local_t4_Principal_conectar(
    env: *mut c_void,
    _: *mut c_void,
    ventana: *mut c_void,
    dibujo: i32,
) {
    // SAFETY: `ventana` es la `Activity` que llama, o nula al cerrarse.
    unsafe {
        android::set_activity(ventana);
        crate::escaner::conectar(env.cast(), ventana.cast());
    }
    if dibujo > 0 {
        android::set_small_icon(dibujo);
    }
}

#[unsafe(no_mangle)]
extern "C" fn Java_local_t4_Principal_toque(
    _: *mut c_void,
    _: *mut c_void,
    intent: *mut c_void,
    otra_vez: u8,
) {
    // SAFETY: `intent` es el `Intent` de la `Activity` que llama, o nulo.
    unsafe { android::handle_intent(intent, otra_vez != 0) };
}

#[unsafe(no_mangle)]
extern "C" fn Java_local_t4_Principal_permisoContestado(
    _: *mut c_void,
    _: *mut c_void,
    codigo: i32,
) {
    // Sin la respuesta, Rune la pregunta al sistema.
    android::on_request_permissions_result(codigo, &[], &[]);
}

#[unsafe(no_mangle)]
extern "C" fn Java_local_t4_Principal_trabajando(_: *mut c_void, _: *mut c_void) -> i32 {
    t4::guardia::trabajando(ahora())
}

#[unsafe(no_mangle)]
extern "C" fn Java_local_t4_Principal_empezarGuardia(_: *mut c_void, _: *mut c_void) {
    t4::guardia::empezar(ahora());
}

#[unsafe(no_mangle)]
extern "C" fn Java_local_t4_Principal_mirar(_: *mut c_void, _: *mut c_void) -> i32 {
    t4::guardia::mirar(ahora())
}

fn ahora() -> i64 {
    let ya = SystemTime::now().duration_since(UNIX_EPOCH);
    ya.map_or(0, |d| d.as_millis() as i64)
}
