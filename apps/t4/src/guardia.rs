//! Los avisos con la app atrás, en Android.
//!
//! Rune no corre mientras su ventana no se ve, pero las conexiones siguen. Al salir con algo trabajando,
//! `apps/t4-android/kotlin/Espera.kt` mira la lista cada tanto a través de esto. Al volver, la app hereda
//! lo que se avisó, para no repetirlo.
//!
//! ```text
//!  la app a la vista ── al_dia ─► se sabe qué mirar
//!  sale ── empezar ─► mirar, mirar, … ─► vuelve ── terminar ─► Avisos::heredar
//! ```

use std::sync::{Mutex, MutexGuard, PoisonError};

use t3_state::shell::alert::Alerts;
use t3_state::shells::Watch;
use t3_state::sidebar::Status;

use crate::ajustes::Preferencias;
use crate::avisos::Avisos;

#[derive(Default)]
struct Guardia {
    lista: Option<Watch>,
    pref: Option<Preferencias>,
    avisos: Option<Avisos>,
}

static GUARDIA: Mutex<Guardia> = Mutex::new(Guardia {
    lista: None,
    pref: None,
    avisos: None,
});

fn guardia() -> MutexGuard<'static, Guardia> {
    GUARDIA.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Guardia {
    fn alertas(&self, ms: i64) -> Vec<Alerts> {
        self.lista.as_ref().map_or_else(Vec::new, |l| l.alerts(ms))
    }
}

/// Cuántos hilos trabajan. -1: ninguno que se sepa, pero falta un servidor.
fn trabajan(todo: &[Alerts]) -> i32 {
    let vivos = todo.iter().filter(|a| a.live);
    let van = vivos.flat_map(|a| &a.threads);
    match van.filter(|a| a.status == Status::Working).count() {
        0 if todo.iter().any(|a| !a.live) => -1,
        van => van as i32,
    }
}

/// Con la app a la vista: qué mirar cuando no lo esté.
pub(crate) fn al_dia(lista: Watch, pref: &Preferencias) {
    let mut g = guardia();
    (g.lista, g.pref) = (Some(lista), Some(pref.clone()));
}

/// Hay red, o es otra: las conexiones de antes pueden estar muertas sin que nadie lo diga.
pub fn hay_red() {
    if let Some(l) = guardia().lista.as_ref() {
        l.check();
    }
}

/// La app está atrás y no hay nada que esperar: no se gasta batería. Vuelve con [`hay_red`].
pub fn descansar() {
    if let Some(l) = guardia().lista.as_ref() {
        l.rest();
    }
}

pub fn trabajando(ms: i64) -> i32 {
    trabajan(&guardia().alertas(ms))
}

pub fn empezar(ms: i64) {
    let mut g = guardia();
    let mut avisos = Avisos::de_guardia();
    avisos.recibir(g.alertas(ms), ms);
    g.avisos = Some(avisos);
}

/// Avisa de lo que cambió. Devuelve cuántos trabajan todavía.
pub fn mirar(ms: i64) -> i32 {
    let mut g = guardia();
    let todo = g.alertas(ms);
    let van = trabajan(&todo);
    let Guardia {
        pref: Some(pref),
        avisos: Some(avisos),
        ..
    } = &mut *g
    else {
        return 0;
    };
    avisos.atras(todo, ms, pref);
    van
}

pub(crate) fn terminar() -> Option<Avisos> {
    guardia().avisos.take()
}
