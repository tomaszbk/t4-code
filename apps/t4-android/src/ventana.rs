//! Lo que llama `kotlin/Principal.kt`, siempre desde el hilo de la pantalla.

use std::cell::Cell;
use std::ffi::{CStr, c_void};
use std::path::Path;
use std::ptr;
use std::time::{SystemTime, UNIX_EPOCH};

use rune_core::android_ffi::{JNIEnv, jobject, jvalue};
use rune_notify::android;

thread_local! {
    /// Para pedirle cosas. Solo se usa en el hilo de la pantalla.
    static VENTANA: Cell<(*mut JNIEnv, jobject)> = const { Cell::new((ptr::null_mut(), ptr::null_mut())) };
}

/// # Safety
/// `env` es el del hilo de la pantalla y `ventana` una `Principal`, o nula al cerrarse.
unsafe fn recordar(env: *mut JNIEnv, ventana: jobject) {
    // SAFETY: lo de arriba; las funciones de la tabla existen en JNI 1.6.
    unsafe {
        let f = &**env;
        let (_, vieja) = VENTANA.get();
        let nueva = match ventana.is_null() {
            true => ptr::null_mut(),
            false => f.NewGlobalRef.map_or(ptr::null_mut(), |n| n(env, ventana)),
        };
        VENTANA.set((env, nueva));
        if let Some(soltar) = f.DeleteGlobalRef.filter(|_| !vieja.is_null()) {
            soltar(env, vieja);
        }
    }
}

/// Llama a una función de `Principal` que recibe un texto y no devuelve nada.
fn pedir(funcion: &CStr, dato: &str) {
    let (env, ventana) = VENTANA.get();
    if ventana.is_null() {
        return;
    }
    let dato: Vec<u16> = dato.encode_utf16().collect();
    // SAFETY: `VENTANA` se llenó en este mismo hilo con una referencia que sigue viva.
    unsafe {
        let f = &**env;
        let (Some(clase), Some(metodo), Some(texto), Some(llamar), Some(soltar)) = (
            f.GetObjectClass,
            f.GetMethodID,
            f.NewString,
            f.CallVoidMethodA,
            f.DeleteLocalRef,
        ) else {
            return;
        };
        let suya = clase(env, ventana);
        let m = metodo(
            env,
            suya,
            funcion.as_ptr(),
            c"(Ljava/lang/String;)V".as_ptr(),
        );
        let dato = texto(env, dato.as_ptr(), dato.len() as i32);
        if !m.is_null() && !dato.is_null() {
            llamar(env, ventana, m, [jvalue { l: dato }].as_ptr());
        }
        soltar(env, dato);
        soltar(env, suya);
    }
}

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
        recordar(env.cast(), ventana.cast());
    }
    let _ = t4::ESCANEAR.set(|| pedir(c"escanear", ""));
    let _ = t4::INSTALAR.set(|apk: &Path| pedir(c"instalar", &apk.to_string_lossy()));
    let _ = t4::ABRIR_HTML.set(|titulo: &str, url: &str| {
        pedir(c"abrirHtml", &format!("{titulo}\n{url}"));
    });
    let _ = t4::SINCRONIZAR_HTML.set(|json: &str| {
        pedir(c"sincronizarHtml", json);
    });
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
extern "C" fn Java_local_t4_Principal_hayRed(_: *mut c_void, _: *mut c_void) {
    t4::guardia::hay_red();
}

#[unsafe(no_mangle)]
extern "C" fn Java_local_t4_Principal_htmlAltura(
    env: *mut c_void,
    _: *mut c_void,
    id: *mut c_void,
    alto: f32,
) {
    if id.is_null() {
        return;
    }
    let env: *mut JNIEnv = env.cast();
    let jstr: rune_core::android_ffi::jstring = id.cast();
    // SAFETY: `env` e `id` vienen de la llamada JNI de `Principal.htmlAltura`.
    let texto = unsafe {
        let f = &**env;
        let len = f.GetStringLength.map_or(0, |g| g(env, jstr));
        if len > 0
            && let (Some(leer), Some(soltar)) = (f.GetStringChars, f.ReleaseStringChars)
        {
            let ptr = leer(env, jstr, ptr::null_mut());
            if !ptr.is_null() {
                let slice = std::slice::from_raw_parts(ptr, len as usize);
                let s = String::from_utf16_lossy(slice);
                soltar(env, jstr, ptr);
                Some(s)
            } else {
                None
            }
        } else {
            None
        }
    };
    if let Some(id) = texto {
        t4::html_altura(&id, alto);
    }
}

#[unsafe(no_mangle)]
extern "C" fn Java_local_t4_Principal_descansar(_: *mut c_void, _: *mut c_void) {
    t4::guardia::descansar();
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
