//! Claves por hilo sin el tope de Android.
//!
//! En Android, cada `thread_local!` de Rust gasta una clave de `pthread`, y hay 128 para todo el
//! proceso. Entre T4, `session-view` y Rune hay varios cientos: al pasar el tope, la biblioteca
//! estándar corta la app con "out of TLS keys". `build.rs` le pide al enlazador que mande acá esas
//! cuatro funciones, y todas las claves salen de una tabla por hilo colgada de una sola de verdad.

use std::ffi::{c_int, c_void};
use std::sync::atomic::{AtomicI64, AtomicU32, AtomicUsize, Ordering::*};

type Soltar = unsafe extern "C" fn(*mut c_void);

unsafe extern "C" {
    fn __real_pthread_key_create(clave: *mut c_int, soltar: Option<Soltar>) -> c_int;
    fn __real_pthread_key_delete(clave: c_int) -> c_int;
    fn __real_pthread_getspecific(clave: c_int) -> *mut c_void;
    fn __real_pthread_setspecific(clave: c_int, valor: *const c_void) -> c_int;
    fn calloc(n: usize, tam: usize) -> *mut c_void;
    fn free(p: *mut c_void);
}

const CUANTAS: usize = 2048;
const EINVAL: c_int = 22;
const EAGAIN: c_int = 11;
const ENOMEM: c_int = 12;
/// Las vueltas que da `pthread` por si al soltar un valor se guarda otro.
const VUELTAS: usize = 4;
const NINGUNA: i64 = i64::MIN;

/// La única de verdad: en cada hilo, su tabla.
static TABLA: AtomicI64 = AtomicI64::new(NINGUNA);
/// La 0 no se da: la biblioteca estándar la usa para decir que todavía no hay.
static PROXIMA: AtomicU32 = AtomicU32::new(1);
/// Cómo se suelta lo que guarda cada clave; 0, de ninguna forma.
static SOLTAR: [AtomicUsize; CUANTAS] = [const { AtomicUsize::new(0) }; CUANTAS];

/// No puede usar nada de Rust que a su vez pida una clave, ni `Vec`: el que reserva memoria también
/// las usa.
fn de_verdad() -> Result<c_int, c_int> {
    let hay = TABLA.load(Acquire);
    if hay != NINGUNA {
        return Ok(hay as c_int);
    }
    let mut nueva = 0;
    // SAFETY: `nueva` vive durante la llamada, y `al_terminar` recibe solo tablas de `guardar`.
    let falla = unsafe { __real_pthread_key_create(&mut nueva, Some(al_terminar)) };
    if falla != 0 {
        return Err(falla);
    }
    match TABLA.compare_exchange(NINGUNA, nueva.into(), AcqRel, Acquire) {
        Ok(_) => Ok(nueva),
        Err(otra) => {
            // SAFETY: la acaba de crear este hilo y nadie más la vio.
            unsafe { __real_pthread_key_delete(nueva) };
            Ok(otra as c_int)
        }
    }
}

/// Dónde va el valor de la clave en este hilo. `None`: todavía no hay tabla, o la clave no existe.
fn lugar(clave: c_int) -> Option<*mut *mut c_void> {
    let n = usize::try_from(clave).ok().filter(|n| *n < CUANTAS)?;
    let hay = TABLA.load(Acquire);
    if hay == NINGUNA {
        return None;
    }
    // SAFETY: es la clave que creó `de_verdad`; guarda una tabla de `CUANTAS` o nada.
    let tabla = unsafe { __real_pthread_getspecific(hay as c_int) }.cast::<*mut c_void>();
    // SAFETY: `n` entra en la tabla.
    (!tabla.is_null()).then(|| unsafe { tabla.add(n) })
}

/// Termina un hilo: suelta lo que guardaba en todas las claves.
unsafe extern "C" fn al_terminar(tabla: *mut c_void) {
    let Ok(clave) = de_verdad() else { return };
    let valores = tabla.cast::<*mut c_void>();
    // SAFETY: `pthread` la sacó antes de llamar acá. Vuelve a su lugar porque lo que se suelta puede
    // leer y guardar otros valores; al final sale, y recién entonces se devuelve la memoria.
    unsafe {
        __real_pthread_setspecific(clave, tabla);
        for _ in 0..VUELTAS {
            let mut hubo = false;
            for n in 1..(PROXIMA.load(Acquire) as usize).min(CUANTAS) {
                let valor = *valores.add(n);
                if valor.is_null() {
                    continue;
                }
                *valores.add(n) = std::ptr::null_mut();
                let soltar = SOLTAR[n].load(Acquire);
                if soltar != 0 {
                    hubo = true;
                    std::mem::transmute::<usize, Soltar>(soltar)(valor);
                }
            }
            if !hubo {
                break;
            }
        }
        __real_pthread_setspecific(clave, std::ptr::null());
        free(tabla);
    }
}

/// # Safety
/// Como `pthread_key_create`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn __wrap_pthread_key_create(
    clave: *mut c_int,
    soltar: Option<Soltar>,
) -> c_int {
    if let Err(falla) = de_verdad() {
        return falla;
    }
    let n = PROXIMA.fetch_add(1, AcqRel) as usize;
    if n >= CUANTAS {
        PROXIMA.store(CUANTAS as u32, Release);
        return EAGAIN;
    }
    SOLTAR[n].store(soltar.map_or(0, |f| f as usize), Release);
    // SAFETY: quien llama da dónde escribirla.
    unsafe { *clave = n as c_int };
    0
}

/// # Safety
/// Como `pthread_key_delete`. El número no se vuelve a dar: se borran muy pocas.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn __wrap_pthread_key_delete(clave: c_int) -> c_int {
    match usize::try_from(clave).ok().and_then(|n| SOLTAR.get(n)) {
        Some(s) => {
            s.store(0, Release);
            0
        }
        None => EINVAL,
    }
}

/// # Safety
/// Como `pthread_getspecific`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn __wrap_pthread_getspecific(clave: c_int) -> *mut c_void {
    // SAFETY: `lugar` devuelve uno de la tabla de este hilo.
    lugar(clave).map_or(std::ptr::null_mut(), |l| unsafe { *l })
}

/// # Safety
/// Como `pthread_setspecific`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn __wrap_pthread_setspecific(clave: c_int, valor: *const c_void) -> c_int {
    if !usize::try_from(clave).is_ok_and(|n| n < CUANTAS) {
        return EINVAL;
    }
    if lugar(clave).is_none() {
        if valor.is_null() {
            return 0;
        }
        let Ok(de) = de_verdad() else { return EAGAIN };
        // SAFETY: una tabla nueva, en cero; `al_terminar` la devuelve.
        let falla = unsafe {
            let tabla = calloc(CUANTAS, size_of::<*mut c_void>());
            if tabla.is_null() {
                return ENOMEM;
            }
            __real_pthread_setspecific(de, tabla)
        };
        if falla != 0 {
            return falla;
        }
    }
    match lugar(clave) {
        Some(l) => {
            // SAFETY: es de la tabla de este hilo.
            unsafe { *l = valor.cast_mut() };
            0
        }
        None => EINVAL,
    }
}
