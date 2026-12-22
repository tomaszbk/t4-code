//! Cuándo avisarle al servidor que el hilo abierto se está mirando.
//!
//! Portado de `startThreadVisitTracker`, `packages/client-runtime/src/state/threadVisits.ts` de T3
//! Code (MIT). Falta un caso: confirmar una apertura por la fecha que guarda el servidor, que
//! t3-state no lee. `t3_actions::Server` ya averigua si lo que se cortó llegó.

use t3_state::sidebar::{Seen, ThreadKey};

/// Mientras trabaja, el hilo cambia varias veces por segundo y cada visita la ven todos.
const CADA: i64 = 60_000;
/// Una visita rechazada espera otra conexión, y por lo menos esto.
const REINTENTO: i64 = 10_000;

#[derive(Debug, PartialEq, Eq)]
pub enum Toca {
    Nada,
    Mandar(Envio),
    /// Volver a mirar dentro de estos milisegundos.
    Esperar(i64),
}

/// Una visita: hasta qué momento se vio, y si es la que cuenta como abrirlo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Envio {
    pub at: i64,
    pub abierto: bool,
    /// Lo que se estaba mirando. Es otro que `at` al repetir una apertura ya vista.
    marca: i64,
}

/// Un hilo abierto, desde que se abre hasta que se cambia por otro.
#[derive(Debug)]
pub struct Visita {
    pub key: ThreadKey,
    abrir: bool,
    mandado: Option<i64>,
    aceptado: Option<i64>,
    insistir: bool,
    ultimo: Option<i64>,
    /// Con qué conexión salió la última.
    conexion: u64,
}

impl Visita {
    pub fn nueva(key: ThreadKey) -> Self {
        Self {
            key,
            abrir: true,
            mandado: None,
            aceptado: None,
            insistir: false,
            ultimo: None,
            conexion: 0,
        }
    }

    /// Qué toca hacer con lo que se sabe ahora. Solo se llama mientras la persona mira el hilo.
    pub fn mirar(&mut self, s: Seen, conexion: u64, ahora: i64) -> Toca {
        let at = s.woke.map_or(s.updated, |w| w.max(s.updated));
        // Lo que ya vio otra ventana también cuenta.
        self.aceptado = self.aceptado.max(s.visited);
        let cubre = |hasta: Option<i64>, at| hasta.is_some_and(|h| h >= at);
        if self.insistir && !self.abrir && self.mandado.is_some_and(|m| cubre(self.aceptado, m)) {
            self.insistir = false;
        }
        if self.insistir && conexion == self.conexion {
            return Toca::Nada;
        }
        let paso = self.ultimo.map_or(i64::MAX, |u| ahora - u);
        if self.insistir && paso < REINTENTO {
            return Toca::Esperar(REINTENTO - paso);
        }
        if self.abrir {
            self.abrir = false;
            // Repetir la apertura no puede deshacer un "marcar como no leído" posterior.
            let pedir = match s.visited {
                Some(visto) if cubre(self.aceptado, at) => visto,
                _ => at,
            };
            return self.mandar(at, pedir, true, conexion, ahora);
        }
        if cubre(s.visited, at) {
            self.mandado = self.mandado.max(Some(at));
            return Toca::Nada;
        }
        if !self.insistir && cubre(self.mandado, at) {
            return Toca::Nada;
        }
        let termino = s.completed.is_some_and(|c| !cubre(s.visited, c));
        let visto = s.visited.max(self.aceptado).max(self.mandado);
        let desperto = s.woke.is_some_and(|w| !cubre(visto, w));
        if self.insistir || termino || desperto || paso >= CADA {
            return self.mandar(at, at, false, conexion, ahora);
        }
        Toca::Esperar(CADA - paso)
    }

    fn mandar(&mut self, marca: i64, at: i64, abierto: bool, conexion: u64, ahora: i64) -> Toca {
        self.insistir = false;
        self.mandado = Some(marca);
        self.ultimo = Some(ahora);
        self.conexion = conexion;
        Toca::Mandar(Envio { at, abierto, marca })
    }

