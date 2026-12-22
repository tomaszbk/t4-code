//! Atrás y adelante entre los hilos que se fueron abriendo, como las flechas de T3.

use rune::Tx;
use t3_state::sidebar::ThreadKey;

use crate::app::App;

const RECUERDA: usize = 100;

#[derive(Default)]
pub struct Historial {
    hilos: Vec<ThreadKey>,
    en: usize,
}

impl Historial {
    /// Se abrió un hilo. Si se había vuelto atrás, lo que quedaba adelante se olvida.
    pub fn anotar(&mut self, key: &ThreadKey) {
        if self.hilos.get(self.en) == Some(key) {
            return;
        }
        self.hilos.truncate(self.en + 1);
        self.hilos.push(key.clone());
        if self.hilos.len() > RECUERDA {
            self.hilos.remove(0);
        }
        self.en = self.hilos.len() - 1;
    }

    /// Un hilo que se borró: no se vuelve a él.
    pub fn olvidar(&mut self, key: &ThreadKey) {
        let antes = self.hilos.iter().take(self.en);
        self.en -= antes.filter(|k| *k == key).count();
        self.hilos.retain(|k| k != key);
        self.en = self.en.min(self.hilos.len().saturating_sub(1));
    }

    fn lugar(&self, atras: bool) -> Option<usize> {
        let n = if atras {
            self.en.checked_sub(1)?
        } else {
            self.en + 1
        };
        (n < self.hilos.len()).then_some(n)
    }

    pub fn puede(&self, atras: bool) -> bool {
        self.lugar(atras).is_some()
    }

    fn mover(&mut self, atras: bool) -> Option<ThreadKey> {
        self.en = self.lugar(atras)?;
        self.hilos.get(self.en).cloned()
    }
}

impl App {
    pub fn recorrer(&mut self, atras: bool, tx: &mut Tx) {
        if let Some(k) = self.historial.mover(atras) {
            self.abrir(&k, tx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn k(id: &str) -> ThreadKey {
        ThreadKey {
            environment: "e".into(),
            thread: id.into(),
        }
    }

    #[test]
    fn va_y_vuelve_y_abrir_otro_olvida_lo_de_adelante() {
        let mut h = Historial::default();
        assert!(!h.puede(true) && !h.puede(false));
        for id in ["a", "b", "b", "c"] {
            h.anotar(&k(id));
        }
        assert_eq!(h.mover(true), Some(k("b")));
        // Abrir el hilo al que se volvió no cambia nada.
        h.anotar(&k("b"));
        assert_eq!(h.mover(false), Some(k("c")));
        assert!(!h.puede(false));
        assert_eq!(h.mover(true), Some(k("b")));
        h.anotar(&k("d"));
        assert!(!h.puede(false));
        assert_eq!(h.mover(true), Some(k("b")));
        assert_eq!(h.mover(true), Some(k("a")));
        assert_eq!(h.mover(true), None);
    }
}