    /// Lo que contestó el servidor.
    pub fn contesto(&mut self, e: &Envio, salio: bool) {
        if salio {
            self.aceptado = self.aceptado.max(Some(e.at));
        } else if self.mandado == Some(e.marca) {
            self.abrir |= e.abierto;
            self.insistir = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn visita() -> Visita {
        Visita::nueva(ThreadKey {
            environment: "e".into(),
            thread: "h".into(),
        })
    }

    fn visto(updated: i64, visited: i64) -> Seen {
        Seen {
            updated,
            visited: Some(visited),
            completed: None,
            woke: None,
        }
    }

    fn mandado(t: Toca) -> (Envio, (i64, bool)) {
        let Toca::Mandar(e) = t else {
            panic!("no mandó nada: {t:?}")
        };
        let que = (e.at, e.abierto);
        (e, que)
    }

    #[test]
    fn abrir_manda_una_sola_visita() {
        let mut v = visita();
        // Aunque ya esté visto: abrirlo también cuenta.
        let (e, que) = mandado(v.mirar(visto(10, 20), 1, 0));
        assert_eq!(que, (20, true));
        v.contesto(&e, true);
        assert_eq!(v.mirar(visto(10, 20), 1, 5), Toca::Nada);
        let mut v = visita();
        assert_eq!(mandado(v.mirar(visto(30, 20), 1, 0)).1, (30, true));
        // La vuelta del servidor puede tardar: no se repite.
        assert_eq!(v.mirar(visto(30, 20), 1, 5), Toca::Nada);
    }

    #[test]
    fn mientras_trabaja_avisa_una_vez_por_minuto_y_al_terminar_enseguida() {
        let mut v = visita();
        mandado(v.mirar(visto(30, 20), 1, 1_000));
        assert_eq!(v.mirar(visto(40, 30), 1, 2_000), Toca::Esperar(59_000));
        assert_eq!(
            mandado(v.mirar(visto(50, 30), 1, 61_000)).1,
            (50, false),
            "pasó el minuto"
        );
        let termino = Seen {
            completed: Some(60),
            ..visto(60, 50)
        };
        assert_eq!(mandado(v.mirar(termino, 1, 61_010)).1, (60, false));
    }

    #[test]
    fn volver_de_una_pausa_se_ve_enseguida() {
        let mut v = visita();
        mandado(v.mirar(visto(30, 20), 1, 0));
        let desperto = Seen {
            woke: Some(90),
            ..visto(30, 30)
        };
        assert_eq!(mandado(v.mirar(desperto, 1, 10)).1, (90, false));
        assert_eq!(v.mirar(desperto, 1, 20), Toca::Nada);
    }

    #[test]
    fn marcar_como_no_leido_el_hilo_abierto_se_queda() {
        let mut v = visita();
        let (e, _) = mandado(v.mirar(visto(30, 20), 1, 0));
        v.contesto(&e, true);
        // El servidor retrocede la visita y no toca la fecha del hilo.
        let sin_leer = Seen {
            completed: Some(30),
            ..visto(30, 29)
        };
        assert_eq!(v.mirar(sin_leer, 1, 5), Toca::Nada);
        assert_eq!(v.mirar(sin_leer, 1, 90_000), Toca::Nada);
        // Volver a abrirlo sí lo marca.
        assert_eq!(mandado(visita().mirar(sin_leer, 1, 0)).1, (30, true));
    }

    #[test]
    fn un_rechazo_espera_otra_conexion_y_diez_segundos() {
        let mut v = visita();
        let (e, _) = mandado(v.mirar(visto(30, 20), 1, 0));
        v.contesto(&e, false);
        assert_eq!(v.mirar(visto(31, 20), 1, 50_000), Toca::Nada);
        let mut v = visita();
        let (e, _) = mandado(v.mirar(visto(30, 20), 1, 0));
        v.contesto(&e, false);
        assert_eq!(v.mirar(visto(30, 20), 2, 4_000), Toca::Esperar(6_000));
        assert_eq!(mandado(v.mirar(visto(30, 20), 2, 10_000)).1, (30, true));
    }
}
